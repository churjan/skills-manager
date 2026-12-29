import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import Highlighter from "react-highlight-words"
import githubIcon from "@lobehub/icons-static-svg/icons/github.svg"
import { invoke, isTauri } from "@tauri-apps/api/core"
import { ChevronRight, LayoutGrid, Plus, RefreshCw, Search, Settings as SettingsIcon, Star, X } from "lucide-react"
import { Alert } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Kbd, KbdGroup } from "@/components/ui/kbd"
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible"
import { Empty, EmptyContent, EmptyDescription } from "@/components/ui/empty"
import { Sheet, SheetClose, SheetContent, SheetHeader, SheetTitle } from "@/components/ui/sheet"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { SkillViewMenu, type SkillView } from "@/components/SkillViewMenu"
import { Toggle } from "@/components/ui/toggle"
import { IconTooltip } from "@/components/ui/icon-tooltip"
import type { VersionAction } from "@/components/SkillProtection"
import { SkillDetail } from "@/pages/SkillDetail"
import { AgentIcon } from "@/components/AgentIcon"
import { RepositoryAvatar } from "@/components/RepositoryAvatar"
import { RepositoryRow } from "@/components/RepositoryRow"
import { SkillChangeTime } from "@/components/SkillChangeTime"
import { agentSource } from "@/lib/agentSources"
import { SkillUpdateBadge } from "@/components/SkillUpdateBadge"
import { isFavorite, migrateFavorites, readFavorites, saveFavorites, setFavoriteTargets } from "@/lib/favorites"
import { hasUnreadInstallation, isUnreadSkill, markSkillSeen, type SeenSkills } from "@/lib/newSkills"
import { useSkillClock } from "@/hooks/useSkillClock"
import { useSummaryQueue } from "@/hooks/useSummaryQueue"
import { SummaryBar, SummaryIndicator } from "@/components/SummaryBar"
import { groupSkillDirectories, hasUpdate, matches, type Inventory, type Skill, type SkillUpdate } from "@/lib/model"
import { AiSettings } from "@/pages/AiSettings"
import { InstallSkillsDialog } from "@/components/InstallSkillsDialog"
import { acceptRepositoryCorrections, findRepository, hydrateRepositoryLookups, retainRepositoryLookups, type RepositoryCorrection, type RepositoryLookupCache } from "@/lib/repositories"
import type { SettingsView } from "@/lib/aiModels"
import { compareSkills, readSkillSort, saveSkillSort, type SkillSort } from "@/lib/skillSort"
import { buildSkillList, repositorySlug } from "@/lib/skillGroups"
import { updateBatch, updateTargets } from "@/lib/batchUpdates"

const initial: Inventory = { skills: [], errors: [] }
const SEEN_KEY = "seen-new-skills"
const FAVORITES_ROOT = "__favorites__"
const VIEW_KEY = "skill-list-view"
const MAX_SOURCE_ICONS = 4

function readSeen(): SeenSkills {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(SEEN_KEY) ?? "{}")
    return value && typeof value === "object" ? value as SeenSkills : {}
  } catch { return {} }
}

function withoutItem<T>(set: Set<T>, item: T): Set<T> {
  if (!set.has(item)) return set
  const next = new Set(set)
  next.delete(item)
  return next
}

function filterByRoot<T extends { favorite: boolean; directories: Skill[] }>(groups: T[], root: string): T[] {
  if (root === FAVORITES_ROOT) return groups.filter(item => item.favorite)
  if (root) return groups.filter(item => item.directories.some(directory => directory.root === root))
  return groups
}

function skillSources(directories: Skill[]) {
  const labels = new Map(directories.map(({ label }) => [agentSource(label).name, label]))
  return [...labels].sort(([a], [b]) => Number(b === "Agents") - Number(a === "Agents") || a.localeCompare(b))
}

function SkillNameCell({ directories, repository, name, unread, children }: {
  directories: Skill[]
  repository: string | null
  name: React.ReactNode
  unread: boolean
  children: React.ReactNode
}) {
  const [hovered, setHovered] = useState(false)
  const sources = hovered ? skillSources(directories) : []
  const extraSources = sources.slice(MAX_SOURCE_ICONS)

  return <div className="skill-name-cell" onMouseLeave={() => setHovered(false)}>
    {unread && <span className="unread-dot" title="新安装，尚未查看" aria-label="新安装，尚未查看" />}
    {repository && <RepositoryAvatar owner={repository.split("/")[0]} fallback={<img src={githubIcon} alt="" />} />}
    <span className="skill-row-name" title={directories[0].name} onMouseEnter={() => setHovered(true)}>{name}</span>
    {hovered && <span className="flex shrink-0 items-center gap-[5px]">
      {sources.slice(0, MAX_SOURCE_ICONS).map(([source, label]) => (
        <IconTooltip key={source} label={source} side="top">
          <span role="img" aria-label={source}><AgentIcon label={label} className="size-[15px]" /></span>
        </IconTooltip>
      ))}
      {extraSources.length > 0 && (
        <IconTooltip label={extraSources.map(([source]) => source).join("、")} side="top">
          <span className="text-xs text-muted-foreground">+{extraSources.length}</span>
        </IconTooltip>
      )}
    </span>}
    {children}
  </div>
}

