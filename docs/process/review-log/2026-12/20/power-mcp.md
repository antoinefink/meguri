# Whole-deck MCP reads

Started 2026-12-20 from `e3fc200ffa4b876f0875d162d2707deac0c7c30a`. The [delivery contract](../../../../plans/2026-12-20-1950-feat-mcp-deck-audits-plan.md) extends native collection reads. The [inherited integration failures](../../../verification-status.md) remain independent of this server unit. Tests use synthetic notes, cards and grants.

## Review and fixes

The owner requested one search per entity with no separate advanced tool or alias. Both search schemas support expressions alongside literal filters. Counts describe distinct notes or individual cards. The server sends discovery hints on simple paged results when space allows. It does not claim a push channel. Hosted client refresh remains separate from server discovery.

The boundary probe passed in `20261220T185032Z-95244`. A fresh checkout lacked the locked web dependencies. After MG installed them the baseline search tests passed 20/20 in `20261220T185314Z-97116`.

Antigravity reviewed the initial bulk reader, template expansion and download path. The follow-up separates the answer from the repeated question, handles other checks when an answer is missing, distinguishes media from empty text, scopes template matches to existing cards, and validates selectors before issuing export credentials. It avoids treating incidental shared fields as answers and reuses the rendered front. The 5,000 decimal IDs, five bounded examples and fixed warning vocabulary fit the existing result cap. Results remain subject to the outer byte check.

The first two MG builds found a mutable SQLite hook requirement and two fixture compilation errors. Follow-up review found option combinations that could be ignored. Admission checks now cover request size, deck-dependent options and check-specific fields. The next MCP run passed the large projection, audit and export tests, but failed at duplicate registration of the unified note search. The registry now reserves each published name once, with separate collision checks for direct downloads.

## Evidence

- MG cleanroom exports in order were `20261220T185142Z-96064`, `20261220T191016Z-133`, `20261220T192701Z-3097` and `20261220T193033Z-4100`. The latter includes the registry repair. Antigravity found no remaining blocker in the search, audit and export review. Separate registry review confirmed the direct and shared names and the diagnostic label. The integration fixture checks actual membership and the count of 62 on both protocol revisions.
- `sync-server-test/20261220T193227Z-4556` passed 826 MCP tests. This includes a single page for 2,240 generated notes with siblings and an audit of 2,240 cards on one template. After one correction the audit count dropped to 2,239. Download tests cover projected bytes, formula escaping, ticket replay, revocation, capacity, revision changes and failure before release.
- `sync-server-lint/20261220T193349Z-5112` passed the production and test feature sets. `private/20261220T193359Z-5461` passed for all 30 reviewed code and document files. The hosted PR runs the similarity check.

## PR follow-up

CodeRabbit flagged inactive template dependencies in PR 370. MG exports `20261220T194553Z-8962` and `20261220T195205Z-10667` use the renderer's active substitutions. Regression coverage includes conditional expansion, inverted sections, explicit overrides and the unreliable classification of static type inputs. Antigravity cleared the revision. MCP `20261220T195301Z-11100` passed 827 tests. Lint `20261220T195315Z-11772` and privacy `20261220T195309Z-11453` passed.

## Public file review

Antigravity independently reviewed all the following files in full, including paths and test literals, and classified each PUBLIC. Only previously pinned source files and the new reviewed plan required file admissions. The two session records contain operational metadata. The digests below identify the reviewed contents.

