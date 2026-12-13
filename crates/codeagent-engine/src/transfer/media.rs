//! User-dispatched, single input media jobs. Optional HTTP providers must
//! support the CodeAgent v1 bounded async contract. No external output URLs.
use super::*;
use reqwest::{Client, RequestBuilder, Url};
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    output_type: String,
    timeout_secs: u64,
    accepts: Vec<String>,
    integration: Option<String>,
    gateway: Option<String>,
    token_env: Option<String>,
    max_microusd: Option<u64>,
    #[serde(default)]
    resources: Vec<PathBuf>,
}
pub(super) struct Run {
    profile: Profile,
    source: Vec<u8>,
    command: Option<executions::Spec>,
    name: String,
    gateway: Option<Url>,
    token: Option<String>,
    identity: String,
}
fn profiles(c: &ResolvedConfig) -> Result<BTreeMap<String, Profile>> {
    registry(c, "media.json")
}
fn endpoint(p: &Profile) -> Result<Option<Url>> {
    let Some(address) = &p.gateway else {
        ensure!(
            p.token_env.is_none() && p.max_microusd.is_none() && p.integration.is_some(),
            "invalid local converter settings"
        );
        return Ok(None);
    };
    ensure!(
        p.integration.is_none()
            && p.resources.is_empty()
            && p.max_microusd.is_some_and(|n| n <= 1_000_000_000),
        "set a maximum charge in millionths of a dollar for each hosted job"
    );
    let mut url = Url::parse(address)?;
    let local = url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    ensure!(
        (url.scheme() == "https" || local)
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && !url.cannot_be_a_base(),
        "media_endpoint: use a fixed HTTPS base URL or literal loopback"
    );
    if let Some(key) = &p.token_env {
        ensure!(
            key.starts_with("CODEAGENT_MEDIA_") && valid_key(key),
            "invalid media token variable"
        );
    }
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()))
    }
    Ok(Some(url))
}
fn output_name(mime: &str) -> Result<&'static str> {
    Ok(match mime {
        "text/plain" => "result.txt",
        "application/pdf" => "result.pdf",
        "application/json" => "result.json",
        "image/png" => "result.png",
        "image/jpeg" => "result.jpg",
        "image/webp" => "result.webp",
        "audio/wav" => "result.wav",
        "audio/mpeg" => "result.mp3",
        "video/mp4" => "result.mp4",
        "video/webm" => "result.webm",
        "application/zip" => "result.zip",
        _ => bail!("unsupported media output type"),
    })
}
fn ready(
    c: &ResolvedConfig,
    p: &Profile,
    verify: bool,
) -> Result<(Option<Url>, Option<executions::Spec>, String)> {
    ensure!(
        (1..=3600).contains(&p.timeout_secs)
            && !p.accepts.is_empty()
            && p.accepts.len() <= 32
            && p.accepts.iter().all(|x| x.len() <= 16 && valid_key(x)),
        "invalid media input extension list or timeout"
    );
    output_name(&p.output_type)?;
    let gateway = endpoint(p)?;
    let mut deps = Vec::new();
    let spec = if let Some(name) = &p.integration {
        let entry = integrations::program(c, name)?;
        let program = external(c, &entry.command)?;
        if verify {
            deps.push(fingerprint(&program)?);
        }
        ensure!(p.resources.len() <= 16, "too many dependencies");
        for path in &p.resources {
            let file = external(c, path)?;
            if verify {
                deps.push(fingerprint(&file)?);
            }
        }
        Some(executions::Spec {
            program: program.to_str().context("invalid converter path")?.into(),
            args: entry.args,
            timeout_secs: p.timeout_secs,
            input: Some(String::new()),
        })
    } else {
        if let Some(key) = &p.token_env {
            ensure!(
                c.config
                    .provider
                    .api_key_env
                    .as_ref()
                    .is_none_or(|name| !key.eq_ignore_ascii_case(name))
                    && c.config.mcp_servers.values().all(|m| m
                        .bearer_token_env
                        .as_ref()
                        .is_none_or(|name| !key.eq_ignore_ascii_case(name))),
                "policy_denied: media gateway requires a dedicated credential"
            );
            ensure!(
                std::env::var(key).is_ok_and(|s| !s.trim().is_empty()),
                "credential_missing: media token unavailable"
            )
        }
        None
    };
    let version = digest(&serde_json::to_vec(&json!([p, spec, deps]))?);
    Ok((gateway, spec, version))
}
pub(super) fn list(c: &ResolvedConfig) -> Result<Value> {
    let mut rows = Vec::new();
    for (name, p) in profiles(c)? {
        let check = ready(c, &p, false);
        rows.push(json!({"name":name,"host":endpoint(&p).ok().flatten().map(|v|v.origin().ascii_serialization()).unwrap_or_else(||"local".into()),
            "remote":p.gateway.is_some(),"accepts":p.accepts,"output_type":p.output_type,"available":check.is_ok(),
            "issue":check.err().map(|e|redact(&e.to_string()))}));
    }
    Ok(json!(rows))
}
pub(super) fn prepare(c: &ResolvedConfig, req: &Request) -> Result<(Backend, Value)> {
    let profile = profiles(c)?
        .remove(&req.name)
        .context("media_not_configured: check media.json")?;
    let ext = req
        .path
        .extension()
        .and_then(|v| v.to_str())
        .context("media extension required")?;
    ensure!(
        profile.accepts.iter().any(|v| v.eq_ignore_ascii_case(ext)),
        "media_input_not_accepted"
    );
    let (gateway, command, version) = ready(c, &profile, true)?;
    let token = profile.token_env.as_ref().map(std::env::var).transpose()?;
    let identity = token
        .as_ref()
        .map(|t| digest(t.as_bytes()))
        .unwrap_or_default();
    let source = input(
        c,
        &req.path,
        if gateway.is_some() { 8 << 20 } else { LIMIT },
    )?;
    ensure!(!source.is_empty(), "empty input file");
    let host = gateway.as_ref().map(|v| v.as_str()).unwrap_or("local");
    let preview = json!({"host":host,"dependency":profile.integration,"integration_sha256":version,
        "inputs":[{"name":req.path,"bytes":source.len(),"sha256":digest(&source)}],
        "output_type":profile.output_type,"timeout_secs":profile.timeout_secs,
        "outputs":[output_name(&profile.output_type)?],"charge_status":if gateway.is_some(){"not_submitted"}else{"local_unpriced"},
        "cost_limit_usd":profile.max_microusd.map(|x|x as f64/1_000_000.0)});
    Ok((
        Backend::Media(Box::new(Run {
            profile,
            token,
            identity,
            source,
            command,
            name: req.name.clone(),
            gateway,
        })),
        preview,
    ))
}
async fn json_response(request: RequestBuilder) -> Result<Value> {
    let mut response = request.send().await.context("media gateway unavailable")?;
    ensure!(
        response.status().is_success(),
        "gateway returned HTTP {}",
        response.status()
    );
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            data.len() + chunk.len() <= 23 << 20,
            "media response too large"
        );
        data.extend(chunk);
    }
    serde_json::from_slice(&data).context("invalid media gateway response")
}
impl Run {
    pub(super) fn identity(&self) -> &str {
        &self.identity
    }
    fn output(&self, data: Vec<u8>) -> Result<ResultSet> {
        let mime = &self.profile.output_type;
        ensure!(
            !data.is_empty()
                && data.len() <= LIMIT
                && (artifacts::kind(&data) == mime
                    || mime == "text/plain"
                        && std::str::from_utf8(&data).is_ok()
                        && !data.contains(&0)),
            "media_output_mismatch: unexpected format, empty or oversized data"
        );
        Ok(ResultSet {
            status: "completed".into(),
            outputs: vec![Output {
                name: output_name(mime)?.into(),
                bytes: data,
            }],
        })
    }
    async fn local(
        &self,
        c: &ResolvedConfig,
        job: &mut Job,
        spec: &executions::Spec,
    ) -> Result<ResultSet> {
        let temp = tempfile::tempdir()?;
        job.progress("converting", 30)?;
        let program = integrations::Program {
            command: spec.program.clone().into(),
            args: spec.args.clone(),
            origin: None,
        };
        tokio::select! {
            data=integrations::pipe(c,&program,
               temp.path(),&self.source,spec.timeout_secs+2)=>self.output(data?),
            state=job.interruption()=>Ok(ResultSet::end(state))
        }
    }

