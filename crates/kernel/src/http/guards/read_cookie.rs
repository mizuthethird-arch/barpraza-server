use axum::http::HeaderMap;
use axum::http::header::COOKIE;

/// The first cookie of this name in all `Cookie` headers. Empty is not the same as missing.
/// A value that is not UTF-8 counts as missing.
pub fn read_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    // As bytes: a letter like `ü` in another cookie must not hide this one.
    let value = headers
        .get_all(COOKIE)
        .iter()
        .flat_map(|header| header.as_bytes().split(|byte| *byte == b';'))
        .map(name_and_value)
        .find(|(found, _)| *found == name.as_bytes())
        .map(|(_, value)| value)?;
    str::from_utf8(value).ok()
}

/// A cookie without `=` is a name with an empty value.
fn name_and_value(cookie: &[u8]) -> (&[u8], &[u8]) {
    let cookie = cookie.trim_ascii();
    match cookie.iter().position(|byte| *byte == b'=') {
        Some(equals) => (&cookie[..equals], &cookie[equals + 1..]),
        None => (cookie, b""),
    }
}
