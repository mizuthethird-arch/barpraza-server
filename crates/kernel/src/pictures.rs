//! Makes small WebP copies of a photo.

use std::io::Cursor;

use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage, RgbaImage};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
use webp::WebPConfig;

use crate::limits::picture_decode;

const MAX_PIXELS: u64 = 50_000_000;
/// For a JPEG whose decoder keeps numbers for the whole picture beside it.
const MAX_PIXELS_IN_SCANS: u64 = 30_000_000;
/// For reading the header: a PNG unpacks its colour profile there.
const HEADER_MEMORY: u64 = 16_000_000;
const DECODER_MEMORY: u64 = 200_000_000;
/// What the sums in this file may reach. The other 10 MB of the 200 are for what no sum counts: the
/// file itself, the finished copies and small buffers.
const MAX_MEMORY: u64 = 190_000_000;
const MAX_LANCZOS_MEMORY: u64 = 60_000_000;
/// WebP has no larger width or height.
const MAX_WEBP_SIDE: u32 = 16_383;
/// The length in the header of a WebP counts what stands behind these first bytes.
const BEFORE_WEBP_LENGTH: usize = 8;
const USUAL_QUALITY: f32 = 80.0;

/// One copy in WebP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// One copy for each width, turned by EXIF, never made bigger and without metadata. Without a
/// quality it is 80. None for a file that is no JPEG, PNG or WebP, is broken, is an animated WebP,
/// or is too large, for the width 0, and for a quality below 0 or over 100. One copy that would
/// take too much memory beside the largest one gives None for all.
pub async fn webp_copies(
    bytes: Vec<u8>,
    widths: &[u32],
    quality: Option<f32>,
) -> Option<Vec<Copy>> {
    let widths = widths.to_vec();
    let quality = quality.unwrap_or(USUAL_QUALITY);
    let copies = picture_decode(move || make_copies(bytes, &widths, quality)).await;
    // The log has the line of a panic already.
    copies.ok()?
}

fn make_copies(file: Vec<u8>, widths: &[u32], quality: f32) -> Option<Vec<Copy>> {
    // Without a width the file is still checked, but not the quality.
    let widest = widths.iter().copied().max().unwrap_or(1);
    let largest = largest_copy(file, widest)?;
    widths
        .iter()
        .map(|width| {
            let size = size_for(&largest, *width)?;
            if size == (largest.width(), largest.height()) {
                return encode(&largest, quality);
            }
            // The largest copy stays in the memory while a smaller one is written.
            let held = largest.as_bytes().len() as u64;
            if held + encoder_memory(size, largest.color().has_alpha()) > MAX_MEMORY {
                return None;
            }
            encode(&shrink(&largest, size), quality)
        })
        .collect()
}

/// The picture in the largest width, upright and in sRGB with 8 bits for each colour. All copies
/// are made from it.
fn largest_copy(mut file: Vec<u8>, width: u32) -> Option<DynamicImage> {
    if image::guess_format(&file).ok()? == ImageFormat::WebP {
        // The decoder reads some bytes behind the end, and could find an animation there.
        file.truncate(webp_end(&file)?);
    }
    let work = decoder_work(&file)?;
    let mut reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .ok()?;
    reader.limits(memory_limit(HEADER_MEMORY));
    let mut decoder = reader.into_decoder().ok()?;
    decoder.set_limits(memory_limit(DECODER_MEMORY)).ok()?;

    let orientation = decoder.orientation().ok()?;
    let profile = decoder.icc_profile().ok()?;
    let full = decoder.dimensions();
    if pixels(full) > MAX_PIXELS {
        return None;
    }
    let size = upright(size_within(upright(full, orientation), width)?, orientation);
    let has_alpha = decoder.color_type().has_alpha();
    let copy_bytes = pixels(size) * u64::from(decoder.color_type().bytes_per_pixel());
    if decoder.total_bytes() + work.max(copy_bytes) > MAX_MEMORY
        || encoder_memory(size, has_alpha) > MAX_MEMORY
    {
        return None;
    }

    let mut small = DynamicImage::from_decoder(decoder).ok()?;
    if size != full {
        // This drops the full photo, before the next steps take memory.
        small = shrink(&small, size);
    }
    small = in_srgb(small, profile.as_deref());
    small.apply_orientation(orientation);
    Some(small)
}

fn memory_limit(bytes: u64) -> Limits {
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(bytes);
    limits
}

fn pixels((width, height): (u32, u32)) -> u64 {
    u64::from(width) * u64::from(height)
}

/// Swaps the sides of a picture that lies on its side. The same call takes it back.
fn upright((width, height): (u32, u32), orientation: Orientation) -> (u32, u32) {
    match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    }
}

fn size_for(picture: &DynamicImage, width: u32) -> Option<(u32, u32)> {
    size_within((picture.width(), picture.height()), width)
}

