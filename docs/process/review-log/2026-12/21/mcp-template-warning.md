# Search diagnostics and append-only note fields

Started 2026-12-21 from `ea4dd8d89f4ed5a18328ce38fd1b9717d9c721ea`. This native server change covers M5, M11–M13 and M16 of the [collection MCP contract](../../../../../specs/servers/meguri-collection-mcp.md).

## Scope

The server logs successful searches without selectors or results. A generated case reproduced the ambiguous empty result for a partial template name. Resolve literal names separately from card selection and offer bounded suggestions. Keep numeric selectors, matches under negation and disjunction, and matching templates with empty results unchanged.

The only newly authorized structural change appends fields. It can include CSS and existing template edits. Require explicit one-way sync approval, retain an independent safety point, check the exact pre-state and publish a new generation. Preserve existing field rows, note values, sort cache, checksum, cards and history. Appending never generates cards. Field removal and reordering remain outside this change.

The client compares modification and schema stamps. The existing MP4 and MP6 replacement flow backs up local data and asks which populated collection to keep. A server cannot merge unseen device edits. The preview, receipt, discovery and operator guide explain how to sync first and download the result. A new, explicitly initiated full upload can still replace the server copy. The generation marker stops stale incremental starts, and the publication check stops an older upload already in flight.

## Independent review and verification

- MG cleanrooms `202838Z-52877` and `203432Z-54672` implemented search diagnostics and corrected a compile failure. Run `203631Z-55444` passed 147 tests. Antigravity reviewed matching, Unicode, catalog limits, incomplete catalogs, warning budgets and pagination. CodeRabbit identified deadline propagation after selection. Runs `205109Z-64945` and `205932Z-72778` separated optional suggestions from the selection deadline, added regression cases and fixed a mutable test connection.
- Initial cleanrooms `204107Z-57613`, `204108Z-57950`, `204253Z-59142`, `204253Z-59399`, `204359Z-60013`, `204534Z-60560` and `204654Z-61091` covered authoring, generated fixtures, discovery, publication, upload races and incremental starts. Antigravity independently reviewed the device replacement flow, the journal and the field model. Run `205015Z-64397` passed 93 checks.
- Isolated run `204837Z-62303` confirmed an incorrect test file mode. Cleanroom `205002Z-63994` used private fixture permissions, rejected new field names shadowing special template values and validated the generation marker. Run `205145Z-65439` passed ten checks. A later review found stale uploads could retire a newer live round. Run `205807Z-71322` moved the guard ahead of retirement and exercised that case.
- Cleanroom `205303Z-67029` corrected the difference between outgoing row stamps and the advanced collection counter. Run `205423Z-68834` passed 338 of 341 tests. Isolated runs `205550Z-69609`, `205629Z-70101` and `205706Z-70536` confirmed a dangling field reference in a legacy fixture, a root schema shape violation and the distinction between an invisible prior-generation plan and a conflict. Cleanrooms `205808Z-71483`, `205302Z-66695` and `205805Z-71002` corrected these, updated templates in place to preserve extra columns, and expanded coverage to actual rendered cards and restart replay.
- The initial CI run failed a pending account deletion test. It passed unchanged in isolation in `210038Z-73672`.
- Run `210152Z-74382` passed 487 checks. On a synthetic 323-note collection with 1,027 cards, both direct and wrapped previews added fields at ordinals 9 and 10 and changed templates 0–4. The test compares complete card and review rows, verifies empty appended values, writes through `edit_notes`, checks rendered conditional lines with full and partial translations, and replays receipts after restart.
- Independent Antigravity passes on the journal, isolation and integration tests identified recovery gaps. Cleanroom `210022Z-73304` resolved proven pre-switch failures, kept uncertain writes fenced, made terminal replay precede unrelated recovery, rekeyed indeterminate outcomes on the activated generation and returned the new entity revision. It retained the approved safety point while reclaiming unpinned generations.
- Run `210406Z-76092` passed 60 recovery and management tests. Cleanroom `210349Z-75717` verified the staged collection is self-contained, tightened template change checks, handled an unchanged aggregate stamp and avoided unnecessary reconciliation. Full native run `210640Z-77249` passed all 1,416 tests. The upload race test also verifies the newer round survives.
- Antigravity found that counts and workload simulations have shorter deadlines than bulk searches. Cleanroom `210625Z-76884` gave those operations explicit selection checks, stopped optional suggestions before the shorter deadline and added deterministic time coverage.
- Run `210935Z-79059` passed 150 focused checks including the final deadline regressions. Native lint `210934Z-78732` passed. Antigravity found no remaining blockers on re-review of field authoring and the upload race.
- A final Antigravity review found that optional suggestions could spend the last SQLite instructions or start the work clock after admission. Cleanroom `213041Z-82209` shared the work clock and stopped optional diagnostics near the existing SQLite limit. Both ordinary and detached reads keep their original interrupt guards. Full native run `213442Z-83161` passed 1,421 of 1,421 tests including the five-tool budget regression and clock isolation. Native lint `213442Z-83059` passed.

