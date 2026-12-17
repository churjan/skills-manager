import githubIcon from "@lobehub/icons-static-svg/icons/github.svg"
import { ChevronRight } from "lucide-react"
import Highlighter from "react-highlight-words"
import { RepositoryAvatar } from "@/components/RepositoryAvatar"
import { SkillChangeTime } from "@/components/SkillChangeTime"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { TableCell, TableRow } from "@/components/ui/table"
import type { Skill } from "@/lib/model"

type RepositoryRowProps = {
  repository: string
  expanded: boolean
  items: { directories: Skill[]; unread: boolean; hasUpdate: boolean }[]
  searchWords: string[]
  now: number
  onToggle: (repository: string) => void
}

export function RepositoryRow({ repository, expanded, items, searchWords, now, onToggle }: RepositoryRowProps) {
  const [owner, name] = repository.split("/")
  const unread = items.filter(item => item.unread).length
  const updates = items.filter(item => item.hasUpdate).length
  const status = [
    `${items.length} 个技能`,
    unread && `${unread} 个新装`,
    updates && `${updates} 个有更新`,
  ].filter(Boolean).join("，")

  // A search for owner/repo should highlight both halves in their respective columns.
  const words = searchWords.flatMap(word => word.split("/")).filter(Boolean)
  function highlight(text: string) {
    return words.length ? <Highlighter autoEscape searchWords={words} textToHighlight={text} /> : text
  }

  return <TableRow
    className="repository-row cursor-pointer border-list-divider hover:bg-muted"
    onClick={() => onToggle(repository)}
  >
    <TableCell className="py-0">
      <Button
        variant="ghost"
        className="repository-toggle"
        aria-expanded={expanded}
        aria-label={`${repository}，${status}`}
        title={`${repository} · ${status}`}
      >
        <ChevronRight data-icon="inline-start" className="group-aria-expanded/button:rotate-90" />
        <RepositoryAvatar owner={owner} />
        <span className="truncate">{highlight(name)}</span>
        <Badge variant="secondary" className="repository-count">{items.length}</Badge>
        {!expanded && unread > 0 && <span className="unread-dot" aria-hidden="true" />}
        {!expanded && updates > 0 && <span className="update-dot" aria-hidden="true" />}
      </Button>
    </TableCell>
    <TableCell className="px-[16px]">
      <div className="repository-owner" title={repository}>
        <img src={githubIcon} alt="GitHub" className="size-[14px] shrink-0" />
        <span className="truncate">{highlight(owner)}</span>
      </div>
    </TableCell>
    <TableCell className="px-[16px] text-right">
      <SkillChangeTime aggregate directories={items.flatMap(item => item.directories)} now={now} />
    </TableCell>
  </TableRow>
}
