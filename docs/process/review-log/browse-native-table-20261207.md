# Browse native results table

Base `db39bd47e` (PR #312, `unit/browse-whole-list`). Session `s-20261206T203438Z-2a03305a` (implementer, Claude).

Antoine reported on 2026-12-06 that Browse on the Mac was not smooth when he dragged the scroller fast, and that Today was slow to open after such a drag. He said that performance is critical.

## Cause

A `perf-ui` probe (scratch, not merged) moved the 150k table's clip view 4,000 points a frame for 60 frames, as a scroller drag does. SwiftUI's `Table` took 30–102 s for those 60 frames. Its slowest frame took 0.7–2.5 s, and a second pass was slower than the first. Cells that drew nothing cost the same. The time went to SwiftUI's table itself, not to the cells or to the row reads.

## Change

- On the Mac, Browse's results are drawn by AppKit's `NSTableView` in an `NSViewRepresentable` (`BrowseNativeTable.swift`). It asks only for the rows on screen and reuses a few cell views.
- It keeps the SwiftUI table's behaviour:
  - the state column first, sortable headers, and the header bridge's column chooser, order and widths;
  - selection both ways;
  - Return opens the inspector, Space toggles the Card Preview, and a double click opens it;
  - the row menu on the selection or on the clicked row;
  - dimmed rows during a search;
  - the scroll target and the kept row;
  - the identifiers the UI suites read.
- Rows are redrawn when their page arrives. An observation per page drawn triggers it.
- `native-interface-contract.md` N21.3 records the exception to the SwiftUI `Table` contract.
- `BrowserSearchPerfTests.testScrollerDragWholeCollection` is a new perf case. The hook `browseScrollerDrag` moves the clip view 4,000 points a frame for 60 frames and reports the total and slowest frame times. The case fails if the table did not move.

## Reviews

- **Codex, on 125cae7fd** — three P2 and two P3 findings, all fixed in f4fdd8ac8:
  - A focus request could be lost when a new table was made, or replayed by a later one. Now the model holds a pending request until a table takes it, once.
  - A table shown again replayed an old scroll target over a kept row 0. Now only a new list's table scrolls to the target.
  - A held Space closed and reopened the Card Preview. Now repeats are ignored.
  - A page read off screen redrew the rows on screen. Now only a page on screen does.
  - A right-clicked row outside the selection was not outlined. Now the menu goes through `NSTableView.menu(for:)`.
- **Own finding, fixed in 7fd85b613** — a table made for a new list scrolled to its target before it was laid out. `scrollRowToVisible` then put the first row under the column header, and a click on a row's place hit the row above (MacBrowseInspectorTests, tags). The scroll now waits for layout and keeps rows out from under the header.
- **CodeRabbit, on PR #315** — four minor findings, all fixed in 79bf58317:
  - A deferred scroll could follow a newer one. It now gives way to the newer target.
  - The drag hook counted frames that did not move the table. It now counts only frames that moved the clip view.
  - The drag case claimed a top-to-bottom drag. Its comments now say 4,000 points a frame, about 160 rows, the distance the SwiftUI probe used.
  - FilteredStudyUITests read the rows' identifiers before the cards were read. It now waits for them.
  - Reruns on 79bf58317 passed: FilteredStudyUITests 3 of 3 (`ui-test/20261206T235658Z-68162`), and the drag case with 60 of 60 frames moved, 2.2–2.3 s in total, slowest frame 20–25 ms (`perf-ui/20261206T235150Z-65309`).
- **Own finding, fixed in 387d0aed0** — columns are not selectable, as in SwiftUI's table.

## Verification

- Browse model tests: 74 of 74 passed (`swift-test/20261206T222616Z-5821`). The new test covers the focus request and the kept row.
- Mac UI suites in the VM, on 7fd85b613 (`ui-test/20261206T230030Z-26296`), passed:
  - Commands, Card Preview window, Tags autocomplete (light and dark), and the first row below the header.
- Earlier on the branch (`ui-test/20261206T204514Z-79127`, `ui-test/20261206T221655Z-107`), these passed too:
  - Columns, Sheets, Find, Occlusion, Sidebar filter and delete key, Tag deletion, Navigation feedback, Filtered study, and ReviewEditor (apart from the cases below).
- These fail on master too (`7d12b428b`, `ui-test/20261206T220207Z-90414` and `ui-test/20261206T231354Z-28991`), so they are inherited, not caused by this change:
  - `MacBrowseColumnsTests.testHeaderDragAndResizeLight`: the synthesized drag reaches the header but no column moves.
  - `MacBrowseInspectorTests.testCommandVPastesBitmapAtCaretAndPersists`.
  - `MacBrowseInspectorTests.testPinnedPreviewInteractions`.
  - `ReviewEditorRegressionMacUITests.testMainCloseCancelsCleanEditThenClosesAndQuitStillGuardsDirtyAdd` and `testMainCloseLeavesCleanAddOpenAndReopensTheSameWorkspace`.
- Performance on the 150k collection in the VM, on 7fd85b613:

  | Case | SwiftUI `Table` | `NSTableView` |
  |---|---|---|
  | Scroller drag, 60 frames of 4,000 pt: total | 30–102 s (probe) | 2.3–2.5 s (`perf-ui/20261206T232929Z-38571`) |
  | Scroller drag: slowest frame | 0.7–2.5 s | 21–45 ms |
  | 240 jumps of 40 rows: elapsed (3.8 s nominal) | 18.6 s (#312) | 8.3–9.7 s (`perf-ui/20261206T231650Z-31615`) |
  | Frames with an unread row near the target | 0 of 240 | 0 of 240 |
  | Memory peak in the jump case | 1,002–1,013 MB (#312) | about 500 MB |
  | Hitches recorded | none | none |

- The first run of the scroller-drag case (`perf-ui/20261206T231650Z-31615`) timed out on the accessibility query for the first row before it scrolled. That query also times out on master. The rerun passed.
- **Not verified:** a real scroller drag by Antoine on his collection, Today right after such a drag, and VoiceOver reading of the new table.
