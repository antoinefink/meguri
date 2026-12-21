# Bulk card edits and large-library recovery

Started 2026-12-21 from `2494347d79d0b30bdb2706e98fb9e159f0972b88`. This native server change covers M8, M11–M13 and M16 of the [collection MCP contract](../../../../../specs/servers/meguri-collection-mcp.md). The [verification register](../../../verification-status.md) tracks inherited application failures outside this server change.

## Diagnosis and decisions

Two internal management failures followed a read validation error. Production records omit tool inputs and do not establish which targets failed. Aggregate storage counts showed that the media exceeded both the inline count and byte limits by a wide margin. An isolated synthetic deletion with a large manifest failed at preview. Matching timestamp-based note and card IDs succeeded in a small library, including both grave types and restart.

Keep one compact result choice on the action. The frozen plan carries it through apply and identical retries without changing commit arguments. New explicit batches above 100 cards use summaries automatically. Named and numeric template predicates apply to native reads and one-time selections. Saved filtered decks retain their existing contract.

Large recovery points keep a verified manifest and pin immutable local media. The first such point upgrades only its account safety store to v2. Maintenance and startup defer indexed blob reclamation for that account while pins exist or cannot be checked. Clean up expired points with their pins. Never run old cleanup code against a v2 store. The [operator guide](../../../../../server/README.md) records limits, retention and downgrade restrictions.

## Independent review and verification

- MG cleanroom runs `183549Z-24923`, `183614Z-25411`, `183838Z-26208`, `183911Z-26589`, `183912Z-26868`, `184041Z-28339` and `184138Z-29072` supplied the initial changes. Antigravity independently diagnosed the failed capture, reviewed safety design and flagged expiry, offline recovery, cleanup and old-image risks.
- The first integrated run passed 420 of 422 cases. Isolated runs confirmed the escaped-field offset and large-manifest failure. Cleanrooms `184802Z-33795` and `184802Z-33925` corrected the offset, replaced a reported tag with generated data, integrated reference storage and exercised migration, idle expiry, crash recovery, corruption and garbage collection.
- Antigravity found discarded readbacks, repeated update stamps and inconsistent negation on cardless notes. Cleanrooms `185136Z-36644` and `185401Z-37763` kept a single update stamp for state selections, extended the existing work budget to repositioning and preserved SQL null semantics.
- MG run `184950Z-35217` passed 11 template and table checks. Worker Rust run `185023Z-35682` passed 344 with one ignored. Worker integration `185202Z-37066` passed 107. Native lint `185535Z-39492` passed.
- Native run `185444Z-38230` exposed two fixture errors. Their isolated reproductions showed a backup file created with incorrect permissions and an unsupported custom card key. Cleanroom `185810Z-41819` corrected the generated inputs. All three checks passed in `185918Z-42400`, including 36,500 tombstones and one live blob through preview, apply and retry. A concurrent build replaced test executables during the first broad run. Its 544 launch errors require a standalone rerun.
- CodeRabbit found a window for media or publication drift before reserved capture. Cleanroom `190038Z-43379` preserved `conflict` there and kept storage errors private. Standalone MG run `190215Z-43891` passed all 1,377 native tests, including both new conflict and storage cases.
- Antigravity checked the default temporary budget against the generated sizing model. The two-gibibyte default covers a 32 MiB collection, 13 MiB manifest and verification of referenced media. The initial sizing counted both media representations against rollback capacity. The revised budget keeps the earlier 254 MiB ordinary allowance and gives capture three minutes to verify local media. Before-commit backup failures remain distinct from uncertain apply outcomes.
- Run `190740Z-45985` passed all 63 selected cases after the capacity adjustment. A generated 32 MiB collection and 36,500 media names sharing an immutable test blob produced a manifest above 13 MiB. Both capture and verified reuse fit the default temporary budget with the staged collection still reserved. This tests manifest scale and does not measure throughput for distinct media files.
- Antigravity reviewed the reference migration, retention, recovery and GC implementation and reported no blocking findings. Cleanroom `190426Z-45241` adjusted capacity and added budget and deadline coverage.

## Privacy review

Antigravity independently inspected each complete file listed below, including paths, literals and comments. Each digest received a PUBLIC decision. The integrator checked SHA-256 before admission. Repeated paths record separately reviewed versions in commit history. The session records need no new exemption. No reported account identifiers or personal tag names are used as fixtures.

