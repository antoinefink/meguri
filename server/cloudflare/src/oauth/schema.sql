-- SPDX-License-Identifier: MIT
CREATE TABLE cf_oauth_config(id INTEGER PRIMARY KEY,enabled INTEGER NOT NULL,key BLOB NOT NULL);
CREATE TABLE cf_oauth_sessions(hash BLOB PRIMARY KEY,account TEXT NOT NULL,generation INTEGER NOT NULL,epoch INTEGER NOT NULL,expires INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE cf_oauth_pending(hash BLOB PRIMARY KEY,request TEXT NOT NULL,expires INTEGER NOT NULL,session BLOB,account TEXT,generation INTEGER,epoch INTEGER) WITHOUT ROWID;
CREATE TABLE cf_oauth_codes(hash BLOB PRIMARY KEY,account TEXT NOT NULL,generation INTEGER NOT NULL,epoch INTEGER NOT NULL,request TEXT NOT NULL,expires INTEGER NOT NULL,grant_id TEXT) WITHOUT ROWID;
CREATE TABLE cf_oauth_grants(id TEXT PRIMARY KEY,account TEXT NOT NULL,generation INTEGER NOT NULL,epoch INTEGER NOT NULL,client TEXT NOT NULL,resource TEXT NOT NULL,write_scope INTEGER NOT NULL,created INTEGER NOT NULL,expires INTEGER NOT NULL,revoked INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX cf_oauth_grants_account ON cf_oauth_grants(account);
CREATE TABLE cf_oauth_tokens(hash BLOB PRIMARY KEY,grant_id TEXT NOT NULL,kind TEXT NOT NULL,expires INTEGER NOT NULL,consumed INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX cf_oauth_tokens_grant ON cf_oauth_tokens(grant_id);
CREATE TABLE cf_oauth_transfers(hash BLOB PRIMARY KEY,kind TEXT NOT NULL,account TEXT NOT NULL,generation INTEGER NOT NULL,epoch INTEGER NOT NULL,publication TEXT NOT NULL,revision INTEGER NOT NULL,access BLOB NOT NULL,expires INTEGER NOT NULL,file TEXT,extension TEXT,grant_id TEXT NOT NULL) WITHOUT ROWID;
CREATE INDEX cf_oauth_transfers_account ON cf_oauth_transfers(account);
CREATE INDEX cf_oauth_transfers_grant ON cf_oauth_transfers(grant_id);
CREATE TABLE cf_oauth_publications(account TEXT PRIMARY KEY,publication TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE cf_oauth_upload_sizes(file TEXT PRIMARY KEY,size INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS cf_oauth_management(grant_id TEXT PRIMARY KEY NOT NULL) WITHOUT ROWID;
