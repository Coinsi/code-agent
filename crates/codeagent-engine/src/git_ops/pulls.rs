//! Owner-only GitHub and Gitea pull requests. Preview never contacts a remote.
//! A one-use local approval is bound to both commits and exact request text.
//! Never push, merge, retry writes or forward model credentials.
use crate::{local_state::*, permissions};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Target {
    workspace: PathBuf,
    owner: String,
    repo: String,
    base: String,
    token_env: String,
    #[serde(default)]
    fixture_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gitea_origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gitea_draft_prefix: Option<String>,
}
impl Target {
    fn is_gitea(&self) -> bool {
        self.gitea_origin.is_some()
    }
    fn local_gitea(&self) -> bool {
        self.gitea_origin
            .as_deref()
            .is_some_and(|v| v.starts_with("http://"))
    }
    fn validate_origin(&self) -> Result<()> {
        if let Some(origin) = &self.gitea_origin {
            let u = url::Url::parse(origin).context("invalid pulls.json origin")?;
            ensure!(
                self.fixture_port.is_none()
                    && origin.len() <= 300
                    && u.origin().ascii_serialization() == *origin
                    && (u.scheme() == "https"
                        || (u.scheme() == "http"
                            && u.host_str() == Some("127.0.0.1")
                            && u.port().is_some()))
                    && u.port() != Some(0),
                "invalid pulls.json origin: use an exact https origin, or http://127.0.0.1:PORT"
            );
        }
        if let Some(prefix) = &self.gitea_draft_prefix {
            ensure!(
                self.is_gitea()
                    && (1..=32).contains(&prefix.len())
                    && prefix
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"[]_:-".contains(&b)),
                "invalid pulls.json gitea_draft_prefix"
            );
        }
        Ok(())
    }
    fn request(&self, p: &Proposal) -> Result<Value> {
        if !self.is_gitea() {
            return Ok(
                json!({"base":self.base,"head":p.head,"draft":p.draft,"title":p.title,"body":p.body,"maintainer_can_modify":false}),
            );
        }
        // Gitea derives draft status from a per-instance title prefix. Never submit
        // the draft field as if it could be enforced by GitHub's wire contract.
        for prefix in ["WIP:", "[WIP]"]
            .into_iter()
            .chain(self.gitea_draft_prefix.as_deref())
        {
            ensure!(
                !p.title
                    .get(..prefix.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(prefix)),
                "invalid proposal: use the draft control instead of a draft title prefix"
            );
        }
        let title = if p.draft {
            let prefix = self.gitea_draft_prefix.as_deref().context(
                "draft_unavailable: confirm the Gitea work in progress prefix in pulls.json",
            )?;
            format!("{prefix} {}", p.title)
        } else {
            p.title.clone()
        };
        ensure!(
            title.chars().count() <= 240,
            "invalid proposal: title exceeds limit including the draft prefix"
        );
        Ok(
            json!({"base":self.base,"head":p.head,"title":title,"body":p.body,"allow_maintainer_edit":false}),
        )
    }
    fn api(&self) -> String {
        if let Some(origin) = &self.gitea_origin {
            return format!("{origin}/api/v1/repos/{}/{}", self.owner, self.repo);
        }
        let host = match self.fixture_port {
            Some(port) => format!("http://127.0.0.1:{port}"),
            None => "https://api.github.com".to_string(),
        };
        format!("{host}/repos/{}/{}", self.owner, self.repo)
    }
    fn repository(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }
    fn secret(&self, c: &ResolvedConfig) -> Result<String> {
        let name = &self.token_env;
        let prefix = if self.fixture_port.is_some() {
            "CODEAGENT_PR_FIXTURE_"
        } else if self.local_gitea() {
            "CODEAGENT_GITEA_LOCAL_"
        } else if self.is_gitea() {
            "CODEAGENT_GITEA_TOKEN_"
        } else {
            "CODEAGENT_PR_"
        };
        ensure!(
            name.starts_with(prefix)
                && valid_key(name)
                && name.len() > prefix.len()
                && c.config
                    .provider
                    .api_key_env
                    .as_ref()
                    .is_none_or(|v| !v.eq_ignore_ascii_case(name))
                && c.config.mcp_servers.values().all(|m| m
                    .bearer_token_env
                    .as_ref()
                    .is_none_or(|v| !v.eq_ignore_ascii_case(name))),
            "policy_denied: set a dedicated pull request credential variable"
        );
        let token = std::env::var(name)
            .map_err(|_| anyhow::anyhow!("credential_missing: pull request token not available"))?;
        ensure!(
            !token.is_empty()
                && token.len() <= 1024
                && token.bytes().all(|b| b.is_ascii_graphic())
                && (self.fixture_port.is_none() || token.starts_with("local-fixture-")),
            "invalid pull request credential"
        );
        Ok(token)
    }
    fn id(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(self)?))
    }
    fn public(&self, name: &str) -> Value {
        json!({"target":name,"repository":self.repository(),"base":self.base,"endpoint":self.api(),"fixture":self.fixture_port.is_some(),"service":if self.is_gitea(){"gitea"}else{"github"},
            "draft_supported":!self.is_gitea() || self.gitea_draft_prefix.is_some(),"draft_prefix":self.gitea_draft_prefix})
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    target: String,
    head: String,
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default = "draft")]
    draft: bool,
}
fn draft() -> bool {
    true
}
#[derive(Serialize, Deserialize, Clone)]
struct Intent {
    target: String,
    target_id: String,
    head: String,
    base: String,
    head_sha: String,
    base_sha: String,
    draft: bool,
}
fn label(s: &str) -> bool {
    s.len() <= 100
        && !s.starts_with(['-', '.'])
        && !s.ends_with('.')
        && !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn branch(s: &str) -> bool {
    s.len() <= 220
        && s != "HEAD"
        && !s.contains("..")
        && s.split('/').all(|v| label(v) && !v.ends_with(".lock"))
}
fn targets(c: &ResolvedConfig) -> Result<BTreeMap<String, Target>> {
    super::allowed(c)?;
    ensure!(
        !c.config.policy.restricted()
            && c.config.policy.allow_network
            && !c.home.starts_with(&c.cwd)
            && !c.cwd.starts_with(&c.home),
        "policy_denied: PR integration requires a trusted host and a separate home"
    );
    let file = c.home.join("pulls.json");
    clean_leaf(&file)?;
    if !file.try_exists()? {
        return Ok(BTreeMap::new());
    }
    let rows: BTreeMap<String, Target> = read(&file).context("invalid pulls.json")?;
    ensure!(rows.len() <= 64, "too many targets");
    let mut found = BTreeMap::new();
    for (name, t) in rows {
        t.validate_origin()?;
        ensure!(
            valid_key(&name)
                && label(&t.owner)
                && label(&t.repo)
                && branch(&t.base)
                && t.workspace.is_absolute()
                && t.fixture_port != Some(0),
            "invalid pulls.json target"
        );
        if t.workspace.canonicalize().ok().as_ref() == Some(&c.cwd) {
            found.insert(name, t);
        }
    }
    Ok(found)
}
pub fn list(c: &ResolvedConfig) -> Result<Value> {
    Ok(Value::Array(
        targets(c)?.iter().map(|(name, t)| t.public(name)).collect(),
    ))
}
fn target(c: &ResolvedConfig, name: &str) -> Result<Target> {
    targets(c)?
        .remove(name)
        .context("unknown_target: configure pulls.json for this repository and project")
}
fn scope_file(c: &ResolvedConfig, key: &str) -> Result<PathBuf> {
    ensure!(
        key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid approval id"
    );
    Ok(directory(&root(c)?, "pull-requests")?.join(format!("{key}.json")))
}
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn git(c: &ResolvedConfig, args: &[&str]) -> Result<String> {
    let bytes = crate::review::git(&c.cwd, args, 512 << 10)?;
    Ok(String::from_utf8(bytes)?.trim_end().to_owned())
}
fn commit(c: &ResolvedConfig, name: &str) -> Result<String> {
    let sha = git(
        c,
        &[
            "rev-parse",
            "--verify",
            &format!("refs/heads/{name}^{{commit}}"),
        ],
    )
    .with_context(|| format!("unknown local branch: {name}"))?;
    ensure!(
        sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "unsupported Git object format"
    );
    Ok(sha)
}
struct Prepared {
    intent: Intent,
    target: Target,
    request: Value,
    preview: Value,
    binding: String,
    credential: String,
    authority: String,
}
fn prepare(c: &ResolvedConfig, p: &Proposal) -> Result<Prepared> {
    let t = target(c, &p.target)?;
    ensure!(branch(&p.head) && p.head != t.base, "invalid source branch");
    ensure!(
        !p.title.trim().is_empty()
            && p.title.trim() == p.title
            && p.title.chars().count() <= 240
            && !p.title.chars().any(char::is_control)
            && p.body.len() <= 48 << 10
            && p.body
                .chars()
                .all(|ch| !ch.is_control() || matches!(ch, '\t' | '\n' | '\r'))
            && !crate::memory::sensitive("pr", &p.title)
            && !crate::memory::sensitive("pr", &p.body),
        "invalid proposal: short title, bounded Markdown, no credentials"
    );
    let repo = git(c, &["rev-parse", "--show-toplevel"])?;
    ensure!(
        Path::new(&repo).canonicalize()? == c.cwd,
        "select the Git repository root"
    );
    let credential = t.secret(c)?;
    ensure!(
        !p.title.contains(&credential) && !p.body.contains(&credential),
        "credential in proposal"
    );
    let head = commit(c, &p.head)?;
    let base = commit(c, &t.base)?;
    let range = format!("{base}..{head}");
    let commits = git(
        c,
        &[
            "log",
            "--no-show-signature",
            "--no-notes",
            "--format=%h %s",
            "-101",
            &range,
            "--",
        ],
    )?;
    ensure!(
        !commits.is_empty() && commits.lines().count() <= 100,
        "branch must contain 1..100 new commits"
    );
    let diff = git(
        c,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--stat",
            &format!("{base}...{head}"),
            "--",
        ],
    )?;
    ensure!(!diff.is_empty(), "no changes to publish");
    let intent = Intent {
        target: p.target.clone(),
        target_id: t.id()?,
        head: p.head.clone(),
        base: t.base.clone(),
        head_sha: head,
        base_sha: base,
        draft: p.draft,
    };
    let request = t.request(p)?;
    let authority = permissions::fingerprint(c)?;
    let binding = digest(&serde_json::to_vec(&json!([
        intent,
        request,
        authority,
        digest(credential.as_bytes())
    ]))?);
    let preview = json!({"destination":t.public(&p.target),"request":request,"draft":p.draft,"head_sha":intent.head_sha,
        "base_sha":intent.base_sha,"commits":crate::session_ops::redact(&commits),"stat":crate::session_ops::redact(&diff),
        "scope":"committed_branches_only","remote_write":false});
    Ok(Prepared {
        intent,
        target: t,
        request,
        preview,
        binding,
        credential,
        authority,
    })
}
pub fn preview(c: &ResolvedConfig, p: &Proposal) -> Result<Value> {
    let a = prepare(c, p)?;
    let key = digest(format!("{}:{}", a.binding, Uuid::new_v4()).as_bytes());
    let expires = now() + 600_000;
    save(
        &scope_file(c, &key)?,
        &json!({"version":1,"status":"approval_required","binding":a.binding,"intent":a.intent,"expires_ms":expires}),
    )?;
    Ok(
        json!({"scope_sha256":key,"expires_ms":expires,"status":"approval_required","preview":a.preview}),
    )
}

