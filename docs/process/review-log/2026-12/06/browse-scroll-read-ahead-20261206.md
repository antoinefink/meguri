# PR #309 Browse scroll read-ahead

Base `c149f6af69f286b4aebfa7ec4fff919802c3f167`. Antoine reported on 2026-12-06 that a fast scroll in the Mac Browse table showed empty rows, and asked for scrolling without them, as in Anki. Session `s-20261206T135546Z-1690f592` (implementer, Claude).

## Cause

- Browse reads rows in pages of 200 on the serial query lane, at most two at a time.
- It read one page on each side of the last row whose state cell fired `onAppear`. On the Mac those events lag a fast scroll, as the V1 scroll-position work had already recorded on 2026-11-23. So the table drew rows before they were read.

## Change

- The Mac table's scroll reporter sends the rows on screen to `BrowseResults.rowsShown` each time the clip view moves.
- The model reads the pages on screen first. Then it reads three pages ahead in the direction of the scroll, then one page behind.
- Question and Answer cells wait while any row read is in flight.
- `browser/workspace` V17 records the read-ahead, marked "changed 2026-12-06 (scroll read-ahead)".

## Reviews

- An independent Claude review found four issues. A reporter left on a replaced table could stop the cell-driven reads. A failing page could hold back Question and Answer cells. Browse read rows it did not need while it was left or restored. A new list started reading at the old position. 7fd6b6b10 fixed all four.
- Codex review (`codex exec -s read-only`) found three more. Template rendering could be queued ahead of a jump's rows. A failed restore stopped the reports. One test relied on the order of concurrent reads. 375d72f5b fixed them.
- CodeRabbit found that a page set aside after its retries was not retried after a day change, a presenter change or an applied invalidation. fb6d31670 fixed this: any read asked for from outside the failure path retries the page.
- CodeRabbit's note on the live perf hook's inset rows no longer applies, because that hook was removed (see below).
- A final Codex pass over the whole branch found four more items, fixed in the closing commit:
  - A successful read retried pages another read had given up on.
  - Pages a streaming search added were not read ahead until the next scroll.
  - The removal test could fail on a valid completion order.
  - The jump hook sampled only its target row; it now checks the rows near it.
- That pass also named an older issue, not from this change: if the locale changes during a page's first read, the page can keep text formatted for the old locale. It is out of scope here.

## Verification

- The Browse model tests (`BrowseResultsTests`, `BrowseColumnsTests`, `BrowseCommandsTests`) passed 69 of 69 at each fix. The last receipt is `swift-test/20261206T164720Z-90673`.
- Earlier failures were machine load and a test-fake race, not product defects. The first full run timed out while the baseline's Rust core compiled alongside it, and the same tests passed alone. A later timeout traced to the fake session's call log: it appended in two locked steps and lost a read when two ran side by side. 7fd6b6b10 made the append a single locked step.
- `lint-ui/20261206T144608Z-39885` passed.
- `BrowserSearchPerfTests.testScrollWholeCollection` on the 150k collection in the test VM:
  - Today's code: `perf-ui/20261206T140021Z-90960` showed 0 or 1 blank frames of 240 per iteration, and no hitches.
  - This branch: `perf-ui/20261206T163212Z-39219` showed 0 of 240 in all five iterations. Both counts sampled only the target row; the hook now checks the rows near it.
  - The hook jumps the table through SwiftUI, and the cells' appear events follow such jumps. So this test does not reproduce the reported case.
- A live hook that moved the clip view a frame at a time never answered within 60 s in the VM, on both builds (`perf-ui/20261206T162516Z-28267`, `perf-ui/20261206T163212Z-39219`). 6659c46c9 removed it.
- The Mac Profile build of the app and UI tests passed inside the perf-ui runs and again on the final tree (`build-app/20261206T164803Z-93596`).
- Not verified: a real trackpad scroll on the reported collection. That needs Antoine's own check in the app. The iOS builds were not run; the shared model code was compiled and tested on macOS only.
