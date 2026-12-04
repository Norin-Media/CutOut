//! Background replacement, soft shadows and output sizing shared by the preview and export.

use anyhow::{anyhow, Context, Result};
use serde::Deserialize;

use crate::resample::{pil_resize_u8, Kernel};

/// An 8-bit RGBA image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba8 {
    pub width: u32,
    pub height: u32,
    /// Row-major, 4 bytes per pixel.
    pub data: Vec<u8>,
}

impl Rgba8 {
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Result<Self> {
        if data.len() != width as usize * height as usize * 4 {
            return Err(anyhow!(
                "RGBA buffer is {} bytes, expected {} for {width}x{height}",
                data.len(),
                width as usize * height as usize * 4
            ));
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Background {
    #[default]
    Transparent,
    Color,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ShadowMode {
    #[default]
    Off,
    Autodetect,
    Car,
    #[serde(rename = "3d")]
    ThreeD,
    Drop,
}

/// Everything the UI can change about the exported image.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct RenderOptions {
    pub background: Background,
    /// `#rgb` or `#rrggbb`; only used when `background == Color`.
    pub color: Option<String>,
    pub shadow: ShadowMode,
    /// 0..=1, multiplied with the preset's own strength.
    pub shadow_opacity: f32,
    /// Longest edge of the output; `None` keeps the source resolution.
    pub max_size: Option<u32>,
    /// Exact output width/height (the UI's "Custom" output size). Takes
    /// precedence over `max_size`; both must be set for it to apply.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            background: Background::Transparent,
            color: None,
            shadow: ShadowMode::Off,
            shadow_opacity: 0.7,
            max_size: None,
            width: None,
            height: None,
        }
    }
}

/// Preset geometry, all fractions of the image so the effect scales with it.
struct ShadowParams {
    /// Gaussian sigma as a fraction of the shorter edge.
    sigma: f32,
    dx: f32,
    dy: f32,
    /// Base strength; the UI opacity multiplies this.
    strength: f32,
}

impl ShadowMode {
    fn params(self) -> Option<ShadowParams> {
        match self {
            ShadowMode::Off => None,
            // Soft halo hugging the subject, barely offset.
            ShadowMode::Autodetect => Some(ShadowParams {
                sigma: 0.012,
                dx: 0.004,
                dy: 0.012,
                strength: 0.45,
            }),
            // Ground-contact shadow: no horizontal offset, tighter and stronger.
            ShadowMode::Car => Some(ShadowParams {
                sigma: 0.008,
                dx: 0.0,
                dy: 0.018,
                strength: 0.55,
            }),
            // Deeper, softer, offset to the lower right.
            ShadowMode::ThreeD => Some(ShadowParams {
                sigma: 0.016,
                dx: 0.010,
                dy: 0.026,
                strength: 0.50,
            }),
            // The generic "drop shadow" of the source app.
            ShadowMode::Drop => Some(ShadowParams {
                sigma: 0.014,
                dx: 0.008,
                dy: 0.018,
                strength: 0.45,
            }),
        }
    }
}

/// Apply background, shadow and output sizing to a transparent cutout.
pub fn render(src: &Rgba8, opts: &RenderOptions) -> Result<Rgba8> {
    let resized = match (opts.width, opts.height) {
        // Exact size ("Custom" in the UI) wins over the longest-edge cap.
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            if (w, h) == (src.width, src.height) {
                src.clone()
            } else {
                let data = pil_resize_u8(
                    &src.data,
                    4,
                    src.width as usize,
                    src.height as usize,
                    w as usize,
                    h as usize,
                    Kernel::Bicubic,
                );
                Rgba8::new(w, h, data)?
            }
        }
        _ => match opts.max_size {
            Some(max) if max > 0 && max < src.width.max(src.height) => {
                let scale = max as f32 / src.width.max(src.height) as f32;
                let w = ((src.width as f32 * scale).round() as u32).max(1);
                let h = ((src.height as f32 * scale).round() as u32).max(1);
                let data = pil_resize_u8(
                    &src.data,
                    4,
                    src.width as usize,
                    src.height as usize,
                    w as usize,
                    h as usize,
                    Kernel::Bicubic,
                );
                Rgba8::new(w, h, data)?
            }
            _ => src.clone(),
        },
    };

    let w = resized.width as usize;
    let h = resized.height as usize;

    let background = match opts.background {
        Background::Transparent => None,
        Background::Color => Some(parse_color(opts.color.as_deref())?),
    };

    let shadow = opts
        .shadow
        .params()
        .map(|p| shifted_blurred_alpha(&resized.data, w, h, &p, opts.shadow_opacity));

