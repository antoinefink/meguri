-- SPDX-License-Identifier: MIT
CREATE TABLE IF NOT EXISTS oauth_management (
 grant_id TEXT PRIMARY KEY NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS oauth_preview_media (
 grant_id TEXT PRIMARY KEY NOT NULL REFERENCES oauth_management(grant_id) ON DELETE CASCADE
);
