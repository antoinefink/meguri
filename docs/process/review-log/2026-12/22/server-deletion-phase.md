# The account deletion crash test and the startup backup

Started 2026-12-22 from `2cb2edc02`. Implementer session
`s-20261222T174420Z-3b2c4e33`. Test only.

## Change

Hosted run 51123228276 on master failed in
`closed_restore_admission_preserves_pending_files_until_explicit_reopening`:
the child server never reached the selected deletion phase. The purge of the
operation journal fails fast when the journal is busy, and the child's
startup background sweep uses the same journal. The deletion then answers
503 and keeps its intent for a retry, as designed.

The children of the deletion and data reset tests now park that sweep with
the existing gate, as the restore tests do. The server is unchanged.

## Review

Antigravity found no defect in the change. It confirmed that the restarts
these tests check still run the real sweep, and that every gate path is unique.

```
5b8a7159ea1bd88dca52f51086c9244f9c3a39a1cb3a7f25591c12e6e48ec826  docs/process/provenance/sessions/s-20261222T174420Z-3b2c4e33.json
```

Antigravity read the complete session record and confirmed that it holds only
public operational metadata.

## Evidence

- `sync-server-test/20261222T175253Z-91566`: a temporary probe repeated the deletion. Sweep running: 12 of 1,192 answered 503 before the phase. Sweep parked: 0 of 1,195.
- `sync-server-test/20261222T175428Z-92134`: the deletion and data reset suites, 14 passed.
- `sync-server-lint/20261222T175519Z-92532` and `static-checks/20261222T175559Z-92911` passed.
