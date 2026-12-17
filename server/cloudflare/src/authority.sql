-- SPDX-License-Identifier: MIT
PRAGMA user_version=2;
CREATE TABLE installation(id INTEGER PRIMARY KEY CHECK(id=1), claimed INTEGER NOT NULL, closed INTEGER NOT NULL, high_clock INTEGER NOT NULL);
INSERT INTO installation VALUES(1,0,0,0);
CREATE TABLE accounts(
 id TEXT PRIMARY KEY, username TEXT UNIQUE NOT NULL, password TEXT NOT NULL,
 generation INTEGER NOT NULL, epoch INTEGER NOT NULL, enabled INTEGER NOT NULL,
 administrator INTEGER NOT NULL, current TEXT NOT NULL, revision INTEGER NOT NULL,
 media_usn INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE hostkeys(digest BLOB PRIMARY KEY, account TEXT NOT NULL, generation INTEGER NOT NULL, expires INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX hostkey_account ON hostkeys(account);
CREATE TABLE stages(id TEXT PRIMARY KEY, account TEXT, generation INTEGER, epoch INTEGER, expires INTEGER NOT NULL, route TEXT NOT NULL) WITHOUT ROWID;
CREATE INDEX stage_expiry ON stages(expires);
CREATE TABLE buckets(name TEXT PRIMARY KEY, window INTEGER NOT NULL, count INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE media_names(account TEXT NOT NULL,name TEXT NOT NULL,usn INTEGER NOT NULL,blob TEXT,PRIMARY KEY(account,name)) WITHOUT ROWID;
CREATE INDEX media_cursor ON media_names(account,usn);
CREATE TABLE media_blobs(account TEXT NOT NULL,blob TEXT NOT NULL,size INTEGER NOT NULL,sha1 TEXT NOT NULL,sha256 BLOB NOT NULL,PRIMARY KEY(account,blob)) WITHOUT ROWID;
