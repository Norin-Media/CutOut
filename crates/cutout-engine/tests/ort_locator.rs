//! Platform coverage for the dynamically loaded ONNX Runtime.
//!
//! `ort` is built with `load-dynamic`, so the filename we hand to
//! `ort::init_from` has to match what the OS actually ships:
//! `onnxruntime.dll` on Windows, `libonnxruntime*.dylib` on macOS and
//! `libonnxruntime.so*` on Linux. A regression here surfaces as "ONNX Runtime
//! not found" on the platform we do not build on daily — exactly the failure
//! mode this port must not have.

use std::path::PathBuf;

use cutout_engine::pipeline::{locate_ort_lib, ort_lib_names};

/// Primary name first: that is what the vendoring script drops in `resources/`.
#[test]
fn lib_names_match_the_platform() {
    let names = ort_lib_names();
    let first = *names.first().expect("at least one candidate name");

    if cfg!(windows) {
        assert_eq!(first, "onnxruntime.dll");
    } else if cfg!(target_os = "macos") {
        assert_eq!(first, "libonnxruntime.1.31.0.dylib");
        assert!(names.contains(&"libonnxruntime.dylib"));
    } else {
        assert_eq!(first, "libonnxruntime.so.1.31.0");
        assert!(names.contains(&"libonnxruntime.so"));
    }

    // Every alias has to be accepted, because the tarballs ship symlinks and a
    // hand copy may keep any of them.
    assert!(names.iter().all(|n| !n.is_empty()));
}

#[test]
fn locator_finds_the_library_under_its_versioned_name() {
    let dir = std::env::temp_dir().join(format!(
        "cutout-ort-locator-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");

    // Only the *last* alias exists, so the locator has to walk the list rather
    // than guessing the primary name.
    let alias = ort_lib_names().last().copied().expect("alias");
    let lib = dir.join(alias);
    std::fs::write(&lib, b"not really a shared library").expect("write placeholder");

    let found = locate_ort_lib(&dir).expect("locator must find the alias");
    assert_eq!(canonical(&found), canonical(&lib));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn locator_returns_none_for_an_empty_directory() {
    let dir = std::env::temp_dir().join(format!(
        "cutout-ort-empty-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    // `CUTOUT_ORT_DLL` is an explicit override, so only assert when it is unset.
    if std::env::var_os("CUTOUT_ORT_DLL").is_none() {
        assert!(locate_ort_lib(&dir).is_none());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compare without requiring the file to exist under both spellings.
fn canonical(path: &PathBuf) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.clone())
}
