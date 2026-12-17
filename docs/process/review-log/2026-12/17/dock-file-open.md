# Dock file opening and preview before import

Unit `dock-file-open` started at `5b5c4d846819fd616c3ee3fb77831636372e964a` on 2026-12-17. See `package/file-intake` K1, K6 and `package/deck-preview` D1, D6. Antoine's subsequent picker decision is recorded under N33. It supersedes the earlier immediate sheet for picked decks. Window drops and collection replacement keep their existing routes.

## Reproduction and review

- The earlier UI fixture entered the intake directly. The new development hook dispatches an Open Documents event to the registered handler inside the VM app. The original handler and a scene-preference change both failed to show a preview (`ui-test/20261217T141342Z-91183`, `20261217T141500Z-95596`). AppKit delivery through the app delegate showed one workspace and one deck preview. This exercises the event handler without a physical Dock drag.
- Finder classified the public fixture as `net.ankiweb.anki.apkg`. The built app had only its own identifier. The Mac document declarations now accept both sets of identifiers. No change to the user's default application.
- Antigravity found an event lifetime issue and a race when the same URL arrives twice. The hook retains its descriptor and the inbox counts deliveries. Settings now opens a preview directly because opening the workspace first hid the Import button.
- Routine privacy admission under `docs/process/provenance.md`. Antigravity independently reviewed and approved the complete generated session record `docs/process/provenance/sessions/s-20261217T135453Z-f76a83e3.json`, including its standard worktree path and public task label. Verified SHA-256 `93b79c1ce3368288f46cf2f0f05da8a22df23111c9e03c95a6c3a88a87931d10`. No historical records or matcher rules changed.

## Focused verification

- `swift-test/20261217T141918Z-2542` passed 45 tests on the picker change. `ui-test/20261217T142108Z-6683` passed File → Import through cancel and close with the collection still empty, and Welcome through import. Settings with the workspace closed failed here and in isolation at `20261217T143051Z-24270` before the direct preview action.
- `ui-test/20261217T141909Z-806` showed the workspace, preview overview and cards. A VM alert from an earlier test harness failure covered the toolbar during the inspector test. The hook now dispatches in process instead of sending a sandboxed event to itself.
- See the [verification register](../../../verification-status.md) for inherited failures. Focused checks do not replace the integration gate or manual Finder verification on a newly installed build.

## Results after the fixes

Antigravity approved the revised app diff through `60e15c12b` with no remaining findings. The app keeps the same collection object throughout its lifetime. The window action installed at first appearance still works after the workspace closes.

- `swift-test/20261217T143631Z-36134` passed all 45 focused tests. The iOS simulator build passed (`build-app/20261217T143922Z-45925`). No iOS runtime test.
- All three Mac picker journeys passed in `ui-test/20261217T143655Z-38202`, including Settings import with the workspace closed.
- The VM still had queued alerts in `ui-test/20261217T144502Z-60524`. After dismissing the matching Meguri Dev alerts, both light and dark journeys passed in `ui-test/20261217T144821Z-69121`. Each verified one workspace and one preview after Open Documents, card browsing, pane toggling, search, import and closing. Inspected the light overview capture.
- Both VM app-hosted checks passed. `mac-hosted-test/20261217T144954Z-72283` covered repeated deliveries. `20261217T145038Z-75481` checked both pairs of package identifiers in the Mac bundle.
- Privacy scan, static checks for sessions, trailers and retries, design docs and hosted Linux similarity passed on the implementation. [PR 344](https://github.com/antoinefink/meguri/pull/344) carries the CI results.
