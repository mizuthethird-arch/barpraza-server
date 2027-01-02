//! The checks that a route makes before it changes something.

pub mod csrf;
pub mod pin_guard;
pub mod read_cookie;
pub mod refuse;

use axum::http::HeaderMap;

/// The value of a header that came once. None for an empty one, for one that is not plain ASCII, and
/// for one that came more than once: nobody can say which of them counts.
fn single_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    let is_single = values.next().is_none();
    (is_single && !value.is_empty()).then_some(value)
}
