// SPDX-License-Identifier: MIT
//! Deterministic, path-free distribution assembly. Inputs are reviewed build
//! artifacts, never a discovery root or an operator's installed application.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub type Result<T> = std::result::Result<T, String>;
pub type Files = BTreeMap<String, Vec<u8>>;
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_TOTAL: usize = 256 * 1024 * 1024;
const MAX_FILES: usize = 4096;
pub const WRANGLER: &str = "4.175.0";
pub const MINIFLARE: &str = "5.20261210.1";
pub const TEMPLATE_FILES: &[&str] = &[
    "wrangler.toml", "package.json", ".dev.vars.example", ".gitignore",
    "LICENSE", "DEPLOY.md", "package-lock.json", "wrangler-notices.txt",
    "registry-verification.json", "prepare-assets.mjs",
];

#[derive(Clone)]
pub struct Inputs {
    pub template: PathBuf,
    pub worker: PathBuf,
    pub wasm: PathBuf,
    pub web_run: PathBuf,
    pub web_third_party: PathBuf,
    pub engine_notices: PathBuf,
    pub engine_licenses: PathBuf,
    pub modules: Vec<String>,
    pub revision: String,
}

pub fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>()
}

fn require(ok: bool, message: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(message.into()) }
}

// Checking every ancestor also refuses a symlinked input root. Build inputs
// must remain quiescent during assembly/check; this is not a shared-UID vault.
fn no_links(path: &Path) -> Result<()> {
    require(path.is_absolute(), "expected an absolute input path")?;
    let mut prefix = PathBuf::new();
    for component in path.components() {
        require(!matches!(component, Component::ParentDir | Component::CurDir), "non-normal input path")?;
        prefix.push(component);
        let metadata = fs::symlink_metadata(&prefix).map_err(|_| "input unavailable")?;
        require(!metadata.file_type().is_symlink(), "symlink input refused")?;
    }
    Ok(())
}

pub fn read_file(path: &Path) -> Result<Vec<u8>> {
    no_links(path)?;
    let metadata = fs::symlink_metadata(path).map_err(|_| "input unavailable")?;
    require(metadata.is_file() && metadata.len() > 0 && metadata.len() <= MAX_FILE, "expected a bounded nonempty regular file")?;
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        require(metadata.nlink() == 1, "hardlinked input refused")?;
    }
    let bytes = fs::read(path).map_err(|_| "input read failed")?;
    require(bytes.len() as u64 == metadata.len(), "input changed during read")?;
    Ok(bytes)
}

fn json_file(path: &Path) -> Result<Value> {
    serde_json::from_slice(&read_file(path)?).map_err(|_| "invalid JSON input".into())
}

fn safe_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && name.len() <= 200
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-@".contains(&c))
}

fn walk(root: &Path, relative: &str, depth: usize, files: &mut BTreeSet<String>) -> Result<()> {
    require(depth <= 6, "directory nesting exceeds distribution limit")?;
    let directory = root.join(relative);
    no_links(&directory)?;
    let mut count = 0;
    for entry in fs::read_dir(directory).map_err(|_| "directory unavailable")? {
        let entry = entry.map_err(|_| "directory entry unavailable")?;
        let name = entry.file_name().into_string().map_err(|_| "non-UTF8 filename")?;
        require(safe_name(&name), "unsafe distribution filename")?;
        let name = if relative.is_empty() { name } else { format!("{relative}/{name}") };
        let kind = entry.file_type().map_err(|_| "file type unavailable")?;
        if kind.is_dir() {
            walk(root, &name, depth + 1, files)?;
        } else {
            require(kind.is_file(), "special file or symlink refused")?;
            files.insert(name);
            require(files.len() <= MAX_FILES, "too many distribution files")?;
        }
        count += 1;
    }
    require(count > 0, "empty distribution directory refused")
}

pub fn inventory(root: &Path) -> Result<BTreeSet<String>> {
    let mut files = BTreeSet::new();
    walk(root, "", 0, &mut files)?;
    Ok(files)
}

fn asset_name(path: &str) -> bool {
    if matches!(path, "/index.html" | "/card-frame.html") { return true; }
    let Some(name) = path.strip_prefix("/assets/") else { return false; };
    if !safe_name(name) || name.contains('@') || name.contains('/') || name.starts_with('.') { return false; }
    let Some((stem, ext)) = name.rsplit_once('.') else { return false; };
    if ext == "json" {
        return stem.strip_prefix("card-math-").is_some_and(hex_digest);
    }
    matches!(ext, "js" | "css" | "png" | "woff2") && stem.match_indices('-').any(|(at, _)| {
        at > 0 && stem.len() - at - 1 >= 8
            && stem[at + 1..].bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    })
}

