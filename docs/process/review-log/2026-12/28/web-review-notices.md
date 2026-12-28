# Web review: false internet notice and duplicate audio button

Start `5ad346ce` on 2026-12-28. Antoine saw "This card uses content from the
internet" on a card that uses none, and asked whether the Play audio button in
the corner should stay. He left both decisions to Claude and asked for a pull
request, followed until it is ready to merge.

## Cause of the notice

- The public site is behind Cloudflare, which adds two scripts to every HTML
  page, the card frame included: Web Analytics and bot detection.
- On the first side of each card the frame ran every script in its body again,
  meaning only those of the collection's extra markup. It ran Cloudflare's too.
  The frame's policy blocked the analytics file, and the frame reported that as
  the card's content.
- Fetching the public frame document and showing a synthetic card in it gave the
  notice. The same card in the document as built gave none.

## Change

- The frame removes scripts that arrived with the document before it runs the
  card's. A card that does refer to the internet still shows the notice.
- The corner button is gone when the card has its own play button. It remains
  when the card has none and the browser blocks its audio, play buttons are on,
  or the card falls back to text. Pause audio is in the More menu.

`Cache-Control: no-transform` would stop Cloudflare from adding the scripts, but
also from compressing the frame, which loads again for each card: 205 KB instead
of 70 KB. It was not used. The browser still runs Cloudflare's inline script once
in each frame, where the policy blocks its requests.

## Independent review

A separate reviewer read the change without running it. It found that a card
reduced to its text inside the frame lost both play buttons. The frame now tells
the review screen, and a test covers it. Accepted: a template that hides its own
play button with styles gets no other one; Replay audio stays in the menu. The
changed files hold synthetic data only.

The pull request review found two more cases, both fixed with tests. A frame that
started over after showing text left both play buttons visible. A clip that goes
on while an answer is saved could not be paused by touch: More now opens then,
with only Pause audio enabled, and closes when the reply arrives.

The reviewer read that follow-up too. Opening More during a save could announce
that the card had changed on another device when the reply only brought the next
card. The reply now lets go of the menu's card first. It also closes when the clip ends by
itself, which left the keyboard focus nowhere. Tests cover both.

## Verification

- A test adds scripts to the frame document as the proxy does. It and the test of
  the single play button fail on the old code.
- The type check, the unit tests and both Study browser files passed on a static
  HTTPS build with the server's headers. One unit test needs the container's paths
  and could not run there. The review screen and its menu were viewed in Chromium.
- The public frame document with the fix applied gave no notice.
- Not run here: the Docker web jobs, which could not download packages in this
  environment, the real server and Safari.
