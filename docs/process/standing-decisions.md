# Standing decisions

Dated decisions and exceptions, including superseded instructions. See the [current scope](review-first-delivery.md) before following an older entry. `AGENTS.md` states the current rule; this page keeps the record, in his dated form, moved here unchanged on 2026-11-20. Add new entries at the end. Remove an entry only when Antoine withdraws it, and say so in the commit.

## Entries moved from AGENTS.md

- Antoine (2026-10-22): implement working reviews next. Follow `docs/process/review-first-delivery.md` for execution order. Keep all milestone gates and complete the full plan.

- Antoine (2026-11-17): prioritize usable daily reviews with our own Meguri Sync server for integration. Independent work may proceed in an isolated worktree and reach draft PR review while repairs continue. Superseded in part 2026-11-20: pull requests open ready for review, not draft (the 2026-11-20 entry below); the priority stands.

- Superseded 2026-11-20 for when full gates run, by `AGENTS.md` "How to work" (run locally the smallest checks that cover the change; the broad Linux suites run on GitHub Actions; full gates at batch and milestone boundaries, `docs/process/tiers.md`). The per-unit review, commit, provenance, privacy and similarity rules stand. Verification (updated goal, 2026-10-25): keep focused checks, independent review, separate commits and provenance/privacy/similarity checks per unit. Group 3–5 related units in dependency order, including Swift/FFI, with one full gate at the coherent batch boundary. Pure Rust internals may cover at most 20 units per full gate. Always gate milestone boundaries; record the original batch base and resolve technical failures before the next batch. See `docs/process/tiers.md`.

- Antoine (2026-11-14): continue as many repair/review rounds as needed for this goal; do not ask for round-count extensions. Keep independent review, failure evidence and all required checks. See `docs/process/review-log/2026-11/14/repair-rounds-authorization-20261114.md`.

- Cosmetic code lint may be relaxed to avoid delaying delivery (Antoine, 2026-11-12). Retain checks for correctness, safety, privacy, layering, accessibility and native interface requirements.

- Interim exception (Antoine, 2026-10-21): only the recorded R554 audio failure may remain red until U69, with every other required check passing. Preserve the failed gate, enabled test and limits; obtain skipped T1 separately. M1R and final acceptance still require the fix. Exact scope: `docs/process/tiers.md`, approval `E-20261021T134124Z-a07a`.

- Remaining VoiceOver cursor and speech work is optional follow-up after the app goal (Antoine, 2026-10-20). Preserve its tests and failure evidence; it does not block units or milestones. Keyboard ownership, system accessibility audits, labels, contrast and hit targets remain required. Independent Rust work may proceed while U70 awaits its other checks.

- Manual device and reference checks are deferred until the final session (Antoine, 2026-10-20). Continue with automated VM tests. Final evidence remains required.

- Superseded, no longer in force: `AGENTS.md` now says nothing drives this Mac's cursor or keyboard and Mac UI runs only in the macOS test VM; the pass this entry allowed has ended. Kept as history. Temporary macOS-first pass (Antoine, 2026-10-25): use Xcode MCP on this Mac for Meguri build/run/debug and UI feedback. Defer VM and mobile iteration checks during this pass; retain their required integration and final evidence. This explicitly overrides the VM-only and MG-only rules for that local feedback loop, not clean-room or privacy rules.

- Antoine (2026-11-16): if the VM slows local work, iOS simulators may run on this Mac through MG. Keep the required VM and signed acceptance checks.

- Antoine (2026-11-20): iCloud Sync work is paused; bug fixes only. Its screens still meet the design standard. Meguri Sync comes first. Parked items: `docs/process/verification-status.md`.

- Antoine (2026-11-16): offer iCloud Sync and Meguri Sync using our own server under `specs/sync/meguri-provider.md`. Legacy Anki server UI stays hidden and its work frozen; retain its code/tests. No AnkiWeb contact is authorized. This grants no technical acceptance. See `docs/design/native-interface-contract.md` N12.4.

- Antoine (2026-10-22) authorizes the orchestrator to restart `meguri-mac` when it stops answering. Stop only that VM after its jobs end, then start it headlessly. Check `tools/mg doctor` and run `tools/mg catch-up`.

## Added 2026-11-20

- Antoine (2026-11-20): open pull requests early and ready for review, so GitHub Actions and the AI reviewer run while local work continues; keep local runs to what covers the change. The orchestrating session may merge a pull request once its checks pass and the review is addressed.
- Antoine (2026-11-20): he is the only user, so keep things plain; instructions for agents stay brief and leave out what they can work out.

## Added 2026-11-21

- Antoine (2026-11-21): the three entries above marked superseded were marked at his word ("Go with your recommendation"); the R554 audio exception was left as it is until U69's state is checked.
- Antoine (2026-11-20): Claude (coordinator) may approve and update specs without asking first; each change still gets an independent review and is recorded with that attribution (`docs/design/decisions.md`, rows of 2026-11-20).
- Claude (coordinator), under Antoine's delegation (2026-11-21, in the session where he asked for the real copy for his daily reviews with Meguri Sync): exception to KTD22 for the owner-requested real copy only, on the Mac (`tools/mg build-app --platform mac --real-copy --owner-requested`) and the iPhone (`tools/mg run --platform iphone --physical-device <id> --real-copy --owner-requested`).
  - It signs `aps-environment` = `development`, so ordinary development profiles authorize it. Its CloudKit settings stay production.
  - Reason: it is Antoine's personal copy, iCloud Sync is paused, and Meguri Sync does not use push.
  - Every other build keeps its push environment, including Release as built for distribution and by `xcode-check`.
  - Revisit before `MEGURI_CLOUD_SCHEMA_CONFIGURED_production` becomes `YES`, because iCloud Sync relies on push; `cloud_build_configuration.py` refuses the exception while readiness is `YES`.
