//! Explicit local adapters. The model never selects an interpreter, weights,
//! search scope or microphone. Only the operator's models.json is consulted.
use crate::{integrations, local_state::*, workspace};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

mod pool;
pub(crate) use pool::Pool;

const ADAPTER: &[u8] = include_bytes!("local_inference.py");

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Model {
    kind: String,
    python: PathBuf,
    directory: PathBuf,
    packages: Option<PathBuf>,
    #[serde(default)]
    cache: bool,
    #[serde(default)]
    keep_alive_secs: u64,
}
fn models(c: &ResolvedConfig) -> Result<BTreeMap<String, Model>> {
    integrations::host(c)?;
    let path = c.home.join("models.json");
    clean_leaf(&path)?;
    if !path.try_exists()? {
        return Ok(BTreeMap::new());
    }
    let map: BTreeMap<String, Model> =
        serde_json::from_slice(&workspace::bytes_file(&path, 65536)?)?;
    ensure!(
        map.len() <= 16
            && map.iter().all(|(k, v)| valid_key(k)
                && v.keep_alive_secs <= 600
                && matches!(v.kind.as_str(), "embedding" | "speech")),
        "invalid local model registry"
    );
    Ok(map)
}
pub fn list(c: &ResolvedConfig) -> Result<Vec<Value>> {
    Ok(models(c)?
        .into_iter()
        .map(|(name, m)| {
            json!({"name":name,"kind":m.kind,"cache":m.cache && m.kind=="embedding",
        "keep_alive_secs":m.keep_alive_secs,"available":m.python.is_file()&&m.directory.is_dir(),"remote":false})
        })
        .collect())
}
fn dependencies(c: &ResolvedConfig, name: &str, kind: &str) -> Result<(Model, String)> {
    let mut model = models(c)?
        .remove(name)
        .context("model_not_configured: check models.json")?;
    ensure!(model.kind == kind, "incorrect_model_kind");
    for file in [&mut model.python, &mut model.directory] {
        ensure!(
            file.is_absolute(),
            "model_dependency: absolute paths required"
        );
        let actual = file.canonicalize().context("model_dependency_missing")?;
        ensure!(
            !actual.starts_with(&c.cwd),
            "policy_denied: model dependencies must be outside the workspace"
        );
        *file = dunce::simplified(&actual).to_path_buf();
    }
    if let Some(packages) = &mut model.packages {
        ensure!(
            packages.is_absolute() && packages.is_dir(),
            "invalid local packages directory"
        );
        let real = packages.canonicalize()?;
        ensure!(
            !real.starts_with(&c.cwd),
            "policy_denied: local packages must be outside the workspace"
        );
        *packages = dunce::simplified(&real).to_path_buf();
    }
    ensure!(
        model.python.is_file() && model.directory.is_dir(),
        "invalid Python or model directory"
    );
    let mut hash = Sha256::new();
    hash.update(ADAPTER);
    hash.update(serde_json::to_vec(&model)?);
    let mut files = vec![model.python.clone()];
    let inputs: &[&str] = if kind == "embedding" {
        &["model_quantized.onnx", "tokenizer.json"]
    } else {
        &[
            "model.bin",
            "config.json",
            "tokenizer.json",
            "vocabulary.txt",
        ]
    };
    for rel in inputs {
        files.push(model.directory.join(rel));
    }
    for path in files {
        let real = path
            .canonicalize()
            .context("model_dependency: missing weights or tokenizer")?;
        ensure!(
            real.is_file() && !real.starts_with(&c.cwd),
            "invalid model resource"
        );
        let mut f = fs::File::open(real)?;
        hash.update(f.metadata()?.len().to_le_bytes());
        std::io::copy(&mut f, &mut hash)?;
    }
    Ok((model, format!("{:x}", hash.finalize())))
}
fn program(model: &Model, folder: &tempfile::TempDir) -> Result<integrations::Program> {
    fs::write(folder.path().join("adapter.py"), ADAPTER)?;
    let mut program = integrations::Program {
        command: model.python.clone(),
        args: vec![
            "-I".into(),
            "-B".into(),
            "adapter.py".into(),
            model.directory.to_string_lossy().into_owned(),
        ],
        origin: None,
    };
    if let Some(packages) = &model.packages {
        program.args.push(packages.to_string_lossy().into_owned());
    }
    Ok(program)
}
async fn infer(
    c: &ResolvedConfig,
    model: &Model,
    version: &str,
    args: Value,
    pool: Option<&Pool>,
) -> Result<Value> {
    if let Some(pool) = pool {
        if model.keep_alive_secs > 0 {
            return pool.infer(c, model, version, args).await;
        }
        pool.release().await?;
    }
    let folder = tempfile::tempdir()?;
    let program = program(model, &folder)?;
    let bytes =
        integrations::pipe(c, &program, folder.path(), &serde_json::to_vec(&args)?, 180).await?;
    serde_json::from_slice(&bytes).context("invalid local adapter response")
}
fn source(c: &ResolvedConfig, path: &Path, limit: usize) -> Result<Vec<u8>> {
    read_enabled(c)?;
    c.config.policy.check(path)?;
    let actual = workspace::checked_path(&c.cwd, path, Some(&c.home))?;
    c.config.policy.check(actual.strip_prefix(&c.cwd)?)?;
    workspace::bytes_file(&actual, limit)
}
fn unchanged(c: &ResolvedConfig, path: &Path, version: &str) -> Result<()> {
    ensure!(
        digest(&source(c, path, LIMIT)?) == version,
        "source_changed: repeat with the current file"
    );
    Ok(())
}
pub async fn transcribe(
    c: &ResolvedConfig,
    name: &str,
    path: &Path,
    language: Option<&str>,
    expected: Option<&str>,
) -> Result<Value> {
    speech(c, name, path, language, expected, None).await
}
pub(crate) async fn speech(
    c: &ResolvedConfig,
    name: &str,
    path: &Path,
    language: Option<&str>,
    expected: Option<&str>,
    pool: Option<&Pool>,
) -> Result<Value> {
    let started = Instant::now();
    let authority = crate::permissions::fingerprint(c)?;
    let raw = source(c, path, LIMIT)?;
    let version = digest(&raw);
    ensure!(expected.is_none_or(|v| v == version), "source_changed");
    ensure!(
        raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WAVE"),
        "invalid_audio: expected PCM WAV"
    );
    ensure!(language.is_none_or(|s|(2..=3).contains(&s.len())&&s.bytes().all(|b|b.is_ascii_lowercase())),"invalid language code");
    let (config, model) = dependencies(c, name, "speech")?;
    crate::permissions::revalidate(c, &authority)?;
    let mut report = infer(
        c,
        &config,
        &model,
        json!({"kind":"speech","language":language,"wav":STANDARD.encode(&raw)}),
        pool,
    )
    .await?;
    let words = argument(&report, "text")?;
    ensure!(
        !words.is_empty() && words.len() <= 65536 && report["segments"].is_array(),
        "no_speech_detected"
    );
    crate::permissions::revalidate(c, &authority)?;
    unchanged(c, path, &version)?;
    report["source"] = json!({"path":path,"sha256":version,"bytes":raw.len()});
    report["model"] = json!(name);
    report["model_sha256"] = json!(model);
    report["elapsed_ms"] = json!(started.elapsed().as_millis());
    report["cost_usd"] = Value::Null;
    report["remote"] = json!(false);
    Ok(report)
}

