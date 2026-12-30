<script setup lang="ts">
import { computed, nextTick, onMounted, ref, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Menu } from '@tauri-apps/api/menu'
import { LogicalPosition } from '@tauri-apps/api/dpi'
import { open } from '@tauri-apps/plugin-dialog'
import {
  ArrowLeft,
  ArrowUpRight,
  Box,
  ChartPie,
  Check,
  ChevronRight,
  Copy,
  File,
  Files,
  Folder,
  FolderOpen,
  HardDrive,
  History,
  Info,
  MemoryStick,
  Moon,
  MoreHorizontal,
  Pause,
  Play,
  RefreshCw,
  ScanLine,
  Search,
  Sun,
  Trash2,
  TriangleAlert,
  X,
  Map as MapIcon,
} from '@lucide/vue'
import FolderArt from './FolderArt.vue'
import UsageRing from './UsageRing.vue'
import MemoryView from './MemoryView.vue'
import MapView from './MapView.vue'
import {
  size,
  count,
  color,
  type Volume,
  type Item,
  type Mode,
  type Progress,
  type Summary,
  type Page,
} from './model'
const nav = [
  { id: 'home', label: '磁盘概览', icon: ChartPie },
  { id: 'tree', label: '空间分析', icon: MapIcon },
  { id: 'large', label: '大文件', icon: Files },
  { id: 'cache', label: '开发缓存', icon: Box },
  { id: 'memory', label: '内存分析', icon: MemoryStick },
] as const
const mode = ref<Mode>('home')
const dark = ref(
  localStorage.getItem('theme') === 'dark' ||
    (!localStorage.getItem('theme') && matchMedia('(prefers-color-scheme:dark)').matches),
)
function toggleTheme() {
  dark.value = !dark.value
  localStorage.setItem('theme', dark.value ? 'dark' : 'light')
}
const volume = ref<Volume>()
const summary = shallowRef<Summary>()
const page = shallowRef<Page>()
const task = ref(''),
  paused = ref(false),
  canceling = ref(false),
  elapsed = ref(0)
const progress = shallowRef<Progress>()
const selected = shallowRef<Item>()
const overlay = ref<'rules' | 'issues' | 'detail' | ''>('')
const error = ref(''),
  notice = ref(''),
  moving = ref(false)
const header = computed(() => nav.find((n) => n.id === mode.value)?.label)
const locations = computed(() => [
  { name: '个人目录', path: volume.value?.home || '', sub: '~' },
  { name: '下载', path: volume.value?.home + '/Downloads', sub: '~/Downloads' },
  { name: '桌面', path: volume.value?.home + '/Desktop', sub: '~/Desktop' },
  { name: '文稿', path: volume.value?.home + '/Documents', sub: '~/Documents' },
  { name: '资源库', path: volume.value?.home + '/Library', sub: '~/Library' },
  { name: '应用程序', path: '/Applications', sub: '/Applications' },
])
const recent = ref<string[]>([])
function saveRecent(paths: string[]) {
  recent.value = paths
  try {
    localStorage.setItem('recent', JSON.stringify(paths))
  } catch {
    hint('无法在本机保存最近扫描记录')
  }
}
function base(path: string) {
  return path.split('/').pop() || path
}
function seconds(ms: number) {
  return ms < 1000 ? ms + ' ms' : (ms / 1000).toFixed(1) + ' 秒'
}
let hintTimer: number
function hint(text: string) {
  notice.value = text
  clearTimeout(hintTimer)
  hintTimer = window.setTimeout(() => (notice.value = ''), 2400)
}
async function refresh(announce = false) {
  try {
    volume.value = await invoke<Volume>('volume')
    if (announce) hint('已刷新磁盘容量')
  } catch (e) {
    error.value = String(e)
  }
}
const dir = ref(0),
  minimum = ref(0),
  query = ref(''),
  hover = ref(-1),
  pending = ref(false)
const list = ref<HTMLElement>(),
  searchInput = ref<HTMLInputElement>()
const tailCrumb = ref<HTMLElement>()
const leaf = computed(() => page.value?.crumbs.at(-1))
const showMap = computed(() => mode.value === 'tree' && !query.value.trim())
const cachedDone = computed(() => page.value && page.value.rows.length >= page.value.count)
let serial = 0,
  version = 0,
  searchTimer: number,
  scanId = 0
