# Pause during audio submission

Starting commit `ca6cbc8378b5eb649645be1a5b0e3e805f03b785`.
Scope is `render/audio-playback` A4.

Pause cancels a play task. The native player can have passed its
cancellation check by then. A separate agent confirmed the race and
checked the first fix. That version took the mutex held by native
scheduling, which could stall the main actor. The [U67 review](../../2026-10/20/U67.md)
records a roughly 160 ms stall from an earlier native play call.

Pause now invalidates its attempt with an atomic flag. The native player
tests the flag at the claim, inside the existing mutex. If that claim
already won, the transport waits for completion and physically pauses
the clip. Stop and route loss keep their existing cutoff and submitted
output rules.

The corrected held-play test failed on the original code. It observed
one submission before Resume and a second on Resume
(`swift-test/20261130T134131Z-33987`). A separate control took the mutex
from Pause while a fake native call held it. The release handshake timed
out and the test failed (`swift-test/20261130T134941Z-40285`).

The fixed code passed six focused tests, including the two claim
orderings, held physical pause, route loss and resumed failure
(`swift-test/20261130T135107Z-42432`). The test uses a fake backend.
It measures no device audio or general playback latency.

Clean-room implementation `cleanroom/20261130T133909Z-32098`, session
`s-20261130T133839Z-35a309f8`. The nonblocking fixer export is
`cleanroom/20261130T134807Z-39735`, session
`s-20261130T134434Z-3950136a`. Independent complete-content review
classified both session records as PUBLIC. Reviewed SHA-256 values
are `ae385113d33916f81401d9eb49c33018438b155bb5fa3ffcb8a3492e85812dad`
and `887356f351e93e0ef6ac9874d57d47d148ddba30f13a2b082c5e7b098b768e21`.
The unrelated [integration failures](../../../verification-status.md) remain recorded.
