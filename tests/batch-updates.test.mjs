import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"
import { runInNewContext } from "node:vm"
import ts from "typescript"

function batch(invoke) {
  const exports = {}
  const source = readFileSync(new URL("../src/lib/batchUpdates.ts", import.meta.url), "utf8")
  const compiled = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  })
  runInNewContext(compiled.outputText, { exports, require: () => ({ invoke }) })
  return exports
}

test("updates each filtered installation once and never approves overwriting edits", async () => {
  const calls = []
  const { updateTargets, updateBatch } = batch(async (cmd, args) => {
    if (cmd === "inspect_skill_protection") {
      assert.notEqual(args.name, "manual")
      return { modified: args.name === "edited", revision: args.name + "-token" }
    }
    calls.push([cmd, args.name, args.confirmModified, args.revision])
  })
  const items = ["one", "one", "edited", null].map(lockName => ({ lockName, update: { status: "auto" } }))
  const targets = updateTargets([...items, { lockName: "manual", update: { status: "manual" } },
    { lockName: "latest", update: { status: "latest" } }, { lockName: "unknown" }])
  const result = await updateBatch(targets, () => {})
  assert.deepEqual(calls, [["update_skill", "one", false, "one-token"]])
  assert.equal(result.message, "已更新 1 个技能，2 个需单独处理")
})

test("inspection and backup failures leave remaining jobs runnable", async () => {
  const { updateBatch } = batch(async (cmd, { name }) => {
    if (name === "inspect" || (cmd === "update_skill" && name === "backup")) throw Error(name)
    return { modified: false, revision: name === "unknown" ? "" : "token" }
  })
  const results = await updateBatch(new Map(["inspect", "backup", "unknown", "ok"].map(name => [name, "auto"])), () => {})
  assert.deepEqual([...results.updated], ["ok"])
  assert.deepEqual([...results.failed], ["inspect", "backup"])
  assert.match(results.message, /1 个需单独处理，2 个失败/)
})