#[derive(Deserialize, Serialize)]
struct Cache {
    version: u8,
    model: String,
    vectors: BTreeMap<String, Vec<f32>>,
}
fn cache_path(c: &ResolvedConfig, name: &str) -> Result<PathBuf> {
    ensure!(valid_key(name), "invalid model name");
    Ok(directory(&root(c)?, "vectors")?.join(format!("{name}.json")))
}
pub fn clear(c: &ResolvedConfig, name: &str) -> Result<Value> {
    let path = cache_path(c, name)?;
    let _guard = lock(&root(c)?, "vectors")?;
    clean_leaf(&path)?;
    if path.try_exists()? {
        fs::remove_file(&path)?;
    }
    Ok(json!({"cleared":true,"model":name}))
}

struct Part {
    path: PathBuf,
    first: usize,
    last: usize,
    text: String,
    key: String,
}
fn split(path: &Path, text: &str, parts: &mut Vec<Part>) -> Result<()> {
    let mut block = String::new();
    let mut first = 0;
    let mut last = 0;
    let mut flush = |chunk: &mut String, first, last| -> Result<()> {
        if chunk.trim().is_empty() {
            chunk.clear();
            return Ok(());
        }
        ensure!(
            parts.len() < 256,
            "context_too_large: select fewer files or shorter documents (256 passages)"
        );
        parts.push(Part {
            path: path.to_path_buf(),
            first,
            last,
            key: digest(chunk.as_bytes()),
            text: std::mem::take(chunk),
        });
        Ok(())
    };
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() || block.len() + line.len() > 480 || i + 1 >= first + 8 {
            flush(&mut block, first, last)?;
        }
        if line.trim().is_empty() {
            continue;
        }
        if block.is_empty() {
            first = i + 1;
        }
        last = i + 1;
        if !block.is_empty() {
            block.push('\n');
        }
        for ch in line.chars() {
            if block.len() + ch.len_utf8() > 480 {
                flush(&mut block, first, last)?;
                first = last;
            }
            block.push(ch);
        }
    }
    flush(&mut block, first, last)
}
fn valid(q: &[f32]) -> bool {
    (32..=1536).contains(&q.len())
        && q.iter().all(|v| v.is_finite())
        && (0.98..1.02).contains(&q.iter().map(|v| v * v).sum::<f32>())
}

