import { useState } from "react"
import { Folder, RotateCw, ChevronDown, Search, X } from "lucide-react"
import { targetInfo } from "@/components/InstallTargets"
import type { InstallTarget } from "@/lib/installSkills"
import "./AgentSettings.css"

export function AgentSettings({ targets, change, detect, detecting, busy }: {
  targets?: InstallTarget[]
  change: (next: InstallTarget[]) => void
  detect: () => void
  detecting: boolean
  busy: boolean
}) {
  const [expanded, setExpanded] = useState(false)
  const [search, setSearch] = useState("")
  const query = search.trim().toLowerCase()
  const items = targets?.filter(t => !t.shared) ?? []
  const matches = items.filter(t => [targetInfo(t).name, t.path, t.label].some(v => v.toLowerCase().includes(query)))
  const custom = matches.filter(t => t.custom)
  const detected = matches.filter(t => t.detected && !t.custom)
  const others = matches.filter(t => !t.detected && !t.custom)
  const visible = others.filter((t, i) => i < 3 || t.enabled)
  const hidden = others.length - visible.length
  function row(item: InstallTarget) {
    const { label, logo, name, path, enabled } = targetInfo(item)
    const description = item.usesShared ? "在 Agents 下显示 " + name : "显示安装选项 " + name
    return <div className="mg-row" key={label}>
      <button className="mg-entry" role="switch" aria-label={description + " " + path}
        aria-checked={enabled} disabled={busy}
        title={description + " · " + path} onClick={() => change(items.map(t => t === item ? { ...t, enabled: !enabled } : t))}>
        {logo ? <img src={logo} alt="" /> : <Folder size={18}/>}
        <span>{name}</span>
        {item.usesShared && <span className="install-badge">共享</span>}
        <code>{path}</code><i aria-hidden="true"/>
      </button>
      {item.custom && <button className="mg-remove" disabled={busy} aria-label={"移除 " + name}
        title="从列表移除，保留本地文件" onClick={() => change(items.filter(t => t !== item))}><X size={15}/></button>}
    </div>
  }
  return <>
    <div className="mg-info">
      <label className="mg-search"><Search size={15}/>
        <input type="search" placeholder="搜索 Agent 或目录" aria-label="搜索 Agent 或目录" value={search}
          onChange={e => setSearch(e.target.value)}/>
      </label>
      <button disabled={busy} onClick={detect}><RotateCw size={14} className={detecting ? "animate-spin" : ""}/>
        {detecting ? "检测中…" : "重新检测"}</button>
    </div>
    <section className="mg-agents" key={query}>
    <p className="mg-desc">根据配置路径检测，卸载后残留的目录也可能被识别。开关只控制「安装到」中的显示。</p>
    {targets && <>
      {custom.length > 0 && <><h3>自定义目录 <small>{custom.length}</small></h3>
        <div className="mg-group">{custom.map(row)}</div></>}
      {query && !matches.length && <p className="mg-empty">没有匹配的 Agent 或目录。</p>}
      {(detected.length > 0 || !query) && <><h3>已检测到 <small>{detected.length}</small></h3>
        {detected.length ? <div className="mg-group">{detected.map(row)}</div>
          : <p className="text-muted-foreground">没有检测到 Agent，可在下方选择要显示的工具。</p>}</>}
      {others.length > 0 && <><h3>其他 Agent <small>{others.length}</small></h3>
        <div className="mg-group">
          {(expanded || query ? others : visible).map(row)}
          {!query && hidden > 0 && <button className="mg-more" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
            <ChevronDown size={14} className={expanded ? "rotate-180" : ""}/>{expanded ? "收起" : "显示其余 " + hidden + " 个"}
          </button>}
        </div></>}
    </>}
  </section>
  </>
}
