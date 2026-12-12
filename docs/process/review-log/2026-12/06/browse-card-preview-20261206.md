# Browse Card Preview window (N21.12), 2026-12-06

Unit: Browse Card Preview window. Branch `unit/browse-card-preview`, base `c149f6af6`, session `s-20261206T135947Z-b17a2867` (implementer). Pull request #310.

## Design agreement

Antoine chose 1A, 2A and 3A from an HTML options page built with the design system's mock kit: "You can implement every one of your recommendations." Recorded in `docs/design/decisions.md` (rows `browse.browser`, 2026-12-06) and contract N21.12. The HTML pick is not the native approval: the native captures are on the pull request.

## Reviews

1. Independent review (Claude subagent, read-only) of the first implementation. Fixed: card commands now use the inspector's note-action admission; the window's keys skip controls, key repeats and text input inside the card; Edit Note no longer asks for table focus; the window opens beside the workspace; a render a hidden window could not finish is retried when it comes forward; commands are refused during a review or a sheet; the window opens only for one row; zoom resets on close.
2. Codex CLI review (`codex exec -s read-only`) of commit `6984944b9`. Fixed: Bury and Unbury refused for a sibling shown in Cards mode (every card command now requires the selected row's own card); commands wait until the named card's page is on screen; Edit Note selects the Note tab; the workspace reopens from the window's actions and the Dock icon; View › Hide Card Preview stays available outside Browse while the window is open; Shift-arrows stay with the card; the UI test checks the next card's text. Not changed: a late inspector mount publishing a just-left row (the window shows what the inspector last showed, as designed); the card's click-to-flip, shared with the inspector's preview (V12); the View menu titles, which, like the other Mac menu titles, have no catalog entries.

## Privacy

`app/MeguriUITests/MacBrowseInspectorTests.swift` changed (Return replaces two double clicks). An independent non-author reviewed the complete file under the routine admission: ADMIT, digest `32531d26962bb2df7aad37300f99f673d25278244ff1b426c5fc92afdbe547ab`, synthetic recipe literals only. The pin in `tools/scripts/private-scan/private_scan.py` is refreshed to that digest. The pre-commit scan passed on every commit.

## Verification

- `tools/mg swift-test --package MeguriKit -- --filter "BrowseCardWindowTests|BrowseInspectorTests|BrowseResultsTests"`: 87 passed (run 20261206T140644Z-5386); after the review fixes, `BrowseCardWindowTests|BrowseInspectorTests`: 49 passed, nine Card Preview cases.
- `tools/mg lint-ui`: pass. `tools/mg design-docs`: pass. `tools/mg build-app --platform mac`: pass (Debug, UI plan).
- Mac UI in the test VM, final commit `9aacba6a0`: `MacBrowseCardWindowTests` light and dark and `MacBrowseInspectorTests/testInspectorLight` passed (run 20261206T153545Z-53712). The interim run 20261206T145711Z-62497 passed the same three on the commit before the Codex fixes.
- GitHub Actions on the pull request: green.
- Not run: the full gate and `testInspectorDark` (the same steps as the light run, in dark appearance); left to the batch gate.
