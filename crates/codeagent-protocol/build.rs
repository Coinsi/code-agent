//! Bind the engine, command surface, UI assets and lockfiles to this build.
//! Do not include any local directories, environment values or wall-clock time.
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    let children = fs::read_dir(dir).expect("reading product sources");
    for entry in children {
        let entry = entry.expect("source entry");
        let path = entry.path();
        let ty = entry.file_type().expect("source type");
        if ty.is_dir() {
            if !matches!(
                entry.file_name().to_str(),
                Some("__pycache__" | "target" | "node_modules" | ".git")
            ) {
                collect(&path, files);
            }
        } else if matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("rs" | "toml" | "js" | "cjs" | "html" | "css" | "py" | "ttf")
        ) {
            assert!(ty.is_file(), "source paths must be regular files");
            files.push(path)
        }
    }
}
fn variable(name: &str, value: &str) {
    assert!(!value.contains(['\n', '\r']));
    println!("cargo::rustc-env=CODEAGENT_BUILD_{name}={value}");
}
fn main() {
    let here = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let root = here.parent().unwrap().parent().unwrap();
    let mut paths = Vec::new();
    for name in [
        ".cargo/config.toml",
        "Cargo.lock",
        "Cargo.toml",
        "config.example.toml",
        "config.schema.json",
        "rust-toolchain.toml",
        "upstream.lock.json",
        "crates",
    ] {
        println!("cargo::rerun-if-changed=../../{name}");
        let path = root.join(name);
        if name == "crates" {
            collect(&path, &mut paths);
        } else {
            paths.push(path)
        }
    }
    let mut entries = paths
        .into_iter()
        .map(|file| {
            let name = file
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            let bytes = fs::read(file).expect("read registered build input");
            (name, Sha256::digest(&bytes))
        })
        .collect::<Vec<_>>();
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut source = Sha256::new();
    variable("INPUTS", &entries.len().to_string());
    for (name, digest) in entries {
        source.update(name.as_bytes());
        source.update([0]);
        source.update(digest);
        if name == "Cargo.lock" {
            variable("LOCK", &format!("{digest:x}"));
        }
    }
    let compiler = Command::new(env::var_os("RUSTC").unwrap())
        .arg("-V")
        .output()
        .expect("query rustc version");
    assert!(compiler.status.success());
    variable(
        "COMPILER",
        String::from_utf8(compiler.stdout).unwrap().trim(),
    );
    variable("SOURCE", &format!("{:x}", source.finalize()));
    for key in ["HOST", "TARGET", "PROFILE"] {
        variable(key, &env::var(key).unwrap());
    }
}
