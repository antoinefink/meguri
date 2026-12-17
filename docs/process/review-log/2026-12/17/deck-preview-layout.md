# Deck Preview table and toolbar on macOS

Unit `deck-preview-layout` started on 2026-12-17 at `1d24d7d8d2092ed7ae0e81643927b393dab63e5a`.
The task is to inspect a deck before importing it. Keep the card, mode picker,
search and Import available while browsing. See N33 and `package/deck-preview`
D3, D4 and D6.

## Investigation

- Deck Preview now uses the same centered label as Browse.
- The owner requested Import to the left of the pane toggle, with both next to
  Search at the trailing edge. Overview still has only Import.
- The sidebar lists one tag per entry. The inspector joins all the selected
  note's tag names with spaces. Verified the full name in both places.

## Review and verification

- Filtered implementer session `s-20261217T160725Z-9718050d`. The first draft
  proposed changing inspector tags. That part was excluded after clarification.
- Antigravity independently classified the complete session record, including
  its checkout path, as public operational metadata. Verified SHA-256
  `5b43f0c9ed982d2235e4e45ea007337f6d2a6625962b58583476997ad86d22b1`.
- Baseline `ui-test/20261217T160838Z-30275` reproduced the high text and
  space before Search with the public deck. The inspector showed the first
  note's two separate sidebar names in full. The first proposed toolbar order
  still left a 57.5-point gap in `20261217T161751Z-57438`. Moving the mode
  picker and adding a spacer left exactly the same gap in both appearances
  in `20261217T162018Z-63904`. The latter captures show centered text.
- The first privacy scan flagged three draft comments. Dropped those comments
  and verified the next staged scan passed. No changes to the scanner.
- With the native AppKit field, `ui-test/20261217T162412Z-69662` passed both
  Mac journeys. Inspected both appearances, including the first note's full
  tag list. Replacing the default search placement kept the actions next to
  the search field with the inspector open and closed. The test also checks
  flipping, selecting, hiding and showing, filtering, clearing and importing.
- Antigravity reviewed the table and toolbar locally. It flagged search-field
  sizing and a possible Find shortcut regression. The search field now fits
  less space. The Mac preview already uses
  `.commandsRemoved()` in MeguriApp and AppCommands limits Find to the main
  window. Left command routing unchanged. Removed the unnecessary search
  background override after inspecting the captures.
- Fixer session `s-20261217T162732Z-e9b9e7ec`, SHA-256
  `c188002a665b1e13abab108c61e3620ddfc25e3757bb9404612e53f99b281026`.
- Used the repository design sources. The private design artifact was
  unavailable for component reads, mock kit use and publication.
- See the [verification register](../../../verification-status.md) for inherited
  failures. These focused results do not establish whole-app acceptance.
- Antigravity's final review found no issues and classified both complete
  session records and paths as public operational metadata. Verified their
  hashes above. Design documents passed in `design-docs/20261217T162455Z-73135`.

## PR 346

- After the search field sizing adjustment, both Mac journeys passed in
  `ui-test/20261217T163057Z-88236`. Inspected the light capture. The iOS
  simulator build passed in `build-app/20261217T162559Z-76014`. No iOS runtime
  check. After merging the widget changes, all 24 focused tests passed in
  `swift-test/20261217T163337Z-95543`.
- CodeRabbit found that the native search field lacked an identifier. Assigned
  `deckPreview.toolbar.search` and used it for the Mac toolbar and query checks.
- Antigravity found no functional issue in the follow-up and classified the
  full session record `s-20261217T164147Z-d8573926` as public operational
  metadata. Verified SHA-256
  `4ab76560c5524f1943d3917ef2d7d9fa4bdf435d45208c83e89942c957cee01b`.
- Both Mac tests passed with the new identifier in
  `ui-test/20261217T164250Z-9012`. Design checks passed in
  `design-docs/20261217T164337Z-11110`.
