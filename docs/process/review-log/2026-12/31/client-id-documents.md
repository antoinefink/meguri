# Applications connect by their own client ID document

Started 2026-12-31, after [OAuth for other applications](oauth-applications.md). Antoine
asked that any application can connect to the native server with OAuth without operator
setup. Contract: `specs/servers/meguri-collection-mcp.md` M19.

## Change

- An authorization request from an unknown client makes the server read the client's
  metadata document once. The client ID, callback and name are bound to the request, the
  code and the grant. Token exchange and refresh never fetch.
- The restricted download of file attachments moved to `server/src/egress.rs`. Both use
  its address check, pinned connections, limits and refusal of redirects.
- Consent, sign-in and the connection list name such a client by its hostname.
- `MEGURI_SYNC_MCP_UNKNOWN_CLIENTS=off` turns the feature off and deletes what such
  clients had.

## Decisions

- The request said `token_endpoint_auth_method` must be `none`. Draft 03 no longer
  recommends that member: it prefers `token_endpoint_auth_methods_supported` and defines a
  document with neither as `none`. The server decides by the draft. A document that names
  any shared secret is refused.
- Nothing is cached, also not a good document. The draft allows it, and the limit of 20
  reads in five minutes per address keeps the load small.
- The draft suggests ending refresh tokens when a later read shows another `client_id`.
  The server does not: anyone can cause such a read, and exchange and refresh do not fetch.
- A name that cannot be compared reliably is not refused. The hostname takes its place.
- Switching off deletes the grants instead of revoking them. An older release cannot
  validate them and would not start.

`server/compose.yaml` and the changed browser files are pinned in
`server/web/scripts/audit-assessment.json`. No dependency changed, so only their sizes and
digests were refreshed.

## Reviews

An independent reviewer read both commits against the request, the draft and the threat
cases. It found no way around the address checks, no redirect to an unverified callback
and no use of one client's grant by another. Fixed from its findings:

- A name could continue Meguri's own sentence on the consent page with quotation marks and
  full stops. Names are now plain words, shown in a row of their own.
- Built-in names could be imitated with letters and symbols that the comparison dropped.
  A second review, of the fixes, found more of them in Greek, Cyrillic, Hebrew and Arabic
  letters. Names are now shown only in plain Latin letters or in Chinese, Japanese or
  Korean; any other name gives way to the hostname, so no table of lookalikes across
  scripts is needed.
- A name could speak for Meguri. It may now mention it only as in "for Meguri".
- A document written as a JSON array was accepted.
- One address could hold all four reading slots with a slow host. Each address now has one.
- A 5xx or 429 answer of the application is reported as temporary.
- The hostname is now the largest text of the consent card, above its heading.
- The README says that a removed operator client can come back as an unreviewed one, and
  that token requests must come from a server.
- Tests for the switch's values, an older database and the new attempt pool.

Privacy: the reviewer read every changed file and classified them as public, except that
the tests named a private application. They now use a synthetic one. The pinned hashes of
the private-token scan are not refreshed here, because this machine has no token set.

## Verification

- Focused server tests for OAuth, client documents, attachments, limits, configuration and
  cold start, and the server lint. The documents come from a loopback server; real DNS and
  TLS are covered only by the unchanged code shared with attachments.
- The browser suite: 364 tests on the changed pages. Afterwards only the letter spacing of
  the hostname changed. This machine needs its proxy's certificate in the tool image for
  the dependency audit.
- Not run here: a connection from a real hosted application.
