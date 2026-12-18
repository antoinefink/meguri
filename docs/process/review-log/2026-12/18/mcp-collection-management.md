# Collection MCP management

Started 2026-12-18 at `6986f9e36fe74812b5c3adafdf65020955bc5832`. This is also the batch base. The owner authorized progressive implementation, pull requests and merges. No production deployment or real collection testing.

## Plan and specification

The first five rows below identify the plan, protocol vocabulary, browser and MCP contracts and specification record in f93ddfc41. The independent patterns reviewer and Antigravity read and classified the complete files PUBLIC. Antigravity's earlier read of the draft raised the generated workstation path. The path follows the public operational metadata convention in the existing session ledger. Both reviewers confirmed the final classification. No secret, collection content or user-supplied media was used.

- docs/plans/2026-12-18-1403-feat-mcp-collection-management-plan.md — bba25d52c97e7841a37b0362618265afed61b59cd0b8a635d487a81f1ea1fa2f
- specs/servers/interop-vocab.txt — 4671225f38019602a62ea8fef7773759a5eed59c1145ba4a5dd2b3664a6d9176
- specs/servers/meguri-sync-web.md — 089ec5f94a790e4c8c3c891f9557fcb9b3524e3f333d21af1952cd0157efa60c
- specs/servers/meguri-collection-mcp.md — aca17e4a0931301dfbf731799a8d2ddae1e41ca2fb8ea39be4aac100aa50821b
- docs/process/provenance/sessions/s-20261218T130300Z-89908fb6.json — 50a4dbe933be3ff7ac172a06531d7aca9a1133a33baf68bc7525aad41efcd294

Plan review covered requirements, product fit, feasibility, authorization and destructive changes. The revisions address offline visibility, repeated grades, receipt recovery, retired clients, scoped undo data, empty card removal and native-only execution. Antigravity also challenged broad vocabulary exclusions, management challenges, backup retention and Worker limits.

## Baseline

- Docker cleanroom boundary checks passed in `cleanroom/20261218T130234Z-23466` after building the checkout image.
- Web dependencies installed through `sync-web-deps/20261218T130616Z-26785` after building the web image.
- Before server edits, `sync-server-test/20261218T130841Z-31064` passed all 212 selected MCP cases. Worker native and Wasm checks passed in `sync-cloudflare-check/20261218T130931Z-32956`.
- The integration register still records an inherited failed full gate. No global pass is inferred from focused evidence.

## Implementation records

5256c0e2bcc8fb161197b6289ead6715a40202801d6b9700098a1c6856f86730  s-20261218T130735Z-41c8f47a.json
281f1cef8e31e98497fd09a4941fc4a89d4a138fb33fc1a4208454a13a09143d  s-20261218T130736Z-394eb66f.json
6a61849dbdc2bb40978397beb7a3e5e82701bfe19cd49736be238e8f6b13128d  s-20261218T130737Z-e1cfb166.json
f55af9dde2cddf81038e55491d796e060684d4e753c92bb10809b032b6b37722  s-20261218T130849Z-b8cdf535.json
79e34bb9866eb48c618c4e21c9e0a4fb29af10d8f3741b857096f1a796457f01  s-20261218T130851Z-06079994.json
08487e417a159b0e865e8193f76fe62ac9a36a858e09b09809856fbb64aa2525  s-20261218T130854Z-5b74055a.json
e7f19b4187747552aca48f1d8c8d907584997eb957c5ec3afd106d0e7948fb32  s-20261218T130938Z-8d000c79.json

The session records above were read in full and classified PUBLIC operational metadata by Antigravity. The patterns and parity reviewers independently read subsequent session records, including descriptions and paths, with the same decision. The patterns reviewer read the final contracts and vocabulary for fc9f52433 in full. All three are PUBLIC. Digests below correspond to the committed bytes.

