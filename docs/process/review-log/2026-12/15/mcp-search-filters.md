# MCP search by date, note type and order

Started from `ee954a7f71088bf4c700efafb7974ff62289edeb`. A Claude user asked
whether Meguri held the cards created yesterday. `search_notes` accepted
only text, a deck or a tag, required one of them and returned notes
oldest first. The agent paged through whole decks and could not answer.
It then tried `download_collection`, whose text result pointed at
`download_token` in `structuredContent` without containing it. That host
gives the model only the text, so the token never reached the agent.

## Scope

- `search_notes` adds `added_since` and `added_before` (note ID as Unix
  milliseconds), `edited_since` and `edited_before` (`mod` seconds),
  `note_type_id` and `order` (`oldest_first`, `newest_first`). Timestamps
  are strict RFC 3339 with an offset. A paged search with no filter lists
  every note. Results add `added_at` and `edited_at`.
- Added bounds narrow the note-ID range of all four drivers: derived
  postings, scoped deck SQL, the global keyset fallback and the streamed
  scan. A search on dates or note type alone reads no field text and uses no
  text bytes. Only deck, tag or text searches schedule a derived index.
- Download and upload results put their single-use credential in the
  text content once, with an instruction not to repeat it in chat.
- Spec: `specs/servers/meguri-collection-mcp.md` M4, M5, M7, M8, M9.
  The orchestrator made the spec decisions under the standing delegation.

## Provenance and review

- Session `s-20261215T110749Z-c7fc61a8`. Antigravity (`agy -p`), a
  non-author, reviewed the complete record and classified it PUBLIC.
  SHA-256 `c6c3341119e15bbf7c565317fa4f6fabfab7dd4c88f2a3e16e753bab2fe05434`.
- Implementation export `cleanroom/20261215T110940Z-64370` (Codex
  gpt-6.1-sol). The orchestrator added the metadata lookup short cut,
  timestamp schema descriptions and the search error wording. The
  pre-commit privacy scan flagged four new comment and identifier lines;
  they were reworded and `private/20261215T112535Z-68740` passed.
- First independent Antigravity review: no bugs. Risks fixed in export
  `cleanroom/20261215T113423Z-69878`: metadata-only searches scheduled
  unusable index builds, unguarded `mid`/`mod` projections, an O(n)
  lookahead, order error wording, and missing ID-edge, page-work,
  driver-handoff and derived-metadata tests. The orchestrator fixed two
  test integer conversions that did not compile.
- Second review: item 6 (size checks before the byte stop) is existing
  behaviour from the base commit and stays unchanged; the reviewer
  agreed. The orchestrator fixed item 7 (invalid stored types now charge
  their bytes, so a partly used budget ends the page first) and item 8
  (order checked after null, type, unknown-member, exact-lookup and paging
  checks). The final review found no remaining bugs.

## Spec authorship

CodeRabbit noted that the spec commit carried implementer authorship and
that the new interface names were missing from `servers/interop-vocab.txt`.
History is not rewritten. Spec-writer session `s-20261215T115920Z-3a2fb59f`
adopted the sections in `23805f3ba`, added the nine names and clarified the
wording an Antigravity complete-content review raised. Antigravity
classified the spec (`82cf1e3efef59ea7f7f938d3076069c3a49f1f29f6340aabc309001a71658f5a`)
and session record (`310db0ac7784ebf092e4a72abd17247bbffdd8dba8af2be17d27528c0c4e2a6d`)
as PUBLIC. It found that the spec now agrees with the server code.

## Checks

- Baseline `sync-server-test/20261215T111201Z-66222` passed 509 tests.
- `sync-server-test/20261215T114834Z-73128` passed 530 tests after the
  fix rounds; `sync-server-test/20261215T115331Z-74952` passed 530 with
  the final input validation. Server lint passed in
  `sync-server-lint/20261215T115536Z-75568`.
- Privacy scans `private/20261215T114242Z-72033`,
  `private/20261215T115034Z-74048` and `private/20261215T115600Z-75904`
  passed. Hosted CI runs the similarity gate.

## Follow-up

- Hosted ChatGPT and Claude checks for the new filters remain with the
  existing M7 real-host evidence. Claude may still be unable to send an
  authenticated GET from its own tools; the date filters remove the need
  to download the collection for this question.
- `sync-server-mcp-bench/20261215T115857Z-76637` covers point operations.
  Warm exact lookup p95 was 1.30 ms on the large fixture, with edits and
  creates under 60 ms. No M7 acceptance is claimed.

## Filter search benchmark

Follow-up base `1ff09aee3811e42dd5054e4a68ce52c2c9f07a40`. The release
benchmark now samples one bounded page for four new search shapes after its
point operations. `sync-server-mcp-bench/20261215T121853Z-81171`, three runs
per fixture, 20 MB and 200 MB generated collections, single samples:

| Search | 20 MB | 200 MB |
| --- | --- | --- |
| Newest page, no filter | 1.2–2.0 ms | 1.2–1.3 ms |
| One added day, newest first | 0.9–1.2 ms | 0.9–1.2 ms |
| Edited since, metadata scan | 3.0–5.4 ms | 19.7–22.4 ms |
| Note type, newest first | 0.8–1.5 ms | 0.9–1.0 ms |
| Existing absent text term | 15–20 ms | 73–147 ms |

Every filter page returned 20 notes with a cursor and no work-limit stop.
All four use the streamed driver. Every generated note has note type 10, so
the note-type row is a best case; a rare note type scans like the edited
row. Deck-scoped date searches were not sampled.
The shared runner does not meet the M7 resource conditions, so these are
observations, not acceptance.

Antigravity reviewed the benchmark change and note and classified them
PUBLIC. It noted the note-type best case and a possible deadline stop on a
loaded runner; the note is qualified and the assertion accepts that stop.
`sync-server-test/20261215T122355Z-81967` passed 530 tests and
`sync-server-lint/20261215T122532Z-82428` passed.

## Production deployment

At Antoine's request on 2026-12-15, the production Meguri Sync backend
moved from revision `1e77f104` to `6f8d05c3b` (image digest
`sha256:604e2b17092ce71ea6b69c4072597720d5e09e16c3c0b2ab1dabbcba8a45f4c3`).
Between those revisions `server/` changed only this unit and test
infrastructure, with no storage changes. Under the host's upgrade lock the
backend was stopped, its data volume archived on the host, and the pinned
runtime digest replaced with the previous environment file kept. The
proxy was not changed.

The backend took about four minutes of CPU-bound startup before listening;
the proxy returned 502 meanwhile, as in the November 26 restart. After that
`/api/status` returned 200. Through the Claude connector, an invalid
`added_since` returned the new `invalid_search` message, and a
newest-first search after 2099-01-01 returned an empty, exhausted page,
which reads no notes.
