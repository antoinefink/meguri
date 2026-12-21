# MCP audit precision and read diagnostics

Started 2026-12-21 at `259a7379e6a1b371ab7df1d28fb79ba9d9d0f191`. This extends the [deck audit plan](../../../../plans/2026-12-20-1950-feat-mcp-deck-audits-plan.md). The [inherited application gate failures](../../../verification-status.md) remain separate. Fixtures use generated content.

## Behavior

- Answer checks use whole words by default. A caller can select one answer element, name a field, or map fields by template. Inference uses a unique nonempty `.answer` or the whole answer-only text. This removes fragment guessing and its length option. Evidence and aggregate source counts explain inference.
- A separate optional check detects statically hidden text on the front. It shares the existing parser and bounds. Visible and hidden checks can overlap. Uncertain rendering is excluded. No scripts or browser layout.
- Unresolved literal deck expressions produce bounded suggestions without changing the selection. Optional diagnostics preserve existing pages and cursors.
- Expensive native reads wait in FIFO order for up to six seconds for a scan slot. Tests cover queuing, cancellation, timeout, revocation and concurrent ordinary reads.
- Compact mode on both backends omits tool schemas or verbose note type options. Full responses remain available. No new tools or migrations.

## Independent review and verification

- MG cleanroom runs `20261221T123757Z-71232`, `20261221T123813Z-71576` and `20261221T123840Z-71937` supplied the implementation. Antigravity reviewed each part. Server run `20261221T124608Z-74807` caught adjacent hidden text joining and a stale fragment inference expectation. Both reproduced alone in `20261221T124753Z-76236` and `20261221T124756Z-76551`.
- Run `20261221T125302Z-77558` isolated hidden roots and covered additional static hiding rules. It aligned Unicode probes with search semantics, bounded deck names, preserved response sizes, moved compact projection inside admission and strengthened tests. MG formatting corrected Worker test layout.
- In `20261221T130050Z-78552` a new selector stress fixture exceeded the 16 KiB rendered side limit. This reproduced alone in `20261221T130252Z-80320`. Run `20261221T130510Z-81047` retained direct coverage for 1,500 empty candidates and exercised the full renderer within its limit.
- Antigravity raised a possible exclusion undercount. The report already accounts for fully excluded cards and the audit separately accounts for partially matched cards. The regression covers both in one request and verifies uncovered template counts.
- Docker server build and test `20261221T130708Z-81821` passed all 930 selected MCP tests. The 50,000-card regression passed in 30.488 seconds including setup. Server lint `20261221T130705Z-81512`, Worker formatting `20261221T130046Z-78214` and privacy `20261221T130834Z-82399` passed. Worker test `20261221T130119Z-79276` passed 344 Rust tests and 107 workerd tests with one Rust test ignored. Hosted CI runs similarity and the broader suites.
- Antigravity cleared the revised code and separately confirmed the exact digest admissions with no matcher changes.

## Independent privacy review

Antigravity reviewed the complete contents below and classified each as PUBLIC. SHA-256 digests were verified again locally.

```text
ab1571b8e25898ae04f2f9a723889085bc7acd202e378ef74decc38f9e3f31ec  docs/process/provenance/sessions/s-20261221T123737Z-5c20d5b5.json
19793a89969b89b66c40742072d5e97bf38f4b5003ea31011f2614990c128054  docs/process/provenance/sessions/s-20261221T125251Z-869b4d0c.json
3589260d695926398fdcfe4c5a7d59b06152d3c446473cf903c11388514445d8  server/README.md
b2cecc34c30ee1ae14c3f002b2c1185da3c873d696a2e56d3f62764531d1f2e5  server/cloudflare/src/oauth/transport.rs
d83ecc9845da1ad8117fa3f30b90f48615749cd48263dc6848b166fcaaaa44b9  server/cloudflare/src/oauth/transport_read_tests.rs
e09878c3262d04736a5654fade41514888b2d839d06335d9a3a06a6de0006563  server/src/collection/mcp/card_search/advanced.rs
b50e491077bfa590ef94ea1c77dd4dad9250a7ef1b2c277efb878fc56e91747d  server/src/collection/mcp/card_search/advanced/deck_warnings.rs
8ccabc98ed8aa2a00d56ccf66cd9c26e0d3caa68e440fe93ef0371e10c6520e0  server/src/collection/mcp/card_search/advanced/deck_warnings/tests.rs
ab7b41b9fb9ac58b282ea37a426156d52e1fff8ef0624fe771b670a817be38f2  server/src/collection/mcp/inspect.rs
268a24907b42c6f61390fbaaa4700179db46638c813fd6fea2e6c67887f014e0  server/src/collection/mcp/inspect/bulk.rs
85a505a101a3c7cc5603ce2694a8bf7b75acd582c53ffd1057ed9f22c68922b4  server/src/collection/mcp/inspect/bulk/audit.rs
b7ce22fc08c94553526be3d0eba9853da5832fb2e03b53e3c00f91cee0689bea  server/src/collection/mcp/inspect/bulk/audit_schema.rs
cc46e5b133e43d5f0787ecca103f07be352c446da6f4bd3e98795df0c6eed102  server/src/collection/mcp/inspect/bulk/audit_tests.rs
c6eb9e85e030cd8158aef631089bbb6c2a625c9bb2ad8a7bceda72c6c762030b  server/src/collection/mcp/inspect/bulk/matching.rs
05fb753af20258777c3129330a2c9583059e85b6452849270a358037abf318cc  server/src/collection/mcp/inspect/bulk/output/tests/scan_limits.rs
036d0fb377a6e626ece20a95a327eb75c59305786d6d3f2d9ee9ddfc69093e05  server/src/collection/mcp/inspect/bulk/report.rs
2d7d3e2c7c7421bc55c4b965b22238fc77f8213610bd8d758ab6739a94fcc39c  server/src/collection/mcp/inspect/bulk/tests.rs
9c924ef42d90774fdcd012c5231455bd15790c8fd6e763672bfd20b3032caeaa  server/src/collection/mcp/inspect/bulk/visible.rs
31eafd62da72e229ea90cf00fe0db8fa7cd879b8d8f07fa372d044e8538d3fd9  server/src/collection/mcp/inspect/deck_warning_tests.rs
7a405ceb00b91810ec579d51364e131aa3f502e508fd064d7e2126350b6b449e  server/src/collection/mcp/inspect/objects.rs
2e167973da7d126ac017f408077cdc7a7e4415ecc75c8ba7826a23839f80234e  server/src/collection/mcp/read_registry.rs
3b772f8cd4d015900a87fa403c5692dfff1b36f70272269a8d65bf67a1c71932  server/src/collection/mcp/tests/read_group.rs
1722b3659f7c53966297ff34c1f3b9a7514eca6caa09bc5dcffd64493c7ba2ad  server/src/mcp_service/scan.rs
c9788c821ea3dbe3058239a22f37e9555c2d1b2eb9360528141899a70e9140eb  server/src/mcp_service/scan_tests.rs
e57ec22f617cf3b3f739dd36b281ff68ca862e333575e1ba44f9c02e8e910a22  server/src/mcp_service/transport.rs
5f24f7e63318d3c7309a7931669920dcaf8642105b77d1604296404ea0db848c  server/src/mcp_transport/tests.rs
```
