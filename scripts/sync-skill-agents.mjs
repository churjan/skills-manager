// Release-time import only. The app never fetches or executes a remote directory list.
import { readFile, writeFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"
import ts from "typescript"

const version = "v1.13.0"
const source = "https://raw.githubusercontent.com/vercel-labs/skills/" + version + "/"
const output = fileURLToPath(new URL("../src-tauri/src/install/catalog.rs", import.meta.url))

// Stable preference and icon keys. Never use these as detection or install paths.
const labels = new Map(Object.entries({
  "amp": ".config/agents",
  "antigravity": ".gemini/config",
  "claude-code": ".claude",
  "codearts-agent": ".codeartsdoer",
  "command-code": ".commandcode",
  "cortex": ".snowflake/cortex",
  "crush": ".config/crush",
  "deepagents": ".deepagents/agent",
  "devin": ".config/devin",
  "droid": ".factory",
  "gemini-cli": ".gemini",
  "github-copilot": ".copilot",
  "goose": ".config/goose",
  "hermes-agent": ".hermes",
  "kimi-code-cli": ".kimi-code",
  "kiro-cli": ".kiro",
  "minimax-code": ".minimax",
  "mistral-vibe": ".vibe",
  "mux": ".xum",
  "opencode": ".config/opencode",
  "pi": ".pi/agent",
  "qwen-code": ".qwen",
  "windsurf": ".codeium/windsurf",
  "inference-sh": ".inferencesh"
}))

// Parse the pinned TypeScript as data, without importing or executing it.
// Fail on unfamiliar callbacks so a release cannot silently guess a marker.
function parseDetectors(source) {
  const file = ts.createSourceFile("definitions.ts", source, ts.ScriptTarget.Latest)
  const specs = file.statements.filter(ts.isVariableStatement)
    .flatMap(stmt => [...stmt.declarationList.declarations])
    .find(decl => decl.name.getText(file) === "AGENT_SPECS")?.initializer
  if (!specs || !ts.isObjectLiteralExpression(specs)) throw new Error("Missing AGENT_SPECS")
  return new Map(specs.properties.map(prop => {
    const detect = prop.initializer.properties.find(p => p.name?.text === "detect")
    if (!detect) throw new Error("Missing detector for " + prop.name.text)
    const expr = detect.initializer
    if (ts.isStringLiteral(expr)) return [prop.name.text, [expr.getText(file)]]
    if (!ts.isArrowFunction(expr)) throw new Error("Unsupported detector for " + prop.name.text)
    function alternatives(node) {
      if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.BarBarToken) {
        return [...alternatives(node.left), ...alternatives(node.right)]
      }
      return [node.getText(file)]
    }
    return [prop.name.text, alternatives(expr.body)]
  }))
}

// These helpers have platform, environment or alternate location semantics.
// Review their bodies in definitions.ts when changing the pinned release.
const helpers = new Map([
  ["isAstrBotInstalled(cwd, home)", "AstrBot"],
  ["existsSync(dirname(getOpenClawGlobalSkillsDir(home)))", "OpenClaw"],
  ["existsSync(getHermesHome(home))", "Hermes"],
  ["existsSync(getQwenHome(home))", "Qwen"],
  ["existsSync(getReasonixHome(home))", "Reasonix"],
  ["isKimchiInstalled(home)", 'Home(".config/kimchi")'],
  ["isMiniMaxCodeInstalled(home)", 'Home(".minimax"), Absolute("/Applications/MiniMax Code.app")'],
  ["isPositAssistantInstalled(home)", 'Home(".posit/assistant"), Home(".positai")'],
  ["isZCodeInstalled(home)", 'Home(".zcode"), Absolute("/Applications/ZCode.app")'],
])

