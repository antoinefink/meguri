# Long-term and short-term knowledge

Started 2026-12-23 from `b86e8ca84c429822cb4eb78ce29c6d81c23858e6`. Follows `stats/history-reads` H3 and H14, `stats/graphs-common` G6, `stats/statistics-page` S7.1 and [N25.4](../../../../design/native-interface-contract.md). Session `s-20261223T113112Z-b8fc3427` (implementer). The [inherited integration findings](../../../verification-status.md) remain open.

## Change

Knowledge Over Time fills Known from a zero axis in two soft greens: Long-term, the cards with a stability of 91 days or more at each sample, under Short-term, the rest. The Known line, the likely forgotten band and the Studied line stay above them. Antoine chose this from HTML mockups.

The kept history gains the long-term sum per deck and day. Its version moves from 2 to 3, so it is rebuilt once when Statistics next needs it. The page's results kept on the device move from format 2 to 3.

## Review

Codex reviewed the whole change, read-only. It found nothing wrong in the incremental sums, the threshold, the version changes, the encoding order, the gaps or the colours. Three findings, all fixed:

- The Audio Graph rounded Short-term on its own, so it could differ from the callout by one. The callout, Copy Values and the Audio Graph now share one written value; the fixture was changed to one where the two roundings differ.
- The gallery's sample lacked the callout order and the likely forgotten line.
- The deck test compared the long-term part over the whole history. It now compares every day.

Its second pass confirmed the three fixes and found that the new Audio Graph test did not compile. Fixed.

Found while implementing: results kept on the device by an older version had no long-term part. The format number now excludes them, with the existing format test moved to it.

Antigravity reviewed the diff and found no defects. Its first three runs gave no answer (two could not read files, one timed out).

CodeRabbit on the pull request: two comments.

- The Audio Graph wrote Short-term as a whole card and the other parts unrounded. Fixed: all are whole cards.
- "It should last three months or more" could be read as three months from today. Not changed: it is the wording Antoine approved, and the Estimated marker's help gives the exact meaning.

Codex read the complete session record and classified it PUBLIC.

```
b925aba52b1b73b4b33a0c031a2ad619efc358201ab1797b56f9473b34bde295  docs/process/provenance/sessions/s-20261223T113112Z-b8fc3427.json
```

## Evidence

- Rust in Docker: 20261223T113307Z-79179 (151 history tests), 20261223T114010Z-84193 (27) and 20261223T114650Z-94332 (16, after the test change). Lint 20261223T114111Z-85136.
- Swift packages: 20261223T114852Z-96341 (bridge, 11), 20261223T115007Z-1858 (Statistics 187, design system 27) and 20261223T120459Z-16521 (Statistics 187, final code). UI lint 20261223T114111Z-85139.
- Captures of the built app in the VM: Mac 20261223T114535Z-91569 and iPhone 20261223T115201Z-5082, for one month with the callout, one year light and dark, All, and more contrast. They match the approved design. Both runs are recorded as failed: their last step waited for the page on the chart gallery's route, which has none.
- iPhone UI tests 20261223T120041Z-13536: 12 passed.
- Mac UI tests 20261223T115706Z-10479: 4 passed, 1 skipped, 1 failed. `testAClickPinsAndKeysAndClicksElsewhereMoveOrClearIt` fails alone too (20261223T120459Z-16519), and in the same way on the starting commit (20261223T120606Z-20964). Inherited; registered in [app and accessibility](../../../verification/app.md).
- Not run: the iPad and Duo captures, the accessibility suites, Differentiate Without Colour in the built app, the benches, and the full gate.
