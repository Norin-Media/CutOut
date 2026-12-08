mod http;
mod jobs;
mod mcp;

use crate::automation_product::NAME;
use http::Connection;
use jobs::{directory, Jobs};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Child,
    sync::Mutex,
};

// The AppImage mount is temporary. Clients must launch the outer image.
fn executable() -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE") {
        let image = PathBuf::from(image);
        if image.is_absolute() && image.is_file() {
            return Ok(image);
        }
    }
    std::env::current_exe().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn mcp_config(root: PathBuf) -> Result<Value, String> {
    directory(&root)?;
    Ok(json!({"mcpServers":{(NAME):{"command":executable()?,"args":["--mcp","--root",root]}}}))
}
struct Active {
    child: Child,
    connection: Connection,
}

#[derive(Default)]
pub struct Api(Mutex<Option<Active>>);

#[tauri::command]
pub async fn api_connection(state: tauri::State<'_, Api>) -> Result<Option<Connection>, String> {
    let mut slot = state.0.lock().await;
    if let Some(active) = slot.as_mut() {
        if active
            .child
            .try_wait()
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Ok(Some(active.connection.clone()));
        }
        *slot = None;
    }
    Ok(None)
}
#[tauri::command]
pub async fn start_api(root: PathBuf, state: tauri::State<'_, Api>) -> Result<Connection, String> {
    directory(&root)?;
    let mut slot = state.0.lock().await;
    if let Some(active) = slot.as_mut() {
        if active
            .child
            .try_wait()
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Err("API already running.".into());
        }
    }
    let mut command = tokio::process::Command::new(executable()?);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command
        .arg("--api")
        .arg("--root")
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("Missing startup pipe.")?).lines();
    let startup = tokio::time::timeout(std::time::Duration::from_secs(20), lines.next_line()).await;
    let connection: Connection = match startup {
        Ok(Ok(Some(line))) => {
            serde_json::from_str(&line).map_err(|_| "Invalid API startup response.")?
        }
        _ => return Err("The local API did not start.".into()),
    };
    *slot = Some(Active {
        child,
        connection: connection.clone(),
    });
    Ok(connection)
}
#[tauri::command]
pub async fn stop_api(state: tauri::State<'_, Api>) -> Result<(), String> {
    let mut slot = state.0.lock().await;
    if let Some(mut active) = slot.take() {
        drop(active.child.stdin.take());
        active.child.wait().await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn run_if_requested() {
    let mut args = std::env::args_os().skip(1);
    let mode = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("--mcp") => "mcp",
        Some("--api") => "api",
        _ => return,
    };
    let result = (|| {
        if args.next().as_deref() != Some(std::ffi::OsStr::new("--root")) {
            return Err("Expected --root FOLDER".into());
        }
        let root = args.next().ok_or("Missing workspace folder.")?;
        let port = match args.next() {
            Some(flag) if mode == "api" && flag == "--port" => args
                .next()
                .and_then(|s| s.to_str()?.parse::<u16>().ok())
                .ok_or("Invalid port.")?,
            None => 0,
            _ => return Err("Unknown option.".into()),
        };
        if args.next().is_some() {
            return Err("Unexpected argument.".into());
        }
        let jobs = Jobs::new(Path::new(&root))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let result = runtime.block_on(async {
            if mode == "mcp" {
                mcp::serve(jobs.clone()).await
            } else {
                http::serve(jobs.clone(), port).await
            }
        });
        jobs.close();
        result
    })();
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1)
    }
    std::process::exit(0)
}
