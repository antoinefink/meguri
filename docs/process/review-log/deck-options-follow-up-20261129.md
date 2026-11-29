# Deck Options follow-up: aligned scope captions, no Advanced summary, explained Advanced page

The unit started at `e47a117ee` (PR #262 merged). Antoine reviewed the merged page on the Mac on 2026-11-29 and said of the scope menus "Not fully aligned to the left", of the Advanced row's "36.500 days" "Should this really be here", and of the Advanced page "It's not at all clear what those options do. Like maybe below, like there could be like a small indicator." Of the follow-up mock that recommended option A he said: "This looks great. You can carry on and implement your recommendations." The work used two sessions:

- implementer `s-20261129T112314Z-85fb757d` (worktree `deck-options-follow-up`) built the app, the tests and the design records;
- spec-writer `s-20261129T112946Z-86b5b874` wrote `sched/deck-options` O17 and `decks/deck-options-strings` K10 (commits `dca848ad6`, `18990771c`), without reading Anki: every text is Meguri's (K7).

## Changes

- Main page: on the Mac the scope caption takes the plain button style, so it is drawn from its label's leading edge; its label ends with a small `chevron.down`, because the plain style draws no menu indicator (N20.9 exception). iOS keeps the borderless style, which was already aligned.
- The Advanced section row has no summary; its error symbol and "Contains an error" stay.
- Advanced page: a description under each option's label (the label's second text, the form's subtitle style), the unit "days"/"day" after Maximum interval, the three global options under "All Decks" with its footer, and the VoiceOver hint "Applies to every deck." on those three. On iOS the two field rows keep their field trailing (a `LabeledContent` put it under the wrapping description).
- Catalog: six descriptions, the unit, the All Decks header, footer and hint; `deckOptions.summary.days`, `deckOptions.global` and the label format key are withdrawn.

### Help texts checked against the specs

Kept: New cards ignore review limit (`sched/limits` L2), Limits start from top (L3), the All Decks footer (`sched/config-keys`). Changed:

- Maximum interval: "can wait before its next review" became "Meguri sets between two reviews": the option caps the scheduled interval; an overdue card can wait longer.
- Historical retention: "where review history is missing" became "where a card's early reviews are missing or ignored": it is the SM-2 conversion's retention for an incomplete history, which the ignore date can cause (`sched/fsrs-items` I1.4, I3, I5).
- Ignore cards reviewed before: "leaves out cards first reviewed before this date when it adapts the schedule" became "ignores reviews from before this date when it works out how well you remember each card": memory states drop the earlier rows and keep the card (I3); only training drops whole cards, and Meguri runs no parameter training.
- Load balancer: "Moves each review slightly" became "Spreads your reviews more evenly over the days. When you answer a card, Meguri picks a nearby day with fewer cards due.": it never moves scheduled reviews; it chooses the day when a card is answered, within fuzz's range (`sched/load-balancer` W3).

## Independent review

An independent Opus review read the full diff against O17, K10, N20.9 and N11.9 and reported 11 findings. Fixed:
- the alignment test compared accessibility frames, which matched before the fix too; it now compares where the text is drawn;
- the plain style draws no menu indicator (seen in the VM render; the label now ends with the symbol);
- text lookups read the value of toggles, which is a number;
- the Global tests would have passed on the old labels;
- tests at the largest text size checked rows without scrolling to them;
- a toggle reached out of reading order did not say it is global (the hint);
- the description identifier exists only on the field rows (the contract says so now);
- the touch test did not compare the unit with the field's value;
- the withdrawn format key and the inventory's VoiceOver sentence.

Kept as is: VoiceOver reads the unit as its own element after the field, and the Historical retention text keeps "you remembered", since the user sets it from their past results.

CodeRabbit on PR #263 asked twice for `bringToFront` before Mac clicks and keys; both fixed (`4c2815ea1`, `90fb4a584`).

## Focused verification

- MeguriKit: 7 string tests and 54 Deck Options model and real-core tests passed (`swift-test/20261129T122911Z-92274`).
- `lint-ui` and `design-docs` passed.
- Test VM, on `90fb4a584`:
  - Mac `DeckOptionsUITests`: 5 of 5 passed (`ui-test/20261129T122510Z-86373`), including the new journey: drawn alignment of the three captions, Tab and Space open a caption's menu with full keyboard access, no Advanced summary, the six descriptions, the unit, All Decks, no Global, the count line with the date on.
  - iPhone `DeckOptionsTouchUITests`: 2 of 2 passed (`ui-test/20261129T120950Z-65612`), the new journey at the default and the largest accessibility text size.
  - iPad: 3 of 3 passed (`ui-test/20261129T121649Z-75026`), compact (both sizes) and regular width.
- The VM runs found three defects, all fixed: no menu indicator with the plain style (Mac); the fields under their descriptions (iPhone); the deck menu's Deck Options out of reach at the largest text size (test only).

## Renders

Three render-and-fix rounds on the Mac and iPhone, one on iPad, all light mode: the main page, the Advanced page with the date off and on, the open caption menu with its focus ring, the iPhone Advanced page at the largest text size. Dark mode was not rendered. The Advanced page had not been captured before this unit, so there is no before image of it. This screen is not in the snapshot matrix, so the critic job could not run on it.
