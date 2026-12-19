# Large collections in Meguri MCP

Started 2026-12-19 on `0894b2f4ae69b321e62c1add1531f5b968810105`. The branch uses the native Meguri Sync endpoint. All collection tests use generated accounts or disposable files. The inherited full application gate remains failed as recorded in [verification status](../../../verification-status.md). This server work has no dependency on those app failures.

## Contract and history

Antigravity reviewed the contract and identified ambiguities about paging, Worker limits and memory handling. M16 records the native exceptions and the bounds on search and combined actions. The final complete specification and initial session records passed independent public-content review.

The cleanroom boundary probe passed in `20261219T151146Z-99880`. The initial MCP selection passed 627 tests in `sync-server-test/20261219T151331Z-1802`.

History work started at `e68d33e0d`. The initial isolated export `20261219T151533Z-3596` failed to compile because the SQLite decoder did not support usize. Fixer export `20261219T152414Z-5219` added checked conversion and scoped the outer SQL deadline and instruction guard to the native scan tools. Antigravity reviewed the history code and the adapter changes. The focused run `sync-server-test/20261219T152747Z-5712` passed 31 cases including 23,000 cards with 600,006 review events, adapter admission, revocation and sparse history seeking.

## Privacy evidence

Antigravity read the following complete candidates, including literals and paths, and classified each PUBLIC. The digests identify the exact snapshots reviewed for the contract and history commits. Later reviewed revisions supersede earlier ones.

```
800513a79345ad7947752a7bb5d0b0735de57bc5ab3aa55c268f9c848f69cfb1  specs/servers/meguri-collection-mcp.md
6584c0ee28e0c66f7d482faca4c5335dbdb189be3ff2d1b2a21e2647e418b25c  docs/process/provenance/sessions/s-20261219T151130Z-383dc922.json
b3d22cdcea72a41651a83e1889e1a7a8f512c73d2afe0285d102bb728a925921  docs/process/provenance/sessions/s-20261219T151513Z-0857ec39.json
b9d8bde6a6c6de0b8f1bde346b91c4b5915b9e96437513ef24b2bffd47ebadbc  docs/process/provenance/sessions/s-20261219T152310Z-7457bb87.json
93aa36dbc6808963de651f53fbea4f71291d21e10c9c1a78267bca3e0c329613  server/src/collection/mcp/history.rs
09c666cbb4c7215c4732e578cbecad9f2d8d461b894130d39c6ab5470f4bb43b  server/src/collection/mcp/history/native_tests.rs
739129529831ef6d2414bfb4196777a255a9f518bf76df6d6f44730781deb67f  server/src/collection/mcp/inspect.rs
f726ae90992b9c701b28b91cfa68a461e99a9138f8adbfdf2b91b83c1a14332d  server/src/collection/mcp/mod.rs
```

## Native search and management

The large-collection unit started at `558ced8eb`. The filtered implementation and scale-test exports were `20261219T151225Z-802` and `20261219T153227Z-6832`. The subsequent fixer sessions integrated both with the history unit. The native registry adds three reads and one preview tool. The Worker retains the shared structured predicates and its existing history limits.

Antigravity reviewed the complete public candidates. A separate cleanroom review (`20261219T155304Z-11382`) identified a combined membership limit during disjoint rebuilds, a remaining full-copy undo path, and missing scheduling losses. The fixes cover up to 5,000 gathered cards plus released members, dependency checks on scoped undo, and both aggregate and per-action disclosures. Temporary journaling remains on private staging. A destructive preview requires a complete safety copy. A partial database cannot serve as one.

Other review changes addressed the numeric and NULL SQL semantics, collection day rollover, tag membership, compact page size accounting, invalid history storage classes, filtered deck membership validation, repeated deck reads and preservation of unknown card and deck data. The workload estimator reports fixed-stability assumptions. Search selectors use the preview clock, check exact identities and reject an equal-count substitution. IDs and content are generated in all test collections.

At integration, compiler and lint checks found a SQLite callback type error, a test byte type mismatch, an ownership error on a borrowed deck and adjacent conditionals. After repairs the focused run passed 677 of 683 tests. The six remaining failures were the zero-match due counters, non-text data fallback, an outdated move refusal, stale registry and history limit expectations and the rebuild update sequence number in a new fixture. The large dispatcher tests passed in that run, including 800 tagged notes and 900 due changes with exactly 30 per day, unchanged prior history, idempotency and stale-set refusal.

The fixes passed all 1,038 native tests in `sync-server-test/20261219T161533Z-22556`, including native HTTP discovery on both revisions, long history, 5,000 disjoint filtered members, rollback, undo, authority and restart tests. Server lint passed in `20261219T161530Z-22247`. Worker Rust tests passed in `20261219T161535Z-22897` (317 passed and one ignored). Hosted Linux similarity remains the PR gate.

