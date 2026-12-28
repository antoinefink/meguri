# Web study on the Docker server

Start `cc7ded12d` on 2026-12-24. The [technical trial](web-study-trial.md) records the source archive, SHA-256, measurements, initial independent reviews and the approved choice of A. The owner supplied the archive directly. Request that exact version from the owner for the prototype, screen references and interactive states. The [plan](../../../../plans/2026-12-24-1429-feat-web-study-plan.md) and [W14](../../../../../specs/servers/meguri-sync-web.md#w14-online-study) describe the product and protocol. The owner's later instruction limits delivery to a single ready PR. The governing changes precede implementation in commit order in that PR. No merge or deployment.

## Scope and review

- Shared scheduler and storage reads. The Docker server opens its existing collection, borrows typed reads and publishes under its existing per-account barrier. A separate SQLite journal reconciles uncertain writes. No change to collection layout. Cloudflare serves the shell but advertises no study support.
- Rendering and browser isolation. Fixed sandbox document, per-card script lifetime, explicit link confirmation, current-card media checks and keyboard handoff. Chromium exercised cross-origin frame navigation under the parent document's frame policy. The sandbox alone does not establish that result. Other browser engines were not exercised.
- Study, deck pages, history and Browse. Check original content and scheduling under the writer. Keep confirmed session totals. Preserve review side on edits and bind note deletion to the displayed revision and siblings. Invalidate undo at history delivery or snapshot selection.
- Review included Antigravity on the plan, contract and disposable trial, then independent source reviews of packaging, scheduling, Browse, template isolation, publication, UI and resume. Review corrections included preserving caller cancellation, keeping the queue and load balancer through publication and reads, handling loss of acknowledgement, restoring graves on redo, preventing stale action retries and sizing review controls to the viewport.
- Reference comparison used synthetic Chromium views on desktop and phone, light and dark. Content, counts, fonts supplied by the card and browser font metrics vary. The shared account header retains the existing compact account controls and wraps navigation where its target widths require it. The PR contains the sixteen real-server captures for Study, deck, question and answer.

## Verification

Focused MG receipts are local to the worktree. The [full integration register](../../../verification-status.md) remains failed on its inherited baseline.

- Typed storage reads and cancellation, core-test `20261224T143525Z-34769`. Core lint `20261224T151307Z-86223`.
- HTTP and headers, sync-server-test `20261224T143328Z-32172`. Worker support and disabled routes, sync-cloudflare-test `20261224T144809Z-51827`, sync-cloudflare-format `20261224T150623Z-78526`.
- The browser checks use the Docker network fixture and synthetic credentials only. The real journey synchronizes the collection, studies a card, undoes and redoes it, downloads the changed card and review, then checks for duplicates on the next round.
- Server study and Browse tests including publication and recovery, sync-server-test `20261224T154659Z-41829` (121 passed). Four earlier history fixtures omitted the now-required generation. They supply the same generation as their displayed contents. Package context and hash validation, selftest `20261224T154604Z-40496` (8 passed).
- Worker verification, sync-cloudflare-test `20261224T154140Z-35796` (115 integration cases passed). Study stays off there. No Worker deployment or CPU measurements.
- The production frame moved from 12.17 MB to 204 KB before compression. The parent loads the separate math payload on demand and validates its digest. The package check allows only that hash-named JSON asset. A package smoke failure on the old Collection landing expectation prompted a check of Study followed by a visit to Collection.
- Isolated runs reproduced a settings retry lost to a successful concurrent refresh. They also showed the custom test clearing the simulated failure before the first resume and menu tests omitting visible shortcuts from accessible names. The custom test now waits for the failed recovery. The review keeps the retry associated with the failed operation.

- Server study and Browse after binding the four displayed intervals to the web token, sync-server-test `20261224T155710Z-55125` (121 passed). Even when native C5 is unchanged a load-balancer rebuild can change the labels. A stale offer now fails before any write, even after refresh. Native C5 is unchanged.
- Package, server and retained evidence tests, selftest `20261224T155539Z-53615` (67 passed).
- Full browser verification `20261224T155040Z-44326` passed 304 tests before the last recovery changes. Follow-up review found lost retry controls after dismissal, a dependency on a live session before receipt lookup and a custom request that could be forgotten on navigation. Try again goes directly to the original receipt after account verification. Go back still reads the current head. Custom requests block navigation until confirmation or explicit abandonment.
- Focused Chromium run `20261224T155908Z-57179` passed 35 cases after those changes and captured all sixteen views. At 390 px the signed-in member links now fit one row. The menu can still wrap at 320 px and with extra administrator links. The follow-up test review distinguished committed answer IDs from attempts in the mock refresh response.
- Server lint passed in `20261224T155956Z-58227`. The pull request tracks the final browser run, Linux suites and similarity check.

## Limits

The 50,000-card trial measured scheduling, not complete page latency on the reference server. R29 remains unmeasured there. Chromium automation covers keyboard, touch and responsive layouts. Manual screen reader, physical keyboard layout, Firefox and Safari checks remain open. No real account data was used.

The web actions maintain the day marker before new burials. D7 still restores all eligible queues on a stale marker. This can restore a current-day manual burial made through MCP without a matching marker, or one whose marker was replaced by a later incoming whole configuration. The MCP due forecast uses card modification time as an extra guard. Study follows the same D7 rule as native. A change here needs a shared scheduling and sync decision because the modification time also changes for unrelated edits.

## Independent privacy review

The non-author packaging reviewer in cleanroom run `20261224T142237Z-21720` reviewed the two additional session records in full and accepted both as public operational metadata.


```
1de9d47b9b37f56ed00700829155f935f1c45444745816aad5c367106e1f3250  docs/process/provenance/sessions/s-20261224T142218Z-03ff2bd7.json
3a179c8e9acc5c3c4c3b972940c1ce9bb6fb88b5bc675d4a98b0b2a2a30831ca  docs/process/provenance/sessions/s-20261224T142220Z-cba8eced.json
```

Independent local reviewers (product and challenge) and the separate cleanroom source reviewers accepted these complete public files for exact SHA-256 admission, including all comments, literals, paths and embedded data. Each line records a reviewed revision. Repeated paths cover new bytes after corrections. The earlier document and session decisions are in the trial record.

<details>
<summary>Approved public revisions</summary>

```
20f40aa5b1c98bb82f7ab876eb913f0021fdf39210aac12d2a1c31f1d23e034b  server/cloudflare/API.md
5053cb677f2064991355bac4d48d8c132472cb23e80700f15330d0685e7c0a06  server/cloudflare/API.md
98dba5ddc7bb89e02f8670f5088a1ee09b53876e99a7323830d5cddcaea09f72  server/cloudflare/API.md
d8be9b863af007fafded4cb00835cb0b99a2b5a9cf57b5c73aab40738e8520ee  server/cloudflare/API.md
47a8a0bb5d80cf3174c1af482e14fc98582741ee731a2176d41e8e185666352c  server/cloudflare/src/service.rs
ed205f83d54ccc3fd26c7e3f9094bf2bd145aed262fbe60873e26f9dc0c2ca8b  server/cloudflare/src/service.rs
15a7da926d1832181a441bed26608a48cc2433c62b1ff00b44b2120e23914d77  server/cloudflare/src/web/tests.rs
25aaf6668a64d266c27aceed4f7cacc0fd7010a98c78a878fdb9a72743ce1009  server/cloudflare/src/web/tests.rs
0e3992e980f68938df1772a02723b230686a181ac7def5bdea3b2687545d32ff  server/cloudflare/tests/service.test.mjs
1684eb153f20842d19f3161ab219864da9d104f7825732bc235a1434049aed81  server/cloudflare/tests/service.test.mjs
1771b42208642b1b22b26b9901bcb76a847b3e2484c232f83ce93ca5efe4fc50  server/cloudflare/tests/service.test.mjs
4089022e92e62c62e3bebe8e7251f1fb478be3e0e0dda51d886751b1be80fa61  server/cloudflare/tests/service.test.mjs
627df9c6a02a13ca46fa34b5943cb59926946e5b8ae670de14a909daa3889514  server/cloudflare/tests/service.test.mjs
d0e43c9c50486d9314fbd1f0399af3ac608c4c0e693933b6bc95ad8954d09145  server/cloudflare/worker/service.mjs
d8dd6eaa9d11b79c1dc119d696203b191f8a88532482d92430201dccf60e5e6b  server/cloudflare/worker/service.mjs
e31ae22a147c820766782696906d03d0ce543da4ca4f4979ec9a1635c7ba84ee  server/cloudflare/worker/service.mjs
2fd5fee1d538bcb471aa9fb141055bc4b260c3f7cd0e0f723b4e6f6a91582e14  server/src/accounts/study.rs
6d19b317515c4d8f71b3fcea37cbc7d822251f7a3f6aec101d7894e6d0119ee1  server/src/accounts/study.rs
7b69601b1af7012bb102f7151038a69e1196f9ba8be3828515043ea843a2396b  server/src/accounts/study.rs
8ddfe8c829661ee76713f4f8bfb3d6762e098b8773c4c3f9f7ea49b08afae1ff  server/src/accounts/study.rs
a1656de550a2b94c7d6ba9aef172d935164dc3a474631cac532ff9e2fe1f0fd5  server/src/accounts/study.rs
cc7124bd884651ad77f303698f3d330efdecccb93884d9da2bc047514176b15e  server/src/accounts/study.rs
ebed12d961d6d3d5bc65a18bf26e4de510373f6f1c8ae5076882fac6da519a71  server/src/accounts/study.rs
0c40206ee921d92e34598bb37cd574c08c81709e9d74b02eaad838617b67a2d9  server/src/collection/mcp/history.rs
5f6fd1d0c1a0e45168866f83e5692c3a921c129404eba6c0d94c42df0b6f48c0  server/src/collection/mcp/management/journal.rs
531a814d54df66b91ff4fefee75ec71be831599f3ff5ce62e8c3e48067107a98  server/src/collection/mcp/study.rs
93d5d278c77f1b3c3ae071ba905de1456f0e2d82e02ff03d2ecd8944fe26c1e2  server/src/collection/mcp/study.rs
dbaa0bb16bf07061f3b920a0b920d143eca3fcec5c6bd33d5d458d184470a3ec  server/src/collection/mcp/study.rs
e04de7c2070147863ee86ef19d9c23c815cee8219ff00ae65a54a3321f45035c  server/src/collection/mcp/study.rs
e2ff8155ef666d07e4d8e611235cb4bd7090e1189539393c6392330f7164ecb6  server/src/collection/mcp/study.rs
e3c71cf0639db59c6f055efd73d53191628633803ca65a1de76ab55dc5550c7b  server/src/collection/mcp/study.rs
efd2e82d73a1c9612e0e833bfccfa32a9095281bbb8c874966ac43c7d32b3016  server/src/collection/mcp/study.rs
ff20fadeb122ba08a2db14bcefc799b26a6814088235e5a1ea11c0e181da59a2  server/src/collection/mcp/study.rs
0857f75fe7513cd884dae1a73fc4f604fd0f7068ea7ec0664f2395b20e09fa64  server/src/collection/mcp/study/history.rs
758119a074439f4abf73f80eca219b99ec1ca6e7496fa69a94c5fae5d24ef959  server/src/collection/mcp/study/history.rs
9eeba13767703bc9906cb864e15974ed19ec569f5732d3ffa37ac034a4a10425  server/src/collection/mcp/study/history.rs
bd9a0dd6aa6641a37780449a33a472571b127093af0e7c8fc9e9f9cecf5570fa  server/src/collection/mcp/study/history.rs
c54a22ea4c77683c6a3cdb38c81ac63bdc5961c1a2b66994d259eb23750dabb5  server/src/collection/mcp/study/history.rs
240e91685ae6870b4a0cae86c8d1ec6d4d7e98baa8b31c5bbe7679c514e2e62a  server/src/collection/mcp/study/operations/tests.rs
3c1241b298eb755b35a725d1767265529501738f25b8b6451fc9795f9f2d420e  server/src/collection/mcp/study/operations/tests.rs
55ba04f12833913f3839592fd87a3e1077134894825ca2a7ea7505567eeb2bc6  server/src/collection/mcp/study/operations/tests.rs
75a704ad548bba89a4d6af7f15c468c6b6011cad3c957863a9fcf85272136bcf  server/src/collection/mcp/study/operations/tests.rs
7ab599b7fa46d57ad657af726f063e5d254d7111d27e7268af798b0d22ab61c2  server/src/collection/mcp/study/operations/tests.rs
8db98556f2144b4b46df726976ef0adbd3326593021d05ef23746b21a0ee17fe  server/src/collection/mcp/study/operations/tests.rs
9506388e03cee035e167c89d201515d92ee8d4b425da9b2890174ae02f6dbbe8  server/src/collection/mcp/study/operations/tests.rs
cc62dca896fa6e98a134b208aa89c9996b6ac522f4a5d3c9dfb2a33ada70bf21  server/src/collection/mcp/study/operations/tests.rs
022b0084333d0c0942c61396661bbf5d054e03f40f2f54e56ec330310e9cf096  server/src/collection/mcp/study/queue/effects.rs
17cb7ca26f984a0b66edb3c0397f99b477e0c4259ee8b59320eeba473e7ee476  server/src/collection/mcp/study/queue/effects.rs
46d2f2e7d516f8d3b73c7333cb901a41d1d4b7fa1137656bc3eaa8e64cc232e1  server/src/collection/mcp/study/queue/effects.rs
929a3fd4ecb3dbc2c86827ff8e7e155287bab7447570a02d626770f1f8457951  server/src/collection/mcp/study/queue/states.rs
e594b09c732aafbf7f2161505e74fce2a95319cee608fe25ccbb7ad9d724dded  server/src/collection/mcp/study/queue/states.rs
43b26932558878fa8b8006cd036c4cc9443fdac3b0d805735285f7dfec424993  server/src/collection/mcp/study/queue/tests.rs
7489ca00de2007d570e4cf68daf782132fde60b8f9825e90345f4b23a419e665  server/src/collection/mcp/study/queue/tests.rs
ad6a091267b94ffedefb48a065b567b69a9f4f9c4ae46775c6b789e1cfd4cea4  server/src/collection/mcp/study/queue/tests.rs
bf947e33d65fcdc7f05bdd1355816333f2420d0733f6fd8681241eb93c6088e1  server/src/collection/mcp/study/queue/tests.rs
f6d9149dcd470246b474fdd8a497a5adfa5fdb0dcbaa8bd7fbf991a7fc686b30  server/src/collection/mcp/study/queue/tests.rs
6729b45c6dd9736f60238d8a26b69dcb17b8f5131d0a106de87dacde3be01633  server/src/collection/mcp/study/render/media.rs
ac2b4c13fd2af1e7b2f7aee81619606c49a2056c2d88d76d2d106429478b2758  server/src/collection/mcp/study/render/media.rs
b68aa59ff56af2052f71dced45896a057839f95a8980d8d300b522598ba3a54c  server/src/collection/mcp/study/render/media.rs
0ec7d9ad2bee255d1423275fbe5dbe3f9094b7e337d16be6681b4c1796c91187  server/src/collection/mcp/study/session.rs
93b2f88e19f11573988502090597452d670efc04b13f3d80d151f4259cde52af  server/src/collection/mcp/study/session.rs
a3d4055095af72b70689fe2e61d798bfed4285490995d8994dc3bc6bb6a42be7  server/src/collection/mcp/study/session.rs
ed1742581ba221714d682ea58bf88d2d7c513c99e9dc0b3acd58167d2689d13d  server/src/collection/mcp/study/session.rs
088b5b510148198f0d8507ae9c49f699c70eb14a00196c55cc39cf191e8e628d  server/src/collection/mcp/study/tests.rs
167eed5654a51aed9fefff434cedc9894cff9784805b3e82b5dac7b6eeded62c  server/src/collection/mcp/study/tests.rs
20275727a9ddc61da0c567c6faefa4974bf008cc33a01b26140c1534b243e3ef  server/src/collection/mcp/study/tests.rs
500527a0f28fa6225e9d83393491df3ab9cb1611535253ef56e85eaddca1502c  server/src/collection/mcp/study/tests.rs
6d6fc7fb084fe4e5bfe0272962e4c81ea64bae06c8901a55b7c7e3b921bd481b  server/src/collection/mcp/study/tests.rs
a09375788b3b817862acd99670a8b22cc3008e38bd5cafb40a685032b0a904ca  server/src/collection/mcp/study/tests.rs
1bea1917134eb6eb467fe8c24ef7080fcc49e24d5a08b7d67c4e8b73e81b6b58  server/src/httpapi/mod.rs
89badb827e8cd95d8e5a807c92c374176d4ae141aa9e5473981380d551eba2ec  server/src/httpapi/mod.rs
c395365cd9668b04dbe7cccfcb686abfff0e971e880f282aefacfe96437281ae  server/src/httpapi/mod.rs
e32b078f058ac1f30cf617ce9ace6e6b7133ec4e725a217ee66c5fdbec6ad70b  server/tests/browse.rs
e4c8642f789217974e3e0cf039549dfb148ad3980c50f4a826ce3c7138066ada  server/tests/browse.rs
fd3908cf7967edee11793a5f6bdd3cfa788efc282d20ce5e099684b3fb31789a  server/tests/browse.rs
1b0dca1a0efd9e6793594004b3850e954361a004599711d55fa007abddd8702d  server/tests/study.rs
e72bb6d353eb253a29742ac572a78aa72e2a84890750fea49547a9e0be13914f  server/tests/study.rs
a8fd0ca5840d9821207b937cf5807986d30c16460d1132d8de0d02c56d24781a  server/tools/package-smoke.mjs
7e290a7229bd2bdf84912432141118d09ecb7fdd69b3b88506d62c736f865b2c  server/web/scripts/audit-assessment.json
a65e99bcf677652373f4868efd707983684a60c9282df67ec6b3f8212db8166c  server/web/scripts/audit-assessment.json
af19a54092e3f74ab19dcb365397a53ef0df2261b5a39badcac57387cf1b5e2f  server/web/scripts/audit-assessment.json
e7b2c72779c7e4994996e0599f4523f791113cf1f192ebdd1403ce90a6c07ad6  server/web/scripts/audit-assessment.json
f028e2d58a37493ce2662ecbdc7c2d23f8a34c786561c2ab71d36be9b9e96c2c  server/web/scripts/card-runtime-inputs.json
4ba9fd86add558ebd0f9f9b3d834e86d048d56f1792edfaeefdbe35fff371b31  server/web/src/browse-state.css
832d55ebef18348506a0ca182974da2afd846cd9536b07b2779ea90990afdff1  server/web/src/browse.tsx
42d1fdfdaa2a9201b667699f7c9bf8f7109a37fa6261ef1133f286dffa345894  server/web/src/study-activity.tsx
5a082bd699acb5ff0c2b09b6fd9110e07e115220ba298949fae2005bd604041e  server/web/src/study-activity.tsx
a9ff1ae571a6a147076f980e096976c5da85be99f23dbcc0337e7fc053883648  server/web/src/study-frame.tsx
c5e5cd6a00b5b8712f8319a7109a5b5906f757620947b6c03d78da52c1dcebdb  server/web/src/study-frame.tsx
e684cb65ac7498bbb9d730630bb86cc9c24d05fe62e3acccfa5e02f9fdb6791c  server/web/src/study-frame.tsx
f136ed92b43cd77702c9557d605f2fb5636d03d0dd376715355c7a582093ac4e  server/web/src/study-frame.tsx
22457124fe607dff7fc05ceabe43ab4aed10026005f0d6cd1a021d808ee50940  server/web/src/study-review.tsx
542b6a6d55488f0fa995bbab5612c643d94b393cd913f2f9f5a733fa78d338e1  server/web/src/study-review.tsx
5c05e3f0ef0fe05cd6c99a9166832f4a9bcd2db9809aa62df78bde88ec3f2e46  server/web/src/study-review.tsx
8a40f14a9ebf793dc8d44ab56e5a419f6dad403668f9273221e5788f20df65c6  server/web/src/study-review.tsx
8b1470e2dfd6d54f35c47b927498d5694e9dde2f6dd150e911e6114b56f244fd  server/web/src/study-review.tsx
8fb97a5e45f795ab8561b28ffedc94c96ddf9f52a8516fc15983fab570c81e36  server/web/src/study-review.tsx
dafdd97cd6832cda9b3eec2586dc791f5a36caabc155ecedca394def22eb0b51  server/web/src/study-review.tsx
e23e21d2542c561a6b8a753c31d5552d77f89e00fed9b09106c48c545a0920a5  server/web/src/study-review.tsx
ea789235ffe01e95c70b4ea3cf19d8d07c558305629583e8ed0ee1701351d25c  server/web/src/study-review.tsx
fdab426274458b056c88b13360b0266adcda5bfcd0e0b8a7705c3a2630afbede  server/web/src/study-review.tsx
3649292b6e7caecc46a10a284d32f54f8a4d66ff38374217f97f57f40882604a  server/web/src/study-settings.tsx
39d5da3ced4efe6c61b7435663a42d6856cd21ef600c169d4669bc745e893743  server/web/src/study-settings.tsx
1fd9c32b405f35e265cf15345195231d025d4c4f28ecf2e665d273c098555e37  server/web/src/study.css
2189be157766a70c5cf1b9d6818c99493b8cfb4db1048e707f81d350f4b56227  server/web/src/study.css
22de996e18a7f73431bc0a9f9256db142146da628f16cc7991c02a319db24a41  server/web/src/study.tsx
2cc52ba9c28ed22ca52aaa028284f13146dfbae9b4862ee9d52547799714f2ea  server/web/src/study.tsx
4026ecb2eabf78729d8c92c06e2ad349de2b96ce6955857782118734fd759833  server/web/src/study.tsx
c76fabc88f633ba1947b15f8c7ccbcf8fda3dc352e2aa4694aaf2b4a15753690  server/web/src/study.tsx
12754918451198425dbf775111cac3a9e3f8598fc7ed387aadad36f00c1265d0  server/web/src/style.css
14dfe348e8592dffe5cfcdf478aedf1043297f455d5078d4cc4888583c582584  server/web/src/style.css
7d7d993be3a8ead509f6e0332bdfab1b58da3434048d4935185c09746b08516d  server/web/src/style.css
be8466dfc91002d24601edf86b833f3dda20316a1244d5502711030064a194d1  server/web/src/style.css
e912442f0240840bce58968b06bc0de3e45fb58c6d14c919649e8c44bd19fb67  server/web/src/style.css
188ee4e44d8d2947da9e3e829b0343941d71f69db9647013cd46a5638241b555  server/web/tests/browser/browse-real.spec.ts
b0c756eeafedde692bca8464247e0163c18351aacb796eae54fd015c24735dd7  server/web/tests/browser/browse.spec.ts
fa8267ec451e991bd5be2dcd0bd366318b1e7a45a439166a5af634f5fb65b3b9  server/web/tests/browser/browse.spec.ts
013d1848dc9a2f9fad89c52e36cc91d3df83f04a4715db1c7f2ece1768b51bbe  server/web/tests/browser/study-frame.spec.ts
09117035f196d015dc669ca6522f948861869cefefd9dbdaff18e71082c81a39  server/web/tests/browser/study-frame.spec.ts
1c0de63c7181ac9e2e438f67d833c63525632616c5dbb2e06bdf03c3d875ceb3  server/web/tests/browser/study-frame.spec.ts
1ee0df38e0608c8cb099944e337b4d01d151a3fcafcd64e6dbe749a709534bf3  server/web/tests/browser/study-frame.spec.ts
2d0103e08d84928ec6e8dbee91bb12d48fbfdd0410eb590f1d5674aa3876ba7e  server/web/tests/browser/study-frame.spec.ts
3c75c930a5a9bb7cb26db856c6b2b5a4eb258c78c76f008b7e7e1295d8401eca  server/web/tests/browser/study-frame.spec.ts
49ca6476b14ba56c071edbd57a4f477751acbd8318695337a444e8879a9bf354  server/web/tests/browser/study-frame.spec.ts
5a3030775d487dd90d6c18e49df14480b3ab1de66ea775fea2e97e354ff5914c  server/web/tests/browser/study-frame.spec.ts
886ce7bc03ddc04a386bff22a553155f2855db6d05a16f1568739a5af537cb03  server/web/tests/browser/study-frame.spec.ts
c5e3f564bff2f7caa7a06e6918e0c5de0751b0edbdf897b58f07fcc32a6d563d  server/web/tests/browser/study-frame.spec.ts
0da70b0d5b6a62762fdc723ba69562b0a294439025e9abf42f5a5c787430a427  server/web/tests/browser/study-real.spec.ts
1036fa71240e739451a012fb025c4301ef82cd0b173704adf9df567a9e59883b  server/web/tests/browser/study-real.spec.ts
4114ccb5f4fa722e1a145ffc1e8de6a0f131892c6f55878e9a8f34a697ec9526  server/web/tests/browser/study-real.spec.ts
e494612ba8c3d15aa91e4c776f9898778d1f9d9b63fc2577ea5c1ce9b83b30b4  server/web/tests/browser/study-real.spec.ts
fcaffae23631773957f4737d46b8baadb8bfcc2f358c651a6ffae07b1ec687a6  server/web/tests/browser/study-real.spec.ts
1356e784c4081f11cc8bd48d979bf05e44d305fdddcafafb04144cbb0bf30362  server/web/tests/browser/study.spec.ts
2ec673d9a5da33e93dd6cf920500321289d462bf07349236ef2466a2d4b4ec08  server/web/tests/browser/study.spec.ts
32684ab7f3a4db8a4230946a2645c04c3ccd2ce21debd6a3fb3257287eacc1e9  server/web/tests/browser/study.spec.ts
4322d79a5bada12868225c1785e1121cd395a1f937be3855415c0e06f5548ff9  server/web/tests/browser/study.spec.ts
5ffd04abc74ee65c1b87a7d5fbb30548c5552d6eb1be34bd5cbe4a89958e041b  server/web/tests/browser/study.spec.ts
6f1e667914f673f209cfeb74decc4d517ab5e945db9cf32bd452b523b469d8eb  server/web/tests/browser/study.spec.ts
6f62748fb7134bf48bc9bf98e2b69dc2a3ff2e96c51cac2ba898e950d070b155  server/web/tests/browser/study.spec.ts
c075f00940f359aa5f8779610cf160a230f6a6111376d800b41b205ff5727e35  server/web/tests/browser/study.spec.ts
c39a020feabc2a391605782e024db25a46cd04add21201a2c18867f826dd8d70  server/web/tests/browser/study.spec.ts
d6fd8ab95dc206cf1335ffa1d7c958ba03326e1e9eb60ec98d7bafdfb6224d4b  server/web/tests/browser/study.spec.ts
ebe8e3b15d5d42b081bf48d1e7e775d84f45edafe2f738fae51fc5ba4c0f8889  server/web/tests/browser/study.spec.ts
f4c17fb31bf6cde2f6d2d38ceff95031af9bbe80717bd0bc44c4974a8b4f1846  server/web/tests/browser/study.spec.ts
d0877b5af7ada9f6fb1b67a4e6373783243488b0fe5d8d4a46b067e61a20b305  server/web/tests/study-frame-math.test.ts
2109172edd8a1ed2b1086533e4720f3122b36c796ef063fad031bb93c738404a  server/web/tests/study-frame.test.ts
52e3e7be64e83e2112ff3083f759aa364493881efb07b19982648804cc0f5299  server/web/tests/study-frame.test.ts
6f34179c0ed8f471e20b5e59ab44ffaa1722fe2332c74e29929a173d041f6845  server/web/tests/study-frame.test.ts
8ac0a8b75f971a4975dd693f6aa6ee29a3a1c5d57ef169f9f5b0a579137e622e  server/web/tests/study-frame.test.ts
0ecdef7288e7f73549789d3f80e341c039fe8293701cd0447eeec019e54dff6d  specs/servers/meguri-sync-web.md
8bf52ad3a0bd6ad5303d9f7c71fb17726318cb74cc55c1442a46e3db04e028d8  specs/servers/meguri-sync-web.md
ac464b9bcfbbf3c9884a5b247301d04b8e636fb07ff4e2d4b1f0f7e5b0a851cc  tools/cloudflare-browser/run.mjs
```

</details>
