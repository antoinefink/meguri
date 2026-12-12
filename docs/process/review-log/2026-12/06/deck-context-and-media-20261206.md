# PR #307 verification

Base `63203a4742163c36634289c6b4fb6b05751bb9d7`. This record covers the app and Core in [PR #307](https://github.com/antoinefink/meguri/pull/307).

## Statistics

- Implementation `cleanroom/20261206T101152Z-40356`; independent review `cleanroom/20261206T101921Z-53071` found no source defects.
- `swift-test/20261206T103258Z-72096` passed the Statistics and navigation selections. `ui-test/20261206T102550Z-62717` passed both short-tap tests, including their scrolling and hold assertions. The portrait capture run `ui-test/20261206T110847Z-18743` passed the deck-scoped range case and captured a single day for All Decks. The compact breakdown control uses a menu. The final test harness selects By Answer through that control. [Native Statistics captures](https://github.com/antoinefink/meguri/pull/307#issuecomment-7456474303).

## Review controls, Deck Options and Decks search

- Implementation `cleanroom/20261206T101151Z-40035`; independent review `cleanroom/20261206T101921Z-53071` found no source defects. The shell reads actual window bounds so keyboard avoidance keeps the current navigation stack mounted.
- The first numeric edit and inline search cases passed in `ui-test/20261206T102550Z-62717`. Keep Editing and Discard passed in `ui-test/20261206T104553Z-87669`. The standard landscape run in `ui-test/20261206T110847Z-18743` captured the centered Show Answer control and four evenly spaced rating buttons. [Decks and Deck Options](https://github.com/antoinefink/meguri/pull/307#issuecomment-7456036126) and [landscape review](https://github.com/antoinefink/meguri/pull/307#issuecomment-7456158931).
- `ui-test/20261206T113721Z-47378` passed the wide layout test at standard and largest text sizes. The test read the painted button edges where the native accessibility frame included the full stack.
- The simulator posture job refused to open the Duo device because its control tooltip could not be verified. The pool released the lease. Opened hardware posture remains unverified.

## Custom Study

- Implementation `cleanroom/20261206T101204Z-41327`. Independent review `cleanroom/20261206T102730Z-66686` found invalid historical receipt, missing Default deck, and stale editor cases. Fixes were reviewed at `cleanroom/20261206T103737Z-76656`.
- `core-test/20261206T103725Z-76248` passed 24 cases. `swift-test/20261206T104342Z-82593` passed both real collection replacement cases, and `swift-test/20261206T104422Z-82591` passed the 28 focused model cases.
- `cleanroom/20261206T110206Z-11657` gave the buttons separate identifiers. `cleanroom/20261206T110715Z-17391` kept the native label and value layout.

- `ui-test/20261206T111545Z-22471` passed the source-deck journey in light and dark appearance, including Edit and Clear for the daily limits and filtered session. It also passed the desktop Statistics keyboard and pointer case. [Custom Study captures](https://github.com/antoinefink/meguri/pull/307#issuecomment-7456595147).

- `ui-test/20261206T114556Z-56545` passed the largest-text iPhone journey through saving, reopening, editing, and clearing the signed adjustment. Visual inspection identified truncation in the read-only mode. `cleanroom/20261206T115218Z-65562` used a native wrapping value at accessibility text sizes. Independent review `cleanroom/20261206T115430Z-68615` cleared that change.

## Local Check Media

- Core and app implementation `cleanroom/20261206T101224Z-42045` and `cleanroom/20261206T102832Z-67797`. Independent core reviews `cleanroom/20261206T102903Z-68539`, `cleanroom/20261206T104729Z-91622`, and `cleanroom/20261206T110121Z-11057` examined reference, ownership, file identity, case collision, and restore handling.
- The existing trailing-dot restore test exposed a compatibility regression. It failed alone in `core-test/20261206T104938Z-94896` and passed alone in `core-test/20261206T105132Z-98036` after correcting the exact-name occupancy check. Engine, storage, and real FFI work passed in the 74-case combined run `core-test/20261206T110230Z-12485`.
- App review `cleanroom/20261206T104603Z-89416` found ordinary sync admission, automatic backup admission, partial mutation, and file identity issues. Fixes `cleanroom/20261206T105116Z-97666` passed follow-up source review `cleanroom/20261206T110247Z-14487`.
- `swift-test/20261206T105825Z-8076` passed 11 Swift bridge and instrumentation tests. `swift-test/20261206T110231Z-12832` passed 48 tests, including both normal sync orderings, cancellation and handoff, automatic backup admission, cadence, and Custom Study persistence. The native Collection settings entry passed in `ui-test/20261206T105743Z-5890`.

- The bounded recovery follow-up moves hashing and file copying out of the collection writer. Independent review `cleanroom/20261206T111747Z-26075` cleared the finding. `core-test/20261206T111736Z-25735` passed all 85 targeted tests, including writer availability during recovery, interrupted publication, collisions, and reopening the collection. [Collection settings and report](https://github.com/antoinefink/meguri/pull/307#issuecomment-7456307546).

- GitHub and `core-lint/20261206T112638Z-36292` reproduced a redundant reference in the filename comparison. `cleanroom/20261206T112654Z-36632` removed it. `core-lint/20261206T112818Z-39856` passed.

- The iPhone run `ui-test/20261206T113721Z-47378` showed separate Check Trash and Restore buttons but gave both the disclosure header’s identifier. `cleanroom/20261206T114351Z-55595` scoped the identifier to the native label. Independent source review `cleanroom/20261206T114601Z-58175` confirmed that the controls remain separate. The Mac capture helper uses the established AppKit initialization from the native capture review of 2026-11-16.

- The complete Check Media journeys passed on iPhone (`ui-test/20261206T114556Z-56545`) and Mac (`ui-test/20261206T114702Z-59479`). Both confirmed moves and restores and ran Check Media again. [Native recovery captures](https://github.com/antoinefink/meguri/pull/307#issuecomment-7456956113).
