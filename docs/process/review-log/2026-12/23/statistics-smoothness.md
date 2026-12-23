# Smoother Statistics page

Started 2026-12-23 from `9e0a48ab652a071f492bff09d43a9ba6b1621501`. Follows `stats/statistics-page` S3.2, S8.3, S10 and S19 (R2076 to R2079, R1838) and R5. Session `s-20261223T155317Z-cf341312` (implementer). The [inherited integration findings](../../../verification-status.md) remain open.

## Change

- A refresh that reads the same values redraws nothing: a box's view draws its content without the request's state.
- Each section is built once and kept. The page opens on its first sections, or down to the saved one, and adds the others one at a time.
- New values reach the boxes in sight at once and the others one at a time, never while the page moves.
- Added and Started and Card Counts hold one chart each instead of `ViewThatFits` alternatives.
- Nothing is hovered while the page moves. A hover over a line or area chart redraws its rule and callout only. A switch writes its own box alone.
- The shared `NavigationScrollPosition` watches for "to the top" in a small view of its own.
- The page checks its boxes itself after a change, where it relied on its view to tell it.

The design is unchanged.

## Review

An independent Opus review of the full diff found nothing blocking. Fixed: the page was evaluated again for each saved scroll position; coming back to a section near the end in a big window; Card Counts staying highlighted after a scroll; a page kept while hidden; a pin moved twice when the bins shift (inherited). The open interval ends before the boxes out of sight are drawn: recorded in the code and the register. Its second pass, on the later fixes, found no defect and two unproven risks in the shared scroll position, now in the register.

Antigravity made three passes. Fixed: missing comparison of the box, a hover cleared by a scroll phase that does not move the page, a cancelled rest that could end a later scroll, a jump before its section is laid out, a stacked overview narrower than its pie, a pin carried from bins not ready, and a check that could run just before the view shows a change. It also warned that a return to a saved section would fail. That was dismissed at first and was right.

CodeRabbit: an older jump could win over a newer one (fixed); a jump is lost if the layout switches in the 34 ms it waits (not changed: the page then stays where it was); the `checkout` key of the session record (not changed: every record has it, and the finding was withdrawn).

Found by the checks:

- A return to a saved section landed at the top. The change caused it: a modifier outside the section's id hid it from the scroll view. The new Mac UI test passes on the starting commit (20261223T184047Z-59421), failed on the change (20261223T180635Z-9609) and passes with the fix (20261223T184302Z-62335). Scroll measurements made before the fix did not include saving the position and are not used below.
- On the iPad's first launch the page sometimes never reported its boxes as filled, though they all were and showed (20261223T174657Z-80767, 20261223T194502Z-99343). With a temporary probe, all 12 launches of six runs filled, and each had at least one change that the view had not told within 100 ms. The probe does not separate a change told late from one never told. Not seen on the starting commit, which has one run.

An independent reviewer read the complete session record and classified it PUBLIC.

```
589973fb961d8db9adc2916ac6450404e6c602cc13c54f8cd191677efa1e2084  docs/process/provenance/sessions/s-20261223T155317Z-cf341312.json
```

## Evidence

- Mac performance in the test VM, 150,000 cards. Before: 20261223T151955Z-37649. After: 20261223T191830Z-90034, 20261223T193349Z-93427, 20261223T193931Z-96336 and, on the final code, 20261223T203723Z-45460. Late frames while a refresh reads fell from 220 to 266 ms/s to none in 16 of 20 passes; settled, none in 19 of 20 (not measured before). The other five had one late frame, which fails the test. A period change within a year fell from 92 to 156 ms to 65 to 98 ms. Reopening and a change to or from All are about the same and over budget.
- iPad simulator performance. Before: 20261223T173445Z-60907, 281 to 526 ms/s in every pass. After: 20261223T190233Z-80454, and 20261223T201136Z-20039 to 20261223T202444Z-34882 with the probe, and 20261223T205055Z-51978 on the final code: 14 to 35 ms/s in the first pass; 57 of the 64 later passes are within 5 ms/s, the worst is 18.7. Both tests still fail on the first pass.
- Mac UI tests on the final code 20261223T203424Z-42876: 4 passed, 1 skipped, 1 failed. `testAClickPinsAndKeysAndClicksElsewhereMoveOrClearIt` is the inherited Right arrow failure in [app and accessibility](../../../verification/app.md).
- iPhone UI tests on the final code 20261223T204555Z-48744: 12 passed. One run on the starting commit and one on the change each failed a different test on a missing tab identifier, as registered.
- Captures looked at on the Mac (20261223T164152Z-8147), iPhone (20261223T170234Z-23721) and iPad (20261223T171231Z-33606), light and dark: no difference seen from the design. The iPhone run is recorded as failed for buttons without identifiers. No capture shows a selected bar.
- Swift packages on the merged code: 20261223T202721Z-37922 (app model 1,542, Statistics 196) and 20261223T203348Z-40802 (Statistics 196, final code).
- The captures were taken before the last fixes, which change no layout.
- Not run: Duo, the accessibility suites, a real device and the full gate. The app uses about 45 to 110 MB more while the page is open.
