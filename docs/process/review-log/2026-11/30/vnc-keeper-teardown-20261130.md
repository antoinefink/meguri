# VNC fixture keeper teardown

The VNC test failed while removing its temporary scheduler directory.
The detached synthetic claim keeper could still write there after the
VNC supervisor cleanup returned. [Failed master shard](https://github.com/antoinefink/meguri/actions/runs/46492263204/job/142107953599)

The test now waits for its claim and nudge files to disappear before
fixture cleanup. It registers the wait after the successful second
prepare, so it runs even if a later assertion fails. The ten-second
watchdog reports the remaining paths.

- The original case passed alone in `selftest/20261130T193307Z-85967`.
- Holding the keeper before its final write exposed the early cleanup
  on the original code in `selftest/20261130T195323Z-14576`.
- The same control passed with the repair in
  `selftest/20261130T200720Z-36388`.

The full VNC fixture passed on clean `e7d4c05df` in
`selftest/20261130T201008Z-46457`. The original VNC shard passed on
GitHub. The failed-job rerun passed the full workflow at the same head.
[Exact hosted rerun](https://github.com/antoinefink/meguri/actions/runs/46503229134/attempts/2)

The [verification register](../../../verification-status.md) records the
separate startup failure from the clean MeguriKit rerun.

A separate Codex review approved the source and found only public data
in the test file and role record. The filtered export
`cleanroom/20261130T200445Z-32776` has SHA-256
`b1d12f303af0d8a4490087e3db1d16447016fb9c685956f64a37976526fbf39d`.
The session record has SHA-256
`90e5774ce831d64aa2b836ce189b8f4fa6aa9f885ecd6d4e8c758cce616536a3`.
