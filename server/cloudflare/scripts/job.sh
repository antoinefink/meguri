#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
set -euo pipefail
mode=${1:?MG mode required}
[ "$#" -eq 1 ]
[ "${MG_CLOUDFLARE_JOB:-}" = "$mode" ] || { echo 'Use tools/mg sync-cloudflare-<job>' >&2; exit 2; }
case "$mode" in resolve|fetch|check|build|rust-test|test|format) ;; *) exit 2 ;; esac
diagnose=${MG_CLOUDFLARE_DIAGNOSE:-0}
[[ "$diagnose" = 0 || "$diagnose" = 1 ]]
[ "$diagnose" = 0 ] || [ "$mode" = test ]
[[ ${MG_OUTPUT_UID:?} =~ ^[0-9]+$ && ${MG_OUTPUT_GID:?} =~ ^[0-9]+$ ]]
[ "$CARGO_HOME" = /cargo-home ] && [ "$CARGO_TARGET_DIR" = /cargo-target ]
[ "$(cd /source && pwd -P)" = /source ] && [ "$(cd /out && pwd -P)" = /out ]
rust_sources=()
if [ "$mode" = format ]; then
    mapfile -d '' -t rust_sources < <(find /source/src /source/examples -type f -name '*.rs' -print0)
fi
# Root owns Docker volumes, but emitted host files must stay editable.
finish() {
    local rc=$?
    trap - EXIT
    chown -R "$MG_OUTPUT_UID:$MG_OUTPUT_GID" /out || rc=1
    if [ "$mode" = resolve ]; then
        for lock in /source/Cargo.lock /source/package-lock.json; do
            [ ! -f "$lock" ] || chown "$MG_OUTPUT_UID:$MG_OUTPUT_GID" "$lock" || rc=1
        done
    elif [ "$mode" = format ] && [ "${MG_CLOUDFLARE_FORMAT_WRITE:-0}" = 1 ]; then
        chown "$MG_OUTPUT_UID:$MG_OUTPUT_GID" "${rust_sources[@]}" || rc=1
    fi
    exit "$rc"
}
trap finish EXIT
[ "$(rustc --version | cut -d' ' -f2)" = 1.99.0 ]
if [ "$mode" = format ]; then
    args=(--check)
    [ "${MG_CLOUDFLARE_FORMAT_WRITE:-0}" != 1 ] || args=()
    # Never follow #[path] declarations into shared native Rust.
    rustfmt --edition 2024 --config skip_children=true "${args[@]}" \
        "${rust_sources[@]}" 2>&1 | tee /out/rustfmt.txt
    exit 0
fi
export HOME=/tmp npm_config_cache=/tmp/npm-cache
export CC_wasm32_unknown_unknown=clang
# cc's default selection works with clang and the image's GNU ar.
unset AR_wasm32_unknown_unknown
cd /work/server/cloudflare
# node_modules is a volume below writable tmpfs, never a read-only source bind.
cp /source/Cargo.toml /source/package.json /source/rust-toolchain.toml .
for lock in Cargo.lock package-lock.json; do
    [ ! -f "/source/$lock" ] || cp "/source/$lock" .
