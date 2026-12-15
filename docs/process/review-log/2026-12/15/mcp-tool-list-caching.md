# MCP tool list caching hints

Started from `2986d6c2add94ce16777c01d23e916c754e76ae6`. After the search
filter rollout, a Claude chat still described the old `search_notes`, and
refreshing the tools on claude.ai reported "Couldn't reload tools from the
server."

## Cause

- The server's debug diagnostics showed the refresh arriving, then
  successful `discover` and `tools_list` responses. The proxy logged no
  error. The client therefore refused a response it had received.
- The `2026-07-28` revision requires `ttlMs` and `cacheScope` on
  `server/discover` and `tools/list` results. Meguri sent neither.
- The official TypeScript client 2.5.0 supplies defaults when discovery
  omits them, but requires both for `tools/list`. That matches the logs.
  This was read in the client's schemas, not run. The hosted client's own
  error is not visible, so the cause stays an inference until a hosted
  refresh succeeds against the fixed server.
- The earlier rollout check called the new filters directly. That does not
  show whether a client accepted the new list.

Separately, hosted Claude turned the top-level `oneOf` of `search_notes`
into "Provide parameters for exactly one of: (note_id)" ahead of the
description.

## Scope

- `2026-07-28` discovery and tool list results carry `ttlMs` 0 and
  `cacheScope` `private`. Other results and the `2025-11-25` lifecycle are
  unchanged.
- The `search_notes` schema has no top-level `oneOf`. Both validation layers
  still reject `note_id` beside any other member.
- The `edit_note` `anyOf` stays: its rewritten sentence is accurate.
- Spec: `servers/meguri-collection-mcp` M1, M4 and M7. M7 now requires a
  hosted tool list refresh after a release that changes the tools.

## Provenance and review

- Spec-writer session `s-20261215T142824Z-10dc76cc`, record SHA-256
  `1a59498577ac6a9a791ce8562caa452387c48b423846aed4e19e0915c36d894a`.
- Implementer session `s-20261215T143200Z-42e14214`, record SHA-256
  `9af1956c753a93c3419515c018f20514326d331462ea7cec364b7e2ce2233ba1`.
- Antigravity (`agy -p`), a non-author, read both complete records and the
  complete spec, SHA-256
  `5301c66fdf37083546a7f968cf957c76de8f02ea492083ecac96ba2618a1bcb7`, and
  classified them PUBLIC.
- Its spec review found no protocol error. Three wording points were fixed:
  complete results, the excluded keywords and debug diagnostics. The
  privacy hook then flagged one line, which was reworded before the commit.
- Implementation export `cleanroom/20261215T143223Z-96295` (Codex).
- The code review found no production defect. The orchestrator fixed its
  test points: `ping` must be a success result, every JSON response must
  keep `no-store`, and the rejected members must match the published
  properties. The step-up result on `2026-07-28` stays without its own hint
  test; this change does not touch it.

## Checks

- `sync-server-test/20261215T143956Z-99714` passed 530 tests. Two earlier
  runs stopped before any test because this worktree lacked the installed
  web dependencies.
- `sync-server-lint/20261215T144200Z-242` passed.
- The hosted refresh and the production rollout are recorded after the
  deployment. Hosted CI runs the similarity gate.
