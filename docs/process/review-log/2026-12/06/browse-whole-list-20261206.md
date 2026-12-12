# PR #312 Browse whole-list read

Base `63ca857e2` (master after #309). Session `s-20261206T174049Z-ed4b6825` (implementer, Claude).

Antoine reported on 2026-12-06 that dragging the Mac Browse scroller from top to bottom still showed empty rows after #309. He allowed a few hundred megabytes of memory on the Mac to fix it.

## Change

- Once a table shows the list and no read for the screen is in flight, `BrowseResults` reads the rest of the list. It goes nearest page first, one read at a time. A read the screen asks for therefore waits for at most one page on the serial query lane.
- `BrowseRowStore` keeps up to 250,000 rows and an estimated 256 MB on the Mac. On iPhone and iPad it keeps 50,000 rows and 64 MB. The old cap was 24 pages (4,800 rows).
  - Each page estimates its memory from its cells' text.
  - Past either cap, the farthest pages are let go, checked at every read.
  - A full store reads again only the pages it holds.
- Leaving Browse stops the reading, including a settle that a restore delayed.
- Removing rows rebuilds the store in one ordered pass. Before, it built a dictionary entry for every cached row.
- `browser/workspace` V17 records this change, marked "changed 2026-12-06 (whole-list read)".

## Reviews

- **Codex pass 1, on 4da9f973e** — eight findings. Seven were fixed in bd64929cd:
  - Stale pages did not count toward the cap, so it could nearly double.
  - Long fields could exceed the memory budget within the row cap.
  - One deletion rebuilt every cached row through dictionaries on the main actor.
  - A streamed last page could block the cap.
  - A delayed restore could restart reads after Browse was left.
  - Failed Question/Answer reads were resubmitted.
  - A test raced the last page landing.
- **Not fixed:** the page search rescans the held pages on each call. That is at most 1,250 entries, so it costs microseconds.
- **Codex pass 2, on bd64929cd** — it checked the new `removing()` against the old one in 261,826 modeled cases and found no difference. It found four more issues, fixed in f91fd3778:
  - Eviction ran only when the screen moved, so re-reads after a column change could grow past the byte cap.
  - A full store scanned the whole list on each scroll.
  - A Question/Answer retry cleared other pages' give-up state.
  - A late settle could settle a newer table.

## Verification

- The Browse model tests (`BrowseResultsTests`, `BrowseColumnsTests`, `BrowseCommandsTests`) passed 73 of 73, twice, after each round. The last runs are `swift-test/20261206T181053Z-77720` and `swift-test/20261206T181145Z-79894`.
- New tests cover:
  - the background read: nothing while no table shows the list, then nearest first, one read at a time, stopping when the list is read;
  - a late or earlier-appearance settle;
  - the page choice under the row and byte caps;
  - eviction by bytes, farthest first.
- `perf-ui/20261206T180630Z-73439` on bd64929cd failed before it scrolled: the accessibility query for the first row timed out on the 150k table. The same failure occurred on master's code at `perf-ui/20261206T162516Z-28267`.
- The rerun `perf-ui/20261206T181228Z-81983`, on f91fd3778, passed:
  - 0 blank frames of 240 in all five iterations, counting any unread row within 40 rows of each jump target.
  - Memory peak 1,002–1,013 MB, against 954–956 MB on master's code (`perf-ui/20261206T140021Z-90960`): about 50–60 MB more for 150,000 rows. The run does not show how much of the list was read by the time memory was measured.
  - No hitches; the VM recorded none on master's code either.
- Today after a fast scroll (Antoine's report of 2026-12-06): `SidebarSelectionTimingTests` now scrolls Browse with the hook, then clicks Today. The same test ran on master plus the test change (`perf-ui/20261206T183801Z-91646`) and on f16608c6a (`perf-ui/20261206T190629Z-26468`):
  - Frames with an unread row within 40 rows of the target: master 221 of 240, branch 0 of 240.
  - Time the 240 frames took (nominal 3.8 s): master 19.4 s, branch 18.6 s. Each jump to a new screen of rows costs the main thread about 80 ms in the VM on both builds: SwiftUI's table drawing the rows, not their reads.
  - Today, press to selected: master 79 ms, branch 81 ms. The test waits 2 s before each click, so it does not reproduce the slow Today that was reported.
  - On master, two unrelated selection timings in that test exceeded their 50 ms bound (92.4 ms and 52.6 ms). The branch run passed.
- **Not verified:** a real scroller drag on the reported collection; the memory the reported collection uses; the iOS builds.