function probesFor(id, detector) {
  if (!detector) throw new Error("Unknown upstream agent " + id)
  return detector.map(test => {
    const literal = test.match(/^'([.a-z0-9_/-]+)'$/)
    if (literal) return 'Home("' + literal[1] + '")'
    if (id === "zed" && test.includes("FLATPAK_XDG_CONFIG_HOME") && test.includes("process.env.APPDATA")) {
      return 'Config("zed"), EnvChild("APPDATA", "Zed"), EnvChild("FLATPAK_XDG_CONFIG_HOME", "zed")'
    }
    if (helpers.has(test)) return helpers.get(test)
    const path = test.match(/^existsSync\(join\((home|cwd|configHome), '([.a-z0-9_/-]+)'\)\)$/)
    if (path) return ({ home: "Home", cwd: "Cwd", configHome: "Config" })[path[1]] + '("' + path[2] + '")'
    const env = test.match(/^existsSync\(envHome\('([A-Z_]+)', '([.a-z0-9_/-]+)', home\)\)$/)
    if (env) return 'EnvHome("' + env[1] + '", "' + env[2] + '")'
    if (test === "existsSync('/etc/codex')") return 'Absolute("/etc/codex")'
    throw new Error("Review detector for " + id + " before syncing: " + test)
  }).join(", ")
}

async function download(path) {
  const sourceUrl = source + path
  const response = await fetch(sourceUrl, { signal: AbortSignal.timeout(20000) })
  if (!response.ok) throw new Error("Unable to fetch " + sourceUrl + " (" + response.status + ")")
  return response.text()
}

// Upstream generates this table from the CLI registry. Only the global
// column applies to this installer, even when the project path is shared.
const [markdown, definitions] = await Promise.all([
  process.argv[2] ? readFile(process.argv[2], "utf8") : download("docs/agents.md"),
  process.argv[3] ? readFile(process.argv[3], "utf8") : download("src/agents/definitions.ts"),
])
const detectors = parseDetectors(definitions)
const table = markdown.match(/<!-- supported-agents:start -->([\s\S]+?)<!-- supported-agents:end -->/)?.[1]
if (!table || !table.includes("Global Path")) throw new Error("Missing upstream agent table")
const agents = new Map()
for (const row of table.trim().split(/\r?\n/).slice(2)) {
  const columns = row.split("|").slice(1, -1).map(s => s.trim().replaceAll("`", ""))
  const [names, ids, , globalPath] = columns
  if (columns.length !== 4 || names.split(", ").length !== ids.split(", ").length) throw new Error(row)
  if (globalPath === "N/A (project-only)") continue
  const root = globalPath.match(/^~\/(\.[a-z0-9_-]+(?:\/[a-z0-9_-]+)*)\/skills\/$/)?.[1]
  if (!root) throw new Error("Review new directory format " + globalPath)
  for (const [i, id] of ids.split(", ").entries()) {
    if (id === "universal") continue // synthetic CLI fallback, not an installed app
    const label = labels.get(id) ?? "." + id
    const name = names.split(", ")[i]
    if (!/^[a-z0-9-]+$/.test(id) || !/^[a-zA-Z0-9 ._-]+$/.test(name) || agents.has(label)) throw new Error(row)
    agents.set(label, [label, probesFor(id, detectors.get(id)), name, root])
  }
}
if (!agents.has(".codex") || !agents.has(".claude")) throw new Error("Incomplete registry")
const entries = [...agents.values()].sort((a, b) => a[2].localeCompare(b[2], "en"))
const lines = [
  "// Generated by scripts/sync-skill-agents.mjs from vercel-labs/skills " + version + ".",
  "// MIT, Copyright (c) 2026 Vercel, Inc. See docs/licenses/vercel-skills.txt.",
  "use super::detect::Probe::{self, *};",
  "",
  "// Preference ID, detection probes (any match), display name, global root relative to home.",
  "#[rustfmt::skip]",
  "pub(super) const AGENTS: &[(&str, &[Probe], &str, &str)] = &[",
  ...entries.map(([label, probes, name, root]) => `    ("${label}", &[${probes}], "${name}", "${root}"),`),
  "];",
  "",
]
await writeFile(output, lines.join("\n"))
console.log(agents.size + " global agents, " + entries.filter(a => a[3] === ".agents").length + " use shared skills")
