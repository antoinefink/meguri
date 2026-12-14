# Hide All, Guess All

Started at `75a68d4c89a2833901750c6475e61e95259dac3b`. Filtered implementation
`cleanroom/20261214T092355Z-11349`, session `s-20261214T092316Z-7de9de50`.

## Authoring decision

On December 14 Antoine chose a third Cards choice for testing all the labels
on a diagram in a single review. Keep the image, drawing tools and counts
visible. Show all three choices directly in the native menu. The editor
starts in Hide All, Guess One. Guess All uses the shared mask number in
`render/image-occlusion-format#F12` and the existing reveal behavior in
`render/image-occlusion-render`. One answer gives the whole diagram one grade.
Keep the retained-card notice from `editor/image-occlusion-notes#O9`.

The private Claude artifact was unavailable. The repository brief, workflow,
rubric and N28 supplied the design reference in place of its project and
component pages. No option page, mock kit or shared pattern update was needed.

## Review and verification

An independent reviewer inspected the complete new session record and found
only public operational metadata. Verified SHA-256
`a2b5b68b8770c7c02b28730359cc5bb7c7cb1dc9cb68dc267e5059bce445b307`.

- The 60 existing editor tests passed on the unchanged app
  (`swift-test/20261214T092416Z-12006`). Initial implementation
  `4f29e9d1d` passed 85 tests including persisted card counts, Add carry-over
  and Edit reopen (`swift-test/20261214T093344Z-21320`).
- Mode switching must preserve the identity of a mask's scheduled card when
  the author changes their mind. Splitting through the next free number alone
  could move c4 to c3. Revision `cleanroom/20261214T093509Z-24232`
  remembers ordinals by shape for the current editing session. A reopened Guess All note has
  only its shared number. Splitting it uses the standard allocator. Undo and Redo carry the mode.
- The first Mac VM test (`ui-test/20261214T093516Z-24547`) queried the
  accessible name through label alone. Use the same native title or label
  check as Zoom and verify the current choice through the menu value.
- All four standard and custom role save/reopen combinations passed in
  `swift-test/20261214T093914Z-29205`. Two new edge cases failed there and
  alone in `swift-test/20261214T094007Z-31857`. A copy's freshly allocated
  number cannot identify an original unnumbered mask. An untouched imported
  text label retains its source while a mode change that rewrites the label
  uses c0 under F9 and F10.
- Independent `agy -p` review identified an inactive Ungroup action for one
  mask, a redundant singleton split, and dirty state after a round trip.
  The codec accepts a singleton split as a no-op. The revised path skips it
  and tests both destinations. Revision `cleanroom/20261214T094153Z-36585`
  and its follow-up `cleanroom/20261214T094420Z-38020` fixed these findings,
  the c0 copy and the label expectations. All 92 tests passed
  (`swift-test/20261214T094604Z-39077`).
- The Mac VM journey passed in `ui-test/20261214T094102Z-33958`.
  The Add Note window capture showed all three choices directly, a native
  checkmark, two masks numbered 1 and the singular one-card count. The test
  selected all three modes and exercised undo, redo, save, another Add and
  reopening from Review.
- CodeRabbit independently identified the footer plural and a persistence
  ambiguity. Shared numbers alone also describe manual groups. Preserve
  manual group selection on unmarked notes. Use the existing extensible
  property list to distinguish an explicitly chosen Guess All note, even
  with one mask. The renderer ignores unrecognized properties. Removing
  the editor marker outside Meguri leaves the ordinary shared card intact.
- The 15 review rendering tests passed in
  `swift-test/20261214T095131Z-42739`. The rendering path did not change.
  `cleanroom/20261214T094733Z-41755` introduced the explicit marker.
  `cleanroom/20261214T095110Z-42385` covers the strict reader's duplicate
  key rule and the normal allocator for a fresh diagram.
- `swift-test/20261214T095304Z-44662` passed 112 tests with the explicit
  property. The iOS Simulator build passed (`build-app/20261214T095423Z-47560`).
  Its existing warning in `OcclusionNoteEditor.swift` concerns the
  Sendable photo-library closure outside this change.
