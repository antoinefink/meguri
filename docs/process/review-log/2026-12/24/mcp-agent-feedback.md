# Agent purpose and feedback on the collection MCP

Started 2026-12-24 from `09c79751ddb41b6020045af97256ce0d6347da95`. This native server change covers M17 of the [collection MCP contract](../../../../../specs/servers/meguri-collection-mcp.md).

## Scope

The owner asked for two things: a way for agents to send feedback that is stored and logged, and an optional argument in which an agent explains a call, so that logs show what agents try to do. This is a deliberate exception to the content-free MCP diagnostics. M17 limits it to those two texts, a client ID and a keyed connection tag, for verified bearers only. The Worker is unchanged.

## Independent review and verification

Implemented in a cloud checkout without `tools/mg cleanroom`, with M17 written in the implementer role. Antoine accepted both exceptions on 2026-12-24 (`docs/process/standing-decisions.md`). The implementing session read no `oracle/`, `refs/`, `local-data/` or Anki source. Reviews were by separate read-only agents.

- Full native run `101356Z-21437`, before the review fixes, passed 1,451 of 1,453 tests. The two failures were pinned lists of tools and `search_cards` arguments, which now include the new names.
- The correctness review found that the closed `oneOf` branches of `manage_filtered_deck` refused `purpose` in the published schema. Every closed branch now accepts it, and a test checks all tools. It also led to a tool-call line after a dispatch panic and to `busy` for file contention.
- The security review found no unauthenticated write, forged line or cross-account exposure. Stored messages now lose control characters, invisible characters no longer hide or split text, and one feedback writer at a time uses a shared metadata slot.
- The specification review led to the connection tag and client ID, shorter `purpose` text, M17's precedence sentence and README corrections.
- A second pass over those fixes bounded the wait for the feedback turn, widened redaction across joiners and refused messages that are blank once cleaned.
- Accepted: a damaged or locked feedback file stops a pending deletion or reset, and so a restart, like the operations journal. The README gives the recovery. Log volume is left to log rotation.
- CodeRabbit found no log line when a caller leaves before its call panics. The spawned task now turns the panic into a response and logs it, and a test covers both orders. It also led to the new interface names in the vocabulary list and a fuller downgrade warning. Focused run `104642Z-32488` passed 120 tests and lint `104946Z-3030` passed. A separate agent reviewed this fix and found no defect.
- Before that fix, focused run `103052Z-21958` passed 119 tests. Lint `103157Z-24839` and static checks `103226Z-26380` passed. Worker tests `102501Z-7777` and check `102622Z-11899` passed before the last native-only fixes. The full server suite on the final code runs in GitHub Actions.

## Privacy review

An independent non-author agent read the complete content of each file at these SHA-256 digests and classified it as PUBLIC, including both revisions where a file changed after the first review. This checkout has no private token set, so the commit hooks had nothing to compare. The specification reviewer also read the session record and found only public operational metadata.

```
e32a290429a728f15b13b5f7f11d2b34d0594330bc955cf5aeeb9171104c70c6  docs/process/standing-decisions.md
a4417aef820a7112b8c89676280b97f646546ffa17e5ab8e1dbf20305b3edffc  server/README.md
a96a0be356520b206f48509350a65b1f945118c62abab8e513205ebf0e033d7f  server/README.md
3a558c87d465a15553581b4172e9133068186a9ebc79ce1bfa9ad11e345c8e33  server/src/mcp_service.rs
797ec7cec28e9e231a8e129419bf006ead856565252d635edd15bc9563c5e48f  server/src/mcp_service/authority_tests.rs
95891dbdffd6593602e4ec2bfc65f5a32d8064f1a600f4841e5bd9b4161226bf  server/src/mcp_service/authority_tests/feedback_tests.rs
790718ce4e76bddf815ece71fd37b3327d817b1a7970dfee770f464d24ec68c7  server/src/mcp_service/feedback.rs
4aecd73f35275d66989f443f83ad707711524b574ebfc9b66be08ee642995070  server/src/mcp_service/transport.rs
b2f0831612c0314ab2454580a2d796842d8709a56d1545b50015247b14ca129f  server/src/mcp_transport/AGENTS.md
901cb5a6a178e094007b39956a8b96f03399f983cc7b32e44c3626d4e6caf231  server/src/mcp_transport/activity.rs
8f639f0a4bad4a5e0ac09187e12c58cbabbe28ec63d85a2a01d6bee5d168d70c  server/src/mcp_transport/activity_tests.rs
ed86322a35de41b08c1114dfe9c2cc0b82ef2d1a88e142055ba28eaae8f9385f  server/src/mcp_transport/activity_tests.rs
74e43c5cd8134675e8ee092e7a53919e4876c83ab738dae65f6c339d71ba85ca  server/src/mcp_transport/backend.rs
e0b0af20a78a1cec5a6febfc390a46627afab57698d8a83dfffc7eea6dc7b292  server/src/mcp_transport/descriptors.rs
7563401e8a6c73902dd65c51cd9c76ffcfc64f9d73e007d46b9c5165ba184717  server/src/mcp_transport/diagnostics.rs
ba5284d41f96b3410a614d3023799cfa9d06e9c74174a9070c1bc99a749c9393  server/src/mcp_transport/inputs.rs
52b556f4a091b08e0fa57042295d85073a657701cfecfb871d0e79aa48d1a651  server/src/mcp_transport/mcp_read_fixture.rs
f05f9e464154abf47b659e831dfb0811363f5139d8f75ef0bdbb0b02629b0b70  server/src/mcp_transport/mod.rs
019dfb7bf0386e25b7b82e3e8670f3ac82d692c0031394f98f594f908e1380e4  server/src/mcp_transport/mod.rs
5d478dbbcb101287c234ee44502855dd82f5a59ae7187374a38ffcf6970c497f  server/src/mcp_transport/native_media_tests.rs
f41e45f6065deebff719a608d80e36a75df447e6a496e8737f2449169f0ea6d7  server/src/mcp_transport/portable_wire.rs
a2d62c25125179c20a2fa568c5f49f09bcf2a4eb94e702bd6bc6c008a41d2f5b  server/src/mcp_transport/tests.rs
697473946ab0bfeebe3070e746f969125fd6abbdc51d1bcf2c8eaa1fda85347c  server/src/storage/deletion.rs
6deb64ab49728da42fb7339b8dae8616d3a2c475d37110d3544e6c4b92d15ede  server/src/storage/feedback.rs
c83abd281c713ac17856ed781bd1e427586ef0156c16bf490f2c1c7674bde3f5  server/src/storage/mod.rs
d259cadf2223188c0c6117866223a2050f11502e692543d44f7e7a1a348acc9a  server/src/storage/reset.rs
cbac058df29612fd1612d98b39d614db43e16621f84270d0b2fd4d5bfa8beb25  server/tests/reset_data.rs
175f91442a793835dc043b308676fa1b079e3f3b9a29b32aaa658e307180d3f5  server/tests/support/mcp_read_group.rs
d2a42469f7fadd8b7c0ca0028890a832845df8b3ff673ed7d3dccad312fd89b3  specs/servers/interop-vocab.txt
cbd044280d8f54a0dcf66cff53fc179175f4f69a4e39315eef172e4ad5a2f57b  specs/servers/meguri-collection-mcp.md
```
