<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Activity, ArrowDown, ArrowUp, LockKeyhole, Pause, Play, RefreshCw, Search, X } from '@lucide/vue'

interface ProcessRow {
  key: { pid: number; uid: number; started: string; path: string }
  name: string
  bytes: number
  rss_only: boolean
  threads: number | null
  mine: boolean
  protected: string | null
}
interface Snapshot {
  system: {
    total: number
    anonymous: number
    wired: number
    compressed: number
    pressure: number | null
    swap: number | null
  }
  rows: ProcessRow[]
  skipped: number
}

const emit = defineEmits<{ hint: [message: string] }>()
const data = shallowRef<Snapshot>()
const previous = shallowRef(new Map<number, ProcessRow>())
const paused = ref(false)
const loading = ref(false)
const confirming = ref(false)
const error = ref('')
const updated = ref('')
const query = ref('')
const scope = ref('all')
const sort = ref<'bytes' | 'delta'>('bytes')
const descending = ref(true)
const limit = ref(60)
const list = ref<HTMLElement>()
const search = ref<HTMLInputElement>()
let timer: number
let disposed = false

function memory(bytes: number | null) {
  if (bytes === null) return '—'
  const unit = Math.min(4, Math.floor(Math.log2(Math.max(1, bytes)) / 10))
  const value = bytes / 1024 ** unit
  return Number(value.toFixed(unit >= 3 ? 2 : 1)) + ' ' + ['B', 'KiB', 'MiB', 'GiB', 'TiB'][unit]
}
const usage = computed(() => {
  const sys = data.value?.system
  if (!sys) return
  const used = Math.min(sys.total, sys.anonymous + sys.wired + sys.compressed)
  return {
    used,
    total: sys.total,
    percent: Math.round((100 * used) / sys.total),
    parts: [
      { name: '匿名内存', value: sys.anonymous, color: 'var(--accent)' },
      { name: '联动内存', value: sys.wired, color: '#229fa3' },
      { name: '已压缩', value: sys.compressed, color: '#9e75e8' },
      { name: '缓存及其他', value: sys.total - used, color: 'var(--track)' },
    ],
  }
})
const pressure = computed(() => {
  switch (data.value?.system.pressure) {
    case 1:
      return { text: '正常', color: '#159a7d' }
    case 2:
      return { text: '偏高', color: 'var(--warning)' }
    case 4:
      return { text: '紧张', color: 'var(--danger)' }
    default:
      return { text: '未知', color: 'var(--muted)' }
  }
})
const filtered = computed(() => {
  const q = query.value.trim().toLowerCase()
  const rows = (data.value?.rows ?? [])
    .filter((row) => {
      if (scope.value === 'mine' && !row.mine) return false
      if (scope.value === 'allowed' && row.protected) return false
      return !q || row.name.toLowerCase().includes(q) || String(row.key.pid).includes(q)
    })
    .map((row) => {
      const old = previous.value.get(row.key.pid)
      const comparable =
        old &&
        old.key.started === row.key.started &&
        old.key.path === row.key.path &&
        old.key.uid === row.key.uid &&
        old.name === row.name &&
        old.rss_only === row.rss_only
      return { ...row, delta: comparable ? row.bytes - old.bytes : null }
    })
  return rows.sort((a, b) => {
    const x = a[sort.value],
      y = b[sort.value]
    if (x === null || y === null) return Number(x === null) - Number(y === null)
    return (descending.value ? y - x : x - y) || b.bytes - a.bytes || a.key.pid - b.key.pid
  })
})
const maxBytes = computed(() => filtered.value.reduce((n, row) => Math.max(n, row.bytes), 1))