## Privacy review

Antigravity independently reviewed the full content of each file at these SHA-256 digests and classified it as PUBLIC. This includes earlier revisions retained in the branch history. The integration checks verify the admitted hashes. All write fixtures use generated data in disposable accounts.

```
92e2db210b5019fd28a23974f7006fd8a2ee9046cb906bf6ca55c2d7e9f15401  docs/process/provenance/sessions/s-20261221T202815Z-979cf092.json
0812c5a4706328d1ed6126244f8916bbbbc1bc7a718013ec3866072318d1b2a3  server/README.md
e011b50d54b6c82f5f702fb7ce21d2d7bcb2c88b12017abf65fcde640e4bfb04  server/README.md
b45b5d9e12e50a3e9edd156d009490d206b707d3e7d606e1c7a709c5a36d45e9  server/src/collection/mcp/authoring.rs
5546a6870a86557caaf74fcbf8c4193681ed60453fa82d7541003853464983f1  server/src/collection/mcp/authoring/append_fields.rs
88185932479fe94fce254a9422cdf55484ff965a8712a6d3142d8817cf60a974  server/src/collection/mcp/authoring/append_fields_tests.rs
11a14c323b94ffe95e8f5b628252ab5ca5d2ffc497ce96110b4dedb9c92c69aa  server/src/collection/mcp/authoring/note_types.rs
6e8e2fe2cece9ba32210c2b9eba583eb9721cbeea4039a6ad773bb4164d6a015  server/src/collection/mcp/authoring/tests.rs
c39531fae866fad62ce24ac9ce9690432a5a9bc0db845efd42c7f8b94eeeaf0c  server/src/collection/mcp/card_search/advanced.rs
cfd4a45b8f1cf95c0f0f1f0953001cd0949761a39aeb2b97a2183d875edd18fe  server/src/collection/mcp/card_search/advanced.rs
01ef46964d251f564431ed675a5e5fa2f26a82039dae40ac1e1bbfd5e056f8b8  server/src/collection/mcp/card_search/advanced.rs
b968ea7a4bf690a85e011d91a6cde4fd652ecc02c36ef5625e937f9ffa0cb11c  server/src/collection/mcp/card_search/advanced/deck_warnings.rs
a12ae90cf29bae476cac2a6f4f7a5766dd55271d81bb54e23bb1ca7c6136aeb9  server/src/collection/mcp/card_search/advanced/deck_warnings.rs
4c3bc3646fdbe7d01d523f16f983bef4727df3eb30c769da3c6f7fd21f4a73b2  server/src/collection/mcp/card_search/advanced/deck_warnings.rs
c9061edccf1bdd50343af6637dd249ff18151f6f651922bd752d7cf195515790  server/src/collection/mcp/card_search/advanced/deck_warnings.rs
40797c606c92de94baa11466a722eb0deafab94752eefa456b1107ba55bc0c80  server/src/collection/mcp/card_search/advanced/deck_warnings/tests.rs
eec88d5bd5ff7855c04689c9b396d0febb2a986eb1cbcc4e8aff3d99a07a48c4  server/src/collection/mcp/card_search/advanced/deck_warnings/tests.rs
75c44cf063edce60793b972e8fd1effdfdbc543e9d08baa5163f5e949fef4421  server/src/collection/mcp/card_search/advanced/deck_warnings/tests.rs
434e67409f4ddf179832ed54df4bce0b819cbaa449ef1f57185e9f32b64161c3  server/src/collection/mcp/card_search/advanced/tests/templates.rs
ae5524eb8a8bb7d072fa7c765016f81895adc206344f5d7a7c7e22555d443594  server/src/collection/mcp/inspect/bulk.rs
5b8ee5574c5b1a9efcef54ad9a0d477bf3e8484f252034e78d115a523f15291b  server/src/collection/mcp/inspect/bulk.rs
5a6971c752dd9716c3172593783e211b613ca460084f58fd08d8afabc55ac7de  server/src/collection/mcp/inspect/bulk.rs
8b6e0d140cbe9d7537268c581ee9a543ae892147bc09798863bfbcb581573501  server/src/collection/mcp/inspect/bulk/limits.rs
652278275b49393813c924191aa716ab68183c1abd2aa3c3d2a4903301d5fb5a  server/src/collection/mcp/inspect/bulk/output/tests/scan_limits.rs
755d2cf96fb2650adea21b577bef97ae67c0340ee1e197bfbcd03056717b0081  server/src/collection/mcp/management.rs
a895b17823f3abea58d04fd9c172b28710923f72cf6bb00e0df4c2f9564788bd  server/src/collection/mcp/management/append.rs
cada7d75d402974f85c27f3a315458c30594e797072a6854a5e058276548ae58  server/src/collection/mcp/management/journal.rs
ac84dbbcd214c874df1a48062315373964950910732aba7fd7500706a2c1ddb0  server/src/collection/mcp/management/journal_tests.rs
a757c68c844eb8eb7cd0682a5c7706c746fe7b4f7f5ada516eb3d25ee9ba1e61  server/src/collection/mcp/management/startup.rs
251864bcd4a903f3a3b37006b5073cc2d9581aad924f347135be4af1b45d8656  server/src/collection/mcp/management/startup_tests.rs
c53ef990f020f31b5a911316ead2eb090625f901c611f500e7b0bfbfc53d41e4  server/src/collection/mcp/mod.rs
cbafe1f2ddc5c22d83bd549b2355665679eda0f8d36db164e9f4b952f3cb7ce4  server/src/mcp_service/management.rs
e14327a5c990ec1f15a2dd33e8e0a8bf4cf9660dc5e3823b2add37a99566f356  server/src/mcp_service/management/publication.rs
bf48189a7e529fe401b90c887b803b366dce57397ecb8058819590ffb39b5f5f  server/src/mcp_service/management_tests.rs
d2578d2df1a15573e72c10c1547813d21d3c2a0e2a1579869dd9a6afa0f23540  server/src/mcp_service/management_tests/append_fields.rs
6b806169f79fe18b6af97371f729befdf84f6b6e32ffcb3983994e10ae52f261  server/src/mcp_service/scan.rs
df4d2ff9ce905f44b9082a0a871608f5b374c2dc56439e21cad88eefea23fa2f  server/src/mcp_service/scan_tests.rs
351a8124e42c2a153a69657374fd98b8b141a25a4bf6e743dc51ff8ed059d87f  server/src/mcp_transport/descriptors.rs
a4a5c7b23126a23abea32f716582b2b5f6e9c4b4e1eb05c05122f02a04b3bfff  server/src/protocol/full.rs
2fba89259fca140be3cd3ebf84fc32fae4bd511ee7690a109c6adee6a1e917d4  server/src/protocol/mod.rs
87783e4f9afebe1a13bc33aee0b076a211b7ea83e8309f926bc396c7502a434a  server/src/protocol/normal.rs
c69d839054cb5452855329acdc28b0ec67e879a79a2f00c0339f0b0193524fd8  server/src/storage/collection.rs
1df4abf785c09d63631997f432d2565cbdd5318725a7d78fa2f55403dd2a3ba1  server/src/storage/root.rs
```
