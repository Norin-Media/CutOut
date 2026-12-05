// File output — the shell side of "Download" and "Output to folder".
//
// The native dialog chooses a path before the export starts. Folder exports
// go directly to the Rust writer.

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

export function chooseSavePath(suggestedName: string, title: string): Promise<string | null> {
  const extension = suggestedName.split('.').pop() ?? 'png'
  return save({
    title,
    defaultPath: suggestedName,
    filters: [{ name: extension.toUpperCase(), extensions: [extension] }],
  })
}

export async function writeFile(path: string, blob: Blob): Promise<string> {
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
