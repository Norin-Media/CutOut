use super::{new_state, process_image, AppState};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

pub const NAME: &str = "cutout";
pub const ROUTE: &str = "/v1/cutouts";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Image inside the selected workspace. Relative paths start at its root.
    pub input: PathBuf,
    /// Existing destination folder. Defaults to the input file's folder.
    pub output_dir: Option<PathBuf>,
}
pub struct Processor(AppState);
impl Processor {
    pub fn new() -> Result<Self, String> {
        Ok(Self(new_state(None)))
    }
    pub fn run(
        &self,
        req: Request,
        cancel: &AtomicBool,
        progress: impl Fn(Option<u8>) + Sync,
    ) -> Result<Value, String> {
        let check = || {
            if cancel.load(Ordering::Acquire) {
                Err("cancelled".to_owned())
            } else {
                Ok(())
            }
        };
        check()?;
        if !self.0.model_dir.join(super::SIDECAR).is_file() {
            return Err("Install the model in CutOut before starting an image job.".into());
        }
        let input = fs::read(&req.input).map_err(|e| e.to_string())?;
        progress(None);
        let png = process_image(&self.0, &input)?;
        check()?;
        let dir = req
            .output_dir
            .as_deref()
            .or_else(|| req.input.parent())
            .ok_or("Missing output folder.")?;
        let stem = req
            .input
            .file_stem()
            .ok_or("Missing filename.")?
            .to_string_lossy();
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        temp.write_all(&png).map_err(|e| e.to_string())?;
        for n in 1u32.. {
            check()?;
            let file = if n == 1 {
                format!("{stem}-cutout.png")
            } else {
                format!("{stem} ({n})-cutout.png")
            };
            let path = dir.join(file);
            match temp.persist_noclobber(&path) {
                Ok(_) => {
                    return Ok(
                        json!({"path":path,"inputBytes":input.len(),"outputBytes":png.len()}),
                    )
                }
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => temp = e.file,
                Err(e) => return Err(e.error.to_string()),
            }
        }
        Err("No available output filename.".into())
    }
}
