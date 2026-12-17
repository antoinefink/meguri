<!-- SPDX-License-Identifier: MIT -->
# Cloudflare verification

Use MG jobs and synthetic collections in disposable installations. Production
behavior is defined by `worker/service.mjs`, the Rust APIs and app tests.
Keep test-only RPC fixtures and fault controls out of production artifacts.
Local workerd evidence does not establish a hosted Free deployment or guarantee
that a collection fits platform limits.

## Focused checks

Use `tools/mg sync-cloudflare-image` for the tooling image and
`tools/mg sync-cloudflare-resolve` for reviewed lock adoption. Run locked native
and Wasm checks through `tools/mg sync-cloudflare-check`, production compilation
through `tools/mg sync-cloudflare-build` and Rust suites through
`tools/mg sync-cloudflare-rust-test`.

Build the real browser assets through `tools/mg sync-web-build`, then supply its
absolute run directory to the service suite.

```sh
tools/mg sync-cloudflare-test --web-run /absolute/path/build/mg/sync-web-build/<run> [--diagnose]
```

Replace `<run>` with the actual run name and omit the brackets. The optional
`--diagnose` flag retains local sanitized diagnostics. Preserve failures and
receipts. Apply the repository's isolated rerun policy to loaded-host failures.

## Coverage to assess

- Fresh setup reports `data.setup_required=true` and `data.deployment="cloudflare"`
  at `/api/status`. Claim consumes setup permanently and binds the HTTPS origin.
  Login is separate. Check Origin, cookies, framing, rejection paths, exact
  navigation assets and the real browser API client.
- Exercise native full, normal and media synchronization, exact integer and
  opaque-byte preservation, interrupted transfers, concurrent publication,
  stale authority, password admission, revocation and restart behavior.
- Check Browse conflicts, account isolation, recovery-point retention, safety
  restore, corrupt live-state recovery, media ownership, quota refusal and
  reset/deletion reclamation. Verify rollback across metadata and blocks.
- Check optional MCP disabled by default, explicit origin and opt-in consent,
  scoped access, replay revocation, expired staging, export capacity,
  cancellation, short streams, actual backpressure and stall expiry. Verify
  external storage and URL imports remain disabled.
- Rehearse private operator closure, closed status/setup/maintenance, recovery,
  explicit reopen, multi-account credential revocation, nonce replay, interrupted
  preparation and publication failure. Recovery events must reveal no secrets.
- Run affected native shared-module suites and actual Meguri app workflows.
  Synthetic HTTP clients alone do not establish native app behavior. Confirm
  sign-in, explicit collection choice, review exchange, media and cold reopen
  on two disposable clients without contacting AnkiWeb.

## Release evidence

Verify the prepared standalone `deploy/cloudflare` package with the
[distribution workflow](distribution/INTEGRATION.md). Rehearse compatible upgrade
and rollback while retaining the Durable Object identity, namespace, secret and
origin. Rehearse recovery without relying on a live SQLite copy or an untested
provider restore route.

Measure Worker CPU and isolate memory, Durable Object storage and SQL row
counts, request consumption and temporary-copy headroom on representative
smaller synthetic collections. Protocol ceilings are refusal bounds, not measured
Free capacity. Record test scope, artifact identity and limits of each result.
Require independent content, privacy, provenance and similarity review under
the repository process. This document records verification guidance, not a
passing test result or hosted acceptance.
