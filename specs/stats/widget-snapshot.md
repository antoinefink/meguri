# Widget snapshot

Spec: stats/widget-snapshot
Requirements: R149, R312, R315, R316, R317, R318, R1274, R1309, R1431, R1433, R1434, R1435, R1436, R1438, R1453, R1840
Anki: none (Meguri format, no Anki behaviour; its values follow `stats/heatmap-addon` and `stats/studied-today`, which carry the pins)
Scenarios: conformance/scenarios/stats/widget/

> **Interim file (decided 2026-11-30).** The core builder (U100) is not built yet. Until it is, the app writes `widget-activity.json` (Meguri's own format, schema 1) to the App Group from the Home scope's heatmap read, and only the medium widget reads it (`stats/widget-families` F0). It holds no deck name, card content or due count. This file's schema stays the target for U100; the two file names differ so they never clash.

The file the heatmap and streak widget reads (KTD16): what it holds, when the core rebuilds and rewrites it, and what it must never hold. It is Meguri's own format, with no Anki or add-on behaviour: the core writes it (U100) and the widget extension decodes it (U165). Every value in it comes from the Home heatmap rules of `stats/heatmap-addon` and the studied-today values of `stats/studied-today`, so the widget runs no date, streak or level logic of its own (R1435).

What each widget family draws from a snapshot state, and with which add-on wording, is `stats/widget-families`.

## W1. File

- One file, `widget-snapshot.json`, in the App Group container (KTD12). Swift passes its path when the collection opens (U37). The core never looks up App Group containers and writes no other file there, apart from W6's temporary file.
- UTF-8 JSON in the compact form of `specs/storage/config-table.md` C5: no whitespace, object members sorted by name. So the same content always gives the same bytes.
- Integers only, no floats. Instants are epoch milliseconds. Dates are `YYYY-MM-DD` heatmap days (`stats/day-buckets` B4.5).
- With no collection open, the core writes nothing. Without the file the widget shows its empty state, "Open Meguri to get started" (R1438).

## W2. Schema version

- `schema` is 1.
- Readers ignore members they do not know. Adding a member keeps the version. Removing a member, or changing a member's type or meaning, raises it.
- A reader that meets a file it cannot decode, or a `schema` other than the ones it knows, treats the file as missing (U165).

## W3. Members

The snapshot is for the Home scope: the whole collection under the `heatmap` settings, `limdecks`, `limcdel`, `limresched`, `limhist` and `limdate` included (`stats/heatmap-addon` A2, A3; R1431).

| Member | Type | Value |
|---|---|---|
| `schema` | integer | 1 (W2) |
| `state` | string | `"ready"`, or `"no-history"` when the Home scope has no history (`stats/heatmap-addon` A2.2) |
| `refreshedAt` | integer | the instant the snapshot was built |
| `zone` | string | the IANA zone id the values were computed in (`stats/day-buckets` B1) |
| `rollover` | integer | the rollover hour `R`, 0 to 23 |
| `weekStart` | integer | the week start, the value of `firstDayOfWeek` after `specs/editor/config-keys.md` K5: 0, 1, 5 or 6 (R149) |
| `today` | string | T, the heatmap's today at `refreshedAt` |
| `nextRolloverAt` | integer | at(T + 1) by W4's rule, which is also `upcoming[0].at` |
| `history` | object | `start` (a date), `counts` and `levels` (arrays of integers of equal length): the Home history count and level (`stats/heatmap-addon` A2.1, A7) of each date from `start` to `today` in order, `today` included; 0 for a date outside the history window |
| `forecast` | object | `levels`: an array of integers, the forecast level (A7) of each date from `today` on, index 0 being `today`; trailing zeros left out, and a date past the array's end has level 0 |
| `todayCell` | object | `kind` (`"today"` or `"future"`), `count` and `level`: today's cell (A4). `count` is the review count, so 0 when `kind` is `"future"` |
| `streaks` | object | `dailyAverage`, `daysLearned`, `longestStreak`, `currentStreak`, each `{"level": …, "value": …}` (A8) |
| `studiedToday` | object | `cards`, `timeMs` and `text`: `stats/counting-rules` N6's two numbers and the Home line of `stats/studied-today` T2 at the snapshot's studied-today instant (W4): as the Home screen shows it, except for a build at or before e(T); the large family shows `text` verbatim (`stats/widget-families` F5, `text/interface-text` I4) |
| `upcoming` | array | 7 objects (W4) |

- **Ranges.** `history.start` is the earlier of January 1 of T's year and the first day of the week (per `weekStart`) 19 weeks before the week that contains T, so the year grids and the 20-week grid of U165's widget families can be drawn. The forecast covers dates up to December 31 of the year of `upcoming[6].today + 6`, so a horizon that crosses the year end has the next year's forecast too.
- **`no-history`.** The snapshot holds `schema`, `state`, `refreshedAt`, `zone`, `rollover`, `weekStart`, `today`, `nextRolloverAt`, `studiedToday` and `upcoming` only, each `upcoming` entry with `at`, `today` and `studiedToday` only. The widget shows R1309's "No reviews yet". `studiedToday` can be non-zero here, since N6 ignores the `heatmap` settings, and the entries reset it at each rollover. Decided 2026-10-27: the upcoming entries stay so that the studied-today values never outlive their day.
- **Forecast as levels only.** The forecast appears only as cell levels: no due count, no count of cards due today (R312, R318).

## W4. Upcoming states

`upcoming` holds the states at the next 7 heatmap rollovers, so the widget's timeline can move to each of them without the app (R316, R1435).

- **Rollover instant.** The heatmap's today becomes date D at `at(D)` = the first instant of local date D in the zone, plus `R` × 3,600 seconds of elapsed time. The first instant is local midnight, or the first instant after a gap when midnight falls in one. This is where `now − R` hours reaches D's start (`stats/day-buckets` B4.2), with the offset at the moved instant.
- `upcoming[i]` (i = 0 to 6) is for D = T + 1 + i: `at` = `at(D)`, `today` = D.
- Each entry holds `at`, `today`, `todayCell`, `streaks` and `studiedToday`, computed with the collection as it is now. Decided 2026-10-27: every entry keeps the build's history window, filtered history and level scale `a` (`stats/heatmap-addon` A2.2, A7). A `limhist` window does not slide with the entries, and the entries share the snapshot's `state`, so no entry is `no-history` in a `ready` snapshot. The next build, at the latest at `nextRolloverAt` while the app is open (W5), moves the window. An entry's values:
  - `todayCell`: D has history count 0 (rows after the build's T count on T, `stats/day-buckets` B4.3). With `forecast.levels[i + 1]` at least 1, `kind` is `"future"`, `count` 0 and `level` that value; otherwise `kind` `"today"`, `count` 0, `level` 0. So the cell keeps the level the widget drew for D the day before.
  - `streaks`: A8 over the build's filtered history with T = D. Daily average and Longest streak stay as built, Days learned spans the longer range, and the current streak follows R1330 (AE51: 364 now, 0 at the entry of 2026-10-13 04:00, longest still 364). The levels follow the values (A8.2).
  - `studiedToday`: N6's two numbers and T2's line for D's window below, usually 0 with the zero line.
- **Studied-today instant.** e(D) is the later of at(D) and D's boundary under that offset: hour `R` of local date D under the UTC offset in effect at at(D) (`sched/day-clock` D1). An entry holds the values Anki shows one second after e(D), for the whole of its day: N6's rows after the start of Anki's day D, `S` = `next_day_at` − 86,400 (`stats/day-buckets` B2), with `next_day_at` taken at e(D) + 1 second as below. The extra second matters in legacy timing only: when e(D) is D's boundary, which it is on every night without an offset change, `sched/day-clock` D4 gives a `next_day_at` equal to `now` during that second, so Anki still shows the previous day's values for that one second and the zero line from the next (scenario `day-start-legacy`). The entry follows the second after on purpose, because the widget shows it for the whole day; with a creation offset (D3) both seconds give the same window. Anki's day D, computed afresh, has started by e(D) + 1 second: it starts at the first instant that is at or after D's hour `R` under that instant's own offset. So an entry never holds the previous Anki day's values. D's boundary under the offset at at(D) need not be an instant at which Anki's day starts: Europe/Paris, `R` 2, 2026-03-29, hour 2 under +02:00 is 00:00Z, but at 00:00Z the offset is still +01:00, so Anki's day starts at the change, 01:00Z, which is at(D) and e(D). This is Anki's fresh computation. Its window still starts at 00:00Z (`next_day_at` is 2026-03-30T00:00:00Z): an answer at 00:20Z, whose heatmap day is still 2026-03-28, is in D's window, so a build at 00:30Z puts it in `upcoming[0]` (scenario `day-start-spring-forward-r2-early-row`; W5 says how the build reads it). The window has no upper end (B2): a row dated after the build is in every entry whose `S` it follows (scenario `day-start-future-row`). Anki keeps a day it computed before an offset change until that day's own boundary (`sched/day-clock` D6, D12.1), so an oracle check of e(D) on such a night reopens the collection after the change before it observes (D14.2). The window uses Anki's today and `next_day_at` one second after e(D): `sched/day-clock` D3, or D4 in legacy timing, evaluated with `now` = e(D) + 1 second, the zone's UTC offset at that instant as the current offset, the current `crt`, the creation offset and the effective rollover hour (D2). Decided 2026-10-27: U100 evaluates D3 or D4 itself, as a pure computation in `meguri-stats`, or calls U40's day math where U40 exposes it as one. It never reads the day clock's `today` or `nextDayAt` (D8), uses no cached result (D6), reads no `localOffset`, and writes and emits nothing. Europe/Paris, `R` 4, T 2026-10-24: at(2026-10-25) is 02:00Z, but under +01:00 Anki's day starts at 04:00 local (03:00Z), so e is 03:00Z. Between at(D) and e(D) the widget shows D's studied-today values while Home still shows the day before's, and when Anki's day starts before at(D) (a spring-forward night) the widget keeps the old values until at(D). Each gap is at most the offset change. The timeline moves only at at(D).
- **The snapshot's own studied-today values.** The top-level `studiedToday` follows the same rule for T when the build is at or before e(T): it holds the values of T's window taken at e(T) + 1 second, not Home's. The two differ only between at(T) and e(T) (a night whose offset moves back, such as the fall-back night above, up to the offset change) and, in legacy timing, during the boundary second itself. A build after e(T) holds Home's values (`stats/counting-rules` N7 item 4). So a rebuild at `nextRolloverAt` (W5) never brings back the day before's line: Europe/Paris, `R` 4, built at 2026-10-25T02:00:00Z with three answers on 10-24, the snapshot holds the zero line although Home still shows three cards until 03:00Z (scenario `day-start-fall-back`), and its `upcoming[0]` is for 2026-10-26.
- History before an entry's `today` is the snapshot's `history` (a date after the snapshot's `today` with no history has count 0). Dates after it use `forecast`. Its `today` cell is its own `todayCell`. The far end of a `limfcst` window does not move with the entries.

| Zone, `R` | T | `upcoming[0].at` |
|---|---|---|
| Europe/Paris, 4 | 2026-10-12 | 2026-10-13 04:00 +02:00 (2026-10-13T02:00:00Z) |
| Europe/Paris, 4 | 2026-03-28 | 2026-03-29 05:00 +02:00 (03:00Z): midnight is +01:00, four hours later the clock reads 05:00 |
| Europe/Paris, 2 | 2026-03-28 | 2026-03-29 03:00 +02:00 (01:00Z): 02:00 local does not exist that night |
| Europe/Paris, 4 | 2026-10-24 | 2026-10-25 03:00 +01:00 (02:00Z) |

In a zone whose local date can step back (a fall-back across midnight, which some zones have), the same rule holds: at(D) is still the first instant of local date D plus `R` hours of elapsed time, and the entries stay in date order. After at(D), T can step back to D − 1 for up to one hour (B4.1 at the repeated instants); the timeline does not show that step and keeps D's entry. No zone in the test matrix has such a change.

## W5. When the snapshot is rebuilt

- **Changes.** The core rebuilds after any committed change that can alter a member: review-log rows added or removed, a card's existence, `did`, `odid`, `type`, `queue`, `due` or `odue` (`stats/heatmap-addon` A3), the config keys `heatmap`, `rollover` and `firstDayOfWeek`, deck renames, moves and deletions (they change `limdecks`' descendants), and the events `CollectionReplaced`, `RolledOver`, `NextDayAtChanged` and `TimeZoneChanged` (`sched/day-clock` D8; R1434). A changed collection file from another process counts as a change (R1453). So does the aggregates' derived-store component reaching `Ready`, or its `DerivedApplied` event (`storage/derived-store` D8), after a build found the values not ready (below).
- **Debounce.** A rebuild starts after 2 seconds without such a change. Fifty answers within 10 seconds give one rebuild, about 2 seconds after the last.
- **Rollover.** While the collection is open, the core also rebuilds at `nextRolloverAt` (R1274), which can differ from Anki's `next_day_at` by up to an offset change (`stats/day-buckets` B4.4, B6). Decided 2026-10-27: the trigger is a one-shot deadline in U100's scheduler, the mechanism of the debounce: each build re-arms it at the new `nextRolloverAt`, and it is a `SuspendParticipant` that suspending stops, as it stops the debounce; the foreground `flush` rebuilds and re-arms it. When it fires and the injected clock is still before `nextRolloverAt` (the clock moved), it re-arms without a rebuild. It is a single deadline per day, not polling, so R1854 holds. Like the debounce, it is an exception to `sched/day-clock` D8's "the core runs no timer", which is about the day clock: the day clock still runs no timer, and its `RolledOver` and `NextDayAtChanged` events trigger a rebuild as above.
- **Flush.** `flush(reason, deadline)` rebuilds at once, skipping the debounce, and cancels a pending debounced rebuild. The app calls it at session end, on return to the foreground and before suspending (U151, U165). Suspending runs a pending rebuild within the deadline, then stops the timer.
- After `CollectionReplaced`, the next snapshot holds only the new collection's values.
- **Values not ready.** When a resident value the build reads is `building` (`stats/counting-rules` N7, "Reads while the values are not ready"), the build stops before step 1 of W6: it writes nothing, keeps the last written content with its `refreshedAt` and `writeSeq`, and sends no event. It never writes zeros, a `no-history` state or a partial snapshot. It runs again at the component's next `Ready` or `DerivedApplied` event, through the debounce, and the rollover deadline stays armed. `flush` does not wait for the values: it returns `changed`, `refreshedOnly` and `failed` false with the current `writeSeq`, and the rebuild at the next event still runs. Suspending does not wait for them past its deadline; the `flush` on return to the foreground builds again. Until then the file keeps the last values written, the previous collection's after `CollectionReplaced`.
- Building reads the core's resident values (`stats/counting-rules` N7) and one range of the review log, and takes at most 10 ms (U104). The resident values have no grain for W4's windows: item 4 holds only the current window's totals, and the per-day counts put a row on its heatmap day. So the build reads the rows whose `id` is greater than the smallest `S` W4 asks for (the snapshot's own when it follows W4's rule, else `upcoming[0]`'s), with a `type` other than 4 and 5, and only their `id` and `time`; each entry, and the snapshot's own values when they follow W4's rule, sums the rows after its own `S`. This is a read of the review log's `id` range, and it is usually empty: it holds only answers made after that `S` (on a spring-forward night, the hour before at(T + 1) at most) and rows dated in the future. It reads nothing else from the review log.

## W6. When the file is written

1. Build the content. Compare it, without `refreshedAt`, to the last content written. On the first build after open, the last content is read back from the file; a missing or undecodable file counts as different.
2. Write when the content differs, or when the last written `refreshedAt` is more than 12 hours old (so the widget's one-day staleness line, R317 and R1436, stays truthful without reloads). Otherwise leave the file untouched, mtime included.
3. A write goes to `widget-snapshot.json.tmp` in the same directory, is synced to disk, then renamed over `widget-snapshot.json`. A crash before the rename leaves the previous file valid. A leftover temporary file is overwritten by the next write; readers never read it.
4. Report `{changed, refreshedOnly, writeSeq, failed}`: `changed` when the file was written with new content, `refreshedOnly` when it was written for step 2's age rule alone, `writeSeq` the number of successful writes since the core started, 0 before any, `failed` when step 5 applies. `writeSeq` never restarts while the process runs: not at an open, a close or `CollectionReplaced`. So a value never comes back for a later write, and the app can drop a reload it already made for a `writeSeq` (U165). `flush` returns the record after every build. The change stream gets it as `WidgetSnapshotWritten` only when `changed` or `refreshedOnly` is true; a build that wrote nothing, or failed, sends no event. The app asks WidgetKit to reload only when `changed` is true (KTD16).
5. Decided 2026-10-27: a write fails when creating or writing the temporary file, the sync or the rename fails (the directory is missing or not writable, the disk is full). The core then keeps the last written content, its `refreshedAt` and `writeSeq` as they were, since they change only after a successful rename. It removes the temporary file when it can, reports `failed` true with `changed` and `refreshedOnly` false, and logs the error. It adds no timer: the next build (a change, the rollover deadline, `flush`) compares with the unchanged last content and tries again. The core never creates the directory. With no path passed at open (U37), the core builds and writes nothing, and `flush` returns `changed`, `refreshedOnly` and `failed` false with the current `writeSeq` (0 when nothing was written since the core started).

Two builds from the same state give the same bytes, `refreshedAt` aside.

## W7. Size

The file is at most 32,768 bytes (R1840). By W3's ranges it holds at most about 370 history dates and 740 forecast levels, about 10,000 bytes for a collection with 1.2 million rows. A test asserts the limit for that collection and for a snapshot built on 2026-12-28 (forecast into 2027).

## W8. Privacy

The snapshot holds counts, levels, dates, instants, the zone id, the rollover hour, the week start and the studied-today line, and nothing else (R312, R318). It never holds:

- note content, field text, tags, card templates or media names;
- deck names or deck ids, card ids, note ids or review-log ids;
- due counts, search texts, file paths, account or device names.

A test scans every golden for these (W9). The widget never opens the collection (R317, R1840).

## W9. Scenarios

Two groups, in `conformance/scenarios/stats/widget/`.

**Snapshot scenarios.** Planned: Meguri-format expected snapshots, no oracle, which U165 also uses as decoding fixtures. They observe the snapshot's content with the draft `widget_snapshot` kind (`specs/conformance/stats-ops.md` H12). As of 2026-11-17 none of them exists: they wait for U100's executor support for that kind and for a decided place and writer for Meguri-format expected values. `specs/conformance/dsl.md` D11 lets no Meguri output become a golden, `conformance/goldens/stats/widget/` holds only the oracle checks below, and `conformance/fixtures/` holds only the oracle maintainer's inputs, so neither is that place today (H12). Until the decision, U100's core tests pin the same values.

| Scenario | Pins |
|---|---|
| `ae51-widget` (AE51) | daily rows 2025-10-13 to 2026-10-11, built 2026-10-12 21:00: current streak 364; `upcoming[0]` at 2026-10-13 04:00 with current 0, longest 364 |
| `no-history` | `state` `"no-history"` and W3's short member set |
| `year-end` | built 2026-12-28: `upcoming` crosses into 2027, forecast levels through 2027-12-31 |
| `gap-rollover` | Europe/Paris, `R` 2, built 2026-03-28: `nextRolloverAt` 2026-03-29T01:00:00Z |
| `fall-back` | Europe/Paris, `R` 4, 50 answers on 2026-10-24 and cards due on 10-24 and 10-25, built 2026-10-24 21:00: `upcoming[0]` at 2026-10-25T02:00:00Z with `studiedToday` 0 (e(D) 03:00Z) and its `todayCell` level the forecast level of 10-25 |
| `fall-back-at-rollover` | the same collection built at 2026-10-25T02:00:00Z: `today` 2026-10-25, top-level `studiedToday` the zero line (W4, the snapshot's own values), `upcoming[0]` for 2026-10-26 |
| `legacy` | Europe/Paris, `R` 4, no `creationOffset`, answers on 2026-10-12, built 2026-10-12 21:00: `upcoming[0].studiedToday` the zero line; a second build at 2026-10-13T02:00:00Z has the zero line as its top-level `studiedToday` |
| `early-row` | Europe/Paris, `R` 2, two answers on 2026-03-28 and one at 2026-03-29T00:20:00Z, built 00:30Z: top-level `studiedToday` 3 cards, `upcoming[0].studiedToday` 1 card in 3 seconds |
| `future-row` | Europe/Paris, `R` 4, one answer on 2026-10-12 and one stamped 2026-10-13T10:00:00Z, built 2026-10-12 12:00: top-level 2 cards, `upcoming[0]` 1 card, `upcoming[1]` the zero line |
| `limhist-slide` | `limhist` 30, only rows on T − 29: every entry keeps that history, `state` `"ready"` and streaks (Days learned over 31 to 37 days) |
| `limdecks` | a deck in `limdecks`: its rows leave every count |
| `week-start` | `firstDayOfWeek` 1, built 2026-03-12 (a Thursday): `weekStart` 1 and `history.start` 2025-10-27, a Monday, 19 weeks before the week of 2026-03-09; built 2026-10-12, `history.start` is 2026-01-01, a Thursday, since January 1 is the earlier date |
| `no-content` | notes with field text, tags and deck names: none of them in the file (W8) |

**Oracle checks of e(D).** They observe only `timing`, `studied_today_raw` and `studied_today_text` (no snapshot, no add-on image), so their goldens are recorded from the Anki oracle like `stats/studied-today` T9's. They show where Anki's day and its window start around at(D) (W4), which U100's e(D) and windows must match. Europe/Paris, two or three review rows on the build day unless a row says otherwise, a card id no card has:

| Scenario | Pins | Expected (Anki's day D starts at) |
|---|---|---|
| `day-start-summer` | W4, no offset change | `R` 4, built 2026-10-12 12:00: at(D) = e(D) = 2026-10-13T02:00:00Z, Anki's own `next_day_at`; observed one second before and at it |
| `day-start-spring-forward-r2` | W4, at(D) in a gap | `R` 2, built 2026-03-28 21:00: Anki's day 2026-03-29 starts at 01:00Z = at(D) = e(D); the build's day ends then too, so no reopen is needed; observed around 00:00Z and at 01:00Z |
| `day-start-spring-forward-r4` | W4, Anki's day before at(D) | `R` 4, built 2026-03-28 21:00, reopened at 01:30Z: Anki's day starts at 02:00Z, before at(D) = e(D) = 03:00Z; observed one second before and at 02:00Z and 03:00Z |
| `day-start-fall-back` | W4, e(D) after at(D) | `R` 4, built 2026-10-24 21:00, reopened at 01:30Z: at(D) is 02:00Z, Anki's day starts at 03:00Z = e(D); observed one second before and at 02:00Z and 03:00Z |
| `day-start-legacy` | W4, legacy timing | `R` 4, `creationOffset` deleted, built 2026-10-12 12:00: at(D) = e(D) = 2026-10-13T02:00:00Z, the boundary; at that second `next_day_at` equals now and Anki still shows the two answers, one second later the zero line, which is `upcoming[0]`'s; observed at the build, one second before, at and one second after |
| `day-start-spring-forward-r2-early-row` | W4, W5, a window that starts before at(D) | `R` 2, built 2026-03-28 21:00, one more answer at 2026-03-29T00:20:00Z: three cards at 00:30Z and 00:59:59Z, one card in 3 seconds at 01:00Z = e(D), whose window starts at 00:00Z |
| `day-start-future-row` | W4, W5, rows dated after the build | `R` 4, built 2026-10-12 12:00, one answer then and one stamped 2026-10-13T10:00:00Z: two cards at the build, one at 2026-10-13T02:00:00Z = e(D), none at 2026-10-14T02:00:00Z |

Trigger, debounce, write-rule, atomicity and determinism tests are core tests (U100). So are W5's values-not-ready rule (after `CollectionReplaced`, a `flush` while the values are building writes nothing, sends no event and returns the current `writeSeq`; the build after `Ready` holds only the new collection's values), `writeSeq` across a close and reopen (it goes on from the last value), and builds at at(D) on the fall-back night and at the legacy boundary second (W4, the snapshot's own values).
