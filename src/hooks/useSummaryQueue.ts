import { useEffect, useMemo, useReducer, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { emptyQueue, summaryProgress, summaryQueue, type SummaryTask } from "@/lib/summaryQueue"

export function useSummaryQueue(blocked: boolean) {
  const [state, dispatch] = useReducer(summaryQueue, emptyQueue)
  const [active, setActive] = useState<SummaryTask | null>(null)
  const inFlight = useRef(false)
  const progress = useMemo(() => summaryProgress(state), [state])
  const { next, finished, total } = progress

  useEffect(() => {
    if (blocked || active || inFlight.current || !next) return
    inFlight.current = true
    setActive(next)
    // Pause only affects the next request. Finish and cache the current one.
    void invoke<string>("generate_summary", { directory: next.directory, id: next.digest, force: false })
      .then(summary => {
        if (!summary.trim()) throw new Error("未返回有效内容")
        dispatch({ type: "success", task: next, summary })
      })
      .catch(reason => dispatch({
        type: "failure", task: next, message: (reason instanceof Error ? reason.message : String(reason)) || "生成失败",
      }))
      .finally(() => {
        inFlight.current = false
        setActive(null)
      })
  }, [blocked, active, next])

  useEffect(() => {
    if (!total || !finished || state.failures.size) return
    const timer = window.setTimeout(() => dispatch({ type: "dismiss" }), 3000)
    return () => window.clearTimeout(timer)
  }, [total, finished, state.failures.size])

  return {
    ...progress, ...state, dispatch,
    activeDigest: active && state.tasks.includes(active) ? active.digest : undefined,
  }
}