/// The size of a copy of at most this width, in the shape of the picture. None when WebP cannot
/// hold it.
fn size_within((width, height): (u32, u32), max_width: u32) -> Option<(u32, u32)> {
    let new_width = width.min(max_width);
    // The half rounds to the nearest pixel.
    let new_height = (pixels((new_width, height)) + u64::from(width) / 2)
        .checked_div(u64::from(width))?
        .max(1);
    let new_height = u32::try_from(new_height).ok()?;
    let fits = (1..=MAX_WEBP_SIDE).contains(&new_width) && new_height <= MAX_WEBP_SIDE;
    fits.then_some((new_width, new_height))
}

/// What WebP takes for a picture of this size, with the picture itself. Noise took 38 bytes for
/// each pixel with alpha and 7 without; the numbers here are larger. The alpha is written without
/// loss, which needs the most.
fn encoder_memory(size: (u32, u32), has_alpha: bool) -> u64 {
    pixels(size) * if has_alpha { 39 } else { 10 }
}

/// Lanczos3 makes the sharper picture, but it needs 16 bytes for each pixel of the old width and
/// the new height. When that is too much, each new pixel is the mean of the old ones under it.
fn shrink(picture: &DynamicImage, (width, height): (u32, u32)) -> DynamicImage {
    let lanczos = pixels((picture.width(), height)) * 16;
    let both = pixels((picture.width(), picture.height())) + pixels((width, height));
    let both = both * u64::from(picture.color().bytes_per_pixel());
    if lanczos > MAX_LANCZOS_MEMORY || both + lanczos > MAX_MEMORY {
        picture.thumbnail_exact(width, height)
    } else {
        picture.resize_exact(width, height, FilterType::Lanczos3)
    }
}

/// The picture with 8 bits for each colour, in sRGB. Without a profile for RGB that can be read,
/// the numbers stay as they are.
fn in_srgb(picture: DynamicImage, profile: Option<&[u8]>) -> DynamicImage {
    let (width, height) = (picture.width(), picture.height());
    let profile = profile
        .and_then(|profile| ColorProfile::new_from_slice(profile).ok())
        .filter(|profile| profile.color_space == DataColorSpace::Rgb);
    if picture.color().has_alpha() {
        let picture = picture.into_rgba8();
        let converted = profile.and_then(|profile| to_srgb(&profile, Layout::Rgba, &picture));
        converted
            .and_then(|pixels| RgbaImage::from_raw(width, height, pixels))
            .unwrap_or(picture)
            .into()
    } else {
        let picture = picture.into_rgb8();
        let converted = profile.and_then(|profile| to_srgb(&profile, Layout::Rgb, &picture));
        converted
            .and_then(|pixels| RgbImage::from_raw(width, height, pixels))
            .unwrap_or(picture)
            .into()
    }
}

fn to_srgb(profile: &ColorProfile, layout: Layout, pixels: &[u8]) -> Option<Vec<u8>> {
    let srgb = ColorProfile::new_srgb();
    let transform = profile
        .create_transform_8bit(layout, &srgb, layout, TransformOptions::default())
        .ok()?;
    let mut converted = vec![0; pixels.len()];
    transform.transform(pixels, &mut converted).ok()?;
    Some(converted)
}

/// The picture has 8 bits for each colour: `in_srgb` has made it so.
fn encode(picture: &DynamicImage, quality: f32) -> Option<Copy> {
    let (width, height) = (picture.width(), picture.height());
    let encoder = if picture.color().has_alpha() {
        webp::Encoder::from_rgba(picture.as_bytes(), width, height)
    } else {
        webp::Encoder::from_rgb(picture.as_bytes(), width, height)
    };
    let mut config = WebPConfig::new().ok()?;
    config.quality = quality;
    // Without it a tall photo with much detail takes three times the memory.
    config.low_memory = 1;
    let bytes = encoder.encode_advanced(&config).ok()?.to_vec();
    Some(Copy {
        bytes,
        width,
        height,
    })
}

/// The bytes that the decoder takes beside the picture. `image` does not count them, so a file of
/// a few bytes could fill the memory. A PNG needs nothing that counts. None for another format, and
/// for a JPEG or a WebP that is cut, animated, of a rare kind, or has too many pixels in scans.
fn decoder_work(file: &[u8]) -> Option<u64> {
    match image::guess_format(file).ok()? {
        ImageFormat::Jpeg => jpeg_work(file),
        ImageFormat::Png => Some(0),
        ImageFormat::WebP => webp_work(file),
        _ => None,
    }
}

/// Goes through the parts of a JPEG up to its pixels. Each byte has to belong to a part: the
/// decoder would look for the next part by itself, and could find another one than this.
fn jpeg_work(file: &[u8]) -> Option<u64> {
    let mut rest = file.strip_prefix(&[0xff, 0xd8])?;
    let mut frame = None;
    loop {
        let (marker, part, behind) = jpeg_part(rest)?;
        rest = behind;
        match marker {
            // Baseline, extended and progressive. Without one of them the answer is None.
            0xc0..=0xc2 => frame = Some((marker, part)),
            0xda => {
                // A file that was cut has no end mark. One in the parts before does not count: the
                // small picture in the EXIF block has its own.
                let is_whole = rest.windows(2).any(|bytes| bytes == [0xff, 0xd9]);
                let (marker, frame) = frame.filter(|_| is_whole)?;
                return frame_work(frame, marker == 0xc2, *part.first()?);
            }
            _ => {}
        }
    }
}