function rank(column: typeof sort.value) {
  descending.value = column === sort.value ? !descending.value : true
  sort.value = column
}
watch([query, scope, sort, descending], () => {
  limit.value = 60
  if (list.value) list.value.scrollTop = 0
})
async function sample() {
  if (disposed || loading.value || confirming.value) return
  loading.value = true
  try {
    const result = await invoke<Snapshot>('memory_snapshot')
    if (disposed || confirming.value) return
    previous.value = new Map(data.value?.rows.map((r) => [r.key.pid, r]))
    data.value = result
    updated.value = new Date().toLocaleTimeString('zh-CN', { hour12: false })
    error.value = ''
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}
function autoSample() {
  if (!paused.value && !document.hidden) sample()
}
function toggle() {
  paused.value = !paused.value
  autoSample()
}
async function forceQuit(row: ProcessRow) {
  if (row.protected || confirming.value) return
  confirming.value = true
  let refresh = true
  try {
    refresh = await invoke<boolean>('force_quit', { key: row.key })
    if (refresh) {
      emit('hint', '已向 ' + row.name + '（PID ' + row.key.pid + '）发送强制结束信号')
      await new Promise((resolve) => window.setTimeout(resolve, 150))
    }
  } catch (e) {
    emit('hint', String(e))
  } finally {
    confirming.value = false
    if (refresh) sample()
  }
}
function shortcut(e: KeyboardEvent) {
  if (e.metaKey && e.key === 'f') {
    e.preventDefault()
    search.value?.focus()
    search.value?.select()
  }
  if (e.key === 'Escape' && !e.isComposing) query.value = ''
}
onMounted(() => {
  sample()
  timer = window.setInterval(autoSample, 3000)
  document.addEventListener('visibilitychange', autoSample)
  window.addEventListener('keydown', shortcut)
})
onUnmounted(() => {
  disposed = true
  clearInterval(timer)
  document.removeEventListener('visibilitychange', autoSample)
  window.removeEventListener('keydown', shortcut)
})
</script>
<template>
  <header data-tauri-drag-region>
    <h1 data-tauri-drag-region>内存分析</h1>
    <div class="spacer" data-tauri-drag-region></div>
    <span class="cadence">{{ paused ? '自动刷新已暂停' : '每 3 秒刷新' }}</span>
    <button @click="toggle" :disabled="confirming">
      <Play v-if="paused" /><Pause v-else />{{ paused ? '继续' : '暂停' }}
    </button>
    <button class="primary" @click="sample" :disabled="loading || confirming"><RefreshCw />立即刷新</button>
  </header>
  <section class="workspace memory">
    <p v-if="error" role="alert">{{ error }}{{ data ? '，当前显示上次结果' : '' }}</p>
    <div v-if="!data && !error" class="empty">正在读取本机内存…</div>
    <template v-if="data && usage">
      <div class="card summary">
        <div
          class="breakdown"
          title="已用估算为匿名内存、联动内存和压缩器实际占用之和。缓存及其他包含空闲内存。"
        >
          <div class="totals">
            <span>已用内存</span><strong>{{ memory(usage.used) }}</strong
            ><span>/ {{ memory(usage.total) }}</span>
            <b>{{ usage.percent }}%</b>
          </div>
          <div class="ram-bar">
            <i
              v-for="p in usage.parts"
              :key="p.name"
              :style="{ flex: (100 * p.value) / usage.total, background: p.color }"
            ></i>
          </div>
          <div class="legend">
            <div v-for="p in usage.parts" :key="p.name">
              <span><i :style="{ background: p.color }"></i>{{ p.name }}</span
              ><b>{{ memory(p.value) }}</b>
            </div>
          </div>
        </div>
        <div class="vitals">
          <span>内存压力</span>
          <b :style="{ color: pressure.color }"><Activity />{{ pressure.text }}</b>
          <span>已用交换空间</span><b>{{ memory(data.system.swap) }}</b>
        </div>
      </div>
      <div class="filters">
        <h2>进程排行</h2>
        <span>{{ filtered.length }} 个进程</span>
        <div class="spacer"></div>
        <select v-model="scope" aria-label="进程范围">
          <option value="all">全部进程</option>
          <option value="mine">我的进程</option>
          <option value="allowed">可强制结束</option>
        </select>
        <div class="search">
          <Search /><input
            ref="search"
            v-model="query"
            placeholder="进程名或 PID"
            aria-label="搜索进程"
            spellcheck="false"
          />
          <button v-if="query" title="清空搜索" @click="query = ''"><X /></button><kbd v-else>⌘ F</kbd>
        </div>
      </div>
      <div class="card processes" ref="list">
        <div class="columns headings">
          <span>进程名称</span><span>PID</span>
          <button :class="{ chosen: sort === 'bytes' }" @click="rank('bytes')">
            内存占用<component v-if="sort === 'bytes'" :is="descending ? ArrowDown : ArrowUp" />
          </button>
          <button :class="{ chosen: sort === 'delta' }" @click="rank('delta')" title="与上次采样的差值">
            变化<component v-if="sort === 'delta'" :is="descending ? ArrowDown : ArrowUp" />
          </button>
          <span>线程</span><span>操作</span>
        </div>
        <div
          v-for="row in filtered.slice(0, limit)"
          :key="row.key.pid + '-' + row.key.started"
          class="columns process"
        >
          <b class="name" :title="row.key.path || row.name">{{ row.name }}</b>
          <span>{{ row.key.pid }}</span>
          <div
            class="footprint"
            :title="
              row.rss_only ? '常驻内存 RSS，可能包含共享页面' : '系统记录的进程内存占用（phys_footprint）'
            "
          >
            <div class="mini"><i :style="{ width: (row.bytes / maxBytes) * 100 + '%' }"></i></div>
            <b>{{ memory(row.bytes) }}<sup v-if="row.rss_only">*</sup></b>
          </div>
          <span :class="{ grow: (row.delta ?? 0) > 0, shrink: (row.delta ?? 0) < 0 }">{{
            row.delta
              ? (row.delta > 0 ? '+' : '−') + memory(Math.abs(row.delta))
              : row.delta === 0
                ? '0'
                : '—'
          }}</span>
          <span>{{ row.threads ?? '—' }}</span>
          <div v-if="row.protected" class="locked" :title="row.protected"><LockKeyhole />受保护</div>
          <button
            v-else
            class="kill"
            @click="forceQuit(row)"
            :disabled="confirming"
            :title="'强制结束 ' + row.name + '（PID ' + row.key.pid + '）'"
          >
            强制结束
          </button>
        </div>
        <button v-if="filtered.length > limit" class="load-more" @click="limit += 100">
          显示更多进程（剩余 {{ filtered.length - limit }} 个）
        </button>
        <div v-if="!filtered.length" class="empty">没有符合条件的进程</div>
      </div>
      <div class="notes">
        <span>* 为常驻内存（RSS），可能包含共享内存。变化值与上次采样对比。</span>
        <span v-if="data.skipped">{{ data.skipped }} 个进程已退出或不可读</span>
        <div class="spacer"></div>
        <span>{{ updated }} 更新</span>
      </div>
    </template>
  </section>
</template>
<style scoped>
.cadence,
.notes,
.legend span,
.vitals span,
.totals span,
.filters > span,
.empty,
.locked {
  color: var(--muted);
  font-size: 12px;
}
.summary,
.totals,
.legend span,
.vitals b,
.filters,
.footprint,
.locked,
.notes {
  display: flex;
  align-items: center;
}
.summary {
  padding: 20px 25px;
  gap: 4%;
}
.breakdown {
  flex: 1;
}
.totals {
  gap: 10px;
  align-items: baseline;
}
.totals strong {
  font-size: 24px;
  line-height: 1.2;
  letter-spacing: -0.6px;
}
.totals span {
  font-size: 14px;
}
.totals b {
  color: var(--accent);
  margin-left: auto;
  font-size: 17px;
}
.ram-bar {
  display: flex;
  gap: 2px;
  margin: 16px 0;
  height: 13px;
  border-radius: 6px;
  overflow: hidden;
}
.legend {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
}
.legend span {
  gap: 6px;
}
.legend i {
  height: 9px;
  width: 9px;
  border-radius: 3px;
}
.legend b {
  display: block;
  margin-top: 3px;
  font-size: 15px;
  font-weight: 590;
}
.vitals {
  border-left: 1px solid var(--line);
  padding-left: 4%;
  width: 22%;
}
.vitals b {
  gap: 6px;
  font-size: 17px;
  margin-top: 2px;
}
.vitals b:first-of-type {
  margin-bottom: 15px;
}
.filters {
  gap: 12px;
  height: 68px;
  flex: none;
}
select {
  color: var(--text);
}
.processes {
  overflow: auto;
  flex: 1;
  min-height: 0;
  font-size: 13px;
}
.columns {
  display: grid;
  grid-template-columns: minmax(120px, 1fr) 60px minmax(140px, 0.65fr) 100px 46px 78px;
  gap: clamp(10px, 1.4vw, 26px);
  align-items: center;
  padding: 0 18px;
}
.headings {
  background: var(--surface);
  position: sticky;
  top: 0;
  z-index: 1;
  height: 40px;
  border-bottom: 1px solid var(--line);
  font-size: 12px;
  color: var(--muted);
}
.headings button {
  gap: 4px;
  padding: 0;
  height: 27px;
  font-size: 12px;
  color: inherit;
  justify-self: start;
}
.headings .chosen {
  color: var(--accent);
}
.headings button svg,
.locked svg {
  width: 14px;
  height: 14px;
}
.headings span:last-child {
  text-align: center;
}
.process {
  height: 44px;
  color: var(--text);
  border-bottom: 1px solid var(--line);
}
.process:last-child {
  border-bottom: 0;
}
.process:hover {
  background: var(--bg);
}
.process b {
  font-weight: 540;
  color: var(--ink);
  white-space: nowrap;
}
.name {
  text-overflow: ellipsis;
  overflow: hidden;
}
.footprint {
  gap: 10px;
}
.footprint b {
  text-align: right;
  min-width: 77px;
}
.mini {
  flex: 1;
  height: 6px;
  border-radius: 4px;
  overflow: hidden;
  background: var(--track);
}
.mini i {
  display: block;
  height: 100%;
  background: var(--accent);
  border-radius: inherit;
  min-width: 1px;
}
.grow {
  color: var(--warning);
}
.shrink {
  color: #159a7d;
}
.locked {
  gap: 5px;
  justify-content: center;
}
.kill {
  font-size: 12px;
  height: 28px;
  color: var(--danger);
}
.kill:hover:not(:disabled) {
  background: var(--danger);
  color: white;
}
.empty {
  text-align: center;
  padding: 45px 0;
  font-size: 14px;
}
.notes {
  gap: 12px;
  min-height: 34px;
  font-size: 11px;
}
.load-more {
  width: 100%;
  height: 44px;
  color: var(--accent);
  font-size: 13px;
}
[role='alert'] {
  color: var(--danger);
  padding: 6px;
}
@media (max-height: 735px) {
  .summary {
    padding: 14px 20px;
  }
  .filters {
    height: 54px;
  }
  .ram-bar {
    margin: 10px 0;
  }
  .process {
    height: 40px;
  }
}
@media (max-width: 1080px) {
  .columns {
    padding: 0 12px;
    gap: 10px;
  }
  .legend b {
    font-size: 13px;
  }
}
</style>
