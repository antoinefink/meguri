# Return on an incomplete Sync sign-in form

This unit starts at `f38e4eb94d83776785c59cbe2eba7256276ec13d`.
[N15.7](../../../../design/native-interface-contract.md#n157-changing-the-service-the-first-sign-in-and-the-mac-settings-window-2026-11-22)
defines the first sign-in form and its Return actions.

The Sign In button already checks preparation and required fields. The
password field sends Return to the same handler directly. The old
handler captured and cleared the password before checking eligibility.
An incomplete submission therefore removed text the person still needed.

The handler now checks the same eligibility as the button before it
takes the typed values. An accepted submission clears the password
immediately. It still uses the captured endpoint and account when it
rechecks the form after clearing the update hold.

## Verification

The native fixture opens the real Mac Settings window with an unattached
synthetic Sync service. It enters a reserved test endpoint and dummy
text, then presses Return in Password while Username is empty. Filling
Username afterward should enable Sign In. The test stops at that
assertion without reading the secure value or sending a sign-in request.

In the old-code control `ui-test/20261201T033848Z-85491`, the headless
Mac test VM reached the final check. The wait for Sign In to become
enabled and hittable timed out. The test-only source was restored
afterward. The earlier T9 attempt `ui-test/20261201T033343Z-80194`
built successfully but ran zero tests because the guest could not create
the mirrored external path. The internal worktree provided a path
the same guest could stage. Exact passing checks are recorded on the PR.
