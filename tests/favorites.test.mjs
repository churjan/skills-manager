import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"
import { runInNewContext } from "node:vm"
import ts from "typescript"

const compiled = ts.transpileModule(readFileSync(new URL("../src/lib/favorites.ts", import.meta.url), "utf8"), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText
const exports = {}
const storage = new Map()
runInNewContext(compiled, { exports, localStorage: {
  getItem: key => storage.get(key),
  setItem: (key, value) => storage.set(key, value),
} })
const { isFavorite, migrateFavorites, readFavorites, saveFavorites, setFavoriteTargets } = exports
const a = { name: "demo", target: "/a/demo", digest: "one" }
const b = { name: "demo", target: "/b/demo", digest: "two" }

test("favorites distinguish namesakes and survive document edits, renames and symlink aliases", () => {
  storage.clear()
  saveFavorites(setFavoriteTargets(readFavorites(), [a.target], true))
  const favorites = readFavorites()
  assert.equal(isFavorite(favorites, [a]), true)
  assert.equal(isFavorite(favorites, [b]), false)
  assert.equal(isFavorite(favorites, [{ ...a, digest: "changed", name: "renamed" }]), true)
  assert.equal(isFavorite(favorites, [{ ...a, directory: "/linked/demo", linked: true }]), true)
})

test("a merged group deduplicates targets and deleting one copy keeps the other favorite", () => {
  storage.clear()
  const paths = [a.target, a.target, b.target]
  const both = setFavoriteTargets(readFavorites(), paths, true)
  assert.equal(both.targets.size, 2)
  const remaining = setFavoriteTargets(both, [a.target], false)
  assert.equal(isFavorite(remaining, [a]), false)
  assert.equal(isFavorite(remaining, [b]), true)
  assert.equal(isFavorite(remaining, [a, b]), true)
  assert.equal(isFavorite(setFavoriteTargets(remaining, paths, false), [a, b]), false)
})

test("legacy favorites migrate all matching copies once and preserve missing names across restarts", () => {
  storage.set("favorite-skills", JSON.stringify(["demo", "missing", null, ""]))
  const migrated = migrateFavorites(readFavorites(), [a, b])
  assert.deepEqual([...migrated.targets], [a.target, b.target])
  saveFavorites(setFavoriteTargets(migrated, [a.target], false))
  const missing = { name: "missing", target: "/later" }
  const next = migrateFavorites(readFavorites(), [a, b, missing])
  assert.deepEqual([...next.targets], [b.target, missing.target])
  assert.equal(next.pendingNames.size, 0)
})
