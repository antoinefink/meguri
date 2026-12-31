-- SPDX-License-Identifier: MIT
CREATE TABLE IF NOT EXISTS oauth_management (
 grant_id TEXT PRIMARY KEY NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS oauth_preview_media (
 grant_id TEXT PRIMARY KEY NOT NULL REFERENCES oauth_management(grant_id) ON DELETE CASCADE
);
-- New consent proof is independent of historical management/media approvals.
CREATE TABLE IF NOT EXISTS oauth_permissions_v2 (
 grant_id TEXT PRIMARY KEY NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE
);
-- What a client's own document said when the grant was approved (M19).
CREATE TABLE IF NOT EXISTS oauth_client_documents (
 grant_id TEXT PRIMARY KEY NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE,
 redirect TEXT NOT NULL,
 name TEXT NOT NULL
);
