# Master CI host lease handoff fixture

Starting commit `e65200825e9ef0f2a5533e376b31d79c2b677d5d`.

[Master selftest shard 1](https://github.com/antoinefink/meguri/actions/runs/46377303567/job/141707887583)
passed 151 Bats cases and failed the host lease handoff case. The test had
a five-second limit for seeing the queue message. The synthetic `drive`
build runs before lease admission. The hosted log lacks the command's output.

The isolated baseline passed in Docker (`selftest/20261130T080741Z-73269`).
A seven-second delay in the fake build reproduced the hosted assertion
(`selftest/20261130T080806Z-73966`). The same probe passed with the watchdog
(`selftest/20261130T080858Z-74327`).

The fixture now waits for the exact holder and waiter messages. It fails
with the captured output if either process exits early or the watchdog
expires. It still transfers the simulator lease while the client waits
and checks that the client refuses to touch the other checkout's simulator.

Independent testing review confirmed that both messages come from the
actual handoff and that the test still checks for device refusal and no
simulator mutation. The fixture now retains the holder's output on failure.
