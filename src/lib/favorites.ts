import type { Skill } from "./model"

const FAVORITES_KEY = "favorite-skills"

type Favorites = {
  targets: Set<string>
  pendingNames: Set<string>
}

function strings(value: unknown): Set<string> {
  return new Set(Array.isArray(value)
    ? value.filter((item): item is string => typeof item === "string" && item.length > 0)
    : [])
}

export function readFavorites(): Favorites {
  try {
    const value = JSON.parse(localStorage.getItem(FAVORITES_KEY) ?? "[]")
    return {
      targets: strings(value?.targets),
      pendingNames: strings(Array.isArray(value) ? value : value?.pendingNames),
    }
  } catch { return { targets: new Set(), pendingNames: new Set() } }
}

export function saveFavorites({ targets, pendingNames }: Favorites) {
  try {
    localStorage.setItem(FAVORITES_KEY, JSON.stringify({ targets: [...targets], pendingNames: [...pendingNames] }))
  } catch { /* Keep the selection for this session. */ }
}

// Old favorites applied to every copy with the same name. Resolve each name
// once, keeping missing skills pending until a later scan finds them.
export function migrateFavorites(previous: Favorites, skills: Skill[]): Favorites {
  if (!previous.pendingNames.size) return previous
  const targets = new Set(previous.targets)
  const pendingNames = new Set(previous.pendingNames)
  for (const { name, target } of skills) {
    if (!previous.pendingNames.has(name)) continue
    targets.add(target)
    pendingNames.delete(name)
  }
  return pendingNames.size === previous.pendingNames.size ? previous : { targets, pendingNames }
}

export function isFavorite(favorites: Favorites, directories: Skill[]) {
  return directories.some(({ target }) => favorites.targets.has(target))
}

export function setFavoriteTargets(previous: Favorites, paths: string[], favorite: boolean): Favorites {
  const targets = new Set(previous.targets)
  for (const path of paths) {
    if (favorite) targets.add(path)
    else targets.delete(path)
  }
  return targets.size === previous.targets.size ? previous : { ...previous, targets }
}