/// Compute transient scores for explicit project-note search. Never use
/// the on-disk workspace index, even when the file search model enables it.
pub(crate) async fn score_notes(
    c: &ResolvedConfig,
    name: &str,
    query: &str,
    rows: &[String],
    pool: Option<&Pool>,
) -> Result<Vec<f32>> {
    let authority = crate::permissions::fingerprint(c)?;
    let (config, model) = dependencies(c, name, "embedding")?;
    ensure!(rows.len() <= 64, "memory_limit");
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    // Bound by note count and byte size, not line count. Tiny lines must
    // not turn a single saved note into thousands of embedding requests.
    let mut texts = vec![query];
    let mut owners = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let mut todo = row.as_str();
        while !todo.is_empty() {
            ensure!(owners.len() < 256, "memory_limit: too many passages");
            let end = todo.floor_char_boundary(todo.len().min(420));
            texts.push(&todo[..end]);
            owners.push(index);
            todo = &todo[end..];
        }
    }
    crate::permissions::revalidate(c, &authority)?;
    let mut output = infer(
        c,
        &config,
        &model,
        json!({"kind":"embedding","texts":texts}),
        pool,
    )
    .await?;
    crate::permissions::revalidate(c, &authority)?;
    let vectors: Vec<Vec<f32>> = serde_json::from_value(output["vectors"].take())?;
    ensure!(
        vectors.len() == texts.len()
            && vectors
                .iter()
                .all(|v| valid(v) && v.len() == vectors[0].len()),
        "invalid embedding response"
    );
    let mut scores = vec![-1.0_f32; rows.len()];
    for (i, v) in owners.into_iter().zip(&vectors[1..]) {
        let score = v
            .iter()
            .zip(&vectors[0])
            .map(|(a, b)| a * b)
            .sum::<f32>()
            .clamp(-1., 1.);
        scores[i] = scores[i].max(score);
    }
    Ok(scores)
}

