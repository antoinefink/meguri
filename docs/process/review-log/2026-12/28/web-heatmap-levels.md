# Web activity heatmap levels

Start `dfdc333b` on 2026-12-28. Antoine compared the web Study page with the iOS
app: the web heatmap was almost one color. He asked for a fix, its pull request,
the follow-up and the merge.

## Change

- The web used fixed limits, so any day with 30 or more reviews had the darkest
  shade. It now uses the levels of `specs/stats/activity-heatmap.md` AH7, as the
  native app does, over the 26 weeks it shows. The colors are unchanged.

## Independent review

A separate reviewer read the change without running it and found no defect. The
levels match AH7 and the native code. The changed and new files hold synthetic
data only.

## Verification

- A unit test checks the AH7 table. A browser test checks that 175 days of 200 to
  374 reviews use four shades. The old limits gave them one.
- The type check passed. The Study page was viewed in Chromium in light mode.
- The Study browser file ran on a static build, without the real server's card
  frame. All tests of the Study page's activity passed. The tests that open a
  card need that frame and could not run there.
- Not run: `sync-web-verify` and Safari.