done
cp -R /source/.cargo /source/src /source/examples /source/worker /source/tests .
log_command() {
    local name=$1; shift
    "$@" 2>&1 | tee "/out/$name"
}
wasm_target() {
    rustup target list --installed --toolchain 1.99.0 | grep -x wasm32-unknown-unknown
}
rust_tests() {
    log_command rust-tests.txt cargo test --locked --offline --lib
}
build_wasm() {
    wasm_target
    log_command wasm-build.txt cargo build --locked --offline --no-default-features --target wasm32-unknown-unknown --release --lib
    # Fail closed before publishing a production artifact with diagnostic imports.
    node --input-type=module - "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/meguri_sync_cloudflare.wasm" <<'JS'
import { readFileSync } from 'node:fs';
const module = new WebAssembly.Module(readFileSync(process.argv[2]));
if (WebAssembly.Module.imports(module).some(i => i.name === 'debug_site')) throw Error('diagnostic import in production Wasm');
JS
    cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/meguri_sync_cloudflare.wasm" /out/engine.wasm
    sha256sum /out/engine.wasm > /out/engine.sha256
}
case "$mode" in
  fetch)
    [ "$(node --version)" = v26.13.1 ]
    # cargo-about reads unfiltered metadata offline, so cache all lockfile platforms.
    cargo fetch --locked
    cargo metadata --format-version 1 --offline --locked >/dev/null
    npm ci --ignore-scripts --no-audit --no-fund
    cp package-lock.json node_modules/.meguri-package-lock.json
    ;;
  resolve)
    [ "$(node --version)" = v26.13.1 ]
    if [ ! -f Cargo.lock ]; then cargo generate-lockfile; fi
    # This explicit job may update an existing lock for newly declared deps.
    # Ordinary jobs stay locked and offline.
    cargo metadata --format-version 1 > /out/cargo-metadata.json
    npm install --package-lock-only --ignore-scripts --no-audit --no-fund
    npm ci --ignore-scripts --no-audit --no-fund
    cp package-lock.json node_modules/.meguri-package-lock.json
    cargo fetch --locked --target wasm32-unknown-unknown
    cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')"
    cargo tree --locked --offline --target wasm32-unknown-unknown > /out/wasm-dependencies.txt
    cp Cargo.lock package-lock.json /out/
    cp Cargo.lock package-lock.json /source/
    ;;
  check)
    rc=0
    log_command native-check.txt cargo check --locked --offline --lib || rc=$?
    # Retain both diagnostics even if one target fails; neither needs npm.
    if wasm_target; then
        log_command wasm-check.txt cargo check --locked --offline --target wasm32-unknown-unknown --lib || rc=$?
    else rc=1; fi
    exit "$rc"
    ;;
  rust-test) rust_tests ;;
  build) build_wasm ;;
  test)
    # Native feedback is available before Wasm/workerd compilation.
    rust_tests
    build_wasm
    [ "$(node --version)" = v26.13.1 ]
    cmp package-lock.json node_modules/.meguri-package-lock.json
    fixtures=$(mktemp -d /tmp/meguri-cloudflare-fixtures.XXXXXX)
    log_command fixtures-build.txt cargo run --locked --offline --example fixtures -- "$fixtures"
    cp /work/server/src/collection/schema.sql "$fixtures/schema.sql"
    cp /work/server/web/src/api.ts "$fixtures/api.ts"
    export MEGURI_CLOUDFLARE_WEB_ASSETS=/web-dist
    runtime=$(mktemp -d /tmp/meguri-cloudflare-runtime.XXXXXX)
    cp -R worker tests "$runtime/"
    cp /out/engine.wasm "$runtime/worker/engine.wasm"
    if [ "$diagnose" = 1 ]; then
        log_command diagnostic-build.txt cargo build --locked --offline --no-default-features \
            --features runtime-diagnostics --profile diagnostic --target wasm32-unknown-unknown \
            --target-dir "$CARGO_TARGET_DIR/diagnostic-only" --lib
        cp "$CARGO_TARGET_DIR/diagnostic-only/wasm32-unknown-unknown/diagnostic/meguri_sync_cloudflare.wasm" "$runtime/worker/engine.wasm"
        sha256sum "$runtime/worker/engine.wasm" > /out/diagnostic-engine.sha256
        # Patch ONLY the disposable runtime, never /source or the tracked worker.
        # Never stringify an error, its cause, SQL bindings/results or arbitrary
        # message/stack text. Keep literal source messages and safe stack frames.
        node --input-type=module - "$runtime" <<'JS'
