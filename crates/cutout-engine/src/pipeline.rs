//! Rust port of the `withoutbg` *routed* open-weights pipeline
//! (`withoutbg/routed.py` + `withoutbg/models.py`), executed through `ort`
//! against the exact same ONNX graphs.
//!
//! Pipeline (sidecar schema 3, `pipeline: "routed"`):
//!
//! 1. downscale to `max_inference_size` (Pillow BICUBIC) if needed,
//! 2. ConvNeXt backbone (`withoutbg-open-weights-backbone.onnx`) at 448² →
//!    router logits + f0..f3 features,
//! 3. branch on the arg-max category:
//!    * hard/opaque, flat scene, vehicle → BiRefNet at 1024²,
//!    * fine strand, soft detail, transparency → matting graph
//!      (`withoutbg-open-weights.onnx`, depth 518² bicubic + matting 448²
//!      bilinear + router features) → coarse alpha 448²,
//! 4. alpha bilinearly upsampled to working size, quantised, resized to the
//!    native size (Pillow BILINEAR),
//! 5. RGBA composite over the untouched source pixels.
//!
//! Every resize is a faithful port of the reference, not an approximation;
//! drift here is what shows up as worse edges.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::resample::{self, Kernel};

/// Pinned Hugging Face snapshot the Python SDK uses (`models.HF_REVISION`).
pub const HF_REPO: &str = "models--withoutbg--withoutbg-openweights-onnx";
pub const HF_REVISION: &str = "93afc91c44e0e27706159ead1623918b49f31d15";

#[derive(Debug, Deserialize)]
pub struct Sidecar {
    pub schema_version: u32,
    pub pipeline: String,
    pub max_inference_size: [i64; 2],
    pub router: RouterSpec,
    pub coarse: GraphSpec,
    pub birefnet: GraphSpec,
}