    let mut out = vec![0u8; w * h * 4];
    for i in 0..w * h {
        let mut acc = [0.0f32; 4]; // straight (non-premultiplied) RGBA

        if let Some(bg) = background {
            acc = over([bg[0], bg[1], bg[2], 1.0], acc);
        }
        if let Some(plane) = &shadow {
            let a = plane[i];
            if a > 0.0 {
                acc = over([0.0, 0.0, 0.0, a], acc);
            }
        }
        let px = &resized.data[i * 4..i * 4 + 4];
        if px[3] > 0 {
            acc = over(
                [
                    px[0] as f32,
                    px[1] as f32,
                    px[2] as f32,
                    px[3] as f32 / 255.0,
                ],
                acc,
            );
        }

        out[i * 4] = round_u8(acc[0]);
        out[i * 4 + 1] = round_u8(acc[1]);
        out[i * 4 + 2] = round_u8(acc[2]);
        out[i * 4 + 3] = round_u8(acc[3] * 255.0);
    }

    Rgba8::new(resized.width, resized.height, out)
}

/// Black layer whose alpha is exactly the shadow the preset casts at the
/// source resolution. Used by the PSD export so the shadow is its own layer
/// instead of being baked into the subject.
pub fn shadow_rgba(src: &Rgba8, mode: ShadowMode, opacity: f32) -> Option<Rgba8> {
    let params = mode.params()?;
    let (w, h) = (src.width as usize, src.height as usize);
    let plane = shifted_blurred_alpha(&src.data, w, h, &params, opacity);
    let mut data = vec![0u8; w * h * 4];
    for (i, coverage) in plane.iter().enumerate() {
        data[i * 4 + 3] = round_u8(coverage * 255.0);
    }
    Rgba8::new(src.width, src.height, data).ok()
}

/// `src` over `dst`, both straight alpha in 0..=255 / 0..=1.
fn over(src: [f32; 4], dst: [f32; 4]) -> [f32; 4] {
    let sa = src[3];
    let da = dst[3];
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    [
        (src[0] * sa + dst[0] * da * (1.0 - sa)) / oa,
        (src[1] * sa + dst[1] * da * (1.0 - sa)) / oa,
        (src[2] * sa + dst[2] * da * (1.0 - sa)) / oa,
        oa,
    ]
}

fn round_u8(v: f32) -> u8 {
    if v <= 0.0 {
        0
    } else if v >= 255.0 {
        255
    } else {
        (v + 0.5) as u8
    }
}

/// `#rgb` / `#rrggbb` -> RGB. Unknown values fall back to white, matching the
/// UI's default swatch.
pub fn parse_color(value: Option<&str>) -> Result<[f32; 3]> {
    let Some(raw) = value else {
        return Ok([255.0, 255.0, 255.0]);
    };
    let hex = raw.trim().trim_start_matches('#');
    let expand = |c: &str| -> Result<u8> {
        u8::from_str_radix(c, 16).with_context(|| format!("invalid colour {raw}"))
    };
    match hex.len() {
        3 => {
            let r = expand(&hex[0..1])?;
            let g = expand(&hex[1..2])?;
            let b = expand(&hex[2..3])?;
            Ok([(r * 17) as f32, (g * 17) as f32, (b * 17) as f32])
        }
        6 => Ok([
            expand(&hex[0..2])? as f32,
            expand(&hex[2..4])? as f32,
            expand(&hex[4..6])? as f32,
        ]),
        _ => Err(anyhow!("invalid colour {raw}")),
    }
}

/// Alpha silhouette -> blurred -> offset. Values are 0..=1 coverage.
fn shifted_blurred_alpha(
    rgba: &[u8],
    w: usize,
    h: usize,
    p: &ShadowParams,
    opacity: f32,
) -> Vec<f32> {
    let mut plane = vec![0.0f32; w * h];
    for i in 0..w * h {
        plane[i] = rgba[i * 4 + 3] as f32 / 255.0;
    }

    // The preset expresses the blur as a Gaussian sigma relative to the
    // shorter edge, so a 2000 px photo and a 600 px preview look alike.
    let sigma = (w.min(h) as f32 * p.sigma).max(1.0);
    let blurred = gaussian_blur(&plane, w, h, sigma);

    let dx = (w as f32 * p.dx).round() as isize;
    let dy = (h as f32 * p.dy).round() as isize;
    let strength = opacity.clamp(0.0, 1.0) * p.strength;

    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        let sy = y as isize - dy;
        if sy < 0 || sy as usize >= h {
            continue;
        }
        for x in 0..w {
            let sx = x as isize - dx;
            if sx < 0 || sx as usize >= w {
                continue;
            }
            let v = blurred[sy as usize * w + sx as usize] * strength;
            if v > 0.0 {
                out[y * w + x] = v.min(1.0);
            }
        }
    }
    out
}

