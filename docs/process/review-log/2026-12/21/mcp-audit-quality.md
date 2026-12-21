# Whole-deck MCP reads

Started 2026-12-21 at `f60f7733b2de40d0b5ded5dea76187b4b1ca923f`. This extends the [deck audit plan](../../../../plans/2026-12-20-1950-feat-mcp-deck-audits-plan.md) in the native sync server. The [inherited full application gate failures](../../../verification-status.md) remain separate. The fixtures are synthetic.

## Behavior

- `audit_cards` can map templates to answer fields, match short words with Unicode boundaries, compare fields with rendered text and restrict matches to a selector. It can group all results and page through match evidence or exclusions with reasons.
- The audit evaluates simple CSS and reports uncertainty. It does not run scripts.
- `search_notes` and `search_cards` can return tables. Paged CSV and JSONL through `search_notes` share the file encoder with `download_notes`. These are options on existing tools. No mutations or new tools.
- A single request must examine 7,800 generated sibling cards with repeated lesson markup, count all of them as reliable and identify only the 3,900 whose hint is visible. The test uses normal read admission and work limits. Complete answers take priority over reducing single-call latency.

## Verification and independent review

- MG cleanroom runs `20261221T084415Z-36174` and `20261221T084513Z-36561` produced the two changes. Initial focused run `20261221T090149Z-37668` caught stale argument and rejection expectations. The transport tests now enforce the output schema and the exact protocol error.
- Antigravity reviewed both implementations. Run `20261221T090543Z-38775` addressed metadata completeness, column collisions, signed continuation tests, overlapping matches, actual boundary evidence, HTML scope, CSS parsing and byte pagination. It also separated temporary document memory from cumulative input work. Run `20261221T091828Z-40604` used ordinary prepared statements after the build identified a disabled SQLite feature.
- MG run `20261221T091915Z-41051` caught a regression accepting empty markup and sound-only queries. Run `20261221T092230Z-42450` restored validation while preserving literal comparisons with angle brackets. All 871 focused tests passed in `20261221T092446Z-43002` and lint passed in `20261221T092446Z-43148`.
- Antigravity cleared the bulk modes and identified additional audit edge cases. Run `20261221T092649Z-43868` addressed nested HTML, repeated CSS and overlapping text scans, regex boundary accounting and media-only field presence.
- Docker run `20261221T093326Z-44546` built the server and passed all 876 selected MCP tests. The 7,800-card integration case passed in 6.13 seconds including fixture setup. Lint `20261221T093326Z-44592` and privacy `20261221T093514Z-45482` passed. Hosted Linux CI runs the similarity gate.
- Antigravity reviewed the revised implementation and found all five audit issues addressed with no remaining blockers.
- Antigravity verified the eight exact digest updates and confirmed the scanner behavior is unchanged.

## PR review

On PR #372 the first Linux server run failed in the account deletion fixture. It passed alone in MG `20261221T094826Z-47716`. The Worker had a single Miniflare fetch failure. Both jobs passed on the unchanged commit. Neither test was edited.

CodeRabbit flagged answer styles inherited from the front, empty regex alternatives and media in inert markup. Cleanroom `20261221T095239Z-48657` addressed all three. Antigravity then identified repeated suffix scans, a missing stylesheet warning and optional head closing. Cleanroom `20261221T100551Z-50914` addressed these. Consuming paths now run in one regex scan. Long absent queries return zero. Separate regressions check the expression expansion bound and aggregate input limit.

MG `20261221T100858Z-51373` passed 883 focused tests. Lint `20261221T100858Z-51393` and privacy `20261221T101024Z-52217` passed. Antigravity verified the updated test digest. The final Antigravity pass found all three issues resolved.

Antigravity reviewed the complete updated files and classified each digest as PUBLIC.

```
0af9b81fab8825e840f9cced8ac0e5d5f737f8b33d25eec018f9058fbd046454  server/src/collection/mcp/inspect/bulk/audit.rs
90b33c93cde2ec222c1c1a91bb08c1636083262b7eb6e9f1dde4a59ab3ff3483  server/src/collection/mcp/inspect/bulk/rendered.rs
72064d3635c94a538ca67283842f565dc836b89d497c9365c5782ff8c623ebc3  server/src/collection/mcp/inspect/bulk/visible.rs
bb851674640671c71f02df34dac18e6ac8e949dbc34bd332fa6449f289fb0caf  server/src/collection/mcp/inspect/bulk/audit_tests.rs
```

## Privacy review

Antigravity classified the complete files below as PUBLIC. MG scan `20261221T092127Z-42017` identified paths needing admission. Only exact reviewed hashes are admitted. The matcher did not change.

```
0036d5957061d84720711b3e1152dd7f294fef81c94f0fb115e3b3e37ad894c9  docs/process/provenance/sessions/s-20261221T084331Z-7e19eafc.json
e503dded2bfdcf45f1f0483c8c08ea992f1a86485bc6a3ff75da9daa78c8a222  server/src/collection/mcp/inspect/bulk/audit.rs
3320b3606d133408be528dcd1be955dedf12b51ba00e2b14650bd4417fcd98c2  server/src/collection/mcp/inspect/bulk/audit_schema.rs
74e2d4b86e9adac2ceb357db75da8ad8d77c871160e040d31c4a6d9f4bf06bfb  server/src/collection/mcp/inspect/bulk/matching.rs
252eb266da04bb05a2fcb47f83f84bf0f9f8f328370e92c22f300164725740e7  server/src/collection/mcp/inspect/bulk/rendered.rs
65ced7c2b70b765494768776db6e0e48cc59fd06f19fc52625c260c48117e8b5  server/src/collection/mcp/inspect/bulk/report.rs
a68e8d7f54360b1b0bb81caec4e394bfd902b6695146514fdec31f3b859c9728  server/src/collection/mcp/inspect/bulk/visible.rs
3f6087f80e0ee944e6fe3a7aa2545ae2478a759159fe4f09b209ce89251a4224  server/src/collection/mcp/card_search/advanced.rs
3ef88cf48a9709e16657f872bb3dcb55561a1bf6e530aa2c614af4dadc5bb357  server/src/collection/mcp/card_search/advanced/output.rs
789799842a5450c4193a500736a0ecdfb6434297bac881929ff4f1506e62a101  server/src/collection/mcp/inspect/bulk/output.rs
0fdd5bcee8829e21407156c9d83c98770783e1b3731c98a6063de1f3325adfcb  server/src/collection/mcp/inspect/bulk/output/tests.rs
2070668d4ac52c35614165daa4b39d98e66b3ebc646b21dc8382fd8250a65bdb  server/src/mcp_transport/tests.rs
d3ce79562dd7f5a4b18ec60db7b193531db41c735f9a66b757dc6eb3113de7a9  docs/process/provenance/sessions/s-20261221T090459Z-06c13fa3.json
bc4f3790848f809fd756fe4300468f4c52a8d8f8afab66c0e595a6fb3054586e  server/README.md
6fbeaa33aa0bfd6ed698c12e804d7164a0b9fdcfc799c84d94a6e2d390d2a69a  server/src/collection/mcp/read_registry.rs
d9148c267b256b234b6a34add224acaeae433cb70af33e72f49fb33375aab039  server/src/collection/mcp/inspect/bulk.rs
c366bfa661f66325bddd42e7beef216455f4172f043f363a982ca88d3847a34c  server/src/collection/mcp/inspect/bulk/tests.rs
50d40c1faf4781912a83940f9ca27b7a0829d1b564c16cee97822c953622fb47  server/src/collection/mcp/inspect/bulk/audit_tests.rs
```
