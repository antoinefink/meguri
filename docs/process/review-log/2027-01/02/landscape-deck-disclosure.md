# Deck disclosure beside Today on iPhone

Started 2027-01-02 at `2cadca96a17833166bc944f102a08077485c3fff`. The user reported that the leading chevron did nothing beside a selected deck on a wide iPhone Duo. The deck name opens the page. The chevron should show or hide subdecks while the page, counts and Study action stay in place. See [N14.7 and N14.10](../../../../design/native-interface-contract.md#n147-touch-deck-rows) and [H2](../../../../../specs/decks/deck-list.md).

## Verification

The previous Home tests forced compact width. The wide preview checked selection with inert disclosure actions. The new test uses the generated local-review collection, taps by coordinate and scopes the child to the list containing Today because the detail also lists it.

- Docker fixture `fixtures/20270102T075410Z-63286`.
- Filtered implementation `cleanroom/20270102T075402Z-62617` and `cleanroom/20270102T075731Z-71055`.
- Antigravity independently reviewed the full session record and path and confirmed only public operational metadata. SHA-256 for `docs/process/provenance/sessions/s-20270102T075309Z-ca6cca80.json` is `56f56dbe7e7283948f43a22c31f43b0784f4cec54ddffc09dfce4dd0497b1b82`.

[Inherited integration findings](../../../verification-status.md) remain open. The unit awaits the batch gate.

## Results and review

- iPhone 18 Pro VM, landscape, regular width via runtime hook. Before — FAIL `ui-test/20270102T080719Z-81638`. After — PASS `ui-test/20270102T080856Z-84539`. The button label owns the target. The triangle only displays state.

On the Duo the simulator reported rotation, but its outer display stayed at 466 × 678 points (`ui-test/20270102T080435Z-75557`). The drive capture confirmed this. Its five steps ran, with the hierarchy audit flagging an unnamed button in the right toolbar on eight frames (`drive/20270102T080603Z-78491`, original app). No physical device or unfolded display was tested.

- Duo VM — PASS `ui-test/20270102T081042Z-87519`. HomeTests (two compact cases), HomeDeckRowHeightTests and HomeBesideTodayTests/testListSelectsTheRowBesideTheDetail.

Antigravity reviewed the Swift changes and called out the leading part of the target over the list inset. The regression exercises both sides and the center. Filtered test follow-ups used `cleanroom/20270102T081042Z-87824` and `cleanroom/20270102T081250Z-91723`.

The final review of the test covered the leading inset, restoration of the previous orientation and waiting for the fixture before switching width (`cleanroom/20270102T081413Z-92790`). Antigravity found no further defect. The expanded test passed (`ui-test/20270102T081514Z-93244`), including both edges. Temporary XCTest captures showed the selected parent with its child visible and hidden, though the landscape captures cropped the detail. The permanent test omits the capture code. It checks the detail by its deck identifier.

The commit hooks scan added lines and enforce provenance. [PR #413](https://github.com/antoinefink/meguri/pull/413) carries the hosted similarity check and final CI results.
