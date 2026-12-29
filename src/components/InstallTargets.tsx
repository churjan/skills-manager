import { useId, useRef, useState } from "react"
import { Select as SelectPrimitive } from "@base-ui/react/select"
import { Check, ChevronDown, ChevronRight, Folder, Globe, LockKeyhole, Settings2, X } from "lucide-react"
import agy from "@lobehub/icons-static-svg/icons/antigravity-color.svg"
import claude from "@lobehub/icons-static-svg/icons/claudecode-color.svg"
import gemini from "@lobehub/icons-static-svg/icons/geminicli-color.svg"
import codex from "@lobehub/icons-static-svg/icons/codex-color.svg"
import { Select, SelectButton, SelectContent } from "@/components/ui/select"
import { agentSource } from "@/lib/agentSources"
import { installLinks, type InstallTarget } from "@/lib/installSkills"

interface Props {
  targets: InstallTarget[]
  extra: string[]
  change: (agents: string[]) => void
  busy: boolean
  manage: () => void
}

const logos: Record<string,string> = { ".claude": claude, ".codex": codex, ".gemini": gemini, ".gemini/config": agy, ".antigravity-cli": agy }
export function targetInfo(target: InstallTarget) {
  const { name, logo } = agentSource(target.label)
  return { ...target, name: target.name || (target.label === ".gemini" ? "Gemini CLI" : name), logo: logos[target.label] ?? logo }
}

export function InstallTargets({ targets, extra, change, busy, manage }: Props) {
  const [open, setOpen] = useState(false)
  const trigger = useRef<HTMLButtonElement>(null)
  const hint = useId()
  const readers = targets.filter(t => t.usesShared).map(t => targetInfo(t).name)
  const allReaders = readers.join("、")
  const summary = readers.length > 4 ? readers.slice(0, 3).join("、") + " 等 " + readers.length + " 个 Agent" : allReaders
  const options = targets.filter(t => !t.usesShared).map(targetInfo)
  const selected = options.filter(target => target.shared || extra.includes(target.label))

  return <section className="install-targets" aria-label="安装目录">
    <span>安装到</span>
    <Select open={open} onOpenChange={setOpen}
      multiple disabled={busy} value={selected.map(target => target.label)}
      onValueChange={labels => change(installLinks(targets, labels))}>
      <div className="install-target-field">
        <SelectButton ref={trigger} className="install-target-trigger" aria-describedby={hint}
          aria-label={"安装到，已选 " + selected.map(target => target.name).join("、")}>
          <ChevronDown size={16} />
        </SelectButton>
        {selected.map(({ label, name, logo, path, shared }) =>
          <span key={label} className="install-chip" data-shared={shared} title={path}>
            {logo ? <img src={logo} alt="" /> : shared ? <Globe size={16} /> : <Folder size={16} />}
            <span>{name}</span>
            {shared ? <LockKeyhole size={12} aria-label="共享目录，始终选中" />
              : <button type="button" disabled={busy} aria-label={"移除 " + name} title={path}
                onClick={() => {
                  change(extra.filter(agent => agent !== label))
                  trigger.current?.focus()
                }}><X size={13} /></button>}
          </span>)}
      </div>
      <SelectContent side="top" sideOffset={7} alignItemWithTrigger={false} className="install-target-menu"
        footer={<div className="mg-menu-footer">
          <button className="mg-manage" type="button" onClick={() => { setOpen(false); manage() }}>
            <Settings2 size={16}/>管理 Agent<ChevronRight size={15}/>
          </button>
        </div>}>
        {options.map(({ label, name, logo, path, shared }) =>
          <SelectPrimitive.Item key={label} label={name} value={label} disabled={shared} title={shared && allReaders ? allReaders + " 可直接使用" : name + " · " + path}
            className="install-target-option" data-shared={shared}>
            <span className="install-target-check" aria-hidden="true">
              <SelectPrimitive.ItemIndicator><Check size={12} strokeWidth={2.8} /></SelectPrimitive.ItemIndicator>
            </span>
            {logo ? <img src={logo} alt="" /> : shared ? <Globe size={16} /> : <Folder size={16} />}
            <SelectPrimitive.ItemText className="truncate">{name}</SelectPrimitive.ItemText>
            {shared && <span className="install-badge">共享</span>}
            <code title={path}>{path}</code>
            {shared && summary && <span className="install-shared-readers">{summary} 可直接使用</span>}
          </SelectPrimitive.Item>)}
      </SelectContent>
    </Select>
    <p id={hint}>技能保存在 Agents 共享目录。勾选其他目录可创建链接。</p>
  </section>
}