```
16a6e606827e0c124f429992d7a5cdcb3b3086b4f85c326055d368615e574dda  docs/process/provenance/sessions/s-20261221T183442Z-be4d9a22.json
e07c15bffccf89018203d99b10dd9dde68354a71f0b5448bf406434be88c73c7  docs/process/provenance/sessions/s-20261221T184030Z-88063c25.json
32a0de1e17ae487cf13ae44a8bfdc0e156caafa770282cb3d937e2064f85ae1c  server/README.md
bcd8e72cdf84be1d1753ac46d8409ed04eca8447c7bb3df99317ff0738bddc4a  server/README.md
9c778e220f97bb18a1566adaa73fbbe2c22a47c9de004c86f1cd5d9031b0be12  server/src/collection/mcp/batch.rs
86cc6ff4bc0c896e701ac318a4c64ac91176cedf02abbbd4e03d609914d54516  server/src/collection/mcp/card_search.rs
9c755f0f677761e6eb2b7d0833ad55ba4e4d3a6cd4ad8bfe29ed2291c949d8a0  server/src/collection/mcp/card_search.rs
7dd8557c149de8f0577e8eec7cd61a8c1424022ff5207dfd63d6b2fc5ee665db  server/src/collection/mcp/card_search/advanced.rs
124c38dd73e47ec26581383d93d494cbe9c81229afce64b0439efec1a43d5238  server/src/collection/mcp/card_search/advanced/tests/templates.rs
a082c790ce10123087ee90fb53fae57766d7005949e60c634ffce3ca6a35e629  server/src/collection/mcp/card_search/advanced/tests/templates.rs
8acd0078a689891352cc0219822e81893307354afa0ae6df4e913fa856da9115  server/src/collection/mcp/inspect/bulk.rs
a8c9717f033a83f057f4dac7347a378cc220716274f255337c3951fbffc931c3  server/src/collection/mcp/inspect/bulk/output/tests.rs
3cc860355f45114836db7329c02b1025d3ff78989b80c4bfc0d765c2c0ae5d8b  server/src/collection/mcp/management.rs
4c947d9ae2844f26a33fe54998388d1021b5b23c2f8adfd80be3ea75d4308ac0  server/src/collection/mcp/management.rs
83f82d6c110140837c47678a8271def86e761410466362eb85d6d97d88002e7c  server/src/collection/mcp/management/selection.rs
ccfd6fa7201f2e95d6b4c0d82e2d80e15823845518f575ad4fe9784724b846bd  server/src/collection/mcp/management/selection.rs
f813bc6f0b384cb41eb149518297b683098ddf5dfcbad4cf20ad16eedc89eccb  server/src/collection/mcp/management/summary.rs
6e0b8b9667319aa4841c4ee3f57c0747e9bf6689e5c4692c417f34f282702e02  server/src/collection/mcp/management/targeted_tests.rs
e1c5efc3f523d6e9eaa10bdec960e7c3a431545d37fde8b43d7bddc695f9e135  server/src/collection/mcp/manual.rs
7b76a277a42e3aaf1c816ac1727848941b5016b6c7203859b79f093fe28de3ab  server/src/collection/mcp/safety/recovery.rs
6c8d4a6594c463494bbb89009e95b33828796701e4830f95a2f4eb3a2a359ecf  server/src/collection/mcp/safety/tests.rs
74e0e297b27e707fe7cdcdb93171508a392aa5f98efe71eac74efb0c1ab2c39a  server/src/collection/mcp/safety/tests.rs
86d99fd2413862777731aa64e098632be74ab76cdfac2d7b686e6de3274437c6  server/src/collection/mcp/safety/tests.rs
54dc5b9356cad1a3d84c8e18e7119b8a1614b22fede4057ae3fc9bb9c66a3083  server/src/mcp_service/management.rs
621518230acb08d11019a76a36dbd8d13524f583f58c739deffa350284bab469  server/src/mcp_service/management_tests.rs
f7d33f43165b29662bcca1da2995165528ae13e705b46ea921e486cddceab51c  server/src/mcp_service/transport.rs
65ee5e1daf9a6d0b62de184bfcd39b1f5dcfd339118090169ccfb57daf78f157  server/src/media/maintenance.rs
0d8658b4781c1b7959b413238d51f7804e201f72a6a41c8f56b125bc6f0982f3  server/src/media/recovery.rs
```
