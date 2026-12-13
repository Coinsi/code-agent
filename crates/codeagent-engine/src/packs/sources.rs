//! Reproducible declarative packages. Git sources read exact local objects
//! without checkout. A catalog is a trusted user selection, never workspace
//! configuration. Network blobs also require a trusted transport digest.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize, Clone)]
struct Entry {
    name: String,
    sha256: String,
    #[serde(flatten)]
    source: Source,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Source {
    Git { commit: String, path: String },
    Directory { path: String },
    Archive { url: String, archive_sha256: String },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u32,
    entries: BTreeMap<String, Entry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    version: u32,
    files: Vec<File>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    path: String,
    base64: String,
}

fn trusted(c: &ResolvedConfig) -> Result<BTreeMap<String, Entry>> {
    ensure!(c.config.features.plugins, "feature_disabled: plugins");
    let name = Path::new("plugin-catalog.json");
    if !c.home.join(name).try_exists()? {
        return Ok(BTreeMap::new());
    }
    let cat: Catalog = read(&checked_path(&c.home, name, None)?)?;
    ensure!(
        cat.version == 1 && cat.entries.len() <= 256,
        "invalid plugin catalog"
    );
    for (id, e) in &cat.entries {
        ensure!(valid_key(id) && valid_key(&e.name), "invalid catalog name");
        hash(&e.sha256)?;
        match &e.source {
            Source::Git { commit, path } => {
                revision(commit)?;
                directory_name(path)?;
            }
            Source::Directory { path } => directory_name(path)?,
            Source::Archive {
                url,
                archive_sha256,
            } => {
                archive_url(url)?;
                hash(archive_sha256)?;
            }
        }
    }
    Ok(cat.entries)
}
fn hash(value: &str) -> Result<()> {
    ensure!(
        value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid SHA-256"
    );
    Ok(())
}
fn revision(value: &str) -> Result<()> {
    ensure!(
        matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid_revision: provide a full local Git commit ID"
    );
    Ok(())
}
fn archive_url(raw: &str) -> Result<url::Url> {
    let url = url::Url::parse(raw).map_err(|_| anyhow::anyhow!("invalid archive URL"))?;
    ensure!(
        raw.len() <= 2048
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && (url.scheme() == "https"
                || url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))),
        "catalog archive requires HTTPS or loopback without credentials or query parameters"
    );
    Ok(url)
}
fn archive_origin(raw: &str) -> Result<String> {
    Ok(archive_url(raw)?.origin().ascii_serialization())
}

pub fn catalog(c: &ResolvedConfig) -> Result<Value> {
    let mut rows = Vec::new();
    for (id, entry) in trusted(c)? {
        let source = match &entry.source {
            Source::Archive { url, .. } => json!({"kind":"archive","origin":archive_origin(url)?}),
            other => serde_json::to_value(other)?,
        };
        rows.push(json!({"id":id,"source":source,"name":entry.name,"sha256":entry.sha256}));
    }
    Ok(json!(rows))
}

