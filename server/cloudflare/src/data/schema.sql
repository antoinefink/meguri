-- SPDX-License-Identifier: MIT
-- Installed only with fresh authority metadata, in its creation transaction.
CREATE TABLE data_settings(id INTEGER PRIMARY KEY, token_key BLOB NOT NULL);
CREATE TABLE data_payloads(account TEXT NOT NULL, file TEXT NOT NULL, size INTEGER NOT NULL, digest BLOB NOT NULL, PRIMARY KEY(account,file)) WITHOUT ROWID;
CREATE TABLE data_points(id TEXT PRIMARY KEY, account TEXT NOT NULL, created INTEGER NOT NULL, kind TEXT NOT NULL, file TEXT NOT NULL, size INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX data_history ON data_points(account,created DESC,id);
CREATE TABLE data_point_media(point TEXT NOT NULL, name TEXT NOT NULL, blob TEXT NOT NULL, size INTEGER NOT NULL, sha1 TEXT NOT NULL, digest BLOB NOT NULL, PRIMARY KEY(point,name)) WITHOUT ROWID;
CREATE INDEX data_retained_blob ON data_point_media(blob);
CREATE TABLE data_media_files(account TEXT NOT NULL, blob TEXT NOT NULL, size INTEGER NOT NULL, sha1 TEXT NOT NULL, digest BLOB NOT NULL, PRIMARY KEY(account,blob)) WITHOUT ROWID;