/// Separable Gaussian with clamp-to-edge sampling.
fn gaussian_blur(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma <= 0.0 {
        return src.to_vec();
    }
    let radius = (sigma * 3.0).ceil() as isize;
    let mut kernel = Vec::with_capacity((radius * 2 + 1) as usize);
    let denom = 2.0 * sigma * sigma;
    let mut sum = 0.0f32;
    for i in -radius..=radius {
        let weight = (-(i * i) as f32 / denom).exp();
        kernel.push(weight);
        sum += weight;
    }
    for weight in kernel.iter_mut() {
        *weight /= sum;
    }

    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0f32;
            for (k, weight) in kernel.iter().enumerate() {
                let sx = (x as isize + k as isize - radius).clamp(0, w as isize - 1) as usize;
                acc += weight * src[y * w + sx];
            }
            tmp[y * w + x] = acc;
        }
    }

    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0f32;
            for (k, weight) in kernel.iter().enumerate() {
                let sy = (y as isize + k as isize - radius).clamp(0, h as isize - 1) as usize;
                acc += weight * tmp[sy * w + x];
            }
            out[y * w + x] = acc;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 400x400 transparent canvas with a 200x200 opaque red square in the middle.
    fn subject() -> Rgba8 {
        let (w, h) = (400u32, 400u32);
        let mut data = vec![0u8; (w * h * 4) as usize];
        for y in 100..300 {
            for x in 100..300 {
                let i = ((y * w + x) * 4) as usize;
                data[i] = 255;
                data[i + 1] = 0;
                data[i + 2] = 0;
                data[i + 3] = 255;
            }
        }
        Rgba8::new(w, h, data).unwrap()
    }

    fn px(img: &Rgba8, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * img.width + x) * 4) as usize;
        [
            img.data[i],
            img.data[i + 1],
            img.data[i + 2],
            img.data[i + 3],
        ]
    }

    #[test]
    fn transparent_and_off_is_identity() {
        let src = subject();
        let out = render(&src, &RenderOptions::default()).unwrap();
        assert_eq!(out, src);
    }

    #[test]
    fn colour_background_fills_only_transparent_pixels() {
        let src = subject();
        let opts = RenderOptions {
            background: Background::Color,
            color: Some("#22c55e".into()),
            ..Default::default()
        };
        let out = render(&src, &opts).unwrap();
        assert_eq!(px(&out, 0, 0), [0x22, 0xc5, 0x5e, 255]);
        assert_eq!(px(&out, 200, 200), [255, 0, 0, 255]);
        // Fully opaque everywhere.
        assert!(out.data.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn shadow_darkens_below_the_subject_and_clears_above() {
        let src = subject();
        let opts = RenderOptions {
            background: Background::Color,
            color: Some("#ffffff".into()),
            shadow: ShadowMode::Drop,
            shadow_opacity: 1.0,
            ..Default::default()
        };
        let out = render(&src, &opts).unwrap();
        // Ten rows under the subject sits inside the blurred, offset shadow.
        let below = px(&out, 200, 310);
        let above = px(&out, 200, 40);
        assert!(
            below[0] < 250 && below[0] == below[1] && below[1] == below[2],
            "expected a grey shadow below the subject, got {below:?}"
        );
        assert_eq!(above, [255, 255, 255, 255]);
        // The subject itself is untouched.
        assert_eq!(px(&out, 200, 200), [255, 0, 0, 255]);
    }

    #[test]
    fn zero_opacity_matches_no_shadow() {
        let src = subject();
        let with = render(
            &src,
            &RenderOptions {
                background: Background::Color,
                color: Some("#ffffff".into()),
                shadow: ShadowMode::Car,
                shadow_opacity: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        let without = render(
            &src,
            &RenderOptions {
                background: Background::Color,
                color: Some("#ffffff".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(with, without);
    }

    #[test]
    fn max_size_limits_the_longest_edge() {
        let src = subject();
        let out = render(
            &src,
            &RenderOptions {
                max_size: Some(20),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((out.width, out.height), (20, 20));
        assert_eq!(out.data.len(), 20 * 20 * 4);
    }

    #[test]
    fn custom_size_beats_the_longest_edge_cap() {
        let src = subject();
        let out = render(
            &src,
            &RenderOptions {
                width: Some(320),
                height: Some(200),
                max_size: Some(50),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((out.width, out.height), (320, 200));
        assert_eq!(out.data.len(), 320 * 200 * 4);
    }

    #[test]
    fn shadow_layer_is_transparent_where_nothing_is_cast() {
        let src = subject();
        let layer = shadow_rgba(&src, ShadowMode::Drop, 1.0).unwrap();
        assert_eq!((layer.width, layer.height), (400, 400));
        // Above the subject: no shadow. Below it: some coverage.
        let at = |x: u32, y: u32| layer.data[((y * 400 + x) * 4 + 3) as usize];
        assert_eq!(at(200, 40), 0);
        assert!(at(200, 310) > 0, "expected shadow coverage below the subject");
        // Purely black pixels, alpha carries the effect.
        assert!(layer.data.chunks(4).all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0));
        assert!(shadow_rgba(&src, ShadowMode::Off, 1.0).is_none());
    }

    #[test]
    fn parses_short_and_long_hex() {
        assert_eq!(parse_color(Some("#fff")).unwrap(), [255.0; 3]);
        assert_eq!(parse_color(Some("#22c55e")).unwrap(), [0x22 as f32, 0xc5 as f32, 0x5e as f32]);
        assert!(parse_color(Some("#12")).is_err());
    }
}
