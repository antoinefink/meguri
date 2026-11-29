---
title: Browse on iPhone and the iPhone Duo - Plan
type: feat
date: 2026-11-29
execution: code
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
---

# Browse on iPhone and the iPhone Duo - Plan

## Goal Capsule

- **Objective.** On an iPhone and an iPhone Duo in every position, a person can open Browse from the tab bar, narrow the cards with visible filters, read a card and its fields, edit a field with one tap, and act on cards, without needing a Mac.
- **Means.** A touch Browse root over the existing cross-platform `BrowseModel`: a two-line results list under a filter bar (KD1), a read-first note page (KD2), a split on the opened Duo held wide (KD3) and one column held tall (KD4); KTD1 to KTD7 own the mechanisms.
- **Authority.** This plan's Key Decisions and Requirements, then `specs/browser/workspace.md` (V7, V8, V12, V14, V15 as amended by U1), then `docs/design/native-interface-contract.md` (N13, N21, N26 as amended by U1). The options page `build/design/browse-touch/index.html` (machine-local; published at https://claude.ai/artifact/LgGofAQaJow9sF5RGiSUcD) illustrates; the Requirements govern any disagreement.
- **Stop conditions.** Stop if turning Browse on for the iPhone would change the iPad sidebar or any Mac behaviour. Stop if the note page cannot save edits through `BrowseInspector`'s existing save path. Never read `oracle/`, `refs/`, `local-data/` or Anki source.
- **Execution profile.** One pull request against `master`. The agent implements in this worktree, verifies through `tools/mg` (Apple builds on the host; simulators and UI suites in the macOS test VM), attaches simulator screenshots with `gh pr create --attach`, and opens the PR. Antoine merges.

---

## Product Contract

### Summary

Browse becomes the third tab on the iPhone and the Duo (Decks, Statistics, Browse, Settings). The tab shows one results list of two-line rows under a bar of filter buttons, with the search field above it holding words only. A tap opens a note page that shows the card first and its fields as text that turn editable on tap. On the Duo opened and held wide, the list and the note page sit side by side; held tall, the Duo behaves as an iPhone. Swipes, touch and hold, and Select mode act on cards as the specification already describes.

### Problem Frame

Browse exists only on the Mac. On the iPhone a person who half remembers a card, wants to fix a typo, or wants to suspend a leech has no way to find it outside review. The 2026-11-20 touch design (V14.3, N21.10) was written before the Mac gained its filter bar (2026-11-24) and its read-first inspector (2026-11-23); Antoine chose on 2026-11-29 to follow those newer Mac designs on touch instead.

### Key Decisions

