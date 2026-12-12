# Browse Card Preview inline audio, 2026-12-12

Unit: Browse Card Preview inline audio. Branch `review-sound`, base
`a6a67635f`. [PR #321](https://github.com/antoinefink/meguri/pull/321).

## Change

The native click recognizer flipped the preview when the user clicked an
inline audio button. The flip interrupted the clip. The Mac preview now
flips on plain primary clicks reported by the card renderer. WebKit delivers
clicks on audio controls and other interactive content to the card. The Mac
preview window and Browse inspector use the same path.

## Review and provenance

The implementation used filtered runs `cleanroom/20261212T083110Z-69044`,
`cleanroom/20261212T083704Z-77537`, `cleanroom/20261212T084025Z-79039` and
`cleanroom/20261212T084848Z-82884` under session
`s-20261212T083006Z-f062a83d`. Independent reviewer
`s-20261212T083202Z-642588ed` identified a stale cached focus guard in
`cleanroom/20261212T083652Z-77029`. Mouse admission now uses the focus
reported for the current gesture. The reviewer rechecked the fix and the
native mouse regression at `a8d84e651` in
`cleanroom/20261212T084143Z-79757` and found no blockers. The first review
classified both session records as public operational metadata. The
staged changes passed the private-token hook.

## Verification

The first grouped Swift run passed 20 of 21 tests. The remaining test read
the click context while its WebKit acknowledgment was pending
(`swift-test/20261212T083132Z-69866`). It passed alone
(`swift-test/20261212T084847Z-82387`). The regression now waits for the
acknowledged context before sending a click report.
The independent reviewer checked that change at `a8eb9067e`
(`cleanroom/20261212T085026Z-86720`), found no blockers and classified
the complete test file as public. Its SHA-256 is
`1b75e682eef767965e116e39dc803bd2b2396ad04c0d4bb001f3e69101d99d98`.

- `swift-test/20261212T085341Z-88410` passed all 62 selected Browse
  tests. These include the Front and Back replay commands and the
  plain-click and stale-context rules.
- The Mac app and XCUITest bundle built successfully for
  `ui-test/20261212T084933Z-84493`. The suite covers the inline play
  button on a synthetic card with sound, plain clicks in both
  appearances and the window's navigation. The PR records the Mac VM
  result and hosted checks.

## Hosted server test scheduling

The hosted server suite timed out twice waiting for an interrupted-restore
child phase on `4496bc89`. The same case passed alone at that commit
(`sync-server-test/20261212T090514Z-93154`). The server test job now reserves
the test pool for that single case. The test still runs all six restore
boundaries under its original deadlines with zero retries.

The scheduling change was implemented in
`cleanroom/20261212T092312Z-95417` and independently reviewed in
`cleanroom/20261212T092442Z-96126`. All 22 selected backup tests passed
(`sync-server-test/20261212T092441Z-95843`). The Nextest event log shows
no other test active from the interrupted-restore test's start to finish.

The hosted frontend assessment rejected the temporary explicit config
argument because it pins the server runner's source bytes. The integrator
restored the assessed runner and placed the identical reviewed config
at `server/.config/nextest.toml`, where Nextest discovers it from the
server workspace. The config digest is
`91ca3459d1da0357e73a15467603d42ca28ef414678c29b59a84dd8e5b9b7a3e`.

A later local timeout occurred with verified exclusive scheduling, so the
final change removes the Nextest override. The crash fixture now parks the
child's startup backup sweep before posting the restore. Both operations
can acquire the same account's backup lease, and restore returns `busy`
when a capture owns it. The fixture still starts a real child, checks each
of the six durable markers, kills the child, and reopens with normal
startup recovery. An early HTTP response now reports its error code.
