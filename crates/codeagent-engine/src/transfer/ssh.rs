//! Send only explicitly named regular files. The remote shell sees a fixed
//! bootstrap, never a project path or an argument. The preset controls argv.
use super::*;

const WORKER: &[u8] = include_bytes!("remote_worker.py");
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Host {
    ssh: PathBuf,
    host: String,
    port: u16,
    user: String,
    identity: PathBuf,
    known_hosts: PathBuf,
    argv: Vec<String>,
    timeout_secs: u64,
    #[serde(default)]
    ports: BTreeSet<u16>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u8,
    inputs: Vec<String>,
    outputs: Vec<String>,
    forward: Option<Forward>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Forward {
    local: u16,
    remote: u16,
}
pub(super) struct Run {
    spec: executions::Spec,
    known_hosts: Vec<u8>,
    payload: Value,
    outputs: Vec<String>,
    identity: PathBuf,
    identity_digest: String,
}
fn portable(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 512
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && name.split('/').all(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && !p.ends_with([' ', '.'])
                && !workspace::private_component(p.as_ref())
                && !matches!(
                    p.to_ascii_lowercase().as_str(),
                    ".ssh"
                        | ".aws"
                        | ".gnupg"
                        | ".codeagent"
                        | ".env"
                        | ".netrc"
                        | ".npmrc"
                        | ".pypirc"
                        | ".env.local"
                )
                && !p.to_ascii_lowercase().starts_with(".env.")
                && !p.to_ascii_lowercase().ends_with(".pem")
        })
}
fn hosts(c: &ResolvedConfig) -> Result<BTreeMap<String, Host>> {
    registry(c, "runners.json")
}
pub(super) fn list(c: &ResolvedConfig) -> Result<Value> {
    Ok(json!(hosts(c)?.into_iter().map(|(name,host)|json!({"name":name,"host":format!("{}@{}:{}",host.user,host.host,host.port),
        "ports":host.ports,"available":([host.ssh,host.identity,host.known_hosts].iter().all(|p|external(c,p).is_ok()))})).collect::<Vec<_>>()))
}
pub(super) fn prepare(c: &ResolvedConfig, req: &Request) -> Result<(Backend, Value)> {
    let host = hosts(c)?
        .remove(&req.name)
        .context("runner_not_configured: check runners.json")?;
    ensure!(
        !host.host.is_empty()
            && host.host.len() <= 253
            && !host.host.starts_with('-')
            && host
                .host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            && host.port > 0
            && valid_key(&host.user)
            && !host.user.starts_with('-'),
        "invalid SSH host or account"
    );
    ensure!(
        !host.argv.is_empty()
            && host.argv.len() <= 128
            && host
                .argv
                .iter()
                .all(|a| a.len() <= 8192 && !a.contains('\0'))
            && host.argv.iter().map(String::len).sum::<usize>() <= 32 << 10
            && host.argv[0].starts_with('/')
            && (2..=3600).contains(&host.timeout_secs),
        "invalid remote command or timeout"
    );
    let ssh = external(c, &host.ssh)?;
    let identity = external(c, &host.identity)?;
    let known = external(c, &host.known_hosts)?;
    let keys = workspace::bytes_file(&known, 1 << 20)?;
    ensure!(
        !keys.is_empty() && fs::metadata(&identity)?.len() <= 64 << 10,
        "invalid host or identity file"
    );
    let identity_digest = fingerprint(&identity)?;
    let raw = input(c, &req.path, 64 << 10)?;
    let plan: Plan = serde_json::from_slice(&raw).context("invalid SSH plan")?;
    ensure!(
        plan.version == 1 && plan.inputs.len() <= 128 && plan.outputs.len() <= 32,
        "invalid SSH plan or file count"
    );
    let mut names = BTreeSet::new();
    let mut total = 0;
    let mut inputs = vec![];
    let mut view = vec![];
    for name in &plan.inputs {
        ensure!(
            portable(name) && names.insert(name.to_lowercase()),
            "path_denied: invalid, private or duplicate transfer path"
        );
        let data = input(c, Path::new(name), 8 << 20)?;
        total += data.len();
        ensure!(total <= 8 << 20, "transfer_too_large: at most 8 MiB input");
        let hash = digest(&data);
        inputs.push(json!({"name":name,"sha256":hash,"base64":STANDARD.encode(&data)}));
        view.push(json!({"name":name,"bytes":data.len(),"sha256":hash}));
    }
    names.clear();
    for name in &plan.outputs {
        ensure!(
            portable(name) && names.insert(name.to_lowercase()),
            "path_denied: invalid or duplicate output"
        );
    }
    let mut args: Vec<String> = [
        "-F",
        "none",
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "UserKnownHostsFile=known_hosts",
        "-o",
        "GlobalKnownHostsFile=none",
        "-o",
        "UpdateHostKeys=no",
        "-o",
        "ForwardAgent=no",
        "-o",
        "ForwardX11=no",
        "-o",
        "IdentitiesOnly=yes",
        "-o",
        "IdentityAgent=none",
        "-o",
        "PasswordAuthentication=no",
        "-o",
        "KbdInteractiveAuthentication=no",
        "-o",
        "PreferredAuthentications=publickey",
        "-o",
        "ConnectTimeout=12",
        "-o",
        "ServerAliveInterval=10",
        "-o",
        "ServerAliveCountMax=2",
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "PermitLocalCommand=no",
        "-i",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend([
        identity.to_str().context("invalid identity path")?.into(),
        "-p".into(),
        host.port.to_string(),
    ]);
    if let Some(f) = &plan.forward {
        ensure!(
            f.local >= 1024 && f.remote > 0 && host.ports.contains(&f.remote),
            "policy_denied: only an explicitly listed loopback destination and non-privileged local port can be forwarded"
        );
        args.extend([
            "-L".into(),
            format!("127.0.0.1:{}:127.0.0.1:{}", f.local, f.remote),
        ]);
    } else {
        args.extend(["-o".into(), "ClearAllForwardings=yes".into()]);
    }
    args.extend([
        "--".into(),
        format!("{}@{}", host.user, host.host),
        format!(
            "python3 -I -B -u -c \"import base64;exec(base64.b64decode('{}'))\"",
            STANDARD.encode(WORKER)
        ),
    ]);
    let spec = executions::Spec {
        program: ssh.to_str().context("invalid SSH executable path")?.into(),
        args,
        timeout_secs: host.timeout_secs,
        input: Some(String::new()),
    };
    let preview = json!({"host":format!("{}@{}:{}",host.user,host.host,host.port),"argv":host.argv.iter().map(|a|redact(a)).collect::<Vec<_>>(),
         "dependency":"OpenSSH, POSIX Python 3.9+","host_key_sha256":digest(&keys),"program_sha256":fingerprint(&ssh)?,
         "integration_sha256":digest(&serde_json::to_vec(&host)?),"worker_sha256":digest(WORKER),"plan_sha256":digest(&raw),
         "inputs":view,"outputs":plan.outputs,"bytes":total,"timeout_secs":host.timeout_secs,"forward":plan.forward,
         "credential":"dedicated key, no agent forwarding","execution":"temporary directory on trusted remote host","charge_status":"external_unknown"});
    let payload = json!({"inputs":inputs,"outputs":plan.outputs,"argv":host.argv,"seconds":host.timeout_secs});
    Ok((
        Backend::Ssh(Box::new(Run {
            spec,
            known_hosts: keys,
            payload,
            outputs: plan.outputs,
            identity,
            identity_digest,
        })),
        preview,
    ))
}

impl Run {
    pub(super) fn identity(&self) -> &str {
        &self.identity_digest
    }
    pub(super) async fn execute(mut self, c: &ResolvedConfig, job: &mut Job) -> Result<ResultSet> {
        job.progress("connecting", 10)?;
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join("known_hosts"), &self.known_hosts)?;
        ensure!(
            fingerprint(&self.identity)? == self.identity_digest,
            "approval_expired: SSH identity changed"
        );
        let mut env = integrations::env(c);
        env.retain(|name, _| {
            matches!(
                name.as_str(),
                "SYSTEMROOT"
                    | "WINDIR"
                    | "TEMP"
                    | "TMP"
                    | "LANG"
                    | "PATH"
                    | "PATHEXT"
                    | "PROGRAMDATA"
            )
        });
        let (mut tree, mut child) = executions::Tree::start_env(temp.path(), &self.spec, env)?;
        let mut stdin = child.stdin.take().context("SSH input unavailable")?;
        let stdout = child.stdout.take().context("SSH output unavailable")?;
        let stderr = child.stderr.take().context("SSH diagnostics unavailable")?;
        self.payload["id"] = json!(job.id);
        let mut request = serde_json::to_vec(&self.payload)?;
        request.push(b'\n');
        job.data["contact"] = json!("unconfirmed");
        job.progress("uploading", 20)?;
        let id = job.id.clone();
        let send = async {
            stdin.write_all(&request).await?;
            stdin.flush().await?;
            Ok::<_, anyhow::Error>(())
        };
        let (events_tx, mut rx) = tokio::sync::mpsc::channel::<()>(1);
        let read = async {
            let mut stdout = BufReader::new(stdout.take(LIMIT as u64 + 1));
            let mut line = Vec::new();
            let mut used = 0;
            for index in 0..2 {
                line.clear();
                used += stdout.read_until(b'\n', &mut line).await?;
                ensure!(
                    !line.is_empty() && used <= LIMIT,
                    "SSH worker missing response, unavailable or output too large"
                );
                let data: Value =
                    serde_json::from_slice(&line).context("invalid SSH worker response")?;
                ensure!(
                    data["version"] == 1 && data["id"] == id,
                    "wrong remote operation id"
                );
                if data["kind"] == "result" {
                    return Ok::<Value, anyhow::Error>(data);
                }
                ensure!(
                    index == 0 && data["kind"] == "started",
                    "invalid remote progress"
                );
                let _ = events_tx.send(()).await;
            }
            bail!("missing SSH result")
        };
        let collect = async {
            let waited = async {
                let status = child.wait().await?;
                tree.stop()?;
                Ok::<_, anyhow::Error>(status)
            };
            // A host key failure or authentication rejection is conclusive.
            // Other connection failures after dispatch have unknown effects.
            let (r, s, e) = tokio::join!(read, waited, crate::container::capture(stderr));
            Ok::<_, anyhow::Error>((r, s?, e?.0))
        };
        let stopped = tokio::select! {
            cause=job.interruption()=>Some(cause),
            _=send=>None,
        };
        tokio::pin!(collect);
        let mut cause = None;
        let mut marked = false;
        let (reply, status, diagnostic) = loop {
            let state = if let Some(s) = stopped {
                s
            } else {
                tokio::select! {
                    v=&mut collect=>break v?,
                    s=job.interruption()=>s,
                    msg=rx.recv(),if !marked=>{
                        marked=true;
                        if msg.is_some(){job.progress("running",45)?;}
                        continue;
                    }
                }
            };
            cause = Some(state);
            // Remote worker watches EOF on stdin and terminates its own group.
            // Do not report cancellation as confirmed without the final receipt.
            let _ = stdin.shutdown().await;
            drop(stdin);
            break tokio::time::timeout(Duration::from_secs(5), &mut collect)
                .await
                .context("remote outcome unknown: no cancellation acknowledgement")??;
        };
        if !status.success() {
            let reason = diagnostic.to_lowercase();
            if [
                "host key verification failed",
                "permission denied (publickey",
                "could not resolve hostname",
                "connection refused",
                "bad configuration option",
                "could not request local forwarding",
                "cannot listen to port",
            ]
            .iter()
            .any(|s| reason.contains(s))
            {
                job.data["contact"] = json!("not_started");
            }
            if let Some(state) = cause {
                job.data["stop_requested"] = json!(state);
            }
            bail!(
                "ssh_failed: {status} {}",
                redact(&diagnostic.chars().take(480).collect::<String>())
            );
        }
        let reply = reply?;
        let mut state = argument(&reply, "status")?.to_owned();
        ensure!(
            matches!(
                state.as_str(),
                "completed" | "failed" | "cancelled" | "timeout"
            ),
            "invalid remote status"
        );
        if let Some(cause) = cause {
            job.data["stop_requested"] = json!(cause);
            if state == "cancelled" {
                state = cause.into();
            }
        }
        job.data["contact"] = json!("confirmed");
        job.data["exit"] = reply["exit"].clone();
        if let Some(e) = reply["error"].as_str() {
            job.data["error"] = json!(redact(&e.chars().take(180).collect::<String>()));
        }
        for (i, key) in ["stdout", "stderr"].iter().enumerate() {
            if let Some(data) = reply[*key].as_str() {
                let raw = STANDARD.decode(data)?;
                ensure!(raw.len() <= 1 << 20, "remote log exceeds limit");
                let mut stream = json!({"text":redact(&String::from_utf8_lossy(&raw[..raw.len().min(8192)])),
                    "bytes":raw.len(),"truncated":reply["clipped"][i]==true||raw.len()>8192,"remote_limit":reply["clipped"][i]});
                if raw.len() > 8192 {
                    stream["artifact"] = json!(artifacts::publish(&root(c)?, &raw, "ssh", None)?);
                }
                job.data[*key] = stream;
            }
        }
        if state != "completed" {
            return Ok(ResultSet::end(&state));
        }
        ensure!(reply["exit"] == 0, "SSH command failed");
        let items = reply["outputs"].as_array().context("missing outputs")?;
        ensure!(items.len() == self.outputs.len(), "incomplete output set");
        let mut left: usize = 8 << 20;
        let mut outputs = vec![];
        for (name, item) in self.outputs.into_iter().zip(items) {
            let bytes = STANDARD.decode(argument(item, "base64")?)?;
            ensure!(
                name == item["name"] && bytes.len() <= left && digest(&bytes) == item["sha256"],
                "remote output path, size or hash mismatch"
            );
            left -= bytes.len();
            outputs.push(Output { name, bytes });
        }
        Ok(ResultSet {
            outputs,
            status: state,
        })
    }
}
