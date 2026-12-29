import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"
import { runInNewContext } from "node:vm"
import ts from "typescript"

const src = readFileSync(new URL("../src/lib/installSkills.ts", import.meta.url), "utf8")
const js = ts.transpileModule(src, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText
const exports = {}
const store = new Map()
runInNewContext(js, { exports, localStorage: {getItem: k => store.get(k), setItem: (k, v) => store.set(k, v)} })
const { isRepositoryInput, sourceError, installSelection, installTargets, installLinks, lastLinks, rememberLinks, refreshAgents } = exports

const directories = [
  { label: ".codebuddy", enabled: true, detected: false },
  { label: ".claude", enabled: false, detected: true },
  { label: ".openclaw", enabled: true, detected: true },
  { label: ".agents", shared: true },
  { label: "custom:xyz", enabled: true, custom: true },
]

test("show shared first, enabled detected agents, manual choices and custom paths", () => {
  assert.deepEqual(Array.from(installTargets(directories), t => t.label), [".agents", ".openclaw", ".codebuddy", "custom:xyz"])
  assert.equal(directories[0].label, ".codebuddy")
  assert.deepEqual(Array.from(installTargets(directories.map(t => ({...t, enabled:false}))), t => t.label), [".agents"])
})

test("shared agents stay visible but never restore old install links", () => {
  const readers = [".cursor", ".codex", ".cline", ".warp", ".config/devin"]
    .map(label => ({ label, enabled: true, usesShared: true }))
  const all = [...readers, { label: ".agents", shared: true }, { label: ".claude", enabled: true }]
  rememberLinks([...all.map(t => t.label), ".workbuddy", ".replit"])
  assert.equal(installTargets(all).length, all.length)
  assert.deepEqual([...lastLinks(all)], [".claude"])
  assert.deepEqual([...installLinks(readers, readers.map(t => t.label))], [])
  rememberLinks([])
})

test("custom destinations keep one selection across registry upgrades", () => {
  const claude = { label: ".claude", enabled: true, previousLabel: "custom:old-claude" }
  const project = { label: "custom:project", previousLabel: ".replit", custom: true, enabled: true }
  rememberLinks(["custom:old-claude", ".claude", ".replit"])
  assert.deepEqual([...lastLinks([claude, project])], [".claude", "custom:project"])
  assert.deepEqual([...lastLinks([{ ...claude, enabled: false }])], [])
  rememberLinks([])
})

test("remembered links exclude disabled, stale, shared and duplicate IDs", () => {
  rememberLinks([".agents", ".openclaw", ".claude", ".obsolete", ".openclaw", "custom:xyz"])
  assert.deepEqual([...lastLinks(directories)], [".openclaw", "custom:xyz"])
  assert.deepEqual([...installLinks(directories, [])], [])
  rememberLinks([])
  assert.deepEqual([...lastLinks(directories)], [])
})

test("redetection keeps edited switches, new custom paths and removed custom choices", () => {
  const fresh = [{label:".claude", detected:false, enabled:true}, {label:".new", detected:true, enabled:true},
    {label:"custom:old", custom:true}]
  const result = refreshAgents(directories, fresh)
  assert.deepEqual(Array.from(result,t => t.label), [".claude",".new","custom:xyz"])
  assert.equal(result[0].enabled, false)
  assert.equal(result[0].detected, false)
  assert.equal(result[1].enabled, true)
})

test("pasted sources go to repository parsing, ordinary keywords stay in search", () => {
  for (const value of [
    " org/repo ", "org/repo@react", "https://github.com/org/repo/tree/main/skills/test",
    "https://skills.sh/org/repo/test", "npx skills add org/repo --skill test",
  ]) {
    assert.equal(isRepositoryInput(value), true)
    assert.equal(sourceError("github", value.trim()), "")
  }
  for (const query of ["design", "visual design", "设计"]) assert.equal(isRepositoryInput(query), false)
})

test("keep local paths and command chains away from keyword search", () => {
  assert.ok(sourceError("online", "C:\\Users\\A\\skills"))
  assert.ok(sourceError("online", "~/agent-skills"))
  assert.ok(sourceError("online", "/tmp/skills"))
  assert.ok(sourceError("online", "a".repeat(101)))
  assert.equal(sourceError("local", "C:\\Local\\demo.zip"), "")
  assert.ok(sourceError("github", "npx skills add org/repo && echo extra"))
  assert.ok(sourceError("github", "npx skills add org/repo\n--skill test"))
  assert.ok(sourceError("github", "npx other-package org/repo"))
})

test("installed and ambiguous skills never get picked by select all", () => {
  const items = [
    { id: "a", name: "PDF", installed: true },
    { id: "b", name: "docs" }, { id: "c", name: "Docs" }, { id: "d", name: "slides" },
  ]
  const blank = installSelection(items, new Set())
  assert.equal(blank.duplicateNames.has("docs"), true)
  assert.deepEqual([...blank.bulk], ["d"])
  assert.ok(blank.blocked(items[0]))
  const one = installSelection(items, new Set(["b", "stale", "a"]))
  assert.ok(one.blocked(items[2]))
  assert.equal(one.blocked(items[1]), "")
  assert.deepEqual([...one.selected], ["b"])
  assert.deepEqual([...one.bulk], ["b", "d"])
  const selected = installSelection(items, new Set(one.bulk))
  assert.equal(selected.all, true)
  assert.equal(selected.bulk.length, 0)
})