fn hex_digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// No file/git/http dependencies, archive redirects or unpinned top-level tools.
pub fn validate_lock(lock: &Value, registry: &Value) -> Result<()> {
    require(lock["lockfileVersion"] == 3, "npm v3 lock required")?;
    let packages = lock["packages"].as_object().ok_or("lock packages missing")?;
    let pinned: Value = serde_json::from_str(include_str!("../template/package.json")).unwrap();
    require(packages.get("").is_some_and(|p| p["devDependencies"] == pinned["devDependencies"]), "lock root pin differs")?;
    for (path, package) in packages {
        if path.is_empty() { continue; }
        require(path.starts_with("node_modules/") && path.split('/').all(safe_name), "invalid npm package path")?;
        let resolved = package["resolved"].as_str().ok_or("registry archive missing")?;
        require(resolved.starts_with("https://registry.npmjs.org/")
            && !resolved.contains(['?', '#', '\\', '%']), "nonofficial npm archive")?;
        require(!resolved.contains("/../") && resolved.ends_with(".tgz"), "invalid npm archive")?;
        let integrity = package["integrity"].as_str().ok_or("npm integrity missing")?;
        require(integrity.starts_with("sha512-") && integrity.len() == 95
            && integrity[7..].bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c)), "SHA512 archive integrity required")?;
        require(package.get("link").is_none() && package.get("inBundle").is_none(), "linked or bundled npm entry refused")?;
        let version = package["version"].as_str().ok_or("npm version missing")?;
        require(!version.is_empty() && version.bytes().all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c)), "invalid npm version")?;
        if path.ends_with("/miniflare") { require(version == MINIFLARE, "nested Miniflare version differs")?; }
        if path.ends_with("/wrangler") { require(version == WRANGLER, "nested Wrangler version differs")?; }
    }
    require(packages.get("node_modules/wrangler").is_some_and(|p| p["version"] == WRANGLER), "Wrangler version differs")?;
    require(packages.get("node_modules/miniflare").is_some_and(|p| p["version"] == MINIFLARE), "Miniflare version differs")?;
    require(registry["schema"] == 1 && registry["registry"] == "https://registry.npmjs.org/", "registry evidence missing")?;
    for (name, version) in [("wrangler", WRANGLER), ("miniflare", MINIFLARE)] {
        let entry = &registry[name];
        let locked = &packages[&format!("node_modules/{name}")];
        require(entry["name"] == name && entry["version"] == version
            && entry["dist"]["integrity"] == locked["integrity"]
            && entry["dist"]["tarball"] == locked["resolved"], "registry and lock identity differ")?;
    }
    require(registry["wrangler"]["dependencies"]["miniflare"] == MINIFLARE, "official Wrangler Miniflare dependency differs")
}

fn insert(files: &mut Files, name: &str, bytes: Vec<u8>) -> Result<()> {
    require(files.insert(name.into(), bytes).is_none(), "duplicate output path")?;
    require(files.len() <= MAX_FILES && files.values().map(Vec::len).sum::<usize>() <= MAX_TOTAL, "distribution size exceeds limit")
}

