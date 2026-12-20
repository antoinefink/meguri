# Full sync performance and progress

Started 2026-12-20 from `43092758465b50a5f6296bb6690625143c8fc01c` on `full-sync-progress`. [PR #369](https://github.com/antoinefink/meguri/pull/369) covers [Meguri Sync](../../../../../specs/sync/meguri-provider.md) and [status strings](../../../../../specs/sync/status-strings.md).

## Scope

A full collection replacement establishes a new media baseline. Keep the fresh comparison, even when the schema change is small. The earlier diagnostics cannot attribute a long gap to an individual phase. These checks measure bounded work with synthetic data. They do not measure elapsed time on a user's device.

- `cc30548c8` publishes up to 128 cached registrations in one transaction. Recheck the journal, independent observations and file identity first. A newer edit wins. Interruptions retain the verified prefix and leave the folder eligible for another scan.
- `9d0695cea` and `73c19dc20` reuse an active setup download only with matching refreshed facts and serving route. Retain the package handle before discarding the preview, verify the bytes copied from that handle and keep the ordinary backup, admission and final checks. Missing evidence takes the normal download path or a refusal.
- `142fb0149`, `d1a758240` and `5add71671` reuse the native status panel, Settings row and Sync Log. Show measured progress where available and name the current work during indeterminate phases. Bounded diagnostic transitions contain an attempt ID, elapsed times and allowlisted states. They omit collection contents and raw errors. Earlier timelines remain readable.
- `aec6654f5` rechecks setup ownership and lifecycle before confirmation. Preserve the recorded failure on reload and use the adopted coordinator's state at completion.

## Independent review

Filtered Codex review `165951Z-17176` checked batching, race handling and cancellation. The per-entry journal savepoints remain inside the bounded transaction. In `170216Z-19715` the reviewer identified missing durable admission and a possible redirect after download. Run `170603Z-23824` restored those checks. Review `171412Z-31171` found no remaining Rust blocker and identified a lifecycle gap between setup commands.

Codex review `170130Z-18405` and Antigravity reviewed progress and coordinator ownership. Follow-ups preserve the media fraction, reject late callbacks per command, handle throwing jobs and give unknown acceptance precedence. Each action installs its progress object before the first callback. Coordinator transitions occur outside the progress tick loop. The lifecycle fix came from `171808Z-37659`. Antigravity reviewed both design and successive code changes. Some larger requests timed out.

Follow-up review `172339Z-42824` confirmed ordinary approval and the precedence of unknown acceptance within one action. A further Antigravity lifecycle review timed out. GitHub review identified the locale-sensitive duration fixture and the use of an integrator trailer for the original draft in `8ac53ce7f`. A separate Antigravity spec writer reviewed and replaced all four paragraphs in `2c4e4c731`, including a dated media reset clause. These are Meguri-only rules.

Independent complete-content and path review `165827Z-16273` approved the first two records under `docs/process/provenance/sessions/` as routine public operational metadata, including the worktree paths. Independent review `172744Z-48367` checked the complete content and path of the spec writer's record and approved it on the same basis. Verified SHA-256 locally.

- `s-20261220T165041Z-ca1bb5bf.json` — `06309a12bb47375a920ef0ece218ff04ba6a3e9ef74979d060f8a2bbd2580571`
- `s-20261220T165633Z-03b22c37.json` — `7f05c07298d1901153809f093758fc1936159152811c2eab770bb26dfecc804f`
- `s-20261220T172724Z-c0955325.json` — `5e29005ec5353d6116b587682543ea447f47530eb5672ec9ea6a27405d333993`

## Focused checks

- Docker `165844Z-16657` passed 103 media storage tests. A reset with 385 unchanged files including a 64 MiB file required zero new hashes and at most eight observed commit boundaries.
- Docker `170225Z-20094` and isolated `170458Z-23040` exposed a setup test assuming synchronous refusal. The corrected test joins the worker and requires a local-change refusal without a request. Run `171142Z-27805` passed 144 tests including one download through activation for unchanged Keep Server and automatic setup, redirect, tampering, cancellation and late edit cases.
- Initial Swift checks caught a stale core build, an argument label and a signing artifact. Run `171647Z-35587` exposed locale-sensitive thousands grouping. The row test now checks the same duration rendering with 42 ms. Run `172156Z-40303` caught a test passing an outcome instead of a command result. Run `172330Z-42391` supplied the wrapper.
- Swift `172409Z-45189` passed 19 diagnostics and 119 model tests including the lifecycle, adoption and timeline regressions. Debug iOS simulator builds `171444Z-31718` and `172343Z-43196` passed. No device performance or visual acceptance claim.
- Core lint `171554Z-33857` and static checks `171549Z-33859` passed. The privacy hook flagged a synthetic loop variable during development. Renaming it to `scenario` cleared the check without an exemption. The [PR checks](https://github.com/antoinefink/meguri/pull/369/checks) carry the per-revision Linux results including hosted similarity.

The [integration register](../../../verification-status.md) and [inherited sync results](../../../verification/sync.md) remain open. This unit has focused evidence only.
