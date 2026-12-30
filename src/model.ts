export type Mode = 'home' | 'tree' | 'large' | 'cache' | 'memory'
export interface Volume {
  home: string
  data: string
  total: number
  free: number
}
export interface Progress {
  files: number
  dirs: number
  bytes: number
  errors: number
  links: number
  mounts: number
  duplicates: number
  current: string
}
export interface Summary {
  directory: number
  root: string
  progress: Progress
  issues: string[]
  ms: number
  logical: number
  cache_bytes: number
  cache_count: number
  largest: number
}
export interface Item {
  id: number
  name: string
  path: string
  bytes: number
  logical: number
  files: number
  dir: boolean
  cache: { name: string; note: string } | null
  removable: boolean
}
export interface Page {
  rows: Item[]
  count: number
  crumbs: Item[]
  total: number
}
export const count = (n: number) => n.toLocaleString('zh-CN')
export function size(n: number) {
  const unit = Math.max(0, Math.min(5, Math.floor(Math.log10(Math.max(n, 1)) / 3)))
  return Number((n / 1000 ** unit).toFixed(unit ? 2 : 0)) + ' ' + ['B', 'KB', 'MB', 'GB', 'TB', 'PB'][unit]
}
export const colors = [
  '#585cef',
  '#2189de',
  '#17a79c',
  '#945ce1',
  '#ea8c37',
  '#d95681',
  '#4470cc',
  '#659d55',
  '#15869f',
  '#bd64c6',
  '#6776ae',
  '#c97969',
]
export const color = (i: number) => colors[i % colors.length]