pub async fn search(
    c: &ResolvedConfig,
    name: &str,
    query: &str,
    paths: &[PathBuf],
    limit: usize,
) -> Result<Value> {
    embedding(c, name, query, paths, limit, None).await
}
pub(crate) async fn embedding(
    c: &ResolvedConfig,
    name: &str,
    query: &str,
    paths: &[PathBuf],
    limit: usize,
    pool: Option<&Pool>,
) -> Result<Value> {
    let started = Instant::now();
    let query = query.trim();
    let authority = crate::permissions::fingerprint(c)?;
    ensure!(c.config.features.search, "policy_denied: search disabled");
    ensure!(
        (1..=32).contains(&paths.len())
            && (1..=20).contains(&limit)
            && !query.is_empty()
            && query.len() <= 512,
        "expected a query and 1-32 files"
    );
    let mut versions = BTreeMap::new();
    let mut chunks = Vec::new();
    let mut size = 0;
    for path in paths {
        let raw = source(c, path, 256 << 10)?;
        size += raw.len();
        ensure!(
            size <= 1 << 20,
            "context_too_large: combined input exceeds 1 MiB"
        );
        ensure!(
            versions.insert(path.clone(), digest(&raw)).is_none(),
            "duplicate file"
        );
        let text = workspace::decode(&raw)?.0;
        split(path, &text, &mut chunks)?;
    }
    ensure!(!chunks.is_empty(), "no searchable passages");
    let (config, model) = dependencies(c, name, "embedding")?;
    let cache_path = cache_path(c, name)?;
    let _lease = lock(&root(c)?, "vectors")?;
    clean_leaf(&cache_path)?;
    let mut cache = Cache {
        version: 1,
        model: model.clone(),
        vectors: BTreeMap::new(),
    };
    if config.cache && cache_path.try_exists()? {
        let previous: Cache = read(&cache_path).context("invalid vector cache; clear it first")?;
        if previous.version == 1 && previous.model == model {
            cache = previous;
        }
    }
    let selected: BTreeSet<_> = chunks.iter().map(|ch| &ch.key).collect();
    cache
        .vectors
        .retain(|k, v| selected.contains(k) && valid(v));
    let reused = cache.vectors.len();
    let mut texts = vec![query];
    let mut missing = BTreeSet::new();
    let mut keys = Vec::new();
    for part in &chunks {
        if !cache.vectors.contains_key(&part.key) && missing.insert(&part.key) {
            texts.push(&part.text);
            keys.push(part.key.clone());
        }
    }
    crate::permissions::revalidate(c, &authority)?;
    let mut output = infer(
        c,
        &config,
        &model,
        json!({"kind":"embedding","texts":texts}),
        pool,
    )
    .await?;
    let mut vectors: Vec<Vec<f32>> = serde_json::from_value(output["vectors"].take())?;
    ensure!(
        vectors.len() == texts.len() && vectors.iter().all(|v| valid(v)),
        "invalid embedding response"
    );
    let embedding = vectors.remove(0);
    cache.vectors.extend(keys.into_iter().zip(vectors));
    let mut ranked = Vec::new();
    for ch in &chunks {
        let v = cache.vectors.get(&ch.key).context("missing embedding")?;
        ensure!(
            v.len() == embedding.len(),
            "incompatible embedding dimensions; clear cache"
        );
        let cosine = v
            .iter()
            .zip(&embedding)
            .map(|(a, b)| a * b)
            .sum::<f32>()
            .clamp(-1., 1.);
        let exact = ch.text.to_lowercase().contains(&query.to_lowercase());
        ranked.push((exact, cosine, ch));
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
    let results = ranked
        .into_iter()
        .take(limit)
        .map(|(exact, cosine, p)| {
            json!({
                "path":p.path,"sha256":versions.get(&p.path),"start":p.first,"end":p.last,
                "score":cosine,"exact":exact,"text":p.text
            })
        })
        .collect::<Vec<_>>();
    crate::permissions::revalidate(c, &authority)?;
    for (path, version) in &versions {
        unchanged(c, path, version)?;
    }
    if config.cache {
        save(&cache_path, &cache)?;
    }
    Ok(
        json!({"model":name,"model_sha256":model,"results":results,"files":versions.len(),
        "reused":output["reused"]==true,"keep_alive_secs":output["keep_alive_secs"],"passages":chunks.len(),"cached_passages":reused,"dimensions":embedding.len(),"runtime":output["runtime"],
        "remote":false,"cache":config.cache,"elapsed_ms":started.elapsed().as_millis(),"cost_usd":null}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiline_utf8_boundary_and_empty_blocks() -> Result<()> {
        let mut out = Vec::new();
        let text = format!("  \na\nb\n\n{}\nend", "界".repeat(300));
        split(Path::new("src.txt"), &text, &mut out)?;
        assert_eq!(out[0].text, "a\nb");
        assert_eq!((out[0].first, out[0].last), (2, 3));
        assert_eq!(out[1].text.chars().count(), 160);
        assert!(out.iter().all(|p| p.text.len() <= 480));
        assert_eq!(out.last().unwrap().last, 6);
        Ok(())
    }
}
