<p align="center">
  <img src="docs/images/icon.webp" width="72" height="72" alt="Skills Manager">
</p>

<h1 align="center">Skills Manager</h1>

<p align="center">
  <strong>集中浏览 Claude Code、Codex、Cursor 等 Agent 的本地技能，支持搜索、说明查看和 AI 中文介绍。</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Agent_Skills-3B82F6?style=flat" alt="Agent Skills">
  <img src="https://img.shields.io/badge/AI_Summaries-8B5CF6?style=flat" alt="AI Summaries">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-22A06B?style=flat" alt="MIT License"></a>
</p>

<p align="center">简体中文 · <a href="README-en.md">English</a></p>

## 功能

- **集中查看**：按 Agent 筛选、搜索本机已安装的技能，直接阅读完整说明。
- **按仓库分组** 默认将同一 GitHub 仓库的多个技能收在一个文件夹里。点击仓库行或搜索仓库名、所有者即可展开。蓝点表示有新装技能，绿点表示有更新。用标题右侧的「按仓库」和「平铺」标签切换视图。
- **中文介绍**：配置 AI 模型后，自动为技能生成简短的中文介绍。
- **快速定位**：打开技能所在目录，或通过 GitHub 图标访问已识别的来源仓库。

<p align="center">
  <img src="docs/images/main.webp" width="860" alt="技能一览表：浏览、搜索和筛选本地技能，查看版本与更新状态">
</p>

<details>
<summary>查看技能详情截图</summary>

<p align="center">
  <img src="docs/images/skill-detail.webp" width="860" alt="技能详情：查看 AI 概括、安装位置、软链接和技能说明">
</p>

</details>

截图均使用模拟数据，技能介绍和正文仅作界面演示。

## 下载与使用

**macOS** 可按下方「开发与打包」从源码构建。打开生成的 DMG，将「Skill 管理」拖入「应用程序」。在应用内按 `⌘F` 搜索技能。

**Windows** 提供安装版和免安装版。两个版本均无需安装 Node.js 或 Rust。

1. 前往 [Releases](https://github.com/churjan/skills-manager/releases)，在 **Assets（附件）** 中选择 `*-setup.exe` 安装包或 `skills-manager.exe` 免安装版。
2. 运行安装包后从开始菜单打开「Skill 管理」，或将免安装版放到固定目录后双击打开。应用会自动扫描本机已安装的技能。
3. 点击左侧 Agent 图标筛选来源，或按 `Ctrl+F` 搜索技能。
4. 点击技能查看介绍和完整说明，点击「打开实际目录」查看文件。

添加或移除技能后，点击列表右上角的刷新按钮重新扫描。更新客户端时，先关闭程序，再运行新版安装包或替换免安装版的 `skills-manager.exe`。

### 仓库来源识别

客户端优先采用技能声明、安装记录和本地 Git 仓库提供的来源。缺少这些信息时，客户端会在后台查询 skills.sh 和 GitHub，核对已知仓库的文件哈希、转载声明和仓库迁移说明。文件内容完全匹配的结果优先于相似匹配。无法区分多个候选仓库时，客户端保留原有分组或将技能单独列出。

来源识别无需 AI 或 API Key。查询会使用技能名称和仓库地址，文件内容在本地比对。重新扫描时会分批复核缓存，纠正分组和仓库链接。此操作不会修改 `.skill-lock.json` 或改变技能更新来源。

## 自动生成中文介绍

**想让技能自动显示简短的中文介绍？需要先配置自己的 AI 模型和 API Key。**

1. 点击左下角齿轮，打开「AI 设置」。
2. 点击「添加模型」，选择服务商和模型，填写 API Key；点击「测试模型」，通过后保存。
3. 选择「使用的模型」，勾选「自动生成技能介绍」，点击「保存」。

开启后会自动生成介绍，显示在技能列表和详情顶部。不配置 AI 也可以正常浏览、搜索和阅读技能。

<p align="center">
  <img src="docs/images/ai-settings.webp" width="860" alt="AI 设置：添加模型并开启自动生成技能介绍">
</p>

## 注意事项

- Windows 运行需要 WebView2 Runtime，多数 Windows 电脑已自带。
- 客户端默认跟随系统代理设置，无需单独配置代理。
- 生成中文介绍时会将技能正文发送给所选模型服务商，调用费用按服务商规则计算。

<details>
<summary>开发与打包</summary>

两个平台都需要 Node.js 和 npm。

- macOS 需要 Rust 稳定版和 Xcode Command Line Tools（可用 `xcode-select --install` 安装）。
- Windows 需要 Rust MSVC 工具链、Visual Studio Build Tools（含 C++ 桌面开发和 Windows SDK），以及 WebView2 Runtime。

在仓库根目录执行：

```sh
npm ci
npm run desktop
```

| 命令 | 用途 |
| --- | --- |
| `npm run build` | 检查 TypeScript 并构建前端 |
| `npm test` | 运行单元测试 |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml` | 运行后端测试 |
| `npm run tauri -- build` | 按当前平台构建桌面应用和安装包 |

- macOS 应用位于 `src-tauri/target/release/bundle/macos/`，磁盘映像位于 `src-tauri/target/release/bundle/dmg/`。默认构建当前 Mac 的架构。
- Windows 安装包位于 `src-tauri/target/release/bundle/nsis/`，文件名以 `-setup.exe` 结尾。
- Windows 免安装版位于 `src-tauri/target/release/skills-manager.exe`。

</details>

## 许可

[MIT](LICENSE) · [Lobe Icons 许可](public/licenses/lobe-icons.txt)
