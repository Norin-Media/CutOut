# CutOut

CutOut by [Norin Media](https://norin.media/) removes image backgrounds on your computer. Drop in a photo or a batch, review the cutouts, then export a transparent image, add a background or shadow, or save a layered Photoshop document. Use the flag in the window to switch between English, Svenska and Deutsch.

**[Download CutOut for Windows, macOS or Linux](https://github.com/Norin-Media/CutOut/releases/latest)**

![CutOut in English with the Norin Media About panel open](docs/screenshot.png)

| Platform | Package |
| --- | --- |
| Windows x64 | Setup executable or MSI |
| macOS 14 or later, Apple Silicon | Disk image |
| Linux x86-64 | Debian package, RPM package or AppImage |

## First use and privacy

Choose **Download model** in the app to fetch the background-removal model from Hugging Face (about 1.5 GB). CutOut verifies downloaded files with SHA-256. After setup, image processing works offline. Photos and results stay on the device. Choose **Save file** on a finished image to save it to your computer.

CutOut uses ONNX Runtime and the [withoutBG open model](https://huggingface.co/withoutbg/withoutbg-openweights-onnx). Built with DINOv3. The distribution includes the model attribution and upstream notices.

## Build from source

Install Rust stable, Node.js 22.12 or newer, Python 3.9 or newer and the [Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/). Linux builds also require the libxdo development headers. Run these commands from the project directory.

```sh
npm ci
npm --prefix frontend ci
python tools/prepare_runtime.py
npm run tauri -- build --ci -- --locked
```

The build script verifies the platform's pinned ONNX Runtime package. The GitHub Actions workflow builds installers on each target platform and checks inference with a generated image.