/// The marker of the next part, its bytes, and what stands behind it.
fn jpeg_part(mut rest: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    rest = rest.strip_prefix(&[0xff])?;
    while let Some(next) = rest.strip_prefix(&[0xff]) {
        rest = next;
    }
    let (marker, rest) = rest.split_first()?;
    // The other markers have no length and do not belong in front of the pixels.
    if !matches!(marker, 0xc0..=0xcf | 0xda..=0xfe) {
        return None;
    }
    let (length, rest) = rest.split_first_chunk()?;
    // The length counts its own two bytes.
    let length = usize::from(u16::from_be_bytes(*length)).checked_sub(2)?;
    let (part, rest) = rest.split_at_checked(length)?;
    Some((*marker, part, rest))
}

/// A JPEG that brings its colours or its details in several scans is kept as numbers until the
/// last one, in blocks of 64. A progressive one takes 2 bytes for each number and 8 more for each
/// block, any other one 4 bytes for each number.
fn frame_work(frame: &[u8], is_progressive: bool, colours_in_scan: u8) -> Option<u64> {
    let &[_, h1, h2, w1, w2, colours, ref sampling @ ..] = frame else {
        return None;
    };
    if !is_progressive && colours_in_scan == colours {
        return Some(0);
    }
    let width = u64::from(u16::from_be_bytes([w1, w2]));
    let height = u64::from(u16::from_be_bytes([h1, h2]));
    if width * height > MAX_PIXELS_IN_SCANS {
        return None;
    }
    // How many blocks each colour has across and down in one unit.
    let (colours, _) = sampling.as_chunks::<3>();
    let blocks: Vec<(u64, u64)> = colours
        .iter()
        .map(|[_, blocks, _]| (u64::from(blocks >> 4), u64::from(blocks & 15)))
        .collect();
    let across = blocks.iter().map(|(across, _)| *across).max()?;
    let down = blocks.iter().map(|(_, down)| *down).max()?;
    if across == 0 || down == 0 {
        return None;
    }
    let units = width.div_ceil(across * 8) * height.div_ceil(down * 8);
    let in_unit: u64 = blocks.iter().map(|(across, down)| across * down).sum();
    let block_bytes = if is_progressive { 64 * 2 + 8 } else { 64 * 4 };
    Some(units * in_unit * block_bytes)
}

/// A lossy WebP is decoded into planes, an exact one into a second picture of 4 bytes for each
/// pixel. That is counted for a clear one too, which needs less. None for an animation, and for a
/// file without exactly one chunk of pixels: the decoder could take another one than this.
fn webp_work(file: &[u8]) -> Option<u64> {
    let chunks = webp_chunks(file.get(12..webp_end(file)?)?)?;
    if chunks.iter().any(|(name, _)| name == b"ANMF") {
        return None;
    }
    let mut pixels = chunks
        .iter()
        .filter(|(name, _)| matches!(name, b"VP8 " | b"VP8L"));
    let (Some((name, data)), None) = (pixels.next(), pixels.next()) else {
        return None;
    };
    if name == b"VP8L" {
        return lossless_size(data).map(|size| size * 4);
    }
    let has_alpha = chunks.iter().any(|(name, _)| name == b"ALPH");
    // The size in front of the file can be another one than that of the pixels.
    let size = lossy_size(data)?;
    // One plane for the light and two of a quarter. The alpha comes as an exact picture of its own.
    Some(size * 3 / 2 + if has_alpha { size * 5 } else { 0 })
}

/// Where a WebP ends by its header. None when the file is shorter.
fn webp_end(file: &[u8]) -> Option<usize> {
    let length = u32::from_le_bytes(*file.get(4..)?.first_chunk()?);
    let end = usize::try_from(length).ok()? + BEFORE_WEBP_LENGTH;
    (end <= file.len()).then_some(end)
}

/// The chunks with their names. None when the last one is cut.
fn webp_chunks(mut rest: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    let mut chunks = Vec::new();
    while let Some((name, behind)) = rest.split_first_chunk() {
        let (length, behind) = behind.split_first_chunk()?;
        let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
        let (chunk, behind) = behind.split_at_checked(length)?;
        chunks.push((*name, chunk));
        // A chunk of an odd length has one more byte behind it.
        rest = behind.get(length % 2..).unwrap_or_default();
    }
    Some(chunks)
}

/// The pixels of lossy data: 14 bits for each side, behind 6 other bytes.
fn lossy_size(data: &[u8]) -> Option<u64> {
    let &[w1, w2, h1, h2] = data.get(6..)?.first_chunk()?;
    let side = |bytes| u64::from(u16::from_le_bytes(bytes) & 0x3fff);
    Some(side([w1, w2]) * side([h1, h2]))
}

/// The pixels of exact data: 14 bits for each side less one, behind 1 other byte.
fn lossless_size(data: &[u8]) -> Option<u64> {
    let sides = u64::from(u32::from_le_bytes(*data.get(1..)?.first_chunk()?));
    Some(((sides & 0x3fff) + 1) * ((sides >> 14 & 0x3fff) + 1))
}
