# Meguri Sync startup

Started 2026-12-19 from `a94d43dd7c7dad18ef3696bc41c2b1fa5b1983d8`. The app failures in [verification status](../../../verification-status.md) remain independent of this native server work. Server tests used generated accounts and files.

## Investigation

Before this change the server took 291.5 seconds to listen. Startup still holds the owner lock until recovery ends.

On version 8, seven calls to `check_initialized` repeated the metadata and collection checks. Media validation also walked every pinned directory for each blob. The new path keeps three complete validations, at initial open and around the OAuth extension after recovery. Versions 1 through 7 still take the ordered migration path. Startup reuses one account's media directory descriptor and rechecks the pinned bindings. Every file still goes through the same descriptor-relative checks. Startup cleanup selects eligible remote copies by account. Local requirements, restore references and unverified copies block reclamation.

## Measurements

Three isolated Docker `sync-server-test -- -E 'test(v8_cold_start_generated_media)'` runs used the same fixture, two accounts and 3,072 generated media files. These are nextest durations including setup, reopening and checking every mapping and file. They measure service restarts with a warm filesystem cache. They do not measure cold disk reads or predict a production restart time.

| Code | Run IDs on 2026-12-19 UTC | Seconds | Median |
| --- | --- | --- | --- |
| Base plus fixture | 174807Z-48321, 174859Z-48797, 174932Z-49195 | 3.761, 4.350, 4.863 | 4.350 |
| Updated server | 175321Z-50949, 175422Z-51416, 175454Z-52124 | 1.474, 1.662, 1.589 | 1.589 |

The median fell 63.5%. There is no test timing threshold.

## Review and verification

MG exports `173833Z-46201`, `174711Z-47800`, `175035Z-49596` and `175231Z-50525` cover the implementation and fixes. Rust compilation caught unsupported SQLite integer reads and statement cache calls. Antigravity reviewed the code and tests. The fixes include the OAuth transaction, checks across accounts and the exact log format.

Server lint passed in `175534Z-52486`. Initial full server run `175534Z-52764` passed 1,071 cases. The media process-kill test timed out waiting for child evidence during concurrent work and passed alone in `175754Z-53260`. Export `175855Z-53699` isolates the unrelated initial backup sweep with the existing test hook. The test now checks the signal bytes before each kill and reports early request completion. No retry or timeout increase was added.

Final Docker run `180006Z-54137` passed all 1,072 tests. Lint passed in `180007Z-54449`.

## Privacy evidence

Antigravity independently reviewed the complete public files, including comments, literals, fixtures and session metadata. These digests identify the reviewed PUBLIC revisions.

```
b51ddafcb14a6ec97c91d8ae5ad6ced4bca4682b6bc9d4cb55e89dbdebe95b7d  docs/process/provenance/sessions/s-20261219T173738Z-173173e9.json
1106043dd5ab16d116703a87f9c8500808851449c3d937e505f9901bb345c422  docs/process/provenance/sessions/s-20261219T174657Z-ad4282ec.json
4cfef1f86e323356f8d9f42932c4f9e7bd27e01dc7e5b41209114ab891c5671c  server/README.md
445ef26ff00e2fe5de41c318d7c547851eabdc75ea0f412baee437fd73765dba  server/src/accounts/mod.rs
4c8dbee4003c8fe7fddc6a0da7f1637cc6c8042f5c7b122f19bb8f9db6561db6  server/src/backup_storage/catalog.rs
364a0a8dd87b9498a1187e4cf7fcd450c74a56cd0dd7d6e015adca247386bc98  server/src/media/recovery.rs
ce20a72fde53c687b62dc95802c910c722c4638959b169a72aee89d1e4239126  server/src/storage/mod.rs
dfa18703d90169bfe93d92552722d960581632ff1f68ca493fa14ef2870df1a8  server/src/storage/oauth.rs
6f03a2469261eeb98bef2fb64d533b624cbc87c2912d1856d2aa194266ee4ca4  server/tests/backup_storage.rs
d7ebabb3e2a0f1a0653f792d09b0a32fa52ca3a1a83a2fbfb8b9df559cb57716  server/tests/cold_start.rs
745be64948419cdb134b0cb758bb51664700a23ce7f23ae861b493ddc3c781bb  server/tests/full.rs
adbda2ffee8cd3ecf7dbe0c179ca9150a3928021ab9f0982b40cd5d26b17ad05  server/tests/main.rs
0b7584c457239a1c2daf1910bb2f5364b749ae4eaf438ed8a75643d5d6bab096  server/tests/media_recovery.rs
```
