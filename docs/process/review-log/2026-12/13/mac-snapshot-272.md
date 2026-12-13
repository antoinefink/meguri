# Mac Snapshot compilation with Xcode 27.2

Unit `mac-snapshot-272` began at `17e6ed0440cd5ff9f1d7671bf9d38d969508aff4`.
The original integration base and outstanding gate results remain in
[verification status](../../../verification-status.md).

## Repair and review

The Debug Snapshot plan failed to compile in
`mac-hosted-test/20261213T082951Z-11774`. Swift Testing placed the throwing
lookup for the service picker inside a nonthrowing callback. Evaluate it
once before requiring the returned control. Lookup errors propagate and a
missing control still fails. No production source, plan, assertion, wait,
signing setting or reference image changed.

Fixer `s-20261213T094326Z-bf7eade2` exported the change in
`cleanroom/20261213T094411Z-26811`. Independent reviewer
`s-20261213T094559Z-ee0f5579` checked the entire test file and both
session records in `cleanroom/20261213T094620Z-30003`. The review found no
loss of coverage or private content. Both records contain only public
operational metadata. The integrator verified the reviewed SHA-256 digests.

| File | SHA-256 |
| --- | --- |
| `app/MeguriSnapshotTests/MacSettingsSearchTests.swift` | `3b80db0ff52c716fc3b4b0a69f5c5f37d8afd482d597a389c191704dd80f0a74` |
| `docs/process/provenance/sessions/s-20261213T094326Z-bf7eade2.json` | `5b1c59dbd40da6fceccdb633dc3ae6090492b4ef7bc5dec99746fe4215e18409` |
| `docs/process/provenance/sessions/s-20261213T094559Z-ee0f5579.json` | `6cb3f165bb10ee34973d2433d1f5fd040394b7a07c6a7d34a4d4693111e80f0f` |

## Verification

On clean `dffa1d62b`, Xcode 27.2 built the Mac Debug Snapshot plan.
The following focused checks ran in the macOS 27.2.1 test VM.

| Check | Receipt | Result |
| --- | --- | --- |
| Perceptual tolerance and unchanged image | `mac-hosted-test/20261213T095629Z-44577` | One pass, zero skips |
| Native sidebar search after remount | `mac-hosted-test/20261213T095703Z-46863` | One pass, zero skips |
| Normal account setup, isolated | `mac-hosted-test/20261213T094608Z-28278` | The initial Off state still exposes zero service identifiers among 33 nodes |
| Full Mac matrix | `snapshots/20261213T094813Z-33323` | The team-signed test app built. The VM rejected its development profile before tests began |

The privacy scan `private/20261213T094636Z-30845` passed the test and
session records. Static checks `static-checks/20261213T095834Z-50643` and
[hosted similarity](https://github.com/antoinefink/meguri/actions/runs/49094625819/job/151018680543)
passed. The compiler repair has focused verification. The full matrix and
integration gate remain open.

## Scope of the outstanding failure

This reproduces the [November setup failure](../../../verification/sync.md).
An uncommitted diagnostic in `mac-hosted-test/20261213T095218Z-38602`
found neither a native popup nor its identifier through either public
AppKit getter. Setting the accessibility environment on the test view
alone in `20261213T095517Z-42132` still exposed no identifiers.
Both probes were removed before the rendering and remount runs.
The test still requires a genuine native selection in each direction.
