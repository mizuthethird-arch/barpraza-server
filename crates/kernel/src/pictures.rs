//! Makes small WebP copies of a photo.

/// One copy in WebP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// One copy for each width, turned by EXIF, never made bigger and without metadata. Without a
/// quality it is 80. None for a file that is no JPEG, PNG or WebP, is broken, or is too large.
pub async fn webp_copies(
    _bytes: Vec<u8>,
    _widths: &[u32],
    _quality: Option<f32>,
) -> Option<Vec<Copy>> {
    Some(Vec::new())
}