fn directory_name(name: &str) -> Result<()> {
    if name == "." {
        return Ok(());
    }
    ensure!(
        name.len() <= 1024 && name.split('/').count() <= 20,
        "invalid_package_path"
    );
    for s in name.split('/') {
        let stem = s
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        ensure!(
            !s.is_empty()
                && s.len() <= 255
                && !s.ends_with([' ', '.'])
                && !s.contains([':', '\\', '?', '*', '<', '>', '|', '"'])
                && !s.chars().any(char::is_control)
                && !crate::workspace::private_component(s.as_ref())
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !(stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit()),
            "invalid_package_path: require a literal portable relative name"
        );
    }
    Ok(())
}
fn selected(path: &str) -> bool {
    MANIFESTS.iter().any(|(name, _)| *name == path)
        || matches!(path, "mcp.json" | ".mcp.json" | "hooks/hooks.json")
        || ["skills/", "agents/", "commands/"]
            .iter()
            .any(|dir| path.starts_with(dir))
}
#[derive(Default)]
struct Extract {
    seen: BTreeSet<String>,
    bytes: usize,
}
impl Extract {
    fn put(&mut self, dest: &Path, name: &str, contents: &[u8]) -> Result<()> {
        directory_name(name)?;
        ensure!(
            selected(name) && self.seen.insert(name.to_lowercase()),
            "invalid_package_path: duplicate or unsupported entry"
        );
        self.bytes += contents.len();
        ensure!(
            contents.len() <= 8 << 20 && self.bytes <= 32 << 20 && self.seen.len() <= 1024,
            "plugin archive exceeds limits"
        );
        let p = dest.join(name);
        let parent = p.parent().context("missing package directory")?;
        fs::create_dir_all(parent)?;
        ensure!(
            fs::canonicalize(parent)?.starts_with(dest) && !p.try_exists()?,
            "invalid_package_path: unsafe destination"
        );
        atomic(&p, contents)
    }
}
fn materialize_git(c: &ResolvedConfig, commit: &str, path: &str, dest: &Path) -> Result<()> {
    use crate::review::git;
    revision(commit)?;
    directory_name(path)?;
    ensure!(
        git(&c.cwd, &["rev-parse", "--show-prefix"], 4096)?
            .iter()
            .all(u8::is_ascii_whitespace),
        "invalid_package_path: choose the repository root for Git imports"
    );
    ensure!(
        git(&c.cwd, &["cat-file", "-t", commit], 64)? == b"commit\n",
        "invalid_revision: a commit is required"
    );
    let prefix = if path == "." {
        String::new()
    } else {
        format!("{path}/")
    };
    let mut args = vec!["--literal-pathspecs", "ls-tree", "-r", "-z", commit, "--"];
    let files = MANIFESTS
        .iter()
        .map(|m| m.0)
        .chain([
            "skills",
            "agents",
            "commands",
            "hooks/hooks.json",
            ".mcp.json",
            "mcp.json",
        ])
        .map(|name| format!("{prefix}{name}"))
        .collect::<Vec<_>>();
    args.extend(files.iter().map(String::as_str));
    let raw = git(&c.cwd, &args, 1 << 20)?;
    let mut stage = Extract::default();
    for record in raw.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let (info, full) = std::str::from_utf8(record)?
            .split_once('\t')
            .context("invalid Git tree")?;
        let name = full
            .strip_prefix(&prefix)
            .context("invalid Git package prefix")?;
        let mut fields = info.split_whitespace();
        ensure!(
            matches!(fields.next(), Some("100644" | "100755")) && fields.next() == Some("blob"),
            "unsupported_package_object: links and submodules are not allowed"
        );
        let id = fields.next().context("invalid Git object")?;
        revision(id)?;
        stage.put(
            dest,
            name,
            &git(&c.cwd, &["cat-file", "blob", id], 8 << 20)?,
        )?;
    }
    Ok(())
}

async fn materialize_archive(
    c: &ResolvedConfig,
    address: &str,
    sha: &str,
    dest: &Path,
) -> Result<()> {
    let cfg = &c.config;
    let origin = archive_origin(address)?;
    ensure!(
        cfg.sandbox.network
            && cfg.features.web
            && !cfg.policy.tool_denied("web_fetch")
            && !cfg.policy.tool_ask("web_fetch")
            && !cfg.policy.deny_origins.contains(&origin)
            && !cfg.policy.ask_origins.contains(&origin)
            && cfg
                .web
                .allowed_origins
                .iter()
                .any(|item| url::Url::parse(item)
                    .is_ok_and(|u| u.origin().ascii_serialization() == origin)),
        "policy_denied: archive origin must be explicitly allowed for web reads"
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(25))
        .build()?;
    let mut r = client
        .get(archive_url(address)?)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("plugin_download_failed"))?;
    ensure!(
        r.status() == reqwest::StatusCode::OK,
        "plugin_download_failed: remote status {}",
        r.status()
    );
    let mut data = Vec::new();
    while let Some(part) = r
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("plugin_download_failed: incomplete response"))?
    {
        ensure!(
            data.len() + part.len() <= 46 << 20,
            "package download too large"
        );
        data.extend_from_slice(&part);
    }
    ensure!(
        digest(&data) == sha,
        "plugin_changed: catalog archive digest mismatch"
    );
    let archive: Archive = serde_json::from_slice(&data).context("invalid plugin archive")?;
    ensure!(
        archive.version == 1 && archive.files.len() <= 1024,
        "invalid plugin archive"
    );
    let mut stage = Extract::default();
    for entry in archive.files {
        stage.put(dest, &entry.path, &STANDARD.decode(entry.base64)?)?;
    }
    Ok(())
}

