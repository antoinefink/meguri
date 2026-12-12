# Keep By Deck card rows in periods without reviews

This unit starts at `449f02feadd4bc1c30e2ef0b966fd7313a40de6a`.
[By Deck rows and values](../../../../../specs/stats/history-reads.md#h10-by-deck)
keep current card counts independent of the selected review window.
[The Statistics page](../../../../../specs/stats/statistics-page.md#s715-by-deck-lead)
uses the largest share of recorded time for the headline.

The presenter treated any zero-review period as an empty table, even when
Core returned rows with cards. The table now appears whenever it has rows.
If the total recorded time is zero, the headline uses the existing empty
value. The rows still show their review counts and zero time shares.

## Verification

The test-only presenter control `swift-test/20261201T053224Z-50442` ran
against the old presenter. The one-month case got an empty phase
and no table. The three-month case had counted reviews but no study time
and gave Words a 0.0% headline. The six-month case kept the 75% and 25%
shares. The empty-table and missing-window checks also passed.

The Mac regression uses the existing synthetic Debug Statistics route.
It checks the accessibility rows for Languages, Science and Music, with
their current card counts and zero reviews, and the By Deck table label.
The test-only Mac VM control `ui-test/20261201T053329Z-52387` ran one
case on the old presenter. It timed out waiting for the Languages row.
The pull request records checks on the exact fixed commit.
