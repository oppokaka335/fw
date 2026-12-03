CREATE TABLE IF NOT EXISTS hits (
  id TEXT PRIMARY KEY,
  source TEXT NOT NULL,
  dork TEXT NOT NULL,
  url TEXT NOT NULL,
  title TEXT,
  snippet TEXT,
  found_at INTEGER NOT NULL,
  raw_hash TEXT NOT NULL UNIQUE,
  stage TEXT NOT NULL DEFAULT 'raw'   -- raw|extracted|probing|done|skipped
);

CREATE TABLE IF NOT EXISTS keys (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,             -- deepseek|zai
  host TEXT NOT NULL,                 -- api.deepseek.com|api.z.ai|open.bigmodel.cn
  secret TEXT NOT NULL,
  secret_sha TEXT NOT NULL UNIQUE,
  tier TEXT NOT NULL,                 -- rich|free|empty
  status TEXT NOT NULL,               -- ok|limited|cooling|dead
  models_json TEXT,
  balance_json TEXT,
  rpm INTEGER NOT NULL DEFAULT 1,
  concurrency INTEGER NOT NULL DEFAULT 1,
  found_at INTEGER NOT NULL,
  last_ok_at INTEGER,
  last_probe_at INTEGER,
  cool_until INTEGER NOT NULL DEFAULT 0,
  expires_at INTEGER NOT NULL,        -- found_at + 72h
  fails INTEGER NOT NULL DEFAULT 0,
  last_error TEXT,
  source TEXT,
  source_url TEXT,
  requests INTEGER NOT NULL DEFAULT 0,
  tokens INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS sources (
  id TEXT PRIMARY KEY,
  enabled INTEGER NOT NULL DEFAULT 1,
  state TEXT NOT NULL DEFAULT 'ok',   -- ok|captcha|ban|pause
  pause_until INTEGER NOT NULL DEFAULT 0,
  ok_count INTEGER NOT NULL DEFAULT 0,
  captcha_count INTEGER NOT NULL DEFAULT 0,
  raw_found INTEGER NOT NULL DEFAULT 0,
  valid_found INTEGER NOT NULL DEFAULT 0,
  last_run_at INTEGER,
  last_error TEXT
);

CREATE TABLE IF NOT EXISTS traffic (
  day TEXT PRIMARY KEY,
  requests INTEGER NOT NULL DEFAULT 0,
  bytes INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_keys_status_tier_found ON keys(status, tier, found_at);
CREATE INDEX IF NOT EXISTS idx_hits_stage ON hits(stage);
CREATE INDEX IF NOT EXISTS idx_hits_found_at ON hits(found_at);
