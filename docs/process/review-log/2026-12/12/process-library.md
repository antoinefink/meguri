# Process documentation and review notes

The starting tree `f443cc968` landed on master as `e41402f15`. The user
requested a separate pass over the process directory and agent guidance.

## Inventory and independent review

- The starting directory contained 1,365 files. The 616 provenance files,
  four role files and machine-managed milestone and timing paths stay put.
- Of 713 review notes, 708 moved to 52 dated directories. Five retain the
  paths in the escalation ledger. Filename dates take precedence over the
  earliest Git addition date. The original filenames remain searchable.
  Historical prose and hash tables may quote the path at the time of review.
- The spec writer retargeted 111 citations in 50 specs. A separate reviewer
  compared the substitutions with the move list and found no other edits.
- The register retains all 103 check groups and 168 run IDs. Review caught
  broken links in the brief index, a stale server-plan path, a retired UI
  permission and ambiguous references after the split. These were corrected.
- The two historical links to untracked technical proposals under `build/`
  still require the original checkout's artifacts. Their targets remain local.

## Privacy and provenance

The independent implementer reviewer checked the complete records for both
sessions and approved these exact public operational records.

| Session | SHA-256 |
| --- | --- |
| `s-20261212T125152Z-cc27016c` (infra) | `4738af9c20daf2cf08b9892ec1e32610c3c533dc075bebc2eeae55df3e8cbda0` |
| `s-20261212T125303Z-4bb88809` (spec writer) | `924d3c99b4ee3d7bab7fa1767059d459d1d404b099a137d3622a32f3ba05d587` |

Three independent implementer reviewers (1, source review, 2, sync, 3, Browse)
read the complete contents at the paths below. Each approved only the public
bytes at its listed SHA-256. The coordinator matched those hashes against
the candidate files and the scanner's path-specific entries. No matcher,
threshold, ledger, source exclusion or similarity exception changed.

