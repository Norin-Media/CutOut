// File output — the shell side of "Download" and "Output to folder".
//
// A plain `<a download>` click is not a reliable way to write a file from a Tauri
// webview, and it never lets the user choose where the file goes. Both paths
// therefore go through the native Save dialog (dialog plugin) and a Rust write
// command, which also means the filename is picked before anything is encoded.

import { invoke } from '@tauri-apps/api/core'
import { open, save } from '@tauri-apps/plugin-dialog'

function blobToBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const result = String(reader.result ?? '')
      const comma = result.indexOf(',')
      if (comma < 0) reject(new Error('failed to encode file'))
      else resolve(result.slice(comma + 1))
    }
    reader.onerror = () => reject(new Error('failed to read file'))
    reader.readAsDataURL(blob)
  })
}

/** Ask where to save, then write. Returns the chosen path, or null if cancelled. */
export async function saveAs(blob: Blob, suggestedName: string, title: string): Promise<string | null> {
  const extension = suggestedName.split('.').pop() ?? 'png'
  const path = await save({
    title,
    defaultPath: suggestedName,
    filters: [{ name: extension.toUpperCase(), extensions: [extension] }],
  })
  if (!path) return null
  return invoke<string>('save_file', {
    path,
    dataBase64: await blobToBase64(blob),
  })
}

/** Write into a folder without overwriting an existing file. */
export async function saveInto(folder: string, name: string, blob: Blob): Promise<string> {
  return invoke<string>('save_into_folder', {
    folder,
    name,
    dataBase64: await blobToBase64(blob),
  })
}

/** Native folder picker; null when the user cancels. */
export async function pickFolder(title: string, defaultPath?: string): Promise<string | null> {
  const result = await open({ directory: true, multiple: false, defaultPath, title })
  return typeof result === 'string' ? result : null
}
