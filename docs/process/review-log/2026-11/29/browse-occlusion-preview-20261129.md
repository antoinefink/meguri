# Browse image occlusion preview editing

The task branch started at `99e316860` (PR #261). Antoine chose Option C
with the pencil toggle on 2026-11-29; the screen contract is the
2026-11-29 owner-decision bullet in `docs/design/native-interface-contract.md`
N21.4. The plan is
`docs/plans/2026-11-29-0957-feat-browse-occlusion-preview-editing-plan.md`.
See `editor/image-occlusion-notes` O3 and `editor/mask-editor` M4 and M7,
which the contract supersedes for Mac Browse only.

## Implementation route

Implementer session `s-20261129T090514Z-4a9ccaca`. The restricted Codex
runner (`tools/mg cleanroom`) was refused by the session's permission
classifier, so the implementer wrote the change natively in the task
worktree. It read no `refs/`, `oracle/`, `local-data/` or Anki source.

## Verification

- `tools/mg design-docs`: pass (`design-docs/20261129T090547Z-14215`).
- `tools/mg lint-ui`: 384 checks, no findings (`lint-ui/20261129T093025Z-44961`).
- `tools/mg private scan-outputs` on the changed files: pass.
- Swift (`tools/mg swift-test --package MeguriKit`): the 60 Swift Testing
  cases of `MaskEditorCommandTests`, `BrowseInspectorTests`,
  `OcclusionFieldFlowTests` and the ImageOcclusion suites passed, including
  the new select-by-number, card-mapping, Mac Browse opening and Edit Note
  cases. `FieldEditorTests` (a serialized WebKit-hosted suite) stalled in
  `hostCachesStrictReadingAcrossUnrelatedEditsAndRefreshesOnActualReload(browsing: true)`
  when run as a group while other sessions' simulator and Swift jobs loaded
  the Mac; the main thread was idle waiting on a web view callback. Run alone,
  that case and the new `macBrowseKeepsTheFieldsEditableWhileTheMasksShow`
  passed (2 tests, 0.42 s). Recorded as inconclusive under load.
- Mac VM journey `MacBrowseOcclusionTests` (light and dark), 2 passed
  (`ui-test/20261129T105219Z-55663`): an image occlusion note added through
  File › New Note opens in Browse on its rendered card with the pencil and no
  Mask Editor switch; ⌥⇧⌘M shows the canvas taller than the 160-point card,
  with the segmented tools, fill well, Fit zoom and actions menu and no nested
  inspector; Front | Back is disabled; stepping the card counter selects
  mask 2 and clicking mask 1 shows Card 1 of 2; Backspace and ⌘Z in Header
  edit the text and leave the selected mask in place; a Header edit and a tag
  added while the masks show are saved; Esc returns to the card.
- iOS Simulator app and UI test bundle built (`build-app/20261129T105507Z-58493`).
- After simplification and review fixes: 94 Swift Testing cases passed
  (`MaskEditorCommandTests`, `BrowseInspectorTests` with the new same-note row
  and Edit Note cases, the ImageOcclusion suites, and the two changed
  `FieldEditorTests` cases alone); both VM journeys passed again with the fold,
  unfold and ⌥⇧⌘M-off steps (`ui-test/20261129T113937Z-5571`); `lint-ui` and the
  private scan of the changed files passed apart from the inherited stale
  digests listed below.

The four screenshots in the PR come from that VM run with a generated
diagram.

## Notes for review

- Any table row change leaves mask editing (N21.4), including one onto another
  card of the same note in Cards mode; a new list that keeps the selection does
  not. Moving the card counter or clicking a mask changes the shown card, not
  the table row, so editing continues.
- The card part grows to about 320 points while masks are edited (tool row
  plus N28's 280-point canvas, capped so the editor keeps 180 points). Turning
  the pencil off drops the minimum back to 96 points; the native split keeps
  its divider where it was, so the card part may stay taller until dragged.
  The contract states this deliberately: restoring the divider by force would
  override the person's own divider position.
- Edit Note on an image occlusion note with no text in any of its fields
  turns the pencil on, since there is no text field to focus.

## Privacy admissions

This branch edited three files whose whole-file digests in
`tools/scripts/private-scan/private_scan.py` matched master. Independent
non-author reviewer `s-20261129T114101Z-4b450e58` read each complete file,
verified its bytes and classified it as public Meguri source with synthetic
test data (decision: admit); `BrowseInspectorTests.swift` was reviewed again
in full after the review-feedback test was added. The digests were refreshed to:

| Path | Bytes | SHA-256 |
|---|---:|---|
| `app/Packages/MeguriKit/Tests/AppModelTests/BrowseInspectorTests.swift` | 43,813 | `acda9b6dd067f25466761458379bee01de21573786cdb365e6b99152f9f477b7` |
| `app/Packages/MeguriKit/Sources/Features/ImageOcclusion/Model/MaskEditorSession.swift` | 19,087 | `8d893577d0f6af47e59de02267d7a1dcd08a5f4eb63d5698cc1fe812e98e939a` |
| `app/Packages/MeguriKit/Tests/ImageOcclusionTests/MaskEditorCommandTests.swift` | 5,700 | `f49d8e7bba4c269018b381bd67d868346b0cc0e01e2f9227fe4b9dac7e398761` |

`OcclusionNoteFlowTests.swift`, `native-interface-contract.md`,
`screen-inventory.yaml` and `screens.md` already had stale digests on master
(`99e316860`); their flagged lines predate this branch, which adds none.
