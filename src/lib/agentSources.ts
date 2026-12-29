import antigravity from "@lobehub/icons-static-svg/icons/antigravity.svg"
import deepseek from "@lobehub/icons-static-svg/icons/deepseek-color.svg"
import zai from "@lobehub/icons-static-svg/icons/zai.svg"
import claude from "@lobehub/icons-static-svg/icons/claudecode.svg"
import codex from "@lobehub/icons-static-svg/icons/codex.svg"
import commandcode from "@lobehub/icons-static-svg/icons/commandcode.svg"
import cursor from "@lobehub/icons-static-svg/icons/cursor.svg"
import gemini from "@lobehub/icons-static-svg/icons/geminicli.svg"
import copilot from "@lobehub/icons-static-svg/icons/githubcopilot.svg"
import kilocode from "@lobehub/icons-static-svg/icons/kilocode.svg"
import opencode from "@lobehub/icons-static-svg/icons/opencode.svg"
import roocode from "@lobehub/icons-static-svg/icons/roocode.svg"
import windsurf from "@lobehub/icons-static-svg/icons/windsurf.svg"
import workbuddy from "@lobehub/icons-static-svg/icons/workbuddy.svg"
import amp from "@lobehub/icons-static-svg/icons/amp.svg"
import cline from "@lobehub/icons-static-svg/icons/cline.svg"
import codebuddy from "@lobehub/icons-static-svg/icons/codebuddy.svg"
import devin from "@lobehub/icons-static-svg/icons/devin.svg"
import goose from "@lobehub/icons-static-svg/icons/goose.svg"
import junie from "@lobehub/icons-static-svg/icons/junie.svg"
import kimi from "@lobehub/icons-static-svg/icons/kimi.svg"
import kiro from "@lobehub/icons-static-svg/icons/kiro.svg"
import openhands from "@lobehub/icons-static-svg/icons/openhands.svg"
import pi from "@lobehub/icons-static-svg/icons/pi.svg"
import qoder from "@lobehub/icons-static-svg/icons/qoder.svg"
import qwen from "@lobehub/icons-static-svg/icons/qwen.svg"
import replit from "@lobehub/icons-static-svg/icons/replit.svg"
import trae from "@lobehub/icons-static-svg/icons/trae.svg"
import grok from "@lobehub/icons-static-svg/icons/grok.svg"
import minimax from "@lobehub/icons-static-svg/icons/minimax.svg"
import mistral from "@lobehub/icons-static-svg/icons/mistral.svg"
import openclaw from "@lobehub/icons-static-svg/icons/openclaw.svg"
import hermesagent from "@lobehub/icons-static-svg/icons/hermesagent.svg"
import snowflake from "@lobehub/icons-static-svg/icons/snowflake.svg"
import ibm from "@lobehub/icons-static-svg/icons/ibm.svg"
import zencoder from "@lobehub/icons-static-svg/icons/zencoder.svg"
import adalLogo from "@/assets/agents/adal.svg"
import aiderdeskLogo from "@/assets/agents/aiderdesk.svg"
import astrbotLogo from "@/assets/agents/astrbot.svg"
import augmentLogo from "@/assets/agents/augment.svg"
import autohandcodecliLogo from "@/assets/agents/autohandcodecli.svg"
import codestudioLogo from "@/assets/agents/codestudio.svg"
import codeartsagentLogo from "@/assets/agents/codeartsagent.svg"
import codemakerLogo from "@/assets/agents/codemaker.svg"
import continueLogo from "@/assets/agents/continue.svg"
import crushLogo from "@/assets/agents/crush.svg"
import deepagentsLogo from "@/assets/agents/deepagents.svg"
import dextoLogo from "@/assets/agents/dexto.svg"
import droidLogo from "@/assets/agents/droid.svg"
import firebenderLogo from "@/assets/agents/firebender.svg"
import forgecodeLogo from "@/assets/agents/forgecode.svg"
import fxLogo from "@/assets/agents/fx.svg"
import inferenceshLogo from "@/assets/agents/inferencesh.svg"
import jazzLogo from "@/assets/agents/jazz.svg"
import kimchiLogo from "@/assets/agents/kimchi.svg"
import kodeLogo from "@/assets/agents/kode.svg"
import lingmaLogo from "@/assets/agents/lingma.svg"
import loafLogo from "@/assets/agents/loaf.svg"
import mcpjamLogo from "@/assets/agents/mcpjam.svg"
import moxbyLogo from "@/assets/agents/moxby.svg"
import muxLogo from "@/assets/agents/mux.svg"
import neovateLogo from "@/assets/agents/neovate.svg"
import onaLogo from "@/assets/agents/ona.svg"
import pochiLogo from "@/assets/agents/pochi.svg"
import positassistantLogo from "@/assets/agents/positassistant.svg"
import reasonixLogo from "@/assets/agents/reasonix.svg"
import rovodevLogo from "@/assets/agents/rovodev.svg"
import sarvamcodeLogo from "@/assets/agents/sarvamcode.svg"
import tabninecliLogo from "@/assets/agents/tabninecli.svg"
import terramindLogo from "@/assets/agents/terramind.svg"
import tinycloudLogo from "@/assets/agents/tinycloud.svg"
import warpLogo from "@/assets/agents/warp.svg"
import zedLogo from "@/assets/agents/zed.svg"

