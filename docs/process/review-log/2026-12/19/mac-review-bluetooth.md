# Mac Bluetooth review audio

Unit `mac-review-bluetooth` started on 2026-12-19 at
`d5ed189677223fc13a24d58f313498a462e00da7` on branch `audio`.
The applicable rules are [audio playback A6–A7](../../../../../specs/render/audio-playback.md#a6-preloading-and-timing).

## Playback

A short word can lose its first syllable in AirPods after a pause. The Mac
review owner already requested continuity, but the coordinator declined
every Mac route and the silent engine only ran on iOS. The Mac now uses
the same silent loop while an admitted review has Bluetooth media output.
Autoplay preparation or a manual play starts it. Each word keeps its
existing start time. Preview and HTML playback alone do not start the loop.

## Review

Filtered implementation `20261219T070726Z-59386` and follow-up
`20261219T071513Z-72522` used session `s-20261219T070649Z-1df8437e`.
Antigravity found two races. A late notification could send a pending clip
to the built-in output. Replacing the Core Audio object for the same headset
could prevent recovery. It also checked listener removal and UID ownership.

Independent review session `s-20261219T070846Z-59fd881c` confirmed the
activation race in `20261219T071418Z-69380`. In `20261219T071748Z-75944`
it found no implementation blockers in the revision. It flagged unbounded
fixture waits as a test risk. The coordinator now reconciles the output
before and after activation and on engine configuration changes. A delayed
notification after a route loss must leave fresh playback alone.

## Verification

- The initial Swift job `20261219T070733Z-60103` exercised 54 existing
  audio tests. All passed. It built the native dependencies while work
  continued on the patch.
- `20261219T072057Z-79939` rejected the conversion of a main-actor
  function to a nonisolated listener factory. Filtered correction
  `20261219T072127Z-81865` preserves that isolation on the function type.
- `20261219T072211Z-83187` required `weak let` for the unassigned weak
  reference. Review `20261219T072514Z-88267` suggested `weak var`, but
  this toolchain rejects it under warnings as errors. Filtered correction
  `20261219T072344Z-86099` retained `weak let`, bounded the fixture
  waits and addressed Antigravity's follow-up on registration failure,
  device changes while binding and ownership on a failed UID read.
- `20261219T072528Z-89054` rejected a throwing Swift Testing macro
  expansion. Filtered correction `20261219T072602Z-91336` evaluates
  the same all-stopped predicate before the assertion.
- `swift-test/20261219T072705Z-93320` passed 186 tests, zero skips,
  including route loss before and during activation, listener cleanup,
  recovery, manual playback, speculative preparation, HTML revocation
  and review lifecycle. Native silent-file playback started in 5.34 ms
  and the inter-clip gap was 96.46 ms. The limits remain 50 and 100 ms.
- The [pull request](https://github.com/antoinefink/meguri/pull/354)
  tracks the Mac development build and hosted verification, including
  Linux similarity. The inherited full gate remains separate.

The AirPods listening check in PR #354 remains pending.

## Privacy and final review

Independent review `20261219T072650Z-92903` found no blockers. The reviewer
read each complete file and approved the implementation, synthetic tests
and specification as public and the two records as operational metadata.
The initial scan required a new exact hash for the synthetic Mac test.
The scanner also checks the existing coordinator and specification pins.
The paths and SHA-256 digests reviewed for this unit follow.

```text
d62f78a382af4d8405fb3b10c52225a8998c4fbf2fef3a1e4280cbd8af2d5312  app/Packages/MeguriKit/Sources/CardRendering/Audio/AudioSessionCoordinator.swift
4341b6a06da96370e4be90bdd16e542477a7a299d9d73e0af84db84b68bd7eeb  app/Packages/MeguriKit/Sources/CardRendering/Audio/MacAudioOutputMonitor.swift
3686d95333064cc09203b4c959f5b08f3d280b3d9f900ae95db8a528ecb5e128  app/Packages/MeguriKit/Tests/CardRenderingTests/MacAudioOutputMonitorTests.swift
8ae4335f797e3936ed7fb92ad088e2628f6c31d9a71092320b62a8d54495ed9d  specs/render/audio-playback.md
6dc127ba121c9092ba7794212fc4ca1664f07c6798d7e8004a88cf8b9c83fc0c  docs/process/provenance/sessions/s-20261219T070649Z-1df8437e.json
5edfc15f3149751d37f843a8166b8512bc9e7837b52094684bc8b56a63ed1215  docs/process/provenance/sessions/s-20261219T070846Z-59fd881c.json
```

## PR review

The initial implementation commit also modified A6 and A7. The integrator
restored the original policy in `4dfa80f94`. Spec writer
`s-20261219T073157Z-454f3d6b` authored the Mac policy in `114fc3155`.

CodeRabbit identified a stale selection during autoplay preparation.
Filtered fix `20261219T073209Z-7980` checks the current UID and transport
before admitting silence. This check calls no observer while a clip is
being installed. Tests cover a pending speaker switch and the same headset
with a new object ID. Independent review `20261219T073349Z-11590` found
no blockers and approved the complete revised files and spec session as
public. The SHA-256 digests below supersede the earlier file entries.

```text
9003fe4d8a33822e5f65703ba53827fd5ac749ae2a2d20992e16b16304f708d1  app/Packages/MeguriKit/Sources/CardRendering/Audio/AudioSessionCoordinator.swift
48329e742f63cee25d6018a727a07f1ff74fa829836c38c8fbb2b706954f4a29  app/Packages/MeguriKit/Sources/CardRendering/Audio/MacAudioOutputMonitor.swift
1a9432b17bc67aa8265feccfc498df8131f74741d8cebe827903b89119cb251e  app/Packages/MeguriKit/Tests/CardRenderingTests/MacAudioOutputMonitorTests.swift
ccacc721a79201dd856f5bdf5886793ab7a929796d830ad3c40fde88fc9c4f25  specs/render/audio-playback.md
05b0354e23ea43039d64f412ff7d68df5dac6f2c80c25f8be51701d808b192d5  docs/process/provenance/sessions/s-20261219T073157Z-454f3d6b.json
```

Antigravity confirmed the admission fix. Its suggested second-headset
case was added in `20261219T073650Z-23646`. The independent reviewer
in `20261219T073757Z-26214` approved the complete updated public test
`app/Packages/MeguriKit/Tests/CardRenderingTests/MacAudioOutputMonitorTests.swift`
at SHA-256 `9268c58b6c9dcb8e45c8f6d2c1e20ea4d3219211ccad29d79615ad0805fc8b43`.

The production revision passed 187 Mac tests in
`swift-test/20261219T073608Z-19907` before the second-headset test was
added. The initial Mac Debug build passed in `build-app/20261219T072822Z-93310`.
The shared iPhone path passed 58 simulator tests with no skips in
`unit-sim/20261219T073029Z-2842`. PR #354 tracks the final checks.