/// Export the raw declarative package into a portable archive for an operator
/// to publish. Byte integrity of both the envelope and the file set is checked.
pub fn archive(c: &ResolvedConfig, source: &Path) -> Result<Vec<u8>> {
    ensure!(c.config.features.plugins, "feature_disabled: plugins");
    let from = from_source(c, Some(source))?;
    let (p, _) = manifest(&from)?;
    let snapshot = Snapshot::package(&p, None)?;
    let mut files = Vec::new();
    for (rel, expected) in snapshot.files {
        directory_name(&rel)?;
        let bytes = bytes_file(&checked_path(&from, Path::new(&rel), None)?, 8 << 20)?;
        ensure!(digest(&bytes) == expected, "plugin_changed");
        files.push(json!({"path":rel,"base64":STANDARD.encode(bytes)}));
    }
    Ok(serde_json::to_vec(&json!({"version":1,"files":files}))?)
}

/// Both preview and install reconstruct the selected immutable source. A change
/// in user catalog, requested source, policy or content invalidates a preview.
pub async fn sourced(
    c: &ResolvedConfig,
    op: &str,
    name: &str,
    path: Option<&Path>,
    commit: Option<&str>,
    id: Option<&str>,
    approved: Option<&str>,
) -> Result<Value> {
    ensure!(c.config.features.plugins, "feature_disabled: plugins");
    read_enabled(c)?;
    ensure!(
        matches!(op, "inspect" | "install" | "upgrade")
            && c.config.policy.deny_paths.is_empty()
            && !c.config.policy.tool_denied("package")
            && !c.config.policy.tool_ask("package"),
        "policy_denied: catalog source unavailable"
    );
    let (source, expected) = match (commit, id) {
        (Some(commit), None) => {
            let dir = path
                .unwrap_or(Path::new("."))
                .to_str()
                .context("invalid package path")?
                .replace('\\', "/");
            (
                Source::Git {
                    commit: commit.into(),
                    path: dir,
                },
                None,
            )
        }
        (None, Some(key)) => {
            ensure!(
                path.is_none(),
                "invalid_input: a catalog entry already selects a source"
            );
            let e = trusted(c)?
                .remove(key)
                .context("unknown plugin catalog entry")?;
            (e.source, Some((e.name, e.sha256)))
        }
        _ => bail!("invalid_input: choose one plugin source"),
    };
    let origin = match &source {
        Source::Archive {
            url,
            archive_sha256,
        } => {
            json!({"kind":"archive","origin":archive_origin(url)?,"archive_sha256":archive_sha256})
        }
        other => serde_json::to_value(other)?,
    };
    let authority = crate::permissions::fingerprint(c)?;
    let temp = tempfile::tempdir_in(shelf(c)?)?;
    let mut from = fs::canonicalize(temp.path())?;
    match &source {
        Source::Git { commit, path } => materialize_git(c, commit, path, &from)?,
        Source::Directory { path } => from = from_source(c, Some(Path::new(path)))?,
        Source::Archive {
            url,
            archive_sha256,
        } => materialize_archive(c, url, archive_sha256, &from).await?,
    }
    let mut info = super::inspect_at(&from)?;
    let digest_value = argument(&info, "sha256")?.to_string();
    let key = argument(&info, "name")?.to_string();
    if let Some((n, h)) = expected {
        ensure!(
            key == n && digest_value == h,
            "plugin_changed: catalog entry does not match the package"
        );
    }
    let provenance = json!({"catalog":id,"source":origin,"sha256":digest_value});
    let approval = digest(&serde_json::to_vec(&json!([
        c.cwd,
        &authority,
        id,
        source,
        &key,
        &digest_value
    ]))?);
    info["provenance"] = provenance.clone();
    info["approval_sha256"] = json!(approval);
    if op == "inspect" {
        return Ok(info);
    }
    ensure!(
        name == key && approved == Some(&approval),
        "plugin_changed: inspect the selected package and supply its approval_sha256"
    );
    crate::permissions::revalidate(c, &authority)?;
    super::install(c, op, name, &from, Some(&digest_value), provenance)
}
