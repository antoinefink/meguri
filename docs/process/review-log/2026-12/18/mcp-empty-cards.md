# Empty-card maintenance through MCP

Started 2026-12-18 at 5ffb57e9a. Batch base 6986f9e36. This is the follow-up to the [management unit](mcp-collection-management.md) under M12, M13 and notes/empty-cards E1–E6. The complete preceding record was independently classified PUBLIC by patterns, SHA-256 fc93222feb690b3f1c118e1fc3f9ff71caed37b585df122d56c08715e6b17c64.

## Earlier verification

The first 56 native tools passed all applicable GitHub jobs at 5ffb57e9a, including structural similarity. CodeRabbit skipped that update. Of 884 local tests one disk-full recovery test received an unexpected 503 in 20261218T144135Z-96553. It passed alone in 20261218T144345Z-3999 and again in a complete pass of 884 tests in 20261218T144435Z-3998. Native lint passed in 20261218T144415Z-4457 and provenance checks in 20261218T144217Z-97524. No test timing changes.

## Additional coverage and review

The native service now advertises 57 tools including 30 requiring management approval. Worker keeps the same 27 shared tools. The new action accepts 1–50 explicit note IDs. Required cards stay. The default retains the first card of a note whose cards are all obsolete. Clearing that option may delete a note with nonempty fields. Agents must preview losses before applying. Safety promotion, grant checks and the journal are shared with other destructive changes.

The loopback and peer test export in dbe207394 and the management implementation in 54bc694d1 were developed independently from the recorded base. The independent patterns reviewer and Antigravity found incorrect permission and duplicate-member expectations. The corrected test in 34cf11dce checks the full step-up and envelope responses. The complete revised server/tests/support/mcp_read_group.rs was independently classified PUBLIC at 4f732e1007f3844959b54aa78fd07a2305be4aa3a2a5a89a726cc27eed379804. All 101 focused checks passed in 20261218T145513Z-11838. Both revisions observed the removed reverse card through incremental sync. Unit tests cover retained review history, all-empty notes, cloze changes, stale sibling decisions, recovery refusal and the default keep rule.

Antigravity independently checked the template and cloze evaluators. It found whitespace tags that the native server had classified as empty and repeated delimiter searches in adversarial templates. The new evaluator uses the two stored tag separators, preserves special-name shadowing and scans only the closing delimiter of the next token.
The Worker build and shared Rust tests passed 289 cases, with one ignored, in 20261218T145735Z-13711. The service uses the same generation analysis for cleanup and creation. As identified by the independent reviewer, ordinary note revisions omit templates. The follow-up binds the template state to each preview row and tests a back-only edit without modified stamps. The guide explains why even visually nonempty cards can be obsolete. History preservation, last-card effects and malformed IDs have domain tests. The HTTP peer test exercises the partial deletion path.

Antigravity found no further blockers in the cleanup action. Independent reviewers read the complete generation fix at 9806f7e00 and the template binding at b7c87c6e2. Native tests in 20261218T145931Z-15403 confirm that nonbreaking-space tags keep required cards even when keep_notes is false and that an answer-only template edit invalidates the plan. The full integration results and the review digest for this record are recorded on the PR. The five session records below were independently read and classified PUBLIC as operational metadata by patterns.

## Independent public admissions

0a2cb7cd95f71e4357fee3f7428b9e7486eb8d5baa4185f63e0f5d553e7789be s-20261218T144716Z-75f5c7cd.json
b560b69b929e713b88fab064d3099830a2519bf51d1c921c6ae69c543a5e7803 s-20261218T144717Z-bbfa811a.json
1e0ffdc8f80db5138580f7c6d74bfbc06902e3f70434a14f12ff03e0a4e00e49 s-20261218T144718Z-432ea9eb.json
0e6007c95ef2db4c0b0e9c7bdb8146fecb44355e36af7990652069dc28c03e59 s-20261218T144725Z-015b33ee.json
092e26474a985fc43ba3c9c55070e83d0a9627014f9ed21f3c65abc80ccc1621 s-20261218T144726Z-5b2baf1c.json

For review continuity the following list includes superseded intermediate revisions. Each hash identifies a complete PUBLIC snapshot reviewed independently by parity, review or patterns before admission. Only the current digest for each path is authorized by the scanner.

dbe207394 1396eda3b34b6058f1b2d7fe14e9cbe60389ac8603ae99dc72da8b38fa48c8f1 server/tests/mcp_oauth.rs
54bc694d1 d1cb515aad8bbb0fd88af4d10d62f11d8665d111cff8539a200b4f5b8cde64e1 server/README.md
54bc694d1 09473ebe7a01394d115e140eb06169b099ee1be5d1ff4247e22cbc2117cfbd77 server/src/collection/mcp/batch.rs
54bc694d1 f71b3cf8dc460826f87dd1fc89ac4c5f954c42043a1a726cb71597dfefb65065 server/src/collection/mcp/management.rs
54bc694d1 973aceeaa5f91b6fb8ee0ba59518d7b9fffcd0b8c8226c7e07021245f62e905d server/src/collection/mcp/management/tests.rs
b7c87c6e2 c9aa6ea0825a50721c5f65f9dca9c986b1a0985633a235e46cbcac216908f390 server/README.md
b7c87c6e2 4c6d1c2eba9a80196c6f5a83c6f18f24b531af93706e97ded1ce60b3b2233d8e server/src/collection/mcp/batch.rs
