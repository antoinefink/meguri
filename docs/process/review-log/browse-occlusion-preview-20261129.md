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

The four screenshots in the PR come from that VM run with a generated
diagram.

## Notes for review

- A row change to another card of the same note (Cards mode) keeps mask
  editing and selects that card's mask; a row change to another note leaves
  it, because each note mounts a new draft.
- The card part grows to about 320 points while masks are edited (tool row
  plus N28's 280-point canvas, capped so the editor keeps 180 points). Turning
  the pencil off drops the minimum back to 96 points; the native split keeps
  its divider where it was, so the card part may stay taller until dragged.
