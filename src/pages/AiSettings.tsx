import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { Bot, Cpu, Globe, Pencil, Plus, Trash2, X } from "lucide-react"
import { AgentSettings } from "@/components/AgentSettings"
import { lastLinks, rememberLinks, refreshAgents, type InstallTarget } from "@/lib/installSkills"
import { AiModelEditor } from "@/components/AiModelEditor"
import { providerFor, type SettingsView } from "@/lib/aiModels"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { Empty, EmptyDescription } from "@/components/ui/empty"
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Item, ItemActions, ItemContent, ItemDescription, ItemGroup, ItemMedia, ItemTitle } from "@/components/ui/item"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"

export function AiSettings({ close, changed, saved, startOnAgents, agentsSaved }: {
  startOnAgents: boolean
  agentsSaved: () => void
  close: () => void; changed: (settings: SettingsView) => void; saved: (settings: SettingsView) => void
}) {
  const [config, setConfig] = useState<SettingsView | null>(null)
  const [editor, setEditor] = useState<string | null>(null)
  const [active, setActive] = useState<string | null>(null)
  const [automatic, setAutomatic] = useState(true)
  const [removing, setRemoving] = useState("")
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [agents, showAgents] = useState(startOnAgents)
  const [targets, setTargets] = useState<InstallTarget[]>()
  const [dirty, setDirty] = useState(false)
  const [detecting, setDetecting] = useState(false)
  const [agentError, setAgentError] = useState("")

  async function detect() {
    setDetecting(true)
    setAgentError("")
    try {
      const fresh = await invoke<InstallTarget[]>("list_install_targets")
      setTargets(old => old && dirty ? refreshAgents(old, fresh) : fresh)
    } catch (reason) { setAgentError(String(reason)) }
    finally { setDetecting(false) }
  }
  useEffect(() => {
    if (agents && !targets && !detecting && !agentError) void detect()
  }, [agents, targets, detecting, agentError])

  function editAgents(next: InstallTarget[]) {
    setTargets(next)
    setDirty(true)
    setAgentError("")
  }
  async function addDirectory() {
    if (!targets) return
    setBusy(true)
    setAgentError("")
    try {
      const picked = await invoke<InstallTarget | null>("pick_agent_directory")
      if (!picked) return
      if (targets.some(t => t.label === picked.label)) return setAgentError("这个目录已经添加。")
      editAgents([...targets, picked])
      document.querySelector(".mg-agents")?.scrollTo(0, 0)
    } catch (reason) { setAgentError(String(reason)) }
    finally { setBusy(false) }
  }

  function load(view: SettingsView) {
    setConfig(view)
    setActive(view.activeModel)
    setAutomatic(view.autoGenerate)
  }
  useEffect(() => {
    let current = true
    invoke<SettingsView>("ai_settings").then(view => { if (current) load(view) })
      .catch(reason => { if (current) setError(String(reason)) })
    return () => { current = false }
  }, [])

  function openEditor(id = "") {
    setRemoving("")
    setError("")
    setEditor(id)
  }
  function updateModels(view: SettingsView) {
    const next = active !== config?.activeModel && view.models.some(m => m.id === active)
      ? active : view.activeModel
    setConfig(view)
    setActive(next)
    setAutomatic(automatic !== config?.autoGenerate ? automatic : view.autoGenerate)
    changed(view)
  }
  async function remove(id: string) {
    setBusy(true)
    setError("")
    try {
      const view = await invoke<SettingsView>("remove_ai_model", { id })
      updateModels(view)
      setRemoving("")
    } catch (reason) { setError(String(reason)) }
    finally { setBusy(false) }
  }
  async function save() {
    setBusy(true)
    setError("")
    try {
      if (config && (active !== config.activeModel || automatic !== config.autoGenerate)) {
        const view = await invoke<SettingsView>("save_ai_preferences", { activeModel: active, autoGenerate: automatic })
        load(view)
        saved(view)
      }
      if (targets && (dirty || agents)) {
        try {
          await invoke("save_agents", {
            enabled: targets.filter(t => !t.shared && t.enabled).map(t => t.label),
            custom: targets.filter(t => t.custom).map(t => t.label),
          })
          rememberLinks(lastLinks(targets))
          agentsSaved()
        } catch (reason) {
          showAgents(true)
          setAgentError(String(reason))
        }
        return
      }
      close()
    } catch (reason) { showAgents(false); setError(String(reason)) }
    finally { setBusy(false) }
  }

  if (editor !== null) {
    return <AiModelEditor id={editor || undefined} close={() => setEditor(null)} saved={view => {
      updateModels(view)
      setEditor(null)
    }} />
  }
  const activeInfo = config?.models.find(m => m.id === active)
  const activeProvider = activeInfo && providerFor(activeInfo.baseUrl)
  return <Dialog open onOpenChange={(open, event) => {
    if (busy) event.cancel()
    else if (!open) close()
  }}>
    <DialogContent className="agent-mg" showCloseButton={false}>
      <header><DialogTitle>设置</DialogTitle>
        <button aria-label="关闭" disabled={busy} onClick={close}><X size={17}/></button>
      </header>
      <nav aria-label="设置分类">
        <button aria-pressed={!agents} className={!agents ? "active" : ""} disabled={busy} onClick={() => showAgents(false)}><Cpu/>AI 模型</button>
        <button aria-pressed={agents} className={agents ? "active" : ""} disabled={busy} onClick={() => showAgents(true)}><Bot/>Agent 管理</button>
      </nav>
      {agents ? <AgentSettings targets={targets} change={editAgents} detect={detect}
        detecting={detecting} busy={busy || detecting}/> : <div className="mg-models settings-dialog px-6">
      {config && <div>
        <section aria-labelledby="models-heading" className="pt-6">
          <div className="mb-3 flex items-center justify-between gap-3">
            <h3 id="models-heading" className="text-sm font-medium">模型列表</h3>
            <Button variant="outline" size="sm" disabled={busy} onClick={() => openEditor()}><Plus data-icon="inline-start" />添加模型</Button>
          </div>
          {config.models.length ? <ItemGroup className="max-h-56 gap-0 divide-y divide-border/70 overflow-y-auto rounded-lg border border-border">
            {config.models.map(m => <Item key={m.id} role="listitem" className="gap-3 rounded-none p-3">
              <ItemMedia className="size-10 shrink-0 items-center justify-center rounded-lg bg-accent" aria-hidden="true">
                {providerFor(m.baseUrl)?.logo ? <img src={providerFor(m.baseUrl)?.logo} alt="" className="size-6 object-contain" /> : <Globe className="size-5 text-muted-foreground" />}
              </ItemMedia>
              <ItemContent className="min-w-0 gap-0">
                <ItemTitle className="w-auto max-w-full truncate text-sm leading-5 font-medium" title={m.baseUrl}>{providerFor(m.baseUrl)?.name ?? m.baseUrl}</ItemTitle>
                <ItemDescription className="truncate text-xs leading-5" title={m.model}>{m.model}</ItemDescription>
              </ItemContent>
              <ItemActions>
                {removing === m.id ? <>
                  <Button size="xs" variant="destructive" disabled={busy} onClick={() => void remove(m.id)}>确认移除</Button>
                  <Button size="xs" variant="ghost" disabled={busy} onClick={() => setRemoving("")}>取消</Button>
                </> : <>
                  <Button size="icon-sm" variant="ghost" aria-label={"编辑 " + m.model} disabled={busy} onClick={() => openEditor(m.id)}><Pencil /></Button>
                  <Button size="icon-sm" variant="ghost" aria-label={"移除 " + m.model} disabled={busy} onClick={() => setRemoving(m.id)}><Trash2 /></Button>
                </>}
              </ItemActions>
            </Item>)}
          </ItemGroup> : <Empty className="rounded-md border border-solid border-border bg-muted/40 p-3">
            <EmptyDescription>尚未添加模型</EmptyDescription>
          </Empty>}
        </section>
        <FieldGroup className="gap-5 py-6">
          <Field>
            <FieldLabel htmlFor="active-model" className="shrink-0">使用的模型</FieldLabel>
            <Select value={active} disabled={!config.models.length || busy} onValueChange={setActive}>
              <SelectTrigger id="active-model" className="w-full min-w-0" title={activeInfo?.baseUrl}>
                {activeInfo && (activeProvider ? <img src={activeProvider.logo} alt="" className="size-4 shrink-0 object-contain" /> : <Globe aria-hidden="true" />)}
                <SelectValue className="min-w-0 truncate" placeholder="选择模型">{activeInfo?.model}</SelectValue>
              </SelectTrigger>
              <SelectContent align="start" alignItemWithTrigger={false}>
                <SelectGroup>{config.models.map(m => {
                  const provider = providerFor(m.baseUrl)
                  return <SelectItem key={m.id} value={m.id} label={m.model} title={m.baseUrl}>
                    {provider ? <img src={provider.logo} alt="" className="size-4 shrink-0 object-contain" /> : <Globe aria-hidden="true" />}
                    {m.model}
                  </SelectItem>
                })}</SelectGroup>
              </SelectContent>
            </Select>
          </Field>
          <Field orientation="horizontal" data-disabled={busy || !active}>
            <Checkbox id="summary-auto" disabled={busy || !active} checked={automatic}
              onCheckedChange={setAutomatic} />
            <FieldLabel htmlFor="summary-auto">自动生成技能介绍</FieldLabel>
          </Field>
        </FieldGroup>
      </div>}
      </div>}
      {agents && agentError && <p className="mg-error" role="alert">{agentError}</p>}
      {!agents && error && (
        <Alert variant="destructive" className="mx-[24px] mb-[16px]">
          <AlertDescription className="text-sm">{error}</AlertDescription>
        </Alert>
      )}
      <footer>
        {agents && <button className="mg-add" disabled={busy || detecting || !targets} onClick={addDirectory}>
          <Plus size={15}/>添加自定义目录</button>}
        <button disabled={busy} onClick={close}>取消</button>
        <button className="mg-save" disabled={busy || detecting || (agents ? !targets : !config)} onClick={save}>保存</button>
      </footer>
    </DialogContent>
  </Dialog>
}
