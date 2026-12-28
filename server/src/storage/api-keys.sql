-- SPDX-License-Identifier: MIT
-- API keys (meguri-sync-api P1). Separate from OAuth grants: they do not
-- expire, survive credential generations and are not retired at startup.
CREATE TABLE IF NOT EXISTS api_keys (
 id TEXT PRIMARY KEY NOT NULL,
 account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
 hash BLOB UNIQUE NOT NULL CHECK(length(hash)=32),
 name TEXT NOT NULL,
 write_access INTEGER NOT NULL CHECK(write_access IN (0,1)),
 created_at INTEGER NOT NULL,
 last_used_at INTEGER
);
CREATE INDEX IF NOT EXISTS api_keys_account ON api_keys(account_id);
