# Card Preview instant stepping, 2026-12-06

Unit: Card Preview instant stepping. Branch `unit/card-preview-instant`, base `63ca857e2`, session `s-20261206T183555Z-ca55fa70` (implementer). Pull request #314.

## Report

Antoine's screen recording of the Mac Card Preview window: "Click the next button is never instant. It feels laggy". The Play button "always hides and reappears on card change"; he suggested moving it before Front | Back and keeping it from flickering, and left the decisions to the implementer. Recorded in `docs/design/decisions.md` (2026-12-06 follow-up row) and contract N21.12.

## Cause

The window rendered a card only when the inspector named it, after the inspector had saved the note it left, read the new one and opened its fields' page. Play was shown only while the card had sound, and `hasAudio` was reset on every request, so it vanished on each step and moved Front | Back. The subtitle's position needed the card on screen, so it blinked too.

## Reviews

1. Codex CLI review (`codex exec -s read-only`) of `aad6c65ca`. Fixed in `a1d8ca12f`: late notices for a row the selection left took the page back; several rows or none left a card rendered ahead under another card's title; changes elsewhere left a card rendered ahead stale; a render that ended without showing its card was never retried; "Card Unavailable" waited for the inspector; the tests were weak.
2. Codex CLI review of `a1d8ca12f`. Fixed in the next commit: a save of a note the selection had left lost its redraw; the selection check ignored the list revision; a deleted note the selection had left cleared the page; a render with no media folder never counted as failed; the overlay detached the card page; Notes mode and a selection cleared before the first card; deck changes. Not changed: Play can look enabled for the instant before the next card commits, where `replay()` ignores a click (now about a frame long).
3. Codex CLI review of the last commit: see the pull request.

## Privacy

The pre-commit scan passed on every commit. `BrowseCardPreviewTests.swift` and `native-interface-contract.md` carry whole-file pins in `tools/scripts/private-scan/private_scan.py` that were already stale on `master`; this branch leaves them unchanged.

## Verification

- `tools/mg swift-test --package MeguriKit -- --filter "BrowseCardWindowTests|BrowseCardPreviewTests|BrowseInspectorTests"`: 58 passed (run 20261206T192147Z-37649); `BrowseCardWindowTests` with the last two cases: 15 passed (run 20261206T192248Z-39646). Without the inspector's selection check, the late-notice case fails (mutation check).
- `tools/mg lint-ui`: pass. `tools/mg design-docs`: pass.
- Mac UI in the test VM: `MacBrowseCardWindowTests` light and dark passed (run 20261206T192312Z-41511), with Play before Front | Back and Front | Back unmoved across Next. Earlier runs failed while the window kept a saved 520-point frame (Front | Back and More went into the toolbar's overflow menu), and once on a card text read that raced the page swap; both fixed.
- Not run: the full gate; a real collection with sound in the Card Preview (Antoine's check).
