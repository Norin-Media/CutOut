// Tauri IPC client for the local image processing engine.

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

export interface Health {
  status: string
  model_loaded: boolean
  model_dir: string
  /** Directories probed for the model bundle, in order. */
  searched: string[]
  ort_runtime: string | null
  categories: string[]
  error: string | null
  /** True while the first-run model download is running. */
  downloading: boolean
}

/** Mirrors `model_fetch::Progress` (camelCase over the wire). */
export interface ModelProgress {
  state: 'downloading' | 'verifying' | 'complete' | 'cancelled' | 'error'
  file: string
  index: number
  count: number
  received: number
  total: number
  doneBytes: number
  doneTotal: number
  error?: string | null
}

/** Mirrors `cutout_engine::post::RenderOptions` (camelCase over the wire). */
export interface RenderOptions {
  background: 'transparent' | 'color'
  color?: string
  shadow: 'off' | 'car' | '3d' | 'drop'
  shadowOpacity: number
  /** Longest output edge; omit for the source resolution. */
  maxSize?: number
  /** Exact output size (UI "Custom"); takes precedence over `maxSize`. */
  width?: number
  height?: number
}

export async function health(): Promise<Health> {
  return invoke<Health>('health')
}

export async function warmup(): Promise<Health> {
  return invoke<Health>('warmup')
}

/**
 * Download the model bundle (~1.4 GiB) into the folder `health` reported.
 * Returns as soon as the task starts; per-file progress arrives through
 * `onModelProgress`. Only ever called from an explicit user action: the rest of
 * the app makes no network requests at all.
 */
export async function downloadModel(): Promise<string> {
  return invoke<string>('download_model')
}

export async function cancelModelDownload(): Promise<void> {
  return invoke('cancel_model_download')
}

export function onModelProgress(handler: (progress: ModelProgress) => void): Promise<UnlistenFn> {
  return listen<ModelProgress>('model-download', (event) => handler(event.payload))
}

export async function removeBackground(file: File): Promise<Blob> {
  const buffer = await file.arrayBuffer()
  const png = await invoke<ArrayBuffer>('remove_background', new Uint8Array(buffer))
  return new Blob([png], { type: 'image/png' })
}

/**
 * Compose a transparent cutout onto the selected background/shadow preset.
 *
 * The cutout goes over the wire as base64: Tauri's raw-body channel carries
 * only bytes, and the options object has to travel with them. Callers downsample
 * before asking for a thumbnail, so the payload stays small.
 */
export async function renderImage(cutout: Blob, options: RenderOptions): Promise<Blob> {
  const pngBase64 = await blobToBase64(cutout)
  const png = await invoke<ArrayBuffer>('render_image', { pngBase64, options })
  return new Blob([png], { type: 'image/png' })
}

/**
 * Shadow-only layer for the PSD export: black pixels whose alpha is the cast
 * shadow at source resolution. `null` when the mode is `off`.
 */
export async function renderShadow(
  cutout: Blob,
  shadow: RenderOptions['shadow'],
  shadowOpacity: number,
): Promise<Blob | null> {
  const pngBase64 = await blobToBase64(cutout)
  const png = await invoke<ArrayBuffer>('render_shadow', {
    pngBase64,
    shadow,
    shadowOpacity,
  })
  return png.byteLength === 0 ? null : new Blob([png], { type: 'image/png' })
}

function blobToBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const result = String(reader.result ?? '')
      const comma = result.indexOf(',')
      if (comma < 0) {
        reject(new Error('failed to encode image'))
        return
      }
      resolve(result.slice(comma + 1))
    }
    reader.onerror = () => reject(new Error('failed to read image'))
    reader.readAsDataURL(blob)
  })
}
