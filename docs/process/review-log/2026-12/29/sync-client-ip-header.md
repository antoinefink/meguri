# Client address from CF-Connecting-IP

Start `39ddb709` on 2026-12-29. Antoine asked to remove the nginx container in
front of the production sync server, and to have the pull request merged and
deployed. He accepts downtime for the change.

## Change

- `serve` accepts `--client-ip-header`, with `x-forwarded-for` (default) or
  `cf-connecting-ip`. The trusted peer rule is unchanged.
- Cloudflare only appends to an `X-Forwarded-For` that the client sent, and the
  server refuses a list. `CF-Connecting-IP` always holds one address.
- The header is not used merely because it is present: behind another proxy, a
  client could set it and evade the attempt limits.

The implementation ran in `tools/mg cleanroom`. The coordinator reworded one test
comment that the private-word hook refused, and rewrote the README part after review.

## Independent review

- Codex read the complete changed files. It found the header handling sound and
  classified the five files as public. It asked the README to say that every host
  process that can reach the port is trusted, that Cloudflare must redirect to HTTPS
  and route the exact hostname, that a buffering proxy still protects request slots,
  and that MCP media uploads have 10 seconds in total. The README now does.
- Antigravity read the source and README diff and approved. Its wording note on the
  Host header is applied. Option values stay lowercase and exact, as for log levels.

Production already ran nginx with request buffering off, so removing it does not
change slow uploads there. Cloudflare redirects HTTP, and the tunnel routes only the
exact hostname; both were checked on 2026-12-29.

`server/src/httpapi/mod.rs` is pinned in `server/web/scripts/audit-assessment.json`.
The change reads another request header and touches no web build input or served
asset, so only that file's size and digest were refreshed.

## Verification

- Focused server tests, server lint and static checks passed. One test starts the
  real binary and shows separate attempt budgets for two addresses.
- The first pull request run stopped before the server tests on the stale pin above.
