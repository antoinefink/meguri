# Pre-merge review of web study

Start `10fd10f63` on 2026-12-28, pull request 401. Antoine asked for a full
review before merging, with one condition: studying on the web must not make
anything that already exists worse. He also asked for a calmer Study summary.
The work continues [web study](../24/web-study.md).

Four reviewers read the change: recovery and native sync; scheduling against the
native engine; the web interface and existing pages; card isolation, rendering
and packaging. None found a blocker.

## Effects on existing behavior, fixed

- An interrupted web grade could leave its recovery record pending. Native sync,
  MCP writes and Browse writes were then refused for that account until a server
  restart or another study request. The request now withdraws or settles its own
  record, and the background sweep settles one that outlived its request. An
  unreadable collection no longer stops the server from starting.
- A panic inside study could fail every later sync, through a shared lock. The
  sessions are now forgotten instead.
- A hostile card with deeply nested clozes could exhaust the server's memory. The
  size check came after rendering. Such cards now show as text.
- Browse failed a whole page when one card had an unknown state. Only that card
  is now marked unavailable.
- Search matches in Browse were unreadable in dark mode. Account pages had become
  wider than before.
- The image workflow did not watch the crates and card files that the server now
  compiles, so a scheduling fix alone would not have published a server.

## Study, fixed

- Card audio never played: the page policy blocked it. The tests replaced the
  audio element, so one test now plays a real file.
- An action on an expired session disabled grading. Done and Decks could return
  to review or stay there when the session had ended or the connection was lost.
- Large images fell back to text on slow phones after 250 ms.
- Learn ahead saved while the number was being typed. Old notices and dialogs
  reappeared. "Show in Browse" did not open the card. A cancelled busy dialog left
  an empty page. Dark mode flashed light while loading.
- The 12 MB math file can be cached and is asked for again after a lost download.
- Card scripts can no longer add a nested document with its own WebRTC.

- Cards that a native app buried yesterday stayed hidden on the web when that app
  synced first today: it sends the new day marker, not the restored cards. The
  first web answer after the day changed did not count toward the daily limit or
  bury siblings. Neither changed how native apps schedule.
- A leech answer failed on a note with 256 or more tags. Custom study failed for
  some deck names and created its deck with other collapsed flags than native.

The scheduling reviewer compared an accepted answer with native: the same card,
history, sibling and deck changes, with server stamps. Undo stops at rows that a
sync has delivered or changed. On 60,000 cards the longest read held the account
for about 0.1 s, which is how long a native sync can wait.

## Study summary

The card with the large number is gone. One line of normal text sits under the
title, worded as the native Study row. Study is the only primary button. The
decision is in `docs/design/decisions.md`.

## Audit scan test

The 50,000-card audit test failed twice on hosted runners at its production limit
of 60 s. It took 57 to 59.8 s on slow runners in pull requests 390 to 400, before
web study. Test builds now compile dependencies with light optimization: 33.4 s
became 16.7 s on the review machine. The test, its limit and release builds are
unchanged.

## Known limits

- A hostile card script may still find a way to send out what its own card shows.
  It cannot reach the account, other cards or the collection.
- A card script can press a rating for its own card right after the member
  reveals it. W14.6 allows one grade for each reveal.
- The frame leaves out media files over 8 MiB.
- Review ahead, Forgotten cards and Rebuild refuse about 5,000 cards or more.
- The two unapplied findings about the day marker remain as the pull request
  describes them. They follow the native rule.