#[derive(Debug, Deserialize)]
pub struct RouterSpec {
    pub file: String,
    pub sha256: String,
    pub inputs: HashMap<String, InputSpec>,
    pub logits_name: String,
    pub feature_names: Vec<String>,
    pub categories: Vec<String>,
    pub birefnet_categories: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct GraphSpec {
    pub file: String,
    pub sha256: String,
    pub inputs: HashMap<String, InputSpec>,
    pub output_name: String,
    pub output_size: u32,
}

#[derive(Debug, Deserialize, Clone)]
pub struct InputSpec {
    pub size: u32,
    pub resize: String,
    pub interpolation: String,
    pub antialias: bool,
}

/// RGB8 image with interleaved samples.
pub struct Rgb8 {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Rgb8 {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Result<Self> {
        if data.len() != width * height * 3 {
            bail!(
                "rgb buffer is {} bytes, expected {}",
                data.len(),
                width * height * 3
            );
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }
}

/// What the router decided for one image.
#[derive(Debug, Clone)]
pub struct Route {
    pub category: String,
    /// `"birefnet"` or `"matting"`.
    pub pipeline: String,
}

#[derive(Debug, Clone, Default)]
pub struct Timings {
    pub fit_ms: u128,
    pub router_ms: u128,
    pub branch_ms: u128,
    pub post_ms: u128,
    /// Time spent loading/optimising ONNX graphs (first use of each branch).
    pub load_ms: u128,
}

#[derive(Debug, Clone)]
pub struct Removal {
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub alpha: Vec<u8>,
    pub route: Route,
    pub timings: Timings,
}

enum Graph {
    Router,
    Coarse,
    Birefnet,
}

/// Lazily-loaded ONNX graphs — nothing is loaded until it is first needed, so
/// a hard-object image never pays for the 1 GB BiRefNet graph being resident
/// up front (the Python SDK behaves the same way).
pub struct Engine {
    dir: PathBuf,
    sidecar: Sidecar,
    env: ort::environment::Environment,
    threads: Option<usize>,
    router: Mutex<Option<Session>>,
    coarse: Mutex<Option<Session>>,
    birefnet: Mutex<Option<Session>>,
    load_micros: std::sync::atomic::AtomicU64,
}

impl Engine {
    /// Load the bundle from a directory containing the sidecar + ONNX graphs.
    pub fn new(model_dir: impl AsRef<Path>) -> Result<Self> {
        let dir = model_dir.as_ref().to_path_buf();
        let sidecar_path = dir.join("withoutbg-open-weights.onnx.json");
        let raw = std::fs::read_to_string(&sidecar_path)
            .with_context(|| format!("reading sidecar {}", sidecar_path.display()))?;
        let sidecar: Sidecar =
            serde_json::from_str(&raw).with_context(|| "parsing model sidecar")?;
        if sidecar.schema_version != 3 || sidecar.pipeline != "routed" {
            bail!(
                "unsupported bundle: schema {} pipeline {}",
                sidecar.schema_version,
                sidecar.pipeline
            );
        }

        // `ort` is built with `load-dynamic`: ONNX Runtime is loaded at runtime
        // from a DLL we ship (or point at), so the app has no static C++ deps
        // and works with the exact 1.31 runtime the Python reference uses.
        let ort_lib = locate_ort_lib(&dir);
        let builder = match &ort_lib {
            Some(path) => ort::init_from(path)
                .with_context(|| format!("loading ONNX Runtime from {}", path.display()))?,
            None => ort::init(),
        };
        let env = builder
            .with_name("cutout-engine")
            .build()
            .context("initialising ONNX Runtime")?;
        let threads = std::env::var("CUTOUT_ORT_THREADS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|v| *v > 0);

        Ok(Self {
            dir,
            sidecar,
            env,
            threads,
            router: Mutex::new(None),
            coarse: Mutex::new(None),
            birefnet: Mutex::new(None),
            load_micros: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// Microseconds spent loading ONNX graphs so far (diagnostics/benchmarks).
    pub fn graph_load_micros(&self) -> u64 {
        self.load_micros.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether at least one ONNX graph has been loaded (i.e. the first image
    /// already ran).
    pub fn graphs_loaded(&self) -> bool {
        self.load_micros.load(std::sync::atomic::Ordering::Relaxed) > 0
    }

    /// Drop every loaded graph (frees the ~1.5 GB of weights).
    pub fn unload_graphs(&self) {
        *self.router.lock().expect("graph mutex poisoned") = None;
        *self.coarse.lock().expect("graph mutex poisoned") = None;
        *self.birefnet.lock().expect("graph mutex poisoned") = None;
    }

    /// Bundle in the default Hugging Face cache (same files the Python SDK uses).
    pub fn from_hf_cache() -> Result<Self> {
        let cache = std::env::var_os("HF_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".cache")))
            .context("cannot locate a home directory for the Hugging Face cache")?;
        let dir = cache
            .join("huggingface")
            .join("hub")
            .join(HF_REPO)
            .join("snapshots")
            .join(HF_REVISION);
        Self::new(dir)
    }

    pub fn model_dir(&self) -> &Path {
        &self.dir
    }

    pub fn categories(&self) -> &[String] {
        &self.sidecar.router.categories
    }

    /// Load, verify and cache one graph. SHA256 is checked against the sidecar
    /// exactly like the Python SDK does before it runs anything.
    fn with_graph<T>(
        &self,
        which: Graph,
        f: impl FnOnce(&mut Session) -> Result<T>,
    ) -> Result<T> {
        let (slot, file, sha) = match which {
            Graph::Router => (
                &self.router,
                self.sidecar.router.file.clone(),
                self.sidecar.router.sha256.clone(),
            ),
            Graph::Coarse => (
                &self.coarse,
                self.sidecar.coarse.file.clone(),
                self.sidecar.coarse.sha256.clone(),
            ),
            Graph::Birefnet => (
                &self.birefnet,
                self.sidecar.birefnet.file.clone(),
                self.sidecar.birefnet.sha256.clone(),
            ),
        };
        let mut guard = slot.lock().expect("graph mutex poisoned");
        if guard.is_none() {
            let load_start = Instant::now();
            let path = self.dir.join(&file);
            verify_sha256(&path, &sha)
                .with_context(|| format!("verifying model graph {}", path.display()))?;
            let builder = Session::builder(&self.env)
                .context("creating session builder")?
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .unwrap_or_else(|e| e.recover());
            // Let ONNX Runtime pick its own intra-op pool (physical cores) by
            // default; forcing all logical cores measurably oversubscribes and
            // slows 1024² inference down.
            let mut builder = match self.threads {
                Some(threads) => builder
                    .with_intra_threads(threads)
                    .unwrap_or_else(|e| e.recover()),
                None => builder,
            };
            let session = builder
                .commit_from_file(&path)
                .with_context(|| format!("loading ONNX graph {}", path.display()))?;
            *guard = Some(session);
            self.load_micros.fetch_add(
                load_start.elapsed().as_micros() as u64,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        f(guard.as_mut().expect("session loaded"))
    }

    /// Remove the background: returns RGBA bytes at the native image size.
    pub fn remove_background(&self, rgb: &Rgb8) -> Result<Removal> {
        self.run(rgb, None)
    }

    /// Same as [`Engine::remove_background`], but also dumps every intermediate
    /// tensor to `dump_dir` (`.f32` raw little-endian + `.json` shape) so the
    /// port can be diffed stage by stage against the Python reference.
    pub fn remove_background_dumping(&self, rgb: &Rgb8, dump_dir: &Path) -> Result<Removal> {
        std::fs::create_dir_all(dump_dir)
            .with_context(|| format!("creating dump dir {}", dump_dir.display()))?;
        self.run(rgb, Some(dump_dir))
    }

    fn run(&self, rgb: &Rgb8, dump: Option<&Path>) -> Result<Removal> {
        let start = Instant::now();
        let (work_w, work_h, _) = fit_max_size(
            rgb.width,
            rgb.height,
            self.sidecar.max_inference_size[0] as usize,
            self.sidecar.max_inference_size[1] as usize,
        );
        let work = if (work_w, work_h) == (rgb.width, rgb.height) {
            rgb.data.clone()
        } else {
            resample::pil_resize_u8(
                &rgb.data,
                3,
                rgb.width,
                rgb.height,
                work_w,
                work_h,
                Kernel::Bicubic,
            )
        };
        let fit_ms = start.elapsed().as_millis();
        if let Some(dir) = dump {
            dump_u8(dir, "work_rgb", &work, &[work_h, work_w, 3])?;
        }

        // Reference: `np.asarray(work, float32) / 255.0`, HWC.
        let hwc: Vec<f32> = work.iter().map(|v| *v as f32 / 255.0).collect();
        let chw = to_chw(&hwc, work_w, work_h);

        // --- router -------------------------------------------------------
        let router_size = input_spec(
            self.sidecar.router.inputs.get("rgb_matting"),
            "rgb_matting",
        )?
        .size as usize;
        let matting =
            resample::torch_resize_chw_f32(&chw, 3, work_w, work_h, router_size, router_size);
        if let Some(dir) = dump {
            dump_f32(dir, "rgb_matting", &matting, &[1, 3, router_size, router_size])?;
        }

        let t = Instant::now();
        let (route, logits, features) = self.run_router(&matting, router_size)?;
        let router_ms = t.elapsed().as_millis();
        if let Some(dir) = dump {
            dump_f32(dir, "route_logits", &logits, &[1, logits.len()])?;
            for (name, data, dims) in &features {
                dump_f32(dir, name, data, dims)?;
            }
        }

        // --- branch -------------------------------------------------------
        let (coarse, coarse_h, coarse_w, branch_ms) = if route.pipeline == "birefnet" {
            self.run_birefnet(&chw, work_w, work_h, dump)?
        } else {
            self.run_coarse(&chw, work_w, work_h, &matting, &features, dump)?
        };

        // --- post ---------------------------------------------------------
        let t = Instant::now();
        let upsampled =
            resample::torch_resize_chw_f32(&coarse, 1, coarse_w, coarse_h, work_w, work_h);
        let mut matte: Vec<u8> = Vec::with_capacity(work_w * work_h);
        for v in &upsampled {
            let a = v.clamp(0.0, 1.0) * 255.0 + 0.5;
            matte.push(a.clamp(0.0, 255.0) as u8);
        }
        if (work_w, work_h) != (rgb.width, rgb.height) {
            matte = resample::pil_resize_u8(
                &matte,
                1,
                work_w,
                work_h,
                rgb.width,
                rgb.height,
                Kernel::Bilinear,
            );
        }
        let mut rgba = Vec::with_capacity(rgb.width * rgb.height * 4);
        for (px, a) in rgb.data.chunks_exact(3).zip(matte.iter()) {
            rgba.extend_from_slice(&[px[0], px[1], px[2], *a]);
        }
        let post_ms = t.elapsed().as_millis();

        Ok(Removal {
            rgba,
            width: rgb.width,
            height: rgb.height,
            alpha: matte,
            route,
            timings: Timings {
                fit_ms,
                router_ms,
                branch_ms,
                post_ms,
                load_ms: self.graph_load_micros() as u128 / 1000,
            },
        })
    }

    fn run_router(
        &self,
        matting: &[f32],
        size: usize,
    ) -> Result<(Route, Vec<f32>, Vec<(String, Vec<f32>, Vec<usize>)>)> {
        let spec = &self.sidecar.router;

        let (logits, features) = self.with_graph(Graph::Router, |session| {
            let outputs = session.run(ort::inputs![
                "rgb_matting" => tensor(vec![1, 3, size, size], matting.to_vec())?
            ])?;
            let (shape, data) = outputs[spec.logits_name.as_str()].try_extract_tensor::<f32>()?;
            if shape.num_elements() != self.sidecar.router.categories.len() {
                bail!("router logits have unexpected shape {shape:?}");
            }
            let logits = data.to_vec();
            let mut feats = Vec::with_capacity(spec.feature_names.len());
            for name in &spec.feature_names {
                let (shape, data) = outputs[name.as_str()].try_extract_tensor::<f32>()?;
                let dims: Vec<usize> = shape.iter().map(|d| *d as usize).collect();
                feats.push((name.clone(), data.to_vec(), dims));
            }
            Ok((logits, feats))
        })?;

        let mut best = 0usize;
        for (i, v) in logits.iter().enumerate() {
            if !v.is_finite() {
                bail!("router produced a non-finite logit");
            }
            if *v > logits[best] {
                best = i;
            }
        }
        let category = self.sidecar.router.categories[best].clone();
        let pipeline = if self
            .sidecar
            .router
            .birefnet_categories
            .iter()
            .any(|c| c == &category)
        {
            "birefnet"
        } else {
            "matting"
        };
        Ok((
            Route {
                category,
                pipeline: pipeline.to_string(),
            },
            logits,
            features,
        ))
    }

    fn run_birefnet(
        &self,
        chw: &[f32],
        width: usize,
        height: usize,
        dump: Option<&Path>,
    ) -> Result<(Vec<f32>, usize, usize, u128)> {
        let spec = &self.sidecar.birefnet;
        let size = input_spec(spec.inputs.get("rgb"), "rgb")?.size as usize;
        let input = resample::torch_resize_chw_f32(chw, 3, width, height, size, size);
        if let Some(dir) = dump {
            dump_f32(dir, "birefnet_input", &input, &[1, 3, size, size])?;
        }
        let t = Instant::now();
        let (data, dims) = self.with_graph(Graph::Birefnet, |session| {
            let outputs = session.run(ort::inputs![
                "rgb" => tensor(vec![1, 3, size, size], input)?
            ])?;
            let (shape, data) = outputs[spec.output_name.as_str()].try_extract_tensor::<f32>()?;
            let dims: Vec<usize> = shape.iter().map(|d| *d as usize).collect();
            Ok((data.to_vec(), dims))
        })?;
        let (out_h, out_w) = alpha_dims(&dims)?;
        if let Some(dir) = dump {
            dump_f32(dir, "coarse_alpha", &data, &dims)?;
        }
        Ok((data, out_h, out_w, t.elapsed().as_millis()))
    }

    fn run_coarse(
        &self,
        chw: &[f32],
        work_w: usize,
        work_h: usize,
        matting: &[f32],
        features: &[(String, Vec<f32>, Vec<usize>)],
        dump: Option<&Path>,
    ) -> Result<(Vec<f32>, usize, usize, u128)> {
        let spec = &self.sidecar.coarse;
        let depth_spec = input_spec(spec.inputs.get("rgb_depth"), "rgb_depth")?;
        let matting_size =
            input_spec(spec.inputs.get("rgb_matting"), "rgb_matting")?.size as usize;
        let depth = depth_resize(chw, work_w, work_h, depth_spec)?;
        if let Some(dir) = dump {
            dump_f32(
                dir,
                "rgb_depth",
                &depth,
                &[1, 3, depth_spec.size as usize, depth_spec.size as usize],
            )?;
        }

        let t = Instant::now();
        let (data, dims) = self.with_graph(Graph::Coarse, |session| {
            // Named inputs must be built as owned tensors; `inputs!` cannot be
            // expanded dynamically, so use a map of values instead.
            let mut feed: HashMap<&str, Tensor<f32>> = HashMap::new();
            feed.insert(
                "rgb_depth",
                tensor(
                    vec![1, 3, depth_spec.size as usize, depth_spec.size as usize],
                    depth,
                )?,
            );
            feed.insert(
                "rgb_matting",
                tensor(vec![1, 3, matting_size, matting_size], matting.to_vec())?,
            );
            for (name, data, dims) in features {
                feed.insert(name.as_str(), tensor(dims.clone(), data.clone())?);
            }
            let outputs = session.run(feed)?;
            let (shape, data) = outputs[spec.output_name.as_str()].try_extract_tensor::<f32>()?;
            let dims: Vec<usize> = shape.iter().map(|d| *d as usize).collect();
            Ok((data.to_vec(), dims))
        })?;
        let (out_h, out_w) = alpha_dims(&dims)?;
        if let Some(dir) = dump {
            dump_f32(dir, "coarse_alpha", &data, &dims)?;
        }
        Ok((data, out_h, out_w, t.elapsed().as_millis()))
    }
}

fn dump_f32(dir: &Path, name: &str, data: &[f32], shape: &[usize]) -> Result<()> {
    let mut bytes = Vec::with_capacity(data.len() * 4);
    for v in data {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(dir.join(format!("{name}.f32")), bytes)?;
    std::fs::write(
        dir.join(format!("{name}.json")),
        serde_json::json!({ "shape": shape, "len": data.len() }).to_string(),
    )?;
    Ok(())
}

fn dump_u8(dir: &Path, name: &str, data: &[u8], shape: &[usize]) -> Result<()> {
    std::fs::write(dir.join(format!("{name}.u8")), data)?;
    std::fs::write(
        dir.join(format!("{name}.json")),
        serde_json::json!({ "shape": shape, "len": data.len() }).to_string(),
    )?;
    Ok(())
}

fn tensor(shape: Vec<usize>, data: Vec<f32>) -> Result<Tensor<f32>> {
    let expected: usize = shape.iter().product();
    if expected != data.len() {
        bail!(
            "tensor shape {shape:?} needs {expected} elements, got {}",
            data.len()
        );
    }
    Ok(Tensor::from_array((shape, data))?)
}

fn alpha_dims(dims: &[usize]) -> Result<(usize, usize)> {
    match dims {
        [1, 1, h, w] => Ok((*h, *w)),
        [1, h, w] => Ok((*h, *w)),
        [h, w] => Ok((*h, *w)),
        other => bail!("alpha output has unexpected shape {other:?}"),
    }
}

fn input_spec<'a>(spec: Option<&'a InputSpec>, name: &str) -> Result<&'a InputSpec> {
    spec.with_context(|| format!("bundle sidecar has no input spec for `{name}`"))
}

fn depth_resize(chw: &[f32], width: usize, height: usize, spec: &InputSpec) -> Result<Vec<f32>> {
    let size = spec.size as usize;
    match (spec.interpolation.as_str(), spec.antialias) {
        ("bicubic", true) => {
            // Pillow BICUBIC on a float32 plane, channel by channel.
            let mut out = Vec::with_capacity(3 * size * size);
            for c in 0..3 {
                let plane: Vec<f32> = chw[c * width * height..(c + 1) * width * height].to_vec();
                out.extend(resample::pil_resize_plane_f32(
                    &plane, width, height, size, size, Kernel::Bicubic,
                ));
            }
            Ok(out)
        }
        ("bilinear", false) => Ok(resample::torch_resize_chw_f32(
            chw, 3, width, height, size, size,
        )),
        other => bail!("unsupported resize spec for depth input: {other:?}"),
    }
}

fn to_chw(hwc: &[f32], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; 3 * width * height];
    for (i, px) in hwc.chunks_exact(3).enumerate() {
        out[i] = px[0];
        out[width * height + i] = px[1];
        out[2 * width * height + i] = px[2];
    }
    out
}

/// `withoutbg.routed.fit_max_size` — truncating integer maths, on purpose.
pub fn fit_max_size(w: usize, h: usize, max_w: usize, max_h: usize) -> (usize, usize, bool) {
    let ar = w as f64 / h as f64;
    let (mut nw, mut nh) = (w, h);
    let mut resize = false;
    if w > max_w {
        nw = max_w;
        nh = (max_w as f64 / ar) as usize;
        resize = true;
    }
    if nh > max_h {
        nh = max_h;
        nw = (max_h as f64 * ar) as usize;
        resize = true;
    }
    (nw.max(1), nh.max(1), resize)
}

/// Every filename the shipped ONNX Runtime may have on this platform, most
/// specific first.
///
/// Windows bundles a bare `onnxruntime.dll`. The Unix releases ship a versioned
/// library plus unversioned aliases, so accept all of them: whichever name a
/// hand-vendored copy was unpacked under, it is found.
pub fn ort_lib_names() -> Vec<&'static str> {
    if cfg!(windows) {
        vec!["onnxruntime.dll"]
    } else if cfg!(target_os = "macos") {
        vec![
            "libonnxruntime.1.31.0.dylib",
            "libonnxruntime.dylib",
            "libonnxruntime.1.dylib",
        ]
    } else {
        vec![
            "libonnxruntime.so.1.31.0",
            "libonnxruntime.so",
            "libonnxruntime.so.1",
        ]
    }
}

/// Where to load ONNX Runtime from: explicit override, the model bundle
/// directory, or next to the executable. `None` lets `ort` search itself.
pub fn locate_ort_lib(model_dir: &Path) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CUTOUT_ORT_DLL") {
        return Some(PathBuf::from(path));
    }
    let mut roots = vec![model_dir.to_path_buf()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.push(dir.to_path_buf());
        }
    }
    for root in &roots {
        for name in ort_lib_names() {
            let candidate = root.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn verify_sha256(path: &Path, expected: &str) -> Result<()> {
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    let digest = hex(&hasher.finalize());
    if digest != expected {
        bail!(
            "checksum mismatch for {}: expected {expected}, got {digest}",
            path.display()
        );
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}