    async fn hosted(&self, job: &mut Job, base: &Url) -> Result<ResultSet> {
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(35))
            .build()?;
        let token = &self.token;
        let auth = |r: RequestBuilder| match token {
            Some(s) => r.bearer_auth(s),
            None => r,
        };
        let id = job.id.clone();
        let endpoint = base.join(&format!("jobs/{id}"))?;
        let cap = self
            .profile
            .max_microusd
            .context("missing maximum charge")?;
        let request = json!({"version":1,"id":id,"profile":self.name,"input_sha256":digest(&self.source),
            "base64":STANDARD.encode(&self.source),"output_type":self.profile.output_type,"max_microusd":cap});
        job.data["charge_status"] = json!("unknown");
        job.data["contact"] = json!("unconfirmed");
        job.progress("submitting", 10)?;
        let mut next = auth(http.post(base.join("jobs")?))
            .header("Idempotency-Key", &id)
            .json(&request);
        let mut last = 10;
        loop {
            let (v, stop) = tokio::select! {
                response=json_response(next)=> (response?,None),
                state=job.interruption()=>{
                    job.data["stop_requested"]=json!(state);
                    job.progress("cancelling",last)?;
                    let r=tokio::time::timeout(Duration::from_secs(4),json_response(auth(http.delete(endpoint.clone()))))
                        .await.context("remote cancellation unconfirmed")??;
                    (r,Some(state))
                }
            };
            ensure!(v["id"] == id && v["version"] == 1, "wrong media job id");
            let state = argument(&v, "status")?;
            if matches!(state, "queued" | "running") {
                ensure!(stop.is_none(), "remote cancellation unconfirmed");
                let progress = v["progress"].as_u64().unwrap_or(0).min(100);
                last = last.max(15 + ((progress * 70) / 100) as u8);
                job.progress(state, last)?;
                tokio::select! {
                    _=tokio::time::sleep(Duration::from_millis(600))=>{},
                    _=job.interruption()=>{}
                }
                next = auth(http.get(endpoint.clone()));
                continue;
            }
            ensure!(
                matches!(state, "completed" | "failed" | "cancelled"),
                "unknown media status"
            );
            job.data["contact"] = json!("confirmed");
            if let Some(cost) = v["microusd"].as_u64() {
                job.data["cost_usd"] = json!(cost as f64 / 1_000_000.0);
                if cost > cap {
                    job.data["charge_status"] = json!("disputed");
                    bail!(
                        "cost_exceeded: reported charge exceeded the user ceiling. Contact provider."
                    )
                }
                job.data["charge_status"] = json!("provider_reported");
            } else if state == "completed" {
                bail!("missing_usage: provider did not report charge")
            }
            if state != "completed" {
                if state == "failed" {
                    job.data["error"] = json!("gateway_reported_failure");
                }
                return Ok(ResultSet::end(if state == "cancelled" {
                    stop.unwrap_or(state)
                } else {
                    state
                }));
            }
            ensure!(
                v["output_type"] == self.profile.output_type,
                "unexpected provider type"
            );
            let data = STANDARD.decode(argument(&v, "base64")?)?;
            ensure!(v["sha256"] == digest(&data), "provider_checksum_mismatch");
            return self.output(data);
        }
    }
    pub(super) async fn execute(&self, c: &ResolvedConfig, job: &mut Job) -> Result<ResultSet> {
        match (&self.command, &self.gateway) {
            (Some(s), None) => self.local(c, job, s).await,
            (None, Some(endpoint)) => self.hosted(job, endpoint).await,
            _ => bail!("invalid media configuration"),
        }
    }
}
