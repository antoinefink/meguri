# Less disk and idle work on the sync server

Second of six performance pull requests. Started at
`6978a529a3d312970d2a00a589d8d2111c20c2e9` against `sync/meguri-provider#MP5`.
The filtered implementer session `s-20261222T102251Z-94af1d3d` exported
`cleanroom/20261222T102319Z-26638`.

## Change

- A media upload batch syncs every file, renames every file, then syncs the
  directory once. It synced the directory twice for each file. Nothing is
  indexed or returned before the directory sync.
- A collection snapshot waits only when the source is busy or locked. It
  waited 5 ms after every 128 pages, about one second for each 100 MB of
  4 KiB pages.
- Incoming rows and deletions prepare each statement once per call, and a
  chunk decodes each note type once.
- The round sweeper enters the blocking pool only while a slot holds a round.
- Release builds use thin LTO and one codegen unit. The effect on speed, size
  and build time was not measured.

## Independent review

- An independent Opus reviewer found no correctness or durability defect, and
  two test gaps, both closed: the upload test now counts real directory syncs
  through the helper every publication uses, and the expiry test checks when
  the sweeper runs.
- Antigravity found that the sweeper resumed for good after the first round,
  because an account's slot outlives its rounds. Fixed: it now checks for a
  held round, with a test. It found the rest sound.
- The first CI run found that the Cloudflare Worker, which compiles the
  server's collection files, no longer built: the new statement helper sat in
  a file the Worker replaces. The helper now has its own shared file, and the
  new tests compare error codes, which both builds can do.
- Session record SHA-256 (verified by the coordinator):
  `9fe4bd9d040723e8d6082b1ce16224baf57f188d7f590cbe7d2183295008661d`.
  Antigravity classified it as public operational metadata; its local
  checkout path is an accepted part of the record format.

## Evidence

- `sync-server-test/20261222T105106Z-59559`: 1,427 cases passed.
- `sync-server-lint/20261222T105442Z-59558` passed.
- After the Worker fix: `sync-cloudflare-rust-test/20261222T113405Z-13367`
  (347 cases), `sync-cloudflare-check/20261222T113453Z-15044` (native and
  Wasm), `sync-server-test/20261222T113526Z-15886` (1,427 cases) and
  `sync-server-lint/20261222T113808Z-19355` passed.
- Two earlier runs, `sync-server-test/20261222T104130Z-40516` and
  `sync-server-lint/20261222T104136Z-40878`, failed before compiling because
  the new worktree had no web dependencies. `sync-web-deps --install` fixed it.
- Power loss was not tested; the crash case uses SIGKILL and injected failures.

GitHub Actions carries the broad Linux suites and the similarity result. The
inherited integration gate failure in
[verification status](../../../verification-status.md) is unchanged.