- KD1. **One list under a filter bar.** (session-settled: user-approved — chosen over 1A, filters in a Filters sheet with tokens in the search field, and 1B, a filters-first page with counts: the query stays visible and each filter changeable in place, as on the Mac, while the phone's field is half as wide.) Governs R3, R4, R5, R6.
- KD2. **A tap pushes a read-first note page.** (session-settled: user-approved — chosen over 2A, round 7's Edit Note form, and 2C, a half-height sheet over the list: looking is the default on a phone and editing is one tap, with the Mac inspector's content and order.) Governs R8, R9, R10, R11.
- KD3. **The Duo opened wide shows the list beside the note page.** (session-settled: user-approved — chosen over 3B, the filters beside the list: the second half shows the card while scanning, as Decks shows the deck beside its list.) Governs R12, R13.
- KD4. **The Duo held tall is one column, as the iPhone.** (session-settled: user-approved — chosen over 4B, the list above the fold and the note below: no third layout, and Decks and Settings are one column held tall.) Governs R14.

### Requirements

**The tab**

- R1. On the iPhone and the Duo, the tab bar shows Decks, Statistics, Browse, Settings in that order whenever a collection is open; the iPad and the Mac are unchanged.
- R2. Every existing way into Browse works on the iPhone and the Duo with the search it carries: the deck menu's Browse Cards, review's Show in Browse, deck import's Show, and `meguri://` Browse links (V15).

**Finding cards**

- R3. The Browse tab's navigation bar shows the inline title Browse, an icon-only Undo (`arrow.uturn.backward`, named "Undo <step>" per V8.3, disabled when nothing can be undone), a More menu (`ellipsis.circle`) and the Add menu; under it the system search field, always shown under the bar, holds plain words only, with the system's suggestions.
- R4. Under the search field a filter bar shows one system menu button per query token (kind in the secondary colour, "is not" when negated, then the values; a flag's colour dot; an advanced token's text in the secondary colour); its menu is the token's menu of `search/filter-tokens` T10 (values with checks, Is / Is Not, Add Another, Remove Filter).
- R5. The filter bar always ends with a Filter button (`plus`) listing the kinds in the Mac's order and the saved searches; choosing a kind puts the focus in the search field with that kind's values as its suggestions; choosing a saved search applies it. When the query has a token, Clear follows and empties the query.
- R6. The More menu holds Cards / Notes, Sort By (the sortable columns of the shown set, then Ascending / Descending), Select, and Note Types (pushes the Note Types list).
- R7. The list is a list of two-line rows in the system's inset grouped style: the Sort Field text; under it, in the secondary colour, the Answer and the card type joined with " · " (Notes mode: the note type and "<k> cards"); trailing, the due date (V5.2) with the state symbol (V2.5) before it; a suspended row's text is secondary. The count of results is in the list's footer. Empty, no-results and error states are the Mac's (`browse.browser` states).

**Reading and editing a note**

- R8. A tap on a row selects it and opens the note page: the card preview (front and back, a sound control when it has audio), then Deck and Type rows, then the note's fields in the order and look of the Mac inspector's Note tab (V12, Option A), then the Tags section.
- R9. A field shows as plain text and becomes editable when tapped, with the touch keyboard bar of Edit Note (Bold, Italic, Underline, Cloze, previous and next field, HTML); edits save as on the Mac inspector (on leaving the field, on leaving the page, on backgrounding) and can be undone.
- R10. The note page's navigation bar holds Previous and Next (`chevron.up`, `chevron.down`), which move to the adjacent result and keep the page, disabled at either end, and a More menu: Card Info (shows `CardInfoView` for the shown card), then the card's commands (Suspend Card or Unsuspend Card, Flag, Change Deck), then Delete Note in red, which follows V8.2's question. After Delete Note the page shows the row the list makes current; when no result is left, the page pops to the list (one column) or the trailing half shows the no-results state (opened Duo).
- R11. Leaving the note page saves any edit in progress before the list shows again.

**The Duo**

- R12. On the Duo opened and held wide, the list takes the leading half and the note page the trailing half; a tap on a row changes the trailing half and the list stays; nothing interactive sits on the fold.
- R13. With no row chosen on the opened Duo, the trailing half shows the first result; in Select mode it follows V7 (no rows: No Selection; one row: that note; several: the summary with their commands).
- R14. On the Duo folded or opened and held tall, Browse is the iPhone's one column; changing position keeps the query, the selection and the note shown (a note the person chose beside the list is pushed when the Duo folds, the first result shown by default is not; a pushed note shows beside the list when it opens wide).

**Acting on cards**

- R15. Swipe left on a row shows Suspend (or Unsuspend), Flag and Delete, a full swipe doing the first; touch and hold shows the row's menu (N21.5's commands).
- R16. Select (More menu) starts the multiple selection of V14.2: a bar under the list holds Change Deck, Tags (Add Tags, Remove Tags), Suspend (Unsuspend when every target is suspended), Flag and More (the other V8.1 commands). Select starts with no row selected; the title reads "<s> Selected"; Select All selects every result; Done leaves Select mode and returns to the row viewed before, or to the first result when that row no longer exists.

### Scope Boundaries

