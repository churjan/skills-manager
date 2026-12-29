import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"
import { runInNewContext } from "node:vm"
import ts from "typescript"

const compiled = ts.transpileModule(readFileSync(new URL("../src/lib/skillGroups.ts", import.meta.url), "utf8"), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText
const exports = {}
runInNewContext(compiled, { exports })
const { repositorySlug, buildSkillList } = exports

test("repository identity uses all installations and keeps the first GitHub spelling", () => {
  assert.equal(repositorySlug([
    { repository: null },
    { repository: "https://github.com/HeyGen-Com/HyperFrames.git" },
    { repository: "https://github.com/heygen-com/hyperframes" },
  ]), "HeyGen-Com/HyperFrames")
})

test("missing, non-GitHub and conflicting sources do not produce a repository", () => {
  assert.equal(repositorySlug([{ repository: null }]), null)
  assert.equal(repositorySlug([{ repository: "https://github.com.example.org/org/tool" }]), null)
  assert.equal(repositorySlug([
    { repository: "https://github.com/org/tool" },
    { repository: "https://github.com/fork/tool" },
  ]), null)
})

function entry(name, repository = null) {
  return { key: name, skill: { name }, repository }
}

const first = entry("video", "Org/Tools")
const second = entry("canvas", "other/tools")
const third = entry("audio", "org/tools")
const fourth = entry("editor", "other/tools")
const local = entry("local")
const items = [first, second, local, third, fourth]

function checkNavigation({ rows, skills }, expected) {
  const skillRows = rows.filter(row => row.type === "skill")
  assert.equal(skillRows.length, expected.length)
  assert.equal(skills.length, expected.length)
  expected.forEach((item, index) => {
    assert.equal(skillRows[index].index, index)
    assert.equal(skillRows[index].item, item)
    assert.equal(skills[index], item)
  })
}

test("modified order groups interleaved skills by first appearance and separates owners", () => {
  const list = buildSkillList(items, true, new Set(["org/tools", "other/tools"]), "modified")
  const headers = list.rows.filter(row => row.type === "repository")
  assert.deepEqual(Array.from(headers, row => row.repository), ["Org/Tools", "other/tools"])
  assert.ok(headers.every(row => row.expanded))
  assert.deepEqual([...headers[0].items], [first, third])
  assert.deepEqual([...headers[1].items], [second, fourth])
  assert.deepEqual(Array.from(list.rows, row => row.type === "repository" ? row.repository : row.item.key),
    ["Org/Tools", "video", "audio", "other/tools", "canvas", "editor", "local"])
  assert.ok(list.rows.filter(row => row.type === "skill" && row.item !== local).every(row => row.nested))
  checkNavigation(list, [first, third, second, fourth, local])
})

test("only manually opened repositories contribute nested rows when browsing", () => {
  const list = buildSkillList(items, true, new Set(["org/tools"]), "modified")
  assert.equal(list.rows[0].expanded, true)
  assert.equal(list.rows[3].expanded, false)
  checkNavigation(list, [first, third, local])
})

test("status filters expand matching groups automatically", () => {
  const list = buildSkillList(items, true, new Set(), "modified", true)
  assert.ok(list.rows.filter(row => row.type === "repository").every(row => row.expanded))
  checkNavigation(list, [first, third, second, fourth, local])
})

test("manually closed filtered groups retain their members but are skipped by keyboard navigation", () => {
  const list = buildSkillList(items, true, new Set(["org/tools"]), "modified", true)
  assert.equal(list.rows[0].expanded, false)
  assert.deepEqual([...list.rows[0].items], [first, third])
  assert.equal(list.rows[1].expanded, true)
  checkNavigation(list, [second, fourth, local])
})

test("default browsing shows only headers when every skill belongs to a group", () => {
  const list = buildSkillList([first, second, third, fourth], true, new Set(), "modified")
  assert.equal(list.rows.length, 2)
  assert.ok(list.rows.every(row => row.type === "repository" && !row.expanded))
  checkNavigation(list, [])
})

test("single remaining matches and unknown repositories stay visible as individual rows", () => {
  const filtered = [first, local, entry("untracked")]
  const list = buildSkillList(filtered, true, new Set(["org/tools"]), "modified", true)
  assert.ok(list.rows.every(row => row.type === "skill" && !row.nested))
  checkNavigation(list, filtered)
})

test("flat search preserves order and leaves browsing and status filter folds intact", () => {
  for (const filtered of [false, true]) {
    const folds = new Set(["org/tools"])
    const list = buildSkillList(items, false, folds, "modified", filtered)
    assert.ok(list.rows.every(row => row.type === "skill" && !row.nested))
    checkNavigation(list, items)
    const restored = buildSkillList(items, true, folds, "modified", filtered)
    checkNavigation(restored, filtered ? [second, fourth, local] : [first, third, local])
  }
})

test("alphabetical order compares short repository names with individual skill names", () => {
  const alpha = entry("alpha", "aaa/zebra")
  const beta = entry("beta", "zzz/apple")
  const gamma = entry("gamma", "aaa/zebra")
  const single = entry("middle", "abc/anteater")
  const omega = entry("omega", "zzz/apple")
  const list = buildSkillList([alpha, beta, gamma, single, omega], true, new Set(), "alphabetical", true)
  checkNavigation(list, [beta, omega, single, alpha, gamma])
})
