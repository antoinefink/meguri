-- SPDX-License-Identifier: MIT
CREATE TABLE IF NOT EXISTS oauth_management (
 grant_id TEXT PRIMARY KEY NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE
);
