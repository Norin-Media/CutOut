//! Run background removal on one image and save the RGBA and alpha outputs.
//!
//! ```text
//! cutout-ort --in photo.jpg --out out/ [--model-dir DIR] [--alpha-only]
//! ```

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use cutout_engine::{encode_png_gray, encode_png_rgba, remove_background_bytes, Engine};

fn main() -> Result<()> {
    let mut input: Option<PathBuf> = None;
    let mut out_dir = PathBuf::from(".");
    let mut model_dir: Option<PathBuf> = None;
    let mut dump_dir: Option<PathBuf> = None;
    let mut repeat: usize = 1;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--in" => input = Some(PathBuf::from(need(&mut args, "--in")?)),
            "--out" => out_dir = PathBuf::from(need(&mut args, "--out")?),
            "--model-dir" => model_dir = Some(PathBuf::from(need(&mut args, "--model-dir")?)),
            "--dump" => dump_dir = Some(PathBuf::from(need(&mut args, "--dump")?)),
            "--repeat" => repeat = need(&mut args, "--repeat")?.parse().unwrap_or(1),
            other => bail!("unknown argument {other}"),
        }
    }
    let input = input.context("missing --in IMAGE")?;
    std::fs::create_dir_all(&out_dir)?;

    let load_start = std::time::Instant::now();
    let engine = match model_dir {
        Some(dir) => Engine::new(dir)?,
        None => Engine::from_hf_cache()?,
    };
    let load_ms = load_start.elapsed().as_millis();

    let bytes = std::fs::read(&input)
        .with_context(|| format!("reading input {}", input.display()))?;

    let mut last = None;
    for run in 0..repeat.max(1) {
        let start = std::time::Instant::now();
        let removal = match &dump_dir {
            Some(dir) => {
                let rgb = cutout_engine::decode_rgb(&bytes)?;
                engine.remove_background_dumping(&rgb, dir)?
            }
            None => remove_background_bytes(&engine, &bytes)?,
        };
        let total_ms = start.elapsed().as_millis();
        if run + 1 < repeat {
            eprintln!(
                "run {} total_ms={} router_ms={} branch_ms={} graph_load_ms={}",
                run + 1,
                total_ms,
                removal.timings.router_ms,
                removal.timings.branch_ms,
                removal.timings.load_ms
            );
        }
        last = Some((removal, total_ms));
    }
    let (removal, total_ms) = last.expect("at least one run");

    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".into());
    let rgba_path = out_dir.join(format!("{stem}_rgba.png"));
    let alpha_path = out_dir.join(format!("{stem}_alpha.png"));
    std::fs::write(
        &rgba_path,
        encode_png_rgba(
            removal.width as u32,
            removal.height as u32,
            &removal.rgba,
        )?,
    )?;
    std::fs::write(
        &alpha_path,
        encode_png_gray(
            removal.width as u32,
            removal.height as u32,
            &removal.alpha,
        )?,
    )?;

    let corner = removal.alpha[0];
    let center = removal.alpha[(removal.height / 2) * removal.width + removal.width / 2];
    println!(
        "{}",
        serde_json::json!({
            "input": input.display().to_string(),
            "size": [removal.width, removal.height],
            "category": removal.route.category,
            "pipeline": removal.route.pipeline,
            "engine_load_ms": load_ms,
            "total_ms": total_ms,
            "fit_ms": removal.timings.fit_ms,
            "router_ms": removal.timings.router_ms,
            "branch_ms": removal.timings.branch_ms,
            "graph_load_ms": removal.timings.load_ms,
            "post_ms": removal.timings.post_ms,
            "alpha_corner": corner,
            "alpha_center": center,
            "rgba_out": rgba_path.display().to_string(),
            "alpha_out": alpha_path.display().to_string(),
        })
    );
    Ok(())
}

fn need(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String> {
    args.next()
        .with_context(|| format!("{flag} needs a value"))
}
