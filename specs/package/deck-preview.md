# Deck Preview

Spec: package/deck-preview
Requirements: R1595, R1596, R1987; supports R51, R52
Anki: none (Meguri design; Anki has no preview of a deck package before its import)
Scenarios: none (Meguri-only behavior, tested in Meguri's own tests: D8)

A read-only look inside a deck package (`.apkg`, or a `.zip` read as one) before it is imported: its decks, note types, tags, notes and cards, each card drawn as review draws it. The layout is `docs/design/native-interface-contract.md` N33. Decided 2026-12-17 from the HTML options page (option 3A with the overview of 3C, Import as the toolbar's prominent text button, a quiet mark and a filter for notes the collection already holds).

## D1. Opening

- A deck package opened with Meguri from Finder (double click, Open, Open With), the Dock or Open in Meguri from Files, Mail or the share sheet opens a Deck Preview, while the collection is `Ready` (`package/file-intake#K6`'s three `Ready` rows: a held long-operation slot does not stop a preview, which takes none; Import then meets the sheet's own rules). Every other source of `package/file-intake#K1` (File › Import, Settings › Collection's Import, a drop on a window) still opens the import sheet at once: the person already chose to import.
- In the other collection states the file goes where `package/file-intake#K6` sends a deck package (K6.1's question at Welcome, the refusals).
- The preview inspects the file as `package/apkg-import#I2` to `#I4` do (the source copy, the checks, the facts), then reads the inspected package collection once into memory. The intake's hold on the file (`package/file-intake#K3` steps 1 and 6) ends as soon as the source copy exists.
- On the Mac each preview is a standard window of its own, beside the main window, titled with the file's name. Several previews may be open at once, and several files opened together each open one. Opening a file that a preview already shows brings that preview's window forward instead of opening a second one. On iPhone and iPad the newest preview covers the app; a new file replaces the one shown.
- On the Mac, a file opened with Meguri is not refused because an import or another sheet shows (`package/file-intake#K4`): a deck package opens its preview in its own window anyway; any other kind of file meets K4's rule once it is classified. On iPhone and iPad the preview covers the app, so while a sheet shows an opened deck package is refused with K4's message that an import is already open.
- While the file is read the preview shows nothing for half a second, then "Reading “<file name>”…" with a progress indicator. A refusal of the inspect (`package/apkg-import#I16`) shows one message in the window: a file that is not a deck package says so and names the accepted types; any other refusal says the file cannot be read. Nothing is imported or changed.

## D2. What is read

- Every note whose note type the package holds and that has at least one card, and every card of those notes, with its template's name (`Cloze <n>` for a cloze note type). A note with no card is not shown and counts in no total.
- The decks the shown cards name (their home deck, the original deck of a card in a filtered deck), with every parent, in tree order, each with the number of cards in it and the decks under it. A parent the package lacks is listed by name with no cards of its own. A card whose note is not shown names no deck.
- The note types the notes use, each with its number of notes; the tags, each with its number of notes, compared without case (a note counts once per tag whatever its spellings).
- The description of the first top-level deck that has one, as plain text: its line and paragraph breaks kept, its markup removed and its entities decoded once.
- For each note, whether the open collection holds a note with the same GUID ("in your collection"), read once from the open collection when the preview opens.
- The package's media names. No media payload is decoded at this point.

## D3. Searching

- A search has a scope and a text. Scopes: the overview (no rows), all cards, notes not in the collection, one deck with the decks under it, one note type, one tag with its child tags (`tag::child`).
- The text is split at whitespace; a note matches when each word appears in one of its fields or tags, with case and accents ignored (both sides decomposed, combining marks removed, then case-folded). Field text is read as one line, its markup removed and media names kept.
- Cards mode lists one row per matching card; Notes mode one row per matching note, shown with its first matching card.
- Rows are ordered by the note's sort field as one line, case-folded, then by note id, then by template ordinal.
- A row shows the sort field (cut after 400 characters), the card's template name (in Notes mode the note's number of cards), the home deck's full name, the note type, the tags, and whether the collection holds the note. A row names its deck and note type by their place in the overview's lists, so a large result repeats no names.
- Every search answers from memory; nothing is read from disk. Typing waits 120 ms after the last keystroke before it searches; a newer search supersedes an older one.

## D4. The note

- The selected row's note shows its deck, note type and template, each field by name with its value as one line of text, its tags, and whether the collection holds it.
- A note with several cards lists them; choosing one shows that card, with its own deck and template, without changing the table's selection.

## D5. Rendering

- A card renders as review renders it (`render/card-render-pipeline`, preview mode), with the package's own templates and styling. The package carries no review settings: play buttons show, and no review footer is added.
- Before a card is shown, each media file its rendered sides name (media references, and the local files its style sheet's `url(...)` and any element's `src` or `href` link) and the package holds is decoded from the session's copy of the package into a folder of the session's staging directory, once per preview. With the first card, every file of the package whose name starts with `_` is decoded too: a template's style sheet or script names these deck-wide files (fonts, style sheets, scripts) where no media reference shows them.
- A name matches the package's media map as given (as a sound tag names a file) and with its `%XX` sequences decoded (as a page's URL does); where both spellings are in the package, both are decoded. Each matches exactly after normalization to NFC, or else without case. Two names that differ only in case are one file on disk: the first decoded stays. A name the package lacks, or a payload that cannot be decoded, is left out for good, as review leaves out a missing file; a file that cannot be written (no space, no permission) is tried again by the next card that names it.
- A file is written beside the media folder first and moved into it once complete, so a partly written file never shares a name with one of the package's.
- Sounds never play by themselves: the card's own scripts may start sound only after a tap or click in the card, and the Play control plays the shown side's sounds. Showing the overview or hiding the card pane closes the card's page, which stops its sound and scripts; the card renders again when it shows.

## D6. Import

- Import opens the deck package sheet (`package/transfer-sheets#X2`) on the preview's window with the preview's inspected session: the sheet starts at its options with the facts the inspect gave, and the file is not read again.
- The preview keeps its session. Cancelling the sheet, or an apply that is refused, leaves the preview open, and Import may open the sheet again on the same session.
- When the import commits and the sheet is done, the preview closes and the main window comes forward (opened again if it was closed) showing Today; when the sheet ended in Browse (`package/transfer-sheets#X2.5`'s Show), Browse stays. An import undone from the sheet also closes the preview: a session commits at most once (`package/apkg-import#I2`), so it could not import again.
- Import is disabled while it could not open its sheet: another import flow shows or starts (`package/file-intake#K4`), another sheet holds the app, or the collection does not take imports.
- A refusal's Choose Another File (X2.6) opens the picker on the main window: the new file is not the preview's.

## D7. Closing

- Closing the preview's window ends its session (`package/apkg-import#I2`): the staging directory, with the decoded media, is removed. Any read still running is cancelled and waited for first, and a media decode still running stops.
- On the Mac a preview window keeps the collection open by itself, as the main window does: closing the main window while a preview stays open does not suspend the collection, so Import still works.
- Closing it while its import sheet shows: before the import runs, the sheet's flow ends with it; while the import runs, the sheet moves to the main window and takes the session over, closing it once the import ends.
- When the collection closes, or is replaced (a restore, a collection import, a full download), every preview closes with it: its "in your collection" marks read the collection that is gone.
- When the app goes to the background (iPhone, iPad), a preview still reading its file closes, so no read runs while the collection is suspended; a preview already read stays.

## D8. Tests

- Core: `core/crates/meguri-package/tests/apkg_preview.rs` (D2, D3, D4, D5's media decoding, and D6's apply after a preview).
- App model on the real core: `app/Packages/MeguriKit/Tests/AppModelTests/DeckPreviewCoreTests.swift` (D1 routing, D3, D4, D5, D6 including a cancelled sheet).
- Import from a preview, cancelled, committed and closed midway: `DeckImportModelTests` (D6, D7).
- Mac window: `app/MeguriUITests/MacDeckPreviewTests.swift` (D1, D3, D5, D6, light and dark).