- A second independent `agy -p` review confirmed the earlier fixes. It
  suggested guarding against two different values of the same key on a
  single imported shape. The strict reader rejects that input with
  `DuplicateKey` before the mode is read. A single conflicting value is
  preserved and blocks adding a duplicate.
- The independent source reviewer identified two F11 cases.
  `cleanroom/20261214T095414Z-47244` restores the original codec reading on
  undo, including stale markers, and checks that writing a mode transition
  preserves every intended numbered mask. This protects tiny and transparent
  imported masks that a rewrite would otherwise drop.
- The F11 fixes passed 114 tests (`swift-test/20261214T095715Z-50855`)
  and the iOS Simulator build (`build-app/20261214T095749Z-52966`).
  The reviewer also identified ordinary edits of a partially marked
  import. The same guard now covers that path
  (`cleanroom/20261214T095810Z-55119`).
- All 115 focused Swift tests passed (`swift-test/20261214T095951Z-57930`).
  Both Mac workflows passed in `ui-test/20261214T095812Z-55473` and
  again in `ui-test/20261214T100255Z-64061`.
- The final reviewer found that editor markers on unnumbered shapes or
  labels could disappear when editing a partially marked import at
  `3a3a4cbff`. Revision `cleanroom/20261214T100802Z-69036` leaves those
  properties untouched. The PR records the final test and build receipts.

## Whole-file privacy checks

The independent local reviewer `privacy` checked the entire contents of
each file below, including literals, comments and test inputs. All are
public Meguri source or synthetic test data. The integrator verified each
repository path and SHA-256 against the reviewed bytes before updating
the exact entries in `PUBLIC_ARTIFACTS`.

| File | Final SHA-256 |
| --- | --- |
| `IOAddEditUITests.swift` | `631f5f9df3f82da97217d1d9d2e63fd7d32deb75468eee5f70e63f1806b199aa` |
| `OcclusionNoteFlowTests.swift` | `0e8f1a2fcd5f09e4edaf59e4f10fb5a77735c523b3c557b44037257e334adbe6` |
| `FieldEditorHost.swift` | `24eea8d892fadf7c65ab6bfbea75f67f6c0d90f71175cb2c5b0f43c3ceb853cd` |
| `MaskCanvas.swift` | `d90dc091551d3d33f278f12953cdb5124b0e6e01b0d56b354a436175fd9930e1` |
| `MaskEditorSession.swift` | `fd7807974149ad54cb7089fd25cec728e992934d1a2e29d43690ba6c2d455bc6` |
| `OcclusionShape.swift` | `762deab5a10b8bdf72624637a7b0a87b4120690c485b568a7ed70468210bfbff` |

Earlier reviewed versions in this branch used the following SHA-256 values.

| File | SHA-256 |
| --- | --- |
| OcclusionShape.swift | `02a2c8cbddcdd425ad7709ca037d3759eff9dce46df0a5626d5702c08d410fcd` |
| MaskCanvas.swift | `77ad99feab5723aba60a7f84d737c2f3caca0a195771e4375b7a3a496da4e03c` |
| MaskEditorSession.swift | `008a85cbd4d4fa71240e1b5b693eaf971dc07d2dfaca75a6f9c75b9a9c627923` |
| MaskEditorSession.swift | `267351200f591488a7119f65b7f1ce9b0d2b03b94ad753d5edb6d81ef08a14f1` |
| MaskEditorSession.swift | `792dbc4139eacfc47bd41b0f6287e40dbb951f5d4e31b98df20ad3fcb058aaf0` |
| MaskEditorSession.swift | `58079e0254487c60244f71870c088f13ce5108da896cdb0c338410e5992a3339` |
| MaskEditorSession.swift | `c44f329b465ba116f8f84152c689c99580d43196b4215a0b55b33cac8e666f13` |

GitHub Actions covers similarity, provenance and Linux checks on the PR.
The inherited integration gate remains open. This unit awaits its batch gate.
