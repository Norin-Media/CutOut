<script setup lang="ts">
import { languageNames, messages, type Language } from './lib/languages'

const language = defineModel<Language>({ required: true })
</script>

<template>
  <label
    class="relative inline-flex h-6 min-w-10 items-center justify-center gap-1 rounded hover:bg-slate-100 focus-within:ring-2 focus-within:ring-blue-500"
    :title="messages[language].language + ' · ' + languageNames[language]"
  >
    <svg aria-hidden="true" viewBox="0 0 60 36" width="20" height="12" class="rounded-[1px] ring-1 ring-black/10">
      <g v-if="language === 'sv'">
        <path fill="#006aa7" d="M0 0h60v36H0z" />
        <path fill="#fecc02" d="M18 0h7v36h-7z M0 14.5h60v7H0z" />
      </g>
      <g v-else-if="language === 'de'">
        <path d="M0 0h60v12H0z" />
        <path fill="#d00" d="M0 12h60v12H0z" />
        <path fill="#ffce00" d="M0 24h60v12H0z" />
      </g>
      <g v-else>
        <path fill="#012169" d="M0 0h60v36H0z" />
        <path stroke="white" stroke-width="7" d="m0 0 60 36m0-36L0 36" />
        <path stroke="#c8102e" stroke-width="2.5" d="m0 0 60 36m0-36L0 36" />
        <path stroke="white" stroke-width="12" d="M30 0v36M0 18h60" />
        <path stroke="#c8102e" stroke-width="7" d="M30 0v36M0 18h60" />
      </g>
    </svg>
    <span aria-hidden="true" class="text-[9px]">▾</span>
    <select v-model="language" :aria-label="messages[language].language" class="absolute inset-0 h-full w-full cursor-pointer opacity-0">
      <option v-for="(name, code) in languageNames" :key="code" :value="code" :lang="code">{{ name }}</option>
    </select>
  </label>
</template>
