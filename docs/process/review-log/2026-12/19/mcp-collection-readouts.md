# Collection MCP readouts

Started 2026-12-19 from 6bd878437043424334668a8358fe5c9da69344c3. One server unit. The inherited whole-app gate in [verification status](../../../verification-status.md) remains failed. This work has no client, schema or permission change.

The clock uses a valid synced offset as a fixed observation. It cannot infer zone transitions between syncs. Due calculations project expired burials without changing cards. Explicit stored-state inspection stays available. A current manual burial remains protected even if the operation did not write the day marker.

Only eligible committed actions get an undo deadline. Mandatory capture remains distinct from independent recovery. The static preview checks closed ordinals across fields and sides. The settings reader preserves FSRS slots and lengths. Native checks use bounded key batches. Duplicate grouping streams a complete bounded scope.

The Docker fixer runs started from session 1cc4db5e. Antigravity reviewed the changes and complete public files. Review corrections covered the preview work bound, comments inside hints, receipt compatibility, old summaries, cursor scope and the interval fixture. Native compilation required plain SQLite statement preparation. Tests use generated data only. Hosted checks supply similarity and provenance evidence.

## Public file decisions

Antigravity classified these exact files as PUBLIC. The session path follows the existing ledger convention.

```
fa665c0ddb616ae77966939eed421e6a924a347107eb713cd49f003626357c85  docs/process/provenance/sessions/s-20261219T190147Z-1cc4db5e.json
2453f060b159180cc52459d5895a7a60e0feae4948725e1db7125c5805b356be  server/README.md
b28424b80010690488c2166d2689a95713ff636b94d7d64386a22d95a7dff0fe  server/src/collection/mcp/card_search/advanced.rs
f4c760a4b1b6eaf82e9d8ac7f1ee04beb69078329c724924d29226a1511a9d43  server/src/collection/mcp/card_search/advanced/tests.rs
316bdda5cadd37ee27d801f27ad7737eb8720757c9b4fd467b3b93afcaa226ca  server/src/collection/mcp/history.rs
fa01993ad6e4b09566aa08da27f3ceaaf0dcee34df109eab11d5eb5c9aa25c15  server/src/collection/mcp/history/clock_tests.rs
0e3f298eea2e7a170711b7ca452bbe553b9ece602d710b545916c2f653dd9766  server/src/collection/mcp/history/native_tests.rs
ee5f7dbb62c5bafc41b20e16995519dcbe34cf2c698903029cd5b8259b08b1f6  server/src/collection/mcp/inspect.rs
f0f04bde6dbe90f3fb9900df8c6663a828de5c42d55156e6959d07bd029d5243  server/src/collection/mcp/inspect/notes.rs
e05bfed457e39d8faa5470605e3e529236e0b7d24dff20233890f8a81313e08b  server/src/collection/mcp/inspect/objects.rs
c1f14da5d759e50c869660bc3c05af5f88e9dbddc4f93460d1efd6770628dbd9  server/src/collection/mcp/inspect/previews.rs
59f2371f61bf7601545551b862ae1ce54907489a2b1813a6f72deec4de84fcb9  server/src/collection/mcp/integrity.rs
8c375e7520a298b4b2061586d5c6e94a7d58a3836b0cdaa80ae06048813e14ad  server/src/collection/mcp/management.rs
b36545c84e9c1e114296e97e8c53d5268ed3221a759d33f88405dfacc98933dc  server/src/collection/mcp/management/journal.rs
45f2800ee678741d85466e0afcd96e3bf280ae20d783edf4fa472571a7d070c2  server/src/collection/mcp/management/journal_tests.rs
ef9b5cca3b470abd9811897adb2f6fe17cfd2d1dd0cf00b053bca6d3e1ef1162  server/src/collection/mcp/management/targeted_regressions.rs
9f3d67f2aef86c6a6b5117ff7eea60cab019d73d2930874204a550eec6cf03f4  server/src/collection/mcp/manual.rs
5489ab2a6f0fc949ba51fd83d0e39aecf699870a04e1239513f5e6af1e4b3d95  server/src/collection/mcp/mod.rs
0d2af444f5c8ac6463fb7d0ec86718fe684f9549a79b73d85becf5735444e109  server/src/collection/mcp/read_registry.rs
1a0b78e6d477b13dba26d4563ce61762f6a3ac97b6875054bf5d17e9a39fdf02  server/src/collection/mcp/tests/read_group.rs
8ddcd33a08c93adc08f40a7f7ade2e5a58079f0587d0cf537e5caaa091639bda  server/src/mcp_service/management.rs
```

## Verification

Docker server tests passed 1,103 cases in 192416Z-76941. Lint passed in 192416Z-77279. Worker Rust passed 336 with one ignored in 192416Z-76887. Workerd passed 107 in 191952Z-74656 before the final two fixes. Antigravity reviewed the final nested hint handling and low-byte queue projection with no remaining findings on that patch. The index guard runs after the 64-index check in the same transaction. The sparse page test passed with its original loop bound.
