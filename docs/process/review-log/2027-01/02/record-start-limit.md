# Simulator recording deadline

Started 2027-01-02 at `a57e37f144002f35fe4ea86aa2753363f7198fb6`. [Master selftest shard 1](https://github.com/antoinefink/meguri/actions/runs/53273266574/job/164978773267) failed at the record start assertion before the reused PID check. The case passed alone in Docker (`selftest/20270102T091017Z-3711`). The original log lacks a startup diagnostic.

## Finding and repair

Two adjacent whole-second clock reads could consume a one-second recording budget during startup. The worker now waits for its first poll before checking elapsed time. It checks that the recorder is still running after the wait so a recorder that exits on its own keeps its exit reason. The limit, signal handlers and lease handling stay unchanged.

The test clock advances from 100 to 101. The test measures elapsed time between reads. CI did not log the timing.

## Evidence

- Discarded the first fixture (`cleanroom/20270102T091055Z-4489`) after a quoting error in its setup (`selftest/20270102T091438Z-9064`).
- Filtered fix and smaller test from `cleanroom/20270102T091504Z-9791`. The timing assertion failed with the original worker (`selftest/20270102T091626Z-10806`) and passed after the repair (`selftest/20270102T091647Z-11217`).
- Docker selftests matching `record` in `agent_loop.bats` and `sim_vm.bats` passed 25/25, including the original PID case (`selftest/20270102T091656Z-11610`).
- Antigravity independently reviewed the full session record and path and confirmed only public operational metadata. SHA-256 for `docs/process/provenance/sessions/s-20270102T091016Z-a64d0129.json` is `15373e4994069b6fb78fd03a2da1f1d7d2e8e861c0f3adc38a1b8a2c33511fca`.

Antigravity reviewed the worker and test changes on `15a677dc0` and found no actionable defect. It checked the timing assertion, signal handling, recorder exit reason and Bash 3.2 compatibility.

The commit hooks scan added lines and enforce provenance. Session and trailer checks passed (`static-checks/20270102T091947Z-17518`). [PR #414](https://github.com/antoinefink/meguri/pull/414) carries the hosted similarity check. [Inherited integration findings](../../../verification-status.md) remain open.
