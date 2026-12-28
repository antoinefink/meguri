# API keys for other applications

Started 2026-12-28 from `a29275360d1ac9744565ac799f2c08c06ee93104`. This native server change adds the [Meguri Sync API](../../../../../specs/servers/meguri-sync-api.md): keys with read or read and write access, one HTTP address per collection MCP tool, and a card on the Connection page.

## Scope

The owner's decisions and the two process exceptions he accepted are in `docs/process/standing-decisions.md`. A key resolves to the same authority type as an OAuth grant, so admission, rechecks at commit, plans, uploads and downloads are shared with the MCP. The argument parser, dispatch and slots moved into functions that both transports call. The Worker compiles the shared parser and is otherwise unchanged.

## Independent review

Two separate read-only agents reviewed `9a39efc8`. The implementing session read no `oracle/`, `refs/`, `local-data/` or Anki source.

- Security and correctness: no authority bypass, and no key that outlives its revocation. A data reset or backup restore during a call answered 401 for a key that still worked; it is now a conflict. Revoking a key while the page asked for proof dropped the pending creation; rows now wait. Last use was recorded for a refused write only with logging on; it is now always recorded.
- Documentation and privacy: `store_media` saves without a preview, `recover-admin` keeps keys, and an older release cannot end them. The README and contract now say so.
- CodeRabbit: the contract said that every listed event ends work in progress. It now names those that do. Notices after a password change or reset now say that API keys keep working.
- Privacy: the documentation reviewer read every changed file at `9a39efc8` and again at `681c6227` and classified all of them as public.

## Verification

This cloud machine needs its own certificate authority inside the tool images. The dev and web images were built from the repository's Dockerfiles with that certificate added; the repository files are unchanged.

- Server: 131 focused tests on the first draft (three test mistakes, corrected), then 65 authority and API tests, and 8 key and API tests on the final code. The full suite runs in GitHub Actions.
- Worker: its 393 Rust tests passed.
- Browser: the first real-server run passed 171 of 172. The remaining test counted two cards on Connection and now expects the third. The repeated run on the final code passed all 172. The new test creates two keys, calls the API with them, changes the password and revokes one, with axe checks at 1280, 390 and 320 px.
- After merging `master` with web Study (#401): 206 focused server tests passed. The browser suite then failed two tests. Sign-in now opens Study, which the new test had to expect. Its sign-ins also used up the 20 attempts that all specs share as one client, so the Study journey got 429. The fixture's proxy now lets a spec name its own synthetic client address; the limit itself is unchanged.