async function load(intent: 'replace' | 'append' | 'patch' = 'replace') {
  const more = intent === 'append'
  clearTimeout(searchTimer)
  if (!summary.value || mode.value === 'home' || mode.value === 'memory') return
  const token = ++serial
  const offset = more ? page.value?.rows.length || 0 : 0
  pending.value = true
  if (intent === 'replace') {
    if (list.value) list.value.scrollTop = 0
    page.value = undefined
    hover.value = -1
  }
  try {
    const result = await invoke<Page>('page', {
      options: {
        version,
        dir: dir.value,
        mode: mode.value,
        query: query.value.trim(),
        offset,
        limit: intent === 'patch' ? Math.max(120, page.value?.rows.length ?? 0) : 120,
        minimum: minimum.value,
      },
    })
    if (token !== serial) return
    if (more && page.value) result.rows = [...page.value.rows, ...result.rows]
    page.value = result
    if (!more) {
      await nextTick()
      if (tailCrumb.value) tailCrumb.value.scrollLeft = tailCrumb.value.scrollWidth
    }
  } catch (e) {
    if (token === serial) error.value = String(e)
  } finally {
    if (token === serial) pending.value = false
  }
}
function clearSearch() {
  query.value = ''
  load()
}
function search() {
  clearTimeout(searchTimer)
  ++serial
  page.value = undefined
  pending.value = true
  hover.value = -1
  searchTimer = window.setTimeout(() => load(), 200)
}
function navTo(next: Mode, id = 0) {
  clearTimeout(searchTimer)
  ++serial
  mode.value = next
  dir.value = id
  query.value = ''
  minimum.value = 0
  page.value = undefined
  overlay.value = ''
  pending.value = false
  if (next === 'home') refresh()
  else if (next !== 'memory') load()
}
async function scan(
  path: string,
  target: Mode = mode.value === 'home' || mode.value === 'memory' ? 'tree' : mode.value,
  restore?: string,
) {
  if (!path || task.value) return
  overlay.value = ''
  error.value = ''
  canceling.value = false
  paused.value = false
  task.value = path
  progress.value = undefined
  elapsed.value = 0
  const start = Date.now()
  const run = ++scanId
  const timer = window.setInterval(async () => {
    elapsed.value = Date.now() - start
    try {
      const current = await invoke<Progress | null>('progress')
      if (current && task.value && run === scanId) progress.value = current
    } catch {
      clearInterval(timer)
    }
  }, 180)
  try {
    const result = await invoke<Summary>('scan_folder', { path, version: run, restore })
    summary.value = result
    version = run
    saveRecent([result.root, ...recent.value.filter((p) => p !== result.root)].slice(0, 6))
    if (restore) {
      dir.value = result.directory
      await load()
    } else navTo(target)
    await refresh()
  } catch (e) {
    if (canceling.value) hint('已取消扫描')
    else error.value = String(e)
  } finally {
    clearInterval(timer)
    task.value = ''
  }
}
async function pick() {
  try {
    const path = await open({ directory: true, multiple: false, title: '选择要扫描的目录' })
    if (typeof path === 'string') await scan(path)
  } catch (e) {
    error.value = String(e)
  }
}
async function control(action: string) {
  try {
    await invoke('control', { action })
    paused.value = action === 'pause'
    canceling.value = action === 'cancel'
  } catch (e) {
    if (task.value) hint(String(e))
  }
}
function detail(row: Item) {
  selected.value = row
  overlay.value = 'detail'
}
function enter(row: Item) {
  if (row.dir && mode.value === 'tree') navTo('tree', row.id)
  else detail(row)
}
async function reveal(row: Item) {
  try {
    await invoke('reveal', { version, id: row.id })
  } catch (e) {
    error.value = String(e)
  }
}
async function copyPath(path: string) {
  try {
    await navigator.clipboard.writeText(path)
    hint('路径已复制')
  } catch {
    hint('无法复制，请选择路径后按 ⌘ C')
  }
}
// Reuse two native menus so opening them repeatedly does not accumulate IPC callbacks.
const menus = new Map<boolean, Menu>()
let menuTarget: { row: Item; version: number; page: Page } | undefined
function menuAction(action: (row: Item) => void) {
  return () => {
    const target = menuTarget
    menuTarget = undefined
    if (
      !target ||
      target.version !== version ||
      target.page !== page.value ||
      task.value ||
      overlay.value ||
      moving.value
    )
      return
    action(target.row)
  }
}
async function showMenu(event: MouseEvent, row: Item) {
  if (!page.value || moving.value || task.value || overlay.value) return
  const target = { row, version, page: page.value }
  menuTarget = target
  hover.value = row.id
  try {
    let menu = menus.get(row.removable)
    if (!menu) {
      menu = await Menu.new({
        items: [
          { text: '在 Finder 中显示', action: menuAction(reveal) },
          { text: '查看详情', action: menuAction(detail) },
          { item: 'Separator' },
          {
            text: row.removable ? '删除（移到废纸篓）…' : '删除（受保护）',
            enabled: row.removable,
            action: menuAction(trash),
          },
        ],
      })
      menus.set(row.removable, menu)
    }
    if (menuTarget === target && page.value === target.page)
      await menu.popup(new LogicalPosition(event.clientX, event.clientY))
  } catch (e) {
    error.value = String(e)
  }
}
async function trash(row: Item) {
  if (!row.removable || moving.value || !summary.value) return
  moving.value = true
  try {
    const updated = await invoke<Summary | null>('to_trash', { version, id: row.id, dir: dir.value })
    if (!updated) return
    overlay.value = ''
    selected.value = undefined
    hover.value = -1
    summary.value = updated
    dir.value = updated.directory
    hint('已移到废纸篓')
    await load('patch')
  } catch (e) {
    error.value = String(e)
  } finally {
    moving.value = false
  }
}
onMounted(() => {
  try {
    const stored = JSON.parse(localStorage.getItem('recent') || '[]')
    if (Array.isArray(stored)) recent.value = stored.filter((x) => typeof x === 'string').slice(0, 6)
  } catch {}
  refresh()
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !moving.value) {
      if (error.value) error.value = ''
      else if (overlay.value) overlay.value = ''
      else if (query.value) {
        query.value = ''
        load()
      }
    }
    if (task.value || moving.value || overlay.value || error.value) return
    if (e.metaKey && e.key === 'o') {
      e.preventDefault()
      pick()
    }
    if (mode.value !== 'memory' && e.metaKey && e.key === 'f') {
      e.preventDefault()
      searchInput.value?.focus()
    }
    if (e.metaKey && e.key === 'ArrowUp' && showMap.value && page.value && page.value.crumbs.length > 1)
      navTo('tree', page.value.crumbs.at(-2)!.id)
  })
})
</script>

