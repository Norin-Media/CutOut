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

## Local API and MCP

Open **API/MCP** next to the language flag and choose a workspace folder. For an AI client, select **Copy MCP configuration**, paste it into the client's MCP server settings and reconnect. Clients with a form can use the generated command and arguments directly. The client launches CutOut over standard input/output and can work with the desktop window closed.

The tools are `cutout_remove_background`, `cutout_job_status` and `cutout_cancel_job`. Pass `input` and optionally `output_dir`. Both paths must resolve inside the workspace. Relative paths start at its root. The destination defaults to the input folder and existing files are preserved.
Install the model once through the desktop app. Automation loads the same model and writes a transparent PNG.

For a script, expand **Local HTTP API** in the dialog, start it and copy the address and access key. Each session has its own key and listens on IPv4 loopback. Set `API_URL` and `API_KEY` to those values. For example, in a POSIX shell:

```sh
curl -X POST "$API_URL/v1/cutouts" -H "Authorization: Bearer $API_KEY" \
  -H 'Content-Type: application/json' -d '{"input":"photo.jpg"}'
curl "$API_URL/v1/jobs/$JOB_ID" -H "Authorization: Bearer $API_KEY"
```

Use the returned `id` as `JOB_ID`. A completed job includes the saved path and file size. To cancel a job, send `DELETE /v1/jobs/{id}`. Each server processes one job at a time and retains the latest 64 statuses in memory. A busy HTTP server returns 409. Stop the API in the dialog or close the app to end the session.

For headless HTTP, launch the installed executable with `--api --root FOLDER` and optionally `--port PORT`. Read the first stdout line for the JSON address and token. Keep stdin open for the lifetime of the server. For MCP, use `--mcp --root FOLDER`.

## License

You may use the original CutOut application code under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), at your choice (`MIT OR Apache-2.0`).

The background-removal model, its upstream components and ONNX Runtime retain their respective licenses. Built with DINOv3. [Model attribution and license notices](src-tauri/notices/withoutbg).
