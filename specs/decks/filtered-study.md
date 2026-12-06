# Filtered decks and Custom Study

Spec: decks/filtered-study
Requirements: R53, R54, R436, R612, R628, R706, R707, R1459, R1483
Anki: 26.09.3
Scenarios: conformance/scenarios/decks/delete/, conformance/scenarios/sched/queue/gather/

The feature request of 2026-11-26 supersedes the first release's filtered-study exclusions. This contract governs a filtered deck selected directly. A normal review and Today's walk continue to exclude cards temporarily held elsewhere.

## F1. Definition

A filtered deck owns a search definition. Its members are existing collection cards on temporary assignment. Editing, syncing or opening a collection preserves the deck identity, its protobuf fields including unknown data, and the cards' home identities. Use the normal deck tree's name and parent validation. A filtered deck cannot be a parent. A name collision must never turn a normal deck into a filtered deck.

The editor accepts a name, a search in the Browse grammar, a card limit and order, and an optional second independent search with its own limit and order. The first term defaults to 100 random cards. Opening from a normal deck pre-fills a literal deck search for that deck and its descendants with `is:due`. The second term starts disabled, with a suggested limit of 20 in due order and `is:new` in the same scope. Opening from Browse uses the active card search. An empty search matches any eligible card. Rescheduling defaults on. When off, the editor exposes the three F4 delays. The representation and order codes are in `model/protobuf-records#P6.5.3` and P6.5.4. Opening or cancelling the form makes no collection changes.

## F2. Build, rebuild, empty and delete

Create-and-build and edit-and-build validate every enabled term and perform one undoable collection operation. Rebuild first releases the target's current members, so a card that still matches can be gathered again. Run each term in order, taking at most its limit of eligible matches after sorting. Exclude suspended and buried cards and every card already in a filtered deck, including cards taken by the first term. Learning and relearning cards are eligible. Ignore normal study limits when gathering. Treat the user's whole expression as one grouped operand when intersecting eligibility. A second term with a syntax error rolls back the whole operation.

| Order code | Selection order before applying the limit |
|---|---|
| 0 | Oldest last review first, with cards lacking a review log first |
| 1 | A new random order for each build |
| 2, 3 | Interval ascending, descending |
| 4 | Most lapses first |
| 5, 7 | Oldest and newest note first respectively, then ascending card ordinal within each note |
| 6 | Due time ascending, then card ordinal. Compare a day due as today's current time plus the difference in days times 86,400. Intraday timestamps above 1,000,000,000 already use seconds. |
| 8, 9 | FSRS retrievability ascending, descending respectively, as in `sched/orders#O4` |
| 10 | Relative overdueness as in `sched/orders#O4` |

Use the signed tie-break hash of card id and modification seconds defined in `sched/orders#O1`. Assign gathered cards their filtered deck id, with their home deck and prior due saved in `odid` and `odue`. Positive dues become successive build positions beginning at −100,000, across both terms. Nonpositive dues retain their values. In rescheduling mode preserve the queue. In preview mode initially use review queue 2. Card type, scheduling history and note identity survive the move. Stamp changed rows for sync.

Create or edit with no matches reports that no eligible cards matched and preserves the previous definition and members, unless the person explicitly allows an empty result. A standalone Rebuild may successfully leave a deck empty. Empty returns its cards per `decks/decks#D9` and keeps the saved definition. Delete removes the deck and returns the cards by the same rule. Each command is one undoable operation. Neither creates or deletes a note or a study card. Collection reload and sync must preserve a partially completed deck.

## F3. Study with rescheduling

Study the selected filtered deck by its stored membership. Imported and locally built decks use the same queue. Within each queue, the build positions give the due order. Use the filtered deck’s default mix for both new and interday learning cards. Keep intraday priority and learn-ahead rules. Among eligible intraday cards those with previous attempts precede those without, then due order applies. New cards, including siblings, keep their study queue's gather order (`sched/orders#O2` order 0 and O3 order 1). The queue reads the stored due positions after the build. For example, a new card with home position zero keeps zero. If its sibling matched later and received −99,999, that sibling precedes it in the study queue. No additional per-note or per-search ordering is applied.

For scheduling, read the card type, home preset, memory state and home deck's desired retention. Read the original due when it is nonzero, otherwise read the current due. For an early review, the due day in `sched/fsrs-transitions#T3` is the effective due, even when it exceeds today. T2 supplies the elapsed days since the last review to FSRS. The build position is an ordering value. It cannot replace the home due in this calculation (R702).

Apply the selected normal transition. When the result is review, return the card to its home deck, clear both original fields and save the newly computed schedule. When the result is learning or relearning, retain temporary membership and save the next due in both due fields, so Empty will retain that progress. Normal answer effects apply, including review history, sibling handling, undo and the counters for the deck in which the answer was given (`sched/presets#D4`). An early review writes review-log type 3 with its scheduling factor. A review on time or late writes type 1. Learning and relearning use their own normal log types.

