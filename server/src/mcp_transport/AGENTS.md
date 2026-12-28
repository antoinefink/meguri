# MCP adapter

- Original tools-only HTTP adapter; no SDK, session authority or outbound I/O; diagnostics allow only fixed stage/operation/outcome/reason metadata, an optional typed fixed detail, numeric HTTP status and elapsed milliseconds. The one exception is M17 (`activity.rs`): text agents write for the operator, with the client ID and a keyed connection tag, only after the bearer is verified and only through `activity::log_text`. Validate dispatch before deriving scopes; only the authorizer parses credentials.
- `api.rs` serves the same tools at `/api/v1/{tool}` for API keys (`specs/servers/meguri-sync-api.md`). Put behavior in the shared `call_tool`, `tool_call` or the backend, and text for language models only in the `/mcp` rendering.
- Mount only the exact `/mcp` and `/api/v1` method routers; keep method rejection there, never add a second application fallback. Preserve native/browser ingress and fallback.
- Generated fixtures grant no OAuth, hosted-client or collection acceptance. Backend owns grant/publication rechecks and bounded collection work; see module docs.
