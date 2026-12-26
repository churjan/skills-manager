import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"
import { runInNewContext } from "node:vm"
import ts from "typescript"

const compiled = ts.transpileModule(readFileSync(new URL("../src/lib/summaryQueue.ts", import.meta.url), "utf8"), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText
const exports = {}
runInNewContext(compiled, { exports })
const { emptyQueue, summaryQueue: reduce, summaryProgress: progress } = exports
const skills = ["a", "b", "c"].map(digest => ({ digest, directory: "/" + digest, name: digest }))
const start = () => reduce(emptyQueue, { type: "sync", skills })
const fail = state => reduce(state, { type: "failure", task: progress(state).next, message: "请求超时" })

test("only unique uncached documents with a digest count towards progress", () => {
  const state = reduce(emptyQueue, {
    type: "sync", skills: [...skills, { ...skills[0], directory: "/alias" }, { digest: "" }], cache: { c: "缓存" },
  })
  assert.equal(progress(state).total, 2)
  assert.equal(progress(state).processed, 0)
})

test("failures advance the queue without looping and retries skip successes", () => {
  const state = fail(fail(start()))
  assert.equal(progress(state).processed, 2)
  assert.equal(progress(state).next.digest, "c")
  const done = reduce(state, { type: "success", task: progress(state).next, summary: "介绍" })
  assert.equal(progress(done).finished, true)
  assert.equal(progress(done).failed.length, 2)
  const single = reduce(done, { type: "retry", digest: "b" })
  assert.equal(progress(single).next.digest, "b")
  assert.equal(single.failures.get("a"), "请求超时")
  const all = reduce(fail(single), { type: "retry" })
  assert.equal(progress(all).processed, 1)
  assert.equal(progress(all).next.digest, "a")
  assert.equal(all.summaries.c, "介绍")
})

test("pause allows the running item to finish and survives a scan with an older cache", () => {
  const state = fail(start())
  const paused = reduce(state, { type: "pause" })
  const completed = reduce(paused, { type: "success", task: progress(state).next, summary: "已完成" })
  const synced = reduce(completed, { type: "sync", skills, cache: {} })
  assert.equal(progress(synced).next, undefined)
  assert.equal(progress(synced).processed, 2)
  assert.equal(progress(reduce(synced, { type: "resume" })).next.digest, "c")
  const retry = reduce(synced, { type: "retry" })
  assert.equal(progress(retry).next, undefined)
  assert.equal(progress(reduce(retry, { type: "resume" })).next.digest, "a")
})

test("retrying after the last running task fails does not leave a hidden pause", () => {
  const state = fail(fail(start()))
  const paused = reduce(state, { type: "pause" })
  const done = reduce(paused, { type: "failure", task: progress(state).next, message: "失败" })
  assert.equal(progress(done).finished, true)
  assert.equal(progress(reduce(done, { type: "retry" })).next.digest, "a")
})

test("stale results and completion timers cannot overwrite a new queue", () => {
  const state = start()
  const task = progress(state).next
  const removed = reduce(state, { type: "sync", skills: skills.slice(1) })
  assert.equal(reduce(removed, { type: "failure", task, message: "已删除" }), removed)
  const fresh = reduce(reduce(state, { type: "reset" }), { type: "sync", skills })
  assert.equal(reduce(fresh, { type: "success", task, summary: "已过期" }), fresh)
  assert.equal(reduce(fresh, { type: "dismiss" }), fresh)
})
