import { useCallback, useEffect, useRef, useState } from "react"
import { invoke, isTauri } from "@tauri-apps/api/core"
import { getCurrentWebview } from "@tauri-apps/api/webview"
import { ArrowDownToLine, ArrowLeft, ChevronRight, CircleCheck, FileArchive, Files, FileText, FolderInput, FolderOpen, FolderUp, GitBranch, Globe, Search, X } from "lucide-react"
import Markdown from "react-markdown"
import remarkGfm from "remark-gfm"
import github from "@lobehub/icons-static-svg/icons/github.svg"
import { InstallTargets } from "@/components/InstallTargets"
import { RepositoryAvatar } from "@/components/RepositoryAvatar"
import { Alert } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { Dialog, DialogClose, DialogContent, DialogTitle } from "@/components/ui/dialog"
import { Select, SelectContent, SelectItem, SelectTrigger } from "@/components/ui/select"
import { Spinner } from "@/components/ui/spinner"
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs"
import {
  installLinks, installSelection, installTargets, lastLinks, rememberLinks, isRepositoryInput, sourceError, MAX_INSTALL_COUNT,
  type InstallCandidate, type InstallListing, type InstallSource, type InstallTarget,
} from "@/lib/installSkills"
import "./InstallSkillsDialog.css"

const searching = { online: "正在搜索技能…", github: "正在解析仓库…", local: "正在查找 SKILL.md…" }
const headings = { online: "搜索结果", github: "仓库中的技能", local: "本地技能" }
const empty = { online: "没有匹配的技能，请换个关键词。", github: "此仓库中没有找到可安装的技能。", local: "未找到 SKILL.md，请检查文件夹或压缩包。" }

interface Request {
  kind: InstallSource
  input: string
  branch?: string
  debounce: boolean
}

function toggle<T>(values: T[], key: T) {
  return values.includes(key) ? values.filter(value => value !== key) : [...values, key]
}

function SourceAvatar({ repo }: { repo: string }) {
  return <RepositoryAvatar owner={repo.split("/")[0]} fallback={<img src={github} alt="" />} />
}

function documentPath(item: InstallCandidate) {
  return [item.path, "SKILL.md"].filter(Boolean).join("/")
}

function SkillPreview({ item, source, online }: { item: InstallCandidate; source: string; online: boolean }) {
  const [text, setText] = useState<string>()
  const [error, setError] = useState("")
  const [retry, setRetry] = useState(0)
  useEffect(() => {
    let current = true
    setError("")
    invoke<string>("preview_install_skill", { id: item.id })
      .then(data => { if (current) setText(data) })
      .catch(reason => { if (current) setError(String(reason)) })
    return () => { current = false }
  }, [item.id, retry])

  const normalized = text?.replace(/^\uFEFF/, "").replaceAll("\r\n", "\n")
  const front = normalized?.match(/^---\n[\s\S]*?\n(?:---|\.\.\.)[ \t]*(?:\n|$)/)?.[0]
  const body = normalized?.slice(front?.length ?? 0).trim()
  return <section className="install-preview" aria-label="SKILL.md">
    <div className="install-location">
      <FileText size={15} />
      <span>{item.repo || source} / {online ? "SKILL.md" : documentPath(item)}</span>
    </div>
    <h3>{item.name}</h3>
    {error ? <Alert variant="warning">
      <span>{error} <button className="font-medium hover:opacity-75" onClick={() => setRetry(n => n + 1)}>重试</button></span>
    </Alert> : text === undefined ? <div className="install-empty" role="status"><Spinner />正在读取 SKILL.md…</div>
      : <div className="markdown">
        {front && <details open={!body}><summary>文件头信息</summary><pre>{front}</pre></details>}
        {body ? <Markdown remarkPlugins={[remarkGfm]} skipHtml
          components={{
            a: ({ children }) => <span className="doc-link">{children}</span>,
            img: ({ alt }) => <span>{alt}</span>,
          }}>{body}</Markdown> : <p>此文件没有正文。</p>}
      </div>}
  </section>
}

function ImportLocal({ choose, busy }: { choose: (folder: boolean) => void; busy: boolean }) {
  return <div className="install-drop">
    <FolderUp size={36} strokeWidth={1.4} />
    <h3>拖入技能文件夹或 ZIP 压缩包</h3>
    <p>自动查找其中的 SKILL.md 文件</p>
    <div>
      <Button variant="outline" disabled={busy} onClick={() => choose(true)}><FolderOpen />选择文件夹</Button>
      <Button variant="outline" disabled={busy} onClick={() => choose(false)}><FileArchive />选择 ZIP 文件</Button>
    </div>
  </div>
}

