//! Resampling ports.
//!
//! The Python reference (`withoutbg`) resizes with two different engines and
//! the two are *not* interchangeable:
//!
//! * `PIL.Image.resize` — Pillow's separable resampler: half-pixel centres,
//!   kernel support scaled by `src/dst` (so downscales are antialiased),
//!   normalised per-pixel weights, fixed-point (8bpc) or float (32bpc)
//!   accumulation.
//! * `withoutbg.routed.resize_bilinear` — torch `F.interpolate(...,
//!   mode="bilinear", align_corners=False)` semantics: half-pixel centres with
//!   the sample position clamped at 0, two-tap, float32 weights.
//!
//! Both are reimplemented here so the Rust engine reproduces the reference
//! alpha instead of "a" bilinear resize.

/// Pillow filter kernels used by the reference pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    Bilinear,
    Bicubic,
}

impl Kernel {
    fn support(self) -> f64 {
        match self {
            Kernel::Bilinear => 1.0,
            Kernel::Bicubic => 2.0,
        }
    }

    fn eval(self, x: f64) -> f64 {
        let x = x.abs();
        match self {
            Kernel::Bilinear => {
                if x < 1.0 {
                    1.0 - x
                } else {
                    0.0
                }
            }
            Kernel::Bicubic => {
                const A: f64 = -0.5;
                if x < 1.0 {
                    ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0
                } else if x < 2.0 {
                    (((x - 5.0) * x + 8.0) * x - 4.0) * A
                } else {
                    0.0
                }
            }
        }
    }
}

/// Per-output-tap coefficients, flattened. Mirrors Pillow `precompute_coeffs`.
struct Coeffs {
    start: Vec<usize>,
    len: Vec<usize>,
    offset: Vec<usize>,
    k: Vec<f64>,
}

fn precompute(in_size: usize, out_size: usize, kernel: Kernel) -> Coeffs {
    let scale = in_size as f64 / out_size as f64;
    let filter_scale = if scale < 1.0 { 1.0 } else { scale };
    let support = kernel.support() * filter_scale;
    let ss = 1.0 / filter_scale;

    let mut start = Vec::with_capacity(out_size);
    let mut len = Vec::with_capacity(out_size);
    let mut offset = Vec::with_capacity(out_size);
    let mut k: Vec<f64> = Vec::with_capacity(out_size * 4);

    for xx in 0..out_size {
        let center = (xx as f64 + 0.5) * scale;
        // C `(int)` truncates toward zero; Pillow then clamps the lower bound.
        let mut xmin = (center - support + 0.5) as i64;
        if xmin < 0 {
            xmin = 0;
        }
        let mut xmax = (center + support + 0.5) as i64;
        if xmax > in_size as i64 {
            xmax = in_size as i64;
        }
        let count = (xmax - xmin).max(0) as usize;

        let base = k.len();
        offset.push(base);
        let mut ww = 0.0;
        for x in 0..count {
            let w = kernel.eval((x as f64 + xmin as f64 - center + 0.5) * ss);
            k.push(w);
            ww += w;
        }
        if ww != 0.0 {
            for w in &mut k[base..] {
                *w /= ww;
            }
        }
        start.push(xmin as usize);
        len.push(count);
    }

    Coeffs {
        start,
        len,
        offset,
        k,
    }
}

impl Coeffs {
    fn taps(&self, idx: usize) -> (usize, &[f64]) {
        let off = self.offset[idx];
        (self.start[idx], &self.k[off..off + self.len[idx]])
    }
}

fn round_clip_u8(v: f64) -> u8 {
    // Pillow adds half a fixed-point step and truncates, then clips.
    let v = (v + 0.5).floor();
    if v <= 0.0 {
        0
    } else if v >= 255.0 {
        255
    } else {
        v as u8
    }
}

