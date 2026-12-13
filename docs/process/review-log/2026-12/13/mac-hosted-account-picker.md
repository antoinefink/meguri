# Hosted Mac account setup

Unit `mac-hosted-account-picker` starts at `b09f431d6d8206c62fed9e4452b7acb0de01c687`.
The original integration base remains in [verification status](../../../verification-status.md).

## Cause

[The compiler repair](mac-snapshot-272.md) let the test run again.
The hosted test looked for a native popup in AppKit views. The SwiftUI
form exposed 33 wrapper views and no service identifier. In the same VM,
the native Settings UI case `ui-test/20261213T095740Z-49625` exercised both
choices and the sign-in form with the public local fixture. It passed
with zero skips.

A disposable probe `mac-hosted-test/20261213T100256Z-55980` found one
service popup through the public accessibility API in the same process.
The initial implementation failed to compile in `101456Z-61062`.
After correcting the Core Foundation conversions, `101627Z-63528` read the
tree during the menu transition. The test now waits for provider state
before inspecting the new form. Runs `101837Z-66471` and `102118Z-71884`
still failed while walking the window. A bounded diagnostic in
`102326Z-74794` located the failing child inside the system zoom
button's menu. All four expected setup controls were present in the
form. The temporary diagnostics were removed.

## Repair

Read the accessibility tree of the fixture's unique window in the test
process. Check ownership and bounds, count the standard window controls
and leave their window-management menus alone. Require both menu choices
in order and press each through the real popup. Verify the form and the
provider state in both directions. The test uses no stored credentials,
keyboard or pointer events.

The test passed with zero skips on the candidate in
`mac-hosted-test/20261213T102513Z-77720`.

## Review and further verification

The staged scan `private/20261213T102601Z-80134` required a renewed public
source review. Reviewer `s-20261213T094559Z-ee0f5579` classified the first
candidate as public in `cleanroom/20261213T102620Z-80477` and requested
stronger control roles, rejection of contradictory ownership and cleanup
before menu publication. That candidate was never committed.

After the changes, `mac-hosted-test/20261213T103212Z-82067` timed out
on the second opening. The failed test process needed termination when
the delayed menu stayed open. Menu opening and completion now run on
the default run loop outside nested menu tracking. Cleanup targets the
menu and avoids cancelling a closed picker. In `104222Z-87119`, selection
and tracking ended but SwiftUI had replaced the picker when the form
changed. The test checks the same popup during selection and a fresh,
unique control in the same window after the transition.

Fixer `s-20261213T094326Z-bf7eade2` exported the revised source in
`cleanroom/20261213T104317Z-89449`. The isolated VM case passed in
`mac-hosted-test/20261213T104444Z-90036` with zero failures or skips.
Reviewer `s-20261213T094559Z-ee0f5579` independently checked the full
revised source and its public content in `cleanroom/20261213T104533Z-92949`.
The integrator verified the exact path and SHA-256 before updating the
existing public file entry.

- `app/MeguriSnapshotTests/MacSettingsSearchTests.swift`
- `98267ff2b10ef220f168702c4d1765f21430671dd28e351d2a8acae5b2e04f0b`

The [signed matrix](mac-snapshot-272.md) still needs a development profile
covering the upgraded guest. This focused repair grants no full gate acceptance.
