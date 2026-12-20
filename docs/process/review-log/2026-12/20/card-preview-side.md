# Mac Card Preview keeps its side

Started 2026-12-20 from `0a2f140dff235b2c39ad36fb48d4d6a327064ce8` on `navigate`. [PR #365](https://github.com/antoinefink/meguri/pull/365) implements the owner's navigation choice in N21.12.

The standalone window owns the selection until close. It prepares the selected side before the page swap, including when a new selection overtakes a pending render. The inspector and other previews still start each new card on Front. Audio stays manual.

## Review and provenance

The filtered implementation run `20261220T112209Z-67078` produced `b51e248fb`. Antigravity reviewed the Swift diff and found no issues. Independent MG review `20261220T112828Z-75476` found that a reused page could still have a prior typed answer or scroll position. That review also checked both complete session records and paths as public operational metadata. The repository-relative files under `docs/process/provenance/sessions/` matched these SHA-256 digests.

- `s-20261220T112109Z-1b16363d.json` — `76227642ab37b16337017e00a023775d256efd6cc1ce54dc0f45746d3a1a3b2b`
- `s-20261220T112814Z-72a5224c.json` — `84581f309f866f16df5778af06e73179f2afbb0038d9c027027cccf55fdb6da6`

Run `113050Z-79871` fixed both cases in `c5ae935a1`. Reuse tests live in CardPagePairTests so they can inspect WebKit state directly. Antigravity identified a gesture zoom reset missing from the shared renderer's new visit path. Only the Mac preview uses the new entry point today. Independent review `113557Z-85884` found a timing gap before answer scripts ran. Runs `113801Z-88754` and `113840Z-89148` fixed both in `e6f5404e7`. A regression test reads the typed value from an inline answer script during both an ordinary reveal and a new Back visit.

## Focused checks

- The initial Swift suite passed 106 tests (`112708Z-72002`). The first reuse correction passed 108 (`113507Z-82758`). The Mac VM passed all three window tests in both runs (`112834Z-75810`, `113555Z-85218`).
- Design docs passed in `112843Z-77431`. The external design artifact was unavailable. The repository contract and decision log record the behavior. No controls or layout changed.
- Final app code `e6f5404e7` passed 108 Swift tests with zero skips (`113959Z-90361`). This includes direct answer script timing, scrolling with and without an answer anchor, Cards and Notes navigation, and the first committed side after a step. Antigravity raised queue ordering as a possible risk. The direct answer goes only to the idle page, after its ordered unpresentation. An unpresented question yields to queued updates before its shown hook can set typed input. Same-page reveals do not use the new visit path. No new mobile navigation or manual mobile testing.
- Independent review `114000Z-90724` found no remaining issue. It classified all contents and the path `app/Packages/MeguriKit/Sources/CardRendering/Resources/CardRuntime/runtime.js` as public source, SHA-256 `b764c510b69816389875c849549d41817777fe88c812bf964f131392d02903ee`. Full-file scan `113735Z-88401` had reported a stale snapshot on an unchanged line. Verified the new digest locally and updated just the existing path's digest. The full runtime scan passed in `114155Z-94699`. Session and trailer checks passed in `114156Z-94698`. Hooks check the added lines. Hosted similarity and integration checks are tracked on the PR. The inherited full gate remains open.
- Mac VM `113958Z-89861` passed both appearances and the inline audio interaction on the same revision.

## Pull request review

CodeRabbit also identified stale input and scrolling. The renderer tests confirmed that a direct answer starts at the top or its own answer anchor. A normal reveal keeps typed input, while an inline script on a fresh Back visit sees no old value.

Review correction `114257Z-95716` produced `df7766bf8`. Right Arrow must show the exact third answer captured via Next. A failed side change or missing presentation acknowledgement covers the stale page and disables commands. Try Again targets the requested card, even before its title arrives. It replaces the implicit focus retry. Antigravity found no further issues. The four focused Swift suites passed all 108 tests in `114608Z-96363`, including both failure paths and successful recovery. Design docs passed in `114851Z-1184`.

Mac VM `114609Z-96715` passed all three cases on the same app sources, including the exact arrow-key answer assertion in light and dark appearances and the inline audio check. Inspected generated-card window captures across the initial and final runs. The selected Back segment stays in place on the next answer. No daily-driver or private collection access.
