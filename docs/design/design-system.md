# Meguri design system

The design system is a Claude artifact: https://claude.ai/artifact/SbUaGjBB1PZx4U7msGvSc6 (private to Antoine's account; agents in his sessions can read and publish it with the Artifact tool).

It is the visual reference for every design task. It mirrors this repository and never overrides it: the contract (`native-interface-contract.md`), `decisions.md` and the code win. Fix the artifact when they disagree.

## What it holds

| Path in the artifact | What |
|---|---|
| `project/README.md` | The guide: the one rule, principles, structure per device, voice and copy, colour, type, layers, motion, the SF Symbols map, states, accessibility, the documented exceptions, how design work runs |
| `project/tokens.json` | Meguri's 17 colour tokens copied from `Colors.xcassets` (light, dark and both Increase Contrast variants), Apple's semantic colours for mockups (`sys-*`), the iOS and macOS text styles, `Spacing`, `Radius`, fixed sizes and opacities |
| `project/components/<Name>/README.md` | One page per pattern: what the person sees, the rules, the native API, the contract sections |
| `project/components/<Name>/preview.html` | A live HTML mockup of that pattern, in the artifact's light and dark themes |
| `project/components/bundle.css`, `bundle.js` | The mock kit: `mg-*` classes for native-looking HTML, `Meguri.icon()` and `Meguri.hydrate()` for SF Symbol stand-ins, `Meguri.heatmap()` |
| Assets: Logos, Screens | The app icon; captures of the built app from the test VM |

## Using it

- Before UI work, read `project/README.md` and the component pages of the patterns you touch (Artifact tool: `action: "read"`, `path`). Read the cited contract sections too.
- For an options page or Design canvas shown to Antoine, build with the mock kit so options read as Meguri: inline `components/bundle.css` and `components/bundle.js` with the token variables (`project/tokens.css` when the artifact serves it, otherwise `--<name>` declarations written from `tokens.json`, one block per theme on `[data-theme="<id>"]`). Mark sample data. HTML decides hierarchy and behaviour, never native measurements, and an HTML pick is not a native approval.
- Without access to the artifact (another account, a cloud or CI agent, no Artifact tool), skip every step on this page that needs it (the reads, the mock kit, the update) and work from the repository sources it mirrors: `brief.md`, `workflow.md`, the screen contract, `rubric.md`, `native-interface-contract.md` and the `DesignSystem` asset catalog. Option pages are then plain HTML with system fonts and Apple's semantic colours. Name each skipped step in the task report; the artifact update waits for a session that can reach it.
- Native code takes nothing from the mock kit: system controls and SwiftUI semantic styles come first, then `DesignSystem` tokens for justified exceptions.

## Keeping it current

When a merged change alters a pattern, a token or a component, update the artifact in the same task:

1. Read the index (`project/design-system.json`) and each file you will change, in one step.
2. Edit only those files; keep the authors' words elsewhere. Cite the contract section.
3. Publish the changed files in one call (`url`, `root`, `file_path`, `files`). Send the index only when its own keys change (title, an asset record), read again right before.
4. A new capture: upload it to the artifact as an asset (`asset: true`) and add its record to the index's `Screens` group.

Never record a choice in the artifact that the repository does not hold. Its tokens must equal the asset catalog's values (`app/Packages/MeguriKit/Sources/DesignSystem/`).