7a5b59fc8bc601b46b5e9a3f401e4a323f450b8f6d757b16a52a5ed1f614dd4e  specs/servers/interop-vocab.txt
a01af9db078838ac36d43cf71ee18341ab343c898a2d2c7680304225a6976201  specs/servers/meguri-sync-web.md
ab5ff06468aaa41d427f1f4cb61e2c124946578d8650c0c3537d354ab1a34ed4  specs/servers/meguri-collection-mcp.md
dc58fc0b1fe995c13f97815ad0d96bd61ef61344f52daf76204709ae5b1429e9  docs/process/provenance/sessions/s-20261218T132003Z-e8977a6f.json
bcea82dbdffbc9e0c5b854052841768627a40d1aad4cc8118e11fe4490a9d0d4  docs/process/provenance/sessions/s-20261218T132005Z-68b04116.json
4f14ae4d1c2800d6d82764c9ee8855a2e1181669f773cdde89374e14475bdbae  docs/process/provenance/sessions/s-20261218T132107Z-bdbb41ca.json
02cf5f328506db855e594d9bb4d6ae43821cb0eb70269bfa69f5b705af59ce52  docs/process/provenance/sessions/s-20261218T132319Z-4dfdcd7a.json
95419ef536be021bd2535b6b1b39d6ec6b8d57b06bd0a4db840d25a4b10613ec  docs/process/provenance/sessions/s-20261218T132320Z-d5d16a37.json
dd7414d634334744dc930ac819f161a256f9267eba489825c0918af29c7db31c  docs/process/provenance/sessions/s-20261218T132321Z-6ab704cd.json
5e5bf679d542d4a83325280165b05c77def7d77c07818464218c7c6ad057b273  docs/process/provenance/sessions/s-20261218T132559Z-051616f8.json
c5b17a155547a19bf8852c0800b4a30da5077e5278d91b50047d7895ade69e4e  docs/process/provenance/sessions/s-20261218T132601Z-e2bd0698.json
7845823f473fe2211c7a2679a249a1fa7ae872b8715ae3d5c7f67836767a1b9a  docs/process/provenance/sessions/s-20261218T132929Z-dbfe4ad7.json
437dcd193a2ae91ba69f1c2e22082b66ab03e8fba2d759bf9997bb48db289212  docs/process/provenance/sessions/s-20261218T132930Z-2d6ca7c8.json
8522e319dad08a6050f5da3ab25c67db1339d202fc1cebd4274e514edf3321c3  docs/process/provenance/sessions/s-20261218T132931Z-2e2ce748.json
95d11a3a96cdea1768c72ebd220ffba229ff3da1ac919242f6b9289e53cd1faf  docs/process/provenance/sessions/s-20261218T132944Z-21b57a8d.json
c880c68b879aa97e6712e3f7836c905ddfbe354904ae054b8d625af6c420c372  docs/process/provenance/sessions/s-20261218T132945Z-25244dd8.json
1566b5dc603c64234842123efc21540e5a866639f5bd6ac59226d4d9970e45f2  docs/process/provenance/sessions/s-20261218T132946Z-a1aa0bfc.json
b0e79d4d38a6dcd827a3fbd7a739011bd58262bcfed5ce8446f6535c3903a465  docs/process/provenance/sessions/s-20261218T132947Z-f921e97d.json
6880fa34b588b966c3500d07a68c2703bb5d545f7cc06f7151de0a6ecac8e6e6  docs/process/provenance/sessions/s-20261218T133101Z-6f2196e8.json
83a92a3c4839595dded48307c12e771539953555b8e854844af3e16d0391ba12  docs/process/provenance/sessions/s-20261218T133102Z-d79d4562.json
127cc81654f6f99043c9c36197f0129d070274e34fb925f217871b5ebd90b7ff  docs/process/provenance/sessions/s-20261218T133103Z-9ab3a27e.json
75bdfd8df3213ab028845050b5d4ba3d311fd4da05bf850d967b822a20bc00af  docs/process/provenance/sessions/s-20261218T133104Z-d08ce60e.json

## Consent and legacy grants

U2 began at 587678faa. The native and Worker reviews covered the whole initial patch and the rights of old and refreshed tokens. Antigravity flagged excessive promises, incomplete challenges, account erasure and response mapping. Native management is separately consented. Worker retains its existing access levels. The original new consent test exhausted the real account limit in a dedicated rerun. The repair uses separate generated accounts. A missing test macro import and stale exact text assertions were repaired before acceptance.

The independent parity and patterns reviews classified these complete public files, including all literals, PUBLIC. Below are the admitted SHA-256 snapshots for 8597f4cbe, 733fbd258 and 7a8b0020e in order. The latest applicable snapshot replaces older map entries.
bb43e49e213be44da9e80157c3d1676d28ee48b6452eb2b8a55f368cc8a9f82e  server/cloudflare/src/authority.rs
5c990c119846121b4f6b7ffd8319e0fad839c2e62f38782adcd07b7d83abd1e0  server/cloudflare/tests/oauth.mjs
6c49358ce5bbd722b99765e3cdfee9473bbbcd04ad1746cd0b51e2bb005bfba4  server/web/src/consent.tsx
a5e5530a55ec9fa630facf8d440380293e62e476ff945d8c4a2f8020ba418c82  server/web/tests/browser/mcp.spec.ts
ab09da0ed88d63fe9e11a3f489d4ec3b2f0591199666dd363d93ce0401f66ea4  server/README.md
45a9b332393c91ca6208501f08c786ed383de24a32ca532e8a16037d225a64b5  server/cloudflare/API.md
8ecb4656a6dbdbcf5037b513355d9e15707dc85efa1cfe37006c9416e2b4f77a  server/cloudflare/tests/oauth.mjs
023515b5fab9cd91db8a9ba8a483630a9910e2e40c8eac00a5ad4832fc78d09b  server/web/src/consent.tsx
f5e21f4f46f169abb8814aee8b24625378b8400c1fdfb21785468f6d7c392543  server/web/tests/browser/mcp.spec.ts

After MG Worker formatting the parity reviewer read all seven full files again and classified them PUBLIC. The only required hash refresh was server/cloudflare/src/authority.rs at 9b79754d569925e3de25462a82b1d52c294bad95434c7c4af23afbbf7ce3940c.

Focused verification through MG used only synthetic accounts. Native MCP and OAuth passed 231 tests in sync-server-test 20261218T133154Z-61825. Worker passed sync-cloudflare-check and 207 tests with one ignored in sync-cloudflare-rust-test 20261218T133038Z-56714. Worker format passed in 20261218T133350Z-68402. Session and trailer checks passed in 20261218T133252Z-64302. Optional native workspace formatting reports differences in both untouched and changed files. No whole-workspace rewrite. Browser verification, similarity and shared gates pending. No acceptance or deployment claimed.

## Collection actions and discovery

The first review point at 754a4fc10 passed GitHub checks including similarity. Browser verification 20261218T133134Z-60322 passed all 107 tests. The later consent cleanup also passed 209 Worker Rust tests with one ignored and all 106 workerd tests in 20261218T134221Z-81250. These results precede the expanded tool registry.

