//! Small WebP copies of photos. The tests make their pictures themselves.

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, Rgba, RgbaImage};
use kernel::limits::picture_decode;
use kernel::pictures::{Copy, webp_copies};
use moxcms::ColorProfile;

/// 200 MB in kB: all that one picture may take, from the first byte to the last copy.
const MEMORY: u64 = 195_312;
/// The file that the test program reads when `memory_of` starts it.
const CHILD: &str = "PICTURES_TEST_FILE";
/// The widths for it, for example `1600 400`.
const CHILD_WIDTHS: &str = "PICTURES_TEST_WIDTHS";
const SECRET: &[u8] = b"leak-gps-42.24,-8.72";

const RED: [u8; 3] = [220, 30, 30];
const GREEN: [u8; 3] = [30, 200, 30];
const BLUE: [u8; 3] = [30, 30, 220];
const WHITE: [u8; 3] = [240, 240, 240];

#[tokio::test]
async fn picture_is_turned_and_made_smaller() {
    // 400 x 200 on the sensor and 200 x 400 for the eye: the width counts after the turn.
    let photo = jpeg(&four_colours(400, 200), 6);
    let copies = copies_of(&photo, &[100, 40]).await;
    assert_eq!(sizes(&copies), [(100, 200), (40, 80)]);
    for copy in &copies {
        assert_eq!(corners(copy), [BLUE, RED, WHITE, GREEN]);
    }
}

#[tokio::test]
async fn picture_is_never_made_bigger() {
    let photo = jpeg(&four_colours(300, 200), 1);
    let copies = copies_of(&photo, &[1600, 301, 300, 150]).await;
    assert_eq!(
        sizes(&copies),
        [(300, 200), (300, 200), (300, 200), (150, 100)]
    );
    // On its side it is 200 wide.
    let turned = copies_of(&jpeg(&four_colours(300, 200), 8), &[250, 100]).await;
    assert_eq!(sizes(&turned), [(200, 300), (100, 150)]);
}

#[tokio::test]
async fn picture_over_the_limit_gives_none() {
    // 50 million pixels and one line more
    let on_the_limit = copies_of(&black(10_000, 5_000), &[100]).await;
    assert_eq!(sizes(&on_the_limit), [(100, 50)]);
    assert_none(black(10_000, 5_001), "one line over the limit").await;
    assert_none(black(8_500, 6_000), "51 million pixels").await;

    // A small file that claims 20,000 x 20,000 pixels is not even unpacked.
    let claims = claims_to_be(20_000, 20_000);
    assert!(claims.len() < 2_000);
    let (sizes, grown) = memory_of("claims_much", &claims, &[1600, 400]);
    assert_eq!(sizes, "None");
    assert!(grown < 20_000, "{grown} kB for a picture that is refused");

    // 30 million pixels of 8 bytes are 240 MB.
    let deep = png_of(6_000, 5_000, ExtendedColorType::Rgba16, 8);
    let (sizes, grown) = memory_of("deep_colours", &deep, &[1600, 400]);
    assert_eq!(sizes, "None");
    assert!(grown < 20_000, "{grown} kB for a picture that is refused");
}

#[tokio::test]
async fn photo_of_a_phone_passes() {
    let copies = copies_of(&phone_photo(1), &[1600, 400]).await;
    assert_eq!(sizes(&copies), [(1600, 1200), (400, 300)]);
}

#[test]
fn turned_photo_stays_in_its_memory() {
    if let Some(path) = std::env::var_os(CHILD) {
        return report_memory(Path::new(&path));
    }
    let (sizes, grown) = memory_of("turned_photo", &phone_photo(6), &[1600, 400]);
    assert_eq!(sizes, "1600x2133 400x533");
    // The photo alone is 144 MB, so there is no room for a second one.
    assert!(grown < MEMORY, "{grown} kB");
}