Antigravity classified these additional complete files PUBLIC. The orchestrator matched the checked-out bytes against the SHA-256 receipts before admission.

```
6584c0ee28e0c66f7d482faca4c5335dbdb189be3ff2d1b2a21e2647e418b25c  docs/process/provenance/sessions/s-20261219T151130Z-383dc922.json
b3d22cdcea72a41651a83e1889e1a7a8f512c73d2afe0285d102bb728a925921  docs/process/provenance/sessions/s-20261219T151513Z-0857ec39.json
b9d8bde6a6c6de0b8f1bde346b91c4b5915b9e96437513ef24b2bffd47ebadbc  docs/process/provenance/sessions/s-20261219T152310Z-7457bb87.json
45f32edd4653559dc140268ac405395c6110c4b1f0767425aac088337a02e229  docs/process/provenance/sessions/s-20261219T153207Z-8a364ff1.json
7515ee648032b9e4226503ea2c8d69bc73318b7a0d1987d9ae9c68afcd2219ff  docs/process/provenance/sessions/s-20261219T153725Z-51d6b91b.json
42772d68f6c3aaa92cbe5723c7b965583eb7d2abcba228ca3d965800e5a35f67  docs/process/provenance/sessions/s-20261219T153726Z-c061901b.json
711deb1dd36b733020030737ee4213148ba5148d4ff9dfe6392d05aaa2038348  docs/process/provenance/sessions/s-20261219T155539Z-48bd93d4.json
607ebe1eb272c18a4a1dfe3f4719c06843b0c17f0eec887645e68f9af42873da  docs/process/provenance/sessions/s-20261219T155840Z-1a0226d0.json
68f0334ff7c38405f0da5fd641553ee2f7f0aa7ceefc05522a697c6e782fa4cf  docs/process/provenance/sessions/s-20261219T160222Z-b9ea0aab.json
fb94a59760c7a47c2f2224fd8cdf3f0d22786f79b2969d081c6be9d83364241d  server/Cargo.toml
002525d27f920f107892effea2b59d95a697530e81e3f75eec6bb7b1b27304a2  server/DEPENDENCIES.md
4dfe7e7ae30ca8cecf8f0af5842d1563be81d89082853f6576b42c99c9ca79e8  server/README.md
56438e98eeac526e861ab4080944fd8b89cb8365f0f3f444946f20a6e0505acc  server/cloudflare/Cargo.toml
c5e131bf6913037b80b8970556628e175ff590b125dc322270236682b0688837  server/src/collection/mcp/batch.rs
2ca429d53c23f7bd376244fc4088adec9d08cdcbb42fbf68ebf82a1716f9a7dd  server/src/collection/mcp/card_search.rs
481729af7d7dd9fde605dae3860959a643ecec589b357b9d385b0ba9e99edc0e  server/src/collection/mcp/card_search/advanced.rs
03deebaa2755029d24c4ff29c043e184216eab72b0a57f2ba6e4590e2257d9b8  server/src/collection/mcp/card_search/advanced/tests.rs
025344cd92552e1afe0043d499f74bc0f3b88c63281d4d8f8685287f4ccc3ec4  server/src/collection/mcp/history.rs
e1579925924dde2ef513e8d508aac197bf06707f7e83af4a5075dcf2466dec99  server/src/collection/mcp/history/native_tests.rs
291c239e5335d9b0ba4a854ef76e7f1c386a046d439e34020de3729f51a902d5  server/src/collection/mcp/inspect.rs
09fd3ad2a2ee4d6370c75ba64d7871d3adda384eba6c042dde3624cdc6a34c7d  server/src/collection/mcp/management.rs
8fa6c6d2b449d9dc44a1653fe42f20febc258b87d718c377f6aac43a5c0eb5e6  server/src/collection/mcp/management/images.rs
6d9547b748c74cdb0206617bd23a23f0f40c825f258d8800d966ea65b7bda07e  server/src/collection/mcp/management/journal.rs
9e317a3af847076a9d8fc71373426d39a42c81cf1686950a8c6bc272179cbcd9  server/src/collection/mcp/management/projection.rs
60a137224c916189381b4ae8b7c743f6eea77591cbafd7ed8770ba9111ddb31a  server/src/collection/mcp/management/selection.rs
59e0d427fca97ab2e506e21c19e11bc8011f55be01953dba0bf6aaf0d4bb03f1  server/src/collection/mcp/management/selection_regressions.rs
3241748f1991d84d971ff6ce18e3e1baa5e89f4bc68c9a1646f0a53c29ad3684  server/src/collection/mcp/management/targeted.rs
2826e1ef4f008bed1785c46eeddf5dde8a3f7198a72b28b809ed645c13a27346  server/src/collection/mcp/management/targeted_regressions.rs
f646d7cb6e428138884f4ff27ae3a09e641514211652fe25fb91e878260e07be  server/src/collection/mcp/management/targeted_tests.rs
5e46d015b1a815599a1380e958439c032e5f1cd3c0063e1ac5c5d955de296eff  server/src/collection/mcp/management/tracking.rs
c2d2c49e65e2534b4701eb28e9e00c9e1a3833ca7440a44f678f344e95229973  server/src/collection/mcp/management/tracking_regressions.rs
7e6094523f93dab8ec354dd4cf642a973ea4b943867b27c92021e00682314cd9  server/src/collection/mcp/manual.rs
c9fbd92b833f9e6986ed15295bfa78c71fab9a3a42e1abea5b1bc2aaea8e1d17  server/src/collection/mcp/mod.rs
d98bb75a94613d1f35a224d6f1f834cb4ac2eedd97a7df91540ef8d4807bcf3a  server/src/collection/mcp/organization.rs
f804ebc7f988197e5559d3b306d8bc7afb818cbba5e5c02f74feda5bc364888f  server/src/collection/mcp/organization/cards.rs
b1fd98ce135ff26be58638f4b6a272eb6fb167d22fa8e108fd1c65ddfcb85ca4  server/src/collection/mcp/organization/decks.rs
292a616ce8a354dac00d731f9ae9fe5dd15508c56a7a4748f03dc07f820df00b  server/src/collection/mcp/organization/tests.rs
56650c20b02fd6abfa3f05c530cbfd422ff469449876131d043bee61ed302f6e  server/src/collection/mcp/read_registry.rs
19ca39f1e183d09d164998f27d631dd5071a6afcac121518cb9d10f9526ad6e9  server/src/collection/mcp/safety.rs
58e9a1716f5944ff67d0b5aa8b1a80d3eea27314d5b27a444726229b864b3ac9  server/src/collection/mcp/tests/read_group.rs
b043dd78e28eafe1e1e8517b1efa7f9e8f179d0cbc8f9241914f51db44374409  server/src/collection/mcp/write.rs
838de972214f81b8c617885540505f06633d7eedbff43b664234b444d1fbb16d  server/src/error.rs
00c9557ff8886744a9595dcc1ce1e63b85b1d8abd0411b95f0e43fbcfd4a77ec  server/src/mcp_service/management.rs
24d233ef5affab34572dbf15403f575cf00737e4e6a711f8bae5273604093174  server/src/mcp_service/management_tests.rs
9fbf66348a9f9cd5202bba61e0acec7269fe95d50972f1da1640d30aa5349262  server/src/mcp_service/management_tests/collection_scale.rs
1187a63f3025f9c7407a83af444d33e4e630b912c340f14385a2a7389fba2ed9  server/src/mcp_service/transport.rs
18fb75479ebba903783a8aa43ed871eeeb7b8f6d00e4ccd5c8f2b4f891cdb0cc  server/src/mcp_transport/descriptors.rs
7ba330902bf9c65ff69074544594a3ca42185a695e6ad13dfed94e54979b4c89  server/src/mcp_transport/failure.rs
eda46b2b730e24a3e3ad6eb4dd0fbe91efc0e5b8535ea1f39eff8f68d99cd177  server/src/mcp_transport/management_tests.rs
a4d92e7bf70cd4481fded1456aa9baa911b7f62fc641af7150f0070308f9abf5  server/src/mcp_transport/mcp_read_fixture.rs
d9e470f5f74070af38cfcb1d112d7849ad42b0ddef032d63b8f8ed0a938d2557  server/src/mcp_transport/tests.rs
609a434fc60a7dbf990253f978cd5585f8f3779ac00b013b84c0ec0bc691a85a  server/tests/support/mcp_read_group.rs
```

