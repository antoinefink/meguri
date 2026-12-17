# Offline workerd diagnostics repair

Filtered fixer session, 2026-12-17; implementer role instructions read first.
Only reviewed Meguri source was used. No private/reference input, network,
build, test, dependency resolution, commit or README edit. The supplied baseline
is 12 passing Rust tests and 17 workerd cases returning 503; this session does
not establish a new runtime result.

`tools/mg sync-cloudflare-test --diagnose` runs the existing Rust and workerd
tests unchanged, offline with Docker `--network none`. It first builds and
checks the feature-free release artifact at `/out/engine.wasm`. A separate
optimized diagnostic profile/target directory supplies only the temporary
workerd runtime. No diagnostic Wasm is exported as a deployment artifact.
No new job was registered, so the existing tiers utility entry applies.

The nondefault `runtime-diagnostics` feature is refused without debug assertions.
It adds one `host.debug_site` import only to diagnostic Wasm. Numeric conversion
sites, safe SQLite error variants and extended codes, IO enum/OS codes, JSON
categories and failed opcode/status/literal error codes reach local TAP output.
The diagnostic panic hook emits compile-time file/line/column, without payload.
Production build checks reject the diagnostic import before copying its artifact.

Only scratch copies of `worker/index.mjs` and `worker/storage.mjs` receive catch
instrumentation and the extra host import. Startup errors are caught and
rethrown without changing failure behavior. Each distinct site/category emits
once, with a total cap. Known literal source errors and safe JS/Wasm stack
frames survive; unfamiliar platform messages are redacted to structural hints.
No raw error/cause, request, cookie, secret, token, SQL text/binding/result,
file identifier, protocol body or runtime state is logged. Rust error payloads
are never formatted. This is intentionally local evidence, with no external
service, deployment, credential mount or network access in the test container.

Source defects repaired:

- VFS reads at/beyond EOF now return SQLite's zero-filled SHORT_READ without
  calling the host with an out-of-range empty read. In particular, an empty
  metadata file must remain a valid first-open candidate; it must not become
  an IOERR_READ solely because SQLite probes beyond its current length.
- Explicitly initialize SQLite before locating/copying its default Wasm VFS;
  initialization/registration errors retain their extended numeric codes in
  diagnostic conversion reports.
- Separate worker binding update: the single tracked `storage.mjs` hunk passes
  an exact copied ArrayBuffer to `SqlStorage.exec`, whose binding contract
  accepts ArrayBuffer rather than Uint8Array. No tracked `index.mjs` change.
  Keep this runtime fix separate from scratch-only harness instrumentation
  when integrating with the worker hardening unit.

One source consistency pass only; all runtime claims remain unverified here.
Integrator: run `tools/mg sync-cloudflare-test --diagnose`, retain
`diagnostic-build.txt`, `diagnostic-engine.sha256`, `wasm-imports.txt` and
`workerd.tap`, and use the first actual diagnostic failure to guide further
repair. The same 17 test cases and assertions remain in place, including the
real idle wait. Independently review full changed contents and perform the
usual provenance/privacy/similarity checks before committing. No external
disclosure or new passing verification is claimed.