struct Remote<'a> {
    target: &'a Target,
    credential: &'a str,
    client: Client,
}
impl<'a> Remote<'a> {
    fn new(target: &'a Target, credential: &'a str) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(16))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()?;
        Ok(Self {
            target,
            credential,
            client,
        })
    }
    fn headers(&self, r: RequestBuilder) -> RequestBuilder {
        if self.target.is_gitea() {
            return r
                .header("Authorization", format!("token {}", self.credential))
                .header("Accept", "application/json")
                .header("User-Agent", "CodeAgent-PR/1");
        }
        r.bearer_auth(self.credential)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2026-03-10")
            .header("User-Agent", "CodeAgent-PR/1")
    }
    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let res = self
            .headers(self.client.get(format!("{}/{}", self.target.api(), path)))
            .query(query)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("pull_read_failed: service unavailable"))?;
        ensure!(
            res.status() == StatusCode::OK,
            "pull_read_failed: service HTTP {}",
            res.status().as_u16()
        );
        json_response(res).await
    }
    async fn check(&self, intent: &Intent) -> Result<()> {
        for (name, sha) in [
            (&intent.base, &intent.base_sha),
            (&intent.head, &intent.head_sha),
        ] {
            if self.target.is_gitea() {
                let branch = self.get(&format!("branches/{name}"), &[]).await?;
                ensure!(
                    branch["name"] == *name && branch["commit"]["id"].as_str() == Some(sha),
                    "remote_changed: remote branch {name} does not match the reviewed local commit"
                );
                continue;
            }
            let reference = self.get(&format!("git/ref/heads/{name}"), &[]).await?;
            ensure!(
                reference["ref"] == format!("refs/heads/{name}")
                    && reference["object"]["type"] == "commit"
                    && reference["object"]["sha"].as_str() == Some(sha),
                "remote_changed: remote branch {name} does not match the reviewed local commit"
            );
        }
        Ok(())
    }
    async fn existing(&self, intent: &Intent, state: &str) -> Result<Vec<Value>> {
        if self.target.is_gitea() {
            // Gitea 1.27 lists the whole target repository. The head and base
            // query fields used by GitHub cannot be relied on here. Read through
            // the empty page even if the server caps its page size.
            let mut found = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for page in 1..=11 {
                let result = self
                    .get(
                        "pulls",
                        &[
                            ("state", state),
                            ("sort", "recentupdate"),
                            ("page", &page.to_string()),
                            ("limit", "20"),
                        ],
                    )
                    .await?;
                let list = result.as_array().context("invalid pull request list")?;
                if list.is_empty() {
                    return Ok(found);
                }
                ensure!(
                    page <= 10 && list.len() <= 20,
                    "pull_read_failed: repository PR listing exceeds the bounded search"
                );
                for v in list {
                    let number = v["number"]
                        .as_u64()
                        .filter(|n| *n > 0)
                        .context("invalid pull request number")?;
                    ensure!(
                        seen.insert(number),
                        "pull_read_failed: pagination changed during lookup"
                    );
                    let base = v["base"]["ref"].as_str().context("invalid PR base")?;
                    ensure!(
                        v["base"]["repo"]["full_name"]
                            .as_str()
                            .is_some_and(|r| r.eq_ignore_ascii_case(&self.target.repository())),
                        "pull_read_failed: unexpected repository"
                    );
                    if base != intent.base || v["head"]["ref"] != intent.head {
                        continue;
                    }
                    let origin = v["head"]["repo"]["full_name"]
                        .as_str()
                        .context("pull_read_failed: matching PR source could not be verified")?;
                    if origin.eq_ignore_ascii_case(&self.target.repository()) {
                        let item = describe(self.target, intent, v)?;
                        if state == "open" {
                            ensure!(
                                item["state"] == "open",
                                "pull_read_failed: unexpected pull state"
                            );
                            return Ok(vec![item]);
                        }
                        found.push(item);
                        if found.len() == 10 {
                            return Ok(found);
                        }
                    }
                }
            }
            anyhow::bail!("pull_read_failed: incomplete repository listing")
        }
        let head = format!("{}:{}", self.target.owner, intent.head);
        let result = self
            .get(
                "pulls",
                &[
                    ("head", &head),
                    ("base", &intent.base),
                    ("state", state),
                    ("per_page", "10"),
                ],
            )
            .await?;
        let list = result.as_array().context("invalid pull request list")?;
        ensure!(list.len() <= 10, "too many results");
        list.iter()
            .map(|v| describe(self.target, intent, v))
            .collect()
    }
}
async fn json_response(mut res: Response) -> Result<Value> {
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.context("incomplete PR response")? {
        ensure!(body.len() + chunk.len() <= 2 << 20, "PR response too large");
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).context("invalid PR response")
}
fn describe(target: &Target, intent: &Intent, v: &Value) -> Result<Value> {
    let number = v["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .context("invalid pull request number")?;
    for (side, name) in [("base", &intent.base), ("head", &intent.head)] {
        ensure!(
            v[side]["ref"].as_str() == Some(name)
                && v[side]["repo"]["full_name"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&target.repository())),
            "pull repository or branch mismatch"
        );
    }
    let state = v["state"]
        .as_str()
        .filter(|s| matches!(*s, "open" | "closed"))
        .context("invalid pull state")?;
    let matches = v["head"]["sha"] == intent.head_sha
        && v["base"]["sha"] == intent.base_sha
        && v["draft"] == intent.draft;
    let url = if let Some(origin) = &target.gitea_origin {
        Some(format!("{origin}/{}/pulls/{number}", target.repository()))
    } else {
        target
            .fixture_port
            .is_none()
            .then(|| format!("https://github.com/{}/pull/{number}", target.repository()))
    };
    Ok(
        json!({"number":number,"url":url,"state":state,"draft":v["draft"].as_bool(),"matches":matches}),
    )
}
fn receipt(c: &ResolvedConfig, key: &str) -> Result<Value> {
    let record: Value = read(&scope_file(c, key)?).context("unknown PR approval")?;
    ensure!(record["version"] == 1, "invalid receipt version");
    Ok(record)
}
/// A timeout, disconnect or crash cannot be distinguished from GitHub
/// accepting the proposal. Persist this state before starting the POST.
pub async fn create(c: &ResolvedConfig, p: &Proposal, key: &str) -> Result<Value> {
    let dir = root(c)?;
    let _guard = lock(&dir, "pull-request")?;
    let file = scope_file(c, key)?;
    let mut record = receipt(c, key)?;
    let check = |record: &Value| {
        ensure!(
            record["status"] == "approval_required"
                && record["expires_ms"].as_i64().is_some_and(|t| now() <= t),
            "approval_expired: missing, expired or already used. Inspect this request before continuing"
        );
        Ok::<(), anyhow::Error>(())
    };
    check(&record)?;
    let a = prepare(c, p)?;
    ensure!(
        record["binding"] == a.binding,
        "approval_expired: configuration, commits, credentials or text changed"
    );
    let remote = Remote::new(&a.target, &a.credential)?;
    let open = remote.existing(&a.intent, "open").await?;
    if let Some(found) = open.first() {
        record["status"] = json!("already_open");
        record["dispatch_ms"] = json!(now());
        record["remote"] = found.clone();
        save(&file, &record)?;
        return status(c, key);
    }
    remote.check(&a.intent).await?;
    let _write = writing(c)?;
    permissions::revalidate(c, &a.authority)?;
    ensure!(
        prepare(c, p)?.binding == a.binding,
        "approval_expired: Git context changed during preflight"
    );
    check(&record)?;
    record["status"] = json!("outcome_unknown");
    record["dispatch_ms"] = json!(now());
    save(&file, &record)?;
    let send = remote
        .headers(remote.client.post(format!("{}/pulls", a.target.api())))
        .json(&a.request);
    match send.send().await {
        Err(_) => {}
        Ok(response) => {
            let code = response.status();
            record["http_status"] = json!(code.as_u16());
            if code == StatusCode::CREATED {
                if let Ok(v) = json_response(response).await
                    && let Ok(summary) = describe(&a.target, &a.intent, &v)
                {
                    record["status"] = json!(if summary["matches"] == true
                        && summary["state"] == "open"
                        && (!a.target.is_gitea()
                            || (v["title"] == a.request["title"]
                                && v["body"] == a.request["body"]
                                && v["allow_maintainer_edit"] == false))
                    {
                        "created"
                    } else {
                        "review_required"
                    });
                    record["remote"] = summary;
                }
            } else if matches!(code.as_u16(), 400 | 401 | 403 | 404 | 409 | 422 | 429) {
                record["status"] = json!("rejected");
            }
        }
    }
    save(&file, &record)
        .context("outcome_unknown: verify the remote PR before another submission")?;
    status(c, key)
}

