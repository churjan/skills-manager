export type InstallSource = "online" | "github" | "local"

export interface InstallCandidate {
  id: string
  name: string
  description: string
  repo: string
  path: string
  installed: boolean
}

export interface InstallListing {
  repo: string
  branch: string
  branches: string[]
  skills: InstallCandidate[]
  pinned: boolean
}

export const MAX_INSTALL_COUNT = 100

export interface InstallTarget {
  label: string
  previousLabel?: string
  path: string
  shared: boolean
  enabled: boolean
  detected: boolean
  custom: boolean
  name?: string | null
  usesShared?: boolean
}

export function installTargets(targets: readonly InstallTarget[]) {
  return targets.filter(t => t.shared || t.enabled).sort((a, b) =>
    Number(!!b.shared) - Number(!!a.shared) || Number(!!b.detected) - Number(!!a.detected))
}

export function installLinks(targets: readonly InstallTarget[], selected: readonly string[]) {
  const optional = new Set(installTargets(targets).filter(t => !t.shared && !t.usesShared).map(t => t.label))
  return [...new Set(selected)].filter(label => optional.has(label))
}

const LINKS_KEY = "skills-manager:install-links"
export function lastLinks(targets: readonly InstallTarget[]) {
  try {
    const saved = JSON.parse(localStorage.getItem(LINKS_KEY) ?? "[]")
    if (!Array.isArray(saved)) return []
    const renamed = new Map<string, string>()
    for (const t of targets) {
      if (t.previousLabel) renamed.set(t.previousLabel, t.label)
    }
    return installLinks(targets, saved.map(label => renamed.get(label) ?? label))
  } catch { return [] }
}

export function rememberLinks(labels: string[]) {
  try { localStorage.setItem(LINKS_KEY, JSON.stringify(labels)) } catch { /* Session only */ }
}

export function refreshAgents(previous: InstallTarget[], fresh: InstallTarget[]) {
  const before = new Map(previous.map(t => [t.label, t]))
  return [...fresh.filter(t => !t.custom).map(t => {
    const old = before.get(t.label)
    if (!old) return t
    return { ...t, enabled: old.enabled }
  }), ...previous.filter(t => t.custom)]
}

// Route pasted addresses and commands to the repository parser. Never send them
// (or local paths) to the public keyword search endpoint.
export function isRepositoryInput(input: string) {
  const text = input.trim()
  return /^(?:npx(?:\.cmd)?\b|[\w+.-]+:\/\/|git@|(?:www\.)?(?:github\.com|skills\.sh)\/)/i.test(text)
    || /^[\w.-]+\/[\w.-]+(?:@[^\s]+)?$/.test(text)
}

export function sourceError(kind: InstallSource, input: string) {
  if (kind === "local") return ""
  if (/[\r\n\0]/.test(input)) return "一次只能输入一个仓库地址或安装命令。"
  if (/^(?:[a-z]:[\\/]|[~.]?[\\/]|\\\\)/i.test(input)) return "请在「本地导入」中选择文件夹或 ZIP 文件。"
  if (/^npx(?:\.cmd)?\b/i.test(input)) {
    if (!/^npx(?:\.cmd)?\s+skills(?:@[\w.-]+)?\s+add\s+\S+/i.test(input) || /[&|;<>$\\\x60]/.test(input)) {
      return "只支持单条 npx skills add 安装命令。"
    }
  }
  if (kind === "online" && input.length > 100) return "搜索词不能超过 100 个字符。"
  return ""
}

// Folder names can collide across repositories (including case-only differences
// on Windows). Bulk selection must not choose an arbitrary source for a name.
export function installSelection(skills: InstallCandidate[], checked: ReadonlySet<string>) {
  const counts = new Map<string, number>()
  const names = new Set<string>()
  const selected: string[] = []
  for (const { id, installed, name } of skills) {
    const key = name.toLowerCase()
    counts.set(key, (counts.get(key) ?? 0) + 1)
    if (!installed && checked.has(id) && !names.has(key)) {
      selected.push(id)
      names.add(key)
    }
  }
  const duplicateNames = new Set([...counts].filter(([, n]) => n > 1).map(([name]) => name))
  const unique = skills.filter(item => !item.installed && !duplicateNames.has(item.name.toLowerCase()))
  const all = unique.every(item => checked.has(item.id))
  const bulk = all ? [] : [...new Set([...selected, ...unique.map(item => item.id)])]
  function blocked(item: InstallCandidate) {
    if (item.installed) return "已安装"
    if (names.has(item.name.toLowerCase()) && !selected.includes(item.id)) return "已选同名技能"
    return ""
  }
  return { selected, duplicateNames, all, bulk, blocked }
}
