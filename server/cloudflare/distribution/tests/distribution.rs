// SPDX-License-Identifier: MIT
use meguri_cloudflare_distribution::{Files, Inputs, TEMPLATE_FILES, assemble, check_package, hash, validate_lock, write_package};
use serde_json::{Value, json};
use std::{fs, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture { root: PathBuf, inputs: Inputs }
fn put(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}
fn json_put(path: impl AsRef<Path>, value: &Value) { put(path, serde_json::to_vec_pretty(value).unwrap()); }

fn pins() -> (Value, Value) {
    let integrity = format!("sha512-{}==", "A".repeat(86));
    let mut packages = json!({"": {"devDependencies":{"wrangler":"4.175.0"}}});
    let mut registry = json!({"schema":1,"registry":"https://registry.npmjs.org/"});
    for (name, version) in [("wrangler", "4.175.0"), ("miniflare", "5.20261210.1")] {
        let dist = json!({"integrity":integrity,"tarball":format!("https://registry.npmjs.org/{name}/-/{name}-{version}.tgz")});
        packages[format!("node_modules/{name}")] = json!({"version":version,"resolved":dist["tarball"],"integrity":dist["integrity"]});
        registry[name] = json!({"name":name,"version":version,"dist":dist});
    }
    registry["wrangler"]["dependencies"] = json!({"miniflare":"5.20261210.1"});
    (json!({"lockfileVersion":3,"packages":packages}), registry)
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("mg-distribution-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&root).unwrap();
        let inputs = Inputs {
            template:root.join("template"), worker:root.join("worker"), wasm:root.join("engine.wasm"),
            web_run:root.join("web"), web_third_party:root.join("third-party.txt"),
            engine_notices:root.join("engine-notices.txt"), engine_licenses:root.join("engine-licenses"),
            modules:vec![], revision:"a".repeat(40),
        };
        for name in TEMPLATE_FILES {
            if ["package-lock.json", "registry-verification.json", "wrangler-notices.txt"].contains(name) { continue; }
            put(inputs.template.join(name), fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("template").join(name)).unwrap());
        }
        let (lock, registry) = pins();
        json_put(inputs.template.join("package-lock.json"), &lock);
        json_put(inputs.template.join("registry-verification.json"), &registry);
        put(inputs.template.join("wrangler-notices.txt"), "synthetic MIT tooling notice\n");
        put(inputs.worker.join("index.mjs"), "// SPDX-License-Identifier: MIT\nexport default {};\n");
        put(inputs.worker.join("storage.mjs"), "// SPDX-License-Identifier: MIT\nexport class Storage {}\n");
        put(&inputs.wasm, b"\0asm\x01\0\0\0");
        put(inputs.web_run.join("runtime-notices.txt"), "runtime license\n");
        put(inputs.web_run.join("dependency-notices.txt"), "dependency license\n");
        put(&inputs.web_third_party, "third-party license\n");
        put(&inputs.engine_notices, "engine dependency license\n");
        put(inputs.engine_licenses.join("MIT.txt"), "synthetic engine MIT text\n");
        let index = b"<html><script src='/assets/main-abcdefgh.js'></script></html>";
        let js = b"/*!\nSPDX-License-Identifier: MIT\nthird-party license\n\nruntime license\n\n*/ console.log('fixture');";
        put(inputs.web_run.join("dist/index.html"), index);
        put(inputs.web_run.join("dist/assets/main-abcdefgh.js"), js);
        put(inputs.web_run.join("dist/assets/lazy-ijklmnop.js"), js);
        let math = br#"{"notices":"synthetic MIT notice","components":{"tex-svg.js":"/* inert fixture */"}}"#;
        let math_path = format!("/assets/card-math-{}.json", hash(math));
        put(inputs.web_run.join(format!("dist{math_path}")), math);
        json_put(inputs.web_run.join("prepared/assets.json"), &json!([
            {"path":"/index.html","sha256":hash(index),"bytes":index.len()},
            {"path":"/assets/main-abcdefgh.js","sha256":hash(js),"bytes":js.len()},
            {"path":"/assets/lazy-ijklmnop.js","sha256":hash(js),"bytes":js.len()},
            {"path":math_path,"sha256":hash(math),"bytes":math.len()},
        ]));
        Self {root, inputs}
    }
    fn files(&self) -> Files { assemble(&self.inputs).unwrap() }
}
impl Drop for Fixture { fn drop(&mut self) { fs::remove_dir_all(&self.root).unwrap(); } }

