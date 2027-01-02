-- The tries of each key in its window. limit_key is a hash: no address and no e-mail stands here.
CREATE TABLE rate_limits (
  limit_key CHAR(64) NOT NULL PRIMARY KEY,
  hits INT UNSIGNED NOT NULL,
  window_ends_at DATETIME(3) NOT NULL,
  KEY idx_rate_limits_window (window_ends_at)
);
