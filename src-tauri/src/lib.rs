//! cutout — Tauri v2 shell around the Rust ONNX engine.
//!
//! The Vue UI talks to this through three commands instead of the old HTTP
//! sidecar:
//!
//! * `health()`  — engine/model status for the UI banner,
//! * `warmup()`  — construct the engine up front (same contract as the old
//!   FastAPI `/warmup`),
//! * `remove_background(bytes) -> png bytes` — the whole batch worker.
//!
//! Images arrive as a raw IPC body (no JSON array copies) and go back as raw
//! PNG bytes, so a 20 MB JPEG does not become a 60 MB JSON payload.

mod model_fetch;
mod automation;
mod automation_product;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cutout_engine::{
    encode_png_rgba, remove_background_bytes, render_png, render_shadow_png, Engine, RenderOptions,
};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde::Serialize;
use tauri::{Manager, State};

/// Name of the sidecar file every model bundle must contain.
const SIDECAR: &str = "withoutbg-open-weights.onnx.json";

struct AppState {
    engine: Mutex<Option<Engine>>,
    init_error: Mutex<Option<String>>,
    model_dir: PathBuf,
    /// Directories that were probed for the model bundle, in order.
    searched: Vec<PathBuf>,
    /// Path to the ONNX Runtime shared library that was found (platform
    /// dependent name).
    ort_lib: Option<PathBuf>,
    /// Serialises inference: ONNX sessions are not meant to be driven from
    /// several threads at once, and the batch queue is sequential anyway.
    jobs: Mutex<()>,
    /// First-run model download (explicit, user-initiated).
    fetch: model_fetch::Fetch,
}

#[derive(Serialize)]
struct Health {
    status: String,
    model_loaded: bool,
    model_dir: String,
    searched: Vec<String>,
    ort_runtime: Option<String>,
    categories: Vec<String>,
    error: Option<String>,
    /// True while the first-run model download is running.
    downloading: bool,
}

fn health_of(state: &AppState) -> Health {
    let error = state
        .init_error
        .lock()
        .ok()
        .and_then(|e| e.clone())
        .or_else(|| {
            if bundle_ready(&state.model_dir) {
                None
            } else {
                let mut message = format!(
                    "model bundle not found in {}",
                    state.model_dir.display()
                );
                if !state.searched.is_empty() {
                    message.push_str(". Searched:");
                    for dir in &state.searched {
                        message.push_str(&format!("\n  {}", dir.display()));
                    }
                    message.push_str(
                        "\nCopy the withoutbg bundle (*.onnx + withoutbg-open-weights.onnx.json) \
                         into the first path, or set CUTOUT_MODEL_DIR.",
                    );
                }
                Some(message)
            }
        });
    let engine = state.engine.lock().ok();
    let (model_loaded, categories) = match engine.as_ref().and_then(|e| e.as_ref()) {
        Some(engine) => (engine.graphs_loaded(), engine.categories().to_vec()),
        None => (false, Vec::new()),
    };
    Health {
        status: if error.is_none() { "ready" } else { "error" }.to_string(),
        model_loaded,
        model_dir: state.model_dir.display().to_string(),
        searched: state
            .searched
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        ort_runtime: state
            .ort_lib
            .as_ref()
            .map(|p| p.display().to_string()),
        categories,
        error,
        downloading: state.fetch.is_running(),
    }
}

#[tauri::command]
fn health(state: State<'_, AppState>) -> Health {
    health_of(&state)
}

/// Construct the engine (and load the router graph) before the first image.
#[tauri::command]
fn warmup(state: State<'_, AppState>) -> Health {
    ensure_engine(&state);
    health_of(&state)
}

// Native dialogs use the window thread. Keep rendering and batch inference
// on blocking workers so a pending image cannot delay the next dialog.
async fn image_job(
    work: impl FnOnce() -> Result<tauri::ipc::Response, String> + Send + 'static,
) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn remove_background(
    request: tauri::ipc::Request<'_>,
    app: tauri::AppHandle,
) -> Result<tauri::ipc::Response, String> {
    let data = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes.clone(),
        _ => return Err("remove_background expects raw image bytes".to_string()),
    };
    image_job(move || process_image(&app.state::<AppState>(), &data).map(tauri::ipc::Response::new)).await
}

