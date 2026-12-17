import type { SkillSort } from "./skillSort"

// A single skill may be installed in several agents. Avoid picking an arbitrary
// repository when those installations disagree.
export function repositorySlug(directories: readonly { repository: string | null }[]) {
  let slug: string | null = null
  for (const { repository } of directories) {
    if (!repository) continue
    const match = /^https:\/\/github\.com\/([\w.-]+)\/([\w.-]+)\/?$/i.exec(repository)
    if (!match) return null
    const name = match[2].replace(/\.git$/i, "")
    if (!name || [".", ".."].includes(name) || [".", ".."].includes(match[1])) return null
    const next = `${match[1]}/${name}`
    if (slug && slug.toLowerCase() !== next.toLowerCase()) return null
    slug ??= next
  }
  return slug
}

type ListItem = { skill: { name: string }; repository: string | null }
type Section<T> = { repository: string | null; items: T[] }
type ListRow<T> =
  | { type: "repository"; repository: string; expanded: boolean; items: T[] }
  | { type: "skill"; item: T; nested: boolean; index: number }

function sectionName<T extends ListItem>({ repository, items }: Section<T>) {
  return repository && items.length > 1 ? repository.split("/")[1] : items[0].skill.name
}

// Input is already filtered and sorted. First occurrence puts a repository
// at its most recently changed member's position in the time sort.
// Exceptions are manually opened repositories when browsing, or manually
// closed ones when search or filters automatically expand matching groups.
export function buildSkillList<T extends ListItem>(
  items: readonly T[], grouped: boolean, exceptions: ReadonlySet<string>, sortOrder: SkillSort, autoExpand = false,
) {
  const sections: Section<T>[] = []
  const repositories = new Map<string, Section<T>>()
  for (const item of items) {
    const slug = grouped && item.repository?.toLowerCase()
    const section = slug && repositories.get(slug)
    if (section) {
      section.items.push(item)
    } else {
      const next = { repository: item.repository, items: [item] }
      sections.push(next)
      if (slug) repositories.set(slug, next)
    }
  }
  if (grouped && sortOrder === "alphabetical") {
    const collator = new Intl.Collator("en", { sensitivity: "base" })
    sections.sort((a, b) => collator.compare(sectionName(a), sectionName(b)))
  }

  // Keyboard navigation and aria-activedescendant must skip headers and
  // collapsed children, and follow the actual rendered order.
  const rows: ListRow<T>[] = []
  const skills: T[] = []
  for (const { repository, items } of sections) {
    const nested = items.length > 1
    if (repository && nested) {
      const expanded = exceptions.has(repository.toLowerCase()) ? !autoExpand : autoExpand
      rows.push({ type: "repository", repository, expanded, items })
      if (!expanded) continue
    }
    for (const item of items) {
      rows.push({ type: "skill", item, nested, index: skills.length })
      skills.push(item)
    }
  }
  return { rows, skills }
}
