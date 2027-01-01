-- For the clean-up of old messages. idempotency_keys has its key on expires_at since 0002.
CREATE INDEX idx_inbox_received ON inbox (received_at);