fn process_image(state: &AppState, data: &[u8]) -> Result<Vec<u8>, String> {
    let _job = state.jobs.lock().map_err(|_| "engine lock poisoned")?;
    ensure_engine(state);
    let guard = state.engine.lock().map_err(|_| "engine lock poisoned")?;
    let engine = guard.as_ref().ok_or_else(|| {
        state
            .init_error
            .lock()
            .ok()
            .and_then(|e| e.clone())
            .unwrap_or_else(|| "engine unavailable".to_string())
    })?;
    let removal = remove_background_bytes(engine, data).map_err(|e| format!("{e:#}"))?;
    let png = encode_png_rgba(removal.width as u32, removal.height as u32, &removal.rgba)
        .map_err(|e| format!("{e:#}"))?;
    Ok(png)
}

/// Compose a cutout onto a background/shadow preset. The cutout travels as
/// base64 alongside the render options.
#[tauri::command]
async fn render_image(png_base64: String, options: RenderOptions) -> Result<tauri::ipc::Response, String> {
    image_job(move || {
        let bytes = BASE64.decode(png_base64).map_err(|e| format!("invalid image payload: {e}"))?;
        let png = render_png(&bytes, &options).map_err(|e| format!("{e:#}"))?;
        Ok(tauri::ipc::Response::new(png))
    }).await
}

/// Shadow-only layer for the PSD export: black pixels whose alpha is the cast
/// shadow at source resolution. An empty reply means "shadow is off".
#[tauri::command]
async fn render_shadow(
    png_base64: String,
    shadow: String,
    shadow_opacity: f32,
) -> Result<tauri::ipc::Response, String> {
    let mode = match shadow.as_str() {
        "off" => cutout_engine::ShadowMode::Off,
        "autodetect" => cutout_engine::ShadowMode::Autodetect,
        "car" => cutout_engine::ShadowMode::Car,
        "3d" => cutout_engine::ShadowMode::ThreeD,
        "drop" => cutout_engine::ShadowMode::Drop,
        other => return Err(format!("unknown shadow mode {other}")),
    };
    image_job(move || {
        let bytes = BASE64.decode(png_base64).map_err(|e| format!("invalid image payload: {e}"))?;
        let png = render_shadow_png(&bytes, mode, shadow_opacity).map_err(|e| format!("{e:#}"))?;
        Ok(tauri::ipc::Response::new(png.unwrap_or_default()))
    }).await
}

/// First-run model download. Returns immediately; progress arrives as
/// `model-download` events and the command reports the target directory.
#[tauri::command]
fn download_model(app: tauri::AppHandle, state: tauri::State<AppState>) -> Result<String, String> {
    if !state.fetch.begin() {
        return Err("a model download is already running".to_string());
    }
    let dir = state.model_dir.clone();
    let fetch = state.fetch.clone();
    let app_for_reset = app.clone();
    tauri::async_runtime::spawn(async move {
        model_fetch::run(app.clone(), fetch, dir).await;
        // Whatever failed before the bundle existed is now stale.
        if let Some(state) = app_for_reset.try_state::<AppState>() {
            if let Ok(mut err) = state.init_error.lock() {
                *err = None;
            }
        }
    });
    Ok(state.model_dir.display().to_string())
}

/// Ask a running download to stop; it keeps its `.part` files for a later resume.
#[tauri::command]
fn cancel_model_download(state: tauri::State<AppState>) {
    state.fetch.request_cancel();
}