| Reviewer | Repository path | SHA-256 |
| --- | --- | --- |
| 2 | `docs/process/verification-status.md` | `1ef5da5a60b92c283a8280b2ca95a6b58ddd87cd67f6a335628a09012f2b2781` |
| 2 | `docs/process/mac-ui-vm.md` | `308e1cc67098e17f1c07fda5b4c7ce5c3b9ee5dc9c8f8463f2d16470b08a5f4d` |
| 2 | `specs/sync/meguri-provider.md` | `feec5780000d989e8ed67595dfdd8393462401a74971e9d01a022ff7d50af213` |
| 2 | `specs/sync/server-desktop-current.md` | `b163debcfad459f25d90d702899d12487cd1069c83ede44281755e02c19ae262` |
| 1 | `specs/sync/status-strings.md` | `3df09969c247865e9b8764d79b67a748b4ded35dd4f9ceb4a557fed1470d731f` |
| 1 | `AGENTS.md` | `ae96907fbc7413fca06a6a39cdec68c71549b81a1350d8ce6a8a1723bd2cc560` |
| 1 | `docs/process/README.md` | `258fb098ce2df3d13beee96306f2f9df579bbae862c0f599646d67910e9f7f2b` |
| 1 | `docs/process/archive/README.md` | `028bc3e0aa09bb4242817320e904f849778eddd523e0c555e41b05dd25b30d1f` |
| 1 | `docs/process/review-log/README.md` | `4fe20e2cf8b9c484f07bb9b5e252ef1e8874547f7a343971f3190b7c42b41f80` |
| 1 | `docs/process/review-log/2026-11/18/U190-U195-field-runtime-cleanroom-20261118.md` | `f1432c094aa8dc1498d33b196e56b0b15fb1b8ab73c23ee7bac34c15f302d455` |
| 1 | `docs/process/review-log/2026-11/26/browse-two-layouts-20261126.md` | `c4938ac87a6802feb0814fffe3ebc92d1d35a970b949de59778bbcab9bdf3ee2` |
| 1 | `docs/process/review-log/2026-11/24/duo-posture-rework-20261124.md` | `bbad727f0553d5bf9f23e6835b3a46f62fe4346ef3fffd2ad021ab47d15e3f25` |
| 1 | `docs/process/review-log/2026-11/23/mcp-automatic-media-20261123.md` | `ec6b73e380d5d8534b76613f23168cb36d3ef6b5a1b3287d773d5171ff000233` |
| 1 | `docs/process/review-log/2026-11/17/meguri-provider-admission-20261117.md` | `31af001e272ebcc61ca299e3d932f6f29bc5da69551389305956ef92cd9f0e40` |
| 1 | `docs/process/review-log/2026-11/17/meguri-sync-U11.md` | `0c346236c3ff8af871444237053e8d6dd93c0eae7b04de31f58856f6ddfda5fd` |
| 1 | `docs/process/review-log/2026-11/15/meguri-sync-U5.md` | `6cc7dc20556c191e0644282d73259eb8ff8e23f7f98dbd76f107ae80b7eb9494` |
| 1 | `docs/process/review-log/2026-11/16/meguri-sync-U8.md` | `a945434c2e135435fe00a1d11de32aaaf68013dde5fadd315ba6668e2c6c3e76` |
| 1 | `docs/process/review-log/2026-11/15/meguri-sync-foundation.md` | `1fbf5605fd269f6ee618599e607cec157dbb499b38751964eb22ba0d3fa29fc4` |
| 1 | `docs/process/review-log/2026-11/15/meguri-sync-privacy-maintenance-20261115.md` | `c3f782e9d61556d6e032f3b2093ef8573dc3e5ce4d0b12e632c209f607c430d7` |
| 1 | `docs/process/review-log/2026-11/15/meguri-sync-reference-privacy.md` | `4ef0a4f96b31e513f73415ac2160a9ce14e335fbd9cc841ddbe4ed2159e643a8` |
| 1 | `docs/process/review-log/2026-11/18/native-owned-provider-ui-20261118.md` | `931d40dc291fa292c80c1f61405743827c81de3e6b952c5c07923c7a2d0ee160` |
| 2 | `docs/process/review-log/2026-11/18/U195-add-coordinator-cleanroom-20261118.md` | `14622ebedb2c73a88ac7e4f6285ff2d1d1f9a548825d660f324d7b6dee345601` |
| 2 | `docs/process/review-log/2026-11/17/cancellation-provider-restoration-20261117.md` | `f73b989f4c5183f5ecf435af4aaa63105666afad147b7ac9cf4b044ef030a55c` |
| 2 | `docs/process/review-log/2026-11/24/duo-simulator-posture-20261124.md` | `678c5d137d1b74876d52382f3c27e53a0a3eef2d70fcae355f4d404f1eabb0c1` |
| 2 | `docs/process/review-log/2026-11/22/mcp-note-attachments-20261122.md` | `9ab4f1074eba351094ed1660f1a69fea51d46097a917c040eac6e1fbd7bf4ea8` |
| 2 | `docs/process/review-log/2026-11/16/meguri-provider-contract-20261116.md` | `70b7eb39ea3f7ea6886d3d1f82717e81be96938d078147a01947f912794ef7f9` |
| 2 | `docs/process/review-log/2026-11/15/meguri-sync-U3.md` | `50d4016dcbc654f7692f61a94849b6925de6dc73dac019e70c8923d27ff90923` |
| 2 | `docs/process/review-log/2026-11/16/meguri-sync-U6.md` | `14fef85aa75d15af8154c274278c56744ce5040669d638378442f5e8cf4511e0` |
| 2 | `docs/process/review-log/2026-11/15/meguri-sync-boundary-authoring-20261115.md` | `c4aa47634166c890025e2ec1fd3a552069677f0d30fc554a98ae7bec82ce2c2a` |
| 2 | `docs/process/review-log/2026-11/18/meguri-sync-local-sign-in-recovery-20261118.md` | `3f81b8c9ba8d4c6d8bc4912d58bfa7fb1a346f2e825d2f601e0ffa097c8603a7` |
| 2 | `docs/process/review-log/2026-11/16/meguri-sync-recovery-dirty-reference.md` | `d3e7180cff9d63d1f16b5eef4fe94cb5e115d05e4b58f5baf288299a47a48d31` |
| 2 | `docs/process/review-log/2026-11/17/mit-license-20261117.md` | `e73a0d15e92e20ee01b4f3fcf8c5cbc7faf7a767143e466ea12b77ecbc3b2c29` |
| 2 | `docs/process/review-log/2026-11/26/selected-deck-export-20261126.md` | `5ac63d39e84a100e82fd4cbaf0f5e5e0401a25de123422aea9a64c63f690ccda` |
| 3 | `docs/process/review-log/2026-11/18/app-icon-20261118.md` | `3c02ff0da56dff510620c4c77ebb5b3919b0f47672b20699f05b7f669ff5b63e` |
| 3 | `docs/process/review-log/2026-11/17/cloud-protocol-consent-fixtures-20261117.md` | `8f37e85fa552b7eece8721914aaf2c6c48c7608308b7c3c242088599b816398a` |
| 3 | `docs/process/review-log/2026-11/26/mathjax-20261126.md` | `4142c20ff8a990901f43c9c4af098ddf5e818d592fd91acf1a0c3bc458fdf89d` |
| 3 | `docs/process/review-log/2026-11/19/meguri-collection-mcp-20261119.md` | `05cb4950ef3ced22e56e850a70ff9d1859ac49a216953314eb4aa0ada3ff6ab2` |
| 3 | `docs/process/review-log/2026-11/16/meguri-sync-U10.md` | `5c252409842d08d9d53f0b196ca737e8ec2051fa28aa38ed6fecd219e70a9126` |
| 3 | `docs/process/review-log/2026-11/15/meguri-sync-U4.md` | `3dba5263b27e28389786dc37ee488630527cd3ba62a98ba350b357aac309aee8` |
| 3 | `docs/process/review-log/2026-11/16/meguri-sync-U7.md` | `8646e5dcff0d9dd1c23cd8566f08888099783ce5f13d02c1b995ab42ccbd43d7` |
| 3 | `docs/process/review-log/2026-11/25/meguri-sync-collection-backups-20261125.md` | `7c0b0a10b44ae639c53a312462f26a50cd71368853473614c4745431e949ba56` |
| 3 | `docs/process/review-log/2026-11/16/meguri-sync-normal-candidate.md` | `a071d74e332b444e750964a80c7651915d23700b7221f55b183a998001c16996` |
| 3 | `docs/process/review-log/2026-11/16/meguri-sync-recovery-reference.md` | `c288e103d154610056247ad256c4c4756d6852eace398adfa233287a9cf8e949` |
| 3 | `docs/process/review-log/2026-11/17/native-own-handoff-attribution-20261117.md` | `05a9ce3d8eeecf5e249a920c444ca767eb915060cd7360d4a85e744d5931951e` |

## Verification

- `design-docs/20261212T125835Z-27948` passed.
- `selftest/20261212T130133Z-29296` passed all 25 privacy and hook tests
  on the draft. The two archive indexes were then consolidated and the
  final contents independently reviewed. The PR carries the final checks.
- No application behavior changed. The [failed integration status](../../../verification-status.md)
  remains in force.
