import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { AlertTriangle, Check, ChevronRight, Copy, FileText, FolderOpen, Trash2, Unlink } from "lucide-react"
import Markdown from "react-markdown"
import remarkGfm from "remark-gfm"
import githubIcon from "@lobehub/icons-static-svg/icons/github.svg"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Spinner } from "@/components/ui/spinner"
import { DeleteSkillDialog } from "@/components/DeleteSkillDialog"
import { AgentIcon } from "@/components/AgentIcon"
import { RepositoryAvatar } from "@/components/RepositoryAvatar"
import { SkillTypeBadge } from "@/components/SkillTypeBadge"
import { agentSource } from "@/lib/agentSources"
import { repositorySlug } from "@/lib/skillGroups"
import type { Skill, SkillUpdate } from "@/lib/model"
import { findRepository, useRepositoryLookup } from "@/lib/repositories"

function PathRow({
  source,
  label,
  path,
  linked = false,
  hasLinks = false,
  open,
  removeLink,
  busy = false,
  report,
}: {
  source?: string
  label?: string
  path: string
  linked?: boolean
  hasLinks?: boolean
  open?: () => void
  removeLink?: () => Promise<void>
  busy?: boolean
  report: (message: string) => void
}) {
  const [copied, setCopied] = useState(false)
  const [confirmingUnlink, setConfirmingUnlink] = useState(false)
  const type = linked ? "软链接" : "实际目录"
  const copyLabel = source ? `${source} · ${type}` : type
  async function copy() {
    try {
      await navigator.clipboard.writeText(path)
      setCopied(true)
    } catch (error) {
      report("复制失败：" + String(error))
    }
  }
  async function confirmUnlink() {
    if (!removeLink) return
    try {
      await removeLink()
    } finally {
      setConfirmingUnlink(false)
    }
  }
  return <div className="directory-row" data-connection={linked ? "link" : hasLinks ? "target" : undefined}>
    {hasLinks && <><ChevronRight className="directory-connector-tip" aria-hidden="true" /><span className="sr-only">上方软链接指向</span></>}
    {source && <span className="directory-source" title={source}>
      {label && <AgentIcon label={label} />}
      <span className="truncate">{source}</span>
    </span>}
    <SkillTypeBadge className="directory-type" linked={linked} />
    <code className={linked ? "directory-path" : "directory-path directory-path-actual"} title={path}>{path}</code>
    {confirmingUnlink ? <>
      <Button size="xs" variant="destructive" disabled={busy} onClick={() => void confirmUnlink()}>确认移除</Button>
      <Button size="xs" variant="ghost" disabled={busy} onClick={() => setConfirmingUnlink(false)}>取消</Button>
    </> : <>
      <Button className="directory-copy" variant="ghost" size="icon-sm" onClick={copy} onBlur={() => setCopied(false)}
        aria-label={copied ? "已复制" : "复制 " + copyLabel} title={copied ? "已复制" : "复制 " + copyLabel}>
        {copied ? <Check /> : <Copy />}
      </Button>
      {linked && removeLink && <Button className="directory-unlink" variant="ghost" size="icon-sm" disabled={busy}
        onClick={() => setConfirmingUnlink(true)}
        aria-label={"移除 " + copyLabel} title="移除此软链接（保留实际目录）">
        <Unlink />
      </Button>}
      {open && <Button className="directory-open" variant="outline" size="sm" onClick={open}
        aria-label="打开实际目录" title="打开实际目录"><FolderOpen data-icon="inline-start" /><span>打开实际目录</span></Button>}
    </>}
  </div>
}

