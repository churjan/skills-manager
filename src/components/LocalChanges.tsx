import { useEffect, useMemo, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { ChevronsDownUp, ChevronsUpDown, FileDiff, FileMinus2, FilePlus2, FileText, X } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Dialog, DialogClose, DialogContent, DialogTitle, DialogTrigger } from "@/components/ui/dialog"
import { Spinner } from "@/components/ui/spinner"
import { localDiff, type DiffLine, type Fold } from "@/lib/localDiff"
import "./LocalChanges.css"

const types = {
  added: { label: "新增", icon: FilePlus2, color: "text-[#147342]" },
  deleted: { label: "删除", icon: FileMinus2, color: "text-[#bd3034]" },
  modified: { label: "修改", icon: FileDiff, color: "text-[#94500a]" },
}

type FileChange = { path: string; kind: keyof typeof types }
type Preview = { before: string; after: string; notice: string }

function Status({ error, retry }: { error: string; retry: () => void }) {
  return <div className="flex h-full flex-col items-center justify-center gap-3 p-5 text-center text-[13px] text-muted-foreground" role="status">
    {error ? <>
      <p className="[overflow-wrap:anywhere]">{error}</p>
      <Button size="sm" variant="outline" onClick={retry}>重试</Button>
    </> : <><Spinner />正在读取安装版本…</>}
  </div>
}

function Line({ line }: { line: DiffLine }) {
  return <div className="change-line" data-sign={line.sign}>
    <span className="change-number">{line.old}</span>
    <span className="change-number">{line.current}</span>
    <span className="change-sign" aria-hidden="true">{line.sign}</span>
    <span className="change-text">
      {line.sign !== " " && <span className="sr-only">{line.sign === "+" ? "新增" : "删除"}</span>}
      {line.parts?.map((part, i) => part.changed ? <mark key={i}>{part.text}</mark> : part.text) ?? line.text}
      {line.ending && <span className="ml-2 rounded bg-black/5 px-1 text-[11px] select-none">{line.ending}</span>}
    </span>
  </div>
}

function Context({ fold, full, compact }: { fold: Fold; full: boolean; compact: boolean }) {
  const [expanded, setExpanded] = useState(false)
  const Icon = expanded ? ChevronsDownUp : ChevronsUpDown
  return <>
    {!full && <button className="change-fold" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
      <span><Icon size={16} /></span>
      {expanded ? "收起" : "展开"} {fold.lines.length} 行未改动内容
    </button>}
    {(expanded || full) && (compact
      ? <pre className="change-context">{fold.lines.join("\n") + "\n"}</pre>
      : fold.lines.map((text, i) => <Line key={i} line={{
        sign: " ", old: fold.old + i, current: fold.current + i, text: text.replace(/\r$/, ""),
      }} />))}
  </>
}

