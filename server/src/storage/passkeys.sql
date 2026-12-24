-- SPDX-License-Identifier: MIT
-- Sign-in methods beside the password (meguri-sync-web W13).
CREATE TABLE passkeys (
 id TEXT PRIMARY KEY NOT NULL,
 account_id TEXT NOT NULL REFERENCES accounts(id),
 -- The host it was made for. It works nowhere else.
 rp_id TEXT NOT NULL,
 credential BLOB UNIQUE NOT NULL CHECK(length(credential) BETWEEN 16 AND 1023),
 public_key BLOB NOT NULL CHECK(length(public_key)=65),
 counter INTEGER NOT NULL CHECK(counter BETWEEN 0 AND 4294967295),
 eligible INTEGER NOT NULL CHECK(eligible IN (0,1)),
 transports TEXT NOT NULL,
 name TEXT NOT NULL,
 created_at INTEGER NOT NULL,
 last_used_at INTEGER
);
CREATE INDEX passkeys_account ON passkeys(account_id);
-- The stored hash of these accounts is not a password: every check refuses it.
CREATE TABLE passwordless (
 account_id TEXT PRIMARY KEY NOT NULL REFERENCES accounts(id)
);
-- When the holder of a browser session last proved a sign-in method, with the
-- passkeys that signed it in and last proved it, if any. Older sessions have
-- no row.
CREATE TABLE session_proofs (
 session BLOB PRIMARY KEY NOT NULL REFERENCES credentials(hash) ON DELETE CASCADE,
 verified_at INTEGER NOT NULL,
 signed_in_with TEXT,
 verified_with TEXT
);
CREATE TABLE app_codes (
 account_id TEXT PRIMARY KEY NOT NULL REFERENCES accounts(id),
 hash BLOB NOT NULL CHECK(length(hash)=32),
 generation INTEGER NOT NULL,
 expires_at INTEGER NOT NULL
);
PRAGMA user_version = 9;
