# Distribution

- This independent Rust tool consumes explicit reviewed Wasm, Worker modules,
  engine notices/licenses and an MG sync-web-build run; it never builds U1.
- template/package-lock.json, wrangler-notices.txt and registry-verification.json
  are adopted together from MG resolve output after independent review.
- Only MG's product directory is an artifact candidate. npm-deps and verification
  are private build scratch, never public distribution inputs.