/// Pillow-equivalent resize of an interleaved 8-bit image (`channels` 1..=4).
pub fn pil_resize_u8(
    src: &[u8],
    channels: usize,
    in_w: usize,
    in_h: usize,
    out_w: usize,
    out_h: usize,
    kernel: Kernel,
) -> Vec<u8> {
    if in_w == out_w && in_h == out_h {
        return src.to_vec();
    }
    let hx = precompute(in_w, out_w, kernel);
    let vy = precompute(in_h, out_h, kernel);

    // Horizontal pass: (in_h, out_w, C), rounded back to 8 bit like Pillow.
    let mut tmp = vec![0u8; in_h * out_w * channels];
    for y in 0..in_h {
        let row = y * in_w * channels;
        for xx in 0..out_w {
            let (s, kk) = hx.taps(xx);
            let base = (y * out_w + xx) * channels;
            for c in 0..channels {
                let mut acc = 0.0f64;
                for (i, kw) in kk.iter().enumerate() {
                    acc += kw * src[row + (s + i) * channels + c] as f64;
                }
                tmp[base + c] = round_clip_u8(acc);
            }
        }
    }

    // Vertical pass: (out_h, out_w, C)
    let mut out = vec![0u8; out_h * out_w * channels];
    for yy in 0..out_h {
        let (s, kk) = vy.taps(yy);
        for xx in 0..out_w {
            let base = (yy * out_w + xx) * channels;
            for c in 0..channels {
                let mut acc = 0.0f64;
                for (i, kw) in kk.iter().enumerate() {
                    acc += kw * tmp[((s + i) * out_w + xx) * channels + c] as f64;
                }
                out[base + c] = round_clip_u8(acc);
            }
        }
    }
    out
}

/// Pillow-equivalent resize of a 32-bit float plane (mode `F`).
pub fn pil_resize_plane_f32(
    src: &[f32],
    in_w: usize,
    in_h: usize,
    out_w: usize,
    out_h: usize,
    kernel: Kernel,
) -> Vec<f32> {
    if in_w == out_w && in_h == out_h {
        return src.to_vec();
    }
    let hx = precompute(in_w, out_w, kernel);
    let vy = precompute(in_h, out_h, kernel);

    let mut tmp = vec![0.0f32; in_h * out_w];
    for y in 0..in_h {
        for xx in 0..out_w {
            let (s, kk) = hx.taps(xx);
            let mut acc = 0.0f32;
            for (i, kw) in kk.iter().enumerate() {
                acc += *kw as f32 * src[y * in_w + s + i];
            }
            tmp[y * out_w + xx] = acc;
        }
    }

    let mut out = vec![0.0f32; out_h * out_w];
    for yy in 0..out_h {
        let (s, kk) = vy.taps(yy);
        for xx in 0..out_w {
            let mut acc = 0.0f32;
            for (i, kw) in kk.iter().enumerate() {
                acc += *kw as f32 * tmp[(s + i) * out_w + xx];
            }
            out[yy * out_w + xx] = acc;
        }
    }
    out
}

/// torch `F.interpolate(mode="bilinear", align_corners=False)` on `(C, H, W)`.
pub fn torch_resize_chw_f32(
    src: &[f32],
    channels: usize,
    in_w: usize,
    in_h: usize,
    out_w: usize,
    out_h: usize,
) -> Vec<f32> {
    if in_w == out_w && in_h == out_h {
        return src.to_vec();
    }
    let (r0, r1, rl) = axis_weights(in_h, out_h);
    let (c0, c1, cl) = axis_weights(in_w, out_w);

    // Vertical first, then horizontal — same order as the reference.
    let mut rows = vec![0.0f32; channels * out_h * in_w];
    for c in 0..channels {
        for y in 0..out_h {
            let a = 1.0 - rl[y];
            let b = rl[y];
            let top = (c * in_h + r0[y]) * in_w;
            let bot = (c * in_h + r1[y]) * in_w;
            let dst = (c * out_h + y) * in_w;
            for x in 0..in_w {
                rows[dst + x] = src[top + x] * a + src[bot + x] * b;
            }
        }
    }

    let mut out = vec![0.0f32; channels * out_h * out_w];
    for c in 0..channels {
        for y in 0..out_h {
            let src_row = (c * out_h + y) * in_w;
            let dst_row = (c * out_h + y) * out_w;
            for x in 0..out_w {
                let a = 1.0 - cl[x];
                out[dst_row + x] = rows[src_row + c0[x]] * a + rows[src_row + c1[x]] * cl[x];
            }
        }
    }
    out
}

fn axis_weights(src: usize, dst: usize) -> (Vec<usize>, Vec<usize>, Vec<f32>) {
    let scale = src as f64 / dst as f64;
    let mut i0 = vec![0usize; dst];
    let mut i1 = vec![0usize; dst];
    let mut w = vec![0.0f32; dst];
    for i in 0..dst {
        let pos = (((i as f64) + 0.5) * scale - 0.5).max(0.0);
        let a = pos as usize;
        i0[i] = a;
        i1[i] = (a + 1).min(src - 1);
        w[i] = (pos - a as f64) as f32;
    }
    (i0, i1, w)
}
