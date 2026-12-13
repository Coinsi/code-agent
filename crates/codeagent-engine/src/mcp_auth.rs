//! Pre-registered public MCP client. No credentials in TOML, URLs, command arguments,
//! debug output or the model's request. Each grant is scoped to one server and resource.
use crate::local_state::{acquire, atomic, clean_leaf, digest, directory, lock};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use codeagent_config::{McpOauth, McpServer, ResolvedConfig};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(12);
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn secret() -> String {
    let mut buf = Vec::with_capacity(32);
    for _ in 0..2 {
        buf.extend_from_slice(Uuid::new_v4().as_bytes())
    }
    B64.encode(buf)
}
fn http() -> Result<Client> {
    Ok(Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(WAIT)
        .build()?)
}
async fn body(mut response: reqwest::Response) -> Result<Value> {
    ensure!(
        response.status().is_success(),
        "oauth_http_error: status {}",
        response.status().as_u16()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("oauth_network_error"))?
    {
        ensure!(
            bytes.len() + chunk.len() <= 65536,
            "oauth_response_too_large"
        );
        bytes.extend(chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid OAuth response"))
}
fn text<'a>(v: &'a Value, name: &str) -> Result<&'a str> {
    v[name]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 16384 && !s.chars().any(char::is_control))
        .with_context(|| format!("missing or invalid OAuth field {name}"))
}
#[derive(Deserialize, Serialize)]
struct Grant {
    scope_key: String,
    access: String,
    refresh: Option<String>,
    expires_at: i64,
}
#[cfg(windows)]
pub(crate) fn protect(bytes: &[u8], key: &str, decrypt: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let blob = |v: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: v.len() as u32,
        pbData: v.as_ptr().cast_mut(),
    };
    let source = blob(bytes);
    let entropy = blob(key.as_bytes());
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI borrows both input slices for the duration of this call and allocates
    // the result with LocalAlloc. Default user scope, no machine-wide key or prompt.
    unsafe {
        let ok = if decrypt {
            CryptUnprotectData(
                &source,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptProtectData(
                &source,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        ensure!(
            ok != 0 && !output.pbData.is_null(),
            "oauth_vault_error: Windows user protection unavailable"
        );
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(v)
    }
}
#[cfg(unix)]
pub(crate) fn protect(bytes: &[u8], _: &str, _: bool) -> Result<Vec<u8>> {
    // NamedTempFile is created exclusively with mode 0600. Verify permissions on reads.
    Ok(bytes.to_vec())
}
struct Vault {
    dir: PathBuf,
    path: PathBuf,
    key: String,
}
impl Vault {
    fn new(c: &ResolvedConfig, name: &str, server: &McpServer) -> Result<Self> {
        let key = digest(&serde_json::to_vec(&(name, &server.url, &server.oauth))?);
        let dir = directory(&c.home, "mcp-authorizations")?;
        let path = dir.join(format!("{key}.grant"));
        clean_leaf(&path)?;
        Ok(Self { dir, path, key })
    }
    fn load(&self) -> Result<Option<Grant>> {
        if !self.path.try_exists()? {
            return Ok(None);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                std::fs::symlink_metadata(&self.path)?.permissions().mode() & 0o077 == 0,
                "oauth_vault_error: grant must be owner-only"
            );
        }
        let bytes = crate::workspace::bytes_file(&self.path, 128 << 10)?;
        let grant: Grant = serde_json::from_slice(&protect(&bytes, &self.key, true)?)
            .map_err(|_| anyhow::anyhow!("oauth_vault_error: invalid grant"))?;
        ensure!(
            grant.scope_key == self.key,
            "oauth_vault_error: grant scope mismatch"
        );
        Ok(Some(grant))
    }
    fn save(&self, grant: &Grant) -> Result<()> {
        atomic(
            &self.path,
            &protect(&serde_json::to_vec(grant)?, &self.key, false)?,
        )
    }
}
fn server<'a>(c: &'a ResolvedConfig, name: &str) -> Result<&'a McpServer> {
    c.config.mcp_servers.get(name).context("unknown MCP server")
}
fn enabled(c: &ResolvedConfig) -> Result<()> {
    ensure!(
        c.config.features.mcp
            && c.config.sandbox.network
            && c.config.tools.execution >= codeagent_config::ToolExecution::ReadOnly,
        "policy_denied: MCP and network access required"
    );
    ensure!(
        !c.home.starts_with(&c.cwd) && !c.cwd.starts_with(&c.home),
        "policy_denied: independent product home required for OAuth"
    );
    Ok(())
}
pub fn status(c: &ResolvedConfig, name: &str) -> Result<Value> {
    let srv = server(c, name)?;
    if let Some(key) = &srv.bearer_token_env {
        return Ok(
            json!({"kind":"environment","present":std::env::var_os(key).is_some_and(|v|!v.is_empty())}),
        );
    }
    let Some(o) = &srv.oauth else {
        return Ok(json!({"kind":"none"}));
    };
    let g = if c.home.join("mcp-authorizations").try_exists()? {
        Vault::new(c, name, srv)?.load()?
    } else {
        None
    };
    Ok(
        json!({"kind":"oauth","issuer":o.issuer,"scopes":o.scopes,"authorized":g.is_some(),
        "expired":g.as_ref().is_some_and(|t|t.expires_at<=now()),"refreshable":g.as_ref().is_some_and(|t|t.refresh.is_some()),
        "expires_at":g.map(|t|t.expires_at),"storage":if cfg!(windows){"dpapi"}else{"owner_only_file"}}),
    )
}
pub fn logout(c: &ResolvedConfig, name: &str) -> Result<Value> {
    let srv = server(c, name)?;
    ensure!(srv.oauth.is_some(), "not configured for OAuth");
    let v = Vault::new(c, name, srv)?;
    let _lease = lock(&v.dir, &v.key)?;
    clean_leaf(&v.path)?;
    if v.path.try_exists()? {
        std::fs::remove_file(&v.path)?;
    }
    Ok(json!({"authorized":false,"server":name,"remote_revocation":false}))
}
struct Metadata {
    authorization: Url,
    token: Url,
    resource: String,
}
async fn metadata(client: &Client, srv: &McpServer, o: &McpOauth) -> Result<Metadata> {
    let issuer = Url::parse(&o.issuer)?;
    let resource = Url::parse(srv.url.as_deref().context("missing MCP endpoint")?)?;
    let mut prm = resource.clone();
    prm.set_path(&format!(
        "/.well-known/oauth-protected-resource{}",
        resource.path().trim_end_matches('/')
    ));
    let mut r = client
        .get(prm.clone())
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("oauth_resource_metadata_unavailable"))?;
    if r.status().as_u16() == 404 && resource.path() != "/" {
        prm.set_path("/.well-known/oauth-protected-resource");
        r = client
            .get(prm)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("oauth_resource_metadata_unavailable"))?;
    }
    let m = body(r).await?;
    ensure!(
        Url::parse(text(&m, "resource")?)? == resource,
        "oauth_resource_mismatch"
    );
    ensure!(
        m["authorization_servers"]
            .as_array()
            .is_some_and(|a| a.iter().any(|i| i == &o.issuer)),
        "oauth_issuer_mismatch"
    );
    let mut path = issuer.clone();
    path.set_path(&format!(
        "/.well-known/oauth-authorization-server{}",
        issuer.path().trim_end_matches('/')
    ));
    let meta = body(
        client
            .get(path)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("oauth_server_metadata_unavailable"))?,
    )
    .await?;
    ensure!(meta["issuer"] == o.issuer, "oauth_issuer_mismatch");
    ensure!(
        meta["code_challenge_methods_supported"]
            .as_array()
            .is_some_and(|v| v.iter().any(|i| i == "S256")),
        "oauth_pkce_required"
    );
    let endpoint = |key| -> Result<Url> {
        let url = Url::parse(text(&meta, key)?)?;
        ensure!(
            url.origin() == issuer.origin()
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
                && url.query().is_none(),
            "oauth_endpoint_mismatch"
        );
        Ok(url)
    };
    Ok(Metadata {
        authorization: endpoint("authorization_endpoint")?,
        token: endpoint("token_endpoint")?,
        resource: resource.to_string(),
    })
}
async fn exchange<'a>(
    client: &Client,
    m: &'a Metadata,
    mut fields: Vec<(&'a str, &'a str)>,
    vault: &Vault,
    o: &'a McpOauth,
    prior: Option<&str>,
) -> Result<Grant> {
    fields.push(("client_id", o.client_id.as_str()));
    fields.push(("resource", m.resource.as_str()));
    let res = client
        .post(m.token.clone())
        .form(&fields)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("oauth_token_endpoint_unavailable"))?;
    let v = body(res).await?;
    ensure!(
        text(&v, "token_type")?.eq_ignore_ascii_case("bearer"),
        "unsupported OAuth token type"
    );
    if let Some(s) = v["scope"].as_str() {
        ensure!(
            s.split_whitespace()
                .all(|k| o.scopes.iter().any(|s| s == k)),
            "oauth_unrequested_scope"
        );
    }
    if let Some(aud) = v.get("resource") {
        ensure!(aud == &m.resource, "oauth_resource_mismatch");
    }
    let expires = if v.get("expires_in").is_some() {
        v["expires_in"]
            .as_i64()
            .filter(|n| *n > 0)
            .context("invalid token lifetime")?
    } else {
        3600
    };
    let access = text(&v, "access_token")?;
    ensure!(
        access.bytes().all(|b| b.is_ascii_graphic()),
        "invalid OAuth token"
    );
    let refresh = if v.get("refresh_token").is_some() {
        Some(text(&v, "refresh_token")?.to_owned())
    } else {
        prior.map(String::from)
    };
    let g = Grant {
        access: access.to_owned(),
        scope_key: vault.key.clone(),
        refresh,
        expires_at: now() + expires.min(31_536_000),
    };
    vault.save(&g)?;
    Ok(g)
}
pub(crate) async fn bearer(c: &ResolvedConfig, name: &str) -> Result<Option<String>> {
    let srv = server(c, name)?;
    if let Some(env) = &srv.bearer_token_env {
        return Ok(Some(
            std::env::var(env)
                .ok()
                .filter(|s| !s.is_empty())
                .context("MCP credential unavailable")?,
        ));
    }
    let Some(o) = &srv.oauth else { return Ok(None) };
    enabled(c)?;
    let vault = Vault::new(c, name, srv)?;
    let _lease = acquire(&vault.dir, &vault.key, WAIT).await?;
    let g = vault.load()?.context("oauth_login_required")?;
    if g.expires_at > now() {
        return Ok(Some(g.access));
    }
    let refresh = g
        .refresh
        .as_deref()
        .context("oauth_expired: login required")?;
    let client = http()?;
    let m = metadata(&client, srv, o).await?;
    Ok(Some(
        exchange(
            &client,
            &m,
            vec![("grant_type", "refresh_token"), ("refresh_token", refresh)],
            &vault,
            o,
            Some(refresh),
        )
        .await?
        .access,
    ))
}

