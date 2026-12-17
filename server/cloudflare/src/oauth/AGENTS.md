# Worker OAuth/MCP

- The host serializes every metadata operation and file publish/retirement in one rollback boundary. Never convert a post-publication error to an HTTP-success tool error. Token savepoints contain metadata only; replay revocation returns `Ok(Response)` so it commits.
- Private `set_enabled` is the only opt-in. Track the single validated `__Host-meguri-session` value on login/renewal/dispatch; forget it on logout. Ignore auxiliary cookies and reject duplicate session cookies. Never supply browser authority to machine routes.
- Rotate `collection_replaced` on full replacement, restore and data reset, never ordinary copy-on-write edits. Credential invalidation uses `revoke_account`; data-only reset preserves grants and sessions.
- The streaming host owns export capacity, byte reservation, deadline and retirement. Clear ephemeral transfers on engine restart. Shared collection modules must use the Wasm-safe VFS and bounded search fallback.