function Diff({ file, revision }: { file: FileChange; revision: string }) {
  const [preview, setPreview] = useState<Preview>()
  const [error, setError] = useState("")
  const [attempt, setAttempt] = useState(0)
  const [full, setFull] = useState(false)
  useEffect(() => {
    let active = true
    setError("")
    void invoke<Preview>("preview_local_change", { revision, path: file.path })
      .then(value => { if (active) setPreview(value) })
      .catch(reason => { if (active) setError(String(reason)) })
    return () => { active = false }
  }, [file.path, revision, attempt])
  const diff = useMemo(() => preview && localDiff(preview.before, preview.after), [preview])

  return <div className="flex min-h-0 min-w-0 flex-col">
    <div className="change-toolbar">
      <FileText size={16} className="shrink-0 text-[#646c79]" />
      <strong className="truncate font-semibold" title={file.path}>{file.path}</strong>
      {diff && diff.rows.length > 0 && <div className="ml-1 flex shrink-0 gap-2 font-mono text-[12px] font-semibold">
        {diff.added > 0 && <span className="text-[#08783e]">+{diff.added}</span>}
        {diff.deleted > 0 && <span className="text-[#bd3034]">−{diff.deleted}</span>}
      </div>}
      {diff && diff.hidden > 0 && <div className="change-scope" role="group" aria-label="显示范围">
        <button aria-pressed={!full} onClick={() => setFull(false)}>仅看改动</button>
        <button aria-pressed={full} onClick={() => setFull(true)}>全文</button>
      </div>}
    </div>
    <div key={String(full)} className="min-h-0 flex-1 overflow-auto" role="region" aria-label="逐行差异" tabIndex={0}>
      {!preview ? <Status error={error} retry={() => setAttempt(n => n + 1)} /> : <>
        {preview.notice && <p className="p-4 text-[13px] text-muted-foreground">{preview.notice}</p>}
        {diff ? diff.rows.map((line, i) => line.sign === "…"
          ? <Context key={i} fold={line} full={full} compact={diff.compactContext} />
          : <Line key={i} line={line} />)
          : <div className="p-4 text-[13px]">
            <p className="text-muted-foreground">改动较多，分开显示两个版本。</p>
            {(["before", "after"] as const).map(key => <div key={key}>
              <h4 className="my-2 font-medium">{key === "before" ? "安装版本" : "本地版本"}</h4>
              <pre className="whitespace-pre-wrap [overflow-wrap:anywhere]">{preview[key]}</pre>
            </div>)}
          </div>}
      </>}
    </div>
  </div>
}

function Changes({ name, revision }: { name: string; revision: string }) {
  const [files, setFiles] = useState<FileChange[]>()
  const [selected, setSelected] = useState(0)
  const [error, setError] = useState("")
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    let active = true
    setError("")
    void invoke<FileChange[]>("list_local_changes", { name, revision })
      .then(value => { if (active) setFiles(value) })
      .catch(reason => { if (active) setError(String(reason)) })
    return () => { active = false }
  }, [name, revision, attempt])

  if (!files) return <Status error={error} retry={() => setAttempt(n => n + 1)} />
  if (!files.length) return <p className="m-auto text-muted-foreground">没有可展示的文件差异，请关闭后重新检查。</p>
  return <div className="changes-layout">
    <aside className="change-files" aria-label="变更文件">
      <div className="change-files-title">变更文件 <span>{files.length}</span></div>
      {files.map((file, i) => {
        const { label, icon: Icon, color } = types[file.kind]
        return <button key={file.path} aria-pressed={selected === i} onClick={() => setSelected(i)}>
          <Icon size={16} />
          <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{file.path}</span>
          <small className={color}>{label}</small>
        </button>
      })}
    </aside>
    <Diff key={files[selected].path} file={files[selected]} revision={revision} />
  </div>
}

export function LocalChanges({ name, revision, disabled, className }: {
  name: string; revision: string; disabled: boolean; className: string
}) {
  return <Dialog>
    <DialogTrigger disabled={disabled} render={<Button variant="outline" className={className} />}>查看本地改动</DialogTrigger>
    <DialogContent showCloseButton={false} className="local-changes grid-rows-[58px_minmax(0,1fr)] gap-0 overflow-hidden rounded-[14px] p-0 sm:max-w-[min(96vw,1024px)]">
      <header className="flex min-w-0 items-center gap-3 border-b border-[#e5e7eb] pr-4 pl-5">
        <DialogTitle className="shrink-0 text-[16px] font-semibold">本地改动</DialogTitle>
        <span className="truncate border-l border-[#dddfe5] pl-3 text-[14px] font-medium text-[#565d69]" title={name}>{name}</span>
        <DialogClose aria-label="关闭" render={<Button variant="ghost" size="icon" className="ml-auto text-[#535a65]" />}>
          <X />
        </DialogClose>
      </header>
      <Changes key={revision} name={name} revision={revision} />
    </DialogContent>
  </Dialog>
}
