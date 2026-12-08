#!/usr/bin/env bash
# Run from the project root with the model bundle available.
set -euo pipefail
[[ $# -eq 1 && -f "$1" ]] || { echo "usage: bash tools/verify-macos.sh path/to/cutout.dmg" >&2; exit 2; }

work="$(mktemp -d)"
# macOS exposes TMPDIR through /var -> /private/var. Tauri rejects executable
# paths with a symlink when resolving bundled resources. Use the physical mount.
work="$(cd "$work" && pwd -P)"
volume="$work/volume"
mkdir "$volume"
hdiutil attach -readonly -nobrowse -mountpoint "$volume" "$1"
pid=""
cleanup() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  hdiutil detach "$volume"
  if [[ -d "$volume" ]]; then rmdir "$volume"; fi
  rm -f "$work/startup.log"
  rmdir "$work"
}
trap cleanup EXIT

app="$volume/cutout.app"
binary="$app/Contents/MacOS/cutout"
runtime="$app/Contents/Resources/resources/libonnxruntime.dylib"
codesign --verify --deep --strict --verbose=2 "$app"
lipo "$binary" -verify_arch arm64
lipo "$runtime" -verify_arch arm64

unset CUTOUT_ORT_DLL
"$binary" > "$work/startup.log" 2>&1 &
pid=$!
for ((i=0; i<30; i++)); do
  if grep -Fq 'cutout: model dir ' "$work/startup.log"; then break; fi
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 1
done
cat "$work/startup.log"
grep -Fq 'cutout.app/Contents/Resources/resources/libonnxruntime.dylib' "$work/startup.log"
kill -0 "$pid"
swift - "$pid" <<'SWIFT'
import CoreGraphics
import Foundation

let pid = Int(CommandLine.arguments[1])!
for _ in 0..<30 {
    let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]] ?? []
    if windows.contains(where: {
        ($0[kCGWindowOwnerPID as String] as? Int) == pid && ($0[kCGWindowLayer as String] as? Int) == 0
    }) {
        print("CutOut opened a visible window")
        exit(0)
    }
    Thread.sleep(forTimeInterval: 1)
}
fatalError("CutOut did not open a visible window")
SWIFT

# Release the webview before loading the ONNX graphs in the test process.
kill "$pid"
wait "$pid" || true
pid=''
export CUTOUT_ORT_THREADS=1
python3 tools/check_automation.py "$binary"

cargo test --locked --release -p cutout-engine --lib --test ort_locator
CUTOUT_ORT_DLL="$runtime" cargo test --locked --release -p cutout-engine --test inference -- --nocapture
