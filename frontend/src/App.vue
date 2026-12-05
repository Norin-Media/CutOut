<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import LanguagePicker from './LanguagePicker.vue'
import { messages, readLanguage, type Language } from './lib/languages'
import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { getVersion } from '@tauri-apps/api/app'
import { openUrl } from '@tauri-apps/plugin-opener'
import logo from './assets/webbproffs2026.svg'
import {
  cancelModelDownload,
  downloadModel,
  health,
  onModelProgress,
  removeBackground,
  renderImage,
  renderShadow,
  type ModelProgress,
  type RenderOptions,
} from './lib/engine'
import { chooseSavePath, pickFolder, saveInto, writeFile } from './lib/files'
import { alphaToMask, buildPsd, parseHexColour, solidLayer, toImageData, type PsdLayer } from './lib/psd'

type FileStatus = 'pending' | 'processing' | 'done' | 'error'
interface QueueItem {
  id: number
  name: string
  file: File
  status: FileStatus
  /** Transparent PNG straight from the engine, full resolution. */
  cutout?: Blob
  /** Preview with background + shadow applied (longest edge `PREVIEW_EDGE`). */
  resultUrl?: string
  /** Natural size of the cutout, for the custom output size. */
  width?: number
  height?: number
  /** Where the file was written, when it went to the output folder. */
  savedPath?: string
  saving?: boolean
  error?: string
  outputError?: 'saveError' | 'noResult'
}

type BgMode = 'transparent' | 'color'
type ShadowMode = RenderOptions['shadow']
type OutputMode = 'full' | 'custom'

/** Thumbnails are rendered at most this big; exports use the output size. */
const PREVIEW_EDGE = 600

const files = ref<QueueItem[]>([])
const bgMode = ref<BgMode>('transparent')
/**
 * Persisted settings. The webview's localStorage survives restarts, so the
 * colour you picked last time is still there next time — nothing leaves the
 * machine and nothing is written outside the app's own user data folder.
 */
const STORE_KEY = 'cutout.settings'

function loadSettings(): Record<string, unknown> {
  try {
    const settings = JSON.parse(localStorage.getItem(STORE_KEY) ?? '{}')
    return settings && typeof settings === 'object' && !Array.isArray(settings) ? settings : {}
  } catch {
    return {}
  }
}

function saveSetting(key: string, value: unknown) {
  try {
    const current = loadSettings()
    current[key] = value
    localStorage.setItem(STORE_KEY, JSON.stringify(current))
  } catch {
    // Storage unavailable: the app keeps working, it just forgets.
  }
}

const language = ref<Language>(readLanguage(loadSettings().language))
const t = computed(() => messages[language.value])
watch(language, (value) => saveSetting('language', value))
watch(t, (text) => {
  document.documentElement.lang = language.value
  document.title = text.windowTitle
  if (isTauri()) void getCurrentWindow().setTitle(text.windowTitle).catch(console.error)
}, { immediate: true })

