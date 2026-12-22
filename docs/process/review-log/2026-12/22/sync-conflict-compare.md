# Sync conflict comparison

Started 2026-12-22 at `6d3c56f44`. Antoine approved design option B. [PR 379](https://github.com/antoinefink/meguri/pull/379) carries the hosted checks. Fixtures are invented.

## Review

Codex, Antigravity and CodeRabbit reviewed the change separately. The first two agreed on the main defects. Fixed:

- Keep Server accepted a second download whose counts matched but whose text had changed. It now needs the same stamps. A test covers it.
- A review hid a suspension, flag or move made on the other side, and an older version counted as superseded with no shared sync. Both could make "Nothing is lost" false.
- The app filtered card differences that the core had already filtered.
- The sheet's state was dropped with the replaced collection, so the last page could not show.
- The sheet could say Done before the transfer when an older binding was ready, and stay open after a replaced coordinator.
- Cancel at the first moment of a transfer was ignored. Cancel during a preparation could leave its question behind.
- The comparison now also ends before a drain joins the running action.
- The media line says again that files can be replaced or deleted.
- On Mac a long list scrolls. VoiceOver names the side of each count and the state of each step.

Not changed: stopping a comparison goes through the control lane, as every other stop does; that lane never waits for a reader.

## Differences from the prototype

When the server cannot be reached, the sheet shows one page with the failure and Try Again. The prototype kept both columns.

## Evidence

- Core: 65 focused tests passed. A synthetic pair of 150,000 notes and 1,000,000 reviews compared in 0.17 s; the timing test was not kept.