import { readFileSync, writeFileSync } from 'node:fs';
const root = process.argv[2];
let index = readFileSync(`${root}/worker/index.mjs`, 'utf8');
let storage = readFileSync(`${root}/worker/storage.mjs`, 'utf8');
let service = readFileSync(`${root}/worker/service.mjs`, 'utf8');
let operator = readFileSync(`${root}/worker/operator.mjs`, 'utf8');
const literals = [...new Set([...`${index}\n${storage}\n${service}\n${operator}`.matchAll(/\bError\('([^'\n]*)'\)/g)].map(m => m[1]))];
const helper = `
// MG offline diagnostics: generated only in the scratch runtime.
const __mgLiterals = new Set(${JSON.stringify(literals)});
const __mgSeen = new Set();
function __mgPrint(key, text) {
  if (__mgSeen.size >= 128 || __mgSeen.has(key)) return;
  __mgSeen.add(key); console.error('[meguri-local] ' + text);
}
export function __mgDiagnostic(site, error) {
  const type = ['Error','TypeError','RangeError','RuntimeError','CompileError','LinkError'].includes(error?.name) ? error.name : 'Error';
  const message = typeof error?.message === 'string' ? error.message : '';
  // Unknown platform messages can interpolate values. Print only recognized
  // structural hints; never print their raw text, even in this offline job.
  const hints = ['ArrayBuffer','SqlStorageValue','WebAssembly','out of bounds','unreachable','no such table','syntax error','SQLITE_ERROR','SQLITE_IOERR','SQLITE_CANTOPEN','SQLITE_FULL'].filter(s => message.includes(s));
  const safe = __mgLiterals.has(message) ? message : 'redacted platform message; hints=' + hints.join(',');
  const frames = [];
  if (typeof error?.stack === 'string') for (const line of error.stack.split('\\n').slice(1)) {
    const js = line.match(/(?:^|[\\s/(])(?:worker\\/)?(index|storage|service|operator)\\.mjs:(\\d+):(\\d+)\\)?$/);
    const wasm = line.match(/wasm-function\\[\\d+\\]:(?:0x)?[0-9a-f]+/);
    if (js) frames.push(js[1] + '.mjs:' + js[2] + ':' + js[3]);
    else if (wasm) frames.push(wasm[0]);
    if (frames.length === 8) break;
  }
  __mgPrint(site + ':' + type + ':' + safe, site + ' ' + type + ': ' + safe + ' stack=' + frames.join(' <- '));
}
function __mgRust(message) {
  // Rust emits only enum tags, numeric codes/sites and compile-time paths.
  const allowed = /^(?:(?:sqlite site=\\d+:\\d+ kind=[a-z_]+ extended=-?\\d+)|(?:io site=\\d+:\\d+ kind=[A-Za-z]+ os=-?\\d+)|(?:json site=\\d+:\\d+ kind=(?:Io|Syntax|Data|Eof))|(?:opcode=\\d+ status=\\d+ code=[a-z_]{1,48})|(?:panic file=[A-Za-z0-9_./:-]+:\\d+:\\d+)|panic location=unknown)$/;
  if (allowed.test(message)) __mgPrint('rust:' + message, message);
}
`;
function replaceOnce(source, before, after) {
  if (source.split(before).length !== 2) throw Error('diagnostic patch anchor changed');
  return source.replace(before, after);
}
// Extend the existing import so isolated host tests still rewrite one storage
// module specifier when loading the coordinator through a data URL.
function extendStorageImport(source) {
  let imports = 0;
  const result = source.replace(/\bimport\s*\{([^}]+)\}\s*from\s*(['"])\.\/storage\.mjs\2;/g, (_, bindings, quote) => {
    imports++; return `import { ${bindings.trim()}, __mgDiagnostic } from ${quote}./storage.mjs${quote};`;
  });
  if (imports !== 1) throw Error('diagnostic storage import missing or ambiguous');
  return result;
}
function catches(source, file) {
  let count = 0;
  const result = source.replace(/\bcatch\s*(?:\(\s*([A-Za-z_$][\w$]*)\s*\))?\s*\{/g,
    (_, binding) => `catch (${binding ?? '__mgError'}) { __mgDiagnostic('${file}:catch:${++count}', ${binding ?? '__mgError'});`);
  if (!count) throw Error('diagnostic catches missing');
  return result;
}
index = catches(index, 'index'); storage = catches(storage, 'storage');
service = catches(service, 'service'); operator = catches(operator, 'operator');
index = extendStorageImport(index);
service = extendStorageImport(service);
operator = "import { __mgDiagnostic } from './storage.mjs';\n" + operator;
// Catch initialization and other exclusive failures at the method boundary.
// This does not depend on constructor formatting, import lists or alarm policy.
index += `
const __mgExclusive = MeguriInstallation.prototype.exclusive;
if (typeof __mgExclusive !== 'function') throw Error('diagnostic boundary missing');
MeguriInstallation.prototype.exclusive = async function (...args) {
  try { return await __mgExclusive.apply(this, args); }
  catch (error) { __mgDiagnostic('index:exclusive', error); throw error; }
};
`;
storage = replaceOnce(storage, 'this.instance = new WebAssembly.Instance(wasm, { host: {', `this.instance = new WebAssembly.Instance(wasm, { host: {
      debug_site: (p, n) => { if (n <= 512) __mgRust(decoder.decode(view(p, n))); },`);
writeFileSync(`${root}/worker/index.mjs`, index);
writeFileSync(`${root}/worker/storage.mjs`, storage + helper);
writeFileSync(`${root}/worker/service.mjs`, service);
writeFileSync(`${root}/worker/operator.mjs`, operator);
// Verify the scratch module expects the injected import; tests stay identical.
const module = new WebAssembly.Module(readFileSync(`${root}/worker/engine.wasm`));
if (!WebAssembly.Module.imports(module).some(i => i.module === 'host' && i.name === 'debug_site')) throw Error('diagnostic import missing');
JS
    fi
    ln -s /work/server/cloudflare/node_modules "$runtime/node_modules"
    export MEGURI_CLOUDFLARE_FIXTURES="$fixtures"
    export MEGURI_CLOUDFLARE_FIXTURE_HELPER="$CARGO_TARGET_DIR/debug/examples/fixtures"
    cd "$runtime"
    log_command wasm-imports.txt node --input-type=module -e '
      import { readFileSync } from "node:fs";
      const module = new WebAssembly.Module(readFileSync("worker/engine.wasm"));
      console.log(JSON.stringify(WebAssembly.Module.imports(module), null, 2));
    '
    log_command workerd.tap node --test --test-concurrency=1 --test-reporter=tap tests/*.test.mjs
    ;;
esac
