import { useEffect, useId, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip"
import type { Skill } from "@/lib/model"

const dateTime = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric", month: "2-digit", day: "2-digit",
  hour: "2-digit", minute: "2-digit", hourCycle: "h23",
})

function formatTime(time: number | null) {
  return time ? dateTime.format(time).replaceAll("/", "-") : "—"
}

function relativeTime(time: number, now: number) {
  const diff = Math.max(0, now - time)
  if (diff < 60_000) return "刚刚"
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)} 分钟前`
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)} 小时前`
  if (diff < 30 * 86_400_000) return `${Math.floor(diff / 86_400_000)} 天前`
  if (diff < 365 * 86_400_000) return `${Math.floor(diff / (30 * 86_400_000))} 个月前`
  return new Date(time).toLocaleDateString("zh-CN")
}

// Share in-flight lookups across tooltip openings. A new scan provides fresh skill objects.
const upstreamTimes = new WeakMap<Skill, { expires: number; request: Promise<number | null> }>()

function UpstreamTime({ skill }: { skill: Skill }) {
  const [time, setTime] = useState<number | null>()
  useEffect(() => {
    let cached = upstreamTimes.get(skill)
    if (!cached || cached.expires <= Date.now()) {
      const request = invoke<number | null>("skill_upstream_time", { name: skill.lockName })
        .catch(() => null)
      cached = { request, expires: Date.now() + 5 * 60_000 }
      upstreamTimes.set(skill, cached)
    }
    let active = true
    void cached.request.then(result => { if (active) setTime(result) })
    return () => { active = false }
  }, [skill])
  return time === undefined ? "查询中…" : formatTime(time)
}

export function SkillChangeTime({ directories, tracked, now, aggregate = false }: {
  directories: Skill[]
  tracked?: Skill
  now: number
  aggregate?: boolean
}) {
  const tooltipId = useId()
  const installed = Math.max(0, ...directories.map(d => d.installedAt ?? 0))
  const modified = Math.max(0, ...directories.map(d => d.modifiedAt ?? 0))
  const latest = Math.max(installed, modified)
  const action = modified > installed ? "修改" : "安装"

  return <Tooltip>
    <TooltipTrigger render={<span tabIndex={0} aria-describedby={tooltipId} className="skill-row-time" />}>
      {latest ? relativeTime(latest, now) + action : "—"}
    </TooltipTrigger>
    <TooltipContent
      id={tooltipId} role="tooltip"
      side="bottom" align="end" sideOffset={6}
      className="rounded-lg border border-border bg-background px-4 py-3 text-[13px] text-foreground shadow-md [&>[data-side]]:hidden"
    >
      <dl className="grid grid-cols-[auto_auto] gap-x-5 gap-y-2 whitespace-nowrap text-right tabular-nums [&>dt]:text-muted-foreground">
        <dt>{aggregate ? "组内最近安装" : "安装时间"}</dt><dd>{formatTime(installed)}</dd>
        <dt>{aggregate ? "组内最近修改" : "本地修改"}</dt><dd>{formatTime(modified)}</dd>
        {!aggregate && <><dt>上游更新</dt><dd>{tracked ? <UpstreamTime skill={tracked} /> : "—"}</dd></>}
      </dl>
    </TooltipContent>
  </Tooltip>
}
