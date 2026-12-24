-- SPDX-License-Identifier: MIT
-- Sign-in methods beside the password (meguri-sync-web W13), since version 4.
-- Times are milliseconds, like every other time in this database.
CREATE TABLE web_passkeys(
 id TEXT PRIMARY KEY NOT NULL, account TEXT NOT NULL,
 -- The host it was made for. It works nowhere else.
 rp_id TEXT NOT NULL,
 credential BLOB UNIQUE NOT NULL,
 public_key BLOB NOT NULL, counter INTEGER NOT NULL, eligible INTEGER NOT NULL,
 transports TEXT NOT NULL, name TEXT NOT NULL, created INTEGER NOT NULL, used INTEGER
);
CREATE INDEX web_passkeys_account ON web_passkeys(account);
-- The stored hash of these accounts is not a password: every check refuses it.
CREATE TABLE web_passwordless(account TEXT PRIMARY KEY NOT NULL) WITHOUT ROWID;
-- When the holder of a browser session last proved a sign-in method, with the
-- passkeys that signed it in and last proved it, if any. Older sessions have
-- no row.
CREATE TABLE web_session_proofs(
 session BLOB PRIMARY KEY NOT NULL, verified INTEGER NOT NULL,
 signed_in_with TEXT, verified_with TEXT
) WITHOUT ROWID;
CREATE TABLE web_app_codes(
 account TEXT PRIMARY KEY NOT NULL, digest BLOB NOT NULL,
 generation INTEGER NOT NULL, expires INTEGER NOT NULL
) WITHOUT ROWID;
-- The runtime is evicted at will, so open ceremonies must outlive it.
CREATE TABLE web_challenge_key(id INTEGER PRIMARY KEY CHECK(id=1), key BLOB NOT NULL);
-- `adding` is the account that a passkey was added to, if that was the purpose.
CREATE TABLE web_used_challenges(
 nonce BLOB PRIMARY KEY NOT NULL, expires INTEGER NOT NULL, adding TEXT
) WITHOUT ROWID;
CREATE INDEX web_used_challenges_expiry ON web_used_challenges(expires);
