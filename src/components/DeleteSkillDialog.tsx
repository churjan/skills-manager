import { useEffect, useMemo, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { AlertTriangle, Folder } from "lucide-react"
import { agentSource } from "@/lib/agentSources"
import type { Skill } from "@/lib/model"
import { AgentIcon } from "@/components/AgentIcon"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Field, FieldLabel } from "@/components/ui/field"
import { Spinner } from "@/components/ui/spinner"

export function DeleteSkillDialog({
  open,
  onOpenChange,
  skillName,
  directories,
  onDeleteTargets,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  skillName: string
  directories: Skill[]
  onDeleteTargets: (targets: string[], deletingAll: boolean) => Promise<void>
}) {
  const targetEntries = useMemo(() => {
    const grouped = new Map<string, Skill[]>()
    for (const directory of directories) {
      const group = grouped.get(directory.target)
      if (group) group.push(directory)
      else grouped.set(directory.target, [directory])
    }
    return [...grouped]
  }, [directories])
  const hasLinks = useMemo(() => directories.some(d => d.linked), [directories])

  const [selectedTargets, setSelectedTargets] = useState<Set<string>>(() => new Set())
  const [warnings, setWarnings] = useState<string[]>([])
  const [deleting, setDeleting] = useState(false)
  const [error, setError] = useState("")

  useEffect(() => {
    if (!open) return
    const allTargets = targetEntries.map(([target]) => target)
    setSelectedTargets(new Set(allTargets))
    setWarnings([])
    setError("")
    let active = true
    void invoke<string[]>("inspect_delete_warnings", { targets: allTargets })
      .then(result => { if (active) setWarnings(result) })
      .catch(() => { /* Warnings are advisory only. */ })
    return () => { active = false }
  }, [open, targetEntries])

  function toggleTarget(target: string) {
    setSelectedTargets(previous => {
      const next = new Set(previous)
      if (next.has(target)) next.delete(target)
      else next.add(target)
      return next
    })
  }

  async function confirmDelete() {
    if (deleting || selectedTargets.size === 0) return
    setDeleting(true)
    setError("")
    try {
      await onDeleteTargets([...selectedTargets], selectedTargets.size === targetEntries.length)
      onOpenChange(false)
    } catch (reason) {
      setError("删除失败：" + String(reason))
    } finally {
      setDeleting(false)
    }
  }

  return (
    <Dialog open={open} onOpenChange={(nextOpen, event) => {
      if (deleting) event.cancel()
      else onOpenChange(nextOpen)
    }}>
      <DialogContent className="settings-dialog max-h-[calc(100dvh-2rem)] gap-0 overflow-hidden p-0 sm:max-w-[460px]">
        <DialogHeader className="px-6 pt-6 pb-4">
          <DialogTitle className="pr-8 text-lg leading-6">删除 {skillName}</DialogTitle>
          <DialogDescription className="text-[13px] leading-5 text-muted-foreground">
            {hasLinks
              ? "实际目录将移入 Windows 回收站（可随时还原），关联软链接将直接移除。"
              : "实际目录将移入 Windows 回收站，可随时从回收站还原。"}
          </DialogDescription>
        </DialogHeader>
        <div className="max-h-[55dvh] space-y-3 overflow-y-auto px-6 pb-5">
          <div className="delete-dialog-list">
            {targetEntries.map(([target, entries]) => {
              const links = entries.filter(entry => entry.linked)
              const actual = entries.find(entry => !entry.linked)
              const checked = selectedTargets.has(target)
              const actualSourceName = actual ? agentSource(actual.label).name : "实际目录"
              return (
                <div className="delete-dialog-group" key={target}>
                  {targetEntries.length > 1 && (
                    <Field orientation="horizontal" className="cursor-pointer gap-2 border-b border-border bg-muted px-[12px] py-[8px]">
                      <Checkbox id={"delete-target-" + target} checked={checked} disabled={deleting} onCheckedChange={() => toggleTarget(target)} />
                      <FieldLabel htmlFor={"delete-target-" + target} className="cursor-pointer text-xs font-medium text-foreground">删除此副本（{actualSourceName}）</FieldLabel>
                    </Field>
                  )}
                  <div className="delete-dialog-items" data-muted={targetEntries.length > 1 && !checked ? "true" : undefined}>
                    {links.map(link => (
                      <div className="delete-dialog-row" key={link.directory}>
                        <div className="delete-dialog-row-head">
                          <span className="delete-dialog-source">
                            <AgentIcon label={link.label} />
                            <span>{agentSource(link.label).name}</span>
                          </span>
                          <Badge variant="sourceLinked">移除软链接</Badge>
                        </div>
                        <code className="delete-dialog-path" title={link.directory}>{link.directory}</code>
                      </div>
                    ))}
                    <div className="delete-dialog-row">
                      <div className="delete-dialog-row-head">
                        <span className="delete-dialog-source">
                          {actual ? <AgentIcon label={actual.label} /> : <Folder className="size-3.5 text-muted-foreground" aria-hidden="true" />}
                          <span>{actualSourceName}</span>
                        </span>
                        <Badge variant="destructive">移入回收站</Badge>
                      </div>
                      <code className="delete-dialog-path" title={target}>{target}</code>
                    </div>
                  </div>
                </div>
              )
            })}
          </div>
          {warnings.length > 0 && (
            <Alert role="note" variant="warning" className="gap-2 px-[12px] py-[10px] text-xs leading-[18px]">
              <AlertTriangle className="size-4 shrink-0" aria-hidden="true" />
              <AlertDescription>
                <ul className="m-0 list-disc pl-4">
                  {warnings.map(warning => <li key={warning}>{warning}</li>)}
                </ul>
              </AlertDescription>
            </Alert>
          )}
          {error && (
            <Alert variant="destructive" className="px-[12px] py-[8px]">
              <AlertDescription className="text-xs">{error}</AlertDescription>
            </Alert>
          )}
        </div>
        <DialogFooter className="m-0 flex-row justify-end gap-2 rounded-none border-t border-border/70 bg-background px-6 py-4">
          <DialogClose render={<Button variant="outline" disabled={deleting} />}>取消</DialogClose>
          <Button variant="destructive" disabled={deleting || selectedTargets.size === 0} onClick={() => void confirmDelete()}>
            {deleting && <Spinner data-icon="inline-start" role="presentation" aria-hidden="true" />}
            <span>{deleting ? "正在删除…" : "移入回收站"}</span>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
