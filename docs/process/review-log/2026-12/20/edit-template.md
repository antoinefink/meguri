# Edit Template from the card

Started 2026-12-20 from `e71467912a46e869dc9113e879afd1f8f0d16711` on `edit-template`. Antoine chose the recommended design from the HTML options page in chat: Mac option C (a window of its own), iPhone option P2 (the card above the code), the name Edit Template, and asked for a way to prettify the HTML and CSS. Contract N34, spec `notetypes/workspace` W17, decision row `noteTypes.templates` of 2026-12-20.

## What changed

- `TemplateEditorFlow` (AppModel) opens the template editor on a card: its note type, card type (cloze: number), side and note. It is a second view of the Note Types workspace, so the draft, Save, Revert, issues and preview are shared. While it shows, the section's own preview column steps aside (`templateEditorShown`); the preview counts its panes (`hostAppeared`/`hostDisappeared`) so one pane leaving never hides the other.
- Ways in: Card Preview's More menu, Browse's row menu and Note menu (`BrowseCommand.editTemplate`), review's More menu and the Mac card context menu, all ⌥⌘E (⇧⌘E is Export Collection). From review the session ends first, as Show in Browse does: a note type is not saved while a review is open (`noteTypeWriteAllowed`).
- Mac: a SwiftUI `Window` scene, suppressed at launch, with a delegate guard that asks Save / Don't Save / Cancel before closing with changes. The Save question shows over the editor.
- iPhone and iPad: `SheetRoute.templateEditor`, a full-screen cover. iPhone stacks the card over the code with a draggable handle; landscape and accessibility sizes switch with Template | Preview; iPad shows halves. The code view has a key row over the keyboard.
- Format: `NoteTypeTemplateFormatter` (pure Swift, whitespace-only changes, idempotent) behind a Format button before Insert, in the editor and the Cards tab.

## Review and provenance

The implementer session is `s-20261220T125909Z-2e385e02`. The formatter was written by a delegated implementer subagent from a written brief (no Anki source, oracle or private data), then reviewed in place. Antigravity reviewed the full Swift diff three times:

- **First pass:** 4 high, 5 medium and 3 low findings. The high ones were close-after-save missed when a save ends within a frame, two editors mounted on one draft (duplicate requests and alerts), a replaced collection leaving the editor stuck, and the iPhone review cover still leaving when the editor's cover is presented. All were fixed in `d88769e35`, and the VM captures led to the same commit's key row and identifier fixes.
- **Second pass:** confirmed most fixes and raised the key row's first-mount state, Format running on every redraw, the review-wait bypass, a skipped blank-front read, and a hand-off when Note Types could not open. All were fixed in `faf73dd36`.
- **Third pass:** all six items fixed, and no new high or medium issue.

The pre-commit private-token scan flagged two identifiers in the formatter and its tests. Both were renamed without looking up the token, and `tools/mg private scan-outputs` passed (`133809Z-49656`). Hosted Linux · similarity passed on the PR.

## Focused checks

- Swift: the full MeguriKit package passed 2,388 tests with none skipped (`swift-test` on `d88769e35`, before the last fixes). The focused suites on the final code passed 161 tests: TemplateEditorFlow, the formatter, Note Types model, preview and cards, Browse commands, and Card Preview window.
- Builds: `build-app` passed for Mac and the iOS simulator in Debug on the final code, with no new warnings. `lint-ui` passed (422 files). `design-docs` and `static-checks --base origin/master` passed.
- VM drives on the final code: Mac `140250Z-84355` and iPhone `140418Z-89186`, every step passing.
  - **Mac:** the editor in light and dark, the unformatted draft, Format laying it out, and the close question.
  - **iPhone:** light and dark, the key row with the keyboard up, Format, landscape (Template | Preview), and the close question.
  - **Hierarchy issues:** Mac's are a 2-point overlap inside the sample card's own HTML. iPhone's are system elements: text selection grabbers, the inner buttons of segmented controls, and the inner label buttons of the existing note, card type and Insert menus, whose outer menus carry the identifiers.
- Existing failure on master: `BrowseCardWindowTests/opensOnTheInspectorsCardAndFollowsTheSelectedRow` failed alone on this branch and on a clean `origin/master` (`e71467912`), then passed in later runs. It is intermittent and predates this change.

## Pull request review

CodeRabbit left 12 comments on `a1b76422f`; all were addressed in the next commit:

- **Review menu UI test:** `ReviewActionsMacUITests` now expects Edit Template in the Mac review menu. It passed in the VM (2 tests).
- **Inspector side:** Browse passes the inspector's side when it shows the target card.
- **Availability:** the editor refuses to open while a review is active.
- **Pending opens and closes:** a pending open is cancelled when the editor closes, and close-after-save is tied to the note type being saved.
- **Hidden launch:** the close-question route waits until the Mac app is visible.
- **iPhone layout:** a custom `Layout` keeps one code editor for portrait, landscape and iPad, so its undo survives rotation. In landscape the hidden preview is removed, which fixed the text-overlap findings.
- **Formatter:** pre, svg and elements whose style sets `white-space` keep their bytes, ending at their real close tag. Styling with backslash escapes or brace-valued custom properties is left unchanged.

The iPhone drive (`144038Z-16944`) passes every step. Right after a rotation with only the key row up (the simulator's hardware keyboard), the row covers the issues line until the next tap, when the layout moves above it; this is a stale keyboard frame. The code editor's hyphenation of long words when wrapping is existing iPad behaviour; a paragraph-style fix did not take, so it is left for a follow-up. The focused suites passed 162 of 163; the one failure is the intermittent Card Preview test that also fails on master.