## Follow-up review

Review after `26f5db2dd` found edge cases in search validation and timing. Empty searches now validate the destination, tags and due arguments without writing. Original due units follow the home schedule. Descendant probes no longer select unrelated tags. An unchanged, empty rebuild leaves collection stamps unchanged. Generated tests verify that membership changes still sync.

The native MCP run `20261219T162531Z-29152` passed 696 tests and lint passed in `20261219T162530Z-28832`. The Worker runtime run `20261219T161704Z-24067` passed all 107 cases. Static verification `20261219T162207Z-26101` passed six checks. The pin inventory `20261219T162212Z-26914` listed 126 warnings outside this diff.

The first hosted similarity scan flagged a structural run in the generated organization tests. The cleanroom fixture revision shares a schedule assertion and groups setup by eligibility, preserving all expected rows and values. The similarity gate and allowlist are unchanged. The hosted check passed on `c7700a10c`.

PR review tightened page cursors, budget and expiry checks, opaque card data preservation, enum validation, stored filtered terms, preview envelopes and the small recovery capture. Compact native results retain M16's shared revision. P6 and P7 tests distinguish stored binary32 values from decimal thresholds. The current schedule determines S1 eligibility and P4 uses original due when present. Workload simulation uses calendar offsets separately.

The combined server run `20261219T164241Z-35877` passed 1,066 cases, lint passed in `20261219T164241Z-35824` and Worker Rust run `20261219T164238Z-35514` passed 318 cases with one ignored. Antigravity then identified a missing history dependency for quoted rated expressions. Export `20261219T164715Z-37508` includes the same witnesses for both spellings and tests positive and negated quoted forms.

