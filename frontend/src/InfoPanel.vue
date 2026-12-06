<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import logo from './assets/norin-media.svg'

defineProps<{ product: 'CutOut' | 'Shrink'; version: string; label: string; description: string }>()
const emit = defineEmits<{ visit: [url: string] }>()
const sites = [
  { name: 'Norin Media', url: 'https://norin.media/' },
  { name: 'JPRO Studio', url: 'https://jpro.studio/' },
  { name: 'Webbproffs.se', url: 'https://webbproffs.se/' },
]
const panel = ref<HTMLDetailsElement>()

function visit(event: MouseEvent) {
  emit('visit', (event.currentTarget as HTMLAnchorElement).href)
}
function closeOutside(event: PointerEvent) {
  if (panel.value?.open && event.target instanceof Node && !panel.value.contains(event.target)) {
    panel.value.open = false
  }
}
function onEscape(event: KeyboardEvent) {
  if (event.key === 'Escape' && panel.value?.open) {
    panel.value.open = false
    panel.value.querySelector('summary')?.focus()
  }
}
onMounted(() => {
  document.addEventListener('pointerdown', closeOutside)
  document.addEventListener('keydown', onEscape)
})
onUnmounted(() => {
  document.removeEventListener('pointerdown', closeOutside)
  document.removeEventListener('keydown', onEscape)
})
</script>

<template>
  <details ref="panel" class="about">
    <summary :aria-label="label" :title="label" data-testid="about-button">
      <svg aria-hidden="true" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7">
        <circle cx="12" cy="12" r="9" /><path d="M12 11.2v5" stroke-linecap="round" />
        <circle cx="12" cy="7.7" r="1" fill="currentColor" stroke="none" />
      </svg>
    </summary>
    <section :aria-label="label" data-testid="about-panel">
      <header>
        <a href="https://norin.media/" @click.prevent="visit"><img :src="logo" alt="Norin Media" /></a>
        <a :href="'https://github.com/Norin-Media/' + product" @click.prevent="visit">GitHub <span aria-hidden="true">↗</span></a>
      </header>
      <p class="product"><strong>{{ product }}</strong> <span v-if="version">v{{ version }}</span></p>
      <p class="description">{{ description }}</p>
      <div class="sites">
        <a v-for="site in sites" :key="site.url" :href="site.url" @click.prevent="visit">{{ site.name }}</a>
      </div>
    </section>
  </details>
</template>

<style scoped>
.about { position: relative; flex: none; }
summary { display: grid; place-items: center; width: 29px; height: 29px; color: #677a96; cursor: pointer; border-radius: 50%; list-style: none; }
summary::-webkit-details-marker { display: none; }
summary:hover, details[open] summary { background: #f1f4f8; color: #42577a; }
summary:focus-visible, a:focus-visible { outline: 2px solid #4c66b4; outline-offset: 2px; }
section { box-sizing: border-box; position: absolute; right: 0; bottom: calc(100% + 8px); z-index: 20; width: min(290px, calc(100vw - 28px)); padding: 16px; background: white; border: 1px solid #dce2ea; border-radius: 8px; box-shadow: 0 8px 24px rgb(35 48 70 / 14%); text-align: left; white-space: normal; }
header, .sites { display: flex; align-items: center; justify-content: space-between; }
img { display: block; width: 104px; height: auto; }
p { margin: 0; }
.product { margin-top: 12px; color: #263348; font-size: 14px; }
.product span { margin-left: 3px; color: #63738b; font-size: 12px; }
.description { margin-top: 5px; color: #55657b; font-size: 12px; line-height: 1.55; }
.sites { margin-top: 12px; padding-top: 10px; border-top: 1px solid #e2e8f0; }
a { color: #285a87; font-size: 12px; font-weight: 550; text-decoration: none; }
a:hover { text-decoration: underline; }
</style>