function errorDetail(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

const storedColour = loadSettings().bgColor
const bgColor = ref(
  typeof storedColour === 'string' && /^#[0-9a-f]{6}$/i.test(storedColour) ? storedColour : '#ffffff',
)
const shadow = ref<ShadowMode>('off')
const shadowOpacity = ref(70)
const psd = ref(false)
const outputMode = ref<OutputMode>('full')
/**
 * Only one dimension is user-controlled; the other follows the aspect ratio of
 * the cutout. Typing in one field clears the other, so they never disagree.
 */
const customWidth = ref<number | null>(null)
const customHeight = ref<number | null>(null)
/** When set, finished files are written straight into this folder. */
const outputToFolder = ref(loadSettings().outputToFolder === true)
const outputFolder = ref(
  typeof loadSettings().outputFolder === 'string' ? (loadSettings().outputFolder as string) : '',
)
const aboutOpen = ref(false)
const version = ref('')
const engineOnline = ref<boolean | null>(null)
const engineError = ref<string | null>(null)
const modelDir = ref('')
const modelProgress = ref<ModelProgress | null>(null)
const modelError = ref<string | null>(null)
const fileInput = ref<HTMLInputElement>()

let nextId = 1
let previewTimer: ReturnType<typeof setTimeout> | undefined

const total = computed(() => files.value.length)
const done = computed(() => files.value.filter((f) => f.status === 'done').length)
const isProcessing = computed(() => files.value.some((f) => f.status === 'processing'))
const bgLabel = computed(() => (bgMode.value === 'transparent' ? t.value.transparent : t.value.colored))

/** Background + shadow (+ an explicit size) as the Rust renderer wants them. */
function renderOptions(maxSize?: number, size?: { width: number; height: number }): RenderOptions {
  return {
    background: bgMode.value === 'color' ? 'color' : 'transparent',
    color: bgMode.value === 'color' ? bgColor.value : undefined,
    shadow: shadow.value,
    shadowOpacity: shadowOpacity.value / 100,
    maxSize,
    width: size?.width,
    height: size?.height,
  }
}

/** Output size for one item: only the field the user typed in is authoritative. */
function targetSize(item: QueueItem): { width: number; height: number } | undefined {
  if (outputMode.value !== 'custom') return undefined
  const ar = item.width && item.height ? item.width / item.height : 1
  if (customWidth.value) {
    return {
      width: customWidth.value,
      height: Math.max(1, Math.round(customWidth.value / ar)),
    }
  }
  if (customHeight.value) {
    return {
      width: Math.max(1, Math.round(customHeight.value * ar)),
      height: customHeight.value,
    }
  }
  return undefined
}

function onWidthInput(e: Event) {
  const value = Number.parseInt((e.target as HTMLInputElement).value, 10)
  if (Number.isFinite(value) && value > 0) {
    customWidth.value = value
    customHeight.value = null
  } else {
    customWidth.value = null
  }
}

function onHeightInput(e: Event) {
  const value = Number.parseInt((e.target as HTMLInputElement).value, 10)
  if (Number.isFinite(value) && value > 0) {
    customHeight.value = value
    customWidth.value = null
  } else {
    customHeight.value = null
  }
}

function openSite() {
  aboutOpen.value = false
  void openUrl('https://webbproffs.se')
}

function addFiles(list: FileList | File[]) {
  for (const f of Array.from(list)) {
    if (!f.type.startsWith('image/')) continue
    files.value.push({ id: nextId++, name: f.name, file: f, status: 'pending' })
  }
}

function onDrop(e: DragEvent) {
  if (e.dataTransfer?.files) addFiles(e.dataTransfer.files)
}
function onPick(e: Event) {
  const el = e.target as HTMLInputElement
  if (el.files) addFiles(el.files)
  el.value = ''
}
function openPicker() {
  fileInput.value?.click()
}

function clearList() {
  files.value.forEach((f) => f.resultUrl && URL.revokeObjectURL(f.resultUrl))
  files.value = []
}

async function ensureEngine() {
  if (engineOnline.value === true) return
  const h = await health()
  if (h.status !== 'ready') {
    engineOnline.value = false
    engineError.value = h.error
    modelDir.value = h.model_dir
    throw new Error(t.value.needModel)
  }
  engineOnline.value = true
}

async function start() {
  if (files.value.length === 0) return
  try {
    await ensureEngine()
  } catch (e) {
    alert(`${t.value.engineError}\n${errorDetail(e)}`)
    return
  }
  for (const item of files.value.filter((f) => f.status === 'pending')) {
    item.status = 'processing'
    try {
      item.cutout = await removeBackground(item.file)
      // Natural size drives the custom output size and the PSD layers.
      const bitmap = await createImageBitmap(item.cutout)
      item.width = bitmap.width
      item.height = bitmap.height
      bitmap.close()
      await applyPreview(item)
      item.status = 'done'
      if (outputToFolder.value && outputFolder.value) {
        try {
          await writeItem(item)
        } catch (e) {
          item.outputError = 'saveError'
          item.error = errorDetail(e)
        }
      }
    } catch (e) {
      item.status = 'error'
      item.error = errorDetail(e)
    }
  }
}

/** Re-render one item's thumbnail with the current background/shadow. */
async function applyPreview(item: QueueItem) {
  if (!item.cutout) return
  const png = await renderImage(item.cutout, renderOptions(PREVIEW_EDGE))
  if (item.resultUrl) URL.revokeObjectURL(item.resultUrl)
  item.resultUrl = URL.createObjectURL(png)
}

/** Settings changed: refresh every finished thumbnail, debounced. */
function schedulePreviewRefresh() {
  if (previewTimer) clearTimeout(previewTimer)
  previewTimer = setTimeout(async () => {
    for (const item of files.value) {
      if (item.status !== 'done' || !item.cutout) continue
      try {
        await applyPreview(item)
      } catch (e) {
        item.status = 'error'
        item.error = errorDetail(e)
      }
    }
  }, 250)
}

watch([bgMode, bgColor, shadow, shadowOpacity], schedulePreviewRefresh)
watch(bgColor, (value) => saveSetting('bgColor', value))
watch(outputToFolder, (value) => saveSetting('outputToFolder', value))
watch(outputFolder, (value) => saveSetting('outputFolder', value))

/** Folder name for the UI: the last segment, since the full path is long. */
const folderLabel = computed(() => {
  const parts = outputFolder.value.split(/[\\/]/).filter(Boolean)
  return parts.length ? parts[parts.length - 1] : ''
})

async function chooseOutputFolder() {
  const picked = await pickFolder(t.value.chooseFolder, outputFolder.value || undefined)
  if (picked) outputFolder.value = picked
}

/** Render one item at the selected output size and write it where it belongs. */
async function writeItem(item: QueueItem): Promise<string | null> {
  if (!item.cutout || item.saving) return null
  const base = item.name.replace(/\.[^.]+$/, '')
  const layered = psd.value
  const name = `${base}.${layered ? 'psd' : 'png'}`
  const folder = outputToFolder.value ? outputFolder.value : ''
  const options = renderOptions(undefined, layered ? undefined : targetSize(item))
  const labels = t.value
  item.saving = true
  try {
    const path = folder ? null : await chooseSavePath(name, labels.saveAs)
    if (!folder && !path) return null
    const blob = layered
      ? new Blob([await buildPsdFor(item, options, labels) as BlobPart], { type: 'image/vnd.adobe.photoshop' })
      : await renderImage(item.cutout, options)
    const saved = path ? await writeFile(path, blob) : await saveInto(folder, name, blob)
    item.savedPath = saved
    item.outputError = undefined
    return saved
  } finally {
    item.saving = false
  }
}

/**
 * Build a layered PSD: solid background (if any), the shadow as its own layer,
 * and the original photo masked by the cutout alpha so the mask stays editable
 * in Photoshop.
 */
async function buildPsdFor(item: QueueItem, options: RenderOptions, labels: typeof messages.en): Promise<Uint8Array> {
  const cutout = item.cutout!
  const cutoutImage = await toImageData(cutout)
  const { width, height } = cutoutImage
  const layers: PsdLayer[] = []

  if (options.background === 'color' && options.color) {
    layers.push({
      name: labels.background,
      imageData: solidLayer(width, height, parseHexColour(options.color)),
    })
  }

  if (options.shadow !== 'off') {
    const shadowPng = await renderShadow(cutout, options.shadow, options.shadowOpacity)
    if (shadowPng) {
      layers.push({ name: labels.shadow, imageData: await toImageData(shadowPng) })
    }
  }

  // The subject layer carries the *original* pixels: painting on the mask then
  // reveals the real photo instead of black.
  let subject = cutoutImage
  try {
    const original = await toImageData(item.file)
    if (original.width === width && original.height === height) subject = original
  } catch {
    // fall back to the cutout pixels
  }
  layers.push({ name: labels.subject, imageData: subject, mask: alphaToMask(cutoutImage) })

  const composite = await toImageData(await renderImage(cutout, options))
  return buildPsd({ width, height, composite, layers })
}

/**
 * Render at the selected output size and hand the file to the browser.
 * Rendering here (instead of reusing the thumbnail) is what makes late
 * background/shadow changes show up in the exported file.
 */
async function download(item: QueueItem) {
  if (!item.cutout) {
    item.outputError = 'noResult'
    return
  }
  try {
    // writeItem asks where to save when no output folder is selected.
    await writeItem(item)
  } catch (e) {
    alert(`${t.value.saveError}\n${errorDetail(e)}`)
  }
}

onMounted(async () => {
  void getVersion().then((v) => (version.value = v)).catch(() => {})
  await onModelProgress(handleModelProgress)
  try {
    const h = await health()
    engineOnline.value = h.status === 'ready'
    if (!engineOnline.value) {
      modelDir.value = h.model_dir
      engineError.value = h.error
    }
  } catch (e) {
    engineOnline.value = false
    engineError.value = errorDetail(e)
  }
})

/** First-run download: the only network code path in the app, and opt-in. */
function handleModelProgress(progress: ModelProgress) {
  modelProgress.value = progress
  if (progress.state === 'complete') {
    modelError.value = null
    void refreshEngineStatus()
  } else if (progress.state === 'error') {
    modelError.value = progress.error ?? ''
  }
}

async function refreshEngineStatus() {
  const h = await health()
  engineOnline.value = h.status === 'ready'
  if (engineOnline.value) {
    modelProgress.value = null
    engineError.value = null
  } else {
    engineError.value = h.error
  }
}

async function startModelDownload() {
  modelError.value = null
  try {
    modelDir.value = await downloadModel()
  } catch (e) {
    modelError.value = errorDetail(e)
  }
}

async function stopModelDownload() {
  await cancelModelDownload()
}

const modelPercent = computed(() => {
  const p = modelProgress.value
  if (!p || p.doneTotal === 0) return 0
  return Math.min(100, Math.round((p.doneBytes / p.doneTotal) * 100))
})

const modelActive = computed(() => {
  const state = modelProgress.value?.state
  return state === 'downloading' || state === 'verifying'
})
</script>

<template>
  <div class="flex h-screen flex-col">
    <!-- First-run model download: explicit, the only network request in the app -->
    <div
      v-if="engineOnline === false"
      data-testid="model-banner"
      class="border-b border-amber-200 bg-amber-50 px-4 py-2 text-sm text-amber-900"
    >
      <div class="flex items-center gap-3">
        <span class="font-medium">{{ t.modelBundleMissing }}</span>
        <template v-if="!modelActive">
          <span class="text-amber-800">
            {{ t.modelIntro }}
          </span>
          <button
            class="ml-auto rounded bg-amber-600 px-3 py-1 text-white hover:bg-amber-700"
            @click="startModelDownload"
          >
            {{ t.downloadModel }}
          </button>
        </template>
        <template v-else>
          <span class="ml-auto w-40 truncate text-xs text-amber-700" :title="modelProgress?.file">
            {{ modelProgress?.state === 'verifying' ? t.verifying : modelProgress?.file }}
          </span>
          <span class="tabular-nums" data-testid="model-percent">{{ modelPercent }}%</span>
          <button class="rounded border border-amber-400 px-2 py-0.5 text-xs" @click="stopModelDownload">
            {{ t.cancel }}
          </button>
        </template>
      </div>
      <div v-if="modelActive" class="mt-2 h-1.5 w-full overflow-hidden rounded bg-amber-200">
        <div class="h-full bg-amber-600 transition-all" :style="{ width: modelPercent + '%' }"></div>
      </div>
      <p v-if="modelError !== null" class="mt-1 text-xs text-red-700" :title="modelError">{{ t.downloadError }}<span v-if="modelError"> · {{ modelError }}</span></p>
      <p
        v-else-if="!modelActive"
        class="mt-1 truncate text-xs text-amber-700"
        :title="engineError ?? ''"
      >
        {{ t.target }}: {{ modelDir }}
      </p>
    </div>

    <!-- Drop zone / file list -->
    <main class="flex-1 overflow-auto p-4">
      <div
        class="flex h-full min-h-40 flex-col rounded-lg border-2 border-dashed border-slate-300 bg-white"
        @dragover.prevent
        @drop.prevent="onDrop"
        @click="files.length === 0 && openPicker()"
      >
        <div v-if="files.length === 0" class="flex flex-1 cursor-pointer flex-col items-center justify-center gap-2 text-slate-400">
          <svg width="40" height="40" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
            <path d="M12 19V5m0 0l-6 6m6-6l6 6" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
          <p class="text-sm">{{ t.drop }}</p>
        </div>

        <table v-else class="w-full border-collapse text-sm">
          <thead>
            <tr class="border-b border-slate-200 text-left text-xs uppercase tracking-wide text-slate-400">
              <th class="px-4 py-2 font-medium">{{ t.file }}</th>
              <th class="px-4 py-2 font-medium">{{ t.output }}</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="item in files"
              :key="item.id"
              class="border-b border-slate-100"
              :class="{ 'bg-slate-50': item.id % 2 === 0 }"
            >
              <td class="px-4 py-2 font-medium">{{ item.name }}</td>
              <td class="px-4 py-2">
                <span v-if="item.status === 'pending'" class="text-slate-300">–</span>
                <span v-else-if="item.status === 'processing'" class="text-slate-500">{{ t.processing }}</span>
                <span v-else-if="item.status === 'error'" class="text-red-500" :title="item.error">{{ t.failed }}</span>
                <div v-else class="flex items-center gap-3">
                  <img :src="item.resultUrl" class="checkerboard h-10 w-10 rounded object-contain" alt="" />
                  <button
                    class="rounded border border-slate-300 bg-white px-3 py-1 text-xs text-slate-600 hover:bg-slate-50"
                    data-testid="download-button"
                    :disabled="item.saving"
                    :aria-busy="!!item.saving"
                    @click.stop="download(item)"
                  >
                    {{ item.saving ? t.saving : t.download }}
                  </button>
                  <span
                    v-if="item.savedPath"
                    class="max-w-40 truncate text-xs text-slate-400"
                    :title="item.savedPath"
                  >
                    {{ t.saved }}
                  </span>
                  <span v-else-if="item.outputError" class="text-xs text-red-500" :title="item.error">
                    {{ t[item.outputError] }}
                  </span>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
        <input ref="fileInput" type="file" multiple accept="image/*" class="hidden" @change="onPick" />
      </div>
    </main>

    <!-- Background, shadow, opacity and export format: one row -->
    <!-- One control row: every option, the actions, and info pinned right -->
    <section
      class="flex flex-wrap items-center gap-x-2.5 gap-y-2 whitespace-nowrap border-t border-slate-200 bg-white px-3 py-2 text-xs"
      data-testid="control-row"
    >
      <div class="flex shrink-0 items-center gap-1.5">
        <button
          class="flex items-center gap-1.5 rounded-md border px-2.5 py-1.5 transition"
          :class="bgMode === 'transparent' ? 'border-slate-900 bg-slate-900 text-white' : 'border-slate-200 text-slate-700 hover:border-slate-400'"
          @click="bgMode = 'transparent'"
        >
          <span class="checkerboard h-3.5 w-3.5 rounded-sm border border-slate-300"></span>
          {{ t.transparent }}
        </button>
        <button
          class="flex items-center gap-1.5 rounded-md border px-2.5 py-1.5 transition"
          :class="bgMode === 'color' ? 'border-slate-900 bg-slate-900 text-white' : 'border-slate-200 text-slate-700 hover:border-slate-400'"
          @click="bgMode = 'color'"
        >
          <span class="h-3.5 w-3.5 rounded-full border border-slate-300 bg-[conic-gradient(red,yellow,lime,cyan,blue,magenta,red)]"></span>
          {{ t.colored }}
        </button>
        <input
          v-if="bgMode === 'color'"
          v-model="bgColor"
          type="color"
          class="h-7 w-9 cursor-pointer rounded border border-slate-300"
          :title="t.colorPicker"
          data-testid="colour-input"
        />
      </div>

      <div class="flex shrink-0 items-center gap-1.5" data-testid="colour-row">
        <label class="text-slate-600">{{ t.shadow }}</label>
        <select v-model="shadow" :aria-label="t.shadow" class="rounded border border-slate-300 px-1.5 py-1">
          <option value="off">{{ t.off }}</option>
          <option value="drop">{{ t.dropShadow }}</option>
          <option value="3d">{{ t.depth }}</option>
          <option value="car">{{ t.under }}</option>
        </select>
      </div>

      <div class="flex shrink-0 items-center gap-1.5">
        <label class="text-slate-600">{{ t.opacity }}</label>
        <input
          v-model.number="shadowOpacity"
          type="range"
          min="0"
          max="100"
          class="w-16"
          :disabled="shadow === 'off'"
        />
        <span class="w-8 tabular-nums text-slate-400" :class="{ 'opacity-30': shadow === 'off' }">
          {{ shadowOpacity }}%
        </span>
      </div>

      <label
        class="flex shrink-0 items-center gap-1.5 text-slate-600"
        :title="t.psdHint"
      >
        <input v-model="psd" type="checkbox" class="h-3.5 w-3.5" />
        Photoshop (PSD)
      </label>

      <div class="flex shrink-0 items-center gap-1.5">
        <label class="text-slate-600">{{ t.output }}</label>
        <select v-model="outputMode" data-testid="output-size" :aria-label="t.output" class="rounded border border-slate-300 px-1.5 py-1">
          <option value="full">{{ t.full }}</option>
          <option value="custom">{{ t.custom }}</option>
        </select>
      </div>

      <!-- Only one field governs; the other follows the image's aspect ratio. -->
      <div v-if="outputMode === 'custom'" class="flex shrink-0 items-center gap-1" data-testid="custom-size">
        <label class="text-slate-600">{{ t.widthShort }}</label>
        <input
          type="number"
          min="1"
          :value="customWidth ?? ''"
          placeholder="auto"
          class="w-12 rounded border border-slate-300 px-1.5 py-1 tabular-nums"
          :class="{ 'text-slate-400': customWidth === null }"
          :aria-label="t.width"
          data-testid="custom-width"
          @input="onWidthInput"
        />
        <label class="ml-1 text-slate-600">{{ t.heightShort }}</label>
        <input
          type="number"
          min="1"
          :value="customHeight ?? ''"
          placeholder="auto"
          class="w-12 rounded border border-slate-300 px-1.5 py-1 tabular-nums"
          :class="{ 'text-slate-400': customHeight === null }"
          :aria-label="t.height"
          data-testid="custom-height"
          @input="onHeightInput"
        />
      </div>

      <label
        class="flex shrink-0 items-center gap-1.5 text-slate-600"
        :title="t.folderHint"
      >
        <input v-model="outputToFolder" type="checkbox" class="h-3.5 w-3.5" data-testid="output-folder-toggle" />
        {{ t.folder }}
      </label>

      <div v-if="outputToFolder" class="flex min-w-0 items-center" data-testid="output-folder-row">
        <button
          class="flex max-w-28 shrink-0 items-center gap-1 rounded border border-slate-300 bg-white px-2 py-1 text-slate-600 hover:bg-slate-50"
          :title="outputFolder ? `${outputFolder} · ${t.changeFolder}` : t.chooseFolder"
          data-testid="output-folder-browse"
          @click="chooseOutputFolder"
        >
          <span aria-hidden="true">&#128193;</span>
          <span v-if="outputFolder" class="truncate" data-testid="output-folder-label">{{ folderLabel }}</span>
          <span v-else>{{ t.browse }}</span>
        </button>
      </div>

      <div class="ml-auto flex shrink-0 items-center gap-2">
        <button
          class="rounded border border-slate-300 px-2.5 py-1.5 text-slate-600 hover:bg-slate-50"
          @click="clearList"
        >
          {{ t.clear }}
        </button>
        <button
          class="rounded bg-blue-600 px-3.5 py-1.5 font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          :disabled="files.length === 0 || isProcessing"
          @click="start"
        >
          {{ t.start }}
        </button>

        <div class="relative">
          <button
            class="flex h-7 w-7 items-center justify-center rounded-full text-slate-400 transition hover:bg-slate-100 hover:text-slate-600"
            :title="t.about"
            data-testid="about-button"
            @click="aboutOpen = !aboutOpen"
          >
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7">
              <circle cx="12" cy="12" r="9" />
              <path d="M12 11.2v5" stroke-linecap="round" />
              <circle cx="12" cy="7.7" r="1" fill="currentColor" stroke="none" />
            </svg>
          </button>

          <div v-if="aboutOpen" class="fixed inset-0 z-10" @click="aboutOpen = false"></div>
          <div
            v-if="aboutOpen"
            data-testid="about-panel"
            class="absolute bottom-full right-0 z-20 mb-2 w-72 whitespace-normal rounded-lg border border-slate-200 bg-white p-4 text-sm shadow-xl"
          >
            <img :src="logo" alt="Webbproffs" class="h-7 w-auto" />
            <p class="mt-3 font-semibold text-slate-800">
              CutOut
              <span v-if="version" class="ml-1 font-normal text-slate-400">v{{ version }}</span>
            </p>
            <p class="mt-1 text-xs leading-relaxed text-slate-500">
              {{ t.description }}
            </p>
            <button
              class="mt-3 text-xs font-medium text-sky-600 hover:underline"
              data-testid="about-link"
              @click="openSite"
            >
              webbproffs.se
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- Status bar -->
    <footer class="flex items-center justify-between border-t border-slate-200 bg-white px-4 py-1.5 text-xs text-slate-500">
      <span>{{ done }}/{{ total }} {{ total === 1 ? t.oneFile : t.files }} · {{ bgLabel }} · {{ t.format }}: {{ psd ? 'psd' : 'png' }}</span>
      <div class="flex items-center gap-3">
        <LanguagePicker v-model="language" />
        <span class="flex items-center gap-2" data-testid="model-status">
          <span
            class="inline-block h-2 w-2 rounded-full"
            :class="engineOnline === true ? 'bg-green-500' : engineOnline === false ? 'bg-red-500' : 'bg-slate-300'"
          ></span>
          <span :class="engineOnline === false ? 'text-red-600' : ''">
            {{ engineOnline === true ? t.modelReady : engineOnline === false ? t.modelMissing : t.checking }}
          </span>
        </span>
      </div>
    </footer>
  </div>
</template>
