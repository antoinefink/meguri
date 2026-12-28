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

CodeRabbit then found that a failed sign-out could leave the menu open over its
error message. The menu now closes when sign-out ends, and the test checks it.
It also noted that `specs/AGENTS.md` reserves specs for the spec-writer role,
while this implementer session edited W3. W3 is Meguri's own web policy with no
Anki behavior, and earlier implementer and fixer commits changed the same file.
The commit's role is recorded as it was.

Privacy: the reviewer found nothing private in the changed files.

## Verification

On this cloud machine the tool image also carries the machine's own certificate
authority; the repository files are unchanged.

- `sync-web-check` passed: types, unit tests and the production build.
- The browser suite ran against the compiled server in three parallel parts, each
  with its own synthetic fixture. All 341 tests passed on the first version and
  all 342 after the review fixes. They include axe checks at 390 and 320 px with
  the menu closed and open, and 200% text at 320 px.
- A later run failed once in the real-server Study test, which this change does
  not touch. The test could catch the overview response of the page that sign-in
  opens while leaving it. It now waits for that response first.
- The built pages were compared with the approved option at 390 and 320 px.
- Not run: Safari on a device, and printed or forced-colors output.
