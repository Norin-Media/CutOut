"""Fetch the checksum-pinned ONNX Runtime used by the desktop app."""
import hashlib
import os
from pathlib import Path
import platform
import shutil
from tempfile import TemporaryDirectory
from urllib.request import urlopen
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
VERSION = "1.31.0"
# PyPI wheels include the native runtime and its notices.
PACKAGES = {
    ("Windows", "amd64"): (
        "win_amd64", "be/ed/b12cea136ccd7b03d924f46b8393faf7ceac21115c0c50e729faa248cf23",
        "09d56445c1753e66e0912de69d3f0184016ad9a191dcd6925bf5dd570d2bfbe5",
        {"onnxruntime.dll": "onnxruntime.dll", "onnxruntime_providers_shared.dll": "onnxruntime_providers_shared.dll"}),
    ("Darwin", "arm64"): (
        "macosx_14_0_arm64", "b3/bd/2ac094311163b803e3626c3937461d6900934bd56cca7601f6150ff860c3",
        "aaab9b3af536b06ca27ab5e35e3d429c97457ce76cf298af103f687e8b9975c0",
        {"libonnxruntime.1.31.0.dylib": "libonnxruntime.dylib"}),
    ("Linux", "x86_64"): (
        "manylinux_2_28_x86_64", "6c/44/1e9e762b95b7da0a8424913a1ed7c38cdaf88624a3c41ddba24ebac88bc9",
        "5e129d6c56abd53e659cb70f00a108d6824086470ff99c2e47a82e5786563db3",
        {"libonnxruntime.so.1.31.0": "libonnxruntime.so.1.31.0"}),
}

def prepare():
    tag, prefix, expected, libraries = PACKAGES[(platform.system(), platform.machine().lower())]
    wheel = f"onnxruntime-{VERSION}-cp312-cp312-{tag}.whl"
    url = f"https://files.pythonhosted.org/packages/{prefix}/{wheel}"
    resources = ROOT / "src-tauri/resources"
    notices = ROOT / "src-tauri/notices/onnxruntime"
    resources.mkdir(exist_ok=True)
    notices.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory() as temp:
        archive = Path(temp) / wheel
        digest = hashlib.sha256()
        with urlopen(url, timeout=120) as source, archive.open("wb") as out:
            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                out.write(chunk)
                digest.update(chunk)
        if digest.hexdigest() != expected:
            raise ValueError("ONNX Runtime checksum mismatch")
        with ZipFile(archive) as bundle:
            files = {f"onnxruntime/capi/{name}": resources / dest for name, dest in libraries.items()}
            for name in ("LICENSE", "ThirdPartyNotices.txt"):
                files[f"onnxruntime/{name}"] = notices / name
            for inner, dest in files.items():
                with bundle.open(inner) as src, dest.open("wb") as out:
                    shutil.copyfileobj(src, out)
                os.chmod(dest, 0o644)

if __name__ == "__main__":
    prepare()
