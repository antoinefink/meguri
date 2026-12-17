// SPDX-License-Identifier: MIT
use meguri_cloudflare_distribution::{Inputs, assemble, check_package, write_package};
use std::{collections::BTreeMap, path::PathBuf};

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().ok_or("expected assemble or check")?;
    if mode != "assemble" && mode != "check" { return Err("expected assemble or check".into()); }
    let mut flags = BTreeMap::new();
    let mut modules = Vec::new();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or("option requires a value")?;
        if flag == "--module" { modules.push(value); continue; }
        if !matches!(flag.as_str(), "--template" | "--worker" | "--wasm" | "--web-run" | "--web-third-party" | "--engine-notices" | "--engine-licenses" | "--revision" | "--out" | "--package") {
            return Err("unknown option".into());
        }
        if flags.insert(flag, value).is_some() { return Err("duplicate option".into()); }
    }
    let mut take = |key: &str| flags.remove(key).ok_or_else(|| format!("missing {key}"));
    let inputs = Inputs {
        template: PathBuf::from(take("--template")?), worker: PathBuf::from(take("--worker")?),
        wasm: PathBuf::from(take("--wasm")?), web_run: PathBuf::from(take("--web-run")?),
        web_third_party: PathBuf::from(take("--web-third-party")?),
        engine_notices: PathBuf::from(take("--engine-notices")?),
        engine_licenses: PathBuf::from(take("--engine-licenses")?),
        revision: take("--revision")?, modules,
    };
    let target = PathBuf::from(take(if mode == "assemble" { "--out" } else { "--package" })?);
    if !flags.is_empty() { return Err("unused option".into()); }
    let files = assemble(&inputs)?;
    if mode == "assemble" { write_package(&target, &files)?; }
    else { check_package(&target, &files)?; }
    println!("{mode}: verified {} files", files.len());
    Ok(())
}

fn main() {
    if let Err(message) = run() {
        eprintln!("cloudflare-distribution: {message}");
        std::process::exit(1);
    }
}
