# Rendered card comparisons

Started 2026-12-21 at `0fa7399d603155ed39722afc792dfaa599c1d8a0`. This extends [whole-deck reads](../../../../plans/2026-12-20-1950-feat-mcp-deck-audits-plan.md) in the native server. The [inherited full gate failures](../../../verification-status.md) remain separate. Only synthetic collections were used.

## Behavior

The existing `audit_cards` tool can compare the front, back and answer without the front echo. It tests length in normalized Unicode scalar values. All supplied filters must match. Presets remain optional, with the original answer check as the default in the absence of rendered filters or checks. One generated 2,240-card template matched all 2,240 complete answers in one call. The same comparison against backs containing the repeated question matched zero cards.

## Evidence

- Cleanroom `20261221T065426Z-27246` produced the feature. MG `20261221T070021Z-27851` passed 836 MCP tests including schema discovery, read-only dispatch, invalid argument rejection before admission, default selection, empty operands and changed cursor filters. Lint `20261221T070056Z-28298` passed.
- Antigravity found no blockers. Cleanroom `20261221T070322Z-29950` addressed its suggestions to clarify media-only cards and parse operators once. The empty-side checks recognize media content. Text length excludes it.
- Initial privacy scan `20261221T070140Z-28685` flagged the bulk reader. Antigravity had independently classified the full file as public. MG `20261221T070221Z-29122` passed after exact digest admission. The matcher did not change.
- Final MG run `20261221T070505Z-30392` passed 837 MCP tests. Lint `20261221T070520Z-30769` and privacy `20261221T070545Z-31122` passed. The hosted checks include similarity.
- The second Antigravity review found no blockers. The media case confirms zero text length with a blank answer. The separate empty-operand matrix isolates each side with a nonempty opposite operand for every operator and polarity.

## Privacy review

Antigravity classified the complete files below as PUBLIC and verified the digest updates. The two superseded digests from `48e1a8514` precede the final set.

```
a5ebdc52ac1db8b94a21dcc618f366c5037e447529b8eccccdc200237cf52e11  server/src/collection/mcp/inspect/bulk.rs
1e63de2d93c2ab55cbaa40c7feddd2c60eb1ed166734a2f4263af092a4a3148f  server/src/collection/mcp/inspect/bulk/tests.rs

c05d5d447372a82aad6c8e824f19394bc5714ec8c1d9321b251b26ffa2c49e11  server/src/collection/mcp/inspect/bulk.rs
67b76fe52e46771b76555d9accd1c8e3c73ddf3376a6acd8e934dc181c8990d7  server/src/collection/mcp/inspect/bulk/tests.rs
4bc0f6f3d8beab6cffae2870f92e1d493c47854bd13fe564f4178e6b2f253118  server/src/collection/mcp/read_registry.rs
8cf3559b9c210148186d533b41ec6ba2e0249dd0e93605c865963c726b89285a  server/src/collection/mcp/tests/read_group.rs
e9198b565be68876a768b9907abc8b5743778646c684380939edca44a4495f5a  server/README.md
46c9b9d175957e7512c6d79f33c9d84dfb7e6c2478651e7f9d52b641dc746b7c  docs/process/provenance/sessions/s-20261221T065355Z-37d8404e.json
1cd44449c8e3ab6a3d7d69471c9062b3fbc20dddfcdc996a1aee5cc17bcdd139  docs/process/provenance/sessions/s-20261221T070307Z-2ea2bca7.json
```
