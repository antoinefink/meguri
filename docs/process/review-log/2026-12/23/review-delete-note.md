# Delete Note in the review

Started 2026-12-23 from `9e0a48ab6`. Follows `review/card-actions` A6, `sched/review-session` C13.1 and [N20.8](../../../../design/native-interface-contract.md). Session `s-20261223T170105Z-533671eb` (implementer). The [inherited integration findings](../../../verification-status.md) remain open.

## Change

The review's menus gain Delete Note, last in its own group: the touch More menu, the Mac toolbar menu and the Mac card's context menu. Note › Delete Note (⌘⌫) acts on the current card too. A note with one card is deleted at once; one with several asks first, with their number. Antoine approved this design, including when to ask, on 2026-12-23.

The deletion is one step of the review session. Undo Delete Note brings the note back with the deleted card first, on its question side.

## Review

Codex reviewed the change, read-only. Six findings, all fixed:

- A card added between the last count and the deletion went with the note unasked. The deletion now names the number of cards it stated and writes nothing when it changed; the review asks again.
- The session could delete a note that was no longer the current card's. It refuses now.
- On the Mac the question's alert took the key window, which paused the review and could drop the confirmed Delete. The alert now counts as part of the review, and a Delete chosen while paused runs on resume.
- Another writer's deletion of the same card could pass for the session's own. The session's is now marked inside its own write.
- A note already gone was announced as deleted.
- Back to Decks stayed enabled while the cards were counted.

Antigravity reviewed the diff. It repeated three of these and added:

- In Today's Study, Undo stayed disabled when the deletion came before the deck's first answer. Fixed for every step of the session.
- Dismissing one question could cancel the one that replaced it. Fixed: a dismissal names its question.
- An undo or redo that committed and then failed left the deletion's step out of date. Fixed.
- The session's own undo could be reported as a change made elsewhere. Fixed.
- The Mac's context menu does not show the item in red. Not changed: AppKit's menus have no destructive role; the specification now says so.
- A question asked again at once might not present while the first is still closing. Not changed: Browse asks again in the same way, and it needs another writer to change the note's cards while the question is open.

Codex's second pass read the fixes and found five more defects:

- The current card was still read before the deletion's own write. Both are now checked in that write.
- When the number of cards had changed and a refresh came at the same time, the new question never showed. It now comes first, and the refresh waits.
- A confirmed deletion could hold Back to Decks after the collection's media was lost. Fixed.
- Undo in Today's Study counted successful steps, so it missed an edit and a step whose commit ended in an error. It now goes by the session each step names.
- A redo of the deletion is marked as the session's own just before its write, so another writer's deletion of the same card in that moment is not reported. Not changed: the redo then fails and the review reads its cards again, which is all the report asks for.

Codex read the complete session record and classified it PUBLIC.

```
b6ef2ce20d36f0da819ef84c457be678d8f65a0dcd31024f43fce90b7ef65a31  docs/process/provenance/sessions/s-20261223T170105Z-533671eb.json
```

Codex's third pass had no findings.

CodeRabbit on the pull request: five comments.

- The iPhone suite named its fixtures in a form the job cannot find. Fixed.
- The bridge call registry's test lacked the new call. Fixed.
- Undo in Today's Study after a deletion that commits with an error. Already fixed after Codex's second pass.
- A note already deleted elsewhere shows no error. Kept, and A6 now says so: what was asked is done, and the next card shows.
- A note that went from two cards to one is deleted without a new question. Kept: a note with one card is never asked about (A6).

One iPhone run found Show Answer missing after a tap outside the question had closed it (20261223T180047Z-97354). The cause is not established: it did not come back in 15 dismissals in one review (20261223T180737Z-12825) and 12 more after fresh launches (20261223T181313Z-25562). One gap that could cause it is closed: a touch that starts while a question or form has the input is no longer judged as a tap on the card. The test now also checks that the answer stays hidden, and keeps a capture.

## Evidence

- Rust in Docker: 20261223T173411Z-58651 (266: deletion, undo, notes, bulk actions) and 20261223T175622Z-89643 (10, after the last change to the core). An earlier wider run of 798 had one failure, in a new test's setup, since fixed. Lint after the last change to the core's sources: pass.
- Swift packages: 20261223T183037Z-47759 (all 1,542 AppModel tests) and 20261223T175108Z-85719 (review, walk and Browse selections, 203). The bridge and registry tests pass (11).
- Mac UI tests in the VM: 20261223T175641Z-90021, 3 passed. They cover the menus, the question from ⌘⌫ and from the menu, Esc, Return, Delete and Undo.
- iPhone UI tests in the VM: 20261223T181729Z-32064, 4 passed; tap zones 20261223T182447Z-40453, 2 passed.
- Captures of the built app, light appearance: the Mac menu and alert, the iPhone menu and question. They match the approved design.
- Not run: the iPad and Duo, dark captures, the accessibility suites, and the full gate.
