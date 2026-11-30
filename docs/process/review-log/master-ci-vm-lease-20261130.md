# Master CI VNC scheduler lease fixture

Starting commit `a85f35bb548cf9a94c6bfaed5bd65c1b0b366caf`.

[Master selftest shard 6](https://github.com/antoinefink/meguri/actions/runs/46371061344/job/141687873115)
passed 201 Bats cases and failed the VNC suite. The Python scheduler fixture
expected a waiting message on stderr. The scheduler checks its integer-second
deadline after the first lease scan and before printing that message. If the
scan consumes the one-second budget, it returns busy without the message.

The fixture now advances its clock when the scheduler waits. It still checks
the wait message, the busy result, the absence of primary VM admission, and
admission on the free secondary VM. The production scheduler is unchanged.

A synthetic delay of 1.1 seconds during the first scan reproduced the CI
assertion in Docker (`selftest/20261130T073103Z-69429`). The same probe passed
with the fixture clock (`selftest/20261130T073129Z-69782`).

Independent testing review checked the clock's scope, preservation of the
assertions, and admission and cleanup paths. It found no issues.