```
ca76eb85233e647a60cadc75a0a2bfee010a14718822f5a456bf76d36f0a7903  docs/plans/2026-12-20-1950-feat-mcp-deck-audits-plan.md
2d2157bea83c0f6e476fa48d425728e8e36486b4d000a8ef488610e617b54857  docs/process/provenance/sessions/s-20261220T185036Z-68eb7a51.json
3a28838b8e3a1319eca024414e9abcb924eb1851bb1bebf4362199cc3cba6f0d  docs/process/provenance/sessions/s-20261220T185632Z-28c8c346.json
427615e53f050fdc9381bfe290b6777027539d8ae97cdfbddef50adfe103ac37  server/README.md
bbb51ce2966800fe951516cceb28ce5c1215f4d8a1361a15d9aa3ab46b28f7b5  server/src/collection/mcp/card_search.rs
dcf0761371a7f444a55520a440e0a9cc6ccb07fa021336df876624071925cc69  server/src/collection/mcp/card_search/advanced.rs
a4d656a37c81a15789f3489763acdd9fe0e371b09deb9b3c59344c32837b0dce  server/src/collection/mcp/card_search/advanced/tests.rs
5edb3aed57858398eb76d8d87a0a8b8a59ef7042396cdfa0afb42819e842a67c  server/src/collection/mcp/history/native_tests.rs
12c05ee486b05e2e4a78b1e60089a0582b69d3d12bc2bf95b73c92edcd5aecbf  server/src/collection/mcp/inspect.rs
838923b9e14f97b4b36f5ab5dd47ab3e1efaafcf9ad828252daad1cf164d5942  server/src/collection/mcp/inspect/bulk.rs
4f71450ec9e4daef871d6c47bca3ba95e7931c15355f2105596de0fd71cebfee  server/src/collection/mcp/inspect/bulk/tests.rs
5b32e672ff7d726bce5bebe298b992fdc50085e9d74267f404c407f7dd5366de  server/src/collection/mcp/inspect/notes.rs
726c618fe0ff6808311ef2ff0f8b5f5a0c2e854b68450075efc86ee9161badf7  server/src/collection/mcp/inspect/previews.rs
4e957107a69b1425566966e61ebbcc31e9a888578486473ed41770b44f30b0b0  server/src/collection/mcp/management.rs
279f24f98ea6a8ec39c00ef01edba4527981bdf857e8bc1da1a8d7030e0666c9  server/src/collection/mcp/management/tests.rs
38164b31c926b26e1d33867c3c3195c4b295b07cabaf87476e04b2c2616a2d97  server/src/collection/mcp/mod.rs
4ab52f7faa9bb2d19717e8506296827abd0378a6be526f720b18da3139b4a873  server/src/collection/mcp/read_registry.rs
e23feeace94a52f347ccb15e3889f585cfef5a73fe0843ed91d51ade10583909  server/src/collection/mcp/tests/read_group.rs
02b0ffd386acfdaa28c2603c184c9c052f96d46f9e478ff01ff0578ff0beb4fc  server/src/mcp_service/authority_tests.rs
7c3454a5bad394d7f0d43a68d40319433bfa525a119915a7e09eb61b9773065e  server/src/mcp_service/export.rs
20a180cd27abbefbd7d29304361a4264ada95342df261afa0cee6d835d397464  server/src/mcp_service/management_tests/collection_scale.rs
5bc00869885b06807a1a2b5a0e0447bec912c44d9a3de46e92a2352586408a2d  server/src/mcp_service/transport.rs
aab54fb65a8fcd1b3f653745dbaef58c7ebbfcad81d4420d3c8252c1310dafdb  server/src/mcp_transport/descriptors.rs
a68d9e0d503317a8226a4873f506d7a3fa7c4618c98c8fe6441085d4ea2ee18e  server/src/mcp_transport/diagnostics.rs
18bd32cd3855f55822e454d0b6f239549f86165db5f3aa1f1638000c1ded5c5c  server/src/mcp_transport/inputs.rs
464df9339b26e370ed31a990a66c68c51acacc47d8f587cd573e9cb6c885b73a  server/src/mcp_transport/management_tests.rs
6fe54f268635a0f52686b43d2d584fcf1bb2d7bd9c58def8a66a256b46f953bd  server/src/mcp_transport/mcp_read_fixture.rs
f72b11294035bbb6c29b9900bb2e7797ac19b24ffce6436bfed71d40c35aceef  server/src/mcp_transport/mod.rs
cadb80c6242a37bb3e300492aa6b48cf037d7a4a6b81db72eb1969ab3c925425  server/src/mcp_transport/portable_wire.rs
7f39dc9de196f44c6aec727c23b338ef4438fd6083a1e49562bc7db8942ce249  server/src/mcp_transport/result.rs
c22fb1e939323ed3ea227c5f8ce2771397f0a4fd06e8a978d5e3da66a0fc8cec  server/src/mcp_transport/tests.rs
07405f00944babb4cbdb870f6e7ed7d190a7dfc4bb009f7cfd9362eb90759bee  server/tests/support/mcp_read_group.rs
```
