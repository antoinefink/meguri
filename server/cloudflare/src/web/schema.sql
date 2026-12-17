-- SPDX-License-Identifier: MIT
-- Additional authority metadata. U1's accounts remain the only identity store.
CREATE TABLE web_installation(id INTEGER PRIMARY KEY, version INTEGER NOT NULL, origin TEXT, setup_digest BLOB);
INSERT INTO web_installation VALUES(1,1,NULL,NULL);
CREATE TABLE web_sessions(
 digest BLOB PRIMARY KEY, account TEXT NOT NULL, generation INTEGER NOT NULL,
 expires INTEGER NOT NULL, renewed INTEGER NOT NULL, revoked INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX web_sessions_account ON web_sessions(account);
CREATE TABLE web_capabilities(
 digest BLOB PRIMARY KEY, kind TEXT NOT NULL, issuer TEXT NOT NULL,
 issuer_generation INTEGER NOT NULL, target TEXT, target_generation INTEGER,
 expires INTEGER NOT NULL, state TEXT NOT NULL
) WITHOUT ROWID;
CREATE INDEX web_capabilities_target ON web_capabilities(target);
CREATE INDEX web_capabilities_issuer ON web_capabilities(issuer);
CREATE TABLE web_attempts(id INTEGER PRIMARY KEY, bucket TEXT NOT NULL, at INTEGER NOT NULL);
CREATE INDEX web_attempts_bucket ON web_attempts(bucket,at);
CREATE INDEX web_attempts_expiry ON web_attempts(at);
-- Track historical files too; other publishers must register files before they
-- stop appearing in accounts.current, stages or media_blobs.
CREATE TABLE web_files(file TEXT PRIMARY KEY, account TEXT NOT NULL) WITHOUT ROWID;
CREATE INDEX web_files_account ON web_files(account);
CREATE TABLE web_retirements(file TEXT PRIMARY KEY, account TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE web_deletions(account TEXT PRIMARY KEY) WITHOUT ROWID;
