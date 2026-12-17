# Cloudflare Sync follow-up review

Started 2026-12-17. The original batch base is 5b5c4d846. CF-consent started at
83554da4d, CF-assets at 99b28f1dd and CF-linux at 0abc76663. The additional
packaging safeguards started at 9e3766c8b.

- Antigravity found that a cross-site subresource could enter the OAuth
  consent flow and that runtime replacement could retire tickets during
  closed admission. Independent recheck confirmed both fixes. Cross-site
  clients must navigate a document. In-place replacement preserves closed
  state and retires old tickets before serving a reopened installation.
- sync-cloudflare-test 20261217T164104Z-5361 passed 199 Rust tests with one
  optional benchmark ignored and all 105 workerd tests. The release build
  20261217T164145Z-6819 and notices 20261217T164201Z-7956 use the same engine.
  cloudflare-provider 20261217T164621Z-16247 passed all six client phases
  against the guarded temporary installation. The 28 sync and 16 media
  requests used synthetic fixtures. The Worker, namespace and admission
  were removed. The host did not exercise the web asset binding.
- The first hosted similarity scan flagged the same shared license comment
  in two generated bundles. The packager stores the notices once and keeps
  both script bodies readable. Wrangler restores the complete original bytes
  offline. The original asset inventory and every served hash remain required.
  No similarity threshold, exclusion or exception changed.
- The initial hosted Worker job could not write the web image's font report.
  The Linux workflow now uses the same output ownership as the hosted server
  jobs. The independent workflow review verified both wrappers.
- Antigravity reviewed the new build command. Repeated preparation must reuse
  identical output and leave unexpected files alone. Run Wrangler from a
  fresh verified directory. Verify the approved configuration and script
  before execution, separately from package checksums.

## Standalone release

CF-package started at 44f3f1e81. Independent repository and platform
reviewers approved complete public snapshots, including the 70 session
records, with their original commits preserved. The web bodies reproduced
the prior licensed bytes exactly after reconstruction. Reviewers checked
both SHA-256 execution pins. The only scanner changes are whole-file public
hash admissions. The engine's SHA-256 is
b670cf88c965c77fff342b5eaef7fcda4ac41052f4ae6161e648603e3927cf36.

Distribution selftest 20261217T165234Z-24250, assembly 20261217T165357Z-28529
and reproduction 20261217T165419Z-29494 passed. The browser run
20261217T165422Z-29839 passed all eight checks. The 175 package files
correspond to the reviewed manifest. Its SHA-256 is
900fee787a8d0416c87a7272f33bbb930ac1caa3db6c433add6fa0a50c397311.

These are server-focused checks. The inherited full application gate remains
as recorded in the verification register.

## Hosted receipt verification

CF-receipts started at fd96e09d2. The hosted similarity job passed for the
revised package. Antigravity found missing receipt checks and a stale base
risk in the hosted workflow. The shared hosted helper now verifies job,
arguments and a passing result at the clean merge commit before the workflow
consumes the run directory. Independent review verified the merge parent,
receipt paths, public workflow contents and digest
60ccfc862d79b26550b77f5d639dfa35bd678b56cb6c7f5e8b2e3fa5cab7fc78.
The dedicated build retains its own pinned tooling and allows extra time
for cold Linux builds.

## Clean-cache rehearsal

CF-cold started at 2bc55a0ca. The next hosted run passed all 105 workerd
tests but failed the offline notice collector. A disposable checkout and
fresh Docker cache reproduced the failure in 20261217T171844Z-67390.
The target-specific fetch left out cfg_aliases 0.2.2, needed by cargo-about's
unfiltered metadata query. The locked fetch now caches every platform and
requires a complete offline metadata read. No registry access was added to
the notice collector. Resolve 20261217T171957Z-72755 and notices
20261217T172003Z-72745 passed. Build 20261217T171810Z-68793 and the regenerated
notices matched the reviewed release byte for byte. Distribution check
20261217T172029Z-74578 reproduced it from fresh web, engine and notice outputs.

CF-diagnostics started at 3ca942482. The independent reviewer found a stale
import in the optional scratch instrumentation. Both modules now require one
storage import and preserve the original bindings. The release is unchanged.
