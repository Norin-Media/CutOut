<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'

const props = defineProps<{ language: 'en' | 'sv' | 'de'; product: 'Shrink' | 'CutOut' }>()
const wording = {
  en: { close: 'Close', intro: 'Choose the folder your AI tool can read from and save to.', folder: 'Choose folder', change: 'Change folder', copy: 'Copy MCP configuration', paste: 'Paste into the MCP server settings of your AI tool, then reconnect.', http: 'Local HTTP API', start: 'Start API', stop: 'Stop API', address: 'Address', token: 'Access key', copied: 'Copied', example: 'Try asking', shrink: 'Compress my video using Balanced.', cutout: 'Remove the background from my photo and save a transparent PNG.', copyValue:'Copy', request:'Copy example request', guide: 'Send the access key as an Authorization: Bearer header.', model: 'Install the model in CutOut before processing your first image.' },
  sv: { close: 'Stäng', intro: 'Välj den mapp som ditt AI-verktyg får läsa från och spara i.', folder: 'Välj mapp', change: 'Byt mapp', copy: 'Kopiera MCP-konfiguration', paste: 'Klistra in i AI-verktygets inställningar för MCP-servrar och anslut igen.', http: 'Lokalt HTTP-API', start: 'Starta API', stop: 'Stoppa API', address: 'Adress', token: 'Åtkomstnyckel', copied: 'Kopierat', example: 'Prova att fråga', shrink: 'Komprimera min video med Balanced.', cutout: 'Ta bort bakgrunden på mitt foto och spara som transparent PNG.', copyValue:'Kopiera', request:'Kopiera exempelanrop', guide: 'Skicka åtkomstnyckeln i HTTP-huvudet Authorization: Bearer.', model: 'Installera modellen i CutOut före den första bilden.' },
  de: { close: 'Schließen', intro: 'Wähle den Ordner, in dem dein KI-Tool Dateien lesen und speichern darf.', folder: 'Ordner wählen', change: 'Ordner wechseln', copy: 'MCP-Konfiguration kopieren', paste: 'In den MCP-Servereinstellungen deines KI-Tools einfügen und erneut verbinden.', http: 'Lokale HTTP-API', start: 'API starten', stop: 'API stoppen', address: 'Adresse', token: 'Zugriffsschlüssel', copied: 'Kopiert', example: 'Beispiel', shrink: 'Komprimiere mein Video mit Balanced.', cutout: 'Entferne den Hintergrund meines Fotos und speichere es als transparentes PNG.', copyValue:'Kopieren', request:'Beispielaufruf kopieren', guide: 'Sende den Schlüssel im HTTP-Header Authorization: Bearer.', model: 'Installiere vor dem ersten Bild das Modell in CutOut.' }
}
const t = computed(() => wording[props.language])
const dialog = ref<HTMLDialogElement>()
const root = ref('')
const config = ref('')
const api = ref<{ url: string; token: string } | null>(null)
const message = ref('')
const fallback = ref('')
const busy = ref(false)
const key = props.product.toLowerCase() + '.automationFolder'
async function act(fn: () => Promise<void>) {
  if (busy.value) return
  busy.value = true; message.value = ''; fallback.value = ''
  try { await fn() } catch (e) { message.value = String(e) } finally { busy.value = false }
}
async function configure(path: string) {
  const data = await invoke('mcp_config', { root: path })
  config.value = JSON.stringify(data, null, 2)
  root.value = path
  try { localStorage.setItem(key, path) } catch {}
}
function show() {
  dialog.value?.showModal()
  void act(async () => {
    api.value = await invoke('api_connection')
    let stored = ''
    try { stored = localStorage.getItem(key) || '' } catch {}
    if (stored) await configure(stored)
  })
}
function choose() {
  void act(async () => {
    const path = await open({ directory: true, multiple: false, title: t.value.folder })
    if (path) await configure(path)
  })
}
async function copy(value: string) {
  message.value = ''; fallback.value = ''
  try { await navigator.clipboard.writeText(value); message.value = t.value.copied }
  catch { fallback.value = value; await nextTick(); dialog.value?.querySelector('textarea')?.select() }
}
const endpoint = computed(() => props.product === 'Shrink' ? '/v1/compressions' : '/v1/cutouts')
function copyRequest() {
  if (!api.value) return
  const url = api.value.url + endpoint.value
  const authorization = 'Bearer ' + api.value.token
  const body = JSON.stringify({ input: props.product === 'Shrink' ? 'video.mp4' : 'photo.jpg' })
  const cmd = navigator.userAgent.includes('Windows')
    ? `Invoke-RestMethod -Method Post -Uri '${url}' -Headers @{Authorization='${authorization}'} -ContentType 'application/json' -Body '${body}'`
    : `curl -X POST '${url}' -H 'Authorization: ${authorization}' -H 'Content-Type: application/json' -d '${body}'`
  void copy(cmd)
}
function toggle() {
  void act(async () => {
    if (api.value) { await invoke('stop_api'); api.value = null }
    else api.value = await invoke('start_api', { root: root.value })
  })
}
</script>
<template>
  <button type="button" class="automation-trigger" aria-haspopup="dialog" @click="show">API/MCP</button>
  <Teleport to="body">
    <dialog ref="dialog" class="automation-dialog" aria-labelledby="automation-heading" @click="($event.target === dialog) && dialog?.close()">
      <div class="automation-content">
        <header><h2 id="automation-heading">API/MCP</h2><button type="button" :aria-label="t.close" @click="dialog?.close()">×</button></header>
        <p>{{ t.intro }}</p>
        <button type="button" @click="choose" :disabled="busy || !!api">{{ root ? t.change : t.folder }}</button>
        <code v-if="root" class="path">{{ root }}</code>
        <button type="button" class="primary" :disabled="busy || !config" @click="copy(config)">{{ t.copy }}</button>
        <p>{{ t.paste }}</p>
        <p v-if="product === 'CutOut'">{{ t.model }}</p>
        <p class="example">{{ t.example }} · “{{ product === 'Shrink' ? t.shrink : t.cutout }}”</p>
        <details><summary>{{ t.http }}</summary>
          <button type="button" :disabled="busy || (!root && !api)" @click="toggle">{{ api ? t.stop : t.start }}</button>
          <template v-if="api">
            <label>{{ t.address }} <input :value="api.url" readonly @focus="($event.target as HTMLInputElement).select()" /><button @click="copy(api.url)">{{ t.copyValue }}</button></label>
            <label>{{ t.token }} <input type="password" :value="api.token" readonly /><button @click="copy(api.token)">{{ t.copyValue }}</button></label>
            <p>{{ t.guide }}</p>
            <code class="path">POST {{ endpoint }}</code>
            <button type="button" @click="copyRequest">{{ t.request }}</button>
          </template>
        </details>
        <p v-if="message" role="status">{{ message }}</p>
        <textarea v-if="fallback" readonly :aria-label="t.copyValue" :value="fallback" @focus="($event.target as HTMLTextAreaElement).select()"></textarea>
      </div>
    </dialog>
  </Teleport>
