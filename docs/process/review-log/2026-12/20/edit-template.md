# Edit Template from the card

Started 2026-12-20 from `e71467912a46e869dc9113e879afd1f8f0d16711` on `edit-template`. Antoine chose the recommended design from the HTML options page in chat: Mac option C (a window of its own), iPhone option P2 (the card above the code), the name Edit Template, and asked for a way to prettify the HTML and CSS. Contract N34, spec `notetypes/workspace` W17, decision row `noteTypes.templates` of 2026-12-20.

## What changed

- `TemplateEditorFlow` (AppModel) opens the template editor on a card: its note type, card type (cloze: number), side and note. It is a second view of the Note Types workspace, so the draft, Save, Revert, issues and preview are shared. While it shows, the section's own preview column steps aside (`templateEditorShown`); the preview counts its panes (`hostAppeared`/`hostDisappeared`) so one pane leaving never hides the other.
- Ways in: Card Preview's More menu, Browse's row menu and Note menu (`BrowseCommand.editTemplate`), review's More menu and the Mac card context menu, all ⌥⌘E (⇧⌘E is Export Collection). From review the session ends first, as Show in Browse does: a note type is not saved while a review is open (`noteTypeWriteAllowed`).
- Mac: a SwiftUI `Window` scene, suppressed at launch, with a delegate guard that asks Save / Don't Save / Cancel before closing with changes. The Save question shows over the editor.
- iPhone and iPad: `SheetRoute.templateEditor`, a full-screen cover. iPhone stacks the card over the code with a draggable handle; landscape and accessibility sizes switch with Template | Preview; iPad shows halves. The code view has a key row over the keyboard.
- Format: `NoteTypeTemplateFormatter` (pure Swift, whitespace-only changes, idempotent) behind a Format button before Insert, in the editor and the Cards tab.

## Review and verification

Pending.
