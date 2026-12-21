# Collection-wide MCP scans

Started 2026-12-21 at `148f338a684c96ef43b84e04c237bf048a8e5b66`. This extends the [deck audit plan](../../../../plans/2026-12-20-1950-feat-mcp-deck-audits-plan.md) in the native sync server. The [inherited full application gate failures](../../../verification-status.md) remain separate. Only synthetic fixtures were used.

## Behavior

- An exact audit must examine every selected card even when only one ID is requested. Repeated stored and rendered text no longer consumes the entire scan allowance after the row is gone. Retained values, individual inputs, numeric sorts, output, candidate count and SQLite work remain bounded.
- Native audits and compact searches run on a pinned read outside the publication gate. Results and progress are subject to fresh admission and revision checks. Tests exercise concurrent publication, revocation and cancellation. The worker keeps its leases until synchronous work ends.
- Bulk reads allow 60 seconds. Failures report the limit kind. Logs bucket the examined count.
- No new tools or migrations. Collection changes can require a fresh request. The scan still refuses incomplete totals.

## Verification and independent review

- MG cleanroom runs `20261221T110946Z-56993`, `20261221T111032Z-57369` and `20261221T111038Z-57705` supplied the implementation. Initial build `20261221T112704Z-58968` caught an unavailable statement cache API and mutable connection requirement.
- Antigravity reviewed the implementation in three parts. Run `20261221T113011Z-60365` repaired compilation, shared the deadline through serialization, isolated test capacity and rechecked authority even on stale results. Antigravity cleared the integration changes.
- In `20261221T113324Z-60898` the new search fixture failed and reproduced alone in `20261221T113608Z-62068`. Run `20261221T113700Z-62554` corrected the anchored HTML query without changing its assertions. It also preserved cardless SQL nulls, corrected the group output limit label, aligned numeric sort detection and stopped further instruction decrements after interruption.
- Docker build and test `20261221T113853Z-63354` passed all 898 selected MCP tests. The reported arguments examined 50,000 generated cards and returned 25,000 matches with one ID and no examples in 34.756 seconds including setup. Compact note and card searches and a projected download passed with over 128 MiB of stored fields. Server lint `20261221T113853Z-63530` and privacy `20261221T114009Z-64815` passed. Hosted Linux CI runs similarity and the broader suites.
- Antigravity cleared the revised code and separately confirmed all 12 exact digest admissions with no matcher changes.

## Independent privacy review

Antigravity reviewed the complete contents below and classified each as PUBLIC. SHA-256 digests were verified again locally.

```text
0aa45f157837522ea38f277d3246a725a5cbf5338bfa548f5486794202f4757f  docs/process/provenance/sessions/s-20261221T110843Z-ff9b7eb2.json
9da81f58137a2f57c05a59c7891874ddcfe475b29a9e9ff20536d004ca0247a2  docs/process/provenance/sessions/s-20261221T112952Z-611109e7.json
9c8b0da08688760bafc06c10aeffa21eb70addbd23c0989664face88115422e5  server/README.md
ebd3a4945230c1366619f8640d7ed72db8618b5929af68a38be072abb311792f  server/src/collection/mcp/card_search.rs
d4ad8f273e56718ad85d29154336935a480c1f04c8abea39cb8d1264d67d26f3  server/src/collection/mcp/card_search/advanced.rs
658210a9e13aef4adc35674a76df0d5b371f16636ff5d24c1738394632cdca4e  server/src/collection/mcp/card_search/advanced/tests.rs
a1ed749f34aaf8a9e2d73611ef88ae711cee8bb9f1391417bb31ebc9c5d455e8  server/src/collection/mcp/card_search/scan_memory.rs
58ef2b9be23fa2dfe78af1cbc7eb6ea56eca66c07542598799e44d5eb096d41c  server/src/collection/mcp/inspect.rs
10309df4ad397af043853f4a5d2e3eaa491758680ff89334c10d029162e6c4df  server/src/collection/mcp/inspect/bulk.rs
d53968752fd0850b10871db25274d52499df1363225aaeb6aa3cefaf8b910e90  server/src/collection/mcp/inspect/bulk/audit.rs
7bfc2e9b596fcaadc41e0ae3e18977ae58cfc8cca9d871b03bbc58021f47cb82  server/src/collection/mcp/inspect/bulk/audit_schema.rs
22c38da1e7b8d16cc519381d94581495a96653f0f082be4f12da1861c46c4094  server/src/collection/mcp/inspect/bulk/limits.rs
647f30091e5c4a18901a64361fc462f8958a3f1d8d2902a62f47aaf43ea60d1c  server/src/collection/mcp/inspect/bulk/output.rs
5f3d49b4da976b45bbd186644e87b011cba839098fc8c8159daf8a31eba97ac1  server/src/collection/mcp/inspect/bulk/output/tests.rs
cef2f75c65b5175f71c46c413319a81c8d6b99b2c3e45287c3e376e283697f05  server/src/collection/mcp/inspect/bulk/output/tests/scan_limits.rs
0791363b63d1feee701ffe92515657241a9f8be2efbb42935eec81d1388568e5  server/src/collection/mcp/inspect/bulk/report.rs
8b9569920b01485735057b33afed746a92dcbeedf8c9cf438ac2badf87ecc43c  server/src/collection/mcp/inspect/bulk/tests.rs
36dc55d48600f645499cb6de58863bc9c69e8d7464f94a4c87276ee2abb2100a  server/src/collection/mcp/mod.rs
43ffd69fc32d3701119074d254696aa4221bc86865357a3801cba20a676e16e4  server/src/collection/mcp/scan.rs
9dfaa775200f52d265f79597b8aba0f146d2d6a48ef108471cb2b4be7c19e802  server/src/error.rs
1b7ee0941e3c326c1a5f475cb7a545b272b45566198c11ae562289e4b9351d64  server/src/mcp_service.rs
3c95495cda162f2db21964c7680c0c60038a65d933542e5e0e7ae1fee8662891  server/src/mcp_service/export.rs
a25ea7e8c760321650a26bdbff7aecf440143f226b94e14b2ce351848faf336a  server/src/mcp_service/scan.rs
3879e8ad38027c569a299f924cb7585001a568e731a93fb43622fe17cba401d4  server/src/mcp_service/scan_tests.rs
e091fa0b00f799a13f947d8fd24a6964cac39ef595585e5354fc38dc0bc53214  server/src/mcp_service/transport.rs
a0d654b49b3b084fe992e3eb68363e29383947dd071d336bfe823edf85048009  server/src/mcp_transport/descriptors.rs
fa70bbca4d2dab49ef84483459c9c43feba45c0782a779077eaf42dfd3a43d52  server/src/mcp_transport/diagnostics.rs
6eb93e65db02e7ea70a319e384994d4929fe39bedcfa8c23dd5d1ce118465f72  server/src/mcp_transport/failure.rs
```
