# The review lifecycle test and its background worker

Started 2026-12-22 from `e1a304e67`. Implementer session
`s-20261222T161828Z-ccf4f2d2`. Test only.

## Change

Hosted run 51097117557 on master failed in
`pending_committing_listener_holds_only_admission_and_all_exits_release_it`
with "session mutex held in progress". The test tried each lock once during a
progress delivery. The review worker can hold the session lock for a moment
on another thread, so the one try could miss.

The test now waits up to 5,000 tries of one millisecond. A lock that the
delivery holds, or whose holder waits for the delivery, still fails it. The
admission guard is dropped before the next check, so a failure no longer
aborts the test process.

## Review

Antigravity checked that the test still fails for each held lock, and found
no defect.

```
b9a424c0310d9380d691911285c8e0739c9f5e7fb41e94c3f97e3a31608ab98d  docs/process/provenance/sessions/s-20261222T161828Z-ccf4f2d2.json
```

Antigravity read the complete session record and confirmed that it holds only
public operational metadata.

## Evidence

- `core-test/20261222T162315Z-47533`: the three lifecycle tests, 200 times each, 600 passed.
- `core-lint/20261222T162342Z-48038` passed.
- The failure was not reproduced on this Mac; the cause comes from its message and the worker's code.
