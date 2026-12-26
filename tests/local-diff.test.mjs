import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { createRequire } from "node:module"
import { test } from "node:test"
import { runInNewContext } from "node:vm"
import ts from "typescript"

const compiled = ts.transpileModule(readFileSync(new URL("../src/lib/localDiff.ts", import.meta.url), "utf8"), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText
const exports = {}
runInNewContext(compiled, { exports, require: createRequire(import.meta.url) })
const { localDiff } = exports

test("reports edits with line numbers from both versions", () => {
  const diff = localDiff("一\n二\n三\n", "一\n新\n行\n三\n")
  assert.equal(diff.added, 2)
  assert.equal(diff.deleted, 1)
  assert.deepEqual(Array.from(diff.rows, r => [r.sign, r.old, r.current, r.text]), [
    [" ", 1, 1, "一"], ["-", 2, undefined, "二"], ["+", undefined, 2, "新"],
    ["+", undefined, 3, "行"], [" ", 3, 4, "三"],
  ])
})

test("handles additions, deletions, empty lines and a missing terminal newline", () => {
  assert.equal(localDiff("", "a\n\n").added, 2)
  assert.equal(localDiff("a\n", "").deleted, 1)
  assert.equal(localDiff("", "").rows.length, 0)
  assert.equal(localDiff("a\n", "a").rows.at(-1).ending, "末尾无换行")
  assert.equal(localDiff("a\r\n", "a\n").rows[0].ending, "CRLF")
})

test("folds long matching runs without losing context or later line numbers", () => {
  const block = "same\n".repeat(30)
  const diff = localDiff(block + "a\n" + block + "b\n" + block, block + "x\n" + block + "y\n" + block)
  assert.equal(diff.rows.filter(row => row.sign === "…").length, 3)
  assert.equal(diff.rows.find(row => row.text === "y").current, 62)
  assert.equal(diff.rows.at(-2).old, 65)
  assert.equal(localDiff("", "new\n".repeat(2500)), null)
})

test("expanded context restores all lines with both sets of line numbers", () => {
  const lines = Array.from({ length: 25 }, (_, i) => `line ${i}`)
  const updated = lines.slice()
  updated.splice(6, 1, "first", "second")
  updated.splice(19, 1)
  const diff = localDiff(lines.join("\n"), updated.join("\n"))
  const expanded = Array.from(diff.rows).flatMap(row => row.sign !== "…" ? [row] :
    Array.from(row.lines, (text, i) => ({ old: row.old + i, current: row.current + i, text })))
  assert.equal(diff.hidden, expanded.length - diff.rows.filter(row => row.sign !== "…").length)
  for (const [side, expected] of [["old", lines], ["current", updated]]) {
    const numbered = expanded.filter(row => row[side] !== undefined)
    assert.deepEqual(numbered.map(row => row.text), expected)
    assert.ok(numbered.every((row, i) => row[side] === i + 1))
  }
  assert.equal(localDiff("same\n".repeat(3000) + "old", "same\n".repeat(3000) + "new").compactContext, true)
})

test("inline highlights preserve Chinese, emoji and punctuation and skip unrelated rewrites", () => {
  const before = "生成中文摘要\n版本 1 📗\n"
  const after = "生成英文摘要\n版本 2 📘\n"
  const { rows } = localDiff(before, after)
  assert.deepEqual(Array.from(rows, r => r.parts.filter(p => p.changed).map(p => p.text).join("")),
    ["中", "1📗", "英", "2📘"])
  assert.ok(rows.every(row => row.parts.map(p => p.text).join("") === row.text))
  assert.ok(localDiff("Old text", "完全替换").rows.every(row => !row.parts))
  assert.ok(localDiff("", "新文件").rows.every(row => !row.parts))
})