Two examples distinguish build order from presentation and home due from temporary due.

- The first search takes new cards N1, N2. The second takes intraday learning card L1 and review card R1, in that order. Each card has a different note and a positive home due. Assume no other cards, sibling burying off and limits sufficient for all four. Their new positions are −100000, −99999, −99998 and −99997 respectively. The initial rescheduling queue presents L1, N1, R1, N2. In preview the initial order is N1, N2, L1, R1 because all four enter queue 2.
- On day 100, a review card with interval 10 and home due 105 has elapsed 5 days in its current review state, even at build position −100000. With the home preset's maximum interval set to one day, Good returns it home with interval 1, due 101, and both original fields cleared. Its log has type 3, previous interval 10, new interval 1 and a positive scheduling factor. A control with home due 100 has elapsed 10 days and writes type 1 after Good. The home FSRS passing-interval rules apply in both cases.

## F4. Preview without rescheduling

Again, Hard and Good use the deck's configured delays in seconds. New definitions default to 60, 600 and 0 respectively. Easy always finishes. A zero delay finishes the card for any answer. A positive delay leaves the original fields in place and uses preview-repeat queue 4 with an intraday due based on the scheduler's ordinary fuzzed learning timestamp. Queue 4 follows the intraday cutoff and learn-ahead rules after a reopen as well. A finishing answer returns the card home under D9. All four answers write a type-3 review log with factor zero. Preserve the card's interval, ease, learning steps, repetition and lapse counts, FSRS memory and last-review timestamp. Undo restores the assignment, queue and review log.

A home review due on collection day zero has a genuine zero in the saved due field. F2 preserves the initial zero position. After a timed preview repeat, however, the current due holds a timestamp. The pinned reference treats the saved zero as absent and leaves the timestamp as a review day when it returns home. Meguri's narrow schedule-preservation rule is to restore day zero when all of these hold: a preview deck, valid home membership, review type, preview-repeat queue 4 and saved due zero. This case is observable from the existing fields on reopen or sync. Apply it equally to a finishing preview answer, Empty, Rebuild's release and Delete. All other combinations keep D9's existing restoration rule. Verify both that original day zero survives Again → reopen → Easy (and Again → Empty or Delete), and that a nonzero saved day is restored verbatim. No auxiliary storage field is needed.

For example, preview a review card from deck A with interval 21 and due day 103. After Again it remains in the filtered deck with saved home A and saved day 103. After Easy, it belongs to A in the review queue with due day 103 and interval 21. Empty between the two answers has the same scheduling result, with only the first review-log entry.

## F5. Custom Study

Start from a normal deck. Scope every search to the selected deck and descendants using a literal deck-name operand. Preserve actual names containing quotes, wildcards, separators or search operators. A successful saved study deck becomes the selected deck. Reuse the dedicated filtered deck named “Custom Study Session”. If a normal deck has that name, explain the conflict and leave it untouched. If an existing custom session would have no matches, preserve its previous definition and cards.

| Choice | Effect |
|---|---|
| Adjust today's new limit | Subtract the signed delta from today's new studied counter. |
| Adjust today's review limit | Subtract the signed delta from today's review studied counter. |
| Forgotten cards | Preview in random order. Select the cards with an Again answer in the last N days (`rated:N:1`). |
| Review ahead | Study cards due by day today + N (`prop:due<=N`) in due order with rescheduling. |
| Preview recent new cards | Both `is:new` and `added:N`, oldest note first, preview. |
| Study by state or tags | Select a card limit and one of four modes below. Include any selected inclusion tag and exclude every selected exclusion tag, using literal tag operands and the normal hierarchical tag search. With no inclusions all otherwise eligible cards qualify. |

For the first two choices the input accepts every integer from −99,999 through 99,999, including zero. Reset stale daily counters to today before applying the delta. Apply the same delta to existing parents only when `applyAllParentLimits` is enabled. Never change child counters or the shared preset. Keep the positive delta as the selected deck's next suggested extension (`extend_new` or `extend_review`). Negative deltas reduce today's allowance. Display available uncapped new or review cards for the deck and its children. Keep the current deck selected and refresh its counts. Rollover expires the adjustment normally.

Example with a daily new limit of 10, sufficient cards and no other limiting deck or review limit:

| Adjustment | New studied | New remaining | Suggested next increase |
|---|---:|---:|---:|
| Initial state | 8 | 2 | — |
| +5 | 3 | 7 | 5 |
| −2 after that increase | 5 | 5 | 5 |
| +5 on the following day before any study | −5 | 15 | 5 |

For day-based searches use a ceiling of 99,999 cards, with N initially 1. The forgotten-days range is 1–30. For state/tag study the initial limit is 100. New cards use `is:new` in oldest-note order with rescheduling. Due cards use `is:due` in due order with rescheduling. Previously introduced cards use `-is:new` in random order with rescheduling. All cards use random order and preview. On successful state/tag study save that source deck's included and excluded tag lists in its auxiliary config (`customStudyIncludeTags`, `customStudyExcludeTags`). A failed or cancelled operation leaves the saved choices untouched.