- The iPad keeps Browse hidden; its layout is a separate unit (verification-status row "Browse shell on the iPad", U278's iPad part).
- No Filters sheet, no tokens in the touch search field (superseded by KD1).
- No change to the Mac's Browse, its menus or its column sets.
- Field columns, column chooser and column set editing are not offered on touch; the touch rows use a fixed column list (KTD2).
- Not built: a native SwiftUI field editor; the note page uses the existing web field editor (KTD3).

### Deferred to Follow-Up Work

- The iPad's Browse layout (V14.1's iPad part).
- Statistics' Show in Browse (U303) and Note Types' Show Notes (U287): both are unwired seams on every platform today.
- Snapshot-matrix baselines for the new touch screens on the foldable runtime (foldable cells stay deferred in `SnapshotMatrix` until that job renders them).

---

## Planning Contract

### Key Technical Decisions

- KTD1. **Turn Browse on for the phone family only.** `AppSection.productSidebar(on:statistics:)` gains `.browse` for `.phone` and keeps `.pad` unchanged; the tab filter in `CompactRootView` then shows it and `deckImportBrowseAvailable` turns the entry points on (R1, R2). The idiom, not the size class, decides, as N13.1 requires.
- KTD2. **A row column override in `BrowseResults`, not a change to the synced set.** `BrowseResults` gains a per-layout column list that the private `shownColumns(_:_:)` helper returns when set, so `run`, `setMode`, the list-arrival check and `refreshColumnSet` all keep it: Cards `noteFld, answer, template, cardDue`; Notes `noteFld, note, template, cardDue`. Sort and the stored set stay the set's; Answer loads through the existing `fetchQA` path because `answer` is in the list (R7). Rejected: adding `answer` to the synced set, which would change the Mac's and Anki's columns.
- KTD3. **The note page reuses `FieldEditorHost` in Browse mode.** The `makeRuntime` installer moves out of `BrowseView`'s macOS-only `onAppear` into a `BrowseModel` extension beside `useFormatter`, called on both platforms, so iOS gets the same `BrowseFieldRuntime` (`browsing = true`, `show(media:)`), which already draws the fields as a plain list editable on tap and supplies the touch keyboard bar (R8, R9). Saving stays `BrowseInspector`'s (`saveNow`, `browseLeft`, `flushForBackground`). Rejected: `EditNoteFlow`, which is bound to the review.
- KTD4. **`BrowseView`'s iOS branch is the touch root and owns Browse's lifecycle.** No second root is added: `BrowseView` already compiles on iOS with `useFormatter`, `appear()`, `BrowseCommandFeedback` and the empty states; its `#else` detail and toolbar become the touch screen. It calls `appear()` on appear, takes `navigation.browseSearch` on appear and on change (as `BrowseSidebarHost` does on the Mac), and calls `disappear()` when the tab's root leaves the screen and before folding changes layout, so the inspector saves (R2, R11).
- KTD5. **The note page follows the Decks pattern: a flag in `AppNavigation`, derived into the path.** A row tap sets `showsBrowseNote` (the automatic first-row selection does not); `compactPath(.browse)` returns `[.browseNote] + path(.browse)` while it is set and `setCompactPath` clears it on a pop, as `showsDeckPage` does for `.deckPage`. The split's detail shows the page for `results.currentIndex` whatever the flag says. Folding and opening therefore keep the note with no layout hook (R14). State lives in `AppNavigation` and `BrowseModel`, never in a view (app/AGENTS.md).
- KTD6. **The split mirrors the Decks split.** `CompactRootView` adds a Browse branch with the Decks condition (`sizeClass == .regular && !isUpright`): a `NavigationSplitView` with the list column (`List(selection:)` bound to the results selection, no painted selection, N26.1) and the note page as detail, `.balanced`, no sidebar toggle. The column's width keeps its trailing edge off the 40-point fold, checked in a capture (R12).
  Changed 2026-11-29 (Antoine on the opened-Duo capture: the list did not take the left side and did not look like Apple's): a `NavigationSplitView` caps its leading column short of the fold, so the opened Duo lays Browse out with `FoldAvoidingRow`, two stacks, the list filling the leading half up to the fold as a plain list and the note page the trailing half.
  Changed again 2026-11-29 (Antoine picked option B of the opened-Duo options canvas): back to a `NavigationSplitView`, the list in its sidebar column in the system's sidebar style (rounded selection, N26.1), as wide as the system allows toward the fold, the note page in the detail with `FoldClearance`.
- KTD7. **The touch filter bar reuses the Mac bar's token button.** The Mac filter bar's token button and its list of filter types leave the macOS gate and serve both bars. On touch they sit in one row that scrolls sideways, then a Filter menu and Clear. On iOS the search field takes the Mac's text-only binding and the navigation bar placement of Home's deck search. N21.10 records this as the screen's touch exception, for the need N21.2 gives on the Mac (R4, R5).

### High-Level Technical Design

```mermaid
flowchart TB
  Tab[CompactRootView Browse tab] -->|regular width and wide| Split[NavigationSplitView]
  Tab -->|otherwise| Stack[NavigationStack compactPath browse]
  Split --> ListCol[BrowseView iOS: BrowseTouchList with selection]
  Split --> Detail[BrowseNotePage for currentIndex]
  Stack --> Root[BrowseView iOS: BrowseTouchList]
  Root -->|tap row: select and set showsBrowseNote| Page[BrowseNotePage via Destination.browseNote]
  ListCol --> Model[BrowseModel shared with Mac]
  Detail --> Model
  Root --> Model
  Page --> Model
  Model --> Results[BrowseResults row column override]
  Model --> Inspector[BrowseInspector with FieldEditorHost runtime]
```

### Assumptions

- The two-line row's Notes-mode second line uses the Note Type cell and the Cards (`template`) count cell of `browser/columns` C8.
- Screenshots of the opened Duo come from the shell route `browse/touch/list` captured on a leased foldable after `tools/mg sim-posture open`; when the posture cannot be set headlessly (calibration is an operator step), the R12 capture is recorded as queued in the PR rather than faked with a screen route.

### Sequencing

U1 first (docs and spec text), then U2 (model seam) and U3 (tab and lifecycle), then U4 (list and filter bar), U5 (note page), U6 (Duo split), U7 (actions), U8 (test hooks, screenshots and UI tests).

---

## Implementation Units

### U1. Spec, contract and decision record

- **Goal:** The written design matches KD1 to KD4 before code relies on it.
- **Requirements:** R1 to R16 (as documentation).
- **Dependencies:** none.
- **Files:** `specs/browser/workspace.md` (V14.1's Duo bullet, V14.3), `docs/design/native-interface-contract.md` (N21.2's last bullet, N21.7's Duo bullet, N21.10), `docs/design/screen-inventory.yaml` (`browse.browser` entry), `docs/design/screens.md` (regenerated), `docs/design/decisions.md` (one row: Antoine's pick of 1C, 2B, 3A, 4A on 2026-11-29, chat).
- **Approach:** Rewrite the touch text in place with dated "Changed 2026-11-29" notes, as N21.2's 2026-11-24 change does; record the touch filter bar's exception in N21.10 (KTD7); regenerate `screens.md` with `tools/mg design-docs --write`.
- **Test expectation:** none -- documentation; `tools/mg design-docs` must pass.
- **Verification:** `tools/mg design-docs` passes; no text still describes a Filters sheet or a tap to Edit Note for the iPhone.

### U2. Row column override in BrowseResults

- **Goal:** The touch list can ask for its own columns without writing the synced set (KTD2).
- **Requirements:** R7.
- **Dependencies:** none.
- **Files:** `app/Packages/MeguriKit/Sources/AppModel/Browse/BrowseResults.swift`, `app/Packages/MeguriKit/Tests/AppModelTests/BrowseResultsTests.swift`.
- **Approach:** Add a settable row-columns option per mode, read in `run`; the stored set, sort and Mac path stay unchanged when it is nil. Changing it reruns the search.
- **Patterns to follow:** `shownColumns(_:_:)`, `BrowseResultsTests` with `FakeSearchSession`.
- **Test scenarios:**
  - With the override set for Cards, a search asks the session for `noteFld, answer, template, cardDue` and the rows carry four cells.
  - With the override set, Answer cells go from pending to text after the QA fetch.
  - With the override nil, the columns requested equal the set's shown columns (the Mac path).
  - Setting the override does not write `meguriBrowserColumnSets`.
  - With the override set, an arriving list and a whole-collection change set keep the override columns.
  - Switching to Notes mode uses the Notes override list.
- **Verification:** `tools/mg swift-test --package MeguriKit` passes the new and existing Browse tests.

### U3. The Browse tab on the phone and its lifecycle

- **Goal:** Browse shows as the third tab on the iPhone and the Duo and its entry points work (KTD1, KTD4).
- **Requirements:** R1, R2, R11.
- **Dependencies:** U2.
- **Files:** `app/Packages/MeguriKit/Sources/AppModel/Navigation/Section.swift`, `app/Packages/MeguriKit/Tests/AppModelTests/AppNavigationTests.swift`, `app/Meguri/Shell/SectionDestinationView.swift`, `app/Meguri/Shell/CompactRootView.swift`, `app/MeguriUITests/StatisticsCompactUITests.swift`, `app/Packages/MeguriKit/Sources/Features/Browse/BrowseView.swift`.
- **Approach:**
  1. `productSidebar` includes `.browse` for `.phone` only.
  2. `sectionRoot`'s `.browse` case shows `BrowseView` on iOS too.
  3. `BrowseView`'s iOS branch installs the formatter and the field runtime (KTD3), calls `appear()`, takes `browseSearch` on appear and change, and calls `disappear()` on leaving.
- **Test scenarios:**
  - `productSidebar(on: .phone, …)` contains `.browse`; `.pad` does not.
  - The compact tab order is Decks, Statistics, Browse, Settings (UI test updated from three tabs).
  - Setting `navigation.browseSearch` then `show(.browse)` selects the Browse tab and runs that search (model test over `BrowseModel.takeEntrySearch`).
- **Verification:** model tests pass; the iOS simulator build succeeds; a Show in Browse from a deck menu lands on the Browse tab with the deck token.

### U4. The touch list, search field and filter bar

- **Goal:** The results list with its two-line rows, the text-only search field, the filter bar and the More menu (KD1, KTD7).
- **Requirements:** R3, R4, R5, R6, R7.
- **Dependencies:** U2, U3.
- **Files:** new `app/Packages/MeguriKit/Sources/Features/Browse/BrowseTouchList.swift`, new `app/Packages/MeguriKit/Sources/Features/Browse/BrowseTouchFilterBar.swift`, `app/Packages/MeguriKit/Sources/Features/Browse/BrowseFilterBar.swift` (chip and kinds out of the macOS gate), `app/Packages/MeguriKit/Sources/Features/Browse/BrowseSearchField.swift` (iOS text-only binding and drawer placement), `app/Packages/MeguriKit/Sources/Features/Browse/BrowseView.swift` (iOS detail and toolbar, Undo), Browse strings in `app/Packages/MeguriKit/Sources/Features/Browse/Resources`, `app/Packages/MeguriKit/Tests/BrowseTests/` (row text helper tests).
- **Approach:** Rows page through `results.row(at:)` and `rowAppeared` as `BrowseTable` does; the row's texts come from a small pure helper over `BrowseShownRow` cells and the formatter, so it is unit-testable. Sort By calls `results.sort(by:)`. Accessibility identifiers `browse.touch.row.<id>`, `browse.filterBar.token.<i>`, `browse.filterBar.add`, `browse.filterBar.clear`, `browse.toolbar.more`.
- **Patterns to follow:** `BrowseTable` paging, `BrowseFilterBar` (Mac) for token labels, `BrowseTokenMenu`, `BrowseStateCell.symbol`.
- **Test scenarios:**
  - A Cards row with Sort Field "Front A", Answer "Back A", card type "Card 1" and due today gives the title "Front A", the subtitle "Back A · Card 1" and the trailing "Today".
  - A row whose Answer is still pending gives the card type alone as the subtitle.
  - A Notes row gives "Basic · 2 cards".
  - A suspended row reports the secondary style.
- **Verification:** unit tests pass; an iPhone screenshot shows the list, the filter bar with two tokens and the Filter button.

### U5. The read-first note page

- **Goal:** The pushed or beside-list note page with preview, fields, tags, Previous and Next, and More (KD2, KTD3).
- **Requirements:** R8, R9, R10, R11.
- **Dependencies:** U3, U4.
- **Files:** new `app/Packages/MeguriKit/Sources/Features/Browse/BrowseNotePage.swift`, `app/Packages/MeguriKit/Sources/Features/Browse/BrowseView.swift` (runtime installer moved into a `BrowseModel` extension), `app/Packages/MeguriKit/Sources/Features/Browse/BrowseTouchList.swift` (row tap: select and set `showsBrowseNote`), `app/Packages/MeguriKit/Sources/AppModel/Navigation/AppNavigation.swift` (`showsBrowseNote`), `app/Packages/MeguriKit/Sources/AppModel/Navigation/Section.swift` (`Destination.browseNote`), `app/Meguri/Shell/SectionDestinationView.swift`, `app/Packages/MeguriKit/Tests/AppModelTests/BrowseInspectorTests.swift` or a new `BrowseTouchNavigationTests.swift`.
- **Approach:** The preview is `CardWebView(pair: inspector.preview.pair)` with a side control and replay; Deck and Type lift the iOS branches already written in `BrowseNoteTab.selectionRows`; fields are `FieldEditorView(host:)` of the inspector's runtime; Card Info shows `CardInfoView(model: inspector.cardInfo)` in a sheet; presenting it sets `inspector.cardInfo.active = true` and calls `cardInfo.show(card: inspector.infoCard)`, and closing it sets `active` back (the stored inspector tab is untouched). Tags is a native row: plain text until tapped, then the space-separated text field of the iOS Add Tags sheet, saved through `inspector.setTags` when it loses focus. Previous and Next move `results.select([i ± 1])`. Undo is the first item of More. Identifiers `browse.note.*`.
- **Patterns to follow:** `BrowseNoteTab` (Mac) order, `ReviewCardHost` for the preview, `EditNoteView` error strings.
- **Test scenarios:**
  - Next from row 3 of 10 selects row 4; Next on the last row is disabled; Previous on row 0 is disabled.
  - With the iOS runtime installed, the inspector's `canEditNote` is true for a loaded note (model test with the fake backend and a fake runtime factory).
  - Leaving the page calls `browseLeft()` so a pending edit is saved.
  - Changing the tags and leaving the page saves them through `setTags`.
  - After Delete Note with rows left, the page shows the new current row; with none left, `showsBrowseNote` clears.
- **Verification:** an iPhone screenshot shows the preview, Deck, Type, fields and tags; editing a field and going back keeps the edit.

### U6. The Duo opened wide

- **Goal:** List beside the note page held wide; one column held tall; the note moves between them on a position change (KD3, KD4, KTD5, KTD6).
- **Requirements:** R12, R13, R14.
- **Dependencies:** U4, U5.
- **Files:** `app/Meguri/Shell/CompactRootView.swift`, `app/Packages/MeguriKit/Sources/AppModel/Navigation/AppNavigation.swift` (`compactPath(.browse)` derived from `showsBrowseNote`), `app/Packages/MeguriKit/Sources/Features/Browse/BrowseInspectorView.swift` (summary view out of the macOS gate), `app/Packages/MeguriKit/Tests/AppModelTests/AppNavigationTests.swift`.
- **Approach:** Branch beside the Decks split; with no selection when the split appears and results exist, select row 0; Select mode in the split shows the several-rows summary (the iOS form of `BrowseSelectionSummaryView`, lifted out of the macOS gate) in the detail.
- **Test scenarios:**
  - With `showsBrowseNote` set, `compactPath(.browse)` starts with `.browseNote`; popping it clears the flag and keeps the selection.
  - A row tap sets the flag; the automatic first-row selection does not, so folding then shows the list.
  - The split appearing with an empty selection selects row 0 once results exist.
- **Verification:** model tests pass; a screenshot at the inner display's size shows the list and the note page with the fold between them and no control on it.

### U7. Swipes, touch and hold, Select mode

- **Goal:** Acting on one row or many from touch (V14.2, V14.3).
- **Requirements:** R15, R16.
- **Dependencies:** U4.
- **Files:** `app/Packages/MeguriKit/Sources/Features/Browse/BrowseTouchList.swift`, new `app/Packages/MeguriKit/Sources/Features/Browse/BrowseSelectBar.swift`, `app/Packages/MeguriKit/Sources/Features/Browse/BrowseCommandsView.swift` (iOS use of `BrowseRowMenu` and `BrowseCommandFeedback`), `app/Packages/MeguriKit/Tests/AppModelTests/BrowseCommandsTests.swift`.
- **Approach:** Swipe actions call `commands.perform(_:on:)` for the row's index; the context menu is `BrowseRowMenu`; Select mode is `List`'s edit mode bound to `results.selection`, which entering Select empties and Done restores to the row viewed before; the bar's commands use `commands.state(_:rows:)` for enabling and titles; `BrowseCommandFeedback` presents the questions and sheets.
- **Test scenarios:**
  - The swipe's first action is Unsuspend for a suspended row and Suspend otherwise.
  - The bar's Suspend reads Unsuspend when every selected row is suspended.
  - Select All in Select mode selects every result, not only the rows on screen (`results.selectAll`).
  - Entering Select mode after viewing a row shows no row selected.
  - A swipe Delete of a one-card note, then Undo, restores its row.
- **Verification:** model tests pass; a screenshot shows Select mode with two rows selected and the bar.

### U8. Test hooks, screenshots and UI tests

- **Goal:** Routes that show the touch screens with sample data, the screenshots for the PR, and UI tests for the tab and the note page.
- **Requirements:** R1, R7, R8, R12.
- **Dependencies:** U4, U5, U6, U7.
- **Files:** `app/Meguri/TestHooks/BrowseRoutes.swift`, `app/Meguri/TestHooks/BrowseSampleSession.swift` (Answer text, a sample inspector backend), new `app/MeguriUITests/BrowseTouchUITests.swift`, `app/MeguriSnapshotTests/TestHooks/RouteRegistryTests.swift` and `app/MeguriUITests/TestHooksTests.swift` if route lists are enumerated there.
- **Approach:** Add literal shell routes `browse/touch/list`, `browse/touch/filters`, `browse/touch/note` and `browse/touch/select`; capture each with `tools/mg screenshot` on `iphone` and `foldable`, and `browse/touch/list` on a leased foldable opened with `tools/mg sim-posture open` for R12 (queued in the PR when the posture cannot be set).
- **Test scenarios:**
  - On the iPhone, the Browse tab shows rows with identifiers `browse.touch.row.<id>` and the filter bar's Filter button.
  - Tapping a row pushes the note page (`browse.note.preview` exists) and Back returns to the list.
- **Verification:** `tools/mg ui-test --platform iphone --suite BrowseTouchUITests` passes in the VM; screenshots exist for every route.

---

## Verification Contract

| Check | Command | Proves |
|---|---|---|
| Design docs | `tools/mg design-docs` | U1's inventory and generated screens match |
| Model tests | `tools/mg swift-test --package MeguriKit` | U2, U3, U4, U5, U6, U7 behaviour |
| UI lint | `tools/mg lint-ui` | no raw values, no painted selection |
| iOS build | `tools/mg build-app --platform ios-sim` | the touch views compile with the app |
| Mac build | `tools/mg build-app --platform mac` | the Mac Browse is unchanged and still compiles |
| UI tests | `tools/mg ui-test --platform iphone --suite BrowseTouchUITests` and `--suite StatisticsCompactUITests` | the tab, list and note page on a simulator |
| Screenshots | `tools/mg screenshot --route <route> --platform iphone` and `--platform foldable` | the images attached to the PR |
| Linux suites | GitHub Actions on the PR | similarity, static checks, the rest |

## Definition of Done

- Every unit's verification holds and the checks above pass, or a queued VM run is recorded as queued.
- Commits touching `app/` carry `Role: implementer`, `Spec:` (V14, V15, V12, R1987) and the recorded `Session:` trailers.
- The PR body carries the screenshots, attached with `gh pr create --attach`, and lists anything unverified.
- No experimental or abandoned code remains in the diff.
