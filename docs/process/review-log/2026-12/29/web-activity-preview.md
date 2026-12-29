# Web activity day details beside the day

Start `39ddb709` on 2026-12-29. Antoine reported that hovering a day of the web
heatmap opened its details under the whole card and made the page move. He asked
for details near the pointer, above the day where the window ends below it, and
for a pull request, followed and merged when ready.

## Change

- The details were placed after the card and reached past the end of the page,
  which made the page taller while they were open. They are now fixed to the
  window and no longer count toward the page's size.
- They open 8 px under the day, or over it when there is no room under it, and
  stay inside the window. They follow the day when the page scrolls or resizes.
- They stay open across the gaps between days instead of blinking.

## Independent review

A separate reviewer read the change without running it. It found that the details
of a tapped day stayed at the window's edge after the day scrolled away. They now
hide until the day is back, and the scroll test covers it. The changed files hold
synthetic data only.

## Verification

- New tests check seven days at three window sizes, the page's size, the gaps
  between days and scrolling. They fail on the old code.
- The type check and the whole Study browser file passed on a static HTTPS build
  with the server's headers. The page was viewed in Chromium in light mode.
- Not run here: the Docker web jobs, the real server and Safari.
