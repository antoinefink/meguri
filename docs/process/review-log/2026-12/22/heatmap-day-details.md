# Heatmap day details

Started 2026-12-22 from `6978a529a3d312970d2a00a589d8d2111c20c2e9`. Follows [N14.11](../../../../design/native-interface-contract.md), `stats/activity-heatmap` AH10, `stats/statistics-page` S7.5 and S8.4, and `browser/workspace` V15. The [inherited integration findings](../../../verification-status.md) remain open.

## Change

A heatmap day shows its date, its number of reviews and how they split into New, Learning and Review: on hover on the Mac, on a tap or a sideways slide on iPhone and iPad, on Today, the deck list, deck pages and Statistics' Activity. Antoine chose option B of a page of options, then asked for its Show in Browse button to go; the button, its shortcuts, the hand-off to Browse and the core read behind it are removed.

New is the card's first review over its whole history, as the Started chart counts it. The Statistics review-log columns now keep a deleted card's rows together, so both screens give the same split; their version changed, so they are rebuilt once.

## Review

Antigravity reviewed the specification and asked for changes, all made: the encoding table, deleted cards in the Statistics columns, one reading of odd `type` values, the callout's place in Statistics, pin and key rules, and the spoken form.

- Core: a day count failed on a collection without the review log's card index, and three cases had no test. Fixed.
- Interface: 13 findings (the right-to-left outline, slides against scrolling and system swipes, wrapping at large text, Escape and outside taps, focus, Today's spoken form, and others). All fixed. Decision: a sideways slide on the grid wins over the content's back swipe; a swipe from the screen's edge wins over the grid.
- The changes after those reviews: two findings, both fixed. Lookups went on after the log had been read to its start, and the removal had dropped the only test of the default history read. The backward read also had its own review: no findings.

- CodeRabbit on the pull request: five comments, all addressed. A pinned callout let clicks through to the page under it, since the button's removal; it now takes them and stays. Without the card index the year read scanned the log for each card left; it now walks the log once. Two texts still named the button or the heatmap's day; corrected. Antigravity then noted that a scroll starting on a pinned callout does not move the page; accepted, as a system popover does the same.

- The iPhone captures of `56bb52dac` showed the callout in the page's corner: the hosted-review fix had put frame tracking between the alignment guides and their frame. Fixed, with a hosted layout test that fails on the old order (both directions) and passes now. The page's identifier also reached the callout's texts on iOS; it now sits on the scrollable content only. Antigravity on that fix: Today beside the deck list repeated the identifier, pending pages lost it, and the layout test ignored the horizontal place; all three fixed.

The captures showed three more faults, fixed: the callout passed the grid's edge, it repeated the page's identifier, and Home's month labels were drawn over each other in right-to-left layouts (older than this change).

Antigravity read each complete session record and confirmed public operational metadata only.

```
57a6b892d7412b7bbba329a9d202e925b9fa7372111552d6117893553389c133  docs/process/provenance/sessions/s-20261222T110353Z-59485097.json
fe3a39a1a56ad7d4f39780fd5f28898068c2578d5bbcbf44624d2cec907f9c8c  docs/process/provenance/sessions/s-20261222T110354Z-9a32cfc6.json
96be532515aaebf2f61c0fa100ac6eaf1fa129005c55d03930d76cd13afec16f  docs/process/provenance/sessions/s-20261222T112255Z-5bc17b37.json
9cf6c3f007dc6c5b651d2626ac6604636b01deb2d062e1a752f93c494631c7ff  docs/process/provenance/sessions/s-20261222T120240Z-f8a305ed.json
49531f835fe07b098ce0e348718927f368eed08a6a8ac20c396daa2b2b1c17bc  docs/process/provenance/sessions/s-20261222T121706Z-3f4e2d1d.json
a4bc9233c26e6eaaab813eb67319a93a533e7d1b1a287f29034dc145740d4a15  docs/process/provenance/sessions/s-20261222T122831Z-b0cd85a4.json
4cb669109355a995eb1a5711debd97f1297784161d01461918c3f38c4bff5782  docs/process/provenance/sessions/s-20261222T124234Z-5284de1f.json
698714035bef1b46ff4966768c6ecf3a914e188a8b6ebfc163f78211c7ac06a2  docs/process/provenance/sessions/s-20261222T125143Z-abac844c.json
23e7789973808edebedc2e0e54ae099b33c735112eaaf3eb0fe607e983dc3397  docs/process/provenance/sessions/s-20261222T125832Z-fad84b3e.json
7c3e29539a85172f4e2b4c9a30213662fb23f3470509938cba4c378fcba26751  docs/process/provenance/sessions/s-20261222T131832Z-5e31aaa9.json
38d118d51bd60b6aca1f70211b2fccdbae63b906c75ec04167c6b64909f822b0  docs/process/provenance/sessions/s-20261222T134309Z-843c132b.json
8a6256e45a678d483fc8efc67273e860f98cf9d0c0552b5e6856e5b9e5f47834  docs/process/provenance/sessions/s-20261222T140903Z-ea26867d.json
a5c468b58301263a6494dfe52caac628fd766e509b12f25e9d7800cf1cfe506f  docs/process/provenance/sessions/s-20261222T142702Z-f56cb917.json
2fbb66a4b6a82625b1743ee6806c989afbece88cb418a665031a8ef89ae043f0  docs/process/provenance/sessions/s-20261222T150043Z-3119bc9d.json
863c2161f592fb206e305f4fc25723b884687559d3c436beceee63e059b7ff2e  docs/process/provenance/sessions/s-20261222T153247Z-52e0c269.json
bb51e01974e8afb1b395a56d56eca02be00ba00c1c309417f766fa9204050b41  docs/process/provenance/sessions/s-20261222T155219Z-4f8305d4.json
```

## Evidence

- Filtered runs `20261222T110426Z-75523` (core), `20261222T110426Z-75560` (interface), `20261222T112259Z-94834` and `20261222T121710Z-63670` (core fixes), `20261222T120302Z-50240` and `20261222T122834Z-80636` (interface fixes), `20261222T124258Z-4900` (button removal), `20261222T125151Z-13911`, `20261222T125833Z-20706`, `20261222T132056Z-56634` (faster count) and `20261222T134311Z-9875` (hosted review), `20261222T140904Z-70142` (callout place), `20261222T142706Z-38022` (identifiers) produced the code. The orchestrator added the imports the colour type's move needed and an actor-isolation fix, reworded names and comments the privacy hook refused, put three files back as they were, and resolved one merge conflict in `AppNavigation.swift` by keeping both sides.
- Speed: hosted CI failed the million-review test at 307 ms cold against its 300 ms limit, which is unchanged. One lookup per card for its older reviews took most of that. The year read now walks back through the log while that is cheaper and looks up only the cards left: 207 to 90 ms cold and 176 to 61 ms warm on this Mac.
- An unrelated intermittent failure had its cause here: `BrowseFilterPickerTests` opened a real collection beside the serialized `ReviewCollectionStartupTests`; the test moved into that suite.
- `quitBudgetCancelsTheHeldOperationAndStillWaitsForItsTerminalResult` and `delayedBackupPreparationCannotRepublishPredecessorAfterReplacement` failed in a full run on a loaded Mac and passed alone. The first times a real two-second budget; its fix is a separate change.

## Follow-up: the keys on the Mac (PR #391)

The agent driver typed arrow keys as text, so no capture had shown that they did nothing with the system's keyboard navigation off, its default. The driver now sends key presses. Four causes, found one behind the other on the built app:

- A view inside a Mac list never got the keyboard. On Home the page now handles the keys while a day is pinned, and a click that pins gives the page the keyboard. A first version gave the grid itself the focus; review showed it could cost a click and leave Home's keys dead, and it drew a ring around Statistics' grid. It was replaced.
- The sidebar's Return shortcut is an event monitor that runs before SwiftUI, and started Study behind a pinned day (Antigravity). It now stands aside.
- Home's own Return handler also ran before the pinned day's. Only the live test `testHeatmapClickOwnsDayKeysAndEscapeReturnsHomeKeys` showed it: click, Left, Down, Return, another click, Esc, then Return starts Study.
- Statistics withdrew its focus request before the focus arrived, so Down changed the sidebar's selection. The request now stands until the focus arrives.

Antigravity's last review had two findings on Statistics, both declined. It said Esc would reopen the hovered day under a still pointer: the capture after Esc, with the pointer on the grid, shows the grid closed. It said a refused focus request could cost the next click: the captures show the focus arriving, and letting the day go clears the request.

CodeRabbit asked on #385 whether a tap on a bar on iPhone could unpin itself. On the simulator a tap on a bar keeps its pin; a tap outside every chart lets go, as S8.3 now says.

Runs `20261222T150049Z-45871` (replaced), `20261222T153248Z-27725` and the run of session `s-20261222T155219Z-4f8305d4` produced the code; the orchestrator added Home's one-line Return guard.