pub fn assemble(inputs: &Inputs) -> Result<Files> {
    require(inputs.revision.len() == 40 && inputs.revision.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "full source revision required")?;
    let mut files = Files::new();
    for name in TEMPLATE_FILES {
        insert(&mut files, name, read_file(&inputs.template.join(name))?)?;
    }
    // Security-sensitive controls are fixed in the reviewed generator as well
    // as copied into the package. A template cannot introduce deploy hooks.
    for (name, expected) in [
        ("package.json", include_bytes!("../template/package.json").as_slice()),
        ("wrangler.toml", include_bytes!("../template/wrangler.toml").as_slice()),
        ("prepare-assets.mjs", include_bytes!("../template/prepare-assets.mjs").as_slice()),
        (".dev.vars.example", include_bytes!("../template/.dev.vars.example").as_slice()),
    ] {
        require(files[name] == expected, "template security control changed; rebuild reviewed generator")?;
    }
    validate_lock(&json_file(&inputs.template.join("package-lock.json"))?, &json_file(&inputs.template.join("registry-verification.json"))?)?;

    let mut modules = BTreeSet::from(["index.mjs".to_string(), "storage.mjs".to_string()]);
    for name in &inputs.modules {
        require(safe_name(name) && name.bytes().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
            && !name.contains('@') && name.ends_with(".mjs"), "reviewed module must be a flat .mjs filename")?;
        require(modules.insert(name.clone()), "duplicate Worker module")?;
    }
    for name in modules {
        let bytes = read_file(&inputs.worker.join(&name))?;
        require(std::str::from_utf8(&bytes).is_ok(), "Worker module is not UTF8")?;
        insert(&mut files, &format!("worker/{name}"), bytes)?;
    }
    let wasm = read_file(&inputs.wasm)?;
    require(wasm.starts_with(b"\0asm\x01\0\0\0"), "expected a version-1 Wasm module")?;
    insert(&mut files, "worker/engine.wasm", wasm)?;
    for (target, source) in [
        ("notices/web-runtime.txt", inputs.web_run.join("runtime-notices.txt")),
        ("notices/web-dependencies.txt", inputs.web_run.join("dependency-notices.txt")),
        ("notices/web-third-party.txt", inputs.web_third_party.clone()),
        ("notices/engine-dependencies.txt", inputs.engine_notices.clone()),
    ] { insert(&mut files, target, read_file(&source)?)?; }
    for name in inventory(&inputs.engine_licenses)? {
        require(!name.contains('/') && !name.contains('@')
            && name.bytes().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
            && name.ends_with(".txt"), "engine licenses must be reviewed flat .txt files")?;
        insert(&mut files, &format!("licenses/{name}"), read_file(&inputs.engine_licenses.join(&name))?)?;
    }

    let raw = read_file(&inputs.web_run.join("prepared/assets.json"))?;
    let assets: Value = serde_json::from_slice(&raw).map_err(|_| "invalid prepared assets JSON")?;
    let assets = assets.as_array().ok_or("prepared assets must be an array")?;
    require(!assets.is_empty() && assets.len() < MAX_FILES, "invalid prepared asset count")?;
    let mut expected = BTreeSet::new();
    let mut scripts = 0;
    let banner = [b"/*!\nSPDX-License-Identifier: MIT\n".as_slice(),
        files["notices/web-third-party.txt"].as_slice(), b"\n",
        files["notices/web-runtime.txt"].as_slice(), b"\n*/"].concat();
    let pointer = b"/*! SPDX-License-Identifier: MIT; licenses: ../../notices/web-third-party.txt, ../../notices/web-runtime.txt */\n";
    for asset in assets {
        require(asset.as_object().is_some_and(|a| a.len() == 3), "unexpected prepared asset fields")?;
        let path = asset["path"].as_str().ok_or("asset path missing")?;
        require(asset_name(path), "asset path outside strict web build allowlist")?;
        let relative = &path[1..];
        require(expected.insert(relative.to_string()), "duplicate prepared asset")?;
        let mut bytes = read_file(&inputs.web_run.join("dist").join(relative))?;
        let digest = asset["sha256"].as_str().ok_or("asset digest missing")?;
        require(hex_digest(digest) && hash(&bytes) == digest && asset["bytes"].as_u64() == Some(bytes.len() as u64), "dist differs from prepared inventory")?;
        if path.ends_with(".js") {
            scripts += 1;
            require(bytes.starts_with(&banner), "web bundle lacks exact shared notice prefix")?;
            bytes = [pointer.as_slice(), &bytes[banner.len()..]].concat();
        }
        insert(&mut files, &format!("public/{relative}"), bytes)?;
    }
    require(expected.contains("index.html") && scripts > 0, "missing index or JavaScript")?;
    let mut actual = inventory(&inputs.web_run.join("dist"))?;
    // Vite's optional build metadata is inventoried (including link checks),
    // but never copied: only the prepared assets above enter the package.
    actual.remove(".vite/manifest.json");
    require(actual == expected, "dist has unlisted files")?;
    insert(&mut files, "assets.json", raw)?;

    let payload: BTreeMap<_, _> = files.iter().map(|(name, bytes)| (name.clone(), json!({"sha256":hash(bytes),"bytes":bytes.len()}))).collect();
    let manifest = json!({
        "schema": 1, "source_revision": inputs.revision,
        "generator": {"name":"meguri-cloudflare-distribution", "version":env!("CARGO_PKG_VERSION"),
            "sources": {
                "src/lib.rs":hash(include_bytes!("lib.rs")),
                "src/main.rs":hash(include_bytes!("main.rs")),
                "Cargo.toml":hash(include_bytes!("../Cargo.toml")),
                "Cargo.lock":hash(include_bytes!("../Cargo.lock")),
                "npm-tools.mjs":hash(include_bytes!("../npm-tools.mjs")),
                "verify.mjs":hash(include_bytes!("../verify.mjs"))
            }},
        "tools": {"wrangler":WRANGLER, "miniflare":MINIFLARE},
        "mapping": {"public":"MG sync-web-build dist; JS shared banner replaced by notice pointer", "worker/engine.wasm":"explicit reviewed Worker Wasm"},
        "files":payload
    });
    let mut bytes = serde_json::to_vec_pretty(&manifest).map_err(|_| "manifest encoding failed")?;
    bytes.push(b'\n');
    insert(&mut files, "provenance.json", bytes)?;
    let checksums = files.iter().map(|(name, bytes)| format!("{}  {name}\n", hash(bytes))).collect::<String>();
    insert(&mut files, "SHA256SUMS", checksums.into_bytes())?;
    Ok(files)
}

/// Refuse existing outputs. Interrupted assembly remains a failed candidate.
pub fn write_package(root: &Path, files: &Files) -> Result<()> {
    require(!root.exists(), "output already exists")?;
    no_links(root.parent().ok_or("output parent missing")?)?;
    fs::create_dir(root).map_err(|_| "cannot create output")?;
    for (name, bytes) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).map_err(|_| "cannot create output directory")?;
        fs::write(path, bytes).map_err(|_| "cannot write output")?;
    }
    check_package(root, files)
}

/// Exact comparison to reconstructed source inputs, including manifests and
/// config, rather than trusting checksums supplied by a copied package.
pub fn check_package(root: &Path, expected: &Files) -> Result<()> {
    require(inventory(root)? == expected.keys().cloned().collect(), "standalone package file allowlist differs")?;
    for (name, bytes) in expected {
        require(read_file(&root.join(name))? == *bytes, &format!("standalone bytes differ: {name}"))?;
    }
    Ok(())
}
