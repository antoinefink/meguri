# Deck options strings

Spec: decks/deck-options-strings
Requirements: R731, R736, R739, R740, R741, R742, R743, R745, R746, R747, R748, R749, R750, R751, R752
Anki: 26.09.3 (the English of Anki desktop's deck options screen, except the differences K8 lists)
Scenarios: none (screen text; U232 to U234 test it, K9)

The deck options screen text that must be Anki's, because users look these names up in Anki's manual and forums: the section and option names (R736), the limit tabs (R740, R742), the labels of every choice list (R743, R745, R746, R750) and the preset picker's label (R731). U232, U233 and U234 take these texts only from this file. Every other text on the screen is Meguri's (K7). The options, their fields, values and order are `sched/deck-options` O3; this file adds only their display text. Where O3, O11 or a screen contract gives a name or a choice in short form (O3's `0 Sequential`, or "ascending difficulty" for value 6 of Review sort order), the text shown is the one here (`Sequential (oldest cards first)`, `Easy cards first`), and the names and choice labels here are Anki's, not Meguri's.

## K1. Keys and form

- Every string is an entry of the Deck Options String Catalog with the stable key given here. The English value is the one given; other languages are Meguri's own translations of the English. Keys never change once shipped; a changed meaning gets a new key.
- `%@` is a text argument and `%lld` an integer argument; with several arguments they are numbered (`%1$@`, `%2$lld`). A plural entry varies on its integer argument: English uses **one** for exactly 1 and **other** for every other value, 0 included.
- Text is shown exactly as given: sentence case for option names and choice labels, title case for section names and some choices, as Anki writes them. Meguri does not change their case to match other controls.
- Apostrophes are typographic (’), as `review/reviewer-strings` S1 decides for the reviewer; Anki writes ASCII `'` (K8).
- The same English word in two lists (`Random`, `Show Reminder`) has one key per list, so a translation can differ by context.

## K2. Sections (R736)

In the order the screen shows them under the Advanced disclosure (`sched/deck-options` O3).

| Key | English |
|---|---|
| `deckOptions.section.dailyLimits` | Daily Limits |
| `deckOptions.section.newCards` | New Cards |
| `deckOptions.section.lapses` | Lapses |
| `deckOptions.section.displayOrder` | Display Order |
| `deckOptions.section.burying` | Burying |
| `deckOptions.section.audio` | Audio |
| `deckOptions.section.timers` | Timers |
| `deckOptions.section.autoAdvance` | Auto Advance |
| `deckOptions.section.advanced` | Advanced |

- The Essentials section and the Advanced disclosure that holds these sections are Meguri's (K7). The disclosure's label is its own key, even where its English is also `Advanced`.
- No FSRS section is shown, so it has no title here: O3's FSRS rows are Desired retention and its This deck tab, which show only in Essentials (R736), and the rest of Anki's FSRS section is hidden (R752).

## K3. Option names (R736, R739 to R751)

One name per option of `sched/deck-options` O3, in O3's order. An option shown in Essentials keeps the same key and name there (R736: each option appears once).

| Key | English | Field or key (O3) |
|---|---|---|
| `deckOptions.option.newPerDay` | New cards/day | `new_per_day` |
| `deckOptions.option.reviewsPerDay` | Maximum reviews/day | `reviews_per_day` |
| `deckOptions.option.newCardsIgnoreReviewLimit` | New cards ignore review limit | `newCardsIgnoreReviewLimit` |
| `deckOptions.option.applyAllParentLimits` | Limits start from top | `applyAllParentLimits` |
| `deckOptions.option.desiredRetention` | Desired retention | `desired_retention` |
| `deckOptions.option.learnSteps` | Learning steps | `learn_steps` |
| `deckOptions.option.insertOrder` | Insertion order | `new_card_insert_order` |
| `deckOptions.option.relearnSteps` | Relearning steps | `relearn_steps` |
| `deckOptions.option.minimumLapseInterval` | Minimum interval | `minimum_lapse_interval` |
| `deckOptions.option.leechThreshold` | Leech threshold | `leech_threshold` |
| `deckOptions.option.leechAction` | Leech action | `leech_action` |
| `deckOptions.option.newGatherPriority` | New card gather order | `new_card_gather_priority` |
| `deckOptions.option.newSortOrder` | New card sort order | `new_card_sort_order` |
| `deckOptions.option.newMix` | New/review order | `new_mix` |
| `deckOptions.option.interdayLearningMix` | Interday learning/review order | `interday_learning_mix` |
| `deckOptions.option.reviewOrder` | Review sort order | `review_order` |
| `deckOptions.option.buryNew` | Bury new siblings | `bury_new` |
| `deckOptions.option.buryReviews` | Bury review siblings | `bury_reviews` |
| `deckOptions.option.buryInterdayLearning` | Bury interday learning siblings | `bury_interday_learning` |
| `deckOptions.option.disableAutoplay` | Don’t play audio automatically | `disable_autoplay` |
| `deckOptions.option.skipQuestionWhenReplayingAnswer` | Skip question when replaying answer | `skip_question_when_replaying_answer` |
| `deckOptions.option.capAnswerTime` | Maximum answer seconds | `cap_answer_time_to_secs` |
| `deckOptions.option.showTimer` | withdrawn 2026-11-19 (`review/timers#T2`): not in the catalog, not shown, the key not reused | `show_timer` |
| `deckOptions.option.stopTimerOnAnswer` | withdrawn 2026-11-19 (`review/timers#T2`): not in the catalog, not shown, the key not reused | `stop_timer_on_answer` |
| `deckOptions.option.secondsToShowQuestion` | Seconds to show question for | `seconds_to_show_question` |
| `deckOptions.option.secondsToShowAnswer` | Seconds to show answer for | `seconds_to_show_answer` |
| `deckOptions.option.waitForAudio` | Wait for audio | `wait_for_audio` |
| `deckOptions.option.questionAction` | Question action | `question_action` |
| `deckOptions.option.answerAction` | Answer action | `answer_action` |
| `deckOptions.option.maximumInterval` | Maximum interval | `maximum_review_interval` |
| `deckOptions.option.historicalRetention` | Historical retention | `historical_retention` |
| `deckOptions.option.ignoreRevlogsBefore` | Ignore cards reviewed before | `ignore_revlogs_before_date` |

- The Load balancer toggle (`loadBalancerEnabled`) has no Anki name: Anki desktop shows no such option (`sched/deck-options` O12). Its label is Meguri's (K7).

## K4. Limit tabs (R740, R742)

| Key | English | Shown on |
|---|---|---|
| `deckOptions.tab.preset` | Preset | New cards/day, Maximum reviews/day, Desired retention |
| `deckOptions.tab.thisDeck` | This deck | the same three |
| `deckOptions.tab.todayOnly` | Today only | New cards/day and Maximum reviews/day only |

## K5. Choice labels (R743, R745, R746, R750)

Each list in the menu order of `sched/deck-options` O3, as value → label.

| Key | Value | English |
|---|---|---|
| `deckOptions.insertOrder.sequential` | 0 | Sequential (oldest cards first) |
| `deckOptions.insertOrder.random` | 1 | Random |
| `deckOptions.leechAction.suspend` | 0 | Suspend Card |
| `deckOptions.leechAction.tagOnly` | 1 | Tag Only |
| `deckOptions.gather.deck` | 0 | Deck |
| `deckOptions.gather.deckThenRandomNotes` | 5 | Deck, then random notes |
| `deckOptions.gather.ascendingPosition` | 1 | Ascending position |
| `deckOptions.gather.descendingPosition` | 2 | Descending position |
| `deckOptions.gather.randomNotes` | 3 | Random notes |
| `deckOptions.gather.randomCards` | 4 | Random cards |
| `deckOptions.newSort.cardTypeThenGathered` | 0 | Card type, then order gathered |
| `deckOptions.newSort.gathered` | 1 | Order gathered |
| `deckOptions.newSort.cardTypeThenRandom` | 2 | Card type, then random |
| `deckOptions.newSort.randomNoteThenCardType` | 3 | Random note, then card type |
| `deckOptions.newSort.random` | 4 | Random |
| `deckOptions.mix.mixWithReviews` | 0 | Mix with reviews |
| `deckOptions.mix.afterReviews` | 1 | Show after reviews |
| `deckOptions.mix.beforeReviews` | 2 | Show before reviews |
| `deckOptions.reviewSort.dueThenRandom` | 0 | Due date, then random |
| `deckOptions.reviewSort.dueThenDeck` | 1 | Due date, then deck |
| `deckOptions.reviewSort.deckThenDue` | 2 | Deck, then due date |
| `deckOptions.reviewSort.ascendingIntervals` | 3 | Ascending intervals |
| `deckOptions.reviewSort.descendingIntervals` | 4 | Descending intervals |
| `deckOptions.reviewSort.easyFirst` | 6 | Easy cards first |
| `deckOptions.reviewSort.difficultFirst` | 5 | Difficult cards first |
| `deckOptions.reviewSort.ascendingRetrievability` | 7 | Ascending retrievability |
| `deckOptions.reviewSort.descendingRetrievability` | 11 | Descending retrievability |
| `deckOptions.reviewSort.relativeOverdueness` | 12 | Relative overdueness |
| `deckOptions.reviewSort.random` | 8 | Random |
| `deckOptions.reviewSort.added` | 9 | Order added |
| `deckOptions.reviewSort.latestAddedFirst` | 10 | Latest added first |
| `deckOptions.questionAction.showAnswer` | 0 | Show Answer |
| `deckOptions.questionAction.showReminder` | 1 | Show Reminder |
| `deckOptions.answerAction.buryCard` | 0 | Bury Card |
| `deckOptions.answerAction.answerAgain` | 1 | Answer Again |
| `deckOptions.answerAction.answerGood` | 2 | Answer Good |
| `deckOptions.answerAction.answerHard` | 3 | Answer Hard |
| `deckOptions.answerAction.showReminder` | 4 | Show Reminder |

- The `mix` keys serve both New/review order and Interday learning/review order, which have the same list.
- Review sort order shows Anki's FSRS labels: value 6 (stored as descending ease) is `Easy cards first` and value 5 (ascending ease) is `Difficult cards first`, in that order, as O3 lists them. Anki's ease labels (`Ascending ease`, `Descending ease`) are never shown (R746, R752).

## K6. Preset picker (R731)

| Key | English (one / other) | Arguments |
|---|---|---|
| `deckOptions.preset.usedBy` | `%1$@ (used by %3$@ deck)` / `%1$@ (used by %3$@ decks)` | `%1$@` the preset's name as the draft holds it; `%2$lld` the use count the picker shows (`sched/deck-options` O6.1, O6.3), which chooses the plural form and is not shown; `%3$@` that count written in the locale's integer format with grouping |

- Examples: `Languages (used by 4 decks)`, `Default (used by 1 deck)`, and `Test (used by 0 decks)` for a preset the draft has just added (`sched/deck-options` O6.3).
- The shown count is `%3$@`, never `%2$lld`: a printf-style integer does not group, and Anki's translated text writes the number grouped (`Languages (used by 1,234 decks)`). This is the convention of `stats/heatmap-presentation` M10.3.
- The name is shown as stored, never trimmed or escaped.

## K7. Meguri's texts (not listed here)

These are Meguri's own (R734, R1959, `sched/deck-options` O11) and take their wording from Meguri's String Catalog, not from Anki: the screen's title, the Essentials section, the Advanced disclosure, the marking of the global options (R735: on the native page, the All Decks header and footer, K10), the descriptions under the Advanced options and the unit after Maximum interval (`sched/deck-options` O17.6), every help popover (R734, R747), the restore-default control, the warnings and errors of `sched/deck-options` O4 (R739 "Anki's warning" is the condition, not the wording), the Discard / Keep editing prompt, the preset menu items and name prompt (R732), the removal confirmation (R733), the scope captions and menu of the rows a deck can override (`sched/deck-options` O17.5), the save-unavailable ("Waiting for …") and changed-elsewhere status rows (U232), the Load balancer label (R751), `Off` for a zero Auto Advance time (U234), the percentage form of desired retention (R742), and the ignore-date count line (`sched/deck-options` O2 item 7). The save's undo step name, `Deck Options`, is `sched/deck-options` O7's (`conformance/undo-ops` V4).

Changed 2026-11-29: the native page (`sched/deck-options` O17) now shows several of these texts, and K10 gives their keys and English: the scope captions and menu items, the status rows, the Load balancer label, `Off` for a zero time, the ignore-date count line, the help of Insertion order, Leech action, Question action and Answer action, and the O4 issue texts the sub-pages add.

Changed 2026-11-29 (follow-up): the page no longer shows "Global" after the labels of the global options. The All Decks group of the Advanced page replaces it on this page (R735 named the "Global" text). The Advanced page also shows a description under each option and the unit after Maximum interval. K10 gives their keys and English.

## K8. Differences from Anki

- Apostrophes are typographic (K1); Anki writes `Don't play audio automatically`.
- Anki's English for Question action ends with a space; Meguri's has none.
- Review sort order never offers the two ease labels (K5).

## K9. Tests

No scenario: these texts are not core output. U232's String Catalog test compares the English value of every key in K2 to K6 with these tables, and U234's test of each picker compares its labels and their order with K5.

## K10. The native page (Meguri, 2026-11-20)

The page of `sched/deck-options` O17 (`docs/design/native-interface-contract.md` N20.9). Decided 2026-11-20 (option 6B): its row labels use Apple's title case over Anki's wording, so for these three options K3's English is not shown on the main page. These texts are Meguri's.

Changed 2026-11-29 (the owner's chat picks "1B 2C 3B 4A", N20.9; `sched/deck-options` O17): the main page keeps K10's title case. The sub-pages show K2's section names as their titles, K3's option names in K3's sentence case, and K5's choice labels; a choice page's title is the option's K3 name. The main page's section rows show K2's names. The new texts are in the tables after the 2026-11-25 ones.

| Key | English | Shown |
|---|---|---|
| `deckOptions.v1.title` | Deck Options | the page's title |
| `deckOptions.v1.preset` | Preset | the preset row's label |
| `deckOptions.v1.presetFooter` | `Used by %2$@ decks. Changes apply to all of them.` / one: `Used by this deck only.` | the preset row's footer; `%1$lld` the use count (O6.1), which chooses the form and is not shown; `%2$@` that count in the locale's integer format with grouping (K6's convention) |
| `deckOptions.v1.section.dailyLimits` | Daily Limits | section header |
| `deckOptions.v1.newPerDay` | New Cards per Day | row |
| `deckOptions.v1.reviewsPerDay` | Maximum Reviews per Day | row |
| `deckOptions.v1.section.memory` | Memory | section header |
| `deckOptions.v1.desiredRetention` | Desired Retention | row |
| `deckOptions.v1.desiredRetentionFooter` | How likely you are to remember a card when it comes back. | Memory's footer |
| `deckOptions.v1.ownLimits` | withdrawn 2026-11-29 (O17.1): not in the catalog, not shown, the key not reused | (was Daily Limits' footer) |
| `deckOptions.v1.ownRetention` | withdrawn 2026-11-29 (O17.1): not in the catalog, not shown, the key not reused | (was added to Memory's footer) |
| `deckOptions.v1.save` | Save | the confirmation button |

- The preset menu's items keep K6's `deckOptions.preset.usedBy`.
- Extended 2026-11-25 at the user's request (O17, N20.9): Advanced → Display Order uses K2's section name and the five K3 option names with K5's exact choice labels and order. The disclosure and supporting text are Meguri's localized catalog entries:

| Key | English |
|---|---|
| `deckOptions.disclosure.advanced` | withdrawn (left the catalog 2026-11-27): not shown, the key not reused |
| `deckOptions.displayOrder.footer` | withdrawn (removed by the owner 2026-11-27): not in the catalog, not shown, the key not reused |
| `deckOptions.preset.new` | New Preset… |
| `deckOptions.preset.newTitle` | New Preset |
| `deckOptions.preset.name` | Name |
| `deckOptions.preset.create` | Create |
| `deckOptions.preset.newFooter` | New presets start with the built-in defaults. When you save, this deck uses the selected preset. |
| `deckOptions.preset.createFailed` | The preset could not be prepared. Cancel to return to your options. |
| `deckOptions.preset.validationFailed` | The preset was prepared, but its options could not be checked. Save to try again. |

- Cancel reuses `deckOptions.cancel`. These entries follow the catalog's current English localization and fallback support; no translated language is introduced by this extension.
- The Discard prompt uses the editor's "Discard changes?", Discard and Keep Editing (`editor/editing-strings`).
- Changed 2026-11-29: Display Order is now its own sub-page (O17.6), not a part of a disclosure. It has no footer.

Added 2026-11-29 (O17). Plural entries follow K1: **one** for exactly 1, **other** for every other value.

Scope of the three rows a deck can override (O17.5). `%@` is the selected preset's value, written as the row writes it.

| Key | English | Shown |
|---|---|---|
| `deckOptions.scope.preset` | Preset value | caption: the row shows the preset's value |
| `deckOptions.scope.thisDeck` | This deck only | caption: a This-deck value equal to the preset's |
| `deckOptions.scope.thisDeck.differs` | This deck only · preset is %@ | caption: a This-deck value that differs from the preset's |
| `deckOptions.scope.todayOnly` | Today only | caption: an active Today-only limit equal to the preset's |
| `deckOptions.scope.todayOnly.differs` | Today only · preset is %@ | caption: an active Today-only limit that differs from the preset's |
| `deckOptions.scope.usePreset` | Use Preset Value (%@) | menu item |
| `deckOptions.scope.useThisDeck` | This deck only | menu item |

Status rows, the preset footer and Save (O17.1, O17.7).

| Key | English | Shown |
|---|---|---|
| `deckOptions.preset.missing` | This deck’s preset is missing. Saving gives it the selected preset. | added to the preset footer when `preset_missing` holds |
| `deckOptions.blocked.errors` | Correct the errors to save. | save unavailable: an O4 error in the draft |
| `deckOptions.blocked.sync` | Waiting for sync to finish. | save unavailable: sync running |
| `deckOptions.blocked.collection` | Waiting for the collection to be ready. | save unavailable: the collection not ready |
| `deckOptions.blocked.review` | Waiting for the review to end. | save unavailable: a review in progress |
| `deckOptions.blocked.undo` | Waiting for Undo to finish. | save unavailable: Undo running |
| `deckOptions.blocked.export` | Waiting for the export to finish. | save unavailable: an export running |
| `deckOptions.blocked.transfer` | Waiting for the transfer to finish. | save unavailable: a transfer running |
| `deckOptions.blocked.otherChange` | Waiting for another change to finish. | save unavailable: any other collection work |
| `deckOptions.changed.title` | These options were changed elsewhere. | changed-elsewhere row |
| `deckOptions.changed.reload` | Reload | its button |
| `deckOptions.changed.keepEditing` | Keep Editing | its button |
| `deckOptions.saveFailed.invalid` | Some options are not valid, so nothing was saved. | alert: a refusal with no issue on a shown row |

Section row summaries (O17.1).

| Key | English | Arguments |
|---|---|---|
| `deckOptions.summary.on` | On | |
| `deckOptions.summary.off` | Off | |
| `deckOptions.summary.some` | Some | |
| `deckOptions.summary.none` | None | |
| `deckOptions.summary.days` | withdrawn 2026-11-29 (follow-up, O17.1): not in the catalog, not shown, the key not reused | (was the Advanced row's summary; that row has none) |
| `deckOptions.summary.hasError` | Contains an error | VoiceOver value of a section row with an error |

Sub-pages (O17.6).

| Key | English | Shown |
|---|---|---|
| `deckOptions.global` | withdrawn 2026-11-29 (follow-up, O17.6): not in the catalog, not shown, the key not reused | (was secondary text after a global option's label; the All Decks group replaces it) |
| `deckOptions.option.loadBalancer` | Load balancer | the Load balancer toggle (K3 has no name for it) |
| `deckOptions.seconds.off` | Off | placeholder of an Auto Advance time of 0 |
| `deckOptions.ignoreDate` | Date | the ignore date's date picker |
| `deckOptions.ignoreCount` | `%1$@ of %3$@ cards included` / one: `%1$@ of %3$@ card included` | the count line; `%1$@` `included` and `%3$@` `total` (O2 item 7) in the locale's integer format with grouping; `%2$lld` `total`, which chooses the form and is not shown |
| `deckOptions.insertOrder.footer` | When you save a new insertion order, the new cards of every deck that uses this preset are sorted again. | New Cards, under Insertion order (R744) |
| `deckOptions.burying.footer` | Siblings are other cards made from the same note. A buried sibling returns the next day. | Burying's footer |

Issues of `sched/deck-options` O4 that the sub-pages add. `%@` is the issue's `token`.

| Key | English | Code |
|---|---|---|
| `deckOptions.issue.stepMalformed` | “%@” is not a step. Use a whole number with s, m, h or d, such as 10m. | `step_malformed` |
| `deckOptions.issue.stepZero` | “%@” is not a step: a step can’t be zero. | `step_zero` |
| `deckOptions.issue.stepNegative` | “%@” is not a step: a step can’t be negative. | `step_negative` |
| `deckOptions.issue.stepTooLong` | “%@” is too long for a step. | `step_too_long` |
| `deckOptions.issue.stepsOneDayOrMore` | A step of a day or more keeps the card in learning until a later day. | `steps_one_day_or_more` |
| `deckOptions.issue.maxIntervalShort` | A short maximum interval brings cards back more often than needed. | `max_interval_short`, warning |
| `deckOptions.issue.maxIntervalShort.strong` | A maximum interval this short brings cards back much more often than needed. | `max_interval_short`, strong_warning |
| `deckOptions.issue.invalidDate` | Choose a valid date. | `invalid_date` |
| `deckOptions.issue.dateInFuture` | Choose today or an earlier date. | `date_in_future` |
| `deckOptions.issue.invalidChoice` | Choose one of the listed options. | `invalid_choice` |

Help for the four new choice rows (O17.6): an intro, then one line per choice.

| Key | English |
|---|---|
| `deckOptions.help.insertOrder` | Sets the order that new cards get when they are added. |
| `deckOptions.help.insertOrder.sequential` | New cards keep the order in which they were added. |
| `deckOptions.help.insertOrder.random` | New cards are put in a random order. |
| `deckOptions.help.leechAction` | Sets what happens to a card once you have forgotten it as many times as the leech threshold. |
| `deckOptions.help.leechAction.suspend` | Tags the note as a leech and suspends the card, so it leaves your reviews. |
| `deckOptions.help.leechAction.tagOnly` | Tags the note as a leech and keeps the card in your reviews. |
| `deckOptions.help.questionAction` | Sets what happens when the time to show the question is up. |
| `deckOptions.help.questionAction.showAnswer` | Turns the card over to its answer. |
| `deckOptions.help.questionAction.showReminder` | Shows a reminder and waits for you. |
| `deckOptions.help.answerAction` | Sets what happens when the time to show the answer is up. |
| `deckOptions.help.answerAction.buryCard` | Buries the card until tomorrow and moves to the next card. |
| `deckOptions.help.answerAction.answerAgain` | Answers Again and moves to the next card. |
| `deckOptions.help.answerAction.answerGood` | Answers Good and moves to the next card. |
| `deckOptions.help.answerAction.answerHard` | Answers Hard and moves to the next card. |
| `deckOptions.help.answerAction.showReminder` | Shows a reminder and waits for you to answer. |

Added 2026-11-29 (follow-up, the owner's chat after he reviewed the merged page; O17.6): the Advanced page's descriptions, the unit after Maximum interval and the All Decks group. A description shows under its option's label, in the system's secondary subtitle style.

| Key | English | Shown |
|---|---|---|
| `deckOptions.description.maximumInterval` | The longest time Meguri sets between two reviews of a card. | under Maximum interval |
| `deckOptions.description.historicalRetention` | The share of cards you remembered in the past. Meguri uses it only where a card’s early reviews are missing or ignored. | under Historical retention |
| `deckOptions.description.ignoreRevlogsBefore` | Meguri ignores reviews from before this date when it works out how well you remember each card. | under Ignore cards reviewed before, above the count line and the issue lines |
| `deckOptions.description.newCardsIgnoreReviewLimit` | When off, new cards count toward Maximum Reviews per Day. | under New cards ignore review limit |
| `deckOptions.description.applyAllParentLimits` | When on, the limits of parent decks also apply when you study a subdeck. | under Limits start from top |
| `deckOptions.description.loadBalancer` | Spreads your reviews more evenly over the days. When you answer a card, Meguri picks a nearby day with fewer cards due. | under Load balancer |
| `deckOptions.unit.days` | `days` / one: `day` | secondary text after the Maximum interval field; `%lld` the field's draft value in whole days, which chooses the form and is not shown |
| `deckOptions.allDecks.header` | All Decks | header of the Advanced page's last group, which holds the three global options |
| `deckOptions.allDecks.footer` | These three apply to every deck, not only to decks that use this preset. | that group's footer |
| `deckOptions.allDecks.hint` | Applies to every deck. | VoiceOver hint of each of the three toggles in that group, so a user who reaches one out of reading order (the controls rotor, Tab) still hears that it is global |

Withdrawn 2026-11-29, not in the catalog and never reused: `deckOptions.v1.ownLimits`, `deckOptions.v1.ownRetention` (the "own value" footers; the scope captions replace them), `deckOptions.disclosure.advanced` (the disclosure's label, out of the catalog since 2026-11-27), `deckOptions.displayOrder.footer` (the Display Order footer, removed by the owner 2026-11-27), `deckOptions.disclosure.expanded` and `deckOptions.disclosure.collapsed` (the disclosure's state texts of 2026-11-27; the page has no disclosure), and, in the follow-up, `deckOptions.summary.days` (the Advanced row's summary; the row has none), `deckOptions.global` (the "Global" text after a global option's label; the All Decks group replaces it) and `deckOptions.option.global %@ %@` (the format key that joined an option's name and "Global").

- Test (K9's): U232's String Catalog test also compares the English of every K10 key, both plural forms included, with these tables, and checks that no withdrawn key is in the catalog.