// Lanczos3 on a tall photo takes 16 bytes for each pixel of its width and of the new height.
#[test]
fn a_tall_photo_stays_in_its_memory() {
    let mut faults = Vec::new();
    for (width, height, widths, expected) in [
        (3_200, 15_000, &[1600, 400][..], "1600x7500 400x1875"),
        (4_000, 12_000, &[2000], "2000x6000"),
        // 5998 or 5999: both are right
        (4_001, 12_000, &[2000], "2000x599"),
    ] {
        let pixels = vec![90; 48_012_000 * 3];
        let photo = jpeg_of(&pixels[..(width * height * 3) as usize], width, height, 1);
        let (sizes, grown) = memory_of(&format!("tall_{width}"), &photo, widths);
        if !sizes.starts_with(expected) || grown >= MEMORY {
            faults.push(format!("{width}x{height}: {grown} kB for {sizes}"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

// Noise takes the most memory in WebP. The flat photos above say nothing about it.
#[test]
fn a_noisy_photo_stays_in_its_memory() {
    let noise = noise(1_600 * 16_000 * 3);
    let mut faults = Vec::new();
    let (photo, clear) = ((ExtendedColorType::Rgb8, 3), (ExtendedColorType::Rgba8, 4));
    for (height, (colour, bytes_per_pixel), widths, expected) in [
        (6_500, photo, &[1600][..], &["1600x6500"][..]),
        (16_000, photo, &[1600], &["None", "1600x16000"]),
        // The largest clear one, and the height that took too much before.
        (3_044, clear, &[1600, 400], &["1600x3044 400x761"]),
        (3_298, clear, &[1600], &["None"]),
        // The largest copy is still there while the second one is written.
        (
            3_044,
            clear,
            &[1600, 1599],
            &["None", "1600x3044 1599x3042"],
        ),
    ] {
        // PNG, because the JPEG encoder of a test needs seconds for it.
        let pixels = &noise[..1_600 * height as usize * bytes_per_pixel];
        let mut file = Vec::new();
        write(
            PngEncoder::new(&mut file),
            pixels,
            (1_600, height),
            colour,
            1,
        );
        let (sizes, grown) = memory_of(&format!("noisy_{height}"), &file, widths);
        if !expected.contains(&sizes.as_str()) || grown >= MEMORY {
            faults.push(format!(
                "{height} {colour:?} {widths:?}: {grown} kB for {sizes}"
            ));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

// The header says 100 x 100 pixels, and the frame inside has 144 million.
#[test]
fn a_webp_with_a_larger_frame_inside_is_refused() {
    let file = webp_file(&[(b"VP8X", &canvas(0)), (b"VP8 ", &lossy_frame(12_000))]);
    let (sizes, grown) = memory_of("large_frame", &file, &[100]);
    assert_eq!(sizes, "None");
    assert!(grown < 20_000, "{grown} kB for a picture that is refused");
}

// The decoder takes the first chunk with pixels. The small one behind it must not stand for it.
#[test]
fn a_webp_with_two_chunks_of_pixels_is_refused() {
    let large = lossy_frame(7_000);
    let lossy = webp::Encoder::from_rgb(&[90; 100 * 100 * 3], 100, 100).encode(80.0);
    // Behind the 12 bytes of the file and the 8 of the only chunk.
    let small = &lossy[20..];
    let exact = exact_frame(100);
    let mut faults = Vec::new();
    for (name, chunks) in [
        (
            "large and exact",
            [(b"VP8 ", &large[..]), (b"VP8L", &exact)],
        ),
        ("small and exact", [(b"VP8 ", small), (b"VP8L", &exact)]),
        ("lossy twice", [(b"VP8 ", small), (b"VP8 ", small)]),
        ("exact twice", [(b"VP8L", &exact), (b"VP8L", &exact)]),
    ] {
        let (sizes, grown) = memory_of("two_chunks", &webp_file(&chunks), &[100]);
        if sizes != "None" || grown > 20_000 {
            faults.push(format!("{name}: {sizes} with {grown} kB"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

// The decoder looks for chunks up to 10 bytes behind the end that the header of the file names.
#[test]
fn a_webp_with_an_animation_behind_its_end_is_refused() {
    let photo = webp::Encoder::from_rgb(&[90; 100 * 100 * 3], 100, 100).encode(80.0);
    let side = (6_000_u32 - 1).to_le_bytes();
    let canvas = [&[0b10, 0, 0, 0], &side[..3], &side[..3]].concat();
    let mut file = webp_file(&[
        (b"VP8X", &canvas),
        (b"ANIM", &[0; 6]),
        (b"VP8 ", &photo[20..]),
    ]);
    // At 0, 0 with the size of the canvas, for 100 ms.
    let pixels = webp_file(&[(b"VP8L", &exact_frame(6_000))]);
    let frame = [&[0; 6], &canvas[4..], &[100, 0, 0, 0], &pixels[12..]].concat();
    file.extend_from_slice(&webp_file(&[(b"ANMF", &frame)])[12..]);

    let (sizes, grown) = memory_of("behind_the_end", &file, &[100]);
    assert!(
        sizes == "None" && grown < 20_000,
        "{sizes} with {grown} kB for {} bytes",
        file.len()
    );
}

#[tokio::test]
async fn a_webp_with_bytes_behind_its_end_gives_its_copy() {
    let lossy = webp::Encoder::from_rgb(&[90; 200 * 100 * 3], 200, 100).encode(80.0);
    for file in [webp(&four_colours(200, 100), 1), lossy.to_vec()] {
        let clean = copies_of(&file, &[100]).await;
        assert_eq!(sizes(&clean), [(100, 50)]);
        for behind in [1, 5, 5_000] {
            let more = [file.clone(), vec![90; behind]].concat();
            assert_eq!(copies_of(&more, &[100]).await, clean, "{behind} bytes");
        }
    }
}

#[tokio::test]
async fn an_animated_webp_gives_none() {
    let photo = webp::Encoder::from_rgb(&[90; 100 * 100 * 3], 100, 100).encode(80.0);
    // The whole file without its own 12 bytes is the chunk with the pixels.
    let pixels = &photo[12..];
    let still = webp_file(&[(b"VP8X", &canvas(0)), (b"VP8 ", &pixels[8..])]);
    assert_eq!(sizes(&copies_of(&still, &[50]).await), [(50, 50)]);

    // At 0, 0 with the size of the canvas, for 100 ms.
    let frame = [&[0; 6][..], &canvas(0)[4..], &[100, 0, 0, 0], pixels].concat();
    let animated = webp_file(&[
        (b"VP8X", &canvas(0b10)),
        (b"ANIM", &[0; 6]),
        (b"ANMF", &frame),
        (b"ANMF", &frame),
    ]);
    assert_none(animated, "an animation").await;
}

// 584 kB that unpack to 600 MB, before anybody asks for a pixel
#[test]
fn a_colour_profile_cannot_fill_the_memory() {
    let mut file = Vec::new();
    let mut encoder = PngEncoder::new(&mut file);
    let set = encoder.set_icc_profile(vec![0; 600_000_000]);
    set.expect("a PNG has a place for a profile");
    let pixels = [90; 100 * 100];
    write(encoder, &pixels, (100, 100), ExtendedColorType::L8, 1);
    assert!(file.len() < 1_000_000, "{} bytes", file.len());

    let (sizes, grown) = memory_of("profile", &file, &[1600, 400]);
    assert!(grown < 20_000, "{grown} kB for {sizes}");
    assert!(
        ["None", "100x100 100x100"].contains(&sizes.as_str()),
        "{sizes}"
    );
}

// 49 million pixels, but the clear PNG takes 196 MB before its first copy. The lossless WebP has
// fewer, and its decoder keeps a second picture. So does that of a lossy one for its alpha.
#[test]
fn a_picture_near_the_limit_stays_in_its_memory_or_is_refused() {
    let clear = png_of(7_000, 7_000, ExtendedColorType::Rgba8, 4);
    let photo = webp::Encoder::from_rgb(&vec![90; 7_000 * 7_000 * 3], 7_000, 7_000).encode(80.0);
    let pixels = vec![90; 5_400 * 5_400 * 4];
    let clear_photo = webp::Encoder::from_rgba(&pixels, 5_400, 5_400).encode(80.0);
    assert!(holds(&clear_photo[..100], b"ALPH"), "it has its alpha");
    let mut lossless = Vec::new();
    let pixels = vec![90; 5_400 * 5_400 * 3];
    let encoder = WebPEncoder::new_lossless(&mut lossless);
    write(encoder, &pixels, (5_400, 5_400), ExtendedColorType::Rgb8, 1);
    for (name, file) in [
        ("clear_png", &clear[..]),
        ("large_webp", &photo[..]),
        ("clear_webp", &clear_photo[..]),
        ("lossless_webp", &lossless[..]),
    ] {
        let (sizes, grown) = memory_of(name, file, &[1600, 400]);
        assert!(grown < MEMORY, "{name}: {grown} kB for {sizes}");
        // Refused or finished, but never half a result.
        assert!(
            ["None", "1600x1600 400x400"].contains(&sizes.as_str()),
            "{name}: {sizes}"
        );
    }
}

// The decoder keeps its numbers beside the picture, so 48 million pixels would take 290 MB.
#[test]
fn a_progressive_jpeg_has_a_lower_limit() {
    let largest = progressive(6_000, 5_000, 2);
    let (sizes, grown) = memory_of("progressive", &largest, &[1600, 400]);
    assert_eq!(sizes, "1600x1333 400x333");
    assert!(grown < MEMORY, "{grown} kB");

    let (sizes, grown) = memory_of(
        "progressive_over",
        &progressive(6_000, 5_001, 2),
        &[1600, 400],
    );
    assert_eq!(sizes, "None");
    assert!(grown < 20_000, "{grown} kB for a picture that is refused");

    // With full colours for each pixel the numbers take twice the memory.
    let (sizes, grown) = memory_of(
        "progressive_full",
        &progressive(6_000, 5_000, 1),
        &[1600, 400],
    );
    assert!(grown < MEMORY, "{grown} kB for {sizes}");
}

// Here too the decoder keeps its numbers until the last scan, each in twice the bytes.
#[test]
fn a_jpeg_with_a_scan_for_each_colour_stays_in_its_memory() {
    let mut faults = Vec::new();
    for (width, height, expected, limit) in [
        (5_000, 4_000, &["1600x1280"][..], MEMORY),
        // Refused or finished, but never over the limit.
        (6_000, 5_000, &["None", "1600x1333"], MEMORY),
        // over the 30 million pixels
        (6_000, 5_001, &["None"], 20_000),
    ] {
        let file = scan_for_each_colour(width, height, 2);
        let (sizes, grown) = memory_of(&format!("scans_{height}"), &file, &[1600]);
        if !expected.contains(&sizes.as_str()) || grown >= limit {
            faults.push(format!("{width}x{height}: {grown} kB for {sizes}"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

// a photo of an iPhone: without this step its colours come out paler
#[tokio::test]
async fn colours_come_out_in_srgb() {
    // The same colours as numbers of Display P3 and of sRGB.
    let colours = [
        ([234, 51, 35], [255, 0, 0]),
        ([117, 251, 76], [0, 255, 0]),
        ([187, 105, 62], [200, 100, 50]),
        ([128, 128, 128], [128, 128, 128]),
    ];
    let p3 = ColorProfile::new_display_p3().encode();
    let p3 = p3.expect("the profile is written");
    for (in_p3, in_srgb) in colours {
        for (profile, pixel, expected) in [(Some(&p3), in_p3, in_srgb), (None, in_p3, in_p3)] {
            let (mut photo, mut clear) = (Vec::new(), Vec::new());
            let encoder = JpegEncoder::new_with_quality(&mut photo, 95);
            write_flat(encoder, profile, &pixel, ExtendedColorType::Rgb8);
            let [red, green, blue] = pixel;
            let encoder = PngEncoder::new(&mut clear);
            let half_clear = [red, green, blue, 128];
            write_flat(encoder, profile, &half_clear, ExtendedColorType::Rgba8);

            for (file, alpha) in [(photo, 255), (clear, 128)] {
                for copy in copies_of(&file, &[64, 16]).await {
                    let found = read(&copy).get_pixel(8, 8).0;
                    let mut pairs = expected.iter().chain([&alpha]).zip(found);
                    let is_near = pairs.all(|(a, b)| b.abs_diff(*a) <= 10);
                    assert!(
                        is_near,
                        "{pixel:?} {alpha} became {found:?}, not {expected:?}"
                    );
                }
            }
        }
    }
}

/// Writes 64 x 64 pixels of one colour.
fn write_flat(
    mut encoder: impl ImageEncoder,
    profile: Option<&Vec<u8>>,
    pixel: &[u8],
    colour: ExtendedColorType,
) {
    if let Some(profile) = profile {
        let set = encoder.set_icc_profile(profile.clone());
        set.expect("the format has a place for a profile");
    }
    write(encoder, &pixel.repeat(64 * 64), (64, 64), colour, 1);
}

// The photo is worth more than its exact colours.
#[tokio::test]
async fn a_profile_that_does_not_fit_leaves_the_photo_as_it_is() {
    let srgb = ColorProfile::new_srgb().encode();
    let srgb = srgb.expect("the profile is written");
    // The kind of its colours stands in these 4 bytes.
    let of_kind = |kind: &[u8]| [&srgb[..16], kind, &srgb[20..]].concat();
    let pixel = [187, 105, 62];
    for (name, profile) in [
        ("broken", b"this is no profile".to_vec()),
        ("half", srgb[..srgb.len() / 2].to_vec()),
        ("grey", of_kind(b"GRAY")),
        ("CMYK", of_kind(b"CMYK")),
    ] {
        let mut photo = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut photo, 95);
        let set = encoder.set_icc_profile(profile);
        set.expect("a JPEG has a place for a profile");
        let pixels = pixel.repeat(64 * 64);
        write(encoder, &pixels, (64, 64), ExtendedColorType::Rgb8, 1);
        let copies = webp_copies(photo, &[16], None).await;
        let copies = copies.unwrap_or_else(|| panic!("{name}: the photo is lost"));
        let found = read(&copies[0]).get_pixel(8, 8).0;
        let is_near = pixel.iter().zip(found).all(|(a, b)| b.abs_diff(*a) <= 10);
        assert!(is_near, "{name}: {pixel:?} became {found:?}");
    }
}

#[tokio::test]
async fn picture_loses_its_metadata() {
    let picture = four_colours(80, 40);
    for (name, file) in [
        ("JPEG", jpeg(&picture, 6)),
        ("PNG", png(&picture, 6)),
        ("WebP", webp(&picture, 6)),
    ] {
        assert!(holds(&file, SECRET), "{name} of the test");
        for copy in copies_of(&file, &[80, 20]).await {
            assert!(!holds(&copy.bytes, SECRET), "{name}");
            for block in [&b"EXIF"[..], b"Exif", b"XMP ", b"ICCP"] {
                assert!(!holds(&copy.bytes, block), "{name} {block:?}");
            }
        }
    }
}

#[tokio::test]
async fn broken_picture_gives_none() {
    let picture = four_colours(400, 200);
    let files = [jpeg(&picture, 1), png(&picture, 1), webp(&picture, 1)];
    for file in &files {
        assert_eq!(copies_of(file, &[100]).await.len(), 1);
        let (half, start) = (file.len() / 2, 30);
        assert_none(file[..half].to_vec(), "half a file").await;
        assert_none(file[..start].to_vec(), "only the start").await;
    }
    // Phones write bytes behind the end mark.
    let more = [files[0].clone(), vec![90; 5_000]].concat();
    assert_eq!(sizes(&copies_of(&more, &[100]).await), [(100, 50)]);
    // The small picture inside of the EXIF block has an end mark of its own.
    let mut half = files[0].clone();
    let exif = half.windows(SECRET.len()).position(|bytes| bytes == SECRET);
    let exif = exif.expect("the JPEG has its EXIF block");
    half[exif..exif + 2].copy_from_slice(b"\xff\xd9");
    assert_eq!(copies_of(&half, &[100]).await.len(), 1);
    half.truncate(half.len() / 2);
    assert!(holds(&half, b"\xff\xda"), "the half has pixels");
    assert_none(half, "half a JPEG with an end mark in its EXIF block").await;

    assert_none(Vec::new(), "nothing").await;
    assert_none(b"this is no picture".to_vec(), "text").await;
    assert_none(vec![0; 10_000], "zeros").await;
    assert_none(b"%PDF-1.7 and so on".to_vec(), "a PDF").await;
    // The three formats of the old services and no other one.
    let gif =
        b"GIF89a\x01\0\x01\0\x80\0\0\xff\xff\xff\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    assert_none(gif.to_vec(), "a GIF").await;
}

// the eight ways in which a phone can be held, in all three formats
#[tokio::test]
async fn every_orientation_comes_out_upright() {
    let expected = [
        [RED, GREEN, BLUE, WHITE],
        [GREEN, RED, WHITE, BLUE],
        [WHITE, BLUE, GREEN, RED],
        [BLUE, WHITE, RED, GREEN],
        [RED, BLUE, GREEN, WHITE],
        [BLUE, RED, WHITE, GREEN],
        [WHITE, GREEN, BLUE, RED],
        [GREEN, WHITE, RED, BLUE],
    ];
    let picture = four_colours(160, 80);
    for (orientation, colours) in (1..=8).zip(expected) {
        let size = if orientation < 5 { (40, 20) } else { (40, 80) };
        for (name, file) in [
            ("JPEG", jpeg(&picture, orientation)),
            ("PNG", png(&picture, orientation)),
            ("WebP", webp(&picture, orientation)),
        ] {
            let copies = copies_of(&file, &[40]).await;
            assert_eq!(sizes(&copies), [size], "{name} {orientation}");
            assert_eq!(corners(&copies[0]), colours, "{name} {orientation}");
        }
    }
    // A number that means nothing leaves the picture as it is.
    for orientation in [0, 9] {
        let copies = copies_of(&jpeg(&picture, orientation), &[40]).await;
        assert_eq!(corners(&copies[0]), expected[0], "{orientation}");
    }
}

#[tokio::test]
async fn every_kind_of_colour_is_accepted() {
    let picture = DynamicImage::from(four_colours(80, 40));
    for (name, picture, format) in [
        (
            "grey JPEG",
            DynamicImage::from(picture.to_luma8()),
            ImageFormat::Jpeg,
        ),
        (
            "grey PNG",
            DynamicImage::from(picture.to_luma8()),
            ImageFormat::Png,
        ),
        (
            "PNG without alpha",
            DynamicImage::from(picture.to_rgb8()),
            ImageFormat::Png,
        ),
        (
            "PNG of 16 bits",
            DynamicImage::from(picture.to_rgba16()),
            ImageFormat::Png,
        ),
        (
            "WebP without alpha",
            DynamicImage::from(picture.to_rgb8()),
            ImageFormat::WebP,
        ),
    ] {
        let mut file = Cursor::new(Vec::new());
        let written = picture.write_to(&mut file, format);
        written.expect("the picture is written");
        let copies = copies_of(&file.into_inner(), &[20]).await;
        assert_eq!(sizes(&copies), [(20, 10)], "{name}");
    }
}

// a logo keeps its clear background
#[tokio::test]
async fn clear_pixels_stay_clear() {
    let clear = RgbaImage::from_pixel(60, 60, Rgba([0, 0, 0, 0]));
    let copies = copies_of(&png(&clear, 1), &[30]).await;
    let copy = read(&copies[0]);
    assert_eq!(copy.get_pixel(15, 15).0[3], 0);
}

#[tokio::test]
async fn copies_are_lossy_with_quality_80_by_default() {
    let mut picture = four_colours(200, 200);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let noise = u8::try_from((x * 31 + y * 17 + x * y) % 97).expect("it is small");
        pixel.0[0] = pixel.0[0].wrapping_add(noise);
    }
    let file = png(&picture, 1);
    let of = async |quality| {
        let copies = webp_copies(file.clone(), &[200, 100], quality).await;
        copies.expect("the picture is good")
    };
    let usual = of(None).await;
    assert_eq!(usual, of(Some(80.0)).await);
    let (low, high) = (of(Some(20.0)).await, of(Some(95.0)).await);
    for ((usual, low), high) in usual.iter().zip(&low).zip(&high) {
        let width = usual.width;
        assert!(low.bytes.len() < usual.bytes.len(), "{width}");
        assert!(usual.bytes.len() < high.bytes.len(), "{width}");
        // `VP8 ` holds lossy pixels, `VP8L` exact ones.
        let (lossy, exact) = (holds(&usual.bytes, b"VP8 "), holds(&usual.bytes, b"VP8L"));
        assert!(lossy && !exact, "{width}");
    }
}

// a picture that gives up in the line would be lost without an error
#[tokio::test(start_paused = true)]
async fn a_long_wait_for_the_place_still_gives_copies() {
    let (started, starts) = tokio::sync::oneshot::channel();
    let (open, gate) = mpsc::channel::<()>();
    let first = tokio::spawn(picture_decode(move || {
        let _ = started.send(());
        let _ = gate.recv_timeout(Duration::from_secs(20));
    }));
    starts.await.expect("the first picture runs");

    let photo = jpeg(&four_colours(300, 200), 1);
    let waiting = tokio::spawn(webp_copies(photo, &[60], None));
    // It stands in the line before the clock moves.
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(3600)).await;
    drop(open);
    let first = first.await.expect("the first does not panic");
    first.expect("the first runs");
    let copies = waiting.await.expect("the second does not panic");
    assert_eq!(copies.map(|copies| sizes(&copies)), Some(vec![(60, 40)]));
}

#[tokio::test]
async fn widths_at_the_edge() {
    let photo = jpeg(&four_colours(300, 200), 1);
    assert_eq!(copies_of(&photo, &[]).await, []);
    assert_eq!(sizes(&copies_of(&photo, &[60, 60]).await), [(60, 40); 2]);
    assert_eq!(sizes(&copies_of(&photo, &[1]).await), [(1, 1)]);
    assert_eq!(webp_copies(photo, &[100, 0], None).await, None);

    // A flat line keeps one pixel of height.
    assert_eq!(sizes(&copies_of(&black(3000, 1), &[100]).await), [(100, 1)]);
    // WebP ends at 16,383 pixels.
    let long = black(20_000, 10);
    assert_eq!(webp_copies(long.clone(), &[20_000], None).await, None);
    assert_eq!(sizes(&copies_of(&long, &[2000]).await), [(2000, 1)]);
}

/// What the process does that `memory_of` starts.
fn report_memory(path: &Path) {
    let runtime = tokio::runtime::Runtime::new().expect("the runtime starts");
    let file = fs::read(path).expect("the file of the parent is there");
    println!("child read {} bytes", file.len());
    let widths = std::env::var(CHILD_WIDTHS).expect("the parent names the widths");
    println!("child widths {widths}");
    let widths = widths
        .split(' ')
        .map(str::parse)
        .collect::<Result<Vec<u32>, _>>();
    let widths = widths.expect("the widths are numbers");
    let before = peak_memory();
    let copies = runtime.block_on(webp_copies(file, &widths, None));
    let grown = peak_memory() - before;
    let sizes = match copies {
        Some(copies) => sizes(&copies)
            .iter()
            .map(|(width, height)| format!("{width}x{height}"))
            .collect::<Vec<String>>()
            .join(" "),
        None => "None".to_string(),
    };
    println!("child result {sizes}");
    println!("child grew {grown} kB");
}

/// Makes copies of these widths in a process of its own, because the peak of the memory belongs
/// to the whole process. Gives the sizes, or `None`, and by how many kB the peak has grown.
fn memory_of(name: &str, file: &[u8], widths: &[u32]) -> (String, u64) {
    let name = format!("{name}-{}", std::process::id());
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, file).expect("the file is written");
    let widths = widths
        .iter()
        .map(u32::to_string)
        .collect::<Vec<String>>()
        .join(" ");
    let output = Command::new(std::env::current_exe().expect("the program has a path"))
        .args(["--exact", "turned_photo_stays_in_its_memory", "--nocapture"])
        .env(CHILD, &path)
        .env(CHILD_WIDTHS, &widths)
        .output()
        .expect("the test program starts");
    fs::remove_file(&path).expect("the file goes away");

    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    let fact = |start: &str| {
        let fact = text.lines().find_map(|line| line.split_once(start));
        let (_, fact) = fact.unwrap_or_else(|| panic!("no {start:?} in {text}"));
        fact.to_string()
    };
    // The child had the same file and the same widths in its hands.
    assert_eq!(fact("child read "), format!("{} bytes", file.len()));
    assert_eq!(fact("child widths "), widths);
    let grown = fact("child grew ").replace(" kB", "");
    (
        fact("child result "),
        grown.parse().expect("this is a number"),
    )
}

/// The largest memory that this process ever had, in kB.
fn peak_memory() -> u64 {
    let status = fs::read_to_string("/proc/self/status").expect("Linux has this file");
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let peak = line.expect("the peak has a line").trim();
    peak.trim_end_matches(" kB")
        .parse()
        .expect("this is a number")
}

async fn copies_of(file: &[u8], widths: &[u32]) -> Vec<Copy> {
    let copies = webp_copies(file.to_vec(), widths, None).await;
    let copies = copies.expect("the picture is good");
    assert_eq!(copies.len(), widths.len(), "one copy for each width");
    for copy in &copies {
        let picture = read(copy);
        assert_eq!(picture.dimensions(), (copy.width, copy.height));
    }
    copies
}

async fn assert_none(file: Vec<u8>, name: &str) {
    let copies = webp_copies(file, &[100], None).await;
    assert!(copies.is_none(), "{name}: {:?}", copies.map(|c| sizes(&c)));
}

fn sizes(copies: &[Copy]) -> Vec<(u32, u32)> {
    copies
        .iter()
        .map(|copy| (copy.width, copy.height))
        .collect()
}

fn read(copy: &Copy) -> RgbaImage {
    let picture = image::load_from_memory_with_format(&copy.bytes, ImageFormat::WebP);
    picture.expect("the copy is WebP").into_rgba8()
}

/// The colours of the four quarters: top left, top right, bottom left, bottom right.
fn corners(copy: &Copy) -> [[u8; 3]; 4] {
    let picture = read(copy);
    let (right, bottom) = (copy.width * 3 / 4, copy.height * 3 / 4);
    let (left, top) = (copy.width / 4, copy.height / 4);
    [(left, top), (right, top), (left, bottom), (right, bottom)].map(|(x, y)| {
        let found = picture.get_pixel(x, y).0;
        let is_near = |colour: &[u8; 3]| {
            let parts = found.iter().zip(colour);
            parts.into_iter().all(|(a, b)| a.abs_diff(*b) < 40)
        };
        let known = [RED, GREEN, BLUE, WHITE].into_iter().find(is_near);
        known.unwrap_or([found[0], found[1], found[2]])
    })
}

/// Red and green above blue and white.
fn four_colours(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let [red, green, blue] = match (x < width / 2, y < height / 2) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => WHITE,
        };
        Rgba([red, green, blue, 255])
    })
}

fn jpeg(picture: &RgbaImage, orientation: u8) -> Vec<u8> {
    let picture = DynamicImage::from(picture.clone()).into_rgb8();
    let (width, height) = picture.dimensions();
    jpeg_of(picture.as_raw(), width, height, orientation)
}

fn jpeg_of(pixels: &[u8], width: u32, height: u32, orientation: u8) -> Vec<u8> {
    let mut file = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut file, 90);
    write(
        encoder,
        pixels,
        (width, height),
        ExtendedColorType::Rgb8,
        orientation,
    );
    file
}

fn png(picture: &RgbaImage, orientation: u8) -> Vec<u8> {
    let mut file = Vec::new();
    let encoder = PngEncoder::new(&mut file);
    write(
        encoder,
        picture,
        picture.dimensions(),
        ExtendedColorType::Rgba8,
        orientation,
    );
    file
}

fn webp(picture: &RgbaImage, orientation: u8) -> Vec<u8> {
    let mut file = Vec::new();
    let encoder = WebPEncoder::new_lossless(&mut file);
    write(
        encoder,
        picture,
        picture.dimensions(),
        ExtendedColorType::Rgba8,
        orientation,
    );
    file
}

fn write(
    mut encoder: impl ImageEncoder,
    pixels: &[u8],
    (width, height): (u32, u32),
    colour: ExtendedColorType,
    orientation: u8,
) {
    encoder
        .set_exif_metadata(exif(orientation))
        .expect("the format has a place for EXIF");
    encoder
        .write_image(pixels, width, height, colour)
        .expect("the picture is written");
}

/// EXIF with one entry, the orientation, and a secret behind it.
fn exif(orientation: u8) -> Vec<u8> {
    let mut exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    exif.extend([orientation, 0, 0, 0, 0, 0, 0, 0]);
    exif.extend(SECRET);
    exif
}

/// 48 million pixels, as from the camera of a phone.
fn phone_photo(orientation: u8) -> Vec<u8> {
    let pixels = vec![90; 8_000 * 6_000 * 3];
    jpeg_of(&pixels, 8_000, 6_000, orientation)
}

/// A grey PNG of this size: many pixels in a small file.
fn black(width: u32, height: u32) -> Vec<u8> {
    png_of(width, height, ExtendedColorType::L8, 1)
}

fn png_of(width: u32, height: u32, colour: ExtendedColorType, bytes_per_pixel: u32) -> Vec<u8> {
    let bytes = usize::try_from(width * height * bytes_per_pixel).expect("it fits");
    let mut file = Vec::new();
    let written = PngEncoder::new(&mut file).write_image(&vec![0; bytes], width, height, colour);
    written.expect("the picture is written");
    file
}

/// The same numbers each time, without a pattern that an encoder could use.
fn noise(bytes: usize) -> Vec<u8> {
    let mut state = 1_u64;
    let numbers = (0..650_003).flat_map(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()
    });
    let piece: Vec<u8> = numbers.collect();
    // Repeated, because this loop is slow in a test. WebP looks back 1 million pixels, not 1.3.
    let mut noise = piece.repeat(bytes.div_ceil(piece.len()));
    noise.truncate(bytes);
    noise
}

/// A WebP file of these chunks.
fn webp_file(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut content = b"WEBP".to_vec();
    for (name, chunk) in chunks {
        content.extend(*name);
        content.extend(u32_bytes(chunk.len()));
        content.extend(*chunk);
        content.resize(content.len().next_multiple_of(2), 0);
    }
    [b"RIFF", &u32_bytes(content.len())[..], &content].concat()
}

fn u32_bytes(length: usize) -> [u8; 4] {
    u32::try_from(length).expect("it is small").to_le_bytes()
}

/// The pixels of a flat lossy picture with this width and height.
fn lossy_frame(side: u16) -> Vec<u8> {
    let side = side.to_le_bytes();
    // A key frame that is shown, with 500,000 bytes for the modes of its blocks. Zeros mean
    // "as the blocks beside it" everywhere.
    let start = (500_000_u32 << 5 | 1 << 4).to_le_bytes();
    let mut frame = [&start[..3], b"\x9d\x01\x2a", &side, &side].concat();
    frame.resize(4_000_000, 0);
    frame
}

/// The pixels of a flat WebP without loss with this width and height.
fn exact_frame(side: u32) -> Vec<u8> {
    let pixels = vec![90; usize::try_from(side * side).expect("it fits")];
    let mut file = Vec::new();
    let encoder = WebPEncoder::new_lossless(&mut file);
    let written = encoder.write_image(&pixels, side, side, ExtendedColorType::L8);
    written.expect("the picture is written");
    // Behind the 12 bytes of the file and the 8 of its only chunk.
    file.split_off(20)
}

/// The header of a WebP file of 100 x 100 pixels. Each side is written less one.
fn canvas(flags: u8) -> [u8; 10] {
    [flags, 0, 0, 0, 99, 0, 0, 99, 0, 0]
}

/// A grey picture as a progressive JPEG with three colours, written by hand because `image` has no
/// encoder for it. `sampling` is 1 for full colours and 2 for one colour for 2 x 2 pixels, as
/// cameras do. One scan with the mean of each block: each is the one-bit code for "as before".
fn progressive(width: u16, height: u16, sampling: u8) -> Vec<u8> {
    let mut file = jpeg_start(0xc2, width, height, sampling);
    add_part(&mut file, 0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 0, 0]);

    let side = usize::from(sampling) * 8;
    let units = usize::from(width).div_ceil(side) * usize::from(height).div_ceil(side);
    let blocks = units * (usize::from(sampling).pow(2) + 2);
    file.resize(file.len() + blocks.div_ceil(8), 0);
    file.extend([0xff, 0xd9]);
    file
}

/// The same picture as a usual JPEG, but each colour comes in a scan of its own.
fn scan_for_each_colour(width: u16, height: u16, sampling: u8) -> Vec<u8> {
    let mut file = jpeg_start(0xc0, width, height, sampling);
    for (colour, pixels_for_one) in [(1, 1), (2, sampling), (3, sampling)] {
        add_part(&mut file, 0xda, &[1, colour, 0, 0, 63, 0]);
        let side = usize::from(pixels_for_one) * 8;
        let blocks = usize::from(width).div_ceil(side) * usize::from(height).div_ceil(side);
        // Two bits: the mean is as before, and there are no details.
        file.resize(file.len() + (blocks * 2).div_ceil(8), 0);
    }
    file.extend([0xff, 0xd9]);
    file
}

/// All parts in front of the pixels. `frame` is the marker for the kind of the JPEG.
fn jpeg_start(frame: u8, width: u16, height: u16, sampling: u8) -> Vec<u8> {
    let mut file = vec![0xff, 0xd8];
    let divisors = [&[0][..], &[1; 64]].concat();
    add_part(&mut file, 0xdb, &divisors);
    let [h1, h2] = height.to_be_bytes();
    let [w1, w2] = width.to_be_bytes();
    let first = sampling << 4 | sampling;
    add_part(
        &mut file,
        frame,
        &[8, h1, h2, w1, w2, 3, 1, first, 0, 2, 0x11, 0, 3, 0x11, 0],
    );
    // One code of one bit, in the table for the means and in the one for the details: a difference
    // of 0, and the end of the block.
    for table in [0, 0x10] {
        add_part(
            &mut file,
            0xc4,
            &[table, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        );
    }
    file
}

fn add_part(file: &mut Vec<u8>, marker: u8, bytes: &[u8]) {
    let length = u16::try_from(bytes.len() + 2).expect("the part is small");
    file.extend([0xff, marker]);
    file.extend(length.to_be_bytes());
    file.extend(bytes);
}

/// A small JPEG whose header claims another size.
fn claims_to_be(width: u16, height: u16) -> Vec<u8> {
    let mut file = jpeg(&four_colours(16, 16), 1);
    let frame = file.windows(2).position(|bytes| bytes == [0xff, 0xc0]);
    // The marker, 2 bytes of length and 1 of depth stand before the height and the width.
    let size = frame.expect("the JPEG has a frame") + 5;
    file[size..size + 2].copy_from_slice(&height.to_be_bytes());
    file[size + 2..size + 4].copy_from_slice(&width.to_be_bytes());
    file
}

fn holds(file: &[u8], text: &[u8]) -> bool {
    file.windows(text.len()).any(|bytes| bytes == text)
}
