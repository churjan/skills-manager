export type SkillSort = "modified" | "alphabetical"
type SortableSkill = { name: string; directory: string; modifiedAt: number | null; installedAt: number | null }

export function compareSkills(a: SortableSkill, b: SortableSkill, order: SkillSort) {
  if (order === "modified") {
    const difference = Math.max(b.modifiedAt ?? -1, b.installedAt ?? -1)
      - Math.max(a.modifiedAt ?? -1, a.installedAt ?? -1)
    if (difference) return difference
  }
  return a.name.toLowerCase().localeCompare(b.name.toLowerCase(), "en")
    || a.directory.localeCompare(b.directory)
}

const SORT_KEY = "skill-sort"

export function readSkillSort(): SkillSort {
  try { return localStorage.getItem(SORT_KEY) === "alphabetical" ? "alphabetical" : "modified" }
  catch { return "modified" }
}

export function saveSkillSort(order: SkillSort) {
  try { localStorage.setItem(SORT_KEY, order) } catch { /* Keep the selection for this session. */ }
}
