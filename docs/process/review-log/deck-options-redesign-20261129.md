# Deck Options redesign (1B, 2C, 3B, 4A) and Save fixes

The unit started at `9c40cbc89`. Antoine chose 1B, 2C, 3B and 4A in chat on 2026-11-28/29: "1B 2C 3B 4A You can go ahead with the implementation." The work used three sessions:

- implementer `s-20261129T074921Z-0f0e5b00` built the app and the design records;
- spec-writer `s-20261129T080029Z-ecd1deea` wrote `sched/deck-options` O17 and `decks/deck-options-strings` K10, without reading Anki, since the texts needed already existed in K2–K5;
- implementer `s-20261129T080101Z-b6ac9a39` made the core change and wrote the engine order test.

For about a minute two agents shared one index, and commit `93ede4173` picked up staged spec hunks under implementer trailers. The spec-writer reverted them in `924751f2c` and re-applied them in `dc129b44c`. The net change is zero.

## Changes

- The page model holds every option O3 lets the page show, the deck's This-deck values and an active Today-only limit. It reads steps through the core, holds the ignore date with M5's count, and keeps the save-unavailable reason and the changed-elsewhere state.
- The main page shows a scope menu under each overridable row, and the section rows push the section pages. At compact width a choice setting is a pushed list; on the Mac and at regular width it is a trailing menu with a help button.
- Core: the page's warnings now read the kept deck values in force (`1c16aa327`).
- Bug fixes:
  - A. `resuming` is cleared on every exit, guarded per request, and deck writers are admitted once the local resume succeeds.
  - B. Picks made during a silent reload are deferred and applied to the new draft only when their preset and scope still match.
  - C. A `generation` `didSet` ends the page.
  - D. Save is one toolbar button with ⌘↩; ⌘S comes from File › Save.
  - E. A refusal for an option no row shows raises an alert, and the draft's warnings stay.

## Independent review

- An independent Opus review read the full diff against O17, K10, N20.9 and N11.9. It reported 17 findings. All of these were fixed in `93ede4173` and `c480565a9`:
  - a deferred pick wiped by a follow-up reload, or applied to another preset or scope;
  - unrelated config keys counting as a change;
  - the row shown on a clean draft;
  - Keep Editing over an edit the core refused;
  - an untracked count task;
  - `resuming` ending before the add flow's resume;
  - refusals clearing warnings;
  - ⌘S from a section page;
  - the iOS back-history menu closing a changed draft without asking;
  - the order of save blockers;
  - the section row's VoiceOver value;
  - weak test assertions.
- CodeRabbit on PR #262 raised eight findings, all fixed in `131e04815` and `6b5f2aecf`. The major one: the core save refuses a draft read before a change elsewhere, because of a `TableUntouched` precondition on Decks, DeckConfig and Config. Keep Editing therefore now moves the page's edits onto a freshly read core draft. The others:
  - picks kept through a failed silent read;
  - a canonical steps rewrite no longer cancelling a pending switch;
  - an Add whose page could not be read no longer reported as refused;
  - rollover rereading a shown Today-only limit;
  - nonexistent calendar days kept as stored text;
  - an `Int` trap in the Advanced summary;
  - a spec test row's expected outcome.

## Focused verification

- Rust `core-test`:
  - `engine_it` `deck_options::` passed 25 of 25 (`20261129T080934Z-70080`), including the new descending-retrievability test. Running session after the save: shown card first, then descending retrievability. New session: [1, 3, 2, 0].
  - `ffi_it` `deck_options_ffi::` passed 2 of 2 (`20261129T081104Z-70508`).
- Swift:
  - MeguriKit `DeckOptions|deckOptions`: 53 model and real-core tests plus 6 string tests passed (`swift-test/20261129T090733Z-15979`).
  - MeguriCore deck options bridge: 5 passed (`20261129T082425Z-85721`).
- `lint-ui` and `design-docs` (`20261129T081818Z-76569`) passed. The latest MeguriKit focused run, `swift-test/20261129T102233Z-22495`, passed 54 model tests and 6 string tests.
- Neighbouring MeguriKit suites passed 211 tests (`swift-test/20261129T093016Z-41773`): `FieldEditorTests`, `ReviewCollectionProviderOnlyTests`, `FilteredStudyModelTests`, `BackupRecoveryTests`, `AppNavigationTests` and `ReviewCollectionStartupTests`. One test was skipped; see below.
- Test VM, on the branch's latest code:
  - Mac `DeckOptionsUITests`: 4 of 4 passed (`ui-test/20261129T103431Z-39327`).
  - iPhone `DeckOptionsTouchUITests`: compact passed (`ui-test/20261129T102833Z-31307`).
  - iPad: compact and regular width passed (`ui-test/20261129T103056Z-34327`).
- The VM runs found three defects, all fixed:
  - The save-unavailable row left the top of the form while a correction was typed, and one keystroke was lost (Mac). The row now stays until the correction commits.
  - Mac section pages had no back button. They now get the shell's Back with ⌘[.
  - On touch, the Preset menu and New Preset sat flush on one line, and the choice list was tinted as buttons.
- Earlier VM attempts failed with "No space left on device". The guest held copies for 103 worktrees, 97 of them no longer present on the host. Those copies were removed, which freed 113 GiB.

## Renders

There were two render-and-fix rounds, on compact iPhone, compact and regular iPad, and Mac, all light mode. The renders show: the main page, the Review sort order list, Burying, This deck only, the save-unavailable row, the Display Order page and its help popover. Dark mode was not rendered. This screen is not in the snapshot matrix, so the critic job could not run on it.

## Inherited failure

`FieldEditorTests` `preparedAddDraftFlushFeedsOneDurableU27WriteAndExistingStudy` started and then printed nothing more.

- With this branch it stopped for 9 to 14 minutes in three runs.
- With master's `ReviewCollection.swift` in place of this branch's, on an idle machine, it stopped the same way (`swift-test/20261129T091620Z-29412`, ended by the 10-minute timeout).
- The neighbouring suites were therefore run with that one test skipped.
