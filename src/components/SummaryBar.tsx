import type { ReactNode } from "react"
import { Popover } from "@base-ui/react/popover"
import { CheckCircle2, ChevronUp, Pause, Play, TriangleAlert } from "lucide-react"
import { Button } from "@/components/ui/button"
import type { useSummaryQueue } from "@/hooks/useSummaryQueue"

type Queue = ReturnType<typeof useSummaryQueue>

function LoadingRing() {
  return <span aria-hidden="true" className="size-[1.25em] shrink-0 rounded-full border-2 border-blue-200 border-r-blue-600 motion-safe:animate-spin" />
}

export function SummaryIndicator({ active, error, children }: {
  active: boolean
  error?: string
  children: ReactNode
}) {
  if (active) return <span className="flex items-center gap-2 text-blue-600"><LoadingRing />正在生成介绍…</span>
  if (!error) return children
  return <div className="flex items-center gap-2">
    {children}
    <span role="img" className="shrink-0" title={error} aria-label={`AI 介绍生成失败，${error}`}>
      <TriangleAlert className="size-[16px] fill-amber-500 text-white" aria-hidden="true" />
    </span>
  </div>
}

function FailureList({ queue }: { queue: Queue }) {
  const { failed, failures, dispatch } = queue
  return <Popover.Root>
    <Popover.Trigger render={<Button variant="ghost" className="h-[30px] text-[13px] text-warning-foreground" />}>
      <TriangleAlert className="size-[18px] fill-amber-500 text-white" aria-hidden="true" />
      失败 {failed.length} 项
      <ChevronUp aria-hidden="true" />
    </Popover.Trigger>
    <Popover.Portal>
      <Popover.Positioner side="top" sideOffset={9} align="end" collisionPadding={12} className="z-50">
        <Popover.Popup className="flex max-h-[min(360px,var(--available-height))] w-[min(350px,90vw)] flex-col rounded-[12px] border border-border bg-popover px-[16px] shadow-lg outline-none">
          <header className="flex shrink-0 items-center justify-between border-b border-border py-[10px]">
            <Popover.Title className="text-[15px] font-semibold">生成失败</Popover.Title>
            <Button variant="link" className="h-[26px] px-0 text-[13px] text-blue-600" onClick={() => dispatch({ type: "retry" })}>
              全部重试
            </Button>
          </header>
          <ul className="m-0 min-h-0 divide-y divide-border overflow-y-auto overscroll-contain p-0">
            {failed.map(task => <li key={task.digest} className="flex items-center justify-between gap-3 py-[11px]">
              <div className="min-w-0">
                <div title={task.directory} className="truncate text-[13px] font-medium">{task.name}</div>
                <div className="mt-0.5 text-[12px] text-muted-foreground [overflow-wrap:anywhere]">{failures.get(task.digest)}</div>
              </div>
              <Button variant="outline" className="h-[28px] text-[12px]" aria-label={`重试 ${task.name}`}
                onClick={() => dispatch({ type: "retry", digest: task.digest })}>
                重试
              </Button>
            </li>)}
          </ul>
        </Popover.Popup>
      </Popover.Positioner>
    </Popover.Portal>
  </Popover.Root>
}

export function SummaryBar({ queue }: { queue: Queue }) {
  const { paused, finished, processed, total, failed, activeDigest, dispatch } = queue
  let label = "正在生成 AI 介绍"
  if (paused) label = activeDigest ? "当前任务完成后暂停" : "已暂停生成"
  if (finished) label = failed.length ? `已生成 ${total - failed.length} 个 AI 介绍` : `已完成全部 ${total} 个 AI 介绍`

  return <footer className="flex h-[50px] shrink-0 items-center gap-[14px] border-t border-border bg-background px-[20px] text-[13px] whitespace-nowrap">
    <span role="status" className="flex items-center gap-[10px] font-medium">
      {finished
        ? !failed.length && <CheckCircle2 className="size-[18px] text-green-600" />
        : paused ? <Pause className="size-[16px]" /> : <LoadingRing />}
      {label}
    </span>
    {!finished && <>
      <div role="progressbar" aria-label="AI 介绍处理进度" aria-valuenow={processed} aria-valuemin={0} aria-valuemax={total}
        className="h-[6px] w-[160px] overflow-hidden rounded-full bg-border">
        <div className="h-full rounded-full bg-blue-600 motion-safe:transition-[width]" style={{ width: `${processed / total * 100}%` }} />
      </div>
      <span className="text-muted-foreground tabular-nums">{processed} / {total}</span>
    </>}
    <div className="ml-auto flex items-center gap-[12px]">
      {failed.length > 0 && <FailureList queue={queue} />}
      {!finished && <Button variant="outline" className="h-[30px] gap-2 text-[13px]"
        onClick={() => dispatch({ type: paused ? "resume" : "pause" })}>
        {paused ? <Play /> : <Pause />}{paused ? "继续" : "暂停"}
      </Button>}
    </div>
  </footer>
}
