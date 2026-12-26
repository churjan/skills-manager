import { diffChars, diffLines } from "diff"

export type DiffLine = {
  sign: "+" | "-" | " "
  old?: number
  current?: number
  text: string
  ending?: string
  parts?: { text: string; changed: boolean }[]
}

export type Fold = {
  sign: "…"
  old: number
  current: number
  lines: string[]
}

const maxRows = 2400

// Only emphasize edits within similar replacement lines. A rewrite or translation
// already has a full-row background and gains little from character highlights.
function highlight(old: DiffLine, current: DiffLine) {
  if (!old.text || !current.text || old.text === current.text || old.text.length + current.text.length > 2000) return
  const parts = diffChars(old.text, current.text, { maxEditLength: 96, timeout: 5 })
  if (!parts || parts.length > 48) return
  const shared = parts.reduce((n, p) => n + (p.added || p.removed ? 0 : p.value.length), 0)
  if (shared < Math.max(old.text.length, current.text.length) / 2) return
  old.parts = parts.filter(p => !p.added).map(p => ({ text: p.value, changed: p.removed }))
  current.parts = parts.filter(p => !p.removed).map(p => ({ text: p.value, changed: p.added }))
}

// Keep the hidden context so expanding a block needs no new file or network read.
export function localDiff(before: string, after: string) {
  const chunks = diffLines(before, after, { timeout: 120, maxEditLength: 1600 })
  if (!chunks) return null
  const rows: (DiffLine | Fold)[] = []
  let old = 1, current = 1, added = 0, deleted = 0, hidden = 0
  let removed: DiffLine[] = []
  const deadline = Date.now() + 40
  for (const [i, chunk] of chunks.entries()) {
    const sign = chunk.added ? "+" : chunk.removed ? "-" : " "
    const head = sign === " " && i > 0 ? 3 : 0
    const tail = sign === " " && i < chunks.length - 1 ? 3 : 0
    const skip = sign === " " ? chunk.count - head - tail : 0
    const lines = chunk.value.split("\n")
    if (!chunk.added) removed = []
    for (let j = 0; j < chunk.count; j++) {
      if (rows.length >= maxRows) return null
      if (skip > 1 && j === head) {
        rows.push({ sign: "…", old, current, lines: lines.slice(j, j + skip) })
        hidden += skip
        old += skip
        current += skip
        j += skip - 1
        continue
      }
      const line = lines[j]
      const end = j === lines.length - 1 ? "末尾无换行" : line.endsWith("\r") ? "CRLF" : undefined
      const row: DiffLine = {
        sign, old: chunk.added ? undefined : old++, current: chunk.removed ? undefined : current++,
        text: end === "CRLF" ? line.slice(0, -1) : line,
        ending: sign === " " ? undefined : end,
      }
      rows.push(row)
      if (chunk.added) {
        added++
        if (removed[j] && Date.now() < deadline) highlight(removed[j], row)
      }
      if (chunk.removed) {
        deleted++
        removed.push(row)
      }
    }
  }
  return { rows, added, deleted, hidden, compactContext: rows.length + hidden > maxRows }
}
