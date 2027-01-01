-- One row for each message and each queue that it goes to. seq is the order of copying.
-- A dead row never leaves by itself: only a person moves it back or removes it.
CREATE TABLE queue_messages (
  queue VARCHAR(100) NOT NULL,
  message_id CHAR(36) NOT NULL,
  type VARCHAR(100) NOT NULL,
  payload JSON NOT NULL,
  traceparent VARCHAR(55) NULL,
  attempts INT UNSIGNED NOT NULL DEFAULT 0,
  next_attempt_at DATETIME(3) NOT NULL,
  leased_until DATETIME(3) NULL,
  seq BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  order_key VARCHAR(64) NULL,
  state ENUM('waiting', 'dead') NOT NULL,
  last_error VARCHAR(64) NULL,
  died_at DATETIME(3) NULL,
  PRIMARY KEY (queue, message_id),
  UNIQUE KEY uq_queue_messages_seq (seq),
  KEY idx_queue_messages_state (queue, state, seq),
  KEY idx_queue_messages_order (queue, order_key, seq)
);

-- The last run of each daily job.
CREATE TABLE job_runs (
  name VARCHAR(100) NOT NULL PRIMARY KEY,
  last_run_at DATETIME(3) NOT NULL
);
