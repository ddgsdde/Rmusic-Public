CREATE TABLE IF NOT EXISTS catalog_merge_suggestions(
  id TEXT PRIMARY KEY, kind TEXT NOT NULL, left_id TEXT NOT NULL, right_id TEXT NOT NULL,
  evidence TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending', created_at INTEGER NOT NULL,
  revision INTEGER NOT NULL DEFAULT 0, alias_revision INTEGER,
  UNIQUE(kind,left_id,right_id)
);
CREATE INDEX IF NOT EXISTS catalog_merge_status ON catalog_merge_suggestions(status,created_at DESC,id);
CREATE TABLE IF NOT EXISTS catalog_merge_actions(
  id INTEGER PRIMARY KEY, suggestion_id TEXT NOT NULL REFERENCES catalog_merge_suggestions(id),
  action TEXT NOT NULL, user_id TEXT NOT NULL, created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS catalog_merge_action_history ON catalog_merge_actions(suggestion_id,id);
