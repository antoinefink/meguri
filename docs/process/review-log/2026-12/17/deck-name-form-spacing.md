# Deck naming form: Mac row spacing, no Inside footer

Started from `2227bd243363b763491b112714d8c8910c07c587`. Antoine reported on
2026-12-17 that in the New Subdeck sheet on the Mac, Name and Parent Deck
sat too close together, and that the "Inside <parent>." line under them
added nothing.

## Scope

- `home.deckName` on the Mac: each row gets `Spacing.xxSmall` above and
  below inside the columns form. Touch layouts are unchanged.
- The "Inside <parent path>." footer is removed from D19.6, N20.3, the
  screen inventory, the model, the view and the String Catalog. Rename of
  a deck with subdecks keeps "Its N subdecks move with it.".
- Test-only routes `home/deck-name/subdeck` and `home/deck-name/rename`
  show the sheet over the sample deck tree, with no collection, for
  captures.
- Inherited fix: `settings/media/report` and `settings/media/collection`
  were registered but missing from the route lists in `TestHooksTests`
  and `RouteRegistryTests`, which failed on master too.

## Provenance and review

- Sessions `s-20261217T165036Z-7237d080` (implementer) and
  `s-20261217T170309Z-413c3a46` (spec-writer). Antigravity (`agy -p`), a
  non-author, reviewed both records and classified them PUBLIC. SHA-256
  `b206f0135b03e1d27f89a1bab98faf9cb1e9f5f5c0edf060aafbaea3069ca669` and
  `40e5f82c057d81fec6a71041432e4e452c289055a9f4595e29510570b6c9d499`.
- Written directly by the orchestrating Claude session (no cleanroom
  export): a small Swift UI change. The pre-commit privacy scan flagged a
  word in a new code comment; the comment was reworded and
  `private scan-outputs` passed.
- First Antigravity review: the two route-list tests missed the new
  routes, D19.6 still said the footer follows the form's values, and the
  capture route kept device defaults and a live clock and mounted the form
  before presenting it. All four were fixed. The follow-up review found
  no bugs.
- CodeRabbit: `DeckSearchTouchUITests` still expected the removed footer.
  It now checks the Parent Deck row's value and that no footer shows;
  it passed on an iPhone simulator in the VM (`a11y` run
  `20261217T175846Z-99888`).

## Checks

- `swift-test --package MeguriKit` filtered to `DeckNaming|DeckActionsModel`:
  23 passed. `lint-ui` and `design-docs` passed.
- VM drive `20261217T172607Z-84279`: New Subdeck and Rename, light and
  dark, on the Mac; captures on the pull request.
- VM: `DeckManagementUITests/testNameFormCreatesRenamesAndNestsAcrossResize`
  passed (`a11y` run `20261217T170723Z-57238`);
  `TestHooksTests/testBadLaunchOptionsReplaceTheAppWithTheHookError`
  passed (`20261217T172819Z-90040`); `RouteRegistryTests` standard-routes
  and unknown-route methods passed (`mac-hosted-test`
  `20261217T172908Z-92379`, `20261217T172953Z-94828`).
- Inherited failure, not fixed here:
  `DeckManagementUITests/testDeleteDeckAsksOnlyWhenCardsWouldBeLostAndUndoRestoresIt`
  fails at the assertion after Delete in the confirmation (the deck stays)
  both on this branch alone (`20261217T171310Z-60392`) and on a clean
  checkout of master `f9b85205f` (`20261217T171512Z-63439`).