Shared batch base remains 6986f9e36. The initial isolated work began with the following author records. Each integration fix started from its recorded MG receipt and the corresponding reviewed Meguri export.

- U1 inspection started at d77022f25 with session s-20261218T130735Z-41c8f47a. History and statistics started at 679564909 with s-20261218T130737Z-e1cfb166. They integrate in d9c02dada and 98b87de45.
- U3 batch actions and recovery started at 0941b4318 and fb1b8542e. First integrated in 7bbe9c152 and ddf48691c.
- U4 deck, tag and card actions started at 9c79401a4 and 3ca16bb41. First integrated in 72ca9c94a and 1061454bf.
- U5 type and preset authoring started at 587678faa and integrated in 812b9afa7. The integrity and validation group started at 50b6dbe80 and integrated in 8fad0d26f.
- U2 optional operator clients started at a669f74af. The server requires fresh consent on restart, including after restoration. Review covered both built-ins and continued Worker operation.
- U7 safety points started at a34eb4cb3. Offline restoration uses generated accounts in disposable roots.

Antigravity and separate reviewers checked consent, Worker and native grants, raw input validation, read limits, history, deck moves, tags, note generation, type changes, scheduling options, transaction recovery and safety points. Findings included stale graves on repeated deletions, conflicting results across domains, unconsumed plans, missing replay fences, configuration loss, inconsistent malformed data handling, quota leaks, revision checks and interrupted recovery. Tests exercise calls through the service, including grant revocation and receipt recovery.

Initial integration reached 445 of 449 focused native tests. Four failures reproduced in a separate run. Two covered invalid input handling and two concerned test construction. Worker tests reproduced both shared failures. No access controls, limits or assertions were relaxed. The Docker Worker sees shared fixtures in the mounted server source tree.

## Runtime qualification

The recovery group at cd8e7b668 and edf6b504e required checked SQLite integer conversions and a matching live publication before storage. The scanner digest for the combined journal at 0715a1c32 was independently classified PUBLIC by parity (7b54eac46e9414f3407894d8a75070395f2526eb905f2131883de1e11acc51a1) and recorded in 6cb53691c alongside the manual scheduling data guard. Session records are listed below. Synthetic tests only, with disposable roots and generated identities.

- Worker Rust passed 278 tests with one ignored before the expanded runtime check exposed a test database built with NOCASE in place of unicase. The fixture now uses the server schema and collation. All 106 workerd tests passed in 20261218T140641Z-23701. The subsequent input validation update passed 282 Worker tests with one ignored in 20261218T141309Z-37365.
- The 522/523 server result was followed by an isolated reproduction in 20261218T140537Z-21266. The scheduling test used opaque card data. It now checks refusal before exercising a supported input. The following full server run passed 813/816, including that case. Three new deletion and reset tests still found bytes after journal rows were gone. Both crash paths reproduced together in 20261218T141102Z-30641 and the live case also failed in a focused run. Secure deletion now covers every writer. Account purge rebuilds the journal before truncating its write-ahead log.
- The web assessment rejected the added native-only build flags. Independent review verified that excluding those three lines exactly reproduced the previously reviewed build script. The assessment records the revised size and digest in dd5ffa198.
- Antigravity independently reviewed the combined transport, lifecycle and recovery. The structured cross-model adapter returned no usable report. Separate direct Antigravity reviews found the inaccessible first preview revision, ambiguous retries, storage reuse, interrupted restore and snapshot risks. Independent agent reviews covered correctness, security, agent usability, tests, standards and maintenance. Subsequent changes made revision input optional at preview, preserved apply checks, reused card generation, cached descriptors, limited account usage, represented uncertain receipt status separately and bound safety snapshots to the initial media cursor.
- The native runtime advertises 56 operations, including 29 requiring the additional management grant. Worker advertises the 27 shared tools only. The operator guide in server/README.md lists supported modes. No hosted connector refresh, production changes, real collection access or destructive recovery against user data.

## Integration follow-up

The complete checkpoint review log at 5590836e6 was independently read by parity and classified PUBLIC at 7226bd40878b9b6789db7989dd6a3d9c314a5e95b41c9d081365e83dd00d0f43. All new session records and scanner admissions in that checkpoint were verified. The Worker metadata section describes a fresh version 3 installation and the version 2 upgrade.

The operation and recovery work since that checkpoint used these additional implementation records.

