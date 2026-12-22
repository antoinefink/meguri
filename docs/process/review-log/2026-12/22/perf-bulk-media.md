# Bulk media work without quadratic costs

Third of six performance pull requests. Started at
`ab3469507d5052399d624a4f5b67f90d32dd05d0` against `sync/media-tracking#T4,
#T6`, `media/media-files#M2, #M3, #M4` and `storage/durability`. The filtered
implementer session `s-20261222T104144Z-716dab13` exported
`cleanroom/20261222T104155Z-43537`.

## Change

- A download looks its name up in a kept folder listing instead of listing
  the whole folder for each file. The listing is used only while the folder's
  identity and times are unchanged, and never on volumes with whole-second
  times.
- Adding many files in one operation keeps its own staged names in memory
  instead of reading every staged row again for each file.
- A per-file guard that finds nothing changed no longer rewrites the stored
  check report. T6 now says so.
- An atomic file write on Apple platforms asks for one full flush instead of
  two. A refused full flush is still an error.
- Media journal statements are cached.

## Independent review

- An independent Opus reviewer found that a change made by another program
  while an install flushed to disk was taken for our own. The folder's times
  are now read right before and right after the rename, with a test. It also
  asked for the T6 amendment.
- Antigravity found that `sync_all` may accept a refused full flush, that a
  listing could be trusted when equal times do not prove an equal folder,
  and that T6 did not name the staging guard. All three are fixed.
- Accepted remainder: if another program changes the folder at the same
  instant as our rename, that change is seen only when the folder changes
  again. No path found overwrites a file. Publishing many files whose names
  collide still reads every staged row for each of them.
- CodeRabbit raised the same remainder. Not changed: `master` has the same
  outcome when a file appears between its folder read and its rename, which
  is a longer gap, and only a full folder read per file would close it.
- Session record SHA-256 (verified by the coordinator):
  `5733a0c8cb03a1908b6fdd0cfc789e78b023b7913d81d251aafe58609018037d`.
  Antigravity classified it as public operational metadata.

## Evidence

- `core-test/20261222T121826Z-70129`: 770 media, staging, download and atomic
  file cases passed in storage and sync. `core-test/20261222T122412Z-74062`:
  all 36 cases of the download file test program passed. Tests count folder
  entries read and staged rows read; no timing was measured.
- The first CI run failed three new download tests. They had never run
  locally, because the filter matched test names and theirs hold none of its
  words. The tests reused a sequence number that a committed download had
  passed; the code was right. Every new test is now confirmed to have run.
- `core-lint/20261222T112349Z-96304` and the Mac core build `core-xcframework/20261222T112402Z-96960` passed.
- Not tested: real power loss, HFS+, exFAT and network volumes.

GitHub Actions carries the broad Linux suites and the similarity result. The
inherited integration gate failure in
[verification status](../../../verification-status.md) is unchanged.
