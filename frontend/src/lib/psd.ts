// Export editable subject, shadow and background layers with ag-psd.
//   Background  solid fill, only when a colour background is selected
//   Shadow      black layer whose alpha is the cast shadow (own layer, so it
//               can be moved/blurred/removed in Photoshop)
//   Subject     the *original* photo pixels with the cutout alpha as a layer
//               mask — "fully editable mask": paint it to bring the background
//               back instead of losing those pixels at export time

import { writePsd } from 'ag-psd'

export interface PsdLayer {
  name: string
  imageData: ImageData
  /** 8-bit grayscale mask, `width * height` bytes, 255 = visible. */
  mask?: Uint8Array
}

export interface PsdDocument {
  width: number
  height: number
  /** Flattened result, what the file previews as. */
  composite: ImageData
  /** Bottom -> top. */
  layers: PsdLayer[]
}

export function buildPsd(doc: PsdDocument): Uint8Array {
  const children = doc.layers.map((layer) => {
    const entry: Record<string, unknown> = {
      name: layer.name,
      imageData: {
        width: layer.imageData.width,
        height: layer.imageData.height,
        data: layer.imageData.data,
      },
    }
    if (layer.mask) {
      entry.mask = {
        top: 0,
        left: 0,
        bottom: doc.height,
        right: doc.width,
        // ag-psd writes channel 0 of the mask image data, so a greyscale mask
        // is handed over as RGBA with the same value in every channel.
        imageData: {
          width: doc.width,
          height: doc.height,
          data: expandMask(layer.mask),
        },
      }
    }
    return entry
  })

  const buffer = writePsd({
    width: doc.width,
    height: doc.height,
    imageData: {
      width: doc.composite.width,
      height: doc.composite.height,
      data: doc.composite.data,
    },
    children: children as never,
  })
  return new Uint8Array(buffer)
}

function expandMask(mask: Uint8Array): Uint8ClampedArray {
  const rgba = new Uint8ClampedArray(mask.length * 4)
  for (let i = 0; i < mask.length; i++) {
    const value = mask[i]
    rgba[i * 4] = value
    rgba[i * 4 + 1] = value
    rgba[i * 4 + 2] = value
    rgba[i * 4 + 3] = 255
  }
  return rgba
}

/** Decode an encoded image into native-size RGBA pixels. */
export async function toImageData(blob: Blob): Promise<ImageData> {
  const bitmap = await createImageBitmap(blob)
  const canvas = document.createElement('canvas')
  canvas.width = bitmap.width
  canvas.height = bitmap.height
  const ctx = canvas.getContext('2d', { willReadFrequently: true })
  if (!ctx) throw new Error('canvas 2d context unavailable')
  ctx.drawImage(bitmap, 0, 0)
  const data = ctx.getImageData(0, 0, bitmap.width, bitmap.height)
  bitmap.close()
  return data
}

/** Alpha channel of an RGBA ImageData as an 8-bit grayscale mask. */
export function alphaToMask(image: ImageData): Uint8Array {
  const mask = new Uint8Array(image.width * image.height)
  for (let i = 0; i < mask.length; i++) mask[i] = image.data[i * 4 + 3]
  return mask
}

/** Uniform RGBA layer, used for the solid background. */
export function solidLayer(width: number, height: number, rgb: [number, number, number]): ImageData {
  const data = new Uint8ClampedArray(width * height * 4)
  for (let i = 0; i < width * height; i++) {
    data[i * 4] = rgb[0]
    data[i * 4 + 1] = rgb[1]
    data[i * 4 + 2] = rgb[2]
    data[i * 4 + 3] = 255
  }
  return new ImageData(data, width, height)
}

/** `#rgb` / `#rrggbb` -> RGB. Falls back to white like the renderer does. */
export function parseHexColour(hex: string | undefined): [number, number, number] {
  const raw = (hex ?? '').trim().replace(/^#/, '')
  if (raw.length === 3) {
    const [r, g, b] = [...raw].map((c) => parseInt(c + c, 16))
    if ([r, g, b].every((v) => !Number.isNaN(v))) return [r, g, b]
  }
  if (raw.length === 6) {
    const r = parseInt(raw.slice(0, 2), 16)
    const g = parseInt(raw.slice(2, 4), 16)
    const b = parseInt(raw.slice(4, 6), 16)
    if (![r, g, b].some((v) => Number.isNaN(v))) return [r, g, b]
  }
  return [255, 255, 255]
}
