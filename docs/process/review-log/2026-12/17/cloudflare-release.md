# Cloudflare Sync release review

Started 2026-12-17. The batch base is 5b5c4d846. CF3 started at fa4e755eb,
CF-review at e3c98c886, and CF3-refresh at 9f421d28d. The earlier
[review](cloudflare-sync.md) records the first package inputs. The subsequent
20261217T155951Z-9010 run passed all 79 workerd cases.

## Findings and changes

Independent reviews of the earlier snapshot found eleven confirmed issues
and one unverified failure mode. Antigravity also reviewed storage, recovery,
media, sync ownership, authentication, browser behavior, operator tools, the
client harness and distribution. The structured cross-model request did not
produce a usable review. Direct Antigravity reviews did, including a recheck
of rollback, concurrent media, delayed abort and SQLite statistics.

- Keep media and collection revisions independent. Fence pending sync requests
  across revocation and round replacement. Preserve the active owner's work
  when another client sends finish. Restore the exact accounting snapshot
  on rollback. Preserve planner statistics across normal sync.
- Fence delayed MCP mutations across replacement. Reset tickets on an engine
  restart. Report attachment conflicts precisely, omit unavailable direct
  file tools and allow browser navigation to authorization with consent
  protections intact. Keep the grants summary usable when MCP is disabled.
- Bound fragmented writes and index media ownership by blob. Exercise startup
  and daily capture with a missing block in one account. The healthy account
  stays usable and prior recovery history survives.
- Prove pending upload admission before revocation. Test the object entry point
  directly for binding mismatches. Compare committed bytes before a second
  native download changes sync metadata. The previous fixture and two checks
  based on repeated native downloads failed in 20261217T162233Z-68185.

## Verification

- sync-cloudflare-test 20261217T162855Z-81761 passed 198 Rust tests and
  all 105 workerd tests. One optional benchmark was ignored. The native
  sync-server-test 20261217T162528Z-74690 passed 530 tests.
- sync-cloudflare-build 20261217T163142Z-91121 and sync-cloudflare-notices
  20261217T163156Z-91574 supplied cloudflare-distribution assemble
  20261217T163209Z-91113. Check 20261217T163251Z-94268 reproduced the
  package. sync-cloudflare-browser 20261217T163303Z-94744 passed eight checks.
- cloudflare-provider 20261217T163240Z-92916 passed six phases on Workers Free
  with the rebuilt engine. Two synthetic clients made 28 collection and 16
  media requests. The temporary host used a route and expiry guard and no web
  assets. Observed maxima were 25,165,824 bytes of Wasm linear memory and
  2,158,592 bytes of SQLite storage. These figures describe a small fixture.
  The test Worker, namespace and admission credentials were removed.
- Independent non-author privacy reviews covered complete public contents,
  embedded data, comments and paths, with exact hashes checked on both sides
  of review. All 67 session records retain their original commits. All 174
  distributed files matched reviewed bytes. The engine matched the test,
  release and hosted inputs. The release manifest SHA-256 is
  e70ce5b0ec3e1596ee8ce72f297c74ec5b7092211eda2773bceeaf33281563ca.

These are focused server checks. The inherited full application gate remains
failed as recorded in the verification register. No real collection, account
migration or interactive GitHub template authorization was exercised.