- The 558 focused native checks passed in 20261218T141649Z-50836, including both crash paths and the separate live purge. Static session and trailer checks passed in 20261218T141639Z-47206.
- The combined integration at 590802f2a includes the independent cleanroom exports from s-20261218T141157Z-f7fc7238 (startup reconciliation), s-20261218T141159Z-c802e9aa (sync compatibility and rollback bounds) and s-20261218T141426Z-5f970c16 (undo effects). Each used its own recorded base. Final integrated file hashes were reviewed as a whole. The same applies to 328eb6577 (offline recovery), 6a9be6a5f (actual incremental exchange), cec863586 (capability limits and Unicode search), 655195db9 (precompiled admission patterns) and e2c661354 (bounded background expiry from s-20261218T141428Z-c7809285 with assessment update by s-20261218T141910Z-6e16ea18).
- Antigravity found repeated work on the unauthenticated path. The registry now compiles only fixed catalog patterns at initialization and validates string uniqueness in linear expected time. The 105 management and maintenance tests passed in 20261218T142413Z-65897.
- Both protocol versions passed loopback discovery and managed batch creation and deletion with retry. Independent incremental sync observed four card and two note graves and intact siblings. The native run passed 852/853. The only failure reproduced alone because a new test tried to change an immutable role. Its fixture now creates separate accounts, reservations and opaque grants.
- Worker runtime 20261218T141952Z-58891 passed 285 Rust tests (one ignored) and all 106 workerd tests. Browser verification 20261218T141614Z-45684 passed all 107 tests. The browser fixtures check consent UI. The service tests check authority.
- Hosted structural similarity flagged repeated row decoders and checks in three Rust files at 5590836e6. A separate coordinator returned only the implementer coordinates. The fixer re-expressed the affected operations from Meguri specifications, preserved the assertions and added range cases in bc29e81c5. No allowlist entry or gate change.
- The independent follow-up similarity check passed bc29e81c5. The hosted check on the final PR head remains the merge gate. All 74 focused checks passed in 20261218T142633Z-73806 and the corrected restore case passed in 20261218T142714Z-75417. The subsequent native suite passed all 866 cases in 20261218T142804Z-76284. Browser verification with the current assessment passed 107 cases in 20261218T142427Z-66211.
- Antigravity found additional cases involving outbound note and review rows, prepared startup work and aged operator rollback. The changes now use the native decoder for all surviving modified rows in the three outgoing chunk tables. Historical indeterminate rows retain their fences. Only prepared operations use the startup reconciliation budget. An authenticated operator retry may reuse an unexpired, fully verified rollback against the same state and refresh its retention.
- The receipt list projects an oversized result to bounded metadata with an explicit reference to individual readback. Destructive previews reserve provisional safety points. The next capture may reclaim abandoned reservations. Durable promotion precedes recording an intent. Failure after promotion may conservatively leave a durable point. The revised guide records both the account and global quotas.
- After the promotion work, native lint passed in 20261218T143350Z-80110. The next native test build rejected a new startup count read into an unsupported Rust integer type. An independent reviewer also identified a synthetic account identifier that failed admission. The revised Worker check and Rust run passed 285 cases with one ignored in 20261218T143543Z-83751.
- The integration at 39b4ed960 promotes provisional points before committing a destructive change. Commits 5a23def17 and 701676fa1 address the remaining chunk, startup and rollback checks. The independent analysis found potential contention between expiry and preview capture as well as a journal rebuild using default temporary storage. Commit 1a8001291 makes cleanup yield to media work and verifies secure deletion, in-memory temporary storage, write-ahead logging, full synchronization and checkpoint completion. Previews distinguish the plan deadline from durable retention after apply. The test authority now implements promotion. The startup fixture correction at f83419cae restores valid identities and reads the count as a signed SQL integer.
- Antigravity found a split read during safety verification. The change at 88bb5598d reads the reservation and its deadline from the same SQLite snapshot at a single timestamp. The writer still checks promotion again before intent. Acquiring the safety writer during preview verification can contend with apply. It fails closed and never authorizes an unprotected commit.
- Native run 20261218T143704Z-85769 passed 851 of 884. Two functional failures reproduced alone in 20261218T143815Z-92507 and 20261218T143827Z-92907. A handcrafted startup fixture used the initial metadata schema without the account deletion upgrade, causing the per-account recovery check to skip it. The destructive service case assumed the preview deadline and committed retention were identical. The other 31 failures were denied test binary launches while a parallel build was writing the same target. Subsequent server builds and native test jobs ran serially.
- The 33 isolated session and transport cases passed in 20261218T143948Z-95765. The real service now verifies provisional reservation, promotion, exact replay, readback and offline recovery. The restart regression now uses the real provisioning and migration path and checks 1,024 preexisting unresolved rows through two restarts. The independent privacy reviewers read the complete revised test fixtures. The remaining agent-visible limitations and staged coverage are in server/README.md. Real connector refresh is a release check. All collection tests here used generated data.

## Independent privacy follow-up

The parity, review and patterns reviewers classified each new session below as PUBLIC operational metadata after reading all fields. The review log at 754a4fc10 was independently read in full by parity and classified PUBLIC at 332c459d5f7d5edf417265df3204f69e90612a303689bc896c10ed15578169cf.

