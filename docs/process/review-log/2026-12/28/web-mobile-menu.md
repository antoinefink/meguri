# Web navigation on narrow screens

Start `a94506e7` on 2026-12-28. Antoine found the menu at the top of the phone
page crowded: seven links of the same weight on three rows, below a row with the brand and
sign-out. He asked for a design first, picked option A on the HTML options page
and asked for a pull request, its follow-up and its merge.

## Change

- One bar holds the brand mark, Study, Browse and an account button. Its menu
  holds Collection, Connection, Security, Accounts, Backup storage and Sign out.
  The bar takes 57 px at 390 px, where the previous rows took about 184 px.
- Without Study, Collection is the home and takes the first place in the bar.
- The desktop sidebar keeps its layout. Backup storage now has its own icon there
  too, because it shared Collection's.
- `specs/servers/meguri-sync-web.md` W3 required the earlier rows. It now
  describes the bar.

The design system artifact covers the native app and has no page for the web
navigation, so it needs no update.

## Independent review

A separate reviewer read the change without running it. No high-severity defect.
Fixed, each with a check where a browser test can show it:

- The bar covered the focused "Skip to content" link.
- Escape did nothing when focus was on the page, for example after a press on the
  menu's text, or in Safari after a click on the button.
- Sign out closed the menu, which hid its pending state.
- A page printed from a wide window could keep the sidebar over the content.
  Navigation is no longer printed.
- Forced colors hid whether the menu was open or held the current page.
- The 200% text check skipped the bar's own links, and nothing covered a failed
  sign-out or crossing the 48rem width.

Privacy: the reviewer found nothing private in the changed files.
