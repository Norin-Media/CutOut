//! CLI for the post-processing stage: take a transparent cutout PNG, apply a
//! background + shadow preset + output size, write a PNG.
//!
//! ```text
//! cutout-render --in out/portrait_rgba.png --out out/portrait-hero.png \
//!               --background color --color '#22c55e' \
//!               --shadow drop --opacity 70 --max 1200
//! ```

use std::process::ExitCode;

use cutout_engine::post::{render, Background, RenderOptions, ShadowMode};
use cutout_engine::{decode_rgba, encode_png_rgba};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).peekable();
    let mut input: Option<String> = None;
    let mut output: Option<String> = None;
    let mut opts = RenderOptions::default();

    while let Some(arg) = args.next() {
        let mut value = |name: &str| -> Result<String, String> {
            args.next()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        let result = (|| -> Result<(), String> {
            match arg.as_str() {
                "--in" => input = Some(value("--in")?),
                "--out" => output = Some(value("--out")?),
                "--background" => {
                    opts.background = match value("--background")?.as_str() {
                        "transparent" => Background::Transparent,
                        "color" => Background::Color,
                        other => return Err(format!("unknown background {other}")),
                    }
                }
                "--color" => opts.color = Some(value("--color")?),
                "--shadow" => {
                    opts.shadow = match value("--shadow")?.as_str() {
                        "off" => ShadowMode::Off,
                        "autodetect" => ShadowMode::Autodetect,
                        "car" => ShadowMode::Car,
                        "3d" => ShadowMode::ThreeD,
                        "drop" => ShadowMode::Drop,
                        other => return Err(format!("unknown shadow {other}")),
                    }
                }
                "--opacity" => {
                    let raw = value("--opacity")?;
                    let pct: f32 = raw.parse().map_err(|_| format!("bad --opacity {raw}"))?;
                    opts.shadow_opacity = (pct / 100.0).clamp(0.0, 1.0);
                }
                "--max" => {
                    let raw = value("--max")?;
                    opts.max_size = Some(raw.parse().map_err(|_| format!("bad --max {raw}"))?);
                }
                "-h" | "--help" => {
                    println!(
                        "usage: cutout-render --in PNG --out PNG \
                         [--background transparent|color] [--color #rrggbb] \
                         [--shadow off|autodetect|car|3d|drop] [--opacity 0-100] [--max N]"
                    );
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument {other}")),
            }
            Ok(())
        })();
        if let Err(message) = result {
            eprintln!("cutout-render: {message}");
            return ExitCode::from(2);
        }
    }

    let (Some(input), Some(output)) = (input, output) else {
        eprintln!("cutout-render: --in and --out are required");
        return ExitCode::from(2);
    };

    let bytes = match std::fs::read(&input) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("cutout-render: cannot read {input}: {e}");
            return ExitCode::from(1);
        }
    };
    let source = match decode_rgba(&bytes) {
        Ok(image) => image,
        Err(e) => {
            eprintln!("cutout-render: {input}: {e:#}");
            return ExitCode::from(1);
        }
    };
    let rendered = match render(&source, &opts) {
        Ok(image) => image,
        Err(e) => {
            eprintln!("cutout-render: {e:#}");
            return ExitCode::from(1);
        }
    };
    let png = match encode_png_rgba(rendered.width, rendered.height, &rendered.data) {
        Ok(png) => png,
        Err(e) => {
            eprintln!("cutout-render: {e:#}");
            return ExitCode::from(1);
        }
    };
    if let Some(dir) = std::path::Path::new(&output).parent() {
        if !dir.as_os_str().is_empty() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                eprintln!("cutout-render: cannot create {}: {e}", dir.display());
                return ExitCode::from(1);
            }
        }
    }
    if let Err(e) = std::fs::write(&output, &png) {
        eprintln!("cutout-render: cannot write {output}: {e}");
        return ExitCode::from(1);
    }

    println!(
        "{{\"input\":\"{}\",\"output\":\"{}\",\"size\":[{},{}],\"background\":\"{:?}\",\"shadow\":\"{:?}\",\"opacity\":{},\"bytes\":{}}}",
        input,
        output,
        rendered.width,
        rendered.height,
        opts.background,
        opts.shadow,
        opts.shadow_opacity,
        png.len()
    );
    ExitCode::SUCCESS
}