#[test]
fn deterministic_standalone_has_only_logical_provenance_and_source_bound_checksums() {
    let f = Fixture::new();
    let files = f.files();
    assert_eq!(files, f.files());
    let product = f.root.join("product");
    write_package(&product, &files).unwrap();
    check_package(&product, &files).unwrap();
    assert!(write_package(&product, &files).is_err());
    let manifest: Value = serde_json::from_slice(&files["provenance.json"]).unwrap();
    assert_eq!(manifest["source_revision"], "a".repeat(40));
    assert!(!String::from_utf8_lossy(&files["provenance.json"]).contains(f.root.to_str().unwrap()));
    for (name, bytes) in &files {
        if name != "SHA256SUMS" {
            assert!(String::from_utf8_lossy(&files["SHA256SUMS"]).contains(&format!("{}  {name}\n", hash(bytes))));
        }
    }
    let assets: Value = serde_json::from_slice(&files["assets.json"]).unwrap();
    let full = fs::read(f.inputs.web_run.join("dist/assets/main-abcdefgh.js")).unwrap();
    for (index, name) in [(1, "main-abcdefgh.js"), (2, "lazy-ijklmnop.js")] {
        let compact = &files[&format!("public/assets/{name}")];
        assert_eq!(compact.as_slice(), b"/*! SPDX-License-Identifier: MIT; licenses: ../../notices/web-third-party.txt, ../../notices/web-runtime.txt */\n console.log('fixture');");
        assert_eq!(assets[index]["sha256"], hash(&full));
        assert_eq!(assets[index]["bytes"], full.len());
        assert_ne!(hash(compact), hash(&full));
    }
    let math_path = assets[3]["path"].as_str().unwrap();
    let math = fs::read(f.inputs.web_run.join(format!("dist{math_path}"))).unwrap();
    assert_eq!(files[&format!("public{math_path}")], math);
    assert_eq!(assets[3]["sha256"], hash(&math));
    assert_eq!(files["notices/web-runtime.txt"].as_slice(), b"runtime license\n");
    assert_eq!(files["notices/web-third-party.txt"].as_slice(), b"third-party license\n");
    assert_eq!(files["worker/engine.wasm"].as_slice(), b"\0asm\x01\0\0\0".as_slice());
    assert_eq!(files[".dev.vars.example"].as_slice(), include_bytes!("../template/.dev.vars.example").as_slice());
}

#[test]
fn tampering_and_extra_files_are_rejected_even_with_a_copied_manifest() {
    let f = Fixture::new();
    let files = f.files();
    let product = f.root.join("product");
    write_package(&product, &files).unwrap();
    put(product.join("unexpected.txt"), "unlisted file");
    assert!(check_package(&product, &files).is_err());
    fs::remove_file(product.join("unexpected.txt")).unwrap();
    put(product.join("wrangler.toml"), "main = '../outside.mjs'");
    assert!(check_package(&product, &files).is_err());
}

#[test]
fn optional_vite_manifest_is_never_shipped() {
    let f = Fixture::new();
    let expected = f.files();
    put(f.inputs.web_run.join("dist/.vite/manifest.json"), "{}");
    let files = f.files();
    assert_eq!(files, expected);
    let product = f.root.join("product");
    write_package(&product, &files).unwrap();
    assert!(!product.join("public/.vite").exists());
}

#[test]
fn web_inventory_binds_names_bytes_lengths_and_exact_dist_file_set() {
    for case in 0..7 {
        let f = Fixture::new();
        put(f.inputs.web_run.join("dist/.vite/manifest.json"), "{}");
        let manifest = f.inputs.web_run.join("prepared/assets.json");
        let mut assets: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        match case {
            0 => put(f.inputs.web_run.join("dist/index.html"), "changed"),
            1 => put(f.inputs.web_run.join("dist/assets/main-abcdefgh.js.map"), "map"),
            2 => { assets[0]["path"] = json!("/../escape"); json_put(manifest, &assets); }
            3 => { assets[0]["bytes"] = json!(1); json_put(manifest, &assets); }
            4 => put(f.inputs.web_run.join("dist/.vite/other.json"), "{}"),
            5 => {
                fs::rename(f.inputs.web_run.join("dist/assets/main-abcdefgh.js"),
                    f.inputs.web_run.join("dist/assets/m@in-abcdefgh.js")).unwrap();
                assets[1]["path"] = json!("/assets/m@in-abcdefgh.js");
                json_put(manifest, &assets);
            }
            _ => { let first=assets[0].clone(); assets.as_array_mut().unwrap().push(first); json_put(manifest, &assets); }
        }
        assert!(assemble(&f.inputs).is_err(), "case {case}");
    }
}