async fn callback(
    listener: TcpListener,
    redirect: &Url,
    state: &str,
    issuer: &str,
) -> Result<String> {
    let host = format!("127.0.0.1:{}", listener.local_addr()?.port());
    for _ in 0..12 {
        let (mut socket, peer) = listener.accept().await?;
        if !peer.ip().is_loopback() {
            continue;
        }
        let read = async {
            let mut bytes = vec![0u8; 16384];
            let mut len = 0;
            while len < bytes.len() {
                let n = socket.read(&mut bytes[len..]).await?;
                if n == 0 {
                    break;
                }
                len += n;
                if bytes[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let s = std::str::from_utf8(&bytes[..len])?;
            let mut lines = s
                .split_once("\r\n\r\n")
                .context("missing head")?
                .0
                .split("\r\n");
            let path = lines
                .next()
                .and_then(|t| t.strip_prefix("GET "))
                .and_then(|t| t.strip_suffix(" HTTP/1.1"))
                .filter(|s| s.starts_with("/callback?"))
                .context("wrong request")?;
            let hosts: Vec<_> = lines
                .filter_map(|s| s.split_once(':'))
                .filter(|(k, _)| k.eq_ignore_ascii_case("host"))
                .collect();
            ensure!(
                hosts.len() == 1 && hosts[0].1.trim() == host,
                "invalid host"
            );
            let u = redirect.join(path)?;
            let mut query = std::collections::BTreeMap::new();
            for (k, v) in u.query_pairs() {
                ensure!(query.insert(k, v).is_none(), "duplicate field");
            }
            ensure!(
                query.get("state").is_some_and(|v| v == state),
                "invalid state"
            );
            ensure!(
                query.get("iss").is_none_or(|v| v == issuer),
                "invalid issuer"
            );
            if query.contains_key("error") {
                return Ok::<_, anyhow::Error>(None);
            }
            let code = query
                .get("code")
                .filter(|v| !v.is_empty() && v.len() <= 4096)
                .context("missing code")?;
            Ok(Some(code.to_string()))
        };
        let result = tokio::time::timeout(Duration::from_secs(2), read).await;
        let reply = if matches!(result, Ok(Ok(_))) {
            "200 OK"
        } else {
            "400 Bad Request"
        };
        let message = format!(
            "HTTP/1.1 {reply}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n请返回 CodeAgent 查看授权结果。"
        );
        let _ = tokio::time::timeout(Duration::from_secs(1), socket.write_all(message.as_bytes()))
            .await;
        if let Ok(Ok(result)) = result {
            return result.context("oauth_cancelled");
        }
    }
    bail!("oauth_invalid_callbacks")
}
pub struct Login {
    url: Url,
    listener: TcpListener,
    client: Client,
    verifier: String,
    state: String,
    redirect: Url,
    oauth: McpOauth,
    meta: Metadata,
    vault: Vault,
    config: ResolvedConfig,
    fingerprint: String,
    _lease: std::fs::File,
}
impl Login {
    pub async fn start(c: &ResolvedConfig, name: &str) -> Result<Self> {
        enabled(c)?;
        let srv = server(c, name)?;
        let o = srv.oauth.clone().context("not configured for OAuth")?;
        let vault = Vault::new(c, name, srv)?;
        let lease = lock(&vault.dir, &vault.key)?;
        let client = http()?;
        let meta = metadata(&client, srv, &o).await?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let redirect = Url::parse(&format!("http://{}/callback", listener.local_addr()?))?;
        let state = secret();
        let verifier = secret();
        let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
        let mut url = meta.authorization.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &o.client_id)
            .append_pair("redirect_uri", redirect.as_str())
            .append_pair("resource", &meta.resource)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        if !o.scopes.is_empty() {
            url.query_pairs_mut()
                .append_pair("scope", &o.scopes.join(" "));
        }
        Ok(Self {
            url,
            listener,
            client,
            redirect,
            state,
            verifier,
            oauth: o,
            meta,
            vault,
            config: c.clone(),
            fingerprint: crate::permissions::fingerprint(c)?,
            _lease: lease,
        })
    }
    pub fn url(&self) -> &str {
        self.url.as_str()
    }
    pub async fn wait(self, timeout: u64, stop: CancellationToken) -> Result<Value> {
        let wait = async {
            let code = callback(
                self.listener,
                &self.redirect,
                &self.state,
                &self.oauth.issuer,
            )
            .await?;
            crate::permissions::revalidate(&self.config, &self.fingerprint)?;
            let grant = exchange(
                &self.client,
                &self.meta,
                vec![
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("redirect_uri", self.redirect.as_str()),
                    ("code_verifier", &self.verifier),
                ],
                &self.vault,
                &self.oauth,
                None,
            )
            .await?;
            Ok(json!({"authorized":true,"expires_at":grant.expires_at}))
        };
        tokio::select! {
            biased;
            _=stop.cancelled()=>bail!("oauth_cancelled"),
            data=tokio::time::timeout(Duration::from_secs(timeout.clamp(1,600)),wait)=>data.context("oauth_timeout")?,
        }
    }
}
#[derive(Default, Clone)]
pub struct Logins(
    std::sync::Arc<
        std::sync::Mutex<std::collections::BTreeMap<String, (CancellationToken, Value)>>,
    >,
);
impl Logins {
    pub async fn begin(&self, c: &ResolvedConfig, name: &str) -> Result<Value> {
        let login = Login::start(c, name).await?;
        let url = login.url().to_string();
        let id = Uuid::new_v4().to_string();
        let stop = CancellationToken::new();
        {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if state.len() >= 32 {
                state.retain(|_, (_, v)| v["status"] == "pending");
            }
            ensure!(
                state.len() < 4
                    || state
                        .values()
                        .filter(|(_, v)| v["status"] == "pending")
                        .count()
                        < 4,
                "too many pending authorizations"
            );
            state.insert(id.clone(), (stop.clone(), json!({"status":"pending"})));
        }
        let pending = self.clone();
        let key = id.clone();
        tokio::spawn(async move {
            let outcome = match login.wait(180, stop).await {
                Ok(_) => json!({"status":"authorized"}),
                Err(e) => json!({"status":"failed","error":e.to_string()}),
            };
            let mut state = pending.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, row)) = state.get_mut(&key) {
                *row = outcome;
            }
        });
        Ok(json!({"id":id,"url":url}))
    }
    pub fn poll(&self, id: &str, cancel: bool) -> Result<Value> {
        let state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (stop, v) = state.get(id).context("oauth_request_expired")?;
        if cancel {
            stop.cancel();
        }
        Ok(v.clone())
    }
    pub fn shutdown(&self) {
        for (stop, _) in self.0.lock().unwrap_or_else(|e| e.into_inner()).values() {
            stop.cancel();
        }
    }
}
