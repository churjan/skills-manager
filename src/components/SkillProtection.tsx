import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { ArrowUpRight, Check, History, RefreshCw, ShieldCheck, TriangleAlert } from "lucide-react"
import { Alert } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { IconTooltip } from "@/components/ui/icon-tooltip"
import { Spinner } from "@/components/ui/spinner"
import { LocalChanges } from "@/components/LocalChanges"

const actionClass = "h-[30px] px-3 text-[13px]"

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

  return <section className="mt-3.5 grid gap-2.5 text-[13px]" aria-label="更新保护">
    {message && (message.error
      ? <Alert variant="destructive" className="text-[13px] [overflow-wrap:anywhere]">{message.text}</Alert>
      : <p role="status" className="flex items-center gap-2 text-muted-foreground">
          <Check aria-hidden="true" className="size-4 text-skill-update-foreground" />{message.text}
        </p>)}
    {checkError && <Alert variant="warning" className="flex items-center justify-between gap-3 text-xs">
      <span className="min-w-0 [overflow-wrap:anywhere]">{checkError}</span>
      <Button size="xs" variant="outline" disabled={disabled} onClick={() => setAttempt(n => n + 1)}>重新检查</Button>
    </Alert>}
    {(available || modified) && <>
      <Alert variant={modified ? "warning" : "success"} role="status"
        className="flex items-start gap-[8px] rounded-[8px] px-[12px] py-[10px] text-[13px] leading-[20px]">
        {modified
          ? <TriangleAlert aria-hidden="true" className="size-[16px] shrink-0" />
          : <ShieldCheck aria-hidden="true" className="size-[16px] shrink-0" />}
        <div className="flex flex-wrap items-baseline gap-x-[12px] gap-y-1">
          <span className="font-semibold">
            {modified ? (available ? "有新版本，已检测到本地修改" : "有本地修改") : "有新版本"}
          </span>
          <span className="text-[12px]">
            {modified
              ? available ? "更新会先备份，再覆盖本地修改。改动不会自动合并。" : "本地文件与安装版本不同，已保留当前内容。"
              : info ? "更新前会自动备份技能目录和安装记录。" : checkError ? "检查通过后才能更新。" : "正在检查本地文件…"}
          </span>
        </div>
      </Alert>
      <div className="flex flex-wrap items-center justify-end gap-2">
        {modified && (
          <IconTooltip label="重新检查">
            <Button variant="ghost" size="icon-sm" aria-label="重新检查" disabled={disabled}
              onClick={() => setAttempt(n => n + 1)}>
              <RefreshCw className="size-[14px]" />
            </Button>
          </IconTooltip>
        )}
        {info?.modified && <LocalChanges name={name} revision={info.revision} disabled={disabled} className={actionClass} />}
        {available && <>
          <Button variant="ghost" size="sm" className="h-[30px] gap-1 text-[13px] text-muted-foreground"
            disabled={disabled} onClick={() => void openChanges()}>
            查看上游改动<ArrowUpRight className="size-[14px]" aria-hidden="true" />
          </Button>
          <Button className={actionClass} disabled={disabled || !info} onClick={() => void change("update")}>
            {action === "update" && <Spinner data-icon="inline-start" />}
            {action === "update" ? "正在更新…" : modified ? "备份并更新" : "立即更新"}
          </Button>
        </>}
      </div>
    </>}
    {backupAt && <div className="flex flex-wrap items-center justify-between gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <History aria-hidden="true" className="size-[15px] text-muted-foreground" />
        <span>更新前的备份</span>
        <time className="text-[12px] text-zinc-500 tabular-nums" dateTime={backupAt}>{new Date(backupAt).toLocaleString("zh-CN", { hour12: false })}</time>
      </div>
      <Button size="sm" variant="outline" className={actionClass} disabled={disabled || !info.canRollback} onClick={() => void change("rollback")}>
        {action === "rollback" && <Spinner data-icon="inline-start" />}
        {action === "rollback" ? "正在回滚…" : "一键回滚"}
      </Button>
      {!info.canRollback && <p className="w-full text-xs text-muted-foreground">为避免覆盖本地修改，请先另存改动并恢复到更新后的状态，再重新检查。</p>}
    </div>}
  </section>
}
