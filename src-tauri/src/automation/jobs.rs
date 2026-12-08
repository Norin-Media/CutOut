use crate::automation_product::{Processor, Request};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use uuid::Uuid;

#[derive(Clone, Serialize)]
pub struct Status {
    pub id: String,
    pub state: &'static str,
    pub percent: Option<u8>,
    pub result: Option<Value>,
    pub error: Option<String>,
}

struct Entry {
    status: Status,
    cancel: Arc<AtomicBool>,
}
#[derive(Default)]
struct History {
    entries: VecDeque<Entry>,
    closed: bool,
}
#[derive(Clone)]
pub struct Jobs {
    root: PathBuf,
    processor: Arc<Processor>,
    history: Arc<Mutex<History>>,
}

pub fn directory(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() || !path.is_dir() {
        return Err("Choose an existing absolute folder.".into());
    }
    fs::canonicalize(path).map_err(|e| e.to_string())
}

impl Jobs {
    pub fn new(root: &Path) -> Result<Self, String> {
        Ok(Self {
            root: directory(root)?,
            processor: Arc::new(Processor::new()?),
            history: Default::default(),
        })
    }
    fn resolve(&self, path: &Path) -> Result<PathBuf, String> {
        if path.as_os_str().is_empty() {
            return Err("A path is required.".into());
        }
        let resolved = self
            .root
            .join(path)
            .canonicalize()
            .map_err(|_| "Path does not exist in the workspace.")?;
        if !resolved.starts_with(&self.root) {
            return Err("Path is outside the workspace.".into());
        }
        Ok(resolved)
    }
    pub fn start(&self, mut request: Request) -> Result<Status, String> {
        request.input = self.resolve(&request.input)?;
        if !request.input.is_file() {
            return Err("Choose a regular input file.".into());
        }
        if let Some(folder) = request.output_dir.as_mut() {
            *folder = self.resolve(folder)?;
            if !folder.is_dir() {
                return Err("Output folder must be an existing directory.".into());
            }
        }
        let mut history = self.history.lock().unwrap();
        if history.closed
            || history
                .entries
                .back()
                .is_some_and(|e| matches!(e.status.state, "running" | "cancelling"))
        {
            return Err("busy".into());
        }
        let status = Status {
            id: Uuid::new_v4().to_string(),
            state: "running",
            percent: None,
            result: None,
            error: None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        if history.entries.len() == 64 {
            history.entries.pop_front();
        }
        history.entries.push_back(Entry {
            status: status.clone(),
            cancel: cancel.clone(),
        });
        let jobs = self.clone();
        tokio::task::spawn_blocking(move || {
            let output = jobs.processor.run(request, &cancel, |percent| {
                let mut history = jobs.history.lock().unwrap();
                history.entries.back_mut().unwrap().status.percent = percent;
            });
            let mut history = jobs.history.lock().unwrap();
            let status = &mut history.entries.back_mut().unwrap().status;
            match output {
                Ok(result) => {
                    status.state = "completed";
                    status.result = Some(result);
                    status.percent = Some(100);
                }
                Err(reason) if reason == "cancelled" => status.state = "cancelled",
                Err(reason) => {
                    status.state = "failed";
                    status.error = Some(reason);
                }
            }
        });
        Ok(status)
    }
    pub fn get(&self, id: &str, cancel: bool) -> Result<Status, String> {
        let mut history = self.history.lock().unwrap();
        let entry = history
            .entries
            .iter_mut()
            .find(|e| e.status.id == id)
            .ok_or("Unknown job.")?;
        if cancel && entry.status.state == "running" {
            entry.cancel.store(true, Ordering::Release);
            entry.status.state = "cancelling";
        }
        Ok(entry.status.clone())
    }
    pub fn close(&self) {
        let mut history = self.history.lock().unwrap();
        history.closed = true;
        if let Some(entry) = history.entries.back() {
            entry.cancel.store(true, Ordering::Release);
        }
    }
}