</template>
<style scoped>
.automation-trigger{font:inherit;font-size:11px;color:#42516c;background:transparent;border:1px solid #cdd6e5;border-radius:4px;padding:3px 7px;cursor:pointer;white-space:nowrap}
.automation-dialog{box-sizing:border-box;width:min(400px,92vw);max-height:90vh;margin:auto;padding:0;border:1px solid #d2dbea;border-radius:10px;background:white;color:#1e293b;box-shadow:0 12px 45px #18273a38;text-align:left;font:13px/1.45 system-ui,sans-serif}
.automation-dialog::backdrop{background:#17203948}
.automation-content{display:grid;gap:9px;padding:19px}
.automation-content header,.automation-content label{display:flex;align-items:center;justify-content:space-between;gap:8px}
.automation-content h2{font-size:16px;font-weight:650;margin:0}
.automation-content p{margin:0}
.automation-content button{justify-self:start;padding:5px 10px;border:1px solid #cbd5e1;border-radius:5px;color:#263657;background:white;cursor:pointer;font:inherit}
.automation-content header button{border:0;font-size:18px;line-height:1}
.automation-content button.primary{background:#263657;color:white}
.automation-content button:disabled{opacity:.5;cursor:default}
.automation-content .path,.automation-content textarea{font:12px/1.4 monospace;overflow-wrap:anywhere}
.automation-content textarea{min-height:4em}
.automation-content .example{color:#52617a}
.automation-content details{border-top:1px solid #e2e8f0;padding-top:8px}
.automation-content summary{cursor:pointer;font-weight:600}
.automation-content details[open]>:not(summary){margin-top:8px}
.automation-content label input{min-width:0;flex:1;border:1px solid #d5dce8;border-radius:4px;padding:3px}
</style>
