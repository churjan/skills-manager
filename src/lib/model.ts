import { agentSource } from "./agentSources"

export interface Skill {
  name: string
  description: string
  directory: string
  target: string
  linked: boolean
  root: string
  label: string
  body: string
  digest: string
  repository: string | null
  version: string | null
  lockName: string | null
  modifiedAt: number | null
  installedAt: number | null
  hasUpdateBackup?: boolean
}

export type SkillUpdateStatus = "latest" | "auto" | "manual"

export interface SkillUpdate {
  status: SkillUpdateStatus
  markers?: string[]
}

export interface Inventory {
  skills: Skill[]
  errors: string[]
}

export function hasUpdate(update?: SkillUpdate) {
  return update?.status === "auto" || update?.status === "manual"
}

export function groupSkillDirectories(skills: Skill[]) {
  const groups = new Map<string, [Skill, ...Skill[]]>()
  for (const skill of skills) {
    const key = JSON.stringify([skill.name, skill.digest, skill.digest ? "" : skill.target || skill.directory])
    const group = groups.get(key)
    if (group) group.push(skill)
    else groups.set(key, [skill])
  }
  return [...groups.entries()]
}

export function matches(skill: Skill, words: readonly string[], summary = "", repository = "") {
  const fields = [skill.name, skill.description, summary, skill.directory, skill.target, skill.label, agentSource(skill.label).name, repository]
  const haystack = fields.join(" ").toLowerCase()
  return words.every(word => haystack.includes(word))
}