1f53e21a05614945813103e2ad69848a45ada541be9c6caaf77754a93e7c06ea s-20261218T133607Z-1d23c3a1.json
6ab5fbc5fbf3300612533f049ae2cc81cf3ea0001e988e952d0dfd4a3813ca38 s-20261218T134043Z-0e1144d3.json
360c51ee7ecb1f775ac644b79f6246930997c8cc9271e77c373b8afc928c7d77 s-20261218T134045Z-ea477a8f.json
c3c9edff1a8714fc4d36de35ce1505dfe1186122d9d0af61ec53cd708c9f2fcb s-20261218T134046Z-78fc3eb1.json
db9fc72614a956ade6dd831d69182c902fe2db13823ba7af9c94095e37d0c795 s-20261218T134047Z-6c38284a.json
b7b9143baa1df917bc18282d67ed32be6b5aa841d4d00402b1d736a46d31410b s-20261218T134048Z-88e1a3b8.json
9a9772d959693029e4b355d039276b17e25b685c4b8ce5c9b731cc5beea6ed91 s-20261218T134401Z-62a84c02.json
4616f2cd305f34e7e737dd281595f99ab7e1f9de69c82fdb053809030cd8f3d0 s-20261218T134402Z-45248a88.json
05ce410e8ca8dd24811fb0b6a51714864accac9f019dd51b0d1dd7eb9fdd4833 s-20261218T134403Z-605f2b2e.json
994504f6f3fbc3fbad1aa90df91683c0fe03487a3ca6d82f548ea8a420782159 s-20261218T134405Z-850980f0.json
97a1e0a8b6ac76f4498babf1a9b684cecf850c9cef3028c5e8e1b13e0c1395e2 s-20261218T134406Z-f420e505.json
414b8659269027ab56c70dc2ac5115215fdf315f9899dad3e5f15d83093c0f48 s-20261218T134407Z-973f7f35.json
27cae90b29f2a1e3548a023891f28bded093c1b2ae94d6617598c509f77c4729 s-20261218T134927Z-9a20243f.json
5e32761e5e6db79a6cea2ada6e1ca7310fa098071c2091b96aa6e6828b6b8f38 s-20261218T134929Z-8081e66d.json
72170f2c9cf314eb59fb644c64d8d992386d08567e5a9b5be5a578c93c25183b s-20261218T134930Z-b8f1d9e6.json
5ab311771f7f39c88611b647723e52b1d1a49a033d1399d81d47817b13086236 s-20261218T134931Z-e6b8d424.json
5977039a8314c0f71b03881cae0cc852a07e9c47d3924e141eb69e8c852a6995 s-20261218T134932Z-53d05ef7.json
b81a77ed90231c085bc96a504c843e020c0f846863be56bc542abb887a10b014 s-20261218T140006Z-c7ced7d0.json
c1d1ad8a90d18fc53c67c7fe34d8c50d96378f94ed0e4094f3c6ac2bb3c407c8 s-20261218T140007Z-68e922b0.json
88392bcfcbaab088fcc6a9eccacc667cc04946354b8a8ddfa59c7ca2dab72bdf s-20261218T140008Z-287e3790.json
f60883cb43dc6142480f1efde22a55ab07c0a8edf12f8a365de3be86af49fa90 s-20261218T140010Z-220d16cd.json
2f62efb7c0242cba77430157b383ad9112a76588b5d41642673dd67f472276c2 s-20261218T140011Z-563a4ec5.json
c455f4a752789de34cfa1ca97e440cbee66234e562d8c5b7af5019ba0d5438cf s-20261218T140421Z-3ba69472.json
4477aa5446d75281aa05a1c1e06f213a81ffe0cf129aeb3609ee9965c1ca1548 s-20261218T140422Z-5e7430f5.json
98f006bc0009d5b0b920482aa79bfa6ab5d3645413923924d45cc412da7b265c s-20261218T140423Z-52f23136.json
1082dbd89a119ec89af0e2a6050b9c55f5b2b1c9dae1e7033b77b9c5c278c3e7 s-20261218T140425Z-3e29b171.json
5c66b4606269d54b7872cbbd027d21f814f5137a786ce215931a710c67827130 s-20261218T140426Z-5b673f10.json
3a391ce240b261dd2843ffc2974db3d7ce8c05c177a591a32658659416533592 s-20261218T141157Z-f7fc7238.json
64c83c8530837cc6c52369e335e16dc3b2f8e4f232da068346d6e14d53c562fc s-20261218T141158Z-1f3d85fb.json
62e572e2753603d12872485ec435657f2aa14bf9cb2f07b0c46fd3434a95a2e4 s-20261218T141159Z-c802e9aa.json
93f3698db3ee68fa5c9c30b5765e1522156f177984c08805df915218241fd597 s-20261218T141200Z-54398951.json
82c1fc05e344678a1952be28d637b9a6d1bfea5b121b16cbfa87305a6ebe491c s-20261218T141202Z-7ffb4d39.json
4747ba3d65b5babff9a740f8d62c454706cb703a0b5b91b9347e7143728b9390 s-20261218T141203Z-ad876146.json
0a4a170cac0b7fda27f273d26531f818209316a43b30aa5521a988144f1349a1 s-20261218T141426Z-5f970c16.json
d712fc8e0608541d9835d9ca34e4ad6b74406ba6bd8781b367465231b2694c0c s-20261218T141427Z-fb6655a3.json
b535cb635363492eea783d83aa66df4208549036332b93a7f343391f738cf3c5 s-20261218T141428Z-c7809285.json
081b352dece657f68c3f73cdc7b4d3aac2e91708249a7e6024df49a6f1cb401e s-20261218T141430Z-5bf09068.json
a6efdf21f96b0586a89d796687cb95514933f90f38cb2b2d17a59116d67cf92b s-20261218T141431Z-5e21351f.json
485fc3b2f7e1c0c4405bf21d4b18f8dcc817b513e7325bdc6fb18fc08e2d9575 s-20261218T141908Z-18201207.json
93848adb1fa8387c5891daeafdf0f384604538f6cd4e788019bd6e7783a522a6 s-20261218T141909Z-d3e13a21.json
62dadbec08e1df1d4079646f0ba3878efedf3bebc50e5e1ae1416eee7713ecbd s-20261218T141910Z-6e16ea18.json
ca7959c3b13bb6eafe7630c325d2f5a964fcf51368740628e9c18ed37366cce1 s-20261218T141911Z-fc56be11.json
3d84dadf6d4b3938275ccbdbc118085f1f4f044ca9e4655b0e6ef2fb52b31e04 s-20261218T142512Z-98e56d49.json
f1fd58276d857a2fad1b76f35be6289d3a8d75d5177c64affd54336907fa0282 s-20261218T142514Z-20f0804d.json
2f3e57ccc54d6b81b1297333e94c23611f9fce218704e6406c840c9be443b4ea s-20261218T142515Z-2c7ae416.json
23fa4b6c906d0b4dbb3fd7ab1fc0e89189ed03328630905a4734131e4302628c s-20261218T142516Z-041e67b6.json
cbeaee687e347e4bdea865bf25aaae62f25ebdf830e536fadef0d633cc396ab5 s-20261218T142518Z-fb52c8f5.json
6b16620594d60970de96a88501d463afbc67c5091a9905bb5594ea068b7be852 s-20261218T143203Z-7564edab.json
0288a704408f9f654264d3202d446154ffb17e0d5090cad0213f9eee250ac668 s-20261218T143204Z-4bd168a1.json
011eaad691e53046838b14462a817946a0d0a799e467770a94eb512e1c0a3df5 s-20261218T143503Z-fc257ff9.json
fdf33e4237809d65485d0e0a63852e9c9d394957149222235f98130e5882f64f s-20261218T143504Z-be7e34f7.json
785df291a9b552f031f69b8fabdbca4f654b895fa28d869ae88108e99f82a6dc s-20261218T143830Z-2fa17447.json
b645c85a87fb8046910767cb79f7a762a8e46ec0a2f6b577c44a0d5377d932b0 s-20261218T143833Z-0a33cb9d.json
41dbf86a9df67f6e8e03f706c6a4ff715e6cbe612fc0789ed3b27b4324049e7c s-20261218T143835Z-a538bf05.json