/// Write bytes to an explicit path (the Save dialog's choice).
#[tauri::command]
fn save_file(path: String, data_base64: String) -> Result<String, String> {
    let bytes = BASE64
        .decode(data_base64.as_bytes())
        .map_err(|e| format!("invalid payload: {e}"))?;
    let path = PathBuf::from(path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    std::fs::write(&path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

/// Write into a folder without ever overwriting: `photo.png`, `photo (1).png`, …
#[tauri::command]
fn save_into_folder(folder: String, name: String, data_base64: String) -> Result<String, String> {
    let bytes = BASE64
        .decode(data_base64.as_bytes())
        .map_err(|e| format!("invalid payload: {e}"))?;
    let dir = PathBuf::from(&folder);
    if !dir.is_dir() {
        return Err(format!("output folder does not exist: {}", dir.display()));
    }
    let safe_name = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect::<String>();
    let path = unique_path(&dir, &safe_name);
    std::fs::write(&path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, ext)) => (stem, Some(ext)),
        None => (name, None),
    };
    for n in 1..10_000 {
        let file = match extension {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let path = dir.join(file);
        if !path.exists() {
            return path;
        }
    }
    candidate
}

fn ensure_engine(state: &AppState) {
    let mut guard = match state.engine.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.is_some() {
        return;
    }
    if let Some(dll) = &state.ort_lib {
        // `ort` is built with `load-dynamic`; point it at the shipped runtime.
        if std::env::var_os("CUTOUT_ORT_DLL").is_none() {
            std::env::set_var("CUTOUT_ORT_DLL", dll);
        }
    }
    match Engine::new(&state.model_dir) {
        Ok(engine) => {
            if let Ok(mut err) = state.init_error.lock() {
                *err = None;
            }
            *guard = Some(engine);
        }
        Err(e) => {
            let message = format!("{e:#}");
            eprintln!("cutout: engine init failed: {message}");
            if let Ok(mut err) = state.init_error.lock() {
                *err = Some(message);
            }
        }
    }
}

fn bundle_ready(dir: &Path) -> bool {
    dir.join(SIDECAR).is_file()
}

/// Where the model bundle lives: explicit override, a `models` folder next to
/// the executable (portable installs), the app data directory, then every
/// Hugging Face cache the Python SDK may have populated.
///
/// Returns the chosen directory plus the list it searched, so `health` can explain
/// itself instead of just saying "not found".
fn resolve_model_dir(app: Option<&tauri::AppHandle>) -> (PathBuf, Vec<PathBuf>) {
    let mut searched: Vec<PathBuf> = Vec::new();

    if let Some(dir) = std::env::var_os("CUTOUT_MODEL_DIR") {
        // Explicit override wins outright: no silent fallback elsewhere, so a
        // wrong path is visible instead of mysteriously "working".
        return (PathBuf::from(dir), searched);
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent().map(|d| d.join("models")) {
            if bundle_ready(&dir) {
                return (dir, searched);
            }
            searched.push(dir);
        }
    }

    let local = app.and_then(|a| a.path().app_data_dir().ok())
        .or_else(|| dirs::data_dir().map(|p| p.join("com.webbproffs.cutout")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("models");
    if bundle_ready(&local) {
        return (local, searched);
    }
    searched.push(local.clone());

    for dir in hf_cache_dirs(app) {
        if bundle_ready(&dir) {
            return (dir, searched);
        }
        searched.push(dir);
    }

    (local, searched)
}

/// Candidate Hugging Face cache directories, in order of precedence.
///
/// The home directory comes from the OS (Tauri's known-folder lookup) rather
/// than `USERPROFILE`: the NSIS installer launches the app with a stripped
/// environment, and an env-only lookup silently loses the cache there.
fn hf_cache_dirs(app: Option<&tauri::AppHandle>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::var_os("HF_HUB_CACHE") {
        roots.push(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("HF_HOME") {
        roots.push(PathBuf::from(dir).join("hub"));
    }
    if let Some(home) = home_dir(app) {
        roots.push(home.join(".cache").join("huggingface").join("hub"));
        roots.push(home.join(".cache").join("huggingface_hub"));
    }

    let mut candidates = Vec::new();
    for root in roots {
        candidates.push(
            root.join("models--withoutbg--withoutbg-openweights-onnx")
                .join("snapshots")
                .join("93afc91c44e0e27706159ead1623918b49f31d15"),
        );
        // Any other snapshot revision of the same model still works.
        if let Ok(entries) = std::fs::read_dir(
            root.join("models--withoutbg--withoutbg-openweights-onnx")
                .join("snapshots"),
        ) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    candidates.push(entry.path());
                }
            }
        }
    }
    candidates
}

fn home_dir(app: Option<&tauri::AppHandle>) -> Option<PathBuf> {
    if let Some(home) = app.and_then(|a| a.path().home_dir().ok()).or_else(dirs::home_dir) {
        if home.is_dir() {
            return Some(home);
        }
    }
    for var in ["USERPROFILE", "HOME"] {
        if let Some(value) = std::env::var_os(var) {
            let path = PathBuf::from(value);
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    // Windows can also carry the home directory split across two variables.
    if let (Some(drive), Some(path)) = (
        std::env::var_os("HOMEDRIVE"),
        std::env::var_os("HOMEPATH"),
    ) {
        let mut joined = PathBuf::from(drive);
        joined.push(path);
        if joined.is_dir() {
            return Some(joined);
        }
    }
    None
}

/// Where the ONNX Runtime shared library lives: bundled resource, next to the
/// executable, or the override environment variable.
///
/// The filename is platform dependent (`onnxruntime.dll` /
/// `libonnxruntime.1.31.0.dylib` / `libonnxruntime.so.1.31.0`), so the candidate
/// list comes from the engine crate instead of being spelled out here.
fn resolve_ort_lib(app: Option<&tauri::AppHandle>) -> Option<PathBuf> {
    let names = cutout_engine::pipeline::ort_lib_names();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("CUTOUT_ORT_DLL") {
        candidates.push(PathBuf::from(path));
    }
    if let Some(resources) = app.and_then(|a|a.path().resource_dir().ok()).or_else(|| {
        let exe=std::env::current_exe().ok()?;
        let dir=exe.parent()?;
        if cfg!(target_os="macos") { Some(dir.join("../Resources")) }
        else if cfg!(target_os="linux") { Some(dir.join("../lib/cutout")) }
        else { Some(dir.to_owned()) }
    }) {
        for name in names.iter().copied() {
            candidates.push(resources.join("resources").join(name));
            candidates.push(resources.join(name));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in names.iter().copied() {
                candidates.push(dir.join(name));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn new_state(app: Option<&tauri::AppHandle>) -> AppState {
    let (model_dir, searched) = resolve_model_dir(app);
    let ort_lib = resolve_ort_lib(app);
    #[cfg(windows)]
    if let Some(dll) = &ort_lib {
        // The runtime's sibling DLLs (`onnxruntime_providers_shared.dll`)
        // are resolved through the normal DLL search path, so put the
        // runtime's directory on PATH before `ort` loads it. On Unix the
        // loader ignores a PATH set after process start, so there is
        // nothing equivalent to do here.
        if let Some(dir) = dll.parent() {
            let mut paths = vec![dir.to_path_buf()];
            if let Some(existing) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                std::env::set_var("PATH", joined);
            }
        }
    }
    AppState {
        engine: Mutex::new(None),
        init_error: Mutex::new(None),
        model_dir,
        searched,
        ort_lib,
        jobs: Mutex::new(()),
        fetch: model_fetch::Fetch::new(),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    automation::run_if_requested();
    tauri::Builder::default()
        .manage(automation::Api::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let state = new_state(Some(app.handle()));
            // WKWebView routes Cmd+C/V/X/A through the native Edit menu; without
            // an app menu those shortcuts do nothing in text inputs. Installing
            // the default menu also gives About/Quit a home.
            //
            // Written as a runtime check (`cfg!`) rather than an attribute so the
            // Windows/Linux builds still type-check this block — the macOS path
            // is otherwise never compiled on the machine that does the porting.
            if cfg!(target_os = "macos") {
                match tauri::menu::Menu::default(app.handle()) {
                    Ok(menu) => {
                        if let Err(e) = app.handle().set_menu(menu) {
                            eprintln!("cutout: could not install the app menu: {e}");
                        }
                    }
                    Err(e) => eprintln!("cutout: could not build the default menu: {e}"),
                }
            }
            println!(
                "cutout: model dir {} | onnxruntime {}",
                state.model_dir.display(),
                state.ort_lib
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "<not found>".to_string())
            );
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            health,
            warmup,
            remove_background,
            render_image,
            render_shadow,
            save_file,
            save_into_folder,
            download_model,
            cancel_model_download,
            automation::mcp_config, automation::api_connection, automation::start_api, automation::stop_api
        ])
        .run(tauri::generate_context!())
        .expect("error while running cutout");
}
