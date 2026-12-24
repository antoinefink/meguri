<!-- SPDX-License-Identifier: MIT -->
# Standalone distribution

The prepared `deploy/cloudflare` subdirectory is the self-hoster deployment
input. Its [DEPLOY.md](template/DEPLOY.md) covers Workers Free setup, app
connection, quotas and recovery. The deploy URL is supplied separately.
`tools/mg cloudflare-distribution` assembles and verifies the package in Docker.
It does not deploy or contact a Cloudflare account.

## Locked tooling

`tools/mg cloudflare-distribution resolve` resolves pinned npm tooling without
lifecycle scripts, audit or funding calls. Review the complete output, including
missing licenses and optional packages in `npm-inventory.json`. Adopt exactly
`package-lock.json`, `registry-verification.json` and `wrangler-notices.txt`
from the run's `resolved/` into `template/`. Never publish installed dependencies
or scratch output. Resolve does not edit the template.

`tools/mg cloudflare-distribution rust-resolve` generates the Rust lock in
scratch and warms the MG Cargo cache. Review and adopt its
`rust-resolved/Cargo.lock` into this distribution directory. Use
`tools/mg cloudflare-distribution selftest` after lock adoption. Assembly and
package checks compile locked and offline.

## Assemble and verify

Supply reviewed production Wasm without test controls, current browser assets
from an MG `sync-web-build` run, complete engine dependency notices and a flat
directory of nonempty `.txt` licenses including statically linked runtimes.
Artifact bytes alone cannot establish provenance or license completeness.

```sh
tools/mg cloudflare-distribution assemble \
  --wasm /absolute/checkout/build/worker/engine.wasm \
  --web-run /absolute/checkout/build/mg/sync-web-build/RUN \
  --engine-notices /absolute/checkout/build/worker/dependency-notices.txt \
  --engine-licenses /absolute/checkout/build/worker/licenses \
  --module service.mjs \
  --module operator.mjs
```

Use normal, non-symlink absolute paths within this checkout's `build/` and keep
inputs quiescent. The web run includes `dist/`, `prepared/assets.json`,
`runtime-notices.txt` and `dependency-notices.txt`. Include the complete production
Worker module graph, including `service.mjs` and operator initialization.
The assembler includes entry and storage modules and copies Wasm beside them.

Assembly first checks the original full dist bytes against `assets.json` and
requires each JS to start with exactly `/*!\nSPDX-License-Identifier: MIT\n`,
then `web-third-party.txt`, `\n`, `web-runtime.txt`, and `\n*/`. Only this shared
prefix is replaced by a short pointer to the retained sibling notices. The
remaining body is exact. `assets.json` remains the unchanged inventory of full
served bytes; provenance and checksums describe the compact package bytes.

The Rust generator pins `prepare-assets.mjs` and `wrangler.toml` with
`include_bytes!` alongside the existing controls. Wrangler's fixed local build
command reconstructs and checks every served SHA256 and length. First generation
publication uses one atomic rename of a fresh `mkdtemp` sibling to the ignored
`.wrangler-assets/public` directory. Later preparations assert the identical safe
inventory and exact byte matches, then reuse that generation without run-directory
litter. Different or unsafe output is preserved and refused with an instruction
to deploy upgrades from a fresh verified package directory. Only unpublished
staging created by the current invocation is cleaned up on failure. Package
inputs must remain quiescent; concurrent preparations in one directory are
unsupported. Package input paths, including the script, must not be symlinks;
only the invoked script's parent is canonicalized to allow host ancestors such
as macOS `/tmp`.

`npm-tools.validateBundle` independently reconstructs the full banner in memory
without importing or executing package modules. It also checks hardcoded reviewed
SHA256 pins for `prepare-assets.mjs` and `wrangler.toml`, independently of the
package's self-consistent provenance and checksums, before isolated dev and
browser checks execute package code. Intentional changes to either execution
input require independent review and literal-pin updates in `npm-tools.mjs`.
The offline browser validator needs only the existing `npm-tools.mjs` mount; do not mount or import the template
script there. The standalone Wrangler smoke run executes the approved copied
build script during dry-run and again during dev (verifying and reusing identical
output), then compares HTTPS responses to the original full-byte inventory.

For every deploy or dev invocation, always `cd` into the fresh verified standalone
package and run its local Wrangler there. Never invoke Wrangler via `--config`
from another working directory: its build command resolves relative to the
caller's working directory. Use a separate fresh verified package for each
upgrade or rollback; preserve the previous package and its generated output.

Assembly records package bytes in provenance and checksums. Verification uses a
standalone scratch copy without checkout, credentials, host ports or outbound
network. Check Wrangler dry-run and local HTTPS behavior with fresh storage.
Require health JSON, `/api/status` with
`{"data":{"setup_required":true,"deployment":"cloudflare","passkeys":false}}`, exact browser
asset bytes, security headers and missing-route refusal. Unit fixtures cannot
replace this integration check. Inspect `verification/smoke.json` and logs.
Only the run's `product/` is a public package candidate. A failed run is not a
release.

Use `check` with the same inputs and
`--package /absolute/checkout/deploy/cloudflare` to verify an adopted package.
A package under `build/` is also accepted. After adoption, supply
`--source-revision FULL_ASSEMBLY_COMMIT`, which must be an ancestor of HEAD.
Check reconstructs the expected package and verifies a run-private copy.
Keep the public package pristine and establish its trusted digest independently.

Package verification does not establish hosted Free capacity, native app
acceptance or upgrade and recovery safety. Follow
[VERIFICATION.md](../VERIFICATION.md) for service and app evidence.
