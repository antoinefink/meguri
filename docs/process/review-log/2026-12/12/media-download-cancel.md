# Stop cancelled media downloads during hashing and staging

Started at `0d5c911b00593777794456274cf53dd5c16272bd` against `sync/media-sync#Y8, sync/media-sync#Y9, sync/meguri-provider#MP5, engine/jobs#J4`. The filtered implementer session
`s-20261212T155100Z-096ec978` exported `cleanroom/20261212T160251Z-73786`.

## Independent review

The independent sync reviewer found that a store-reading cancellation
callback could deadlock under the journal guard. The revised path probes
outside the guard on both cached and fresh observations and retains the
existing authorization check under the guard immediately before install.
A filesystem call or a separate folder rescan may still delay shutdown.
The reviewer confirmed the lock fix and a regression fixture with
different file lengths so it also forces a refresh on coarse timestamps.

The independent source reviewer checked the complete session record and
classified it as public operational metadata. The coordinator verified
SHA-256 `83c07dc125dba51a5a5fcfef4d545a655ba53a25aacad01db52bdd5cfa9106a3`.

## Focused evidence

- `core-test/20261212T160334Z-74195` passed 116 storage, provider and
  sync cases. They interrupted payload hashing, staging, directory walking
  and collision hashing before and after staging. Tests checked original
  bytes, cursor, pending intent, cleanup, reuse, genuine I/O errors and
  journal availability during every probe.
- `core-lint/20261212T155818Z-71541` found unnecessary test clones.
  The borrowed comparisons passed `core-lint/20261212T160340Z-74830`.

The commit hooks and static checks cover privacy and provenance. The PR
carries the Linux similarity result. The [shared Rust batch gate](../../../verification/gates.md#rust-performance-batch)
failed on December 12. Unit acceptance remains open.