const filterToggleClass =
  "h-[32px] gap-[6px] border-border bg-white px-[10px] text-[12px] font-medium text-muted-foreground hover:bg-secondary hover:text-foreground data-pressed:bg-secondary data-pressed:text-foreground"

export function App() {
  const [report, setReport] = useState(initial)
  const now = useSkillClock(report.skills)
  const rememberRepository = useCallback((digest: string, url: string) => {
    setReport(current => ({ ...current, skills: current.skills.map(skill =>
      skill.digest === digest && !skill.repository ? { ...skill, repository: url } : skill
    ) }))
  }, [])
  const [busy, setBusy] = useState(true)
  const [spinning, setSpinning] = useState(false)
  const [query, setQuery] = useState("")
  const [searchKey, setSearchKey] = useState("")
  const searchRow = useRef<HTMLTableRowElement>(null)
  const [filterUpdate, setFilterUpdate] = useState(false)
  const [filterUnread, setFilterUnread] = useState(false)
  const [sortOrder, setSortOrder] = useState<SkillSort>(readSkillSort)
  const [view, setView] = useState<SkillView>(() => {
    try { return localStorage.getItem(VIEW_KEY) === "flat" ? "flat" : "repository" }
    catch { return "repository" }
  })
  const [expandedRepositories, setExpandedRepositories] = useState(() => new Set<string>())
  const [filteredCollapsed, setFilteredCollapsed] = useState(() => new Set<string>())
  const [root, setRoot] = useState("")
  const [selection, setSelection] = useState("")
  const [error, setError] = useState("")
  const lock = useRef(false)
  const search = useRef<HTMLInputElement>(null)
  const [showSettings, setShowSettings] = useState(false)
  const [targetVersion, setTargetVersion] = useState(0)
  const [showInstall, setShowInstall] = useState(false)
  const [configured, setConfigured] = useState(false)
  const [automatic, setAutomatic] = useState(false)
  const [aiError, setAiError] = useState("")
  const queue = useSummaryQueue(!automatic || !configured || busy || Boolean(aiError) || showSettings)
  const { summaries } = queue
  const repositoryPass = useRef(0)
  const [seen, setSeen] = useState(readSeen)
  const [favorites, setFavorites] = useState(readFavorites)
  const initialFavorites = useRef(favorites)
  useEffect(() => {
    if (favorites !== initialFavorites.current) saveFavorites(favorites)
  }, [favorites])
  const [updates, setUpdates] = useState<Record<string, SkillUpdate>>({})
  const updatePass = useRef(0)
  const [batchRunning, setBatchRunning] = useState(false)
  const [checking, setChecking] = useState(false)
  const [updatingLocks, setUpdatingLocks] = useState<Set<string>>(() => new Set())
  const [recentlyUpdated, setRecentlyUpdated] = useState<Set<string>>(() => new Set())
  const [updateNotice, setUpdateNotice] = useState<{ tone: "success" | "error"; message: string } | null>(null)
  const pendingSelectionLockRef = useRef<string | null>(null)
  const pendingSelectionTargetRef = useRef<string | null>(null)
  const recentUpdateTimersRef = useRef<Map<string, number>>(new Map())

  const clearRecentlyUpdated = useCallback(() => {
    for (const timer of recentUpdateTimersRef.current.values()) {
      window.clearTimeout(timer)
    }
    recentUpdateTimersRef.current.clear()
    setRecentlyUpdated(new Set())
  }, [])

  const markRecentlyUpdated = useCallback((lockName: string) => {
    const existing = recentUpdateTimersRef.current.get(lockName)
    if (existing !== undefined) window.clearTimeout(existing)
    setRecentlyUpdated(previous => new Set(previous).add(lockName))
    const timer = window.setTimeout(() => {
      recentUpdateTimersRef.current.delete(lockName)
      setRecentlyUpdated(previous => withoutItem(previous, lockName))
    }, 5000)
    recentUpdateTimersRef.current.set(lockName, timer)
  }, [])

  useEffect(() => {
    if (updateNotice?.tone !== "success") return
    const timer = window.setTimeout(() => setUpdateNotice(null), 4000)
    return () => window.clearTimeout(timer)
  }, [updateNotice])

  useEffect(() => {
    if (!filterUpdate) clearRecentlyUpdated()
  }, [filterUpdate, clearRecentlyUpdated])

  useEffect(() => clearRecentlyUpdated, [clearRecentlyUpdated])

  function switchSource(nextRoot: string) {
    if (nextRoot === root) return
    setRoot(nextRoot)
    setSearchKey("")
    setFilterUpdate(false)
    setFilterUnread(false)
    setFilteredCollapsed(new Set())
  }

  function openGroup(key: string, directories: Skill[]) {
    setSelection(key)
    let next = seen
    for (const { directory, installedAt } of directories) {
      if (installedAt !== null && isUnreadSkill(directory, installedAt, now, next)) {
        next = markSkillSeen(next, directory, installedAt, now)
      }
    }
    if (next === seen) return
    setSeen(next)
    try { localStorage.setItem(SEEN_KEY, JSON.stringify(next)) } catch { /* Keep the dot hidden for this session. */ }
  }

  async function checkRepositories(skills: Skill[]) {
    const pass = ++repositoryPass.current
    const corrections = await invoke<RepositoryCorrection[]>("reconcile_repositories").catch(() => [])
    if (pass !== repositoryPass.current) return
    if (corrections.length) {
      const correct = acceptRepositoryCorrections(corrections)
      skills = skills.map(correct)
      setReport(current => ({ ...current, skills: current.skills.map(correct) }))
    }
    const visited = new Set<string>()
    for (const skill of skills) {
      if (pass !== repositoryPass.current) break
      if (skill.repository || !skill.digest || visited.has(skill.digest)) continue
      visited.add(skill.digest)
      try {
        const result = await findRepository(skill.directory, skill.digest)
        if (pass !== repositoryPass.current) break
        if (result.status === "found") rememberRepository(skill.digest, result.url)
        if (result.status === "rateLimited") break
      } catch { /* Continue with other skills if this lookup fails. */ }
    }
  }

  function applySettings(settings: SettingsView, skills = report.skills, cache?: Record<string, string>) {
    setConfigured(settings.models.some(m => m.id === settings.activeModel))
    setAutomatic(settings.autoGenerate)
    if (settings.autoGenerate) queue.dispatch({ type: "sync", skills, cache })
    else queue.dispatch({ type: "reset" })
    setAiError("")
  }

  async function refresh(force = false) {
    if (lock.current) return
    lock.current = true
    ++repositoryPass.current
    setBusy(true)
    if (force) {
      setSpinning(true)
      setUpdateNotice(null)
      clearRecentlyUpdated()
    }
    setError("")
    try {
      if (!isTauri()) throw new Error("请在 桌面客户端中打开以扫描本机目录。")
      const next = await invoke<Inventory>("scan_skills")
      setFavorites(previous => migrateFavorites(previous, next.skills))
      if (!next.errors.length) retainRepositoryLookups(new Set(next.skills.map(skill => skill.digest)))
      setReport(next)
      if (pendingSelectionLockRef.current || pendingSelectionTargetRef.current) {
        const targetLock = pendingSelectionLockRef.current
        const targetPath = pendingSelectionTargetRef.current
        pendingSelectionLockRef.current = null
        pendingSelectionTargetRef.current = null
        const nextGroups = groupSkillDirectories([...next.skills].sort((a, b) => compareSkills(a, b, sortOrder)))
        const matched = nextGroups.find(([, directories]) =>
          (targetLock && directories.some(d => d.lockName === targetLock))
          || (targetPath && directories.some(d => d.target === targetPath)),
        )
        if (matched) {
          if (targetLock) openGroup(matched[0], matched[1])
          else setSelection(matched[0])
        }
      }
      setRoot(previous => previous === FAVORITES_ROOT || next.skills.some(s => s.root === previous) ? previous : "")
      const [cache, settings, lookups] = await Promise.allSettled([
        invoke<Record<string, string>>("load_summaries"),
        invoke<SettingsView>("ai_settings"),
        invoke<RepositoryLookupCache>("load_repository_lookups"),
      ])
      if (lookups.status === "fulfilled") hydrateRepositoryLookups(lookups.value)
      void checkRepositories(next.skills)
      const pass = ++updatePass.current
      setChecking(true)
      void invoke<{ updates: Record<string, SkillUpdate>; incomplete: boolean }>("check_skill_updates", { force })
        .then(result => {
          if (pass !== updatePass.current) return
          setUpdates(result.updates)
          if (force && result.incomplete) {
            setUpdateNotice({ tone: "error", message: "部分仓库未能检查，更新结果可能不完整，请稍后重试" })
          }
        })
        .catch(() => {
          if (force && pass === updatePass.current) setUpdateNotice({ tone: "error", message: "检查更新失败，请稍后重试" })
        })
        .finally(() => { if (pass === updatePass.current) setChecking(false) })
      if (settings.status === "fulfilled") applySettings(settings.value, next.skills, cache.status === "fulfilled" ? cache.value : undefined)
      else setAiError(String(settings.reason))
      if (cache.status === "rejected") setAiError(String(cache.reason))
    } catch (reason) {
      setError(String(reason))
    } finally {
      lock.current = false
      setBusy(false)
    }
  }

  useEffect(() => {
    void refresh()
    const onKey = (event: KeyboardEvent) => {
      if (document.querySelector('[role="dialog"]')) return
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") {
        event.preventDefault()
        search.current?.focus()
      }
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  }, [])

  const sources = useMemo(() => {
    const labels = new Map(report.skills.map(skill => [skill.root, skill.label]))
    return [...labels].sort(([a, x], [b, y]) =>
      Number(agentSource(y).name === "Agents") - Number(agentSource(x).name === "Agents")
      || x.localeCompare(y, "zh-CN") || a.localeCompare(b))
  }, [report.skills])

  const sortedSkills = useMemo(
    () => [...report.skills].sort((a, b) => compareSkills(a, b, sortOrder)),
    [report.skills, sortOrder],
  )

  const allGroups = useMemo(() => groupSkillDirectories(sortedSkills), [sortedSkills])

  const groupItems = useMemo(() => allGroups.map(([key, directories]) => {
    const [skill] = directories
    const unread = hasUnreadInstallation(directories, now, seen)
    const lockDirectory = directories.find(
      directory => directory.lockName && hasUpdate(updates[directory.lockName]),
    ) ?? directories.find(directory => Boolean(directory.lockName))
    const lockName = lockDirectory?.lockName ?? null
    const update = lockName ? updates[lockName] : undefined
    const updateAvailable = hasUpdate(update)
    const justUpdated = Boolean(lockName && recentlyUpdated.has(lockName))
    const updating = Boolean(lockName && updatingLocks.has(lockName))
    const favorite = isFavorite(favorites, directories)
    const description = (automatic ? summaries[skill.digest]?.trim() : undefined) || skill.description.trim() || "暂无描述"
    return {
      key,
      skill,
      directories,
      repository: repositorySlug(directories),
      lockName,
      update,
      unread,
      hasUpdate: updateAvailable,
      justUpdated,
      updating,
      favorite,
      description,
      lockDirectory,
    }
  }), [allGroups, now, seen, updates, recentlyUpdated, updatingLocks, favorites, automatic, summaries])

  const searchWords = useMemo(() => query.toLowerCase().match(/\S+/g) ?? [], [query])
  const searching = searchWords.length > 0
  const queryMatchedGroups = useMemo(() => {
    if (!searching) return groupItems
    return groupItems.filter(item => item.directories.some(directory =>
      matches(directory, searchWords, automatic ? summaries[directory.digest] : undefined, item.repository ?? ""),
    ))
  }, [groupItems, searching, searchWords, automatic, summaries])

  function highlight(text: string) {
    return searching ? <Highlighter autoEscape searchWords={searchWords} textToHighlight={text} /> : text
  }

  const dirBaseGroups = useMemo(() => queryMatchedGroups.filter(item => {
    if (!filterUpdate && !filterUnread) return true
    return (filterUpdate && (item.hasUpdate || item.justUpdated)) || (filterUnread && item.unread)
  }), [queryMatchedGroups, filterUpdate, filterUnread])

  const statusBaseGroups = useMemo(() => filterByRoot(queryMatchedGroups, root), [queryMatchedGroups, root])

  const statusUpdateCount = useMemo(() => statusBaseGroups.filter(item => item.hasUpdate).length, [statusBaseGroups])
  const statusUnreadCount = useMemo(() => statusBaseGroups.filter(item => item.unread).length, [statusBaseGroups])
  const favoriteCount = useMemo(() => queryMatchedGroups.filter(item => item.favorite).length, [queryMatchedGroups])

  const sourceCounts = useMemo(() => {
    const counts = new Map<string, number>()
    for (const [path] of sources) counts.set(path, 0)
    for (const item of queryMatchedGroups) {
      const seenRoots = new Set(item.directories.map(directory => directory.root))
      for (const path of seenRoots) counts.set(path, (counts.get(path) ?? 0) + 1)
    }
    return counts
  }, [sources, queryMatchedGroups])

  const visibleGroups = useMemo(() => filterByRoot(dirBaseGroups, root), [dirBaseGroups, root])
  const targets = useMemo(() => updateTargets(visibleGroups.filter(item =>
    !root || root === FAVORITES_ROOT || item.directories.some(d => d.root === root && d.lockName === item.lockName)
  )), [visibleGroups, root])

  // Search temporarily flattens results without touching either set of folds.
  const grouped = view === "repository" && !searching
  const filtering = filterUpdate || filterUnread || root === FAVORITES_ROOT
  const exceptions = filtering ? filteredCollapsed : expandedRepositories
  const { rows, skills: visibleSkills } = useMemo(
    () => buildSkillList(visibleGroups, grouped, exceptions, sortOrder, filtering),
    [visibleGroups, grouped, exceptions, sortOrder, filtering],
  )

  function toggleRepository(repository: string) {
    const slug = repository.toLowerCase()
    const setExceptions = filtering ? setFilteredCollapsed : setExpandedRepositories
    setExceptions(previous => previous.has(slug) ? withoutItem(previous, slug) : new Set(previous).add(slug))
    setSearchKey("")
  }

  // Enter defaults to the first match. Only arrow navigation highlights a row.
  const searchIndex = searching && visibleSkills.length
    ? Math.max(0, visibleSkills.findIndex(item => item.key === searchKey))
    : -1
  const searchResult = visibleSkills[searchIndex]

  useEffect(() => {
    searchRow.current?.scrollIntoView({ block: "nearest" })
  }, [query, searchIndex, searchResult?.key])

  function changeQuery(value: string) {
    setQuery(value)
    setSearchKey("")
  }

  function handleSearchKey(event: React.KeyboardEvent<HTMLInputElement | HTMLTableRowElement>, index = searchIndex) {
    if (event.defaultPrevented || event.target !== event.currentTarget || event.nativeEvent.isComposing
      || event.keyCode === 229 || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return
    // A fast Escape can reach the search input before the sheet takes focus.
    if (document.querySelector('[role="dialog"]')) {
      if (event.key === "Escape") event.preventDefault()
      return
    }
    if (event.key === "Escape" && query) {
      event.preventDefault()
      changeQuery("")
      search.current?.focus()
      return
    }
    if (!searchResult) return
    if (event.key === "Enter") {
      event.preventDefault()
      openGroup(searchResult.key, searchResult.directories)
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault()
      const next = visibleSkills[index + (event.key === "ArrowDown" ? 1 : -1)]
      setSearchKey((next ?? visibleSkills[index]).key)
      search.current?.focus()
    }
  }

  const activeGroup = selection ? allGroups.find(([key]) => key === selection) : undefined
  const activeDirectories = activeGroup?.[1]
  const activeRoot = root && root !== FAVORITES_ROOT ? root : ""
  const selectedSkill = activeDirectories
    ? ((activeRoot ? activeDirectories.find(directory =>
      directory.root === activeRoot && hasUpdate(directory.lockName ? updates[directory.lockName] : undefined)
    ) : undefined)
      ?? (activeRoot ? activeDirectories.find(directory => directory.root === activeRoot) : undefined)
      ?? activeDirectories.find(directory => hasUpdate(directory.lockName ? updates[directory.lockName] : undefined))
      ?? activeDirectories.find(directory => directory.lockName && !directory.linked)
      ?? activeDirectories.find(directory => !directory.linked)
      ?? activeDirectories[0])
    : undefined
  const selectedLockName = selectedSkill?.lockName
  const selectedUpdate = selectedLockName ? updates[selectedLockName] : undefined
  const changingVersion = Boolean(selectedLockName && updatingLocks.has(selectedLockName))

  async function updateAll() {
    if (lock.current || checking || updatingLocks.size || !targets.size) return
    lock.current = true
    setBatchRunning(true)
    setUpdateNotice(null)
    try {
      const result = await updateBatch(targets, name => setUpdatingLocks(new Set([name])))
      for (const name of result.updated) markRecentlyUpdated(name)
      setUpdates(previous => {
        const next = { ...previous }
        for (const name of result.updated) next[name] = { status: "latest" }
        return next
      })
      setUpdateNotice({ tone: result.failed.length ? "error" : "success", message: result.message })
    } finally {
      setUpdatingLocks(new Set())
      setBatchRunning(false)
      lock.current = false
      await refresh()
    }
  }

  async function changeVersion(lockName: string, skillName: string, action: VersionAction) {
    if (updatingLocks.has(lockName) || lock.current) throw new Error("请等待当前操作完成")
    const rollback = action.type === "rollback"
    setUpdatingLocks(previous => new Set(previous).add(lockName))
    setUpdateNotice(null)
    pendingSelectionLockRef.current = lockName
    try {
      if (rollback) {
        await invoke("rollback_skill", { name: lockName, revision: action.revision })
        setRecentlyUpdated(previous => withoutItem(previous, lockName))
      } else {
        await invoke("update_skill", { name: lockName, revision: action.revision, confirmModified: action.confirmModified })
        markRecentlyUpdated(lockName)
      }
      ++updatePass.current
      setChecking(false)
      setUpdates(previous => {
        const next = { ...previous }
        if (rollback) delete next[lockName]
        else next[lockName] = { status: "latest" }
        return next
      })
      setUpdateNotice({ tone: "success", message: skillName + (rollback ? " 已回滚到更新前的版本" : " 已更新，原版本已备份") })
      await refresh(false)
    } catch (reason) {
      pendingSelectionLockRef.current = null
      throw reason
    } finally {
      setUpdatingLocks(previous => withoutItem(previous, lockName))
    }
  }

  async function handleRemoveLink(directory: string, sourceName: string) {
    await invoke("remove_skill_link", { directory })
    if (selectedSkill) pendingSelectionTargetRef.current = selectedSkill.target
    setUpdateNotice({ tone: "success", message: `已移除 ${sourceName} 软链接（实际目录已保留）` })
    await refresh(false)
  }

  function handleInstalled(names: string[]) {
    setShowInstall(false)
    setRoot("")
    setFilterUpdate(false)
    setFilterUnread(false)
    changeQuery("")
    setUpdateNotice({ tone: "success", message: names.length === 1 ? `已安装 ${names[0]}` : `已安装 ${names.length} 个技能` })
    void refresh()
  }

  async function handleDeleteTargets(skillName: string, targetPaths: string[], deletingAll: boolean) {
    const result = await invoke<{ removedLinks: number; recycledDirs: number }>("delete_skill", { targets: targetPaths })
    setFavorites(previous => setFavoriteTargets(previous, targetPaths, false))
    if (deletingAll) {
      setSelection("")
    } else if (selectedSkill) {
      pendingSelectionTargetRef.current = selectedSkill.target
    }
    setUpdateNotice({
      tone: "success",
      message: `已将 ${skillName} 移入 系统回收站${result.removedLinks > 0 ? `，并移除 ${result.removedLinks} 个软链接` : ""}`,
    })
    await refresh(false)
  }

  const sourceLabel = sources.find(([path]) => path === root)?.[1]
  const sourceName = root === FAVORITES_ROOT ? "收藏" : sourceLabel ? agentSource(sourceLabel).name : "全部"
  const errors = [...(error ? [error] : []), ...report.errors]
  const hasFilters = Boolean(query.trim() || root || filterUpdate || filterUnread)

  return <main className="app-shell">
    <nav className="rail" aria-label="按目录浏览">
      <div className="rail-sources">
        <IconTooltip label={`全部 (${queryMatchedGroups.length})`} side="right">
          <Button
            variant="ghost"
            size="icon"
            aria-label="浏览全部技能"
            aria-current={root === "" ? "page" : undefined}
            onClick={() => switchSource("")}
          >
            <LayoutGrid />
          </Button>
        </IconTooltip>
        {sources.map(([path, label]) => {
          const name = agentSource(label).name
          return <IconTooltip key={path} label={`${name} (${sourceCounts.get(path) ?? 0})`} side="right">
            <Button
              variant="ghost"
              size="icon"
              aria-label={"浏览 " + name}
              aria-description={path}
              aria-current={root === path ? "page" : undefined}
              onClick={() => switchSource(path)}
            >
              <AgentIcon label={label} />
            </Button>
          </IconTooltip>
        })}
        <span className="rail-divider" role="separator" aria-hidden="true" />
        <IconTooltip label={`收藏 (${favoriteCount})`} side="right">
          <Button
            variant="ghost"
            size="icon"
            aria-label="浏览收藏的技能"
            aria-current={root === FAVORITES_ROOT ? "page" : undefined}
            onClick={() => switchSource(FAVORITES_ROOT)}
          >
            <Star className={root === FAVORITES_ROOT ? "rail-star-active" : undefined} />
          </Button>
        </IconTooltip>
      </div>
      <IconTooltip label="设置" side="right">
        <Button variant="ghost" size="icon" aria-label="设置" disabled={batchRunning} onClick={() => setShowSettings(true)}>
          <SettingsIcon />
        </Button>
      </IconTooltip>
    </nav>

    <section aria-label="技能一览表" className="main-table-pane">
      <div className="table-topbar">
        <div className="topbar-heading">
          <h1 className="topbar-title" title={sourceName}>{sourceName}</h1>
          <span className="topbar-count">{visibleGroups.length}</span>
          {filterUpdate && (batchRunning || [...targets.values()].includes("auto")) && (
            <Button size="xs" variant="outline" className="shrink-0"
              title="仅更新当前筛选范围内的技能，跳过本地修改和需手动更新的技能"
              disabled={busy || checking || batchRunning || updatingLocks.size > 0}
              onClick={() => void updateAll()}>
              {batchRunning ? "更新中…" : "全部更新"}
            </Button>
          )}
        </div>

        <div className="topbar-controls">
          <div className="topbar-search">
            <Search />
            <Input
              ref={search}
              type="search"
              aria-label="搜索技能名称、介绍、仓库、路径或目录"
              aria-controls={visibleGroups.length ? "skill-results" : undefined}
              aria-activedescendant={searchResult?.key === searchKey ? `skill-result-${searchIndex}` : undefined}
              aria-describedby={searching ? "search-shortcuts" : undefined}
              title="搜索技能名称、介绍、仓库、路径或目录 (Ctrl+F / ⌘F)"
              placeholder="搜索技能"
              value={query}
              onChange={event => changeQuery(event.target.value)}
              onKeyDown={handleSearchKey}
            />
          </div>

          <Button className="h-[32px] gap-[5px] px-[11px] text-[12px]" disabled={busy || batchRunning} onClick={() => setShowInstall(true)}>
            <Plus />安装技能
          </Button>
          <IconTooltip label="重新扫描并检查更新" side="bottom">
            <Button
              variant="outline"
              size="icon"
              disabled={busy || batchRunning || (spinning && checking)}
              aria-label="重新扫描并检查更新"
              className="topbar-refresh-btn disabled:opacity-100"
              onClick={() => void refresh(true)}
            >
              <RefreshCw
                className={spinning ? "refresh-spin" : ""}
                onAnimationIteration={() => { if (!busy && !checking) setSpinning(false) }}
              />
            </Button>
          </IconTooltip>

          {(filterUpdate || statusUpdateCount > 0) && (
            <Toggle
              size="sm"
              variant="outline"
              className={filterToggleClass}
              data-tone="update"
              title="查看有上游更新的技能"
              pressed={filterUpdate}
              onPressedChange={value => { setFilterUpdate(value); setFilteredCollapsed(new Set()) }}
            >
              <span>更新</span>
              <Badge variant="secondary" className="h-[16px] px-[6px] font-mono text-[12px] tabular-nums">{statusUpdateCount}</Badge>
            </Toggle>
          )}

          {(filterUnread || statusUnreadCount > 0) && (
            <Toggle
              size="sm"
              variant="outline"
              className={filterToggleClass}
              data-tone="unread"
              title="查看 72 小时内新安装且尚未打开的技能"
              pressed={filterUnread}
              onPressedChange={value => { setFilterUnread(value); setFilteredCollapsed(new Set()) }}
            >
              <span>新装</span>
              <Badge variant="secondary" className="h-[16px] px-[6px] font-mono text-[12px] tabular-nums">{statusUnreadCount}</Badge>
            </Toggle>
          )}

          <SkillViewMenu
            sortOrder={sortOrder}
            view={view}
            searching={searching}
            onSortChange={order => {
              setSortOrder(order)
              saveSkillSort(order)
            }}
            onViewChange={value => {
              setView(value)
              try { localStorage.setItem(VIEW_KEY, value) } catch { /* Session only. */ }
            }}
          />
        </div>
      </div>
      {updateNotice && (
        <Alert
          variant={updateNotice.tone === "error" ? "warning" : "success"}
          role="status"
          data-tone={updateNotice.tone}
          className="shrink-0 rounded-none border-0 border-b px-[16px] py-[8px] text-[12px]"
        >
          <div className="flex items-center justify-between gap-3">
            <span>{updateNotice.message}</span>
            <Button variant="ghost" size="xs" className="h-auto shrink-0 p-0 text-inherit hover:bg-transparent hover:opacity-75" onClick={() => setUpdateNotice(null)}>收起</Button>
          </div>
        </Alert>
      )}
      {(errors.length > 0 || aiError) && (
        <div className="shrink-0 border-b border-border bg-muted px-[16px] py-[8px]">
          {errors.length > 0 && (
            <Alert className="border-0 bg-transparent p-0 text-warning-foreground">
              <Collapsible>
                <CollapsibleTrigger render={<Button variant="ghost" size="sm" className="justify-start text-inherit hover:bg-black/5" />}>
                  <ChevronRight data-icon="inline-start" className="group-aria-expanded/button:rotate-90" />
                  {error ? "扫描失败" : "部分目录未能读取"}（{errors.length}）
                </CollapsibleTrigger>
                <CollapsibleContent><ul className="max-h-[100px] overflow-auto text-[13px] [overflow-wrap:anywhere]">{errors.map((message, i) => <li key={i}>{message}</li>)}</ul></CollapsibleContent>
              </Collapsible>
            </Alert>
          )}
          {aiError && (
            <Alert className="border-0 bg-transparent p-0 text-warning-foreground">
              <span className="text-[13px]">AI 简介：{aiError}</span>
            </Alert>
          )}
        </div>
      )}

      <div className="skill-list flex flex-col">
        {visibleGroups.length > 0 ? (
          <Table id="skill-results" data-grouped={grouped || undefined} className="min-w-[560px] text-left">
            <TableHeader>
              <TableRow className="hover:bg-transparent">
                <TableHead className="w-[320px] max-w-[350px]">技能名称</TableHead>
                <TableHead className="min-w-[200px]">技能介绍</TableHead>
                <TableHead className="w-[144px] text-right">本地变更</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {rows.map(row => {
                if (row.type === "repository") {
                  return <RepositoryRow
                    key={row.repository.toLowerCase()}
                    repository={row.repository}
                    expanded={row.expanded}
                    items={row.items}
                    searchWords={searchWords}
                    now={now}
                    onToggle={toggleRepository}
                  />
                }
                const { item, index, nested } = row
                return <TableRow
                  key={item.key}
                  id={`skill-result-${index}`}
                  ref={index === searchIndex ? searchRow : undefined}
                  data-search-active={item.key === searchKey || undefined}
                  tabIndex={0}
                  className="group/row h-[46px] cursor-pointer border-list-divider hover:bg-muted focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring data-[selected=true]:bg-secondary"
                  data-selected={selection === item.key || undefined}
                  data-nested={nested || undefined}
                  onClick={() => openGroup(item.key, item.directories)}
                  onKeyDown={event => {
                    if (event.target !== event.currentTarget) return
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault()
                      openGroup(item.key, item.directories)
                    } else handleSearchKey(event, index)
                  }}
                >
                  <TableCell className="max-w-0 px-[16px] py-[10px]">
                    <SkillNameCell
                      directories={item.directories}
                      repository={nested ? null : item.repository}
                      name={highlight(item.skill.name)}
                      unread={item.unread}
                    >
                      {item.skill.version && <span className="skill-row-version">v{item.skill.version}</span>}
                      <SkillUpdateBadge update={item.update} justUpdated={item.justUpdated} updating={item.updating} />
                      <IconTooltip label={item.favorite ? "取消收藏" : "收藏"} side="top">
                        <Toggle
                          size="sm"
                          className="size-[22px] min-w-0 shrink-0 rounded-[5px] p-0 text-zinc-400 opacity-0 transition-opacity group-hover/row:opacity-100 group-focus-within/row:opacity-100 focus-visible:opacity-100 data-pressed:opacity-100 hover:bg-secondary hover:text-foreground data-pressed:bg-transparent data-pressed:text-amber-600 data-pressed:[&_svg]:fill-amber-500 data-pressed:hover:bg-amber-50 data-pressed:hover:text-amber-700 [&_svg]:size-[14px]"
                          pressed={item.favorite}
                          onPressedChange={pressed => {
                            const targets = item.directories.map(directory => directory.target)
                            setFavorites(previous => setFavoriteTargets(previous, targets, pressed))
                          }}
                          aria-label={(item.favorite ? "取消收藏 " : "收藏 ") + item.skill.name}
                          onClick={event => event.stopPropagation()}
                          onKeyDown={event => {
                            if (event.key === "Enter" || event.key === " ") {
                              event.stopPropagation()
                            }
                          }}
                        >
                          <Star />
                        </Toggle>
                      </IconTooltip>
                    </SkillNameCell>
                  </TableCell>
                  <TableCell className="col-desc px-[16px] py-[10px] text-[13px] whitespace-normal">
                    <SummaryIndicator
                      active={queue.activeDigest === item.skill.digest}
                      error={queue.failures.get(item.skill.digest)}
                    >
                      <p className="skill-row-desc" title={item.description}>{highlight(item.description)}</p>
                    </SummaryIndicator>
                  </TableCell>
                  <TableCell className="col-time px-[16px] py-[10px] text-right text-[13px]">
                    <SkillChangeTime directories={item.directories} tracked={item.lockDirectory} now={now} />
                  </TableCell>
                </TableRow>
              })}
            </TableBody>
          </Table>
        ) : (
          <Empty className="flex-1 gap-[10px] rounded-none px-[20px] py-[36px]">
            <EmptyDescription className="text-sm">
              {busy && !report.skills.length
                ? "正在读取本地 Skills…"
                : root === FAVORITES_ROOT && !query.trim() && !filterUpdate && !filterUnread
                  ? "暂无收藏的 Skill"
                  : hasFilters
                    ? "没有匹配的 Skill"
                    : error
                      ? "无法加载技能清单"
                      : "在已扫描范围内未发现 Skill"}
            </EmptyDescription>
            {hasFilters && (
              <EmptyContent>
                <Button variant="outline" size="sm" onClick={() => { changeQuery(""); setRoot(""); setFilterUpdate(false); setFilterUnread(false) }}>
                  重置筛选
                </Button>
              </EmptyContent>
            )}
          </Empty>
        )}
      </div>
      {searching && (
        <div id="search-shortcuts" className="search-shortcuts">
          {searchResult && <>
            <span><KbdGroup><Kbd>↑</Kbd><Kbd>↓</Kbd></KbdGroup>选择</span>
            <span><Kbd>Enter</Kbd>查看详情</span>
          </>}
          <span><Kbd>Esc</Kbd>清空搜索</span>
        </div>
      )}
      {automatic && configured && !aiError && queue.total > 0 && <SummaryBar queue={queue} />}
    </section>

    <Sheet open={Boolean(selectedSkill && activeDirectories)} onOpenChange={(isOpen, event) => {
      if (changingVersion) event.cancel()
      else if (!isOpen) setSelection("")
    }}>
      <SheetContent
        side="right"
        showCloseButton={false}
        className="w-[min(680px,100vw)]! gap-0 bg-background sm:max-w-none!"
      >
          <SheetHeader className="flex-row items-center justify-between gap-3 border-b border-border bg-muted px-[20px] py-[10px]">
            <SheetTitle className="text-sm font-medium text-muted-foreground">Skill 详情</SheetTitle>
            <SheetClose render={<Button variant="ghost" size="icon-sm" disabled={changingVersion} aria-label="关闭详情" />}>
              <X />
            </SheetClose>
          </SheetHeader>
          {selectedSkill && activeDirectories && (
            <SkillDetail
              key={selectedSkill.directory + selectedSkill.target}
              skill={selectedSkill}
              directories={activeDirectories}
              description={selectedSkill.description}
              aiSummary={automatic ? summaries[selectedSkill.digest]?.trim() : undefined}
              update={selectedUpdate}
              updating={changingVersion || batchRunning}
              onChangeVersion={selectedLockName ? action => changeVersion(selectedLockName, selectedSkill.name, action) : undefined}
              onRemoveLink={handleRemoveLink}
              onDeleteTargets={(targets, deletingAll) => handleDeleteTargets(selectedSkill.name, targets, deletingAll)}
              repositoryLookupReady={!busy}
              rememberRepository={rememberRepository}
            />
          )}
      </SheetContent>
    </Sheet>

    {showInstall && <InstallSkillsDialog
      manage={() => setShowSettings(true)} targetVersion={targetVersion} managing={showSettings}
      close={() => setShowInstall(false)}
      installed={handleInstalled}
    />}
    {showSettings && <AiSettings startOnAgents={showInstall} agentsSaved={() => {
      setTargetVersion(v => v + 1)
      setShowSettings(false)
      void refresh()
    }} close={() => setShowSettings(false)} changed={applySettings} saved={applySettings} />}
  </main>
}
