//! `cutout-engine` — the Rust background-removal engine.
//!
//! Drop-in replacement for the Python `withoutbg` sidecar: identical ONNX
//! graphs, identical preprocessing, RGBA PNG out.

pub mod pipeline;
pub mod post;
pub mod resample;

use anyhow::{Context, Result};
use image::{DynamicImage, ImageDecoder, ImageReader};

pub use pipeline::{Engine, Removal, Rgb8, Route, Timings};
pub use post::{Background, RenderOptions, Rgba8, ShadowMode};

/// Decode any supported image (PNG/JPEG/WebP/TIFF) to RGB8, applying EXIF
/// orientation exactly like the reference does on load.
pub fn decode_rgb(bytes: &[u8]) -> Result<Rgb8> {
    let reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .context("guessing image format")?;
    let mut decoder = reader.into_decoder().context("building image decoder")?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut dynamic = DynamicImage::from_decoder(decoder).context("decoding image")?;
    dynamic.apply_orientation(orientation);
    let rgb = dynamic.to_rgb8();
    Rgb8::new(
        rgb.width() as usize,
        rgb.height() as usize,
        rgb.into_raw(),
    )
}

/// Encode RGBA8 as PNG.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(
        encoder,
        rgba,
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )
    .context("encoding PNG")?;
    Ok(out)
}

/// Encode an 8-bit grayscale plane as PNG (used for alpha comparisons).
pub fn encode_png_gray(width: u32, height: u32, luma: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(
        encoder,
        luma,
        width,
        height,
        image::ExtendedColorType::L8,
    )
    .context("encoding PNG")?;
    Ok(out)
}

/// Full path: encoded image bytes -> removal result.
pub fn remove_background_bytes(engine: &Engine, bytes: &[u8]) -> Result<Removal> {
    let rgb = decode_rgb(bytes)?;
    engine.remove_background(&rgb)
}

/// Decode any supported image to RGBA8 (alpha defaults to opaque).
pub fn decode_rgba(bytes: &[u8]) -> Result<Rgba8> {
    let img = image::load_from_memory(bytes).context("decoding image")?;
    let rgba = img.to_rgba8();
    Rgba8::new(rgba.width(), rgba.height(), rgba.into_raw())
}

/// Post-process an encoded cutout (background, shadow, output size) -> PNG.
pub fn render_png(encoded: &[u8], opts: &RenderOptions) -> Result<Vec<u8>> {
    let source = decode_rgba(encoded)?;
    let rendered = post::render(&source, opts)?;
    encode_png_rgba(rendered.width, rendered.height, &rendered.data)
}

/// Shadow-only layer (black, alpha = cast shadow) -> PNG. Empty when the mode
/// is `off`, so the PSD writer can simply skip the layer.
pub fn render_shadow_png(
    encoded: &[u8],
    mode: post::ShadowMode,
    opacity: f32,
) -> Result<Option<Vec<u8>>> {
    let source = decode_rgba(encoded)?;
    match post::shadow_rgba(&source, mode, opacity) {
        Some(layer) => Ok(Some(encode_png_rgba(layer.width, layer.height, &layer.data)?)),
        None => Ok(None),
    }
}
