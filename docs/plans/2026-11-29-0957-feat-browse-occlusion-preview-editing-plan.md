---
title: Edit image occlusion masks on the Browse preview - Plan
type: feat
date: 2026-11-29
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Edit image occlusion masks on the Browse preview - Plan

## Goal Capsule

- **Objective:** In Mac Browse, a person editing an image occlusion note sees the note's image once, at a usable size, and can adjust its masks while Header, Back Extra, Comments, Tags, Deck and Type stay visible and editable.
- **Means:** the Preview area switches between the rendered card and the native mask canvas through a pencil toggle in its header (KTD1, KTD2).
- **Authority:** Antoine's decisions of 2026-11-29 (Option C, pencil toggle) > `docs/design/native-interface-contract.md` N21.4 as amended by U1 > `specs/editor/image-occlusion-notes` O3 and `specs/editor/mask-editor` for everything this plan does not change > this plan.
- **Execution profile:** one PR from branch `browse-occlusion`, Mac only. Session record committed on the branch first (`tools/mg session record --role implementer`).
- **Stop conditions:** stop and report if the canvas cannot share the Browse field page's host without hiding or reloading fields, or if keeping fields editable while the canvas is live breaks the mask write path (M9, O6.1).
- **Who finishes:** the agent opens the PR with native VM screenshots and CI decided; Antoine merges.

---

## Product Contract

### Summary

The Browse inspector's Note tab stops using the Mask Editor switch for image occlusion notes. The Preview header gains a pencil toggle; turning it on replaces the rendered card with the mask canvas and one tool row, in the same split pane. The fields below never hide. Add Note, Edit Note and touch layouts do not change.

### Problem Frame

Today an image occlusion note in Browse shows the image twice: once in the card preview and once in a small mask canvas below several rows of controls. The Mask Editor toggle hides the other fields and tags while the masks show. The tools are in a menu, a second inspector button sits inside the inspector, the canvas is cut at the bottom, and the card counter is not linked to the masks.

### Requirements

**Entering and leaving mask editing**