export function InstallSkillsDialog({ close, installed, targetVersion, manage, managing }: {
  close: () => void
  installed: (names: string[]) => void
  manage: () => void
  managing: boolean
  targetVersion: number
}) {
  const [tab, setTab] = useState<InstallSource>("online")
  const [values, setValues] = useState({ online: "", github: "", local: "" })
  const [chosenBranch, setChosenBranch] = useState<string>()
  const [request, setRequest] = useState<Request>()
  const [listing, setListing] = useState<InstallListing>()
  const [failure, setFailure] = useState("")
  const [preview, setPreview] = useState<InstallCandidate>()
  const [checked, setChecked] = useState<string[]>([])
  const [extra, setExtra] = useState<string[]>([])
  const [targets, setTargets] = useState<InstallTarget[]>()
  const [targetError, setTargetError] = useState("")
  const [targetAttempt, setTargetAttempt] = useState(0)
  const [dragging, setDragging] = useState(false)
  const [busy, setBusy] = useState(false)
  const inputRef = useRef<HTMLInputElement>(null)
  const back = useRef<HTMLButtonElement>(null)
  const origin = useRef<HTMLButtonElement>(null)
  const composing = useRef(false)
  const input = values[tab]
  const online = tab === "online"
  const git = tab === "github"
  const local = tab === "local"
  const items = listing?.skills ?? []
  const { selected, all, bulk, duplicateNames, blocked } = installSelection(items, new Set(checked))
  const tooMany = selected.length > MAX_INSTALL_COUNT
  const canInstall = !!targets && selected.length > 0 && !tooMany && !busy && !request

  useEffect(() => {
    let current = true
    setTargetError("")
    setTargets(undefined)
    invoke<InstallTarget[]>("list_install_targets")
      .then(dirs => {
        if (!current) return
        const visible = installTargets(dirs)
        setTargets(visible)
        setExtra(lastLinks(visible))
      })
      .catch(reason => { if (current) setTargetError(String(reason) || "无法读取安装目录") })
    return () => { current = false }
  }, [targetAttempt, targetVersion])

  useEffect(() => () => {
    if (isTauri()) void invoke("clear_install_skills").catch(() => {})
  }, [])

  // Invalidate selections immediately, before the debounced request starts.
  const change = useCallback((kind: InstallSource, text: string, submit = false, branch?: string) => {
    const value = kind === "local" ? text : text.trim()
    const repository = kind === "online" && isRepositoryInput(value)
    const source = repository && submit ? "github" : kind
    const search = kind === "online" && !repository && !composing.current
    setTab(source)
    if (source === "github") setChosenBranch(branch)
    setValues(current => ({ ...current, [source]: text }))
    setChecked([])
    setListing(undefined)
    const error = value && (search || submit) ? sourceError(source, value) : ""
    setFailure(error)
    setRequest(value && !error && (search || submit)
      ? { kind: source, input: value, branch, debounce: !submit }
      : undefined)
  }, [])

  useEffect(() => {
    if (!request) return
    let current = true
    const { kind, input, branch, debounce } = request
    const timer = window.setTimeout(async () => {
      try {
        const result = await invoke<InstallListing>("discover_install_skills", { kind, input, branch })
        if (!current) return
        setListing(result)
        if (kind !== "online" && result.skills.length === 1 && !result.skills[0].installed) {
          setChecked([result.skills[0].id])
        }
      } catch (reason) {
        if (current) setFailure(String(reason))
      } finally {
        if (current) setRequest(undefined)
      }
    }, debounce ? 400 : 0)
    return () => { current = false; window.clearTimeout(timer) }
  }, [request])

  // The native WebView drag event supplies absolute paths. HTML drop events
  // only expose a file name and cannot safely identify the chosen directory.
  useEffect(() => {
    if (!local || preview || busy || managing || !isTauri()) return
    let current = true
    async function listen() {
      return getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (!current) return
        setDragging(payload.type === "enter" || payload.type === "over")
        if (payload.type !== "drop") return
        if (payload.paths.length === 1) change("local", payload.paths[0], true)
        else {
          change("local", "")
          setFailure("请一次拖入一个文件夹或 ZIP 文件。")
        }
      })
    }
    const unlisten = listen().catch(() => undefined)
    return () => {
      current = false
      setDragging(false)
      void unlisten.then(stop => stop?.()).catch(() => {})
    }
  }, [local, preview, busy, managing, change])

  async function choose(folder: boolean) {
    if (busy) return
    setBusy(true)
    setFailure("")
    try {
      const path = await invoke<string | null>("pick_install_source", { folder })
      if (path) change("local", path, true)
    } catch (reason) {
      setFailure(String(reason))
    } finally {
      setBusy(false)
    }
  }

  async function install() {
    if (!canInstall || !targets) return
    setBusy(true)
    setFailure("")
    try {
      const names = await invoke<string[]>("install_skills", { ids: selected, agents: installLinks(targets, extra) })
      installed(names)
    } catch (reason) {
      setFailure(String(reason))
      setBusy(false)
    }
  }

  function leavePreview() {
    setPreview(undefined)
    requestAnimationFrame(() => origin.current?.focus())
  }

  const hasInput = !!input.trim()
  const canParse = git || isRepositoryInput(input)
  return <Dialog open onOpenChange={(open, event) => {
    if (busy) event.cancel()
    else if (!open && preview && event.reason === "escape-key") {
      event.cancel()
      leavePreview()
    } else if (!open) close()
  }}>
    <DialogContent className="install-dialog" showCloseButton={false} initialFocus={inputRef}>
      <header>
        {preview && <button className="install-icon" ref={back} aria-label="返回技能列表" onClick={leavePreview}><ArrowLeft size={18} /></button>}
        <DialogTitle>{preview ? "技能预览" : "安装技能"}</DialogTitle>
        <DialogClose aria-label="关闭安装窗口" className="install-icon" disabled={busy}><X size={17} /></DialogClose>
      </header>
      {preview && <SkillPreview item={preview} source={input} online={online} />}
      <Tabs value={tab} hidden={!!preview} className="install-tabs" onValueChange={(value: unknown) => {
        if (busy || (value !== "github" && value !== "online" && value !== "local")) return
        change(value, values[value], value !== "online", value === "github" ? chosenBranch : undefined)
      }}>
        <TabsList variant="line" aria-label="安装来源" className="install-nav">
          <TabsTrigger value="online" disabled={busy}><Globe />在线搜索</TabsTrigger>
          <TabsTrigger value="github" disabled={busy}><img src={github} alt="" />GitHub 仓库</TabsTrigger>
          <TabsTrigger value="local" disabled={busy}><FolderInput />本地导入</TabsTrigger>
        </TabsList>
        <TabsContent value={tab} className="install-body">
          {local && !input ? <ImportLocal choose={choose} busy={busy} /> : <>
            <div className="install-source">
              <div className="install-input">
                {online ? <Search size={16} /> : git ? <img src={github} alt="" /> : <FolderOpen size={17} />}
                <input ref={inputRef} aria-label={online ? "搜索技能" : git ? "仓库地址" : "本地路径"}
                  value={input} readOnly={local} disabled={busy} spellCheck={false}
                  placeholder={online ? "搜索技能名称，或粘贴仓库地址、安装命令" : "粘贴 GitHub 地址、owner/repo 或安装命令"}
                  onCompositionStart={() => { composing.current = true }}
                  onCompositionEnd={event => { composing.current = false; change(tab, event.currentTarget.value) }}
                  onChange={event => change(tab, event.currentTarget.value)}
                  onKeyDown={event => {
                    if (!local && event.key === "Enter" && !event.nativeEvent.isComposing && event.keyCode !== 229) {
                      event.preventDefault()
                      change(tab, input, true, git ? chosenBranch : undefined)
                    }
                  }}
                  onPaste={event => {
                    const text = event.clipboardData.getData("text").trim()
                    if (local || !isRepositoryInput(text)) return
                    event.preventDefault()
                    change("github", text, true)
                  }}
                />
                {git && listing ? <span className="install-parsed"><CircleCheck size={15} />已解析</span>
                  : hasInput && <button aria-label="清空" className="install-icon" disabled={busy}
                    onClick={() => { change(tab, ""); inputRef.current?.focus() }}><X size={14} /></button>}
              </div>
              {git && listing?.branch ? <Select value={listing.branch} onValueChange={branch => {
                if (branch && branch !== listing.branch) change(tab, input, true, branch)
              }}>
                <SelectTrigger className="install-branch" aria-label="选择分支" title={listing.branch} disabled={busy}>
                  <GitBranch /><span className="truncate">{listing.branch}</span>
                </SelectTrigger>
                <SelectContent align="end" alignItemWithTrigger={false} className="w-max max-w-[440px]">
                  {[...new Set([listing.branch, ...listing.branches])].map(b =>
                    <SelectItem key={b} value={b}><span className="truncate">{b}</span></SelectItem>)}
                </SelectContent>
              </Select> : !local && canParse && <Button variant="outline" disabled={busy || !hasInput || !!request}
                onClick={() => change(tab, input, true, git ? chosenBranch : undefined)}>解析</Button>}
            </div>
            {listing && items.length ? <>
              <div className="install-label">
                <strong>{headings[tab]}</strong><span aria-live="polite">{items.length}</span>
                {duplicateNames.size > 0 && <small>同名技能请单独选择来源</small>}
                {(bulk.length || selected.length) > 0 && <button disabled={busy} onClick={() => setChecked(bulk)}>{all ? "取消全选" : "全选"}</button>}
              </div>
              <div className="install-list" role="group" aria-label={headings[tab]}>
                {items.map(item => {
                  const status = blocked(item)
                  const path = documentPath(item)
                  const repeated = duplicateNames.has(item.name.toLowerCase())
                  const showPath = !online && repeated
                  const label = repeated ? item.name + "，" + (online ? item.repo : path) : item.name
                  const subtitle = showPath ? path : item.description || item.repo || path
                  return <div className="install-row" data-blocked={!!status} key={item.id}>
                    <label>
                      <Checkbox checked={checked.includes(item.id)} disabled={!!status || busy} aria-label={label}
                        onCheckedChange={() => setChecked(current => toggle(current, item.id))} />
                      {online && item.repo && <span className="install-avatar"><SourceAvatar repo={item.repo} /></span>}
                      <span className="install-text">
                        <span><b title={showPath ? path : item.name}>{item.name}</b>
                          {status && <span className="install-badge">{status}</span>}
                          {online && item.repo && item.description && <span className="install-repo" title={item.repo}>{item.repo}</span>}
                        </span>
                        <span title={subtitle}>{subtitle}</span>
                      </span>
                    </label>
                    <button className="install-more" aria-label={"预览 " + label} disabled={busy}
                      onClick={event => {
                        origin.current = event.currentTarget
                        setPreview(item)
                        requestAnimationFrame(() => back.current?.focus())
                      }}>预览<ChevronRight size={13} /></button>
                  </div>
                })}
              </div>
            </> : <div className="install-empty" role="status">
              {request ? <><Spinner />{searching[tab]}</> : failure ? <><span>{failure}</span>
                {hasInput && <Button variant="outline" onClick={() => change(tab, input, true, git ? chosenBranch : undefined)}>重试</Button>}</>
                : listing ? empty[tab] : online && !canParse ? "输入关键词搜索 skills.sh 上的技能" : "输入仓库地址后按回车，查看可安装的技能"}
            </div>}
          </>}
          {listing?.pinned && <p className="mt-3 text-xs text-warning-foreground" role="status">
            非默认分支仅安装当前版本，不会跟随默认分支更新。
          </p>}
          {targets ? <InstallTargets targets={targets} extra={extra} manage={manage}
            change={links => { setExtra(links); rememberLinks(links) }} busy={busy} />
            : <section className="install-targets" aria-label="安装目录">
              <span>安装到</span>
              {targetError ? <Alert variant="warning">
                <span className="break-all">{targetError}
                  <Button size="sm" variant="outline" className="ml-2" onClick={() => setTargetAttempt(n => n + 1)}>重试</Button>
                </span>
              </Alert> : <div className="flex items-center gap-2" role="status"><Spinner />正在读取安装目录…</div>}
            </section>}
        </TabsContent>
      </Tabs>
      {!preview && ((failure && (listing || !input)) || tooMany) && <Alert className="install-error" variant="warning">
        {tooMany ? "一次最多安装 " + MAX_INSTALL_COUNT + " 个技能，请减少选择。" : failure}
      </Alert>}
      <footer>
        {preview ? <>
          <Button variant="outline" onClick={leavePreview}>返回</Button>
          {!blocked(preview) && <Button onClick={() => { setChecked(toggle(checked, preview.id)); leavePreview() }}>
            {checked.includes(preview.id) ? "取消选择" : "选择此技能"}
          </Button>}
        </> : <>
          <div className="install-hint">
            {online ? <><Globe size={14} />skills.sh</> : git && listing?.repo
              ? <><SourceAvatar repo={listing.repo} /><span>{listing.repo}</span></>
              : local && input ? <><Files size={14} /><span title={input}>{input.split(/[\\/]/).pop()}</span></> : null}
          </div>
          <Button variant="outline" disabled={busy} onClick={close}>取消</Button>
          <Button disabled={!canInstall} onClick={install}>
            {busy && selected.length ? <><Spinner />正在安装…</> : <><ArrowDownToLine />
              {selected.length ? "安装 " + selected.length + " 个技能" : "安装"}</>}
          </Button>
        </>}
      </footer>
      {dragging && <div className="install-dragging" role="status"><FolderUp size={36} />松开以导入文件夹或 ZIP 压缩包</div>}
    </DialogContent>
  </Dialog>
}
