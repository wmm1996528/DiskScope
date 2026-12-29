<script setup lang="ts">
import { computed } from 'vue'
const props = defineProps<{ used: number }>()
const segments = computed(() =>
  Array.from({ length: 108 }, (_, i) => {
    const on = i < Math.round(props.used * 108)
    const t = i / Math.max(1, props.used * 108 - 1)
    return {
      angle: i * (360 / 108),
      fill: on ? 'hsl(' + (192 + 63 * t) + ' 83% ' + (52 + 11 * t) + '%)' : 'var(--track)',
    }
  }),
)
</script>
<template>
  <div class="meter">
    <svg viewBox="0 0 240 240" fill="none">
      <g v-for="s in segments" :key="s.angle" :transform="'rotate(' + s.angle + ' 120 120)'">
        <rect x="118" y="10" width="4.1" height="25" rx="2" :fill="s.fill" />
      </g>
      <circle cx="120" cy="120" r="78" stroke="var(--line)" stroke-dasharray="1 5" stroke-width="1.2" />
    </svg>
    <div>
      <strong>{{ (used * 100).toFixed(1) }}<small>%</small></strong
      ><span>已使用</span>
    </div>
  </div>
</template>
