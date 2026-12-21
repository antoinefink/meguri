# MCP deck imports

Started 2026-12-21 at `57122b90d0c001b305bde3743f2327f56d61addb`. This server change implements the native deck import extension of [M8](../../../../../specs/servers/meguri-collection-mcp.md#native-deck-imports-2026-12-21). The [inherited application gate failures](../../../verification-status.md) remain separate.

## Diagnosis and decisions

The server recorded eight successful preparations, followed by 20 busy responses. The first six successes in the reported burst completed after two earlier preparations. Note attachment preserved the ten-minute reuse window, leaving all eight slots occupied. Another limit covered twenty capability attempts per peer in five minutes. The failed direct attachment stopped at client eligibility. The management log records only invalid input. The mode validation reproduced the rejected clone arguments in source.

For the owner's single-user deployment, allow hundreds of files and notes under bounded memory and work limits. Extend preparation and add one immediate insert-only operation. No new service, permanent staging, arbitrary network fetch, SVG rendering, caller-supplied path, overwrite or schema migration. Staging is ephemeral. Published media can remain unused if notes are never applied. See the [transfer sequence](../../../../../server/README.md#import-a-deck-with-images-or-audio-on-the-native-server).

## Review and verification

- MG cleanroom runs `154644Z-92062`, `154657Z-92424`, `154710Z-92764`, `154734Z-93149`, `154806Z-93548` and `155036Z-96788` produced the initial patches. Runs `155329Z-97872` and `155353Z-98343` added effective management consent for standalone storage, grant-specific direct transfer discovery and higher upload allowances. Legacy writers retain note attachment access.
- Docker baseline `154933Z-94672` passed five cases after installing the locked browser dependencies. Run `155409Z-98804` caught unsupported SQLite count decoding in new tests. Cleanroom `155527Z-99710` corrected the types. Run `155641Z-371` passed all 26 selected tests including 552 notes with image references, 1,000 structured rows, durable replay and preset clone rollback.
- Antigravity reviewed the design, transfer limits, journal budgets, creation and clone changes. It identified the consent boundary, stale capability charging, unchanged JSON-limit fixture and work budget. The integrated code keeps the pre-existing total journal byte and operation bounds and the publication fence. Shared quotas are deliberate for the single-user deployment.
- Native run `155809Z-1617` and lint `155856Z-2431` exposed a test using a disabled timestamp parser. Cleanroom `160027Z-3585` used existing timestamp formatting, tested the exact new native node boundary, checked pending credentials before granting the higher allowance and selected the larger existing creation work budget.
- Lint `160446Z-5511` passed. Native `160445Z-5221` passed 972 of 973, including 552 media files, the native peer round trip, management permissions and lifecycle tests. One older registry test still expected 51 notes to fail. The new limit is 1,000. Antigravity also identified avoidable file handles and repeated directory synchronization for large media batches.
- Run `160657Z-6133` reproduced the old registry expectation in isolation. Cleanroom `161012Z-8250` checked acceptance of 1,000 and rejection of 1,001 without changing any destructive or malformed input cases. Isolated run `161110Z-9584` passed. Shared Worker run `160157Z-4146` passed 344 Rust tests and 107 runtime tests, with one ignored Rust test. Static checks `161048Z-8983` passed on the first implementation commit.

- Cleanroom `161013Z-8561` closes synchronized stage files, pins one directory and performs one directory sync after the no-replace renames and before the index transaction. Unpublished temporary files use best-effort cleanup and the existing exclusive recovery. Docker lint `161447Z-11031` and the full native suite `161444Z-10715` passed all 1,330 tests, including no-replace, file lifetime, mixed directories, metadata commit faults and restarts.
- [CI run 50843116617](https://github.com/antoinefink/meguri/actions/runs/50843116617) caught a stale packaging fingerprint in both the server and package smoke jobs. The upload admission change in `server/src/httpapi/mod.rs` changed its length from 29,967 to 30,180 bytes. Cleanroom `161752Z-12137` refreshes the matching length and hash only. Dependencies, browser code, advisory evidence and control paths are unchanged.

## Independent privacy review

Antigravity reviewed the complete candidate files below, including both session records, and classified each as PUBLIC. The integrator checked their whole-file SHA-256 digests again.

```text
124fd97eee27448073b2af4c68a454beac23220c57d79d4a4e50aad36d9a355f  docs/process/provenance/sessions/s-20261221T155514Z-b3224749.json
6ce682f2309246db44a7a8e9ce28005aa88a5b6fe5dee613caa92d3b93f280d0  server/README.md
65ad40ad56bb10d1376d552b7b78a9f4e96b6788dea8f4a60781a634bac21504  server/src/collection/mcp/batch.rs
6399ba7ba885230264fbcffb0533a22d6d9b5da30e384717e082d68ea1016b0b  server/src/collection/mcp/batch/large_tests.rs
f7f05ea16de37bd1db9bb533beb4c340cd0f3a0260a2b333511cebe2c121b6a1  server/src/collection/mcp/management.rs
de0de0d3e0b540945bc01df19632edba0b8e220d0c281b3a8cdef1a494fd9a72  server/src/collection/mcp/management/journal.rs
1c1f9d8f2228d1d15a863edc259245904a5fa4c326ed0163ce6548faf1d4327f  server/src/collection/mcp/management/journal_tests.rs
71b8839ee5a060dc79cf881276dd4782ed854e8ab87e359c591874d563f2d163  server/src/collection/mcp/management/tests.rs
272c56ebb2a4c695fb7350f698bd7db73b1aa8f66d2f86b31c9f30904f47537c  server/src/error.rs
352a4c8f2f670e785d497e270a2abde0db60876639d6e334be4b4e3a37a56aa5  server/src/httpapi/mod.rs
57467d539691304877c3349f19b1bf95fa97a2157c925360acb645d909e3dab9  server/src/httpapi/tests.rs
986eea79f6a6584574d41cbc78474c7721d78dea52aef17d906aae1183cedcc7  server/src/limits.rs
94e7c5ce1d26ef58339aaef6ed7fa572ae190d83fe07f43f1b4f7e2cf422170d  server/src/mcp_service/authority_tests.rs
f09128dd3c3f97cdbd1e7b8e4069673cb286d2b565502428578b1151027a588f  server/src/mcp_service/transport.rs
2c00c09f5b48c1bcf717b18a02b70609433e42c26021ac888d3eaa4e3d595511  server/src/mcp_transport/backend.rs
23123e4a279e16b5af11cccc0e87782fa697767e457053df97e43809a0e637cf  server/src/mcp_transport/descriptors.rs
b80706c56a2ab627a9ea86709968f21a834d278f7965ebdd29db4fcdece2a2dc  server/src/mcp_transport/diagnostics.rs
bf54a64ae33eec26da7085c10763382fc4346c0e04aa95532325ef2fd34da9e2  server/src/mcp_transport/inputs.rs
8620717b1728c7b351a54ab051127a71b2160b0e41bd25b1892032e2a9e91b3c  server/src/mcp_transport/mod.rs
a1964132371d4fa4fe70fa852f4607dfd0777466cf482361d08105291a706d3b  server/src/mcp_transport/tests.rs
ac82a0e80b0802febde01af59bb0452197a32496af33530bc2d9aea9a16f46d0  server/tests/mcp_oauth.rs
c464ce8e63f676ae499b2e47dd470f47251dfe5f5631954d5398962d8961f3cc  specs/servers/meguri-collection-mcp.md
c24df23ba4d7f9ea450800d56231f29c08ae066a6a9794651168561858a2b04e  docs/process/provenance/sessions/s-20261221T154539Z-683f48a6.json
3128ed6d894c58cfe53b396b4b60883c2719583042ea71849efde4e77b0d290d  server/src/mcp_service/management_tests.rs
```
