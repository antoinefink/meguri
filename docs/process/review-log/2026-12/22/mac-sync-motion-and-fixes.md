# Mac template editor, filter bar, mining destination and sync button motion

Started 2026-12-22 from `611797b6260966a35cae09ef046367426dc9bf4f`. Follows notetypes/workspace W6, search/filter-tokens T1, servers/migaku-protocol P1.1, sync/status-strings T22 and [N23.7](../../../../design/native-interface-contract.md). The [inherited integration findings](../../../verification-status.md) remain open.

## Change

- The Mac template editor's text view always covers its laid-out text and the pane. Antoine's screenshot shows a longer template cut at 42 points, the height of two lines. Switching card types, parts and tabs and resizing the window did not reproduce it in the VM, so the cause inside AppKit is not known. The fix enforces the height wherever the frame is set and redraws the whole view when the text is replaced.
- Save Search and Clear share the centre of the first line of filters.
- A collection replacement keeps the chosen mining deck and note type. Before, every sync download erased them. A missing one still refuses incoming cards.
- The Mac sync button plays option A. AppKit draws a toolbar menu's label as a still image, so a live symbol lies over the menu, whose label is clear.

## Review

Antigravity reviewed the whole diff and found three things, all handled:

- An automatic sync that started while the accent was still held could end in the accent colour. A new sync now ends the accent; a test covers it.
- `SyncToolbarSymbol` read its live `SyncTurn` binding during the removal transition. It now captures the value first.
- A test of the redraw after a text replacement could not tell whether the fix was there, and failed without a window. It is removed; that redraw has no test.

It read the fixes and found nothing more. CodeRabbit did not review [pull request #387](https://github.com/antoinefink/meguri/pull/387): its review limit was reached.

Antigravity read the complete session record. It named the checkout path, as most session records hold, and found no secret or private content.

```
e9bf2b4015efb9788b62f52e0ab2f550e7d3052e2c36788e4d12c39edb80a331  docs/process/provenance/sessions/s-20261222T132334Z-d8b1d720.json
```

## Evidence

- Filtered runs `20261222T132515Z-70945`, `20261222T133706Z-89170` and `20261222T134350Z-11550` wrote the code and tests. The coordinator renamed three identifiers for the privacy check and added one `nonisolated`.
- The unchanged app in the Mac VM: drives `20261222T133720Z-89756` and `20261222T134053Z-97426`.
- The shipped symbol, turn and motion sources in a sample toolbar in the Mac VM (`20261222T134642Z-15186`, 55 frames): one full turn, the check draws, blue only for a person's sync, a crossfade to needs you.
- The same sample after the review fixes: `20261222T140137Z-47477`, 58 frames.
- The built app in the Mac VM (`20261222T135228Z-29145`, before the review fixes): the filters, Filter, Save Search and Clear share one centre on one line, and the buttons keep the first line's centre on four; the sync button in five states, light and dark; the editor after a short and a long template. The drive reports only identifiers in Browse that this change does not touch.
- Focused Swift tests: `20261222T135054Z-24895` failed only in the test since removed; `20261222T135929Z-41478` passed, 50 tests.
- `static-checks` `20261222T135055Z-24931` and `design-docs` `20261222T135054Z-24932` passed.
- The iOS app builds (`20261222T140135Z-47000`). `lint-ui` `20261222T140328Z-52208` and `static-checks` `20261222T140352Z-55059` passed on the final code.