#[test]
fn missing_notices_and_wrong_wasm_or_template_controls_fail_closed() {
    for case in 0..6 {
        let f = Fixture::new();
        match case {
            0 => put(&f.inputs.wasm, "wrong Wasm"),
            1 => put(&f.inputs.engine_notices, ""),
            2 => put(f.inputs.template.join("package.json"), "{\"scripts\":{\"predeploy\":\"unsafe\"}}"),
            3 => put(f.inputs.web_run.join("runtime-notices.txt"), "not embedded in the bundle"),
            4 => put(f.inputs.template.join("prepare-assets.mjs"), "throw Error('unapproved');"),
            _ => put(f.inputs.template.join("wrangler.toml"), "[build]\ncommand = \"npm run build\""),
        }
        assert!(assemble(&f.inputs).is_err(), "case {case}");
    }
}

#[test]
fn only_explicit_extra_worker_modules_are_copied() {
    let mut f = Fixture::new();
    put(f.inputs.worker.join("reviewed.mjs"), "// SPDX-License-Identifier: MIT\nexport const reviewed = true;");
    put(f.inputs.worker.join("unreviewed.mjs"), "private local development helper");
    assert!(!f.files().contains_key("worker/reviewed.mjs"));
    f.inputs.modules.push("reviewed.mjs".into());
    let files=f.files();
    assert!(files.contains_key("worker/reviewed.mjs"));
    assert!(!files.contains_key("worker/unreviewed.mjs"));
    f.inputs.modules.push("../escape.mjs".into());
    assert!(assemble(&f.inputs).is_err());
}

#[test]
fn registry_evidence_must_match_exact_lock_identities() {
    let (lock, registry) = pins();
    validate_lock(&lock, &registry).unwrap();
    for case in 0..5 {
        let mut lock=lock.clone(); let mut registry=registry.clone();
        match case {
            0 => lock["packages"]["node_modules/miniflare"]["version"] = json!("0.0.0"),
            1 => lock["packages"]["node_modules/wrangler"]["resolved"] = json!("file:/tmp/local.tgz"),
            2 => lock["packages"]["node_modules/wrangler"]["integrity"] = json!("sha1-unsafe"),
            3 => registry["wrangler"]["dependencies"]["miniflare"] = json!("^5.0.0"),
            _ => registry["wrangler"]["dist"]["integrity"] = json!("wrong"),
        }
        assert!(validate_lock(&lock, &registry).is_err(), "case {case}");
    }
}

#[cfg(unix)]
#[test]
fn optional_vite_metadata_cannot_be_a_symlink() {
    use std::os::unix::fs::symlink;
    for directory_link in [false, true] {
        let f = Fixture::new();
        let metadata = f.inputs.web_run.join("dist/.vite");
        if directory_link {
            let target = f.root.join("vite-metadata");
            put(target.join("manifest.json"), "{}");
            symlink(target, metadata).unwrap();
        } else {
            let target = f.root.join("vite-manifest.json");
            put(&target, "{}");
            fs::create_dir(&metadata).unwrap();
            symlink(target, metadata.join("manifest.json")).unwrap();
        }
        assert!(assemble(&f.inputs).is_err());
    }
}

#[cfg(unix)]
#[test]
fn symlinks_hardlinks_and_symlinked_ancestors_are_refused() {
    use std::os::unix::fs::symlink;
    let mut f=Fixture::new();
    fs::rename(&f.inputs.wasm, f.root.join("real.wasm")).unwrap();
    symlink(f.root.join("real.wasm"), &f.inputs.wasm).unwrap();
    assert!(assemble(&f.inputs).is_err());
    fs::remove_file(&f.inputs.wasm).unwrap();
    fs::hard_link(f.root.join("real.wasm"), &f.inputs.wasm).unwrap();
    assert!(assemble(&f.inputs).is_err());
    fs::remove_file(&f.inputs.wasm).unwrap();
    fs::rename(f.root.join("real.wasm"), &f.inputs.wasm).unwrap();
    symlink(&f.inputs.web_run, f.root.join("alias")).unwrap();
    f.inputs.web_run=f.root.join("alias");
    assert!(assemble(&f.inputs).is_err());
}

#[test]
fn exact_banner_prefix_is_required_even_when_supplied_hashes_match() {
    for prefix in [" ", "/*runtime license\nthird-party license\n*/", "/*!\nSPDX-License-Identifier: MIT\n"] {
        let f = Fixture::new();
        let path = f.inputs.web_run.join("dist/assets/lazy-ijklmnop.js");
        let original = fs::read(&path).unwrap();
        let changed = [prefix.as_bytes(), original.as_slice()].concat();
        put(&path, &changed);
        let manifest = f.inputs.web_run.join("prepared/assets.json");
        let mut assets: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        assets[2]["sha256"] = json!(hash(&changed));
        assets[2]["bytes"] = json!(changed.len());
        json_put(manifest, &assets);
        assert!(assemble(&f.inputs).is_err());
    }
}
