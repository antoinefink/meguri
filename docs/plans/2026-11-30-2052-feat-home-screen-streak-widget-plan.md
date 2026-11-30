---
title: Home Screen streak widget (layout A) - Plan
type: feat
date: 2026-11-30
execution: code
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
---

# Home Screen streak widget (layout A) - Plan

## Goal Capsule

- **Objective.** Someone glancing at an iPhone or iPad Home Screen sees the days they reviewed in the past months and their current streak, without opening the app, and what they see stays right after reviewing and after every rollover to a new day.
- **Means.** A `systemMedium` WidgetKit widget drawing the Home activity heatmap plus one small streak line (KTD1, KTD3), fed by an interim activity file the app writes to the App Group from the Home scope's own read (KTD2), with rendering shared in a new core-free package target (KTD4).
- **Authority.** First this plan's decisions and requirements; then `specs/stats/widget-families.md` and `specs/stats/widget-snapshot.md` as amended by U1; then `docs/design/native-interface-contract.md` N14.11 for how the heatmap looks. The design draft https://claude.ai/artifact/TCi2RZc8NdReXu8egY5AT9 (option A) shows the intended look; where they differ, the requirements win.
- **Stop conditions.** Stop if the widget would have to link the Rust core (`MeguriCore`), or if writing the activity file would block the main actor or a review. Never read `oracle/`, `refs/`, `local-data/` or Anki source. Never launch, read or modify the daily-driver "Meguri" copy.
- **Execution profile.** One pull request against `master`. The agent implements in this worktree, verifies through `tools/mg` (Apple builds on the host, snapshot renders in the macOS test VM), attaches the widget renders with `gh pr create --attach`, and opens the PR. Antoine merges.

---

## Product Contract

### Summary

Meguri gains one Home Screen widget for iPhone and iPad, in the medium size: the activity heatmap from Home fills the widget, and one tiny line under it shows a green flame and the current streak ("23 days"). It shows "No reviews yet" when the collection has no reviews and "Open Meguri to get started" before the app has written any data. Tapping it opens Meguri on Home.

### Problem Frame

The widget extension target exists but is empty (`app/MeguriWidget/MeguriWidgetBundle.swift`). The specs plan four widget families fed by a snapshot the Rust core writes (`stats/widget-snapshot`, U100), but that writer does not exist: the app only passes a placeholder path (`meguri-widget-unavailable.json`) to the core. The snapshot spec was also written for the add-on's 0–10 level ramp, while Home now draws the simpler system-green heatmap (N14.11). Antoine wants one full-width widget now that shows the heatmap and the streak, matching Home.

### Requirements

- R1. One widget kind, `systemMedium` only, offered on iPhone and iPad. (session-settled: user-directed — chosen over the four families of widget-families F2: "one widget at the moment")
- R2. Layout A: the heatmap fills the content area above one line; the line holds a small green `flame.fill` symbol and the current streak value in `activity.streak.current.value` wording ("1 day", "23 days", "0 days"), at the caption-2 text style, secondary label colour. No today's count, no header. (session-settled: user-directed — chosen over layout B with "48 reviewed today" and layout C with an "Activity" header line)
- R3. The heatmap looks like Home's (N14.11): one square per day, weeks as columns from the locale's first weekday, newest week trailing, days after today not drawn, levels and opacities from `ActivityGrid.Levels` and `ActivityGrid.opacity`, the secondary system fill for days without reviews, today's square outlined 1 pt in the primary label colour. (session-settled: user-approved — the mockup's Home look, chosen over the add-on colour ramp and level-tinted streak text of widget-families F4)
- R4. The grid shows as many whole weeks as fit the widget's content area (inside WidgetKit's default content margins) at a square pitch of at most 14 pt (22 weeks on a 6.1-inch iPhone), up to 53.
- R5. States: data with a streak; data with a broken streak ("0 days", flame in the secondary colour); no history ("No reviews yet" in place of grid and line); no file or an undecodable file ("Open Meguri to get started"). Each message is one line, centred, subheadline text style, semibold, primary label colour. The mockup's second explanatory line is not built.
- R6. In every rendering mode other than full colour (accented on tinted and clear Home Screens, vibrant on the Mac desktop) the grid and line use the mode's foreground colour: empty days at 0.14 opacity, levels 1 to 4 at 0.35, 0.55, 0.78 and 1 (as in the tinted design draft), and today keeps its outline; no step depends on hue.
- R7. The widget stays correct without the app running, for any number of day rollovers: today's square moves to the current day and the streak shows what it is if nothing more was studied (unchanged on the first day after a day with reviews, otherwise 0).
- R8. The data refreshes after reviews, undo, sync, imports, a collection replacement and a day change, within a few seconds while Meguri runs, and when Meguri moves to the background, including reviews the background sync brings in.
- R9. Tapping the widget opens Meguri on Home.
- R10. Accessibility: the widget reads as one element, "Review activity", with the value "Current streak: 23 days" (or the state message).
- R11. In the widget gallery the widget is named "Review Activity" with the description "See your recent reviews and current streak.", and its preview shows sample data even before the app has written a file.