export function SkillDetail({
  skill,
  directories,
  description,
  aiSummary,
  update,
  updating = false,
  justUpdated = false,
  onUpdate,
  onRemoveLink,
  onDeleteTargets,
  repositoryLookupReady,
  rememberRepository,
}: {
  skill: Skill
  directories: Skill[]
  description: string
  repositoryLookupReady: boolean
  update?: SkillUpdate
  updating?: boolean
  justUpdated?: boolean
  onUpdate?: () => Promise<void>
  onRemoveLink?: (directory: string, sourceName: string) => Promise<void>
  onDeleteTargets?: (targets: string[], deletingAll: boolean) => Promise<void>
  aiSummary?: string
  rememberRepository: (digest: string, url: string) => void
}) {
  const [error, setError] = useState("")
  const [copiedCmd, setCopiedCmd] = useState(false)
  const [linkBusy, setLinkBusy] = useState(false)
  const [deleteDialogOpen, setDeleteDialogOpen] = useState(false)
  const lookup = useRepositoryLookup(skill.digest)
  const repository = skill.repository || (lookup.status === "found" ? lookup.url : undefined)
  const [now, setNow] = useState(Date.now)
  const retryAt = "retryAt" in lookup ? lookup.retryAt * 1000 : 0
  useEffect(() => {
    setNow(Date.now())
    if (!retryAt || retryAt <= Date.now()) return
    const timer = window.setTimeout(() => setNow(Date.now()), Math.min(retryAt - Date.now() + 50, 2_147_483_647))
    return () => window.clearTimeout(timer)
  }, [retryAt])
  const limited = lookup.status === "rateLimited" && retryAt > now
  const querying = lookup.status === "loading"

  async function lookupRepository(force = false) {
    const result = await findRepository(skill.directory, skill.digest, force)
    if (result.status === "found") rememberRepository(skill.digest, result.url)
  }
  useEffect(() => {
    if (!repositoryLookupReady || limited || repository || !skill.digest) return
    const timer = window.setTimeout(() => {
      void findRepository(skill.directory, skill.digest).then(result => {
        if (result.status === "found") rememberRepository(skill.digest, result.url)
      })
    }, 350)
    return () => window.clearTimeout(timer)
  }, [repositoryLookupReady, limited, skill.directory, skill.digest, repository, rememberRepository])
  async function open(directory: string) {
    try {
      setError("")
      await invoke("open_directory", { directory })
    } catch (reason) {
      setError("无法打开目录：" + String(reason))
    }
  }
  async function copyUpdateCommand(command: string) {
    try {
      setError("")
      await navigator.clipboard.writeText(command)
      setCopiedCmd(true)
      window.setTimeout(() => setCopiedCmd(false), 2000)
    } catch (reason) {
      setError("复制失败：" + String(reason))
    }
  }
  async function openChanges() {
    if (!skill.lockName) return
    try {
      setError("")
      await invoke("open_skill_changes", { name: skill.lockName })
    } catch (reason) {
      setError("无法打开上游改动：" + String(reason))
    }
  }
  const multiple = directories.length > 1
  const sources = !skill.repository && repository ? [...directories, { repository }] : directories
  const owner = repositorySlug(sources)?.split("/")[0]
  const sourceIcon = multiple ? null : <AgentIcon label={skill.label} className="size-full" />
  const targets = new Map<string, Skill[]>()
  for (const directory of directories) {
    const group = targets.get(directory.target)
    if (group) group.push(directory)
    else targets.set(directory.target, [directory])
  }
  const actualSkillDir = (directories.find(directory => !directory.linked) ?? skill).directory
  const manualCommand = skill.lockName ? `npx skills update ${skill.lockName}` : ""
  const targetEntries = [...targets]

  async function removeLink(directory: string, sourceName: string) {
    if (!onRemoveLink || linkBusy) return
    setLinkBusy(true)
    setError("")
    try {
      await onRemoveLink(directory, sourceName)
    } catch (reason) {
      setError("无法移除软链接：" + String(reason))
    } finally {
      setLinkBusy(false)
    }
  }
  return <article className="detail" aria-label="Skill 详情">
    <div className="summary">
      <header className="flex items-center justify-between gap-3">
        <div className="skill-title min-w-0 flex-1">
          {owner ? <RepositoryAvatar owner={owner} fallback={sourceIcon} /> : sourceIcon}
          <h2>{skill.name}</h2>
          {skill.version && <span className="relative top-0.5 text-sm text-muted-foreground tabular-nums" title="SKILL.md 中标注的版本">v{skill.version}</span>}
        </div>
        <div className="ml-auto flex max-w-1/2 shrink-0 items-center justify-end gap-2">
          {!repository && querying && <span className="text-muted-foreground" role="status" aria-label="正在查找仓库">
            <Spinner className="size-4" aria-hidden="true" role="presentation" />
          </span>}
          {repository && <Button variant="ghost" size="icon-sm"
            title={repository} aria-label="打开 GitHub 仓库" onClick={async () => {
              try {
                setError("")
                await invoke("open_github_repository", { url: repository })
              } catch (reason) { setError("无法打开 GitHub 仓库：" + String(reason)) }
            }}><img src={githubIcon} alt="" className="size-4" /></Button>}
          {!repository && !querying && repositoryLookupReady && <div className="flex flex-wrap items-center justify-end gap-1 text-right text-sm text-muted-foreground" role="status">
            {!skill.digest ? <span>暂无可查询的技能正文</span> : <>
              <span>{limited ? `请求受限，${new Date(retryAt).toLocaleString("zh-CN", {
                month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false,
              })} 后可重试` : lookup.status === "missing" ? "暂未找到仓库" :
                lookup.status === "error" ? "仓库查询失败" : "尚未查找仓库"}</span>
              {!limited && <><span aria-hidden="true">·</span><Button variant="link" size="xs"
                disabled={querying} onClick={() => void lookupRepository(true)}>
                {lookup.status === "missing" ? "重新查找" : lookup.status === "error" || lookup.status === "rateLimited" ? "重试" : "查找仓库"}
              </Button></>}
            </>}
          </div>}
        </div>
      </header>
      {justUpdated && update?.status !== "auto" && update?.status !== "manual" && (
        <Alert variant="success" className="mt-3.5 gap-2 px-[14px] py-[12px]" aria-label="更新状态">
          <Check className="size-4 shrink-0" aria-hidden="true" />
          <AlertTitle className="text-[13px] font-semibold">已更新至最新版本</AlertTitle>
          <AlertDescription className="text-xs">已原子替换本地目录并同步 .skill-lock.json。</AlertDescription>
        </Alert>
      )}
      {update?.status === "auto" && skill.lockName && (
        <Alert variant="success" className="mt-3.5 gap-2 px-[14px] py-[12px]" aria-label="技能更新">
          <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
            <div className="min-w-0 flex-1">
              <AlertTitle className="flex items-center gap-[7px] text-[13px] font-semibold">
                <span className="update-dot" aria-hidden="true" />
                <span>上游有新版本</span>
              </AlertTitle>
              <AlertDescription className="mt-1 text-xs leading-[18px]">纯文件技能，将原子替换目录并自动同步 .skill-lock.json</AlertDescription>
            </div>
            <div className="flex shrink-0 flex-wrap items-center gap-2">
              <Button variant="outline" size="sm" disabled={updating} onClick={() => void openChanges()}>
                查看改动
              </Button>
              {onUpdate && (
                <Button
                  size="sm"
                  className="bg-skill-update-foreground text-white hover:bg-skill-update-foreground/90"
                  disabled={updating}
                  onClick={() => void onUpdate()}
                >
                  {updating && <Spinner data-icon="inline-start" role="presentation" aria-hidden="true" />}
                  <span>{updating ? "正在更新…" : "立即更新"}</span>
                </Button>
              )}
            </div>
          </div>
        </Alert>
      )}
      {update?.status === "manual" && skill.lockName && (
        <Alert variant="warning" className="mt-3.5 gap-2 px-[14px] py-[12px]" aria-label="手动更新指引">
          <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
            <AlertTitle className="flex items-center gap-[7px] text-[13px] font-semibold">
              <AlertTriangle className="size-4 shrink-0" aria-hidden="true" />
              <span>上游有新版本 · 建议手动更新</span>
            </AlertTitle>
            <Badge variant="updateManual">跳过自动覆盖</Badge>
          </div>
          <AlertDescription className="mt-1 text-xs leading-[18px]">
            {update.markers?.length
              ? "检测到以下环境/依赖特征，直接覆盖目录可能导致本地依赖或配置失效："
              : "检测到该技能包含环境或依赖，直接覆盖目录可能导致本地依赖或配置失效。"}
          </AlertDescription>
          {update.markers && update.markers.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {update.markers.map(marker => (
                <code key={marker} className="rounded-[5px] border border-warning-strong-border bg-white px-[7px] py-[2px] font-mono text-[12px] text-alert-warning-foreground">{marker}</code>
              ))}
            </div>
          )}
          <div className="flex items-center justify-between gap-2 rounded-md border border-warning-strong-border bg-white py-[5px] pr-[8px] pl-[10px]">
            <code className="min-w-0 truncate font-mono text-xs text-foreground" title={manualCommand}>{manualCommand}</code>
            <Button variant="outline" size="xs" onClick={() => void copyUpdateCommand(manualCommand)}>
              {copiedCmd ? <Check data-icon="inline-start" /> : <Copy data-icon="inline-start" />}
              <span>{copiedCmd ? "已复制" : "复制命令"}</span>
            </Button>
          </div>
          <div className="flex shrink-0 flex-wrap items-center gap-2">
            <Button variant="outline" size="xs" onClick={() => void openChanges()}>
              查看上游改动
            </Button>
            <Button variant="outline" size="xs" onClick={() => void open(actualSkillDir)}>
              打开实际目录
            </Button>
          </div>
        </Alert>
      )}
      {aiSummary && <section className="ai-summary" aria-label="AI 概括">
        <p><span className="ai-summary-label">AI 概括</span>{aiSummary}</p>
      </section>}
      {description && <p className="description">{description}</p>}
      <section className="installation" aria-labelledby="installation-title">
        <div className="installation-header">
          <h3 id="installation-title">安装位置</h3>
          {onDeleteTargets && (
            <Button
              variant="ghost"
              size="xs"
              className="delete-skill-trigger"
              disabled={updating || linkBusy}
              onClick={() => { setError(""); setDeleteDialogOpen(true) }}
            >
              <Trash2 data-icon="inline-start" />
              <span>删除技能</span>
            </Button>
          )}
        </div>
        <div className="installation-card">
          {targetEntries.map(([target, entries]) => {
            const links = entries.filter(entry => entry.linked)
            const actual = entries.find(entry => !entry.linked)
            const discovered = actual ?? entries[0]
            return <div className={links.length > 0 ? "directory-target directory-target-linked" : "directory-target"} key={target}>
              {links.map(link => {
                const sourceName = agentSource(link.label).name
                return <PathRow key={link.directory} source={sourceName} label={link.label}
                  path={link.directory} linked busy={linkBusy || updating}
                  removeLink={onRemoveLink ? () => removeLink(link.directory, sourceName) : undefined}
                  report={setError} />
              })}
              <PathRow source={actual && agentSource(actual.label).name} label={actual?.label} path={target} hasLinks={links.length > 0}
                open={() => void open(discovered.directory)} report={setError} />
            </div>
          })}
        </div>
      </section>
      {error && (
        <Alert className="mt-1 border-0 bg-transparent p-0 text-warning-foreground">
          <span className="text-[13px]">{error}</span>
        </Alert>
      )}
      {onDeleteTargets && (
        <DeleteSkillDialog
          open={deleteDialogOpen}
          onOpenChange={setDeleteDialogOpen}
          skillName={skill.name}
          directories={directories}
          onDeleteTargets={onDeleteTargets}
        />
      )}
    </div>
    <div className="doc-bar"><FileText />SKILL.md</div>
    <div className="markdown">
      {skill.body ? <Markdown remarkPlugins={[remarkGfm]} skipHtml
        components={{ a: ({children}) => <span className="doc-link">{children}</span>,
                      img: ({alt}) => <span>{alt}</span> }}>
        {skill.body}
      </Markdown> : <p className="muted">此文件没有正文。</p>}
    </div>
  </article>
}
