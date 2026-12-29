<script setup lang="ts">
import { computed, ref, onMounted, onBeforeUnmount } from 'vue'
import { hierarchy, treemap } from 'd3-hierarchy'
import { size, color, type Item } from './model'
const props = defineProps<{ rows: Item[]; total: number; active: number }>()
const emit = defineEmits<{
  enter: [item: Item]
  hover: [id: number]
  context: [event: MouseEvent, item: Item]
}>()
const box = ref<HTMLElement>()
const w = ref(400),
  h = ref(350)
const observer = new ResizeObserver(([e]) => {
  w.value = e.contentRect.width
  h.value = e.contentRect.height
})
onMounted(() => {
  if (box.value) observer.observe(box.value)
})
onBeforeUnmount(() => observer.disconnect())
type Cell = { bytes: number; item: Item | null; i: number; children?: Cell[] }
const rects = computed(() => {
  const parts: Cell[] = props.rows
    .slice(0, 48)
    .map((item, i) => ({ bytes: item.bytes, item, i }))
    .filter((x) => x.bytes > 0)
  const rest = props.total - parts.reduce((n, x) => n + x.bytes, 0)
  if (rest > 0) parts.push({ bytes: rest, item: null, i: parts.length })
  if (!parts.length) return []
  const root = hierarchy<Cell>({ bytes: 0, item: null, i: 0, children: parts }).sum((d) => d.bytes)
  return treemap<Cell>()
    .size([w.value, h.value])
    .paddingInner(4)
    .round(true)(root)
    .leaves()
    .map((d) => ({
      ...d.data,
      x: d.x0,
      y: d.y0,
      w: d.x1 - d.x0,
      h: d.y1 - d.y0,
    }))
    .filter((r) => r.w > 1 && r.h > 1)
})
</script>
<template>
  <div ref="box" class="tiles" @mouseleave="emit('hover', -1)">
    <button
      v-for="r in rects"
      :key="r.i"
      class="tile"
      :class="{ lit: active === r.item?.id, dim: active >= 0 && active !== r.item?.id }"
      :style="{
        left: r.x + 'px',
        top: r.y + 'px',
        width: r.w + 'px',
        height: r.h + 'px',
        backgroundColor: r.item ? color(r.i) : '#8996ad',
        borderRadius: Math.min(9, r.h * 0.16, r.w * 0.16) + 'px',
      }"
      :title="(r.item?.name || '其他项目和目录本身') + ' · ' + size(r.bytes)"
      @contextmenu.prevent="r.item && emit('context', $event, r.item)"
      @mouseenter="emit('hover', r.item?.id ?? -1)"
      @click="r.item && emit('enter', r.item)"
    >
      <template v-if="r.w > 55 && r.h > 25"
        ><b>{{ r.item?.name || '其他' }}</b
        ><span v-if="r.h > 53 && r.w > 70">{{ size(r.bytes) }}</span></template
      >
    </button>
    <span v-if="!rects.length" class="muted">没有可显示的占用空间</span>
  </div>
</template>