pub fn status(c: &ResolvedConfig, key: &str) -> Result<Value> {
    let v = receipt(c, key)?;
    let intent: Intent = serde_json::from_value(v["intent"].clone())?;
    Ok(
        json!({"status":v["status"],"scope_sha256":key,"head":intent.head,"base":intent.base,"target":intent.target,
        "head_sha":intent.head_sha,"base_sha":intent.base_sha,"http_status":v["http_status"],"dispatch_ms":v["dispatch_ms"],
        "expires_ms":v["expires_ms"],"remote":v["remote"]}),
    )
}
/// Only list candidates. Another user could have created the same PR,
/// so finding a match alone must never mark our request successful.
pub async fn reconcile(c: &ResolvedConfig, key: &str) -> Result<Value> {
    let _guard = lock(&root(c)?, "pull-request")?;
    let record = receipt(c, key)?;
    ensure!(
        record["status"] != "approval_required",
        "no remote submission"
    );
    let intent: Intent = serde_json::from_value(record["intent"].clone())?;
    let target = target(c, &intent.target)?;
    ensure!(
        intent.target_id == target.id()? && branch(&intent.head) && intent.base == target.base,
        "pull target changed"
    );
    let credential = target.secret(c)?;
    let candidates = Remote::new(&target, &credential)?
        .existing(&intent, "all")
        .await?;
    let mut v = status(c, key)?;
    v["candidates"] = json!(candidates);
    Ok(v)
}

