# Browse command test waits

Started 2026-12-22 from `9a7cc4e8b8e231427e0b7e1760b8e5b3614b64b0`. Test only; follows `browser/workspace` V8.1.

`unsuspendOnAMenusRowsWithNoneSuspendedDoesNothing` gave the command a fixed 50 ms to end, which was too short on a loaded machine. The test now checks that the command started and waits for it to end; its other expectations are unchanged. Two other fixed waits in the file stay: they come before checks that nothing ran.

## Review

Antigravity reviewed the change: correct, no findings. It read the complete session record and confirmed public operational metadata only.

```
880a86d2a1dea334a33e8ac146ac0ddf83d0627b649129afab97a197be8ce810  docs/process/provenance/sessions/s-20261222T171103Z-4cd29e35.json
```

## Evidence

`BrowseCommandsTests`: 19 tests pass.
