# Consecutive note type deletions

Started 2026-12-21 from `148f338a684c96ef43b84e04c237bf048a8e5b66`. [PR #373](https://github.com/antoinefink/meguri/pull/373) follows [MP7](../../../../../specs/sync/meguri-provider.md), [W12](../../../../../specs/notetypes/workspace.md) and [N22.5](../../../../design/native-interface-contract.md). The [inherited integration findings](../../../verification-status.md) remain open.

## Cause

The committed removal can move selection to another type before the upload finishes. Progress followed selection, and replacement then discarded progress even though the same job still owned the media transfer. The toolbar showed Save and Revert too soon. The recording establishes a second attempt during the upload. It does not show a permanent lock after completion.

The Mac toolbar, iOS list and detail pages now follow the running removal. A job identifier lets it keep status through replacement while the collection generation still guards drafts, selection and completion effects. The next deletion needs its own confirmation. No destructive action is queued.

A whole-collection change also requests a media index read. Exclusive sync can refuse the read before the app sees the lifecycle transition. The app used to close its resolver and set a persistent Today error. The new path preserves arrivals, defers during exclusive work and handles the readiness signal arriving on either side of the refusal. Only the specific one-way refusal receives this treatment. Mismatched bindings and genuine journal failures still invalidate the resolver.

## Review

Antigravity flagged lost wakeups during opening and background transitions. A readiness counter now retains the opportunity until a read can start. Tests join scheduled work without starting a read. The engine currently supplies an unavailable reason through the bridge. Matching the exact one-way reason in one place limits the exception to that operation. Any change to the engine wording needs a corresponding update here.

Checked the ordinary save and removal entry points. Both require idle progress. The status delay follows the job's type ID and the toolbar accepts missing counts. Tests try ordinary saves while removal is held and check late callbacks against a second job.

CodeRabbit flagged lost failures after replacement and missing status on touch. Only the matching job can publish a terminal failure or upload notice. An outdated refusal reports failure without offering a destructive prompt with old counts. An unchanged collection can still renew the question. Cancellation stays silent.

The follow-up review checked the touch page's subtitle and task. Both follow active removal. Only a hidden sizing string used the live note count. Run `20261221T114245Z-524` stopped using it for removals so a successor cannot affect width. The compact spacer now requires a sync item. The progress label identifies Delete and retains the stage as its value. Antigravity found no blockers on the final UI patch.

## Evidence

- Filtered runs `20261221T105830Z-5441` and `20261221T111252Z-39343` produced the media changes. Omitted a proposed broader write restriction because it would also block unrelated saves. Opening and foreground return give deferred work another opportunity.
- Filtered run `20261221T110247Z-19958` produced the removal status change and model and Mac UI regressions. The change reuses existing controls and text.
- Follow-ups `20261221T112403Z-65236`, `20261221T112704Z-69915` and `20261221T112720Z-70402` cover readiness, results and touch. Reviewed the checked-in design sources for N22.5. The design artifact tool was unavailable. The pattern is unchanged.
- Baseline MeguriKit `20261221T105848Z-7592` passed 45 tests. The first media update passed 12 tests in `20261221T111317Z-41469`.
- First PR revision passed 131 focused Swift tests in `20261221T111638Z-48748`. Both Mac deletion cases passed in `20261221T111932Z-55692`. Inspected the VM capture of the remaining selection. The Mac fixture uses sync Off. The held upload is synthetic model coverage.
- The new host-retention case failed in `20261221T112838Z-72583` and alone in `20261221T113050Z-77272`. Its fixture skipped the required sync drain. Run `20261221T113150Z-80260` added that step. All 132 focused tests in nine suites passed in `20261221T113234Z-81494` and after the final UI changes in `20261221T114504Z-5806`.
- The iPhone VM test passed in `20261221T113329Z-85380`. Inspected the resulting list capture. Mac list, second confirmation and undo passed again in `20261221T113829Z-94525`. Browse timed out querying its search field before deletion. That unchanged case passed alone in `20261221T114255Z-1762`.
- Staged privacy checks `20261221T111603Z-47598`, `20261221T111652Z-49491`, `20261221T113716Z-92620` and `20261221T114231Z-99675` passed. Sessions, trailers and no-retry checks passed in `20261221T111703Z-51004`. GitHub Actions provides the similarity gate.
- Antigravity inspected both complete session records and paths and confirmed public operational metadata only. Verified SHA-256 locally.

```
4ad8d0f6584ecbef50fb56f1d0e6d27bec7914df4fc27b3cdfc1fff0d618fd15  docs/process/provenance/sessions/s-20261221T105718Z-12779d76.json
cdf935b6bc2bec2cdb4273d52732b0c77ee09bc1862b10db91d123f5a9988a9f  docs/process/provenance/sessions/s-20261221T110224Z-5a53fbb9.json
```
