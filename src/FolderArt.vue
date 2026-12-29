<script setup lang="ts">
import { Home, Monitor, ArrowDown, Layers, FileText, LayoutGrid } from '@lucide/vue'
defineProps<{ index: number }>()
const icons = [Home, ArrowDown, Monitor, FileText, Layers, LayoutGrid]
const tones = [
  ['#6778ff', '#5256df'],
  ['#18b7a5', '#01948c'],
  ['#6aa8fc', '#3281ee'],
  ['#f3b559', '#e89428'],
  ['#aa87fb', '#8855dd'],
  ['#ff8290', '#ed5477'],
]
</script>
<template>
  <svg viewBox="0 0 64 54" class="folderArt" fill="none" aria-hidden="true">
    <defs>
      <linearGradient :id="'tone' + index" x1="0" x2=".4" y1="0" y2="1">
        <stop :stop-color="tones[index][0]" />
        <stop offset="1" :stop-color="tones[index][1]" />
      </linearGradient>
    </defs>
    <path d="M4 10Q4 5 10 5h13q3 0 5 2l5 5h20q6 0 6 6v26q0 5-5 5H10q-6 0-6-6z" :fill="tones[index][1]" />
    <rect x="9" y="15" width="45" height="20" rx="3" fill="white" opacity=".85" />
    <path d="M3 24q-.6-5 5-5h48q5.5 0 5 5l-2 21q-.5 5-6 5H11q-5.5 0-6-5z" :fill="'url(#tone' + index + ')'" />
    <component
      :is="icons[index]"
      :x="22"
      :y="24"
      :width="20"
      :height="20"
      color="white"
      :stroke-width="2.2"
      opacity=".96"
    />
  </svg>
</template>
