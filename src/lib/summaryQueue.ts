import type { Skill } from "./model"

export type SummaryTask = Pick<Skill, "digest" | "name" | "directory">
type Summaries = Record<string, string>
type Queue = {
  tasks: SummaryTask[]
  summaries: Summaries
  failures: Map<string, string>
  paused: boolean
}

export const emptyQueue: Queue = { tasks: [], summaries: {}, failures: new Map(), paused: false }

type Action =
  | { type: "sync"; skills: SummaryTask[]; cache?: Summaries }
  | { type: "reset" | "pause" | "resume" | "dismiss" }
  | { type: "success"; task: SummaryTask; summary: string }
  | { type: "failure"; task: SummaryTask; message: string }
  | { type: "retry"; digest?: string }

export function summaryQueue(state: Queue, action: Action): Queue {
  switch (action.type) {
    case "reset":
      return emptyQueue
    case "sync": {
      const summaries = action.cache ? { ...action.cache } : state.summaries
      const previous = new Map(state.tasks.map(task => [task.digest, task]))
      const tasks = new Map<string, SummaryTask>()
      const failures = new Map<string, string>()
      for (const { digest, directory, name } of action.skills) {
        if (!digest || tasks.has(digest)) continue
        const old = previous.get(digest)
        // The scan may have read the cache just before a request finished.
        if (action.cache && old && state.summaries[digest]) summaries[digest] ??= state.summaries[digest]
        if (!old && summaries[digest]) continue
        tasks.set(digest, old?.directory === directory ? old : { digest, directory, name })
        const error = state.failures.get(digest)
        if (error && !summaries[digest]) failures.set(digest, error)
      }
      return { tasks: [...tasks.values()], summaries, failures, paused: state.paused && tasks.size > 0 }
    }
    case "pause":
    case "resume":
      return { ...state, paused: action.type === "pause" }
    case "success":
    case "failure": {
      // A removed skill or a disabled queue must not accept a late response.
      if (!state.tasks.includes(action.task) || state.summaries[action.task.digest]) return state
      const id = action.task.digest
      if (action.type === "success") {
        return { ...state, summaries: { ...state.summaries, [id]: action.summary } }
      }
      return { ...state, failures: new Map(state.failures).set(id, action.message) }
    }
    case "retry": {
      const failures = new Map(state.failures)
      if (action.digest) failures.delete(action.digest)
      else failures.clear()
      // A pause requested during the final item expires when the batch ends.
      return { ...state, failures, paused: state.paused && !summaryProgress(state).finished }
    }
    case "dismiss":
      if (!state.tasks.every(task => state.summaries[task.digest])) return state
      return { ...emptyQueue, summaries: state.summaries }
  }
}

export function summaryProgress(state: Queue) {
  const pending = state.tasks.filter(task => !state.summaries[task.digest] && !state.failures.has(task.digest))
  return {
    next: state.paused ? undefined : pending[0],
    finished: pending.length === 0,
    processed: state.tasks.length - pending.length,
    total: state.tasks.length,
    failed: state.tasks.filter(task => state.failures.has(task.digest)),
  }
}
