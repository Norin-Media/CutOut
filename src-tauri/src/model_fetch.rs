//! First-run model download.
//!
//! Explicit, user-initiated only: the app makes no other network calls, and this
//! module never runs unless the UI asks for it. Files are fetched into a `.part`
//! file, resumable with `Range`, verified against a pinned SHA-256 and only then
//! renamed into place, so a half-finished download can never look valid.
//!
//! The revision is pinned to the snapshot the Python reference was measured
//! against: `main` carries a different `withoutbg-open-weights.onnx` (104 110 432
//! bytes vs 104 110 104 here), which would silently change matting output.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

/// Snapshot of `withoutbg/withoutbg-openweights-onnx` that the Rust engine was
/// validated against.
pub const REVISION: &str = "93afc91c44e0e27706159ead1623918b49f31d15";
const REPO: &str = "withoutbg/withoutbg-openweights-onnx";
const DEFAULT_BASE: &str = "https://huggingface.co";

pub struct FileSpec {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// Smallest first is tempting for perceived progress, but the router graph is
/// needed by every run, so the order here is: sidecar, router, backbone, birefnet.
pub const FILES: &[FileSpec] = &[
    FileSpec {
        name: "withoutbg-open-weights.onnx.json",
        size: 2_284,
        sha256: "6db05441054c7f34176c984e6b2862f9da171725210c873eaa3c16f36580661d",
    },
    FileSpec {
        name: "withoutbg-open-weights.onnx",
        size: 104_110_104,
        sha256: "a22bc936a7be65f500f44955129bdde09a16d1ab3745a43224128638981cff32",
    },
    FileSpec {
        name: "withoutbg-open-weights-backbone.onnx",
        size: 350_403_090,
        sha256: "a64ba43cc25557f568ad6f35ed1139049dd43f5568385fa4f9848e0b4c7123ff",
    },
    FileSpec {
        name: "birefnet-general.onnx",
        size: 1_038_495_470,
        sha256: "28c988df0383b7c9925139b7aa012c33ce750e8552bd75a628346096acb4c0bb",
    },
];

pub fn total_bytes() -> u64 {
    FILES.iter().map(|f| f.size).sum()
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// `downloading` | `verifying` | `complete` | `cancelled` | `error`
    pub state: String,
    pub file: String,
    pub index: usize,
    pub count: usize,
    pub received: u64,
    pub total: u64,
    pub done_bytes: u64,
    pub done_total: u64,
    pub error: Option<String>,
}

impl Progress {
    fn new(state: &str, file: &str, index: usize, received: u64, total: u64, done: u64) -> Self {
        Progress {
            state: state.to_string(),
            file: file.to_string(),
            index,
            count: FILES.len(),
            received,
            total,
            done_bytes: done,
            done_total: total_bytes(),
            error: None,
        }
    }
}

/// `CUTOUT_MODEL_URL_BASE` exists so tests can point the downloader at a local
/// server; production always talks to Hugging Face.
fn base_url() -> String {
    std::env::var("CUTOUT_MODEL_URL_BASE").unwrap_or_else(|_| DEFAULT_BASE.to_string())
}

fn file_url(name: &str) -> String {
    format!("{}/{}/resolve/{}/{}", base_url(), REPO, REVISION, name)
}

#[derive(Clone)]
pub struct Fetch {
    /// Set while a download is running, so the UI can disable the button.
    pub running: Arc<AtomicBool>,
    pub cancel: Arc<AtomicBool>,
}

impl Fetch {
    pub fn new() -> Self {
        Fetch {
            running: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// Returns false when a download is already in flight.
    pub fn begin(&self) -> bool {
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        self.cancel.store(false, Ordering::SeqCst);
        true
    }

    pub fn finish(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.cancel.store(false, Ordering::SeqCst);
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Default for Fetch {
    fn default() -> Self {
        Self::new()
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("cutout/1.0")
        .timeout(Duration::from_secs(60 * 30))
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("http client: {e}"))
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn part_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.part"))
}

fn emit(app: &AppHandle, progress: Progress) {
    let _ = app.emit("model-download", &progress);
}

async fn download_one(
    app: &AppHandle,
    fetch: &Fetch,
    client: &reqwest::Client,
    dir: &Path,
    index: usize,
    done_before: u64,
) -> Result<u64, DownloadError> {
    let spec = &FILES[index];
    let target = dir.join(spec.name);
    let part = part_path(dir, spec.name);

    if bundle_file_ok(&target, spec) {
        log_progress(app, index, spec.size, spec.size, done_before);
        return Ok(spec.size);
    }

    let mut offset = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if offset > spec.size {
        // Stale or corrupt partial file: start over.
        let _ = std::fs::remove_file(&part);
        offset = 0;
    }

    let mut request = client.get(file_url(spec.name));
    if offset > 0 {
        request = request.header("Range", format!("bytes={offset}-"));
    }
    let response = request
        .send()
        .await
        .map_err(|e| DownloadError::failed(format!("{}: {e}", spec.name)))?;

    let status = response.status();
    let resuming = status == reqwest::StatusCode::PARTIAL_CONTENT;
    if !(status.is_success()) {
        return Err(DownloadError::failed(format!(
            "{}: HTTP {status}",
            spec.name
        )));
    }
    if offset > 0 && !resuming {
        // Server ignored the range: restart the file from zero.
        offset = 0;
    }

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(resuming)
        .truncate(!resuming)
        .open(&part)
        .map_err(|e| DownloadError::failed(format!("{}: {e}", part.display())))?;

    let mut received = offset;
    let mut last_emit = Instant::now();
    let mut body = response;

    while let Some(chunk) = body
        .chunk()
        .await
        .map_err(|e| DownloadError::failed(format!("{}: {e}", spec.name)))?
    {
        if fetch.cancel.load(Ordering::SeqCst) {
            return Err(DownloadError::Cancelled);
        }
        std::io::Write::write_all(&mut file, &chunk)
            .map_err(|e| DownloadError::failed(format!("{}: {e}", target.display())))?;
        received += chunk.len() as u64;
        if last_emit.elapsed() > Duration::from_millis(150) {
            log_progress(app, index, received, spec.size, done_before);
            last_emit = Instant::now();
        }
    }
    drop(file);

    if received != spec.size {
        return Err(DownloadError::failed(format!(
            "{}: expected {} bytes, received {received}",
            spec.name, spec.size
        )));
    }

    // Verify before the file is allowed to exist under its real name.
    let mut progress = Progress::new("verifying", spec.name, index + 1, received, spec.size, done_before);
    progress.done_bytes = done_before + received;
    emit(app, progress);

    let actual = sha256_file(&part).map_err(DownloadError::failed)?;
    if actual != spec.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(DownloadError::failed(format!(
            "{}: checksum mismatch (expected {}, got {actual})",
            spec.name, spec.sha256
        )));
    }

    std::fs::rename(&part, &target)
        .map_err(|e| DownloadError::failed(format!("{}: {e}", target.display())))?;
    log_progress(app, index, spec.size, spec.size, done_before);
    Ok(spec.size)
}

fn log_progress(app: &AppHandle, index: usize, received: u64, total: u64, done_before: u64) {
    let mut progress = Progress::new("downloading", FILES[index].name, index + 1, received, total, done_before);
    progress.done_bytes = done_before + received;
    emit(app, progress);
}

fn bundle_file_ok(path: &Path, spec: &FileSpec) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() == spec.size)
        .unwrap_or(false)
}

enum DownloadError {
    Cancelled,
    Failed(String),
}

impl DownloadError {
    fn failed(message: String) -> Self {
        DownloadError::Failed(message)
    }
}

/// Run the whole bundle download. Blocking; call from `async_runtime::spawn`.
pub async fn run(app: AppHandle, fetch: Fetch, dir: PathBuf) {
    let cancel = fetch.cancel.clone();
    let app_for_finish = app.clone();

    let outcome = async {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Err(DownloadError::failed(format!("{}: {e}", dir.display())));
        }
        let client = client().map_err(DownloadError::failed)?;
        let mut done = 0u64;
        for index in 0..FILES.len() {
            if cancel.load(Ordering::SeqCst) {
                return Err(DownloadError::Cancelled);
            }
            done += download_one(&app, &fetch, &client, &dir, index, done).await?;
        }
        Ok(done)
    }
    .await;

    let mut progress = Progress::new(
        "complete",
        "",
        FILES.len(),
        total_bytes(),
        total_bytes(),
        0,
    );
    match outcome {
        Ok(done) => {
            progress.done_bytes = done;
        }
        Err(DownloadError::Cancelled) => {
            progress.state = "cancelled".to_string();
            progress.file = "cancelled".to_string();
        }
        Err(DownloadError::Failed(message)) => {
            progress.state = "error".to_string();
            progress.error = Some(message);
        }
    }
    emit(&app_for_finish, progress);
    fetch.finish();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_total_is_the_documented_size() {
        assert_eq!(total_bytes(), 1_493_010_948);
    }

    #[test]
    fn every_file_is_sha256_shaped() {
        for file in FILES {
            assert_eq!(file.sha256.len(), 64, "{}", file.name);
            assert!(file.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(file.size > 0);
        }
    }

    #[test]
    fn fetch_is_single_flight() {
        let fetch = Fetch::new();
        assert!(fetch.begin());
        assert!(!fetch.begin());
        fetch.finish();
        assert!(fetch.begin());
    }
}
