# MCP card layout and opt-in media

2026-12-19. Base f7598c28b. Implementer session at 82a052258 and fixer session at bd1cda135. The viewer, consent and native media work ran in filtered Docker workspaces 20261219T091053Z-56440, 20261219T091134Z-57522 and 20261219T091131Z-57179. Refinements used 20261219T092416Z-66674, 20261219T092601Z-69053, 20261219T092717Z-71080, 20261219T092827Z-73736, 20261219T093330Z-77804 and 20261219T093617Z-80261.

The viewer supports both card sides and single or multiple cards. Media is optional on native management grants. It is absent from ordinary result content. The Worker stays text-only. New approvals require the downgrade precautions in the server README.

Antigravity review prompted changes to CSS shorthand limits, keyboard repetition, audio state and error handling, media extraction in markup, encoded response trimming, oversized-file coverage and downgrade instructions. The server discards the largest encoded entries first. The eight-reference bound limits lookups even when files are absent. Approved requests always recheck authority and publication after asynchronous work. A system media control can resume playback without updating the icon. The speaker still toggles actual playback.

## Docker checks

- Web 20261219T092729Z-71798 passed type checking, 17 unit tests and 123 browser tests. An unrelated focus check failed in the first run and passed unchanged on rerun. Inspected synthetic light and dark captures. No live ChatGPT or Apple client test.
- Worker checks 20261219T092658Z-70369 and Rust 20261219T092709Z-70361 passed with 311 tests and one ignored. The subsequent media and fixture changes are native-only.
- Native 20261219T093052Z-76440 passed all 650 selected MCP and OAuth tests. Server lint 20261219T093208Z-76431 passed. Independent accounts and sessions keep the fixtures inside the authentication limit.
- Final native 20261219T093734Z-81547 and lint 20261219T093843Z-81168 passed all 650 selected tests and lint after the file limit and tag boundary changes. Deeply nested template markup can still use a slot for a hidden reference. Media approval also covers explicit draft references.
- See pull request checks for Linux and similarity. The inherited full verification gate remains failed.

## Public file decisions

Antigravity reviewed the complete session records, server files, test inputs and specification including paths, comments and literals. All are PUBLIC. The following SHA-256 values follow repository path order for those files. Only existing whole-file admissions changed in the scanner.

```text
5f47a8f3dc43e9dfba89247118005814846ee57d714167d17ab78c9fad935f26
9113223c0a19b9db3b1f86993cc3f250635298f9165643ba02b1619da8059b79
ff435e497731bbc453e7e9948e6134653ceac9be19539fe2c44c7018c5b3b3b3
d496f00fd234b2cbe92934d80df81a0c44a6518a54f0811665543e83e24562aa
eb767d89177a3a57cea8fd5d1f85a8c2853e9f79887f0c4cef250ce8a67c9e16
8d71fd9b6c5f1e22d43c49567b89df699375cf7bb39e03c10e1256d8fc831033
6e6b184e00b9d8b95910176563b69b98346317a66d8988034b2476477a530d0e
dbd1385e5f3c4ad475afbbe54823b2129ac2fb6e7779b63b10b79d88024acd9b
f95eb8b07854fa7768243c360c40d113c03009a74c0690aeb0b12b58111c61df
4415d7909c82b5d9b3dc63e8c73ea6d3611cd029c7a238e18ccb07c11a747bea
e8278e80d2fd888b445fffb659eb1e34f541a5cb2de93013d0ce479951924568
4fbc9b6fbb89f42f3e396551fa4703e584e417ca630a602813d1284d9bbd4018
1712118d948de770d7a6bbee6d8331f774ebd12126041a8f37a77c8db8990e8f
5c9eb995222ca5159a6efe4ad1908763b7eb57661b14a51b40e87f47658c502b
00f693d1067f7370bb6918b043289606deea7cbefc43a24e4896856e1d558fc3
c1794760791d40772535b8585c64e5b5cf13e4b96ad3554ab789d9c27785d409
f296c93cf125d47fb3eac0e8197f2b8baf49177896ec3ca21c129f0c3e50e9e0
c1578b7f6c900eb3b28323fc6afa81c39698fa9c1be3d75f2e2de447544c9bfd
f5ffc4dc4c44654f393ffafb052dd7a6d61841e59ca57c2eed0e4a1abf9d7a2b
2e5edff86ec07f53ee559af1a4228369bfbec17d2cefb63ab9ccca9a37c9f13c
a45607bb01031330098ada800bb22cae509d2a362db636a4f3c064271bb3b4f9
90fdb81413b7ed55708d64ca53c5e87d33befb1fbd4296916e10d7442934c8a7
f4719594297e13fdc41d04eb8cd41a3a0fd976839067fb5bbadd1586269e2f89
5000adb7ff6b6884e0336634d4760ca2a333d59728394d9ace5dc21a240eb766
6642b99192effa07a178041aa2de8750be91aa2267f090afdc9001645a81f161
368a3de0276f9d3206658f8ae425baeedceb73fb0ef11bf8cbd0d8a6bc55a04c
a65d4ca090be4219ed16a6ae8187308cc735128f8b929ed59c7a72d4c6f2e74b
c378dad0065709737dcbf263eacbd8ee18a6a35a20e2854be91b7d1009156bde
aebcf200ef545428df4ac3be1f060eae06d334ab31ea54c280dff534f1b35752
```

## PR review follow-up

At 8ad6cff05 CodeRabbit found four small issues. Filtered Docker sessions 20261219T094930Z-83239, 20261219T095434Z-88454 and 20261219T095548Z-89358 updated entity handling, playback state, node accounting and sound marker recognition. Antigravity follow-up led to individual entity decoding, a bound on malformed markers and replay coverage. External resume now updates the icon. Named entities supported by the existing browse decoder are handled. Some unusual names containing digits in an entity can still miss a file.

The initial hosted Linux server job passed 955 tests and timed out waiting for a media recovery child process. The same test passed alone in Docker in 3.1 seconds in 20261219T095306Z-86443. No timeout or recovery code changed. See the latest PR checks for the full rerun.

Native 20261219T095728Z-91302 passed 651 selected tests and lint 20261219T095843Z-90242 passed. Web 20261219T095718Z-90567 passed 124 browser tests. All three PR screenshots matched byte for byte. Antigravity reviewed all four updated server and browser files in full and classified them PUBLIC. SHA-256 values follow repository path order.

```text
4c82c2dd6dd00d6965917c9b8219ffa161e33776362efdb17c8819acb6a127b0
84c83766664f53ecdb56cfcb7f27e15243de6071b47d2a927d3e1bc004e01a89
bcf1292742bba5acb1b53dde7f20a46e8661bb91128a355ac7696c09c956fc7d
1f129420b3144cbcad3253b1291e67ac8566f2a3f83d40bd4fe1cb50184df9eb
```
