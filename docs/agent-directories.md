# Agent 技能安装目录

安装器使用 [Vercel Skills v1.13.0 的全局目录表](https://github.com/vercel-labs/skills/blob/v1.13.0/docs/agents.md)。内置清单随应用发版，安装时无需联网查询目录。应用按全局目录判断是否需要创建链接，项目路径可能与全局路径不同。

## 安装时会写入哪些目录

技能本体只保存一份，位于 `~/.agents/skills/<技能名>/`。在「设置 → Agent 管理」中可控制「安装到」的显示。工具本身对共享目录的读取权限不受开关影响。

| 类型 | 安装行为 | 示例 |
| --- | --- | --- |
| 直接读取共享目录（51 项） | 在 Agents 行下方显示，无需勾选或创建链接 | Codex、Cursor、Cline、Warp、Devin、OpenCode、Gemini CLI |
| 独立全局目录（23 项） | 仅在勾选后按需创建目录和链接 | Claude Code、OpenClaw、CodeBuddy、Antigravity 桌面版 |
| 其他位置 | 可通过「添加自定义目录」选择已有文件夹 | 未收录的工具、项目内的技能目录 |

### 本机检测

「已检测到」采用 [Vercel Skills v1.13.0 的检测条件](https://github.com/vercel-labs/skills/blob/v1.13.0/src/agents/definitions.ts)。桌面端在本地用 Rust 检查配置路径、环境变量和少数系统标记。检测不执行命令，不依赖 Node.js，也不向外发送路径。上游规则中的 `cwd` 取应用进程的当前工作目录。

- Continue 检查 `~/.continue` 或当前工作目录的 `.continue`。仅有 `cn.cmd` 或编辑器扩展不会触发检测。
- Codex 检查 `CODEX_HOME` 指向的位置（默认 `~/.codex`）或 `/etc/codex`。OpenCode 和 Devin 使用 `XDG_CONFIG_HOME` 下各自的子目录，默认分别为 `~/.config/opencode` 和 `~/.config/devin`。
- 共享的 `~/.agents/skills/` 不会同时启用所有共享工具。卸载后仍保留的配置路径可能被识别。首次检测决定默认开关，之后重新检测只更新分组，保留已保存的开关和自定义目录。

### 安装路径例外

- Antigravity CLI 使用共享目录。Antigravity 桌面版使用 `~/.gemini/config/skills/`。
- Claude Code 支持 `CLAUDE_CONFIG_DIR`。OpenClaw 支持 `OPENCLAW_STATE_DIR` 与 `OPENCLAW_HOME`，也会检查旧版 `.clawdbot` 和 `.moltbot`。
- Hermes Agent 默认使用 `~/.hermes/skills/`，Windows 上使用 `%LOCALAPPDATA%/hermes/skills/`。支持 `HERMES_HOME` 与 `HERMES_DATA_DIR_SUFFIX`。目录覆盖值应使用绝对路径或以 `~/` 开头的路径。
- Replit、Eve、PromptScript 只列出项目路径。Universal 是上游 CLI 的通用选项。这四项不作为独立的全局 Agent 显示。

## 旧设置

升级不会迁移技能文件或删除已有链接。已改用共享目录的 Agent 会从上次勾选的额外链接列表中排除。旧版手动绑定的目录作为自定义目录保留。与内置独立目录完全相同的有效自定义目录将合并到对应的 Agent。设置只在用户保存时写回。主页继续扫描旧目录和已登记的自定义目录。

## 同步上游清单

发版时更新 [同步脚本](../scripts/sync-skill-agents.mjs) 中的版本号，运行 `node scripts/sync-skill-agents.mjs`。离线时可依次传入同版本的 `docs/agents.md` 和 `src/agents/definitions.ts` 两个本地文件路径。脚本解析上游目录表和 TypeScript 语法树，将目录与检测条件写入 [catalog.rs](../src-tauri/src/install/catalog.rs)。遇到未知检测表达式会停止生成。发版时还需核对上游辅助函数与 [Rust 检测逻辑](../src-tauri/src/install/detect.rs)，检查环境变量和平台差异后运行测试。上游清单遵循 [MIT 许可](licenses/vercel-skills.txt)。

[完整目录表](https://github.com/vercel-labs/skills/blob/v1.13.0/docs/agents.md) · [上游目录解析](https://github.com/vercel-labs/skills/blob/v1.13.0/src/agents/definitions.ts) · [本地解析与兼容扫描](../src-tauri/src/install/locations.rs)