pub fn receipts(c: &ResolvedConfig) -> Result<Value> {
    let dir = directory(&root(c)?, "pull-requests")?;
    let mut list = Vec::new();
    for file in std::fs::read_dir(dir)? {
        let e = file?;
        if !e.file_type()?.is_file() {
            continue;
        }
        let path = e.path();
        if path.extension().is_none_or(|v| v != "json") {
            continue;
        }
        let Some(key) = path.file_stem().and_then(|v| v.to_str()) else {
            continue;
        };
        let r = status(c, key)?;
        if r["status"] != "approval_required" {
            list.push(r);
        }
    }
    list.sort_by_key(|r| std::cmp::Reverse(r["dispatch_ms"].as_i64().unwrap_or(0)));
    list.truncate(40);
    Ok(Value::Array(list))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn branch_segments_are_safe_for_refs_and_paths() {
        for name in [
            "",
            "../x",
            "-a",
            "refs//heads",
            "alpha..beta",
            "a?hi",
            "a/../b",
            "foo.lock",
            "HEAD",
            "5%2f6",
            "bill#two",
        ] {
            assert!(!branch(name));
        }
        for name in ["main", "codeagent/alpha-14", "fix/5.8.1", "release/v3_sp1"] {
            assert!(branch(name));
        }
    }
}
