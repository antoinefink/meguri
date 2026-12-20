# Review links and MCP edits

Started 2026-12-20 at eb782ca429d49f61e16162ba48ec07fbe8e84c7e.
The front-edit, retention and Safari commits start at 239a23bd2, 645a1df3a
and 24d37c46b respectively. [PR 364](https://github.com/antoinefink/meguri/pull/364)
carries the hosted verification and similarity results. The inherited
[full gate](../../../verification-status.md) remains separate.

## Review

The user should return to the same card after closing Safari. Full-screen
presentation can detach the web view and pause review. Preserve Safari
during both synchronous and asynchronous suspension. Invalidate dialogs
and reads as before. Keep normal teardown and the external preference.
There is no layout change.

The note type token covers one object. The optional preview token covers
the collection. Passing the former for the latter reproduces a conflict
without a concurrent edit. The original request arguments were unavailable.
Keep revision enforcement and explain the required token.

Count only notes missing required cards toward the 200-note generation
limit. Bound indexed scans, card counts, field bytes and template work
separately. Exercise both preview routes and read back committed edits.
Use a required reverse card in the 201-note refusal test. The previous
fixture had no missing cards and its failure reproduced in isolation.

Native Deck Options can recompute FSRS memory. MCP admits desired
retention changes when no such work is required. Check home decks,
overrides and review history. Refuse changes that need recalculation
and leave the other scheduling restrictions in place.

## Evidence

- Isolated exports 062310Z-95607, 062350Z-96039, 062423Z-96732,
  063025Z-3799, 063222Z-7048, 063709Z-12595 and 063945Z-16274.
- Core scheduler 062606Z-1533 passed two retention tests.
- Debug core 062431Z-97121 passed for Mac and iPhone simulator.
- iPhone 063508Z-9440 passed 53 tests, including a real UIKit Safari
  presentation over a SwiftUI card. Synthetic data only.
- Server 064049Z-17219 passed 1,126 tests without skips. Lint
  064139Z-18249 passed.
- Antigravity found additional cases for suspended WebKit termination,
  weak presenter release and a child modal. Exports 064106Z-17574 and
  064521Z-21706 cover them. Keep the 4,096 total sibling read budget
  because checking completeness still reads card IDs. It can bind
  before the independent 10,000-note scan limit.
- Independent read-only reviews 063419Z-8686, 063736Z-13786 and
  064446Z-21020 covered complete files and session metadata, caught
  the old cap fixture and verified its correction. Pre-commit scans
  passed after omitting a redundant comment from the initial patch.
- Review 064612Z-24254 verified the immutable weak reference test.

The independent reviewer classified these complete candidates as PUBLIC.

~~~
7fb5914c2b132fd9a64e52134b0958cdc73d9473effcabc1414eac37dc027c03  app/Packages/MeguriKit/Sources/CardRendering/Behavior/CardUIDelegate.swift
bcd2975e5681b075fbe1bd7e541775dc266e98b280d1dcd5fb829e03cecafa3d  app/Packages/MeguriKit/Sources/CardRendering/Behavior/NativeCardBehaviorPresenter.swift
91b059e8ceb25aa5a38c975ac276ef7403f851f73fbd8de2e89e4d22753a6dd2  app/Packages/MeguriKit/Sources/CardRendering/CardPage.swift
128b171eb0630a85b2970416b72e677cfa0deb2ea0a1e4733cfe5c319c0f401a  app/Packages/MeguriKit/Sources/CardRendering/CardPagePair.swift
18cc800ddd2c7f0b35c55ef6984a2326d660b1dd0316c17da65e4fb72a6f31cd  app/Packages/MeguriKit/Tests/CardRenderingTests/CardBrowserLifetimeTests.swift
d81c1784381605f502ca1f08e513ddbb8c3466f2fa35146a699d1406ee7eeef4  app/Packages/MeguriKit/Tests/CardRenderingTests/CardSafariLifecycleTests.swift
8a7a677cb99a39c46e852d4a2601208f13d89151ee8e016c36b270784f4bb3f6  app/Packages/MeguriKit/Tests/CardRenderingTests/Support/CardBehaviorFixture.swift
cdd2ae1e4e36ec9df83ef17a9b5fbac32ebf0266a560fc1ff6c840e6e7fede9f  docs/process/provenance/sessions/s-20261220T062243Z-8b7d9c1f.json
fa4b8ad25100ddc0dd7d41704961ca3cff1bfe2212d6972bab72500b3616c6d6  docs/process/provenance/sessions/s-20261220T062634Z-a3674875.json
7b3e8985ac7fe1215f1486da8db373abe16a623feb5ce84069f12148d3ec4311  server/src/collection/mcp/authoring/note_types.rs
195bf1257f3c6360231549d06d061e74e7d5632235cebdb44ef95f84cd8fa754  server/src/collection/mcp/authoring/options.rs
6f3c3d27886eb0b7072c458214d98ae0dc8dbf9ccc207877fd29d2eec1d54026  server/src/collection/mcp/authoring/options_retention_tests.rs
cd4623168a9000757eaf1da30954b333c41b03484e8fef4525a289ad2d650f50  server/src/collection/mcp/authoring/tests.rs
26bc1bc395beaebecf12b781c1501dcb41db15855906425ee729dd65813da7fd  server/src/collection/mcp/management.rs
6461a60d60c2da835e41431e3eba6fb4307a516408ebf105eafa4f2c335ca5ec  server/src/collection/mcp/read.rs
10143768553d9058e3cf3ea73dc70a5db56b625ab03454212e1b9506880ad286  server/src/mcp_service/management.rs
bcda7b85687b96e504b7f461b82f95b920207a0f31621617912d6db1d509a38f  server/src/mcp_service/management_tests.rs
744e5ed1f88f737bc852da52f441ea540e5322213ade0e5e6a6331d03ce486a0  server/src/mcp_service/transport.rs
1596787f2c0a9ab8c4dca253b1fdafd52ca1259068eb2841c6e111c5a137f16f  server/src/mcp_transport/descriptors.rs
d4c092d56880b4504475bd22dbed22ed19efebd8a15014b42b0ffaa724c84cde  server/src/mcp_transport/failure.rs
18a3909cdd112821bcadfd77222e2dfad0c6900f5d8a6a5da0a661f754e1f802  server/src/mcp_transport/management_tests.rs
~~~
