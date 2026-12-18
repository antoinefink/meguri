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
