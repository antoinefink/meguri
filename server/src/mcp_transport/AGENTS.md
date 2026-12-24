# MCP adapter

- Original tools-only HTTP adapter; no SDK, session authority or outbound I/O; diagnostics allow only fixed stage/operation/outcome/reason metadata, an optional typed fixed detail, numeric HTTP status and elapsed milliseconds. The one exception is M17 (`activity.rs`): text agents write for the operator, with the client ID and a keyed connection tag, only after the bearer is verified and only through `activity::log_text`. Validate dispatch before deriving scopes; only the authorizer parses credentials.
- Mount only the exact `/mcp` method router; keep method rejection there, never add a second application fallback. Preserve native/browser ingress and fallback.
- Generated fixtures grant no OAuth, hosted-client or collection acceptance. Backend owns grant/publication rechecks and bounded collection work; see module docs.