interface AgentSource { name: string; logo?: string }

const sources = new Map<string, AgentSource>([
  [".aider-desk", { name: "AiderDesk", logo: aiderdeskLogo }],
  [".astrbot", { name: "AstrBot", logo: astrbotLogo }],
  [".autohand-code", { name: "Autohand Code CLI", logo: autohandcodecliLogo }],
  [".codestudio", { name: "Code Studio", logo: codestudioLogo }],
  [".codemaker", { name: "Codemaker", logo: codemakerLogo }],
  [".dexto", { name: "Dexto", logo: dextoLogo }],
  [".forgecode", { name: "ForgeCode", logo: forgecodeLogo }],
  [".fx", { name: "fx", logo: fxLogo }],
  [".inferencesh", { name: "inference.sh", logo: inferenceshLogo }],
  [".jazz", { name: "Jazz", logo: jazzLogo }],
  [".kimchi", { name: "Kimchi", logo: kimchiLogo }],
  [".lingma", { name: "Lingma", logo: lingmaLogo }],
  [".loaf", { name: "Loaf", logo: loafLogo }],
  [".moxby", { name: "Moxby", logo: moxbyLogo }],
  [".ona", { name: "Ona", logo: onaLogo }],
  [".posit-assistant", { name: "Posit Assistant", logo: positassistantLogo }],
  [".reasonix", { name: "Reasonix", logo: reasonixLogo }],
  [".sarvam-code", { name: "Sarvam Code", logo: sarvamcodeLogo }],
  [".tabnine-cli", { name: "Tabnine CLI", logo: tabninecliLogo }],
  [".terramind", { name: "Terramind", logo: terramindLogo }],
  [".tinycloud", { name: "Tinycloud", logo: tinycloudLogo }],
  [".zed", { name: "Zed", logo: zedLogo }],
  [".zenflow", { name: "Zenflow", logo: zencoder }],
  [".adal", { name: "AdaL", logo: adalLogo }],
  [".augment", { name: "Augment", logo: augmentLogo }],
  [".openclaw-autoclaw", { name: "AutoClaw" }],
  [".codeartsdoer", { name: "CodeArts Doer", logo: codeartsagentLogo }],
  [".commandcode", { name: "Command Code", logo: commandcode }],
  [".continue", { name: "Continue", logo: continueLogo }],
  [".snowflake/cortex", { name: "Cortex Code", logo: snowflake }],
  [".config/crush", { name: "Crush", logo: crushLogo }],
  [".deepagents/agent", { name: "Deep Agents", logo: deepagentsLogo }],
  [".factory", { name: "Droid", logo: droidLogo }],
  [".easyclaw", { name: "EasyClaw" }],
  [".firebender", { name: "Firebender", logo: firebenderLogo }],
  [".freebuff", { name: "Freebuff CLI" }],
  [".gitlab/duo", { name: "GitLab Duo" }],
  [".hermes", { name: "Hermes Agent", logo: hermesagent }],
  [".bob", { name: "IBM Bob", logo: ibm }],
  [".iflow", { name: "iFlow CLI" }],
  [".kode", { name: "Kode", logo: kodeLogo }],
  [".mcpjam", { name: "MCPJam", logo: mcpjamLogo }],
  [".neovate", { name: "Neovate", logo: neovateLogo }],
  [".omp/agent", { name: "OMP Agent" }],
  [".pochi", { name: "Pochi", logo: pochiLogo }],
  [".qclaw", { name: "QClaw" }],
  [".rovodev", { name: "Rovo Dev CLI", logo: rovodevLogo }],
  [".warp", { name: "Warp", logo: warpLogo }],
  [".workbuddy-ai", { name: "WorkBuddy AI", logo: workbuddy }],
  [".xum", { name: "Xum (Mux)", logo: muxLogo }],
  [".zencoder", { name: "Zencoder", logo: zencoder }],
  [".agents", { name: "Agents" }],
  [".dsh", { name: "DeepSeek Harness", logo: deepseek }],
  [".zcode", { name: "ZCode", logo: zai }],
  [".codex", { name: "Codex", logo: codex }],
  [".workbuddy", { name: "WorkBuddy", logo: workbuddy }],
  [".cursor", { name: "Cursor", logo: cursor }],
  [".claude", { name: "Claude Code", logo: claude }],
  [".github", { name: "GitHub Copilot", logo: copilot }],
  [".gemini", { name: "Gemini", logo: gemini }],
  [".antigravity-cli", { name: "Antigravity CLI", logo: antigravity }],
  [".gemini/antigravity", { name: "Antigravity", logo: antigravity }],
  [".opencode", { name: "OpenCode", logo: opencode }],
  [".codeium/windsurf", { name: "Windsurf", logo: windsurf }],
  [".roo", { name: "Roo Code", logo: roocode }],
  [".kilocode", { name: "Kilo Code", logo: kilocode }],
  [".amp", { name: "Amp", logo: amp }],
  [".cline", { name: "Cline", logo: cline }],
  [".codebuddy", { name: "CodeBuddy", logo: codebuddy }],
  [".devin", { name: "Devin", logo: devin }],
  [".goose", { name: "Goose", logo: goose }],
  [".junie", { name: "Junie", logo: junie }],
  [".kimi", { name: "Kimi Code", logo: kimi }],
  [".kiro", { name: "Kiro", logo: kiro }],
  [".openhands", { name: "OpenHands", logo: openhands }],
  [".pi", { name: "Pi", logo: pi }],
  [".qoder", { name: "Qoder", logo: qoder }],
  [".qoder-cn", { name: "Qoder CN", logo: qoder }],
  [".qwen", { name: "Qwen Code", logo: qwen }],
  [".replit", { name: "Replit", logo: replit }],
  [".trae", { name: "Trae", logo: trae }],
  [".trae-cn", { name: "Trae CN", logo: trae }],
  [".grok", { name: "Grok Build", logo: grok }],
  [".minimax", { name: "MiniMax Code", logo: minimax }],
  [".vibe", { name: "Mistral Vibe", logo: mistral }],
  [".openclaw", { name: "OpenClaw", logo: openclaw }],
])

const aliases = new Map([
  ["codex_home", ".codex"],
  [".config/opencode", ".opencode"],
  ["xdg_config_home", ".opencode"],
  [".copilot", ".github"],
  [".kilo", ".kilocode"],
  [".kimi-code", ".kimi"],
  [".pi/agent", ".pi"],
  [".config/agents", ".amp"],
  [".mux", ".xum"],
  [".config/amp", ".amp"],
  [".config/devin", ".devin"],
  [".config/goose", ".goose"],
  [".gemini/config", ".gemini/antigravity"],
  [".clawdbot", ".openclaw"],
  [".moltbot", ".openclaw"],
])

export function agentSource(label: string): AgentSource {
  const key = label.replaceAll("\\", "/").toLowerCase()
  const known = sources.get(aliases.get(key) ?? key)
  if (known) return known
  const words = label.replace(/^\.+/, "").split(/[\s._-]+/).filter(Boolean)
  return { name: words.map(word => word.charAt(0).toUpperCase() + word.slice(1)).join(" ") || label }
}
