use axum::http::HeaderMap;

/// The first cookie of this name in all `Cookie` headers. Empty is not the same as missing.
pub fn read_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    // Not built yet.
    let _ = (headers, name);
    None
}
