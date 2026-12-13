//! Opt-in, offline removal of uninstalled, owned snapshots. A partial
//! removal never widens the approved file set and requires a new preview.
use super::*;
use crate::changes::install::{remove_empty, remove_owned};
use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    files: BTreeMap<String, String>,
    directories: BTreeSet<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preview {
    revision: String,
    issued: u64,
    nonce: uuid::Uuid,
}

pub fn retained(c: &ResolvedConfig) -> Result<Value> {
    ensure!(c.config.features.plugins, "feature_disabled: plugins");
    let Some(dir) = existing_shelf(c)? else {
        return Ok(json!([]));
    };
    let rows = state(&dir)?
        .into_iter()
        .filter(|(_, p)| p.active.is_none())
        .map(|(name, p)| json!({"name":name,"versions":p.hashes.len()}))
        .collect::<Vec<_>>();
    Ok(json!(rows))
}
fn collect(dir: &Path, name: &str, p: &Installed) -> Result<(Inventory, Inventory, usize)> {
    ensure!(
        p.active.is_none() && !p.enabled && !p.hashes.is_empty(),
        "package_not_retained: uninstall a locked package first"
    );
    let parent = checked_path(dir, Path::new(name), None)?;
    let mut actual = Inventory::default();
    let replay = p.cleanup.is_some();
    let mut baseline = p.cleanup.clone().unwrap_or_default();
    let mut bytes = 0;
    let mut found = BTreeSet::new();
    ensure!(
        p.hashes.len() <= 256,
        "too many package versions to clean up in one transaction"
    );
    for entry in fs::read_dir(&parent)? {
        let version = entry?.path();
        safe_entry(&version)?;
        let k = version
            .file_name()
            .and_then(|v| v.to_str())
            .context("invalid version")?;
        let pinned = p
            .hashes
            .get(k)
            .context("unmanaged_package_data: unexpected version or file")?;
        ensure!(
            uuid::Uuid::parse_str(k)?.to_string() == k && version.is_dir(),
            "invalid package version"
        );
        found.insert(k.to_string());
        let root = checked_path(&parent, Path::new(k), None)?;
        let mut snapshot = Snapshot::default();
        for child in fs::read_dir(&root)? {
            snapshot.take(&root, &child?.path(), None)?;
        }
        if !replay {
            ensure!(
                snapshot.fingerprint()? == *pinned,
                "plugin_integrity_error: modified or unmanaged files in {k}"
            );
        }
        bytes += snapshot.bytes;
        ensure!(bytes <= 1 << 30, "retained package exceeds 1 GiB");
        actual.directories.insert(k.to_owned());
        for sub in snapshot.directories {
            actual.directories.insert(format!("{k}/{sub}"));
        }
        for (path, sha) in snapshot.files {
            actual.files.insert(format!("{k}/{path}"), sha);
        }
    }
    if !replay {
        ensure!(
            found.len() == p.hashes.len(),
            "plugin_integrity_error: missing version, no cleanup started"
        );
        baseline = actual.clone();
    }
    let mut parents = BTreeSet::new();
    let mut version_map: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
    for (path, sha) in &baseline.files {
        let (k, rel) = path.split_once('/').context("invalid package inventory")?;
        ensure!(
            p.hashes.contains_key(k),
            "unknown version in cleanup receipt"
        );
        version_map.entry(k).or_default().insert(rel, sha);
        for parent in Path::new(path)
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            parents.insert(parent.to_string_lossy().replace('\\', "/"));
        }
    }
    for (id, hash) in &p.hashes {
        let files = version_map
            .get(id.as_str())
            .context("invalid version in cleanup receipt")?;
        ensure!(
            &digest(&serde_json::to_vec(files)?) == hash,
            "plugin_integrity_error: invalid cleanup receipt"
        );
    }
    // No directory, including an empty one created by the user, is
    // deletable merely because it lives underneath a package.
    ensure!(
        actual.directories.is_subset(&parents)
            && actual.directories.is_subset(&baseline.directories)
            && actual
                .files
                .iter()
                .all(|(path, sha)| baseline.files.get(path) == Some(sha)),
        "unmanaged_package_data: additional directories or modified files"
    );
    Ok((baseline, actual, bytes))
}

pub fn purge(c: &ResolvedConfig, name: &str, approve: Option<&str>) -> Result<Value> {
    ensure!(
        c.config.features.plugins && valid_key(name),
        "feature_disabled: plugins or invalid name"
    );
    ensure!(
        !c.config.policy.tool_denied("package") && !c.config.policy.tool_ask("package"),
        "policy_denied: package management"
    );
    let dir = existing_shelf(c)?.context("no retained packages")?;
    let _lease = lock(&dir, "registry")?;
    let registry = dir.join("registry.json");
    let ticket = dir.join(format!(".cleanup-{name}.json"));
    let mut db = state(&dir)?;
    let p = db.get(name).context("unknown retained package")?;
    let (baseline, actual, bytes) = collect(&dir, name, p)?;
    let revision = digest(&serde_json::to_vec(&(&dir, name, p, &actual))?);
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let count = actual.files.len();
    let versions = p.hashes.len();
    let Some(approve) = approve else {
        let card = Preview {
            nonce: uuid::Uuid::new_v4(),
            issued: now,
            revision,
        };
        let key = digest(&serde_json::to_vec(&card)?);
        let response = json!({"status":"preview","name":name,"versions":versions,"files":actual.files,
            "bytes":bytes,"directories":actual.directories,"approval_sha256":key,"expires_utc":now+600,
            "interrupted":p.cleanup.is_some(),"preserve_settings":true});
        ensure!(
            serde_json::to_vec(&response)?.len() <= 4 << 20,
            "cleanup preview exceeds 4 MiB"
        );
        save(&ticket, &card)?;
        return Ok(response);
    };
    let card: Preview = read(&ticket).context("approval_required: preview cleanup again")?;
    ensure!(
        card.revision == revision
            && (card.issued..card.issued.saturating_add(600)).contains(&now)
            && digest(&serde_json::to_vec(&card)?) == approve,
        "approval_required: stale cleanup preview"
    );
    remove_owned(&dir, &ticket, &digest(&serde_json::to_vec(&card)?))?;
    db.get_mut(name).context("unknown package")?.cleanup = Some(baseline);
    save(&registry, &db)?;
    let parent = dir.join(name);
    for (rel, sha) in &actual.files {
        remove_owned(&dir, &parent.join(rel), sha)
            .context("cleanup_interrupted: check files and preview again")?;
    }
    for rel in actual.directories.iter().rev() {
        remove_empty(&dir, &parent.join(rel))
            .context("cleanup_interrupted: directory not empty or locked")?;
    }
    ensure!(
        fs::read_dir(&parent)?.next().is_none(),
        "cleanup_interrupted: new data found"
    );
    db.remove(name);
    save(&registry, &db)?;
    let removed_parent = remove_empty(&dir, &parent).is_ok();
    Ok(
        json!({"status":"purged","name":name,"deleted":count,"bytes":bytes,"versions":versions,
        "preserve_settings":true,"removed_empty_parent":removed_parent}),
    )
}
