# Cloudflare compilation and Docker jobs

Fixer session in the filtered runner, 2026-12-17. Seed U1 is original Meguri.
`roles/fixer.md` is absent; the process guide directs fixers to
`roles/implementer.md`, whose filtered-runner instructions were followed.
No forbidden sources, builds, tests, commits or README edits.

## Targeted changes

- Resolve the Compose dev tag without retained containers; pass that local tag
  to BuildKit and compare its immutable image ID before and after the build.
- Keep Docker contexts restricted to tooling definitions. Use writable workspace
  tmpfs above the Node volume, `/tmp` home/cache, clang with default ar, and
  project-specific Cargo volumes without host credentials. Restore host ownership
  on emitted files and locks, including failure exits.
- Add independent locked/offline native/Wasm checks and native-target library
  tests, with streamed and retained Cargo logs. Keep Rust tests before Wasm in
  the combined test job. Register all seven jobs as manual utilities.
- Add Docker rustfmt check/`--write` with edition 2024 and `skip_children=true`;
  its explicit inventory contains only Cloudflare Rust files.
- Preserve initial lock generation and allow explicit subsequent dependency
  additions through resolving Cargo metadata. Ordinary jobs remain offline and
  locked; native Rust jobs require no npm lock or install.
- Remove the redundant direct sqlite-wasm-rs pin and Wrangler CPU override.
  Remove the unused shared validation import and keep salted hashing internal
  to the native crypto facade rather than re-exporting it.

## Review and verification handoff

Source consistency review only. Compilation is unverified in this runner.
Integrator owns independent review and MG verification, lock adoption and
provenance/privacy/similarity evidence. No new dependency was added. Direct
pins were compared with `server/Cargo.toml`; Worker-only `crc32fast` is already
in the seed. Per the task's established resolution, rusqlite 0.41.1 provides
sqlite-wasm-rs 0.6.3 transitively; confirm the emitted graph when resolving.

The Worker retains its own Rust tests and portable shared notes/chunks tests;
no native-only test module requiring a new exclusion was found in the current
path-module inventory. The existing nested `objects/preservation.rs` is present.
`engine.rs` already places its monotonic import in Wasm module `host`, as do
the inspected file and normal-round imports. No changes were made to parallel
hardening's `worker/index.mjs`, `worker/storage.mjs`, `src/normal.rs`, `src/files.rs`
or native `server/src/collection/changes.rs`.

Suggested integrator sequence: `tools/mg sync-cloudflare-image`,
`tools/mg sync-cloudflare-resolve` (review both locks and metadata),
`tools/mg sync-cloudflare-format --write`, `tools/mg sync-cloudflare-check`,
`tools/mg sync-cloudflare-rust-test`, `tools/mg sync-cloudflare-build`, then
`tools/mg sync-cloudflare-test`. Formatting stays within Cloudflare; coordinate
with the parallel hardening unit before applying its formatting changes.

## Compiler-error follow-up

- Restored rusqlite 0.41.1 defaults, including `cache` and
  `ffi-sqlite-wasm-rs`, per the reviewed Cargo metadata supplied by the
  integrator. Neither lock was edited.
- Copy `.cargo` into the Docker working source so the Wasm maximum-memory
  flags apply. Keep the existing Node dependency-volume symlink and copy the
  native collection `schema.sql` alongside the generated Node fixtures.
- Give shared `objects.rs` an explicit `objects/preservation.rs` module path
  for native and Worker path-module compilation.
- Convert page counts and media sizes through checked signed SQL integers;
  reject negative stored media sizes as `storage_unavailable`.
- Make `harden` take `&mut Connection` for `progress_handler`, updating every
  caller, including the validation test.
- Source inspection confirms the engine monotonic import, normal-round clock
  and file FFI declarations all select Wasm import module `host`, matching
  `BlockRuntime`. Actual linked imports remain unverified.

Only a source consistency check was performed. No builds, tests, network or
commits were run; unused-import warnings were left outside this repair.
Integrator must run `tools/mg sync-cloudflare-check`,
`tools/mg sync-cloudflare-rust-test` and the affected native collection tests,
then the workerd job after dependency resolution. No test result or acceptance
is claimed. Final EOF cleanup removes excess trailing empty lines in new files.
