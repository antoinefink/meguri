# U205 · iOS mask editor on opening an existing note

Started 2026-12-18 at `0497e852930a8c6e1407b617c0d706229d775e20`.
Session `s-20261218T064723Z-7c003916`, implementer. The independent
Antigravity review of the complete session record found only routine public
operational metadata. SHA-256
`3589e37af37cbce41650ab88eb8140514297307ba4e5080603119b25959903e5`.

## Diagnosis

On the iPhone Duo simulator, open the sole synthetic water-cycle card in Review
and choose Edit Note. The original build failed to answer accessibility queries
(`ui-test/20261218T070954Z-62044`). Moving keyboard focus off the canvas and
capturing the proposed size earlier also hung. Both experiments were discarded.

The temporary simulator profile (`ui-test/20261218T072149Z-72287`)
showed 969 busy samples and zero idle in five seconds. The VM runs
`ui-test/20261218T072804Z-80275` and `ui-test/20261218T073457Z-87067`
isolated the problem. Removing the hidden fields, gesture input, toolbar or
sizing task did not help. SwiftUI reported only `_occlusions changed` on
each subsequent pass of MaskEditorContent, with no change to the parent
note editor. A standalone state-backed binding displayed the image normally.

## Scope and evidence

The host constructs a computed binding. Read it at the outer editor boundary
and pass a string to the canvas content. Retain the session's independent
writer and the binding callback for standalone use. Leave image decoding,
sizing, keyboard focus, controls, gestures and storage unchanged.

The simulator sample uses a computed binding and synthetic mask. The separate
full Edit Note journey uses a generated one-card collection and water-cycle
diagram. The collection, generator, temporary journey and diagnostic probes
are excluded from the change.

The field change restored rendering. Both tests then exposed a second issue
(`ui-test/20261218T073925Z-91075`). Accessibility located the mask at the
viewport origin despite its correct drawn position. Offset the completed
accessibility element. On the Duo, `ui-test/20261218T074149Z-95074` passed
both tests. The full journey checks the fitted image, visible controls, and a
drag from normalized (0.18, 0.40) to (0.48, 0.52), then saves and reopens the
note and compares all four coordinates. The PR carries the screenshots.

Antigravity approved the combined change. The unfinished polygon button
has no child-replacing accessibility modifier, so the suggested preventive
reordering there is outside the reproduced issue. As before, standalone
writers are installed on appearance for the lifetime of a session.

Antigravity independently reviewed the entire updated public source file
`app/Packages/MeguriKit/Sources/Features/ImageOcclusion/Canvas/MaskCanvas.swift`
and approved only SHA-256
`b93de36dac2e4dd990cc947726e618ef3385cc31e4784ada59f1c80eff1c17d2`.
The existing admission covered earlier bytes. The new file contains only
routine canvas code. The exact digest was verified locally. No matcher change.

Filtered implementation exports `20261218T073821Z-90621` and
`20261218T074103Z-94524`. Hosted checks cover provenance and similarity.
The repository's earlier full-gate failures remain recorded separately.
