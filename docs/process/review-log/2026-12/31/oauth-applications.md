# OAuth for other applications

Started 2026-12-31, after [graded reviews](submit-reviews.md). Antoine approved OAuth
next to API keys for applications other than Claude and ChatGPT. Native server only.

## Change

- `/api/v1` accepts the OAuth access tokens of `/mcp`, with the same Read and
  Read + Write. API keys work as before. A wrong key still answers `invalid_key`; only a
  key sent without its `meguri_` prefix now looks like an access token.
- `server/compose.yaml` passes `MEGURI_SYNC_MCP_CLIENTS` into the container when set.
- A restart keeps the grants, requests and codes of clients whose record is unchanged.
  It used to end all of them. Removing a client still ends them for good.
- A grant ends after 30 days without a refresh, for every client, instead of 30 days
  after approval. Every use needs an access token of at most 15 minutes, so use implies
  refreshes.

## Decisions

- The metadata table itself limited a grant to 30 days after approval. Startup rebuilds
  that one table without the limit. The rows and the schema version stay, so an older
  release can still read the file.
- Refresh tokens that were used are now deleted 30 days after they were issued. Before,
  they ended with their grant; a grant in use would have kept them forever.
- The access token's resource stays `<origin>/mcp`. Applications send that address.
- Not changed: PKCE without a secret, exact HTTPS callbacks, 15-minute access tokens,
  rotation with replay detection, revocation, the Origin refusal and no registration
  over HTTP. An application with a custom URL scheme or a loopback callback cannot
  connect, because callbacks must be HTTPS.
- Process: Antoine accepted the two exceptions of pull request #399 for this change
  (`docs/process/standing-decisions.md`).

## Independent review

A separate agent reviewed security and correctness without running the code, then the
fixes. It found no bypass, escalation or data loss.

- A start without `MEGURI_SYNC_MCP_CLIENTS` counts as removing every client. The README
  now says at both places to set it at every start.
- The table rebuild was tested on a small stub only. A test now takes a real store with
  the old limit, fails before the commit, and upgrades it.
- Added tests for an older limited connection on `/api/v1` and for a grant that ends
  between admission and the write.
- Accepted: the server keeps at most 100,000 tokens in total. A client that refreshes
  every 15 minutes holds about 2,900 used ones, as before this change.
- Privacy: the reviewer read every changed file in full and classified all of them as
  public. The pinned hashes of the private-token scan are not refreshed here, because
  this machine has no token set.

`server/compose.yaml` is pinned in `server/web/scripts/audit-assessment.json`. The new
variable touches no web build input, so only that size and digest were refreshed.

The AI reviewer found two small points, both fixed: the README now gives `scope` and
`resource` separately, and the variable's name is in the interface vocabulary.

## Verification

- 442 focused server tests and the server lint passed on the final code, on the tool
  image described in [graded reviews](submit-reviews.md). One runs an operator client
  over HTTP through consent, the API, two restarts, a revocation and its removal.
- A container started by Compose got the variable when it was set and no variable when
  it was not.
- Not run here: a real hosted application, and the browser suite, which has no change.
