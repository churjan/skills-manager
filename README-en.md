<p align="center">
  <img src="docs/images/icon.webp" width="72" height="72" alt="Skills Manager">
</p>

<h1 align="center">Skills Manager</h1>

<p align="center">
  <strong>Browse local skills for Claude Code, Codex, Cursor, and other AI agents in one place. Search skills, read their instructions, and generate short Chinese summaries with AI.</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Agent_Skills-3B82F6?style=flat" alt="Agent Skills">
  <img src="https://img.shields.io/badge/AI_Summaries-8B5CF6?style=flat" alt="AI Summaries">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-22A06B?style=flat" alt="MIT License"></a>
</p>

<p align="center"><a href="README.md">简体中文</a> · English</p>

## Features

- **Browse in one place**: Filter installed skills by agent, search them, and read their full instructions.
- **Install skills** from skills.sh, public GitHub repositories, local folders, or ZIP files. Preview instructions, select multiple skills, and share them with other agents.
- **List view** groups multiple skills from the same GitHub repository in a collapsed folder by default. Click the row to expand it. Blue dots mark new skills and green dots indicate available updates. The “视图” (View) menu at the top right remembers your sorting and grouping preferences. Search results appear in a flat list. Clearing the search restores your groups and their expanded or collapsed state.
- **Chinese summaries**: Connect your own AI model to automatically generate short Chinese descriptions of each skill.
- **Find the source**: Open a skill's local folder or visit its identified source repository using the GitHub icon.

<p align="center">
  <img src="docs/images/main.webp" width="860" alt="Skill table showing local skills, search, filters, versions, and update status">
</p>

<details>
<summary>View the skill details screenshot</summary>

<p align="center">
  <img src="docs/images/skill-detail.webp" width="860" alt="Skill details showing the AI summary, installation paths, a symbolic link, and skill instructions">
</p>

</details>

All screenshots use mock data. Skill descriptions and instructions are for demonstration only.

## Download and use

On **macOS**, build from source using the instructions under “Development and build”. Open the generated DMG and drag “Skill 管理” to Applications. Press `⌘F` to search.

Available for **Windows** as an installer and a portable executable. Both run without Node.js or Rust.

