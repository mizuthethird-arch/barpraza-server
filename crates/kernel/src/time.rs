//! The time of Madrid. The `time` crate has no data about zones, so the rule of the European Union
//! stands here.

use time::macros::{offset, time};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

const WINTER: UtcOffset = offset!(+1);
const SUMMER: UtcOffset = offset!(+2);

/// The offset of Europe/Madrid at this instant: summer time lasts from the last Sunday of March to
/// the last Sunday of October, and both changes come at 01:00 UTC.
pub fn madrid_offset(instant: OffsetDateTime) -> UtcOffset {
    let instant = instant.to_offset(UtcOffset::UTC);
    let is_summer = match instant.month() {
        Month::January | Month::February | Month::November | Month::December => false,
        Month::March => is_after_the_change(instant),
        Month::October => !is_after_the_change(instant),
        _ => true,
    };
    if is_summer { SUMMER } else { WINTER }
}

/// For a time of March or October in UTC.
fn is_after_the_change(instant: OffsetDateTime) -> bool {
    let day = instant.day();
    let weekday = instant.weekday().number_days_from_sunday();
    // `day - weekday` is a Sunday. From there it goes in whole weeks to the last one up to the
    // 31st, the last day of both months.
    let last_sunday = 31 - (31 + weekday - day) % 7;
    (day, instant.hour()) >= (last_sunday, 1)
}

/// The date in Madrid at this instant.
pub(crate) fn madrid_date(instant: OffsetDateTime) -> Date {
    instant.to_offset(madrid_offset(instant)).date()
}

/// The instant of this time of day on a date in Madrid. A time that comes twice counts the first
/// time. One that does not exist is the instant of the change.
pub(crate) fn madrid_instant(date: Date, time: Time) -> OffsetDateTime {
    let local = PrimitiveDateTime::new(date, time);
    let in_summer = local.assume_offset(SUMMER);
    if madrid_offset(in_summer) == SUMMER {
        return in_summer;
    }
    let in_winter = local.assume_offset(WINTER);
    if madrid_offset(in_winter) == WINTER {
        return in_winter;
    }
    // Neither offset fits: the hour that the change in March leaves out.
    date.with_time(time!(1:00)).assume_utc()
}
