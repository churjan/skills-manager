import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { ArrowUpRight, History, RefreshCw, ShieldCheck, TriangleAlert } from "lucide-react"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { IconTooltip } from "@/components/ui/icon-tooltip"
import { Spinner } from "@/components/ui/spinner"
import { LocalChanges } from "@/components/LocalChanges"

const actionClass = "h-[32px] px-[12px] text-[13px]"
const outlineActionClass = `${actionClass} border-zinc-300 bg-white text-black`

interface Protection {
  modified: boolean
  revision: string
  backupAt: string | null
  canRollback: boolean
}

export type VersionAction = {
  type: "update" | "rollback"
  revision: string
  confirmModified: boolean
}

export function SkillProtection({ name, available, busy, onChangeVersion, openChanges }: {
  name: string
  available: boolean
  busy: boolean
  onChangeVersion: (action: VersionAction) => Promise<void>
  openChanges: () => Promise<void>
}) {
  const [info, setInfo] = useState<Protection>()
  const [checkError, setCheckError] = useState("")
  const [message, setMessage] = useState<{ error: boolean; text: string }>()
  const [attempt, setAttempt] = useState(0)
  const [action, setAction] = useState<VersionAction["type"]>()

  useEffect(() => {
    if (!message || message.error) return
    const timer = window.setTimeout(() => setMessage(undefined), 4000)
    return () => window.clearTimeout(timer)
  }, [message])

  useEffect(() => {
    if (busy) return
    let active = true
    setInfo(undefined)
    setCheckError("")
    void invoke<Protection>("inspect_skill_protection", { name }).then(result => {
      if (active) setInfo(result)
    }).catch(reason => {
      if (active) setCheckError(String(reason))
    })
    return () => { active = false }
  }, [name, busy, attempt])

  async function change(type: VersionAction["type"]) {
    if (action || busy || !info) return
    setMessage(undefined)
    setAction(type)
    try {
      await onChangeVersion({ type, revision: info.revision, confirmModified: info.modified })
      setMessage({ error: false, text: type === "rollback" ? "已恢复更新前的文件和安装记录" : "更新成功，已保留原版本" })
    } catch (reason) {
      setMessage({ error: true, text: String(reason) })
    } finally {
      setAction(undefined)
      setAttempt(n => n + 1)
    }
  }

  const disabled = busy || !!action
  const modified = info?.modified
  const backupAt = info?.backupAt
  if (!available && !backupAt && !modified && !checkError && !message && !action) return null

  return <section className="mt-3.5 grid gap-2" aria-label="更新保护">
    {message && <Alert variant={message.error ? "destructive" : "success"} className="text-xs [overflow-wrap:anywhere]">
      {message.text}
    </Alert>}
    {checkError && <Alert variant="warning" className="flex items-center justify-between gap-3 text-xs">
      <span className="min-w-0 [overflow-wrap:anywhere]">{checkError}</span>
      <Button size="xs" variant="outline" disabled={disabled} onClick={() => setAttempt(n => n + 1)}>重新检查</Button>
    </Alert>}
    {(available || modified) && <Alert variant={modified ? "warning" : "success"} className="gap-[8px] rounded-[9px] p-[15px] pt-[14px]">
      <AlertTitle className="flex items-center gap-2 text-[13px] leading-[20px] font-semibold">
        {modified ? <TriangleAlert size={15} /> : <ShieldCheck size={15} />}
        {modified ? (available ? "上游有新版本 · 检测到本地差异" : "检测到本地差异") : "上游有新版本"}
        {modified && <IconTooltip label="重新检查">
          <Button variant="ghost" size="icon" aria-label="重新检查" disabled={disabled}
            className="-my-[6px] -mr-[8px] ml-auto size-[32px] text-[#92501e] hover:bg-amber-100/60 hover:text-alert-warning-foreground"
            onClick={() => setAttempt(n => n + 1)}>
            <RefreshCw className="size-[15px]" />
          </Button>
        </IconTooltip>}
      </AlertTitle>
      <AlertDescription className="text-[12px] leading-[19px]">
        {modified
          ? available
            ? "更新前会先备份整个目录，再用上游文件替换当前内容。本地改动不会自动合并。"
            : "本地文件与安装版本不同，已保留当前内容。"
          : info ? "更新前会自动备份整个技能目录和安装记录。" : checkError ? "检查通过后才能更新。" : "正在检查本地文件…"}
      </AlertDescription>
      <div className="mt-[5px] flex flex-wrap items-center gap-[8px]">
        {info?.modified && <LocalChanges name={name} revision={info.revision} disabled={disabled} className={outlineActionClass} />}
        {available && <>
          <Button variant="outline" className={`${outlineActionClass} gap-[4px] pr-[9px]`} disabled={disabled} onClick={() => void openChanges()}>
            查看上游改动<ArrowUpRight className="size-[15px]" />
          </Button>
          <Button className={`${actionClass} ml-auto border-black bg-black text-white`} disabled={disabled || !info} onClick={() => void change("update")}>
            {action === "update" && <Spinner data-icon="inline-start" />}
            {action === "update" ? "正在更新…" : modified ? "备份并更新" : "立即更新"}
          </Button>
        </>}
      </div>
    </Alert>}
    {backupAt && <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-muted/40 px-3.5 py-2.5">
      <div className="grid gap-1">
        <span className="flex items-center gap-2 text-[13px] font-medium"><History className="size-4" />更新前的备份</span>
        <time className="text-xs text-muted-foreground" dateTime={backupAt}>{new Date(backupAt).toLocaleString("zh-CN", { hour12: false })}</time>
      </div>
      <Button size="sm" variant="outline" disabled={disabled || !info.canRollback} onClick={() => void change("rollback")}>
        {action === "rollback" && <Spinner data-icon="inline-start" />}
        {action === "rollback" ? "正在回滚…" : "一键回滚"}
      </Button>
      {!info.canRollback && <p className="w-full text-xs text-muted-foreground">为避免覆盖本地修改，请先另存改动并恢复到更新后的状态，再重新检查。</p>}
    </div>}
  </section>
}
