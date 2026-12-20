# Note type deletion and sync handoff

Started 2026-12-20 from `e71467912a46e869dc9113e879afd1f8f0d16711` on `bug-delete`. [PR #366](https://github.com/antoinefink/meguri/pull/366) covers [MP7 and MP6.5](../../../../../specs/sync/meguri-provider.md).

## Cause and fix

An online removal or a later Upload… can publish a replacement generation before the same job has finished preparing and transferring media. Retiring the old connection cancels that work. The successor could also skip its connection load while the original action still held the busy flag. The next deletion then waited for setup.

The replacement task lets the running structure action finish before retiring its connection. It checks each generation in turn. Setup actions can themselves await replacement, so joining them would deadlock. Background, close and quit request cancellation before waiting. Only the current successor reads readiness and pending work. Its local connection load finishes before suspension. The confirmation, backup and upload preconditions are unchanged.

## Independent review

Filtered fixer run `123329Z-8605` produced `9e5033f48`. Independent review `124013Z-19742` identified a lost reload on suspension and an unprocessed replacement arriving during attachment. Run `124241Z-21585` addressed both in `27ff0bb58`. Review `124942Z-32283` found no remaining blocker in that revision with the test compilation fix.

The independent reviewer checked the complete contents and paths of both records under `docs/process/provenance/sessions/` and confirmed public operational metadata only. Verified SHA-256 locally.

- `s-20261220T123110Z-1bf071b4.json` — `ed8a022d2b50b4390f535a5ac3ecadde75c3e21e99ad1326dc3ba8faddff3305`
- `s-20261220T123555Z-e287b371.json` — `a3e476ff7057c5e5ceeeb0f3efff8734b1e9fb87fc69e1dba79f76f84e3044c3`

Antigravity reviewed the design, test coverage, handoff and revised loop. The tests release their job override to break a retain cycle. The coordinator samples the running structure action on every retirement and clears the retired structure round. The existing action admission excludes replacement and each new job resets cancellation. An unread binding still prevents local deletion. One additional Antigravity request timed out. The final review of the production patch found no remaining defect.

## Focused checks

- Docker `123532Z-14130` passed four host deletion cases. The bridge tests require test hooks. Docker `124805Z-27439` passed all three, covering immediate upload, pending upload and refusal of the wrong publication.
- Swift build `123336Z-8998` caught throwing closure inference and an event argument label in the new tests. Run `124749Z-26498` corrected both in `9f0c39187`. Swift `124903Z-30166` and isolated `125128Z-36067` caught a mistaken credential count. The signed-in unbound fixture reads credentials on connection load and again for pending preparation. Run `125152Z-38286` requires both reads and checks that foreground adds none in `31d437cd0`.
- Swift `125312Z-40800` passed 105 tests in eight suites on `31d437cd0` with zero skips. They include zero and nonzero removals during media preparation and transfer, late replacement, foreground return, cancellation, close, quit, offline saves and retained media. The Swift harness scripts the upload result on a real retained round. The bridge tests cover actual publication and media completion.
- Mac VM `124834Z-28263` and isolated `125517Z-44779` and `125708Z-48716` exposed a test selector collision. The hidden Edit menu and visible context menu each contained Delete. Filtered runs `125530Z-46613` and `125734Z-50824` produced `71930adf9`. The test requires one hittable matching action, its visible menu owner and the expected caption and enabled state. Antigravity found no blocker in that change.

- VM `125859Z-52550` passed Browse but the list reported a save failure after confirmation. The list alone failed in `130232Z-57312`. Reinstalling the recipe left shared backups at a frozen timestamp and shared provider state. Run `130528Z-60714` gave each Debug journey its own Off installation and backup directory. The fixture guard admits the exact typical-1 source with the existing path and link checks. VM `130631Z-61216` passed both tests with the original clock and assertions, including Undo restoring 90 notes and 180 cards. This isolates the failure to shared state without identifying the precise refusal.
- Independent review caught the Debug-only launch argument. Run `130845Z-65171` preserves Profile's existing shared launch. Antigravity reviewed the guard and launch conditions. Profile retains the shared state limitation and was not exercised. The source path deliberately rejects symlinks, and menu checks retain strict frame containment.

All times above are UTC run identifiers on 2026-12-20. The staged privacy scan and commit hooks cover changes. See the [PR](https://github.com/antoinefink/meguri/pull/366) for the final VM result, session and trailer checks and hosted similarity. The [inherited integration gate](../../../verification-status.md) remains open.
