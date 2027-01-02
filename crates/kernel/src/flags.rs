//! Feature flags with a short memory.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use contracts::ports::ops::FlagSource;
use tokio::time::{Instant, timeout};

use crate::workers::{guarded, lock};

/// How long an answer is kept.
const KEPT_FOR: Duration = Duration::from_secs(30);
/// How long the source has for its answer.
const READ_LIMIT: Duration = Duration::from_secs(5);

/// Says whether a feature is on. When the source fails, the last answer stays.
pub struct Flags {
    source: Arc<dyn FlagSource>,
    /// Nothing is taken out again, so a key must be a name of the code and not a text of a request.
    flags: Mutex<HashMap<String, Arc<Flag>>>,
}

#[derive(Default)]
struct Flag {
    /// None until the first read has ended.
    answer: Mutex<Option<Answer>>,
    /// Held by the caller that reads. When that caller leaves, it is free for the next one.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Clone, Copy)]
struct Answer {
    is_on: bool,
    /// The end of the read. Counted from its start, a slow source would be asked more often.
    read_at: Instant,
}

impl Flag {
    fn answer(&self) -> Option<Answer> {
        *lock(&self.answer)
    }
}

impl Answer {
    fn is_fresh(&self) -> bool {
        self.read_at.elapsed() < KEPT_FOR
    }
}

impl Flags {
    pub fn new(source: Arc<dyn FlagSource>) -> Self {
        Self {
            source,
            flags: Mutex::default(),
        }
    }

    /// The answer that is at most 30 s old, or a new one. While one caller reads the new one, the
    /// others get the old one; before the first answer all wait. A key that was never read well is
    /// off.
    pub async fn is_enabled(&self, key: &str) -> bool {
        let flag = self.flag(key);
        let _reading = match flag.answer() {
            Some(answer) if answer.is_fresh() => return answer.is_on,
            // An old answer is good enough while another caller reads the new one.
            Some(answer) => match flag.reading.try_lock() {
                Ok(reading) => reading,
                Err(_) => return answer.is_on,
            },
            None => flag.reading.lock().await,
        };
        // Another caller may have read before this one got the lock.
        let old = flag.answer();
        if let Some(answer) = old.filter(Answer::is_fresh) {
            return answer.is_on;
        }

        let is_on = match self.read(key).await {
            Some(is_on) => is_on,
            None => old.is_some_and(|answer| answer.is_on),
        };
        *lock(&flag.answer) = Some(Answer {
            is_on,
            read_at: Instant::now(),
        });
        is_on
    }

    fn flag(&self, key: &str) -> Arc<Flag> {
        let mut flags = lock(&self.flags);
        flags.entry(key.to_string()).or_default().clone()
    }

    /// Asks the source. None when it fails, panics or is too slow.
    async fn read(&self, key: &str) -> Option<bool> {
        let (source, asked) = (self.source.clone(), key.to_string());
        let read = guarded(async move { Ok(source.is_enabled(&asked).await) });
        if let Ok(Ok(Ok(is_on))) = timeout(READ_LIMIT, read).await {
            return Some(is_on);
        }
        // Without the error: its text comes from the source and could hold anything.
        tracing::warn!(flag = key, "the flag cannot be read");
        None
    }
}