- R1. For an image occlusion note with usable roles, the Preview header shows an icon-only pencil toggle ("Edit Masks", ⌥⇧⌘M as M4's Mask Editor key, shown in its help tag) at its trailing end, after the card counter.
- R2. Turning the pencil on replaces the card preview with the mask canvas in the same area and puts keyboard focus in the canvas; Front | Back stays visible and is disabled. Turning it off, or Esc when no polygon or label edit is in progress, returns to the rendered card on the side that was showing and moves focus to the Browse table.
- R3. Mac Browse opens an image occlusion note on the rendered card, pencil off. Changing rows turns the pencil off. Note › Edit Note focuses the first editable field, as for other notes.
- R4. A folded Preview unfolds when the pencil turns on. Folding the Preview while the pencil is on turns the pencil off first; turning the pencil off never refolds it.
- R12. While the pencil is on, the card part grows so the canvas gets the space above the editor's 180-point minimum, up to about 280 points as N28 gives the Add/Edit canvas; turning it off lowers the card part's minimum again, and the native divider stays where it is until the person drags it (the contract's wording; restoring it by force would override the person's own divider position).

**The editing area**

- R5. While editing, one tool row sits under the header: Select, Rectangle, Ellipse, Polygon and Text Label as an icon-only segmented control, the fill well and reset, then at the trailing end the zoom menu (reads "Fit" when fitted) and the actions menu.
- R6. The actions menu holds Undo, Redo, the card mode (Hide All, Guess One / Hide One, Guess One), Select All, Duplicate, Group, Ungroup, Align, Close Polygon, Translucent Masks, Change Image and Delete. No nested inspector button appears.
- R7. A note with no image, a missing image or unreadable masks shows the existing picker, unavailable or unreadable state in the editing area, and the pencil stays available so the person can see it.

**Fields stay available**

- R8. Deck, Type, the fields, the Empty Fields row and Tags stay visible and editable while the pencil is on; the Mask Editor switch is gone from Browse.
- R9. The bottom bar's formatting buttons stay in place while the pencil is on and follow N21.4's existing rule: dimmed unless a rich field has the focus. Keys typed in a field (⌘Z, ⌘V, Delete, single letters, arrows) act on the field, never on the canvas.

**Card and mask linked**

- R10. While editing, stepping "Card i of k" selects that card's numbered mask (its whole group); selecting masks of exactly one card number moves the counter to that card. Text labels and mixed selections leave the counter alone.

**Records**

- R11. The decision is recorded in N21.4 (superseding O3's Browse toggle and opening view, and M7.1's Esc routing in Browse while editing) and in `docs/design/decisions.md`; `screens.md` and its inventory describe the Browse placement.

### Scope Boundaries

- Add Note and Edit Note windows (N28 Option B) and iOS/iPadOS layouts keep their current behavior and code paths.
- No change to mask document semantics, the Occlusion field writer, or undo history rules (M8, M9).
- "Open in Edit Note Window" from the actions menu is deferred.
- The preview's web view and the canvas are not cross-faded; a plain swap is accepted.

---

## Planning Contract

### Key Technical Decisions

- KTD1. **Masks are edited in the Preview area, not among the fields.** The card part of `BrowsePreviewSection` hosts the canvas while editing; the field page keeps its place. (session-settled: user-directed — chosen over keeping the Mask Editor switch with less chrome (A) and the image as a form field like Add/Edit (B): removes the duplicate image and the mode that hid fields.)
- KTD2. **A pencil toggle enters editing; Front | Back keeps only card sides.** (session-settled: user-directed — chosen over a three-way Front | Back | Masks picker: one meaning per control, matching the Markup pattern of Preview and Photos.)
- KTD3. **Fields never hide in Mac Browse.** (session-settled: user-approved — chosen over hiding fields while masks show: fields stay readable while masks change.) Note: `editor/image-occlusion-notes` O3 says Browse opens on the mask editor. The N21.4 amendment supersedes O3 for Mac Browse, as N28 did for Add Note and Edit Note, and the matching unit test changes with it.
- KTD4. **Add/Edit and touch stay unchanged.** (session-settled: user-approved — chosen over redesigning every editor together: scope.) Every new branch is gated on a Mac-only host property so touch Browse keeps the legacy switch.
- KTD5. **`draft.showsMaskEditor` is the pencil state in Mac Browse.** It already drives `maskEditorVisible`, `acceptsMaskInput`, undo routing and the session's lifetime. The pencil binds to `draft.showsMaskEditor` itself, not `maskEditorVisible`, so it still turns on for unreadable masks (R7). A new host property, `editsMasksInPreview` (macOS, `browsing`, IO roles present), stops that flag from hiding the field page or refusing field focus, and joins `usesOcclusionForm` wherever the host preserves and restores text focus around mask activation. Every opening-view and Edit Note change is gated on it, so touch Browse keeps opening on the mask editor (KTD4). Rejected: a second flag on the inspector, which would duplicate `acceptsMaskInput`'s conditions.
- KTD6. **`OcclusionNoteEditor` gains a part.** Browse mounts `.fields` in the field slot (image loading, alerts, the field page) and `.masks` in the preview slot (canvas, picker, unavailable states, Change Image dialog and file importer). One host, one image session, one mask session; nothing reloads when the pencil toggles.
- KTD7. **`MaskEditorView`'s `formStyle: Bool` becomes a layout enum** (`standard`, `form`, `preview`). `preview` takes every keyboard and focus guard `form` has today: the WebKit and text-field responder checks in `commandsAvailable`, `acceptsKeyboardNavigation`, the arrow-key moves, and no automatic canvas focus when the canvas becomes enabled. Only its tool row differs: the form tool picker and fill well, then "Fit"/zoom and an actions menu holding Undo, Redo, card mode and a host-supplied Change Image; it never mounts the nested inspector. The canvas takes focus only when the pencil turns on.
- KTD8. **Card and mask linking lives in the inspector and the session.** `MaskEditorSession` gets `select(number:)` and `selectedNumber` (one card number, or nil for labels and mixed selections); `BrowseInspector` maps a number to a card by its ordinal (number = ordinal + 1). The view wires both directions and skips a write that would not change state, so the two never loop.
- KTD9. **Esc leaves editing only when the canvas would ignore it.** The canvas keeps Esc for an unfinished polygon or a label edit (M7.1); otherwise the Browse mask part handles Esc by turning the pencil off. Esc in a field keeps its current meaning.

### High-Level Technical Design

Directional only.

```mermaid
flowchart TB
  Header["Preview header: disclosure, Front|Back, Card i of k, pencil"] --> Card
  Card{"draft.showsMaskEditor"}
  Card -->|off| Web["BrowsePreviewCard (web page pair)"]
  Card -->|on| Masks["OcclusionNoteEditor part .masks: tool row + MaskEditorView(.preview)"]
  Split["VSplitView divider"] --- Editor
  Editor["Deck, Type, OcclusionNoteEditor part .fields, Empty Fields, Tags"]
  Masks -. "same FieldEditorHost, maskSession, occlusionImage" .- Editor
```

### Assumptions

- Grouped masks share one number, so selecting a card's number selects the whole group; this matches how cards are generated.
- The Browse card list's ordinals map to occlusion numbers as ordinal + 1 for the stock image occlusion note type and its clones.

### Sequencing

U1 records the decision first. U2 and U3 change shared editor code with unit tests. U4 builds the Browse surface on them. U5 adds the VM journey and screenshots.

---

## Implementation Units

### U1. Record the decision

- **Goal:** the contract, decisions log and screen inventory describe the new Browse behavior.
- **Requirements:** R11; KTD1–KTD4, KTD9.
- **Files:** `docs/design/native-interface-contract.md` (N21.4, new owner-decision bullet), `docs/design/decisions.md` (row 2026-11-29, `imageOcclusion.editor` / `browse.browser`), `docs/design/screen-inventory.yaml` and `docs/design/screens.md` (regenerate via `tools/mg design-docs --write`).
- **Approach:** state R1–R10 and R12 in contract prose, the supersession of O3 (toggle, opening view) and M7.1 (Esc) for Mac Browse, and that native acceptance is pending the built app. Use labels without trailing ellipses (N4).
- **Test expectation:** none -- documentation; `tools/mg design-docs` validates the inventory.
- **Verification:** `tools/mg design-docs` passes.

### U2. Host and session support

- **Goal:** the mask session can be live while the Browse field page stays visible and editable, and the session can select by card number.
- **Requirements:** R3, R8, R10; KTD5, KTD8.
- **Files:** `app/Packages/MeguriKit/Sources/Features/Editor/FieldEditorHost.swift`, `app/Packages/MeguriKit/Sources/Features/ImageOcclusion/Model/MaskEditorSession.swift`, `app/Packages/MeguriKit/Sources/AppModel/Browse/BrowseInspector.swift`; tests in `app/Packages/MeguriKit/Tests/AppModelTests/OcclusionNoteFlowTests.swift`, `app/Packages/MeguriKit/Tests/AppModelTests/BrowseInspectorTests.swift`, `app/Packages/MeguriKit/Tests/ImageOcclusionTests/MaskEditorCommandTests.swift`.
- **Approach:** add `editsMasksInPreview`; in the field-focus guards and `showFields` callers, treat "masks shown" as hiding fields only when it is false; add it beside `usesOcclusionForm` in the text-focus preservation around mask activation. On macOS only (KTD4), Browse opens IO notes with `showsMaskEditor = false`, resets it on a row change, and `editNote()` skips its IO special case; touch keeps both. Add `select(number:)`, `selectedNumber`, and an inspector helper mapping a number to a card index.
- **Test scenarios:**
  - Mac Browse IO note opens with `showsMaskEditor == false`, `maskEditorVisible == false`, fields shown.
  - Mac Browse with `showsMaskEditor = true`: `maskEditorVisible`, `acceptsMaskInput` true; field page not hidden; a field accepts focus; a field edit flushes into the patch alongside an unchanged Occlusion field.
  - Touch/browsing-off paths keep today's expectations, including touch Browse opening on the mask editor and Edit Note's IO case; the BrowseInspectorTests opening-view change is macOS-only.
  - Unreadable masks in Browse with the pencil on: `acceptsMaskInput` false, fields still editable, nothing written.
  - `editNote()` on an IO note focuses the first non-host field and leaves the pencil off.
  - `select(number: 2)` on a document with a two-shape group numbered 2 selects both; `selectedNumber` is 2; with a label or numbers 1 and 2 selected it is nil; an unknown number clears nothing and selects nothing.
  - Number-to-card mapping: ordinals [0, 1, 2] map number 3 to index 2; a number with no card returns nil.
- **Verification:** `tools/mg swift-test --package MeguriKit -- --filter "OcclusionNoteFlowTests|BrowseInspectorTests|MaskEditorCommandTests"` passes.

### U3. Preview layout of the mask editor

- **Goal:** `MaskEditorView` renders a compact single tool row for the preview area.
- **Requirements:** R5, R6; KTD7.
- **Files:** `app/Packages/MeguriKit/Sources/Features/ImageOcclusion/Canvas/MaskEditorView.swift`, `app/Packages/MeguriKit/Sources/Features/ImageOcclusion/Resources/*.xcstrings` (new labels if any), `app/Packages/MeguriKit/Sources/Features/Editor/OcclusionNoteEditor.swift` (call sites).
- **Approach:** replace `formStyle` with a layout enum; `.form` keeps today's Add/Edit row untouched; `.preview` shares every `.form` keyboard and focus guard (KTD7) and shows tool picker, fill well and reset, spacer, zoom menu, actions menu with history, mode and the optional Change Image action. Fallback order: one row; then the fill well and reset on a second row under the segmented tools; the tool menu only when the segmented tools alone do not fit at the pane's 280-point minimum.
- **Test scenarios:**
  - Existing `MaskEditorCommandTests` and canvas interaction tests pass unchanged for `.form` and `.standard`.
  - Preview layout exposes `io.tool.*`, `io.fill`, `io.zoom`, `io.commands`; no `io.inspector.toggle` (asserted in U5's UI test).
- **Verification:** `tools/mg swift-test --package MeguriKit -- --filter "ImageOcclusionTests"` passes; `tools/mg lint-ui` passes.

### U4. Browse inspector surface

- **Goal:** the pencil, the swap, the linked counter and the formatting-bar rule appear in the Note tab.
- **Requirements:** R1–R4, R7–R10, R12; KTD1, KTD2, KTD6, KTD8, KTD9.
- **Files:** `app/Packages/MeguriKit/Sources/Features/Browse/BrowseNoteTab.swift`, `app/Packages/MeguriKit/Sources/Features/Editor/OcclusionNoteEditor.swift`, `app/Packages/MeguriKit/Sources/Features/Browse/Resources/Localizable.xcstrings`.
- **Approach:** add `OcclusionNoteEditor.Part`; Browse fields slot uses `.fields` (no Mask Editor control, page always shown, natural height), preview slot uses `.masks` when the pencil is on. The `.masks` part shows the unreadable and no-roles messages itself, and drops the picker's ⌘V shortcut (paste stays on its button and drop). BrowseNoteTab shows the Empty Fields row and Tags section whatever the pencil state, and the field page and tags carry `.focusedValue(\.maskEditorCommands, nil)`. Header gains the pencil (`pencil` symbol, toggle button style, ⌥⇧⌘M, help and label "Edit Masks", id `browse.inspector.preview.editMasks`) bound to `draft.showsMaskEditor`, shown only for IO notes with roles; Front | Back disabled while on; turning on unfolds the preview and focuses the canvas; folding turns it off; turning off focuses the table. While on, the card part's minimum height grows per R12. Wire `onChange` of the selected number and of the card index per KTD8.
- **Test scenarios:** covered by U5's journey; unit-level state rules are in U2.
- **Verification:** `tools/mg build-app --platform mac` and `tools/mg build-app --platform ios-sim` succeed.

### U5. VM journey and screenshots

- **Goal:** prove the flow in the built Meguri Dev app and capture evidence.
- **Requirements:** R1–R10, R12.
- **Files:** `app/MeguriUITests/MacBrowseOcclusionTests.swift` (new), `docs/process/review-log/2026-11/29/browse-occlusion-preview-20261129.md` (new), `docs/process/verification-status.md`.
- **Approach:** add an IO note through Add (reuse `IOAddEditUITests` helpers or copy their minimal steps), open Browse, select it, and drive the pencil. Attach window screenshots (`.keepAlways`) in light and dark for viewing and editing states.
- **Test scenarios:**
  - Row selected: preview shows the card, pencil off, `editor.fields` and `browse.inspector.tags` visible, no `io.maskEditor.toggle`.
  - Pencil on: `io.editor.maskEditor` appears in the preview area and is taller than the 160-point default preview; `io.tool.*`, `io.fill`, `io.zoom` (reads "Fit") and `io.commands` present; no `io.inspector.toggle`; Front | Back disabled; fields and tags still present.
  - ⌥⇧⌘M turns the pencil on and off.
  - Card counter next while editing selects the next card's mask (selection handles shown / AX selected state); clicking mask 1 moves the counter to "Card 1 of 2".
  - With the pencil on and a mask selected: typing in Header then ⌘Z and Backspace edit the text while the masks stay unchanged; the Header edit and a tag added while the pencil is on persist after reopening the row.
  - Esc returns to the card on the same side; pencil off.
  - Editing state captured at the inspector's 320-point ideal width.
- **Verification:** `tools/mg ui-test --platform mac --suite MacBrowseOcclusionTests` passes in the VM; screenshots copied into the review log's evidence and attached to the PR via `gh`.

---

## Verification Contract

| Check | Command | Proves |
|---|---|---|
| Design docs | `tools/mg design-docs` | U1 inventory and generated screens |
| Swift units | `tools/mg swift-test --package MeguriKit -- --filter "OcclusionNoteFlowTests\|BrowseInspectorTests\|MaskEditorCommandTests\|ImageOcclusionTests"` | U2, U3 |
| UI lint | `tools/mg lint-ui` | no raw custom values |
| Mac build | `tools/mg build-app --platform mac` | U3, U4 compile |
| iOS build | `tools/mg build-app --platform ios-sim` | touch paths untouched compile |
| VM journey | `tools/mg ui-test --platform mac --suite MacBrowseOcclusionTests` | U5 flow and screenshots |
| Existing IO journey | `tools/mg ui-test --platform mac --suite IOAddEditUITests` | Add/Edit unchanged |
| Static checks | `tools/mg static-checks` | trailers, session records |

GitHub Actions runs the Linux suites, similarity and the AI reviewer on the PR.

## Definition of Done

- R1–R12 met; every unit's verification passed or is recorded as queued with its reason.
- Commits carry `Role: implementer`, `Spec:` (`editor/image-occlusion-notes#O3`, `editor/mask-editor#M4`, `editor/mask-editor#M7`, `R1987`) and the recorded `Session:` trailer.
- Review log and verification status updated; PR body carries light and dark screenshots of viewing and editing states uploaded with `gh`.
- No abandoned-attempt code left in the diff; Add/Edit and touch behavior unchanged.
- CI decided on the PR.
