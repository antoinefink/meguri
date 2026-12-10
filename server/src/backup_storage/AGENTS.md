# Remote recovery points

- `CHUNK_BYTES` is persisted object format, not a tuning knob. No multipart or optional provider APIs.
- Retain the account backup lease and DataRoot through detached transfer completion. Publication and metadata writers never span network I/O.
- Ledger rows precede PUT and survive account deletion. Retired generations are never reused; GC and transfer share the account lease.
- Never derive Debug/Serialize on credential-bearing types or return provider errors/response bodies.