- Antoine (2026-11-21): the coordinator installs the real copy on his Mac and iPhone at his explicit request, with the app quit, through those routes (`--install` on the Mac). Nothing launches it. No other agent installs it.
- Claude (coordinator), 2026-11-21, deciding escalation `E-20261121T155116Z-246e` under Antoine's delegation of that day ("I will let you decide and carry on with your best judgment"): text in a golden that is Anki's own output, written by `tools/mg oracle record`, is allowed and is not a similarity finding, because reproducing that output is what the compatibility tests are for. Limits: goldens only, never scenario inputs, comments, names or spec prose; only goldens tied to an oracle recording; values from Anki's tests or code in a scenario are still findings and get rewritten; no path pattern. Mechanism: `docs/process/provenance.md`, "Similarity scan".
- Claude (coordinator), 2026-11-21, under Antoine's delegation of that day ("I will let you decide and carry on with your best judgment", on the similarity and licence question): Meguri uses its own wording for the two blank-card notices (empty front, missing cloze). Reason: they are user-visible interface sentences, compatibility does not depend on their wording, and the licence of Anki's English interface messages is not clear from its repository. The layout and the `More information` link to Anki's public manual stay. Supersedes the wording of R399, R531 and R976; `specs/render/display-transform.md` D10, D11.
- Antoine (2026-11-21): unsigned Swift package tests may run on GitHub's hosted macOS runner; the Docker-only rule stays for everything else in the cloud. The other exception is the unsigned Core XCFramework build on that runner (2026-11-19, `tiers.md`).

## iCloud retirement

- Antoine (2026-11-27): retire iCloud from Meguri on macOS, iOS and iPadOS, including Debug and development identities. This supersedes the pause, two-service availability and all requirements that iCloud remain available. Meguri Sync is the only enabled sync service, with Off retained. Upgrade locally: preserve the local collection, retire iCloud selections and interrupted iCloud handoffs to Off, retain steady Meguri Sync config/credentials/bindings/pending work, and never contact Apple or delete remote data to retire state. A pending credential-removal request retires its connection reference so it cannot be reused. Keep the hidden frozen Anki server implementation and tests. Account & Sync keeps its native form, sign-in, setup, automatic sync, status and troubleshooting; remove only the retired choices/screens. CloudKit-only specs and verification requirements are historical, retired requirements.

## Home Screen widget

- Claude (coordinator), 2026-11-30, under Antoine's delegation of spec and design decisions and his request that day for one full-width Home Screen widget ("Implement A"): the first widget is the medium family only, in layout A (heatmap and current streak), and it reads an app-written interim file, `widget-activity.json`, instead of the core-built snapshot of KTD16 and U100, which is not built yet. KTD16's invariants hold: the widget never links the core and reads only the App Group file. Reason: U100 is a large core unit built for the add-on colour ramp that Home no longer uses; the app already has the Home scope's read and its change events. The core snapshot stays the target for the other families. Rules: `specs/stats/widget-families.md` F0, the note at the top of `specs/stats/widget-snapshot.md`; plan `docs/plans/2026-11-30-2052-feat-home-screen-streak-widget-plan.md`.

## MCP agent feedback

- Antoine (2026-12-24), asked in the session for pull request #399: accept two process exceptions for that change only. The implementer worked in a cloud checkout without `tools/mg cleanroom`, and wrote section M17 of `specs/servers/meguri-collection-mcp.md` in the implementer role. Both rules stay in force for other work.

## Meguri Sync API

- Antoine (2026-12-28): other applications connect to Meguri Sync with an API key that has read or read and write access to everything, reusing the collection MCP. One address per tool, with the MCP's preview and apply steps for management changes. Keys do not expire, and a password change does not end them, because they are separate from sign-in. No graded reviews for now, and the native (Docker) server only. Contract: `specs/servers/meguri-sync-api.md`.
- The coordinator applied the same separation to signing out everywhere. Disabling an account, deleting it and an offline safety restore end its keys.
- For this change only, he accepted the two exceptions of pull request #399: implementation in a cloud checkout without `tools/mg cleanroom`, and the spec written in the implementer role. Both rules stay in force for other work.
- Antoine (2026-12-31): external applications may submit graded reviews, with ordinary write access and no separate review permission. This replaces "No graded reviews for now" above. Applications other than Claude and ChatGPT can also connect with OAuth, next to API keys, which keep working as they do. Native server only. Contracts: `specs/servers/meguri-collection-mcp.md` M18, M2, M3 and `specs/servers/meguri-sync-api.md`.
- Antoine (2026-12-31): a restart keeps the OAuth grants of additional clients whose registration is unchanged; it used to end them. Every grant ends after 30 days without use instead of 30 days after approval.
- For these two pull requests only, he accepted the two exceptions of pull request #399 again (2026-12-31).
- Antoine (2026-12-31, later that day): any application can connect to the native server with OAuth without operator setup, by its own client ID document (`draft-ietf-oauth-client-id-metadata-document-03`). This replaces the rule that no client URL ever causes an outbound lookup. Built-in and operator clients are still never fetched, there is still no dynamic registration, and `MEGURI_SYNC_MCP_UNKNOWN_CLIENTS=off` turns unknown applications off. Contract: `specs/servers/meguri-collection-mcp.md` M19.