<template>
  <div class="shell" :class="{ dark }">
    <aside :inert="!!(task || overlay || error || moving)">
      <div class="drag" data-tauri-drag-region></div>
      <div class="brand" data-tauri-drag-region><img src="./mark.svg" alt="" />DiskScope</div>
      <nav>
        <button v-for="n in nav" :key="n.id" @click="navTo(n.id)" :class="{ active: n.id === mode }">
          <component :is="n.icon" />{{ n.label }}
        </button>
      </nav>
      <div class="recent-title">
        最近扫描<button v-if="recent.length" @click="saveRecent([])" title="清空最近扫描记录">清空</button>
      </div>
      <div class="recent">
        <button v-for="p in recent" :key="p" :title="p" @click="scan(p)">
          <Folder /><span>{{ base(p) }}</span>
        </button>
        <div v-if="!recent.length" class="empty-rec"><History />还没有扫描记录</div>
      </div>
      <div class="spacer"></div>
      <div v-if="summary" class="last" @click="navTo('tree')">
        <div><Check />上次扫描</div>
        <strong>{{ size(summary.progress.bytes) }}</strong><span
          >{{ base(summary.root) }} · {{ count(summary.progress.files) }} 个文件</span
        >
      </div>
      <div class="tools">
        <button @click="overlay = 'rules'"><Info />扫描说明</button
        ><button :title="dark ? '浅色模式' : '深色模式'" @click="toggleTheme">
          <Sun v-if="dark" /><Moon v-else />
        </button>
      </div>
    </aside>
    <main :inert="!!(task || overlay || error || moving)">
      <header v-if="mode !== 'memory'" data-tauri-drag-region>
        <h1 data-tauri-drag-region>{{ header }}</h1>
        <div class="spacer" data-tauri-drag-region></div>
        <button
          v-if="mode !== 'home' && summary"
          @click="scan(summary.root, mode, leaf?.path ?? summary.root)"
          title="重新扫描"
        >
          <RefreshCw />重新扫描
        </button>
        <button v-else @click="refresh(true)" title="刷新磁盘容量"><RefreshCw /></button>
        <button class="primary" @click="pick" title="选择文件夹 ⌘ O"><FolderOpen />选择文件夹</button>
      </header>
      <MemoryView v-if="mode === 'memory'" @hint="hint" />
      <div v-else-if="mode === 'home' || !summary" class="overview">
        <section v-if="volume && mode === 'home'" class="hero card">
          <UsageRing :used="1 - volume.free / volume.total" />
          <div class="volume">
            <div class="volumeName">
              <span class="drive"><HardDrive /></span>
              <div>
                <h2>本机存储</h2>
                <p>总容量 {{ size(volume.total) }}</p>
              </div>
            </div>
            <div class="capacities">
              <div>
                <label><i></i>已使用</label><strong>{{ size(volume.total - volume.free) }}</strong>
              </div>
              <div>
                <label><i></i>可用空间</label><strong>{{ size(volume.free) }}</strong>
              </div>
            </div>
            <button class="tint" @click="scan(volume.data)"><ScanLine />扫描数据卷<ChevronRight /></button>
          </div>
        </section>
        <div class="card intro" v-else-if="mode !== 'home'">
          <component :is="nav.find((n) => n.id === mode)?.icon" />
          <h2>
            {{
              mode === 'cache'
                ? '查找开发缓存和依赖'
                : mode === 'large'
                  ? '按占用空间查找大文件'
                  : '分析文件夹的空间分布'
            }}
          </h2>
          <p>选择一个扫描位置，结果将在这里显示。</p>
          <button class="primary" @click="pick"><FolderOpen />选择文件夹</button>
        </div>
        <section v-if="volume" class="quick">
          <div class="section-title">
            <h2>快速扫描</h2>
            <span>选择一个位置开始分析</span>
          </div>
          <div class="places">
            <button
              class="place card"
              v-for="(place, index) in locations"
              :key="place.name"
              @click="scan(place.path)"
              :title="place.path"
            >
              <FolderArt :index="index" /><ArrowUpRight class="arr" />
              <div>
                <b>{{ place.name }}</b><small>{{ place.sub }}</small>
              </div>
            </button>
          </div>
        </section>
        <div class="privacy"><ScanLine />扫描仅在本机进行，不读取文件内容</div>
      </div>
      <template v-else>
        <section class="workspace">
          <div class="stats card">
            <div>
              <small>扫描占用</small><strong>{{ size(summary.progress.bytes) }}</strong>
            </div>
            <div>
              <small>文件数量</small><strong>{{ count(summary.progress.files) }}</strong>
            </div>
            <div>
              <small>开发缓存</small><strong>{{ size(summary.cache_bytes) }}</strong>
            </div>
            <div>
              <small>扫描用时</small><strong>{{ seconds(summary.ms) }}</strong>
            </div>
            <button @click="overlay = 'issues'" :class="{ warn: summary.progress.errors > 0 }">
              <TriangleAlert v-if="summary.progress.errors" /><Info v-else />{{
                summary.progress.errors ? summary.progress.errors + ' 项异常' : '扫描详情'
              }}
            </button>
          </div>
          <div class="toolbar">
            <div ref="tailCrumb" class="crumbs" :title="leaf?.path || summary.root">
              <button
                title="上一级 ⌘ ↑"
                v-if="mode === 'tree' && dir !== 0"
                @click="navTo('tree', page?.crumbs.at(-2)?.id)"
              >
                <ArrowLeft />
              </button>
              <template v-for="(c, i) in page?.crumbs" :key="c.id"
                ><ChevronRight v-if="i > 0" /><button @click="navTo('tree', c.id)" :title="c.path">
                  <Folder v-if="i === 0" /><span>{{ c.name }}</span>
                </button></template
              >
            </div>
            <div class="spacer"></div>
            <select
              v-if="mode === 'large'"
              v-model.number="minimum"
              @change="load()"
              aria-label="文件大小下限"
            >
              <option :value="0">全部大小</option>
              <option :value="10000000">≥ 10 MB</option>
              <option :value="100000000">≥ 100 MB</option>
              <option :value="1000000000">≥ 1 GB</option>
            </select>
            <label class="search"
              ><Search /><input
                ref="searchInput"
                v-model="query"
                @input="search"
                :placeholder="
                  mode === 'cache'
                    ? '搜索缓存类型'
                    : mode === 'tree'
                      ? '搜索全部文件和目录'
                      : '搜索文件或扩展名'
                "
                spellcheck="false"
              /><button v-if="query" title="清空搜索" @click="clearSearch">
                <X /></button
              ><kbd v-else>⌘ F</kbd></label
            >
          </div>
          <div class="content" :class="{ split: showMap }">
            <section class="card listing">
              <div class="subheading">
                <b>{{
                  mode === 'large'
                    ? '文件排行'
                    : mode === 'cache'
                      ? '缓存与依赖'
                      : query
                        ? '搜索结果'
                        : '目录内容'
                }}</b><span>{{ count(page?.count || 0) }} 项</span>
                <div class="spacer"></div>
                <span>占用空间 ↓</span>
              </div>
              <div class="rows" ref="list" @mouseleave="hover = -1">
                <div
                  class="row"
                  v-for="(r, i) in page?.rows"
                  :key="r.id"
                  :class="{ highlight: hover === r.id }"
                  @mouseenter="hover = r.id"
                  @contextmenu.prevent="showMenu($event, r)"
                >
                  <button class="entry" @click="enter(r)" :title="r.path">
                    <span v-if="mode === 'large'" class="rank">{{ i + 1 }}</span>
                    <span
                      class="fileIcon"
                      :style="{ '--tile': showMap ? color(i) : r.dir ? 'var(--accent)' : '#6786ac' }"
                    >
                      <Box v-if="mode === 'cache'" /><Folder v-else-if="r.dir" /><File v-else />
                    </span>
                    <div class="rowText">
                      <b>{{ mode === 'cache' ? r.cache?.name : r.name }}</b>
                      <span v-if="showMap" class="scale"
                        ><i
                          :style="{ background: color(i), width: (100 * r.bytes) / (page?.total || 1) + '%' }"
                        ></i
                      ></span>
                      <small v-else>{{ r.path }}</small>
                    </div>
                    <span class="amount"
                      >{{ size(r.bytes)
                      }}<small v-if="showMap"
                        >{{ ((100 * r.bytes) / (page?.total || 1)).toFixed(1) }}%</small
                      ></span
                    >
                  </button>
                  <button
                    class="details"
                    title="查看详情"
                    :aria-label="r.name + ' 的详情'"
                    @click="detail(r)"
                  >
                    <MoreHorizontal />
                  </button>
                </div>
                <button class="more" v-if="!cachedDone && page" @click="load('append')" :disabled="pending">
                  {{ pending ? '加载中…' : '加载更多' }}
                </button>
                <div class="none" v-if="!page?.rows.length">
                  <Search />{{
                    pending ? '正在读取…' : mode === 'cache' ? '未找到匹配的开发缓存' : '没有匹配的项目'
                  }}
                </div>
              </div>
            </section>
            <section v-if="showMap" class="card visual">
              <div class="subheading">
                <b>空间分布</b>
                <div class="spacer"></div>
                <span>{{ size(page?.total || 0) }}</span>
              </div>
              <MapView
                v-if="page"
                :rows="page.rows"
                :total="page.total"
                :active="hover"
                @enter="enter"
                @context="showMenu"
                @hover="hover = $event"
              />
              <p>方块面积代表占用空间，右键可在 Finder 中显示或删除。</p>
            </section>
          </div>
          <div class="footnote">
            <span :title="summary.root">{{ summary.root }}</span><button @click="overlay = 'rules'">
              <Info />计量说明
            </button>
          </div>
        </section>
      </template>
    </main>
    <div v-if="task" class="veil">
      <section class="modal scanning">
        <div class="scanmark" :class="{ paused }"><ScanLine /></div>
        <h2>{{ canceling ? '正在取消…' : paused ? '已暂停扫描' : '正在扫描 ' + base(task) }}</h2>
        <p>{{ task }}</p>
        <div class="flow" :class="{ paused }"><i></i></div>
        <div class="runstats">
          <div>
            <b>{{ size(progress?.bytes || 0) }}</b>已统计
          </div>
          <div>
            <b>{{ count(progress?.files || 0) }}</b>文件
          </div>
          <div>
            <b>{{ seconds(elapsed) }}</b>已用时间
          </div>
        </div>
        <div class="current" dir="rtl">{{ progress?.current || task }}</div>
        <div class="actions">
          <button @click="control('cancel')" :disabled="canceling">取消扫描</button
          ><button class="primary" @click="control(paused ? 'resume' : 'pause')" :disabled="canceling">
            <Play v-if="paused" /><Pause v-else />{{ paused ? '继续' : '暂停' }}
          </button>
        </div>
      </section>
    </div>
    <div v-if="overlay" class="veil" @click.self="overlay = ''">
      <section class="modal">
        <button class="close" aria-label="关闭" @click="overlay = ''"><X /></button>
        <template v-if="overlay === 'rules'">
          <h2>扫描说明</h2>
          <p>
            按文件系统实际分配的磁盘块计量，1 GB = 10
            亿字节。硬链接只统计一次，符号链接和其他挂载卷会被跳过。稀疏文件、APFS
            共享数据块、快照与系统保留空间可能使统计值和可释放容量不同。
          </p>
          <p>
            扫描数据卷会读取本机数据卷上有权限访问的目录。macOS
            可能要求授权；拒绝后可继续扫描，扫描详情最多列出 40 项访问错误。
          </p>
          <p>
            扫描过程不会修改文件。开发缓存按常见路径识别，可能包含项目依赖。只有在确认移到废纸篓后才会移动所选项目。移入后仍会占用磁盘空间。删除只更新当前结果。如需读取磁盘上的其他变化，请点击「重新扫描」。
          </p>
        </template>
        <template v-if="overlay === 'issues' && summary">
          <h2>扫描详情</h2>
          <p class="path">{{ summary.root }}</p>
          <div class="line"><span>文件夹</span>{{ count(summary.progress.dirs) }}</div>
          <div class="line"><span>文件逻辑大小</span>{{ size(summary.logical) }}</div>
          <div class="line">
            <span>已跳过的链接 / 挂载点</span>{{ summary.progress.links }} / {{ summary.progress.mounts }}
          </div>
          <div class="line"><span>硬链接去重</span>{{ summary.progress.duplicates }}</div>
          <div class="line"><span>无法访问</span>{{ summary.progress.errors }} 项</div>
          <p v-if="summary.issues.length">以下显示前 {{ summary.issues.length }} 项</p>
          <div class="errors">
            <small v-for="e in summary.issues" :key="e">{{ e }}</small>
          </div>
        </template>
        <template v-if="overlay === 'detail' && selected">
          <h2 class="filename">{{ selected.name }}</h2>
          <div class="filepath">
            <p class="path">{{ selected.path }}</p>
            <button @click="copyPath(selected.path)" title="复制路径"><Copy /></button>
          </div>
          <div class="line"><span>占用空间</span>{{ size(selected.bytes) }}</div>
          <div class="line"><span>文件逻辑大小</span>{{ size(selected.logical) }}</div>
          <div class="line" v-if="selected.dir"><span>文件数量</span>{{ count(selected.files) }}</div>
          <p class="cacheNote" v-if="selected.cache">{{ selected.cache.name }} · {{ selected.cache.note }}</p>
          <div class="actions">
            <button v-if="selected.removable" class="danger" @click="trash(selected)" :disabled="moving">
              <Trash2 />移到废纸篓
            </button>
            <div class="spacer"></div>
            <button v-if="selected.dir" @click="navTo('tree', selected.id)">查看目录</button>
            <button class="primary" @click="reveal(selected)"><FolderOpen />在 Finder 中显示</button>
          </div>
        </template>
      </section>
    </div>
    <div v-if="error" class="veil" @click.self="error = ''">
      <section class="modal">
        <h2>操作未完成</h2>
        <p>{{ error }}</p>
        <div class="actions"><button class="primary" @click="error = ''">知道了</button></div>
      </section>
    </div>
    <div v-if="notice" class="toast">{{ notice }}</div>
  </div>
</template>
