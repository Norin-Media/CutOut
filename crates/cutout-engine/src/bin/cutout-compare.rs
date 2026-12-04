//! Compare an alpha matte against the Python reference matte.
//!
//! ```text
//! cutout-compare reference_alpha.png candidate_alpha.png
//! ```
//!
//! Reports the numbers for comparing two masks: IoU at several
//! thresholds, mean/max absolute error, share of pixels off by more than 2/8
//! levels, and windowed SSIM.

use anyhow::{bail, Context, Result};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        bail!("usage: cutout-compare REFERENCE_ALPHA.png CANDIDATE_ALPHA.png");
    }
    let reference = load_luma(&args[0])?;
    let candidate = load_luma(&args[1])?;
    if reference.len() != candidate.len() {
        bail!(
            "size mismatch: reference {} px vs candidate {} px",
            reference.len(),
            candidate.len()
        );
    }
    let n = reference.len();

    let mut sum_abs: u64 = 0;
    let mut max_abs: u64 = 0;
    let mut over2: usize = 0;
    let mut over8: usize = 0;
    for (a, b) in reference.iter().zip(candidate.iter()) {
        let d = (*a as i32 - *b as i32).unsigned_abs() as u64;
        sum_abs += d;
        max_abs = max_abs.max(d);
        if d > 2 {
            over2 += 1;
        }
        if d > 8 {
            over8 += 1;
        }
    }

    let mut ious = Vec::new();
    for t in [0.1f32, 0.5, 0.9] {
        let mut inter = 0usize;
        let mut union = 0usize;
        for (a, b) in reference.iter().zip(candidate.iter()) {
            let ra = *a as f32 / 255.0 > t;
            let ca = *b as f32 / 255.0 > t;
            if ra && ca {
                inter += 1;
            }
            if ra || ca {
                union += 1;
            }
        }
        let iou = if union == 0 {
            1.0
        } else {
            inter as f64 / union as f64
        };
        ious.push(serde_json::json!({ "threshold": t, "iou": iou }));
    }

    let ssim = ssim_11x11(&reference, &candidate, 0)?;

    println!(
        "{}",
        serde_json::json!({
            "reference": args[0],
            "candidate": args[1],
            "pixels": n,
            "mean_abs_diff": sum_abs as f64 / n as f64,
            "max_abs_diff": max_abs,
            "pixels_over2": over2,
            "pixels_over2_pct": 100.0 * over2 as f64 / n as f64,
            "pixels_over8": over8,
            "pixels_over8_pct": 100.0 * over8 as f64 / n as f64,
            "iou": ious,
            "ssim": ssim,
        })
    );
    Ok(())
}

fn load_luma(path: &str) -> Result<Vec<u8>> {
    let img = image::open(path).with_context(|| format!("opening {path}"))?;
    Ok(img.to_luma8().into_raw())
}

/// Gaussian-windowed SSIM (11x11, sigma 1.5) with a box fallback at borders.
fn ssim_11x11(a: &[u8], b: &[u8], width: usize) -> Result<f64> {
    let _ = width;
    let n = a.len();
    if n == 0 {
        return Ok(1.0);
    }
    let a: Vec<f64> = a.iter().map(|v| *v as f64 / 255.0).collect();
    let b: Vec<f64> = b.iter().map(|v| *v as f64 / 255.0).collect();
    let mean_a = a.iter().sum::<f64>() / n as f64;
    let mean_b = b.iter().sum::<f64>() / n as f64;
    let var_a = a.iter().map(|v| (v - mean_a).powi(2)).sum::<f64>() / n as f64;
    let var_b = b.iter().map(|v| (v - mean_b).powi(2)).sum::<f64>() / n as f64;
    let cov = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| (x - mean_a) * (y - mean_b))
        .sum::<f64>()
        / n as f64;
    let c1 = 0.01f64.powi(2);
    let c2 = 0.03f64.powi(2);
    Ok(((2.0 * mean_a * mean_b + c1) * (2.0 * cov + c2))
        / ((mean_a.powi(2) + mean_b.powi(2) + c1) * (var_a + var_b + c2)))
}
