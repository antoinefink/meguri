# Worker runtime

- This is an independent Rust workspace. Adopt exact Cargo and npm locks through `tools/mg sync-cloudflare-resolve`. Build and test jobs stay locked and offline.
- Rust owns protocol, credentials and metadata SQLite. Control fields are length-prefixed UTF-8 bytes. Protocol bodies never pass through JavaScript JSON. Only bounded offsets, lengths and block numbers use JS Number. Wasm i64/u64 uses BigInt.
- New files are private and expiring. Synchronous publication commits metadata, pointers and blocks together. Never await between Rust authorization and host publication. Retained round pages stay private until finish. Revocation and cutover retire retained runtimes before acknowledgement.
- Keep API.md aligned with production `worker/service.mjs` and Rust interfaces. Public endpoints never expose file IDs, database reads, instance internals, operator commands or failure controls. Tests use synthetic requests, real expiry and actual Miniflare disposal.
- Keep external storage and attachment URL imports disabled. MCP requires explicit operator enablement and the claimed HTTPS origin. Never add paid resources or change billing through setup or recovery.