## F5.1 Active settings on the source deck (Meguri)

Authority: the plan dated 2026-12-06, requirement R4 and decision KTD3.
This is Meguri-owned editing state. Legacy collections need no migration.

Below a normal deck's study summary, show recorded changes to daily new and review limits
and its active Custom Study Session, each with Edit and Clear.
A saved positive extension is a suggestion, never evidence of an active adjustment.
Opening the ordinary Custom Study form keeps F5's signed additive input.
Editing a daily limit replaces this source's recorded change. Zero clears it.
Keep recorded answers, review logs, other sources' changes, shared presets and child counters.

Store receipts in the affected deck rows alongside their counters, in the
Meguri-owned `_meguriCustomStudy` member of `DeckCommon.other` (a JSON string
containing the receipt data). Keep other members and unknown protobuf fields.
Every daily receipt identifies the source deck, counter, collection day, signed
contribution, an operation token and the exact affected deck IDs. Keep the same
receipt on each affected row. Never authorize subtraction using an independently
synced config record. Before replacing or clearing, validate all copies and
their counter days within the write transaction, then add back only those
recorded contributions. Missing, replaced or inconsistent rows refuse the
change without writing. Reviews may advance the counters without invalidating
receipts. Clearing uses the original parent IDs even after reparenting or a
change to `applyAllParentLimits`; a replacement applies its new value using the
current parent rule. A zero source total can still carry a parent contribution
and can still be cleared. Receipts end at rollover and may be removed
on a later write. An old day's editor refuses to change today's counters.

Bind every native form or clear command to the state and collection generation
it read. Revalidate on the writer, including the shared session identity and
stored definition. A stale UI cannot replace a newer adjustment or take over a
new shared session. Whole-row sync and restore carry counters and their receipts
together; a split source/parent replacement that loses a receipt cannot authorize
undoing the older contribution. Never infer receipts from legacy counters,
extension suggestions or an unmarked legacy filtered deck. New changes track
only their own contributions and leave historical counts intact.

A successful generated session stores its source, request, operation token and
exact kind/definition in the shared session deck's receipt data. Show it only
on its recorded source while the named shared filtered deck still has that
identity and definition and contains cards. Editing reuses the Custom Study
form with its saved request. Check the expected shared session on the writer
before releasing or rebuilding it. Move source ownership only after a successful
build; no matches preserves the previous source, definition and cards. Clear
returns members with F2's existing release operation and removes the active
session receipt, retaining the empty filtered deck. Each edit or clear is one
normal undoable operation; undo/redo restore receipts with counters, definition,
selection and card assignment. A backup restore retains those receipts, while
old native generation handles remain invalid.

## F6. Native entry points and verification

Create Filtered Deck is available from the Add menu and the Mac Deck menu (on a normal deck page prefilled with that deck's due search) and from Browse with the current search. It makes another deck, so a deck's own menu does not list it. A filtered deck opens its own deck page from the list, sidebar and search. Study is the primary action when cards are available. Empty, Rebuild and Edit Filtered Deck operate on the selected filtered deck. Retain Browse Cards, Statistics, Rename and Delete. Deck Options for a normal deck still edits its preset. The filtered deck's settings edit the search definition. The empty filtered deck offers Rebuild.

A normal deck offers Custom Study in its deck menu and the Mac Deck menu. Its recorded active settings appear below the study summary per F5.1. Its page shows Study alone when cards are waiting. With no cards waiting, the page shows Add Note if its read reports `empty` (`decks/deck-list#H5.4`), using the saved result while the page is kept. Otherwise, with no cards waiting, the page shows Custom Study in Study's place. This includes a deck whose page has yet to read `empty` or whose daily limit is exhausted. The owner removed Custom Study from the review summary on 2026-11-28 (N16.5). The labels are "Custom Study" and "Create Filtered Deck", without an ellipsis (owner, 2026-11-27).

Use native controls and sheet conventions on each platform. Keep invalid input and failed builds visible in their originating forms, prevent duplicate submission, retain the draft on failure, and publish a successful result only into its still-current collection and route. A preview setting states that the home schedule will be preserved. Show only controls relevant to the selected custom study option.

Verify using synthetic cards in two normal decks and a filtered deck. Exercise overlapping terms and a suspended match, rebuild after a card changes, Empty and Undo, an early scheduled review, a preview repeat followed by a return home, a daily extension across rollover, and tag selection containing search punctuation. At the finished review, assert Custom Study is absent and capture that native screen. Choose Done, verify return to the same normal deck, then use its finished deck page's Custom Study to build a custom session, study an actual card and inspect its home schedule. Capture the native editor and Custom Study form from this fixture.
