import { invoke } from "@tauri-apps/api/core"
import type { SkillUpdate } from "./model"

type Target = { lockName: string | null; update?: SkillUpdate }

export function updateTargets(items: Target[]) {
  const targets = new Map<string, "auto" | "manual">()
  for (const { lockName, update } of items) {
    if (lockName && (update?.status === "auto" || update?.status === "manual")) {
      targets.set(lockName, update.status)
    }
  }
  return targets
}

// Keep a fixed selection even when a row disappears or the user changes filters.
export async function updateBatch(targets: ReturnType<typeof updateTargets>, start: (name: string) => void) {
  const updated: string[] = []
  const failed: string[] = []
  for (const [name, status] of targets) {
    if (status !== "auto") continue
    start(name)
    try {
      const info = await invoke<{ modified: boolean; revision: string }>("inspect_skill_protection", { name })
      if (info.modified !== false || !info.revision) continue
      await invoke("update_skill", { name, revision: info.revision, confirmModified: false })
      updated.push(name)
    } catch {
      failed.push(name)
    }
  }
  const skipped = targets.size - updated.length - failed.length
  const message = [`已更新 ${updated.length} 个技能`]
  if (skipped) message.push(`${skipped} 个需单独处理`)
  if (failed.length) message.push(`${failed.length} 个失败（${failed.slice(0, 3).join("、")}${failed.length > 3 ? "等" : ""}）`)
  return { updated, failed, message: message.join("，") }
}