The quoted search run `20261219T164823Z-38012` passed all 1,066 cases. Export `20261219T165218Z-39553` dropped two synthetic test comments and renamed one test after a privacy check flagged those lines. The entire revised test file passed `private scan-outputs` in `20261219T165303Z-39962` without a new admission.

The following complete revisions received independent Antigravity PUBLIC review. Each SHA-256 identifies the bytes admitted in this revision.

```
edc9c1a71e15d038661ebf48af069c27be54a9209fdc0643d94f36eeed3e1391  server/src/collection/mcp/organization/decks.rs
860e69e5c445ee2c8e488f7db69eeab3bb60e44fac3f8c76d75560f3eb059790  server/src/collection/mcp/organization/tests.rs
6efe4962c07193934050be47254dd71654af00300594220aad8da562d42ccab4  server/README.md
f7b5f701c32fa791b3791d1624a61a18b0f658e19a4e91d5522fc601699af9f2  server/src/collection/mcp/card_search.rs
8477c12d9b6647a2638a8c703aa71d53bfe8bcc7520e52031f65338b19546ba1  server/src/collection/mcp/card_search/advanced.rs
6fe39a393a1ecf1fdc3039dbfcb617b5fb1ae00b2ff60977d6c463dd2549ab92  server/src/collection/mcp/card_search/advanced/tests.rs
906de4718fa4f8f8db8c69cd97d3049d6d8b09233f276a34e34605d228bc9f32  server/src/collection/mcp/inspect.rs
b9ef0cd624597c5e12658e497f68462962f5e4277e02e7c89886d72920debfa6  server/src/collection/mcp/management.rs
0454f99e996d1969f9ed6cd845f4c93ee945809edb50d80d04877d27e8c5bdfe  server/src/collection/mcp/management/projection.rs
20acc07686d7a34bf4106db39224831ca690ed318e37410fff3caee767134670  server/src/collection/mcp/management/projection/tests.rs
667b0c763c30652abb086a2074f6364bfef021f0960f8799f071a3923f9f4b5b  server/src/collection/mcp/management/selection.rs
fd7658c4fc02fd45b02ed249a7a6d455a42813d8b6e3dd7b05c95ddf95aa60ab  server/src/collection/mcp/management/selection_regressions.rs
e5290c8e77a65ff12facdeaec1b829bf8eb9042617302bb428b1f97645fb67b6  server/src/collection/mcp/management/targeted.rs
35ffdf9d42ea97c55272d7c3f6f5c5f641e49a79522ecd2d4eae4c56bb9a935b  server/src/collection/mcp/management/targeted_regressions.rs
f6bfc6e00f5a473f2b51eeef7d1415a7d9c8904c81555a7af757e55ea4722572  server/src/collection/mcp/management/tests.rs
f7a2c3941fe7e4b2a65d1458c20f0fb0d6fc1a88ff3f26b4dd02f3fc8a5c82c4  server/src/collection/mcp/manual.rs
a23a1f290ec3bc5ab1b132ab629e679e63798af8dd7748c5a499a26b44d9030c  server/src/collection/mcp/organization.rs
37dd942099ff2fbf5b54ca0c2cfc5f8dad1029f578c37f29d28b3f8a210c1784  server/src/collection/mcp/organization/cards.rs
3ecec4fb6549f30d43f58a4bf976cb71154f1665360eb0f27a9b42ed8d50f44a  server/src/collection/mcp/organization/decks.rs
e998578f04cda9dfdc811f52a92772c2ad87c1714fce4071f430e45abc37e946  server/src/collection/mcp/organization/tests.rs
43f32ee86a85953edb384a168f4ae62ac5ff96a262e638127e24a6d8386bc98e  server/src/collection/mcp/safety.rs
8ca0af4c9ba030e15ffda9cf33525fd1b0dbcfc3ad354b21f1827582cfa12022  server/src/collection/mcp/safety/tests.rs
4a2ec35ea79733c4715d157a719777fa6277a32d1dfa88c0c7b3b8da885e6769  server/src/collection/mcp/write.rs
1845ac3dd56d85815a17b79a7029b9cad7f93d8fd3b8fccb8af47cad8b338730  server/src/mcp_service/management.rs
```
