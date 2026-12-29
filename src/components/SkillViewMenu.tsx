import { Menu } from "@base-ui/react/menu"
import { ArrowDownAZ, Check, ChevronDown, Clock, List, ListTree, SlidersHorizontal, type LucideIcon } from "lucide-react"
import { Button } from "@/components/ui/button"
import type { SkillSort } from "@/lib/skillSort"

export type SkillView = "repository" | "flat"

type SkillViewMenuProps = {
  sortOrder: SkillSort
  view: SkillView
  searching: boolean
  onSortChange: (order: SkillSort) => void
  onViewChange: (view: SkillView) => void
}

function ViewOption({ value, icon: Icon, label }: {
  value: SkillSort | SkillView
  icon: LucideIcon
  label: string
}) {
  return (
    <Menu.RadioItem
      value={value}
      className="flex h-[34px] cursor-pointer items-center gap-2.5 rounded-[5px] px-2.5 text-[13px] outline-none select-none data-highlighted:bg-secondary"
    >
      <Icon className="size-[15px]" />
      {label}
      <Menu.RadioItemIndicator className="ml-auto">
        <Check className="size-[15px]" strokeWidth={2.5} />
      </Menu.RadioItemIndicator>
    </Menu.RadioItem>
  )
}

export function SkillViewMenu({ sortOrder, view, searching, onSortChange, onViewChange }: SkillViewMenuProps) {
  return (
    <Menu.Root>
      <Menu.Trigger render={<Button variant="outline" className="h-[32px] gap-2 px-[10px] text-[13px]" />}>
        <SlidersHorizontal />视图<ChevronDown />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner align="end" sideOffset={6} className="z-50">
          <Menu.Popup className="max-h-(--available-height) w-[224px] overflow-y-auto rounded-[9px] bg-popover p-1.5 text-popover-foreground shadow-(--shadow-level-5) outline-none">
            <Menu.RadioGroup value={sortOrder} onValueChange={onSortChange}>
              <Menu.GroupLabel className="px-2.5 py-1.5 text-[12px] font-medium text-muted-foreground">排序方式</Menu.GroupLabel>
              <ViewOption value="modified" icon={Clock} label="本地变更" />
              <ViewOption value="alphabetical" icon={ArrowDownAZ} label="字母顺序" />
            </Menu.RadioGroup>
            <Menu.Separator className="mx-1.5 my-1 h-px bg-border" />
            <Menu.RadioGroup value={view} onValueChange={onViewChange}>
              <Menu.GroupLabel className="px-2.5 py-1.5 text-[12px] font-medium text-muted-foreground">分组方式</Menu.GroupLabel>
              <ViewOption value="repository" icon={ListTree} label="按仓库分组" />
              <ViewOption value="flat" icon={List} label="不分组" />
            </Menu.RadioGroup>
            {searching && view === "repository" && (
              <p className="px-2.5 py-1.5 text-[12px] text-muted-foreground">搜索时暂不分组，清空后恢复。</p>
            )}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  )
}