For review continuity the following list includes superseded intermediate revisions. Each hash identifies a complete PUBLIC snapshot reviewed independently by parity, review or patterns before admission. Only the current digest for each path is authorized by the scanner.

7bbe9c152 5c444be10861f19b75e076234d18472e2a82c49a5876cf1d830c6fb98cc2b3e2 server/src/collection/mcp/batch.rs
72ca9c94a d333b0e6d539ca74da7d09aaa70b48214a4050143ca72cee5b65f03ce03e1918 server/src/collection/mcp/organization/tests.rs
812b9afa7 28d4ecc6db14b2985b5101ea3036695e05e87f4a99837d082d778fe96c7515f4 server/src/collection/mcp/authoring/syntax.rs
ddf48691c 091d445c197a528c4aba39ea14f5cd3bd78ec2954f6d9e681166451e94d4ec71 server/src/collection/mcp/management.rs
ddf48691c dee7fa917cd44f88ccbe6086d24bcf629c6cb1327c53c1daf4d25b942a081f70 server/src/collection/mcp/management/images.rs
ddf48691c cae1ef6aa04690ec50a218c5bbbbd6e0713dff9a7cf3d53442b6b45248f2851b server/src/collection/mcp/management/journal.rs
ddf48691c 31fcdbce4858e925fc9cd39335823ecd5411250df22be957a8ac243bc5105e2f server/src/collection/mcp/management/tests.rs
ddf48691c 786a2dc084a8b38a282cd952e6fb8dacd96e0f6da7adf7cba0758ddd1127af93 server/src/mcp_service/management_tests.rs
0d2225e23 478cf56267d6104d1167913d898757ef9ec4cf162f6e12815e7034c22559617a server/cloudflare/API.md
05b0bf27e 093dcd0c89ed5143868eb5c549d2599086b9905e3b5323cac150c75e6eeb551a server/src/collection/mcp/organization/tests.rs
5dea5d813 22d4f896900fdfbef4ca01c1e73870ba10052d4a893dfd901e205802bce86f13 server/README.md
b9cd75294 e86b51d6e5c3ec395f84d50d2c3a0fa6e0f2c0f33ab0241d88662d7f9faa3b6e server/src/collection/mcp/management.rs
b9cd75294 ed173c7a696d991da062f92cbb6b2d9d567ea93610c3e622586959fc3de9aaa1 server/src/collection/mcp/management/images.rs
b9cd75294 9bb64a69df1158f177c32016da21d0782ad6f068182a090f8c78f8637a8bff3e server/src/collection/mcp/management/journal.rs
b9cd75294 7c479dd51e862f47b59f19d4a537aa345db7f807fb94959880280fe747031919 server/src/collection/mcp/management/tests.rs
98b87de45 7de9a92d6105c4b2e4ccc157e4427856ba5dad17611605c6e54bec1574811b1b server/cloudflare/tests/oauth.mjs
98b87de45 9160111738a3d1bf612f5c3646785c3b5cca7daae60cbaf618311ac8c3baa166 server/src/collection/mcp/read_registry.rs
bf6cae3fb 6241acc093cd82a6de2b1681aab483c005ea63c9ba5853873e6901b219007903 server/src/collection/mcp/management/journal.rs
bf6cae3fb 51c05ab654a75ac71e81cfdd0bcff7e138c6130ceb99ec78448bc4dd152f9916 server/src/collection/mcp/management/journal_tests.rs
3108aa03d 4b781f04d3525a88db25420ce41b7a1853f2f3fe6ecd242e539e5ecbe42fa73a server/src/collection/mcp/management.rs
3108aa03d 8e2a7f49253c7643977d291f8f4c2cbbfb3e783ba9233a4174826b11cd62c944 server/src/mcp_service/management_tests.rs
90eef2674 39c3fecc212ffa972e15be09479c8604d8bfc4e7339d7b9a5b135563b730cdce server/src/collection/mcp/organization/tests.rs
8048de0e2 dd1410c6c89a6eb5c5eb8217b95a2d67327fe2b95ca44d988d1e9b174e6671f8 server/src/collection/mcp/integrity.rs
74cc12efc 11bbee87fe4b7005d1b43e148113864d77e01cc42fdc20de5d72fb8b828a42ea server/src/collection/mcp/organization/tests.rs
b677472bb 6b55908759b50e31418776453a3632430eaedca0be2d4836c7efccfb631fb095 server/src/collection/mcp/management.rs
b677472bb 9ff67981ae8437df828782fb4489a375270da92e7fdaaa063b2368995bf0c5a1 server/src/collection/mcp/management/tests.rs
b677472bb 639335f000d4c2256a19281a69952ae6b46c9382c6c117e3b99630ce056cf92b server/src/mcp_service/management.rs
e53d3355e 2ed7ca0495512a3326b3f2558baabc536465018692ec3598e97dcd915ba5e739 server/src/collection/mcp/integrity.rs
e53d3355e dc8515a0b48b50eba41a626a5ee745ccd38c2ed8c40cc681760d012c48f095f3 server/src/collection/mcp/management/images.rs
e53d3355e 704eb333018c07f0d3f33ed13ba0fb4be962699fc8dc3043fad60c4a21d530e8 server/src/collection/mcp/organization/tests.rs
cd8e7b668 ff212bf4e90dadf5d87870057c73d39e891663c87f6560e8be2f5ab28c210a12 server/src/collection/mcp/management.rs
cd8e7b668 86f1b10737599cdeb403e6a85894ff8e5334ccc89d513353ea4b22ce6cb61d70 server/src/collection/mcp/management/journal.rs
cd8e7b668 cd22e15f652c1c91407abaa3083eaf1dfb98efd81c1acbbb372e5f1a73ed881b server/src/collection/mcp/management/journal_tests.rs
cd8e7b668 c072d505a14c33de13e5be3b06b6172f591051e124dc89be3dc7365cfe859bed server/src/collection/mcp/management/tests.rs
cd8e7b668 70eaf89d1143468f7a3f9ead9c82e7ad5d0bb232be23e20695a2781c7b3a0241 server/src/mcp_service/management.rs
cd8e7b668 8431aa9197f7b152734e86d7c2efb3e0668180527f8056634f0f28f48551c9d2 server/src/mcp_service/management_tests.rs
edf6b504e 63a2386e03bd087caf45260d351f10ab837cce1587ff1f34076cbb5c5ff7790f server/src/mcp_service/management_tests.rs
6cb53691c 302ffa457dfacaf95331789f15723b2c0462ba51c268244a737e93722ec75dae server/src/collection/mcp/manual.rs
ed9235a43 6a4d37385200e0af2d1bdf3bfeb194c30583b405ddbebf8e28b8fa2b23c84956 server/cloudflare/examples/fixtures.rs
ed9235a43 c1bdd867ef5ad171975cbec24af2bbf71ea4c606c5c5a1fcfd3d7b73130207bb server/cloudflare/tests/oauth.mjs
ed9235a43 340cff6415d66d766af1a6467ede808d12e1a176cf9ed34ba9ada84133365b73 server/src/collection/mcp/integrity.rs
a1483f1e8 516be3208823949fcb1deef4b5144040e620aebdfdc6714f49beea3658fe22f1 server/src/collection/mcp/management/journal.rs
d6c4cbfae dde43d0bbbed281cb2025553f1b65971e42bf57d3804046d9f2699fd2b52e95e server/src/collection/mcp/authoring/syntax.rs
2963c71bb bfc433a1c051fb5ee78640f6aecb8421faa87d180f82fc08ed286d2544e4bf7f server/src/mcp_service/management_tests.rs
a7074a362 b0d45a975c490abb1c5df5471b2970169dd9e037398e1ddfb1370de3f3cc1a78 server/src/collection/mcp/management.rs
a7074a362 57ad26f79f7dbaafe9923c32febbd59e18e3f1c56c5eb4a5e8ec46358888100f server/src/collection/mcp/management/tests.rs
a7074a362 e275ae5220858f602bcfb280e0d30d056d987c0418097901223b158b7a0592bc server/src/collection/mcp/read_registry.rs
a7074a362 ee9089841ceb0e34e6815f697d888991795c4ef3bb058eee46ddbd59b3623b26 server/src/mcp_service/management.rs
2f7b691b8 09101063554abbf955546466059ea11b11fe50d0c4b725883afadcb76f940119 server/src/collection/mcp/safety/tests.rs
2f7b691b8 c5e9931819abd282b13175258ba2536ac3a9de31419597021c43ade56103ab59 server/src/mcp_service/management.rs
ffe1677d4 a433b64d8e510b16c9ac542999e0e2524fcb00f03d47575ee903fa35790bbd32 server/src/collection/mcp/management.rs
ffe1677d4 205e3f7550bd5bb19770cb395dc0eb7d09c578814991f359689718e98f289941 server/src/collection/mcp/management/tests.rs
f3bad0d64 8d6e1c8921872fa7160ff33d49afa944738a96e45142685a97cbb4c44d08a337 server/src/collection/mcp/safety/tests.rs
f3bad0d64 dd04a419bdf8dd78598db046e4ae9c13a6c720ef75df24f4ef8f72ba6f160e23 server/src/mcp_service/management.rs
81945e6ed 698689f3cdde67d13d2e285ce10b433c7846fad3f72253d10412fbacc3b08ba5 server/README.md
dd5ffa198 8c9c9b08b3b09d6ac115cca1fed742b8ff6680c2b1a6e01a09c3f3c4dd5d130c server/web/scripts/audit-assessment.json
6afafbd74 ba553496abe0ba23a5247411d068938ba9740cdc47f4ea42024bce8374a32ae2 server/src/collection/mcp/management/journal.rs
cec863586 d848b4cb35517e514754a4048bb74c632bfd5ba1f3cba39071e7b4c754e6257d server/src/collection/mcp/read_registry.rs
328eb6577 2adcd2af1c6786e1cf39175c8086b44426d8a92ae69f6eb97531e4721c099313 server/src/collection/mcp/safety/recovery.rs
328eb6577 cf736aae13f809982b1495c69b4d969e6dbd13dfbd431620648ea73b30cc28d1 server/src/collection/mcp/safety/tests.rs
6a9be6a5f 40f0984b4fa6f2afba8f85fbafc11bc0424e5eea032bc13085a0440ca0e72c98 server/tests/mcp_oauth.rs
590802f2a f6581da1345930da97e488a4cdda68fa17d07f9808e498a0f2420618ec9b137d server/src/collection/mcp/management.rs
590802f2a f7a3148670c91de93c7506a7df1a2443babd48c71e76930b022cf98ccb09d79d server/src/collection/mcp/management/images.rs
590802f2a 9900a749476b7475c09aed6e6857fc921d706b46180d08de6cda21f10cfbf39f server/src/collection/mcp/management/tests.rs
590802f2a 64e6b169bb3201a71b7863c39bcc3b82edd4b7f49dc004e24ed47248e7635a97 server/src/mcp_service/management_tests.rs
590802f2a 8ec71c0a9143e4e2a55d8c77a1e3963ae4bc2260867e74ec5820170d689d4375 server/src/mcp_service/management_tests/startup.rs
655195db9 85f0b9e2fef681b0b981b8050db3119c7b8dc36e053280a8890509ed0a4351a1 server/src/collection/mcp/management.rs
655195db9 a1bdc27c7b0afa0e791258c9c8b280f96bd02be7eff1f8326c2fe53dc9759467 server/src/collection/mcp/management/tests.rs
e2c661354 15bcb1a71a7ac22208b79ddf1c06b17e9d0157a4fa92e47afdf4e52bbe323ce7 server/src/httpapi/mod.rs
e2c661354 15fa7f19dda034fc1f4c157aec802ac9aeada105962a110037e5154b16a2414b server/web/scripts/audit-assessment.json
bc29e81c5 3d615972a8d57ba228c00b2b3a6521fbd7fd3e39e801e066c1a591e188d9fa70 server/src/collection/mcp/manual.rs
bc29e81c5 0d091f3bca4349a474c1756fc44661280892db6a09b86a33a2b4d9d636216e6d server/src/mcp_service/management_tests.rs
d81fad0f8 74ec594ac170e3f54ed301c1c3d6b68d573875f3c012482c4ea35d2105ca194e server/src/collection/mcp/safety/tests.rs
9e8711886 728d8f84bf218b8aab87465aec01c8ef414e323732d38d88dc1c0d86bc1defc8 server/src/mcp_service/management.rs
222510d86 f69b74560fab4874a4f1b0d7c9ce5b141843df1dade3847462793315132a09c9 server/README.md
39b4ed960 8535ce97f66b2f220fd5ba27eee2e5d4d8ecd73946d034526cfd5392cdeb280a server/src/collection/mcp/management.rs
39b4ed960 6149e8258aef5a404a9d6fee7c9a886789160844821219a0f68e383bce5f39ae server/src/collection/mcp/safety/provisional_tests.rs
5a23def17 367532383fd44de9dd6e9173c529524678734d106ad367a5547f46189f166fab server/src/collection/mcp/management/images.rs
5a23def17 3f9bf88e314256e46685535fbe9b6fb8138deabb846ab4c06a962f530a207242 server/src/collection/mcp/management/startup_tests.rs
5a23def17 e00c94e03966f8f21e3c270b415cf841b4ef59e94c37d8bb15d7d02c71f20e89 server/src/collection/mcp/management/tests.rs
701676fa1 cd7f3c8f1260079428e4c8de179613336c666707910fccceb7e235a001e5a60d server/src/collection/mcp/safety/tests.rs
1a8001291 6945137358af8bfa9cea750a80728ad9f3180ba47f048710c8a4f991b3cfe802 server/src/collection/mcp/management.rs
1a8001291 7dba2fb8928ca247c198e2098291301153b52af629d4bd9a0cb1c265cc218c24 server/src/collection/mcp/management/journal.rs
1a8001291 b426eae5937cc4b07e2d1656e4f5dad738871de1bf51366c066feb96aa782cf0 server/src/collection/mcp/management/tests.rs
f83419cae 980a61660442512e4fdaee033df0e8f1dc3387e63068c8509069f434bb7bebeb server/src/collection/mcp/management/startup_tests.rs
e73580620 28e6c711a0be856e57922d65a5ba166fb196c939e80b0da89e38671d5e995f99 server/src/mcp_service/management_tests.rs
665d8b6ea 35496db6a1d5f0f73020c520a037f405d780b8af89cd45318a160d3c448516fb server/src/collection/mcp/management/startup_tests.rs
665d8b6ea 8fcf6e23eb8318cdd223ba27c90a25a1b4ade4ac7ab8a3f0b27f264592eda217 server/src/mcp_service/management_tests/startup.rs
