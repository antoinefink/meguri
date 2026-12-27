# Closer app icon framing

Started 2026-12-27 from `cc7ded12`. Follows the [first icon review](../../2026-11/18/app-icon-20261118.md).

## Scope

Antoine compared five zoom levels of the photograph and three redrawn icons in HTML mockups, and chose the photograph with the fruit at about 76% of the icon's width (65% before).
`AppIcon.icon` now uses a lossless 1067 × 1067 crop of the supplied image, centred on the fruit and its crown, at scale 0.96. The crop keeps the layer offset at zero, because the direction of the document's vertical offset is undocumented and cannot be rendered on Linux.
`AppIcon-Dev.icon` and its record are regenerated. The web icons and the artwork originals are unchanged.

## Review and verification

- `dev-icon/20261227T131048Z-25351` regenerated the development icon. `dev-icon/20261227T131053Z-26166` (check) and `image-tools-selftest/20261227T131053Z-26167` passed.
- An independent read-only agent found no blocking defect. It measured the crop as pixel-identical, the layer as covering the canvas (1024.32 points), the fruit at 75.9–76.5% of the width and the fruit as centred. It reproduced the development icon byte for byte and found no stale reference to the removed layer.

### Mac follow-up from `0c671b68`

Icon Composer’s `ictool` exported the new `Preview-default.png` from `AppIcon.icon` at 1024 × 1024 (iOS, Default, scale 1).
Both documents were inspected at 16, 32, 64 and 160 pixels on iOS and macOS in Default, Dark, ClearLight, ClearDark, TintedLight and TintedDark.
The crown stays inside the mask. The red and blue versions remain distinct in Default and Dark. Clear and tinted styles still rely on the app name to distinguish the two.

`dev-icon/20261227T133321Z-94387` (check), `image-tools-selftest/20261227T133331Z-94386` (312 tests) and `static-checks/20261227T133326Z-94986` passed.
All 17 app name and icon settings checks passed in `xcode-check/20261227T133030Z-86322`, including the personal preview. See PR #402 for the full build and VM results.

## Privacy review

The first reviewer read the complete content of each file, PNG chunks included, and classified it as PUBLIC. It also read the session record and found only operational metadata. The Linux checkout had no private token set.
The scanner pins the icon README by whole-file digest. Its pin (key `757fd5fb…`) moves from `0ff0200e…` to the reviewed digest below, under the standing routine admission. The hosted selftest shard 5/6 failed on `27e9ecbe` until then.

```
1c95509c5712883aaeea6c81514e919d5ed5443f4e0841dd58034c5b6a8c9d44  app/Artwork/AppIcon/README.md
58c2d4d593bbc7d9bfc39b23014faa337dee7eb63af185d64e27d509a35bc677  app/Meguri/AppIcon-Dev.icon/Assets/Pomegranate-framed.png
cfcc5fd0994e18ae1d473822123e496adc157209722604a595d843f091509e02  app/Meguri/AppIcon-Dev.icon/icon.json
16b8032876f13e1f1eb9b2a7c24c64f4cb18af3bd7864cfe95a9d9ae98a80aca  app/Meguri/AppIcon.icon/Assets/Pomegranate-framed.png
cfcc5fd0994e18ae1d473822123e496adc157209722604a595d843f091509e02  app/Meguri/AppIcon.icon/icon.json
2fc9948b1a7cd0b0f09a7c94a7abed03068afd14b32d4afbe28759cd8b952791  tools/scripts/dev-icon/record.json
```

### Mac follow-up

Antigravity independently reviewed the README, preview and session record as PUBLIC. The session contains only public operational metadata.
The PNG embeds the system Display P3 profile and pixel dimensions. A possible colour fringe in the reviewer's viewer was absent from the Apple renders. The largest RGB channel difference in the translucent border was 16 on a 255-point scale.
The Mac scan passed for the artwork and session files. It flagged public descriptions of the crop and appearance in this note, including text from the Linux checkout.
The scanner records the updated README digest below and the separate whole-file digest of this note.

```
f2f24bb0586b207f9613bde2e7756118976802ae8cf61ee8fcf840b929738302  app/Artwork/AppIcon/README.md
0d5ae5d05cfaaf276cfb08d36ef6eca71b46fd00d3a135cb6c975e5caab91802  app/Artwork/AppIcon/Preview-default.png
27f7ea35d903b3c18ff92b2b50a4c46f25d7c6fecdf26eb06bf4179b015c224e  docs/process/provenance/sessions/s-20261227T133235Z-7d08f695.json
```