1. Go to [Releases](https://github.com/churjan/skills-manager/releases) and choose the `*-setup.exe` installer or the portable `skills-manager.exe` from **Assets**.
2. Run the installer and open Skills Manager (shown as “Skill 管理”) from the Start menu, or keep the portable executable in a folder of your choice and double-click it. The app automatically scans your installed skills.
3. Click an agent icon on the left to filter skills, or press `Ctrl+F` to search.
4. Select a skill to read its description and full instructions. Click “打开实际目录” (Open actual folder) to view its files.

Click Refresh at the top right of the skill list to rescan local directories and check upstream without waiting for the 24-hour cache to expire. To update the app, close it and run the new installer or replace the portable `skills-manager.exe`.

### Install skills

Click “＋ 安装技能” (Install skills) and choose a source.

- **Online search** searches skills.sh by keyword. You can also paste a skill URL or a command such as `npx skills add vercel-labs/agent-skills --skill web-design-guidelines`. The app reads the source and skill names without running the command.
- **GitHub** accepts a public repository in `owner/repo` form, a repository URL, or a link to a subdirectory. Choose a branch and preview the skill's `SKILL.md`. The download uses the same commit as the preview.
- **Local import** accepts a folder or ZIP file by drag and drop or file picker. The app finds `SKILL.md` files and copies the selected skills with their supporting files. It does not run scripts or install dependencies.

Choose which apps appear in **安装到** (Install to) under **设置 → Agent 管理** (Settings → Manage agents), also accessible from the dropdown. Initial suggestions follow the Vercel Skills detection rules for home directories, environment overrides and the app’s current working directory. Configuration folders left after an uninstall can still trigger detection. Detection preserves saved choices. Disabling an agent leaves existing files, links and the normal inventory scan intact.

The installer stores one copy in **Agents** (`~/.agents/skills/`). Codex, Cursor, Cline, Warp and Devin read it directly. Their switches control visibility only. Select separate destinations such as Claude Code or OpenClaw to create links. The installer remembers the selected directories.

[Global destinations](docs/agent-directories.md) follow the Vercel Skills registry bundled with each release. Search by name or path, or use **添加自定义目录** for other tools. Removing a custom directory from settings leaves the files intact.

Select the skills you trust and click Install. The app stores a single copy and links the selected directories to it using directory junctions on Windows or symbolic links on macOS. Installed skills are disabled in the results. A destination conflict stops installation. The list refreshes automatically after installation.

The app records GitHub installations in `~/.agents/.skill-lock.json` and checks for updates on the default branch. Other branches stay pinned to the selected revision. Local imports leave the originals untouched and do not subscribe to remote updates.

### How Skills Manager identifies repositories

Skills Manager first checks the skill's metadata, installation record, and local Git remote. When these provide no source, it queries skills.sh and GitHub in the background. It compares file hashes across known repositories and verifies attribution and migration links against the skill content. Exact matches take priority over similar versions. If several candidates remain equally likely, the app keeps the previous grouping or lists the skill separately.

Repository discovery requires no AI model or API key. Queries use skill names and repository addresses. File comparisons run locally. Rescanning rechecks cached results in batches and can correct groups and repository links without changing `.skill-lock.json` or the source used for updates.

### Update protection and rollback

For skills eligible for in-app updates, the detail view checks the full directory, including attachments and added files. It ignores system files named `.DS_Store`, `Thumbs.db`, and `desktop.ini`. If an installer redirected relative paths to a local cache of the same repository, the app restores the original paths in memory. It ignores these differences only when the entire directory then matches the installed version.

Choose “查看本地改动” (View local changes) to see added, modified, and deleted files. Select a file to see removed lines in red and additions in green. The app uses a verified local checkout when available. Otherwise it requests the installed file list and the selected original file from GitHub. Local content stays on your device. If the installed version is unavailable, the app explains why. Binary files, non-UTF-8 files, and files over 512 KiB show their status only.

If an update is available and the files differ from the installed version, choose “备份并更新” (Back up and update) to save the original folder and replace it with the upstream files. Local changes are not merged. If the files or installation record change during the download, the app stops the update.

Click “一键回滚” (Roll back) to restore the previous directory and its installation record offline. If you have edited the skill since updating, save your edits elsewhere and restore the just-installed contents before clicking “重新检查” (Check again). Rollback requires a valid backup and a matching installation record.

Select “更新” (Updates) to see “全部更新” (Update all) when eligible skills are available. The action respects your filters and search and updates each installation once. It skips local edits, complex dependencies, and skills that cannot be verified. A backup or update failure does not interrupt the remaining updates.

After each successful update, the app retains the latest three verified backups in each skill’s history under `.agents/.skills-manager-backups/` in your home directory. Rolling back consumes one backup at a time. Backups remain after you delete the skill. Updates made manually or through the CLI are outside this protection.

## Generate Chinese summaries

**To automatically generate short Chinese skill descriptions, first configure your own AI model and API key.**

1. Click the gear icon in the bottom left and open “设置 → AI 模型” (Settings → AI models).
2. Click “添加模型” (Add model), choose a provider and model, and enter your API key. Click “测试模型” (Test model), then save after the test succeeds.
3. Choose “使用的模型” (Active model), enable “自动生成技能介绍” (Automatically generate skill descriptions), and click “保存” (Save).

Summaries are generated automatically and appear in the skill list and at the top of the detail view. Browsing, searching, and reading skills also work without configuring AI.

<p align="center">
  <img src="docs/images/ai-settings.webp" width="860" alt="AI settings: add a model and enable automatic skill descriptions">
</p>

## Notes

- On Windows, WebView2 Runtime is required and is already available on most Windows PCs.
- The app follows your system proxy settings; no separate proxy setup is needed.
- Generating Chinese summaries sends skill content to your selected model provider. Usage charges depend on the provider's pricing.

<details>
<summary>Development and build</summary>

Both platforms require Node.js and npm.

- macOS requires stable Rust and Xcode Command Line Tools (install with `xcode-select --install`).
- Windows requires the Rust MSVC toolchain, Visual Studio Build Tools with Desktop development with C++ and the Windows SDK, and WebView2 Runtime.

Run these commands from the repository root:

```sh
npm ci
npm run desktop
```

| Command | Purpose |
| --- | --- |
| `npm run build` | Check TypeScript and build the frontend |
| `npm test` | Run unit tests |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml` | Run backend tests |
| `npm run tauri -- build` | Build the desktop app and installer for the current platform |

- On macOS, the app is written to `src-tauri/target/release/bundle/macos/` and the disk image to `src-tauri/target/release/bundle/dmg/`. The build targets the current Mac’s architecture by default.
- The Windows installer is written to `src-tauri/target/release/bundle/nsis/` with a `-setup.exe` suffix.
- The Windows portable executable is written to `src-tauri/target/release/skills-manager.exe`.

</details>

## License

[MIT](LICENSE) · [Lobe Icons license](public/licenses/lobe-icons.txt)
