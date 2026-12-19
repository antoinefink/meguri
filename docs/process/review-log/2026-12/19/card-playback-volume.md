# Card playback volume

Unit `card-playback-volume` started on 2026-12-19 from
`b143053b926390431ebeb6a0ea9f8bd3d39492e2`. See [playback A6](../../../../../specs/render/audio-playback.md#a6-preloading-and-timing).

## Review

Filtered implementation session `s-20261219T103743Z-6590bdf8` used
`20261219T103845Z-98826` for the renderer and `20261219T104159Z-5162`
for the editor. Antigravity flagged channel layout, cancellation, clip
ownership, memory allocation and short terminal windows. The revision
uses the actual decoder format, checks cancellation before exposing
errors and attaches each clip synchronously.
The editor keeps its main-actor clip protocol. File I/O and decoding
already run off the main actor. No unsafe uninitialized buffer is needed.

## Verification

The 86-test baseline passed (`20261219T103908Z-99563`). Two initial Swift
builds rejected isolation and throwing expressions inside test macros
(`20261219T104740Z-9479`, `20261219T104904Z-13041`). Filtered fixes
`20261219T104852Z-11973` and `20261219T105038Z-17131` separated these
operations from the assertions.

A local synthetic MP3 probe found native fallback (`20261219T105054Z-17587`).
The expanded probe and WAV tests (`20261219T105442Z-24783`) showed that
AVAudioFile signaled end of input with OSStatus −39 after reading every
frame. The same occurred for AAC and AIFF. Filtered runs
`20261219T105324Z-21857`, `20261219T105601Z-28606` and
`20261219T105733Z-29578` include the review fixes and handle that
specific EOF result. After a second Antigravity review,
`20261219T110202Z-35041` accepts only an empty buffer on that error.
An ambiguous read falls back to native playback.

Independent reviewer `s-20261219T104326Z-cfbec6b9` reviewed the candidate
in `20261219T104607Z-8352` and the revisions in `20261219T105812Z-30132`
and `20261219T110304Z-35526`.
The reviewer flagged a possible iOS interruption if a separate review
owner releases its audio session during an editor preview. Editor chips
already played without a review lease. This change leaves that policy
intact to avoid changing silent-mode and ducking behavior in the editor.

The reviewer classified the complete Swift, test and spec files as public,
and both session records as public operational metadata. The checked
SHA-256 values match the final review report.

- `PlaybackLoudness.swift` — `2be943cb9c0fca14aa985e661d013eedf1823b9d5604fa934400e888bbe150d4`
- `AVQueuePlayback.swift` — `bda39773e29a65dc31486d7aa09276bbf4a2034c0aadd74610e0d4d37f3b9f8e`
- `PlaybackLoudnessTests.swift` — `3cd765ddc2bd3644f20aad69badd13e27c9d0376312241198956c7028c8a7ed4`
- `MediaFolder.swift` — `1de8c791b7fb7cfebbecb1c7a0e21c49f174d7e67d221ff1173221fdde36a09a`
- `MediaFolderTests.swift` — `8033e2823f7baa0cbc82065b0a282253650fdc90e374d168f57e0f130ef159d2`
- `audio-playback.md` — `6b2ff1252bfa84422c909e1475d2b77c309b493b30c1211981576cdb241213dd`
- `s-20261219T103743Z-6590bdf8.json` — `c49649d2c44f5b815f11b337f2c4918e6a5e3234496a42ea32c4cbaafdbcee13`
- `s-20261219T104326Z-cfbec6b9.json` — `dd94e402245ff9681efd1e7437fab7ad4b7d9b4c2883079ad560f8100160bd86`

The Mac suite passed 109 tests (`swift-test/20261219T110010Z-32893`).
The inherited full integration gate and physical device listening checks
remain separate. See the pull request for simulator and hosted results.

The revision passed 110 checks including the temporary speech probe
(`swift-test/20261219T110320Z-35905`). The reviewer found no blockers.
Rapid editor click replacement lacks a dedicated end-to-end test.
