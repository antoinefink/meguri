# Review day timer ownership

Starting commit `8e973fbaa0bfea2e89de78d676e0245faae7c6ba`.
Scope is `sched/app-coordination` A2.

Invalidation stops a timer from firing again. An action it already
queued can still run. Independent review confirmed that this action
could clear a newer deadline and start a rollover check after pause.
The monitor now retires each timer arm explicitly. The current action
consumes its arm and starts the check on the same main-actor turn.
The existing version still orders check and resume results against
newer lifecycle events.

The four baseline cases passed (`swift-test/20261130T130439Z-97987`).
A temporary isolated control delivered a retired callback and observed
a nil deadline in place of the newer deadline
(`swift-test/20261130T131507Z-10833`). That control was removed.
All seven cases then passed with the fix
(`swift-test/20261130T131547Z-12629`). The new cases cover replacement,
pause and failed checks, and verify that a current callback can still
check and rearm.

Clean-room export `cleanroom/20261130T130501Z-278`, session
`s-20261130T130416Z-ff01fa5c`. An independent agent classified the
complete session record as PUBLIC. Reviewed SHA-256
`64d7f97625849a716d00ce71b716b7783d2fc20e871cf772abb9f75a5c166617`.
The inherited [integration failures](../../../verification-status.md) are
outside this timer suite.