### Scope Boundaries

- Small, large and extra-large families, Lock Screen, StandBy styling, and the Mac widget gallery are out of scope (R1). The extension still builds for macOS, but its bundle registers the widget on iOS only, and the app writes the file on iOS only.
- The full `stats/widget-snapshot` schema (forecast levels, the four streak stats, studied-today text, seven upcoming entries) and the Rust builder U100 are not built here (KTD2).
- Non-goals considered and not built: a staleness line (R317, R1436) — the timeline computes the current day from the clock, and the file is rewritten at every change and before suspension, so stale data means only reviews made elsewhere and not yet synced; add it (with a `refreshedAt` key) if that proves confusing. Deep links to a specific deck — the request is Home only.

### Deferred to Follow-Up Work

- U100 in the core, and the other widget families, once the snapshot spec is brought in line with the Home look.

### Risks

- Tapping the widget uses the app's Home link; like every link, it ends an open review session view (the answers are already saved). Accepted: the widget's purpose is to bring the person to Home, as the spec's F6 says.

---

## Planning Contract

### Key Technical Decisions

- KTD1. Layout A in `systemMedium` only. (session-settled: user-directed — chosen over layouts B and C and over four families: the user wants only the heatmap and a very small streak, one widget first)
- KTD2. **Interim app-written activity file instead of the core snapshot.** The app writes `widget-activity.json` (Meguri's own format, schema 1) to the App Group container from one `ActivityService.heatmapHistory(deckID: nil)` read, which returns both the 371-day window Home draws and the all-history map the streak needs, from one consistent core read. Rationale: U100 is a large Rust unit (scheduler, forecast levels, add-on ramp, seven DST-aware upcoming entries) built for a look Home no longer uses; the app already holds the Home scope's read and the change events that move it. KTD16's invariants hold: the widget reads only an App Group file, never links the core, and its only day logic is shifting by whole elapsed days through HeatmapKit's shared pure code. The file name differs from `widget-snapshot.json` so U100 can replace it without a decoder clash. Recorded as a dated standing decision (U1). Alternative rejected: implement U100 now — weeks of core work and an oracle-backed spec that would first need rewriting for the Home look.
- KTD3. Visual language from Home (session-settled: user-approved — chosen over widget-families F4's level-tinted add-on ramp: match Home's current look). Full colour: `Color.green` with `ActivityGrid.opacity(level:increasedContrast:dark:)` and the secondary system fill. Other modes: R6's table, a pure function in HeatmapKit next to `ActivityGrid.opacity`.
- KTD4. **New core-free package target `ActivityWidget`** in MeguriKit (depends on `HeatmapKit` only; SwiftUI and WidgetKit). It holds the timeline-entry derivation, sample data and the widget's SwiftUI view. It joins the `MeguriKit` library product (so the app links it and the app-hosted snapshot tests can render it) and has its own library product, which the `MeguriWidget` extension links. The snapshot model (Codable, no UI) and the shift and streak arithmetic live in `HeatmapKit`, so `AppModel` writes the file without view code.
- KTD5. **Rollover from the clock, not from entry position.** The file carries `today` and `nextDayAt` (the boundary `ActivityDays` reports). Whenever the provider builds a timeline it computes n, the number of boundaries `nextDayAt + k × 86 400 s` at or before now (0 before `nextDayAt`). The first entry, dated now, is the file shifted by n: counts move n days (new days are 0, days past index 370 drop), today's weekday advances n mod 7, and the streak is `now` for n = 0, `now` for n = 1 when counts[0] > 0, otherwise 0. Further entries sit at the next two boundaries after now; the reload policy is `.after` the last, always in the future. Later boundaries ignore a DST change (an hour early or late twice a year), accepted for this interim file.
- KTD6. **Writer lifecycle.** A main-actor `WidgetActivityPublisher` in `AppModel` (iOS only) is told the same events `ActivityHeatmapStore` receives (changes, session end, day change, collection ready, generation change) by `ReviewCollection`, debounces 2 s, reads off the main actor through `ActivityService`, encodes deterministically (sorted keys, integers), writes atomically (temp file and rename) only when the bytes changed, then calls `WidgetCenter.shared.reloadTimelines(ofKind:)`. `ReviewCollection`'s background lifecycle task awaits `flushNow()` after `sync.backgroundAfterLocalFlush` and before `suspendCollectionForBackground`, so reviews the background sync brings in are written while the collection is still open; scene-inactive starts an early best-effort flush. With no App Group container it does nothing.
- KTD7. The streak uses the Statistics page's rule (today without reviews does not break the streak; it then ends yesterday), moved to `HeatmapKit` as a pure function so Statistics and the writer share one implementation.

### High-Level Technical Design

```mermaid
flowchart LR
  E[ReviewCollection events] --> P[WidgetActivityPublisher<br/>AppModel, iOS, debounce 2 s]
  B[Background chain: after sync, before suspend] -->|flushNow| P
  P -->|heatmapHistory read| S[CoreActivityService]
  P -->|widget-activity.json, atomic, if changed| G[(App Group)]
  P -->|reloadTimelines| W[MeguriWidget provider]
  G --> W
  W -->|n = boundaries passed; entries now + next two boundaries| V[ActivityWidget view<br/>HeatmapKit grid]
```

File shape (directional, schema 1): `schema`, `state` (`ready` | `no-history`), `today` {year, month, day, weekday}, `firstWeekday`, `nextDayAt`, `counts` (index = days ago, 0 to 370), `streak` (now). Integers only, no wall-clock field, so unchanged data gives unchanged bytes.

### Assumptions

- The locale's first weekday for the widget is the app's `Calendar.current.firstWeekday` at write time, as Home uses.
- 371 days of counts are enough for any grid the medium widget draws (≤ 53 weeks).
- The grid width question (fill vs the spec's 20 weeks) resolves to fill (R4), as the approved mockup shows.

### Sequencing

U1 (specs) → U2 (model, shift, streak) → U3 (writer) and U4 (view) → U5 (extension) → U6 (snapshots, inventory).

---

## Implementation Units

### U1. Specs and decisions for layout A and the interim file

**Goal:** Record the change before code: widget-families describes layout A for medium and marks the other families deferred; widget-snapshot notes the interim `widget-activity.json`; a dated standing decision records KTD2; the screen inventory's `widget.heatmap` lists the states built.

**Requirements:** R1–R11.

**Dependencies:** none.

**Files:**
- `specs/stats/widget-families.md` (modify: F1 note that medium draws from the interim file per KTD5; F2 medium row; F3's "trailing grids too" clause limited to the deferred families, medium follows N14.11 and R6; F4, F5, F6 for medium)
- `specs/stats/widget-snapshot.md` (modify: a dated note at the top pointing to the interim file)
- `docs/process/standing-decisions.md` (modify: dated entry)
- `docs/design/screen-inventory.yaml`, `docs/design/screens.md` (modify: `widget.heatmap` purpose and states `[empty, typical, error]`; regenerate with `tools/mg design-docs --write`)
- `docs/design/native-interface-contract.md` (modify: a short widget section citing N14.11's look and R6's table)

**Approach:** Cite this plan; keep wording short.

**Test scenarios:** Test expectation: none -- documents; `tools/mg design-docs` validates the inventory.

**Verification:** `tools/mg design-docs` passes.

### U2. Snapshot model, day shift and shared streak

**Goal:** A Codable `WidgetActivitySnapshot` (schema 1, KTD2 shape), the pure KTD5 shift (`shifted(by:)`, streak after n days), R6's non-full-colour opacity table, and the shared KTD7 streak in `HeatmapKit`; Statistics uses the shared streak.

**Requirements:** R5, R6, R7, KTD5, KTD7.

**Dependencies:** U1.

**Files:**
- `app/Packages/MeguriKit/Sources/HeatmapKit/WidgetActivitySnapshot.swift` (create)
- `app/Packages/MeguriKit/Sources/HeatmapKit/ActivityStreak.swift` (create)
- `app/Packages/MeguriKit/Sources/HeatmapKit/ActivityGrid.swift` (modify: the accented opacity table beside `opacity`)
- `app/Packages/MeguriKit/Sources/Features/Stats/Model/StatsPresenter.swift` (modify: `StatsStreaks.current` uses the shared function)
- `app/Packages/MeguriKit/Tests/HeatmapKitTests/WidgetActivitySnapshotTests.swift`, `ActivityStreakTests.swift` (create)

**Approach:** Deterministic encoding (sorted keys, integers). Decoding returns nil for an unknown `schema` or a malformed file. Boundary count n from `nextDayAt` and a given instant.

**Patterns to follow:** `ActivityGrid.Levels` (pure, `nonisolated`, `Sendable`); `StatsStreaks` rule.

**Test scenarios:**
- Studied today and the 22 days before → streak 23; shifted by 1 → 23; by 2 → 0.
- Not studied today, studied yesterday and 4 days before → 5; shifted by 1 → 0.
- No study for three days → 0.
- A 400-day streak from all-history counts → 400.
- Shift by 5: counts[5] equals old counts[0], counts[0...4] are 0, weekday Saturday advances to Thursday (wraps), length stays 371.
- Boundary count: an instant 1 s before `nextDayAt` → 0; at `nextDayAt` → 1; 50 h after → 3.
- Encode then decode round-trips; encoding twice gives identical bytes; `schema` 2 and a truncated file decode to nil.
- Accented table: empty 0.14 and levels 0.35, 0.55, 0.78, 1, each step distinct.
- Statistics' existing streak tests still pass with the shared function.

**Verification:** `tools/mg swift-test --package MeguriKit` passes for HeatmapKitTests and StatsTests.

### U3. App-side writer

**Goal:** `WidgetActivityPublisher` keeps `widget-activity.json` in the App Group current on iOS (KTD6) and reloads the widget only when the bytes change.

**Requirements:** R7, R8, KTD2, KTD6.

**Dependencies:** U2.

**Files:**
- `app/Packages/MeguriKit/Sources/AppModel/Collection/WidgetActivityPublisher.swift` (create)
- `app/Packages/MeguriKit/Sources/AppModel/Collection/ReviewCollection.swift` (modify: own the publisher; forward the events next to `activity.*`; early flush on scene inactive; `await flushNow()` in the background lifecycle task after `sync.backgroundAfterLocalFlush`, before `suspendCollectionForBackground`)
- `app/Packages/MeguriKit/Tests/AppModelTests/WidgetActivityPublisherTests.swift` (create)

**Approach:**
1. Resolve the container from `MeguriAppGroupIdentifier` in the main bundle's Info.plist; nil → inert publisher. On macOS the publisher is not created.
2. Inject the service, a sleeper for the debounce, a file sink and a reload callback so tests run without WidgetKit or a real container.
3. One `heatmapHistory(deckID: nil)` read gives counts (the window) and the streak (from the history map); `no-history` when the history map holds no review.
4. On generation change to nil keep the last file; on a new generation rebuild.

**Patterns to follow:** `ActivityHeatmapStore` (event methods, generation guard, off-main reads); the existing owners drained in `setForeground(false)`'s lifecycle task.

**Test scenarios:**
- A review change then 2 s of quiet → one read and one write; ten changes within 2 s → one write.
- Unchanged data on the next build → no write, no reload.
- Changed counts → write and exactly one reload call.
- `flushNow()` during the debounce → immediate write, pending build cancelled.
- A change committed while the background sync runs is in the file before suspend is called.
- A read failure → no write, the previous file kept; the next `collectionReady` retries.
- No container → no read, no write.
- Collection replaced → the next file holds only the new collection's counts.

**Verification:** AppModelTests pass under `tools/mg swift-test --package MeguriKit`.

### U4. Widget view and entries

**Goal:** The `ActivityWidget` target: timeline-entry derivation (KTD5), sample data, and the SwiftUI view for every R5 state in full colour and the other modes.

**Requirements:** R2–R7, R10, R11.

**Dependencies:** U2.

**Files:**
- `app/Packages/MeguriKit/Package.swift` (modify: `ActivityWidget` target depending on `HeatmapKit`, added to the `MeguriKit` product and as its own library product; test target)
- `app/Packages/MeguriKit/Sources/ActivityWidget/ActivityWidgetEntry.swift` (create)
- `app/Packages/MeguriKit/Sources/ActivityWidget/ActivityWidgetView.swift` (create)
- `app/Packages/MeguriKit/Sources/ActivityWidget/ActivityWidgetSamples.swift` (create: sample snapshots for typical, broken streak, no history; no DesignSystem import)
- `app/Packages/MeguriKit/Sources/ActivityWidget/Resources/Localizable.xcstrings` (create: "No reviews yet", "Open Meguri to get started", "Review activity", "Current streak: %@", the streak value plural, "Review Activity", "See your recent reviews and current streak.")
- `app/Packages/MeguriKit/Tests/ActivityWidgetTests/ActivityWidgetEntryTests.swift` (create)

**Approach:**
1. Timeline: given the file and now, the entries KTD5 defines (dates and shifted snapshots) plus the reload date.
2. View takes the entry and a `monochrome` flag (the widget passes `widgetRenderingMode != .fullColor`; previews pass it directly). It relies on WidgetKit's default content margins at runtime and measures the content size with `GeometryReader`, derives the square from the height left after the line (pitch ≤ 14 pt), and builds `ActivityGrid(counts:weeks:todayWeekday:firstWeekday:)` for levels.
3. Text styles and colours from the system (`.caption2`, `.subheadline`, `.secondary`, `Color.green`); no fixed font sizes or raw colours (lint-ui).
4. Accessibility per R10: the whole view combined into one element.

**Patterns to follow:** `app/Packages/MeguriKit/Sources/Features/Home/ActivityHeatmap.swift` (`ActivityGridView`, opacity and outline drawing).

**Test scenarios:**
- Timeline built 1 s before `nextDayAt`: first entry shift 0, then entries at `nextDayAt` (shift 1) and `nextDayAt + 1 day` (shift 2), reload after the last.
- Timeline built at `nextDayAt + 1 h`: first entry shift 1, never shift 0; reload date in the future.
- Timeline built five days later: first entry shift 5, streak 0, weekday advanced with wrap, reload in the future.
- Content geometry 306 × 126 pt gives 22 weeks at pitch 14; a wider iPad content area gives at most 53 weeks and pitch ≤ 14.
- Streak text: 1 → "1 day", 23 → "23 days", 0 → "0 days".
- Accessibility value strings for ready, no-history and missing states.

**Verification:** ActivityWidgetTests pass; the snapshot renders in U6 match the mockup's layout A.

### U5. Widget extension

**Goal:** `MeguriWidgetBundle` offers the streak widget on iOS: provider reading the App Group file, KTD5 timeline, `systemMedium` only, gallery name and description, container background, tap to Home.

**Requirements:** R1, R5, R7, R9, R11.

**Dependencies:** U4.

**Files:**
- `app/MeguriWidget/MeguriWidgetBundle.swift` (modify: the widget registered under `#if os(iOS)`)
- `app/MeguriWidget/ActivityWidgetProvider.swift` (create)
- `app/Meguri.xcodeproj/project.pbxproj` (modify: link the `ActivityWidget` product to the widget target)

**Approach:** Provider reads `widget-activity.json` from the container named by the extension's own `MeguriAppGroupIdentifier`; `placeholder`, and `getSnapshot` when `context.isPreview` and no readable file exists, use the sample data; `widgetURL` is the app's existing Home link (`meguri://home`, handled by the app's link router). The extension never imports `MeguriCore` or `AppModel`.

**Patterns to follow:** `app/Config/MeguriWidget.xcconfig` comments (KTD16); the app's link router for `meguri://home`.

**Test scenarios:** Test expectation: covered by U4's timeline tests and U6's renders; the provider's file read is a thin wrapper.

**Verification:** `tools/mg build-app --platform ios-sim` and `--platform mac` build with zero warnings; `tools/mg xcode-check` passes (entitlements, synced folders), or is recorded as queued.

### U6. Snapshot matrix and screenshots

**Goal:** Register the widget view in the snapshot matrix (iPhone and iPad) for `typical`, `empty` and `error`, render the broken streak and the monochrome variants in a dedicated test, record baselines, and keep the PNGs for the PR.

**Requirements:** R2–R6.

**Dependencies:** U4.

**Files:**
- `app/MeguriSnapshotTests/Support/MatrixRegistry.swift` (modify: a `PreviewStates` conformance for the widget, here in test support, mapping `typical` to a 23-day streak, `empty` to no history, `error` to the missing file)
- `app/MeguriSnapshotTests/WidgetSnapshotTests.swift` (create: `assertSnapshot(subject: "widget.heatmap", state: "streakBroken" | "monochrome", …, layout: .component)`)
- `app/Snapshots/<device>-<os>/widget.heatmap/...` (create: recorded baselines)

**Approach:** Render the view at the medium widget size with the default widget content margins applied before measuring, the widget's corner radius and the system background, as a component rather than full-screen, so renders match the Home Screen.

**Test scenarios:**
- `typical`, `empty`, `error`, each in the matrix's cells on iPhone and iPad (light and dark).
- `streakBroken` (0 days, secondary flame) and `monochrome` (typical in the accented table), light and dark.

**Verification:** `tools/mg snapshots --platform iphone,ipad --filter 'widget.heatmap*' --record 'widget.heatmap*'` records in the VM, then a run without `--record` passes; `StateCoverageTests` passes.

---

## Verification Contract

| Check | Command | Proves |
|---|---|---|
| Design docs | `tools/mg design-docs` | U1 inventory and generated screens |
| Package tests | `tools/mg swift-test --package MeguriKit` | U2, U3, U4 behaviour |
| UI lint | `tools/mg lint-ui` | system styles and colours only |
| iOS build | `tools/mg build-app --platform ios-sim` | app and extension compile |
| Mac build | `tools/mg build-app --platform mac` | the Mac app still builds with the extension |
| Snapshots | `tools/mg snapshots --platform iphone,ipad --filter 'widget.heatmap*'` (record, then compare) | the renders attached to the PR |
| Linux suites | GitHub Actions on the PR | similarity, static checks, the rest |

## Definition of Done

- Every unit's verification holds and the checks above pass, or a queued VM run is recorded as queued on the PR.
- Commits touching `app/` carry `Role: implementer`, `Spec:` (`stats/widget-families`, `stats/widget-snapshot`, R306–R318) and a recorded `Session:` trailer.
- The PR body carries the widget renders, attached with `gh pr create --attach`, and lists anything unverified (no on-device Home Screen check).
- No experimental or abandoned code remains in the diff.
