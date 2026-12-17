# Deck Preview window

Started from `dc8126314`. The owner asked to look inside a deck file found
online before importing it, chose option A of the HTML options page ("Build
option A.") and asked for good performance, Antigravity reviews and a merged
pull request. The other recommendations of the options page were decided
under the standing delegation.

## Scope

- Spec `package/deck-preview` D1 to D8 (Meguri design, no Anki behavior);
  `package/file-intake` K6 notes that Finder, Dock and Open in deliveries of
  a deck package now open a preview. Layout: native-interface-contract N33;
  decisions row `import.deckPreview`; inventory entry `import.deckPreview`.
- Core: `meguri-package` `apkg::DeckPreview` reads an inspect's staged
  package collection into memory once (memory is not the constraint here), so
  search, sort and note reads answer from memory; rows carry deck and note
  type indexes. `meguri-engine` gains a `DetachedRenderer` (the review
  pipeline with its own parse cache). Media is decoded lazily from the
  session's package copy. FFI `deck_preview` opens a preview from an import
  session as a job.
- App: a Mac window per opened file (iPhone and iPad: a cover) with
  Browse's three panes read-only and a native `NSTableView`; Import lends
  the preview's session to `DeckImportModel` (`begin(adopting:)`), whose
  sheet shows on the preview window (`SheetHost.deckPreview`).

## Provenance and review

- Implementer session `s-20261217T070437Z-3518de13`; spec-writer session
  `s-20261217T080001Z-bd3e3dc5`. No Anki source, oracle or private data
  was opened. Antigravity, a non-author, classified both session records and
  the spec as PUBLIC: SHA-256
  `fe0525c8dad81c843da76321efcaf0e94fc9bf69b3345a1bdb8cc6aea78e611a`,
  `44f6ff0c9721d4d8e3bf8d62d9e1c7d44dcd82b9eef08b3cc99e6f8d59a34e41` and
  `cb300a4230d072d313c55b04c40559a48e13cddeb23ea0ffc6a170507cea1add`; the
  final spec again as PUBLIC at
  `50a3bad03ef25ecd173fa50881e95059c0d5a1c7ad78b422d5ef7016fa611587`.
- The pre-commit privacy scan flagged a test word pair, a variable name and
  one comment word; all were renamed and `private/20261217T083238Z-39173`
  passed.
- Antigravity (`agy -p --mode plan`, diff inline) reviewed three rounds.
  Round 1 (2 blockers, 7 majors): a preview closing while its sheet ran
  wedged imports; undo then re-import hit a spent session; pane toggle
  inside the inspector; iOS split view in a stack; Show in Browse
  overwritten; large-deck FFI and lane use; lifecycle drains, resolver race,
  blank windows, collection replacement; media naming, partial files, `_`
  files; several files at once. Round 2 (2 blockers): iOS toolbars on the
  split view, closing while undoing, early `adoptedSession` clearing, the
  description stripped twice, HTML media autoplay, the statics lock race.
  Round 3 (1 blocker): `.buttonStyle(.link)` on iOS, the main window when
  closed, two Close buttons on iPad, media paused on clear, the table's
  locale reload. All were fixed; the final runs below follow them.

## Pull request review (#342)

- The hosted similarity check flagged structural runs in the FFI overview
  conversion, the row and note detail records and two unit tests (implementer
  view only). They were rewritten from D2 to D4; local scans
  `similarity/20261217T084929Z-44949` and `similarity/20261217T091636Z-59087`
  (on the final tip) pass.
- CodeRabbit's review of the first push: the bridge-call registry test
  expectation (fixed), a preview window not registering scene activity (Mac
  windows now keep the collection open), the intake's shared host across
  overlapping deliveries (each delivery routes with its own), `openHome()`
  after an import, FFI reads without `Result`, decodes not cancellable on
  close (a `close()` export stops them; reads are drained), synthetic deck ids
  colliding with negative package ids, notes without cards counted, CSS
  `url()` and linked files not staged, literal versus encoded names, failed
  writes marked done, a hidden card's sound restarting, and two spec gaps
  (iPhone and iPad refusal, the held-slot row). All were fixed.

- CodeRabbit's later pushes were rate-limited, so Antigravity reviewed each
  later delta. It found a decode that close() could not reach (close moved to
  the control lane; renders are awaited), closing the last window mid-import
  backgrounding the collection (the hand-off now runs first), linked-name
  parsing gaps, note types of cardless notes, and races in suspending a
  hidden card. Suspending the card's pages could wait on an off-screen page,
  so a hidden card's pages now close and reopen on a new pair; the last
  round's three minor points (one page in the host, no show after close, the
  displayed side reset) were fixed.

## Checks

- Rust: `core-test/20261217T083251Z-39644` (D2 to D6 preview tests),
  earlier preview, render and FFI runs; `core-lint/20261217T083519Z-42999`.
- Swift: `swift-test/20261217T082859Z-34424` (54 tests: import model,
  real-core preview end to end, Browse card preview and window) and
  `swift-test/20261217T083308Z-39974` after the renames.
- Builds: Mac in the UI run, iOS simulator `build-app/20261217T082725Z-31970`.
- After the PR review: `core-test` preview tests, `core-lint`, Swift
  `IntervalNames` and 54 focused MeguriKit tests, the iOS build, and
  `ui-test/20261217T091226Z-53760` (both appearances) passed.
- Final tip: the preview `core-test` cases, `core-lint`, 53 focused MeguriKit
  Swift tests, the iOS build and `ui-test/20261217T122113Z-17568` (light and
  dark, with the pane hidden and shown again around a new selection) passed,
  and local `similarity` on the final tip passed. CodeRabbit's last review
  (render drain without a cap, unquoted and entity-encoded links) and the
  Antigravity check of those fixes were addressed.
- VM: `ui-test/20261217T083019Z-36532`, `MacDeckPreviewTests` light and
  dark passed: overview, table, rendered card, Front | Back, a second row,
  an empty search, Import on the preview window, the window closing after
  Done. Captures reviewed in both appearances.
- `static-checks/20261217T083425Z-42126`, `design-docs/20261217T073249Z-1872`.

## Follow-up

- A real Finder double click is not driven: from the sandboxed UI-test
  runner, `NSWorkspace` hand-off did not reach the running test app, and
  `XCUIApplication.open` relaunches it. The test hands the file to the
  intake with `-MeguriOpenFile`, the call RootView's `onOpenURL` makes. A
  manual check on a device remains, with the deferred final device checks.
- iPhone and iPad were built, not run: no simulator UI suite covers the cover.
- Memory grows with the package (all notes in RAM, by design); a package
  near `apkg::MAX_ROWS` was not measured.

## Acceptance

The unit is complete at this commit: every GitHub check on PR #342 passed at
`e8105d76c` (CodeRabbit's last pass was rate-limited; its earlier findings and
the Antigravity rounds are addressed above), with the focused local checks and
the VM run recorded in Checks. Screenshots are on the pull request.
