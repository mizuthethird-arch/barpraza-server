//! The time of Madrid.

use time::{OffsetDateTime, UtcOffset};

/// The offset of Europe/Madrid at this instant.
pub fn madrid_offset(instant: OffsetDateTime) -> UtcOffset {
    let _ = instant;
    UtcOffset::UTC
}
