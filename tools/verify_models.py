"""Prepare public test models and check them against the application's download manifest."""
from pathlib import Path
import hashlib
import re
import subprocess
import sys

def prepare(target):
    manifest = (Path(__file__).resolve().parents[1] / "src-tauri/src/model_fetch.rs").read_text(encoding="utf8")
    revision = re.search(r'pub const REVISION: &str = "([a-f0-9]{40})";', manifest).group(1)
    files = re.findall(r'name: "([^"]+)",\s*size: [\d_]+,\s*sha256: "([0-9a-f]{64})"', manifest)
    if len(files) != 4:
        raise ValueError("Unexpected model manifest")
    target.mkdir(parents=True, exist_ok=True)
    for name, expected in files:
        path = target / name
        url = f"https://huggingface.co/withoutbg/withoutbg-openweights-onnx/resolve/{revision}/{name}"
        subprocess.run(["curl", "--fail", "--location", "--retry", "3", "--silent", "--show-error", url, "-o", str(path)], check=True)
        digest = hashlib.sha256()
        with path.open("rb") as src:
            for chunk in iter(lambda: src.read(1024 * 1024), b""):
                digest.update(chunk)
        if digest.hexdigest() != expected:
            raise ValueError(f"Model checksum mismatch for {name}")

if __name__ == "__main__":
    prepare(Path(sys.argv[1]))
