<p align="center">
  <img src="docs/assets/clavilux-icon.svg" width="112" height="112"
       alt="Clavilux 图标：黑底上的玻璃棱镜，将一束白光折射为彩色光扇。">
</p>

<h1 align="center">Clavilux</h1>

<p align="center">
  <strong>用 Python 从零构建的插件化 AI Agent Harness 与多模态桌面工作台</strong>
</p>

<p align="center">
  <a href="README.md">English</a> · <b>简体中文</b> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Python 3.11 和 3.12" src="https://img.shields.io/badge/python-3.11%20%7C%203.12-8b7fd6?labelColor=1b1b2f&logo=python&logoColor=white">
  <img alt="CI 覆盖率门槛 90%" src="https://img.shields.io/badge/coverage%20threshold-90%25-8b7fd6?labelColor=1b1b2f">
  <img alt="类型检查 pyright strict 模式" src="https://img.shields.io/badge/types-pyright%20strict-8b7fd6?labelColor=1b1b2f">
  <img alt="代码检查 ruff" src="https://img.shields.io/badge/lint-ruff-8b7fd6?labelColor=1b1b2f">
  <img alt="许可证 MIT" src="https://img.shields.io/badge/license-MIT-8b7fd6?labelColor=1b1b2f">
</p>

<p align="center">
  <a href="#核心亮点">核心亮点</a> ·
  <a href="#评测结果">评测结果</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="#agent-能力一览">能力一览</a> ·
  <a href="#多-agent-工作流">工作流</a> ·
  <a href="#剪辑工作室">剪辑工作室</a> ·
  <a href="#聊天平台助手">聊天助手</a>
</p>

> 得名于 Thomas Wilfred 在 1920 年代发明的光影演奏乐器。本项目曾用名 **Columbina**，旧版本迁移说明见[从 Columbina 升级](#从-columbina-升级)。

## 核心亮点

Clavilux 将语言模型接入你的本地目录，让 Agent 能够阅读、搜索、修改文件并执行命令，所有调用在执行前都会经过权限判定。模型适配器、工具注册表、会话日志与 Agent 循环均作为插件运行在一个轻量 `asyncio` 内核之上，同时提供终端 CLI 与跨平台桌面应用。

<p align="center">
  <img src="docs/assets/demo.gif" width="100%"
       alt="Clavilux 终端演示：Agent 读取 check.py 与 calc.py，修复 calc.py，在运行 python check.py 前请求确认，最后解释问题原因。">
</p>
<p align="center">
  <sub>终端回放的真实 DeepSeek 运行记录，所有工具调用均在本地真实执行。<a href="docs/assets/README.md#the-demo">制作方法</a></sub>
</p>

| 核心模块 | 功能概览 |
| --- | --- |
| **插件化 Agent 内核** | 支持 OpenAI Chat Completions（默认 DeepSeek）与 Anthropic Messages API（支持提示词缓存与思考展示），内置自动压缩、断点恢复、Docker 沙箱、技能、钩子与 MCP 服务接入。 |
| **多 Agent 工作流** | 将复杂任务拆分给多个子 Agent 并行执行，实时查看 Agent 树与花费，支持运行中插话、修改提示词并保存为可复用的 Markdown 工作流。 |
| **剪辑工作室** | Windows 与 macOS 原生 GPU 加速的视频、音频、调色、合成与照片工作室，人与 Agent 共用同一条时间线和撤销历史。 |
| **聊天平台助手** | 接入自建飞书/Lark、企业微信或 QQ 机器人，支持单聊与目录隔离的群聊，并可为每个助手单独指定模型和思考强度。 |

## 评测结果

Clavilux 在 AgenticVBench v1.0 的 27 道镜头排序题中拿下 **21 道满分**。原片共有 340 处镜头衔接，成片按原顺序保留了 **318 处（93.5%）**。在《餐厅结账》一题中，Clavilux 把打乱的 19 个镜头全部排回原位，导出了 4K 成片。

| 评测项目 | Clavilux 使用的模型 | 实测范围 | 本地成绩 |
| --- | --- | ---: | --- |
| [AgenticVBench v1.0](https://agenticvbench.com/leaderboard/v1.0) · 视频剪辑 | GPT-6.2 Sol | 62/64 道自动评分题 | 平均 **73.18/100**，36 道满分 |
| [FrontierHarness](https://frontierharness.org/) · 终端任务 | DeepSeek V4.1 Flash 1214 | 56/62 道 | 通过 **37/56**（66.1%） |
| [CameraLogBench](https://github.com/MediaStorm-Tech/MediaStormBench) · 实拍色卡 | GPT-6.1 Sol | 30/30 张 | 12 类编码等权平均正确率 **83.33%** |
| CameraLogBench · 实拍素材 | GPT-6.1 Sol | 随机抽测 120/330 段 | Top-1 正确率 **15.83%**（19/120） |

<details>
<summary><strong>与 Codex、Claude Code、OpenCode 的公开成绩对照</strong></summary>

Clavilux 使用本地 Docker 容器执行任务，其他三列根据 2026-12-29 的公开记录整理。每项成绩反映的是 Agent 与模型的共同表现。本轮本地结果未提交官方榜单。

| 指标 | Clavilux | Codex | Claude Code | OpenCode |
| --- | ---: | ---: | ---: | ---: |
| 视频剪辑 · 64 题折算均分，满分 100 | **70.89–74.01** | ≈38.91 | ≈31.72 | ≈26.75 |
| 终端任务 · 相同 56 道题的通过数 | 37 | 35 | 34 | 39 |
| 实拍色卡 · 各类编码等权平均正确率 | 83.33% | 91.67% | 100% | — |
| 实拍素材 · Top-1 正确率 | 15.83% | 21.52% | 27.58% | — |

**视频剪辑。** Clavilux 在 18 道分镜组接题中平均得 72.22 分，27 道镜头排序题平均 87.85 分，17 道视听修复题平均 50.88 分。另有两题缺少原版音轨，均按 0 分计得出下界，均按 100 分计得出上界。公开成绩按三类完整题量（18、28、18）加权，每个 Agent 取折算均分最高的组合。Codex 搭配 GPT-5.6-sol，Claude Code 搭配 Claude Fable 5，OpenCode 搭配 GPT-5.5。本地每题运行一次，公开评测每题运行 3 次。

**终端任务。** 四个 Agent 均使用 DeepSeek V4.1 Flash 1214，推理强度设为最高。本地调用 DeepSeek 官方 API，公开评测使用 MiniMax 托管服务。Clavilux 的成绩取自改进前的测试，每题保留首次有效判分。对照组为 Codex CLI、Claude Code 和 OpenCode 2.2.7。

**相机 Log 编码识别。** Clavilux 正确识别了 27/30 张色卡的编码，计分时每类编码权重相同。[影视飓风工具模式榜单](https://tech.ysjf.com/mediastormbench/#leaderboard)中，Codex 搭配 GPT-6.1 Sol，Claude Code 搭配 Claude Opus 5.5，均覆盖全部 330 段实拍素材。榜单未列出 OpenCode。这组研究数据来自 [CC BY-NC 4.0 数据集](https://huggingface.co/datasets/mediatech-tech/MediaStormBench)。

</details>

## 快速开始

### 桌面应用

直接从 [Releases](https://github.com/Yueran-ML/agent-harness/releases) 下载独立安装包（已内置 Python 与后台服务，开箱即用）。完整界面操作说明见 [desktop/README.md](desktop/README.md)。

Windows 工作室需要支持 Direct3D 12 的显卡和较新的驱动。AI 模型还需要 Microsoft Visual C++ 可再发行组件（x64）。首次启动会询问是否接受 DirectX Shader Compiler 条款。更新时先从托盘或菜单栏退出，再把新版解压到新目录。用户数据保存在程序目录之外。

- **Windows 10/11（x64）：** 解压 `Clavilux-…-windows-x64.zip` 并运行 `Clavilux.exe`。因安装包未签名，首次触发 SmartScreen 拦截时点击“更多信息”→“仍要运行”。
- **macOS 12+（Apple 芯片）：** 解压 `Clavilux-…-macos-arm64.zip`，将 `Clavilux.app` 拖入“应用程序”文件夹后，在终端执行一次以下命令解除隔离：

```bash
xattr -dr com.apple.quarantine /Applications/Clavilux.app
```

首次启动会依次引导你配置模型服务、API 密钥、可选的 GitHub 登录以及项目文件夹；也可以点击“只聊天”开启不关联任何项目的只读对话。

### 命令行

需要 Python 3.11+，通过 [PyPI](https://pypi.org/project/clavilux/) 安装（也支持使用 [uv](https://docs.astral.sh/uv/) 独立安装与升级）。

```bash
pip install clavilux          # or: uv tool install clavilux
clavilux setup                # choose provider, model, and API key
clavilux                      # interactive session in current directory
clavilux run "What does this project do? Answer in three sentences."
```

| 常用命令 | 用途 |
| --- | --- |
| `clavilux doctor` | 逐项检查模型服务连通性、Shell 环境与沙箱配置。 |
| `clavilux balance` | 查询当前密钥账户余额（目前仅 DeepSeek 支持接口查询）。 |
| `clavilux login github` | 登录 GitHub 以读取 Issue、PR 与检查状态，支持克隆、推送、建 PR 和评论（写操作前均需确认）。 |
| `clavilux reasoning-language zh` | 设置下一轮起模型全局推理语言（支持 `zh`、`en`、`ja` 或 `none`）。 成功时无输出。 |
| `clavilux --cwd DIR` | 指定 Agent 的工作目录。 |
| `pip install "clavilux[mcp]"` | 安装 Model Context Protocol（MCP）服务器所需的扩展依赖。 |

<details>
<summary><strong>支持的模型服务、密钥存储与环境变量</strong></summary>

内置 **DeepSeek**、**OpenAI**、**Anthropic（Claude）**、**Google（Gemini）**、**OpenRouter**、**Moonshot**、**智谱**、**硅基流动**，以及本机 **Ollama** 与 **LM Studio**；其他兼容 OpenAI Chat Completions 协议的服务可按地址添加。API 密钥默认保存在系统密钥环中（Windows 凭据管理器 / macOS 钥匙串，无密钥环时存至 `~/.clavilux`），绝不写入配置文件或会话日志，所有报错输出前均会自动剔除密钥。

环境变量在当前终端窗口内优先于已保存的密钥；未做配置时默认连接 DeepSeek 并读取 `DEEPSEEK_API_KEY`：

```powershell
# PowerShell (Windows)
$env:DEEPSEEK_API_KEY = "your-key"
```

```bash
# Bash / Zsh (Linux & macOS)
export DEEPSEEK_API_KEY="your-key"
```

</details>

## Agent 能力一览

| 能力 | 命令 / 工具 | 说明 |
| --- | --- | --- |
| **联网检索** | `web_fetch`、`web_search` | 将公开网页读取为文本，免密钥搜索 DuckDuckGo（也可用 `clavilux search-key tavily` / `clavilux search-key brave` 切换至 Tavily 或 Brave），默认拦截本机与内网地址。 |
| **图像理解** | `read` / 粘贴截图 | 将本地图片交给支持视觉的模型分析，桌面端输入框可直接粘贴截图随消息发送。 |
| **语言服务器** | `lsp` | 改完文件后自动附带 LSP 诊断信息，并支持查定义、查引用和符号检索。 |
| **文件回退** | `/rewind`、`/rewind N` | 需要在 PATH 中找到 Git。可回到仍有快照的轮次开始前。Git 忽略的文件、媒体文件和缓存目录不在快照内。 |
| **计划模式** | `/plan` | 只读分析与方案规划，不修改文件、不执行变更。 |
| **上下文与统计** | `/context`、`/compact`、`/verdict` | `/context` 查看用量，`/compact [要保留的内容]` 压缩对话，`/verdict right` 或 `/verdict wrong` 给上一轮记对错。用 `clavilux sessions stats` 汇总正确率、费用和浪费。 |
| **会话导出** | `/export`、`/export md` | 将完整对话导出为独立 HTML 页面或 Markdown 文档。 |
| **结构化输出** | `clavilux run --output-schema FILE` | 约束命令行回答严格符合指定的 JSON Schema 并直接输出 JSON。 |
| **Docker 沙箱** | `clavilux --sandbox docker` / `CLAVILUX_SANDBOX=docker` | 在仅挂载工作目录的容器内运行命令，默认断网，可按配置仅放行指定域名。 在补丁中设置 `sandbox.docker.network: allowed` 和 `allowed_hosts` 可限制联网域名。 |
| **定时任务** | `clavilux schedules add` | 仅在桌面应用打开项目时按分钟、小时、天或周执行。仅停留在主页或聊天页时不会执行。需要审批且没有规则放行的操作将被阻止。 |
| **独立工作树** | `clavilux worktrees add NAME` | 为单个任务创建独立分支的 Git Worktree 副本，完成后合并回主分支或丢弃。 |
| **编辑器接入** | `clavilux acp` | 实现 Agent Client Protocol（ACP），直接对接 Zed 等支持协议的编辑器。 |
| **视频剪辑工具** | `CLAVILUX_VIDEO=1` | 让 Agent 按语音转录剪片、生成字幕、调节调色节点、匹配镜头并导出，与工作室共用时间线（桌面端可在设置中开启“视频工具”）。 pip 安装包不含引擎。请将 `CLAVILUX_ENGINE` 指向桌面版的 `resources/engine/clavilux-engine.exe`（Windows）或 `Clavilux.app/Contents/Resources/engine/clavilux-engine`（macOS）。暂不支持 Linux。 |

## 连接 MCP 服务器

安装 `clavilux[mcp]` 后，编辑 `~/.clavilux/config.yml` 或 `CLAVILUX_HOME` 下的 `config.yml`。在现有 `patch` 列表中添加服务器，或按下方示例新建配置文件，并将示例地址换成可信服务器的地址。

```yaml
patch:
  - insert:
      - id: docs-server
        plugin: clavilux.mcp.server
        config:
          server: docs
          url: https://example.org/mcp
```

本地服务器请将 `url` 换为 `command`（可执行文件绝对路径）和 `args` 参数列表。重启项目服务或终端后，使用 `/mcp` 查看连接。停用 MCP 的配置会跳过这些服务器。

## 多 Agent 工作流

工作流通过脚本将复杂任务拆解给多个 Agent 分头处理，并由 `workflow` 工具统一调度与汇总结果。

- **内置与自定义工作流：** 开箱附带 `review`、`research`、`judge` 与 `migrate`，同时自动读取项目 `.clavilux/workflows` 及全局目录中的 Markdown 工作流。
- **桌面端实时监控：** 打开“工作流”视图（`Ctrl+Shift+J`，macOS 为 `⇧⌘J`），按任务查看每次运行的进度、花费、脚本源码、完整日志与 Agent 树。
- **运行中实时干预：** 可向执行中的 Agent 发送补充指令、修改排队中 Agent 的提示词、跳过指定步骤，或把本次运行另存为工作流。

## 剪辑工作室

打开项目后进入工作室。在媒体页导入素材，切到剪辑页把片段拖入时间线，分割或修剪片段，再到交付页选择输出位置并开始渲染。

桌面应用内置仿照 DaVinci Resolve 布局与快捷键的原生剪辑工作室（支持 Windows 与 macOS），基于显卡实时播放。人与 Agent 在同一条时间线上协同剪辑和调色，共用同一套撤销历史，Agent 此前剪辑的影片打开工作室时会自动转为时间线。

<p align="center">
  <img src="docs/assets/studio-tour.gif" width="100%"
       alt="Clavilux 剪辑工作室演示：媒体页、播放四个片段时间线的剪辑页、通过 Offset 与 Gain 色轮调暖画面的调色页、实时电平表跳动的 Fairlight 页，以及交付页。">
</p>
<p align="center">
  <sub>工作室各核心页面的真实录屏演示。<a href="docs/assets/README.md#the-studio">制作方法</a></sub>
</p>

| 页面 | 核心功能 |
| --- | --- |
| **媒体（Media）** | 媒体池管理、多机位同步（按时间码、入出点或声音对齐），以及单片段输入色彩空间、LUT 与反向 DRT 设置。 |
| **快编与剪辑（Cut & Edit）** | 源/时间线双检视器、音视频与字幕多轨剪辑、多机位宫格切换（最高 3 × 3 / 4 × 4）、转场、标题、变速与达芬奇习惯键位。 |
| **合成（Fusion）** | 单片段节点式合成（`MediaIn`/`MediaOut`、Merge、Transform、Background、几何遮罩、Blur、Mosaic、Delta Keyer、Text+、Tracker、Planar Tracker），配备检查器与样条编辑器。 |
| **调色（Color）** | 串行/并行/图层节点树、片段/群组/时间线分级调色、一级校色与 Log、自定义与 6 条 HSL 曲线、HSL/RGB/LUM 限定器、可跟踪 Power Windows、带实时预览的 LUT 浏览器与生成 LUT、画廊静帧与 PowerGrade、5 种示波器、镜头匹配与自动调色。 |
| **色彩管理与 HDR** | 基于 OpenColorIO 支持 DaVinci YRGB、Color Managed、ACEScct 与 ACEScc；支持 Windows HDR 与 macOS EDR 监看，以及 10 bit HLG/PQ HDR 导出。 |
| **照片（Photo）** | 仿照 Resolve 21 照片页布局（相册、检视器/灯箱、RAW/照片/美颜/效果/文件检查器），支持 Lightroom 风格星级/旗标/颜色标签键位、裁切拉直、版本对比、参数同步与批量导出。 |
| **音频（Fairlight）** | 共用剪辑页音轨与音量/声像关键帧，提供轨道与总线调音台、发送、环绕声像、EQ、Dynamics、插入效果、自动化曲线、实时电平表、响度分析（`video_loudness`、`video_duck`）及 YouTube/Spotify 参考响度目标。 |
| **交付（Deliver）** | 渲染队列与可复用预设；支持 H.264、HEVC、AV1、ProRes、DNxHR（MP4/MOV/MXF）与 WAV/M4A/FLAC/MP3/Opus，可配置帧率、响度标准、外挂/内嵌/烧录字幕、水印与数据烧录。 |

Windows（`resources/engine`）与 macOS（`Clavilux.app/Contents/Resources/engine`）安装包均自带渲染引擎；开发模式下自动读取仓库 `engine/` 构建产物或 `CLAVILUX_ENGINE` 指定路径。Linux 端工作室入口呈置灰状态，其余功能均可正常使用。

## 聊天平台助手

使用你自己的机器人凭证，将 Clavilux 接入常用即时通讯工具。

| 平台 | 安装与命令行配置 | 单聊能力 | 群聊能力 | 专属目录 |
| --- | --- | --- | --- | --- |
| **[飞书](https://www.feishu.cn) / Lark** | `pip install "clavilux[feishu]"` · `clavilux feishu --setup` | 自建企业应用（仅限本人）；读取共享文档与文本文件，发送 `SKILL.md` 即可装技能，不运行命令。 | — | `~/Clavilux/feishu`（可按需开放写权限） |
| **[企业微信](https://work.weixin.qq.com)** | `pip install "clavilux[wecom]"` · `clavilux wecom --setup` | 智能机器人（API 长连接模式）；支持读取文字、语音转写内容与文本文件。 | 群内 `@` 提及触发回复，按群独立会话，仅只读各自 `groups/` 目录。 | `~/Clavilux/wecom` (私聊可选写入权限) |
| **[QQ](https://q.qq.com)** | `pip install "clavilux[qq]"` · `clavilux qq --setup` | WebSocket 机器人，默认跟随全局推理设置；不改动文件、不执行命令，不读取私人指令。 | 群内 `@` 提及触发回复，内置 `remember` 工具维护 4000 字符群记忆。 | `~/Clavilux/qq` (`groups/<name>/memory.md`) |

三个助手均可在桌面端“设置”中直接配置，支持最小化至系统托盘（macOS 菜单栏）驻留及开机自启，并可分别覆盖全局 `--model` 与 `--effort` 参数。

## 从 Columbina 升级

升级前先从托盘或菜单栏退出 Columbina 并备份数据。首次启动会将 `%APPDATA%\Columbina` 或 `~/Library/Application Support/Columbina` 改名为同级的 `Clavilux`。旧版不会自动找回已迁移的数据。如需回退，请先按[发布说明](https://github.com/Yueran-ML/agent-harness/releases)恢复目录名。macOS 需要重新开启登录时启动。

PyPI 包名与命令行均已更名为 `clavilux`（使用 uv 时依次执行 `uv tool uninstall columbina` 与 `uv tool install clavilux`）：

```bash
pip uninstall columbina
pip install clavilux
```

首次启动时，Clavilux 会自动迁移 `~/.columbina` → `~/.clavilux`、项目目录 `.columbina` → `.clavilux`、助手目录 `~/Columbina` → `~/Clavilux` 以及 Windows 上的 AI 模型目录 `%LOCALAPPDATA%\Columbina` → `%LOCALAPPDATA%\Clavilux`。未设置对应的 `CLAVILUX_…` 环境变量时，旧的 `COLUMBINA_…` 变量仍会继续生效。

请将钩子命令里写死的 `.columbina` 路径改为 `.clavilux`。钩子可同时使用 `COLUMBINA_PROJECT_DIR` 和 `CLAVILUX_PROJECT_DIR`。

## 文档

[示例](examples/)包含[内核演示](examples/kernel_demo.py)、[时钟](examples/clock.py)、[Git 推送保护](examples/no_push.py)和[带插件配置说明的字数统计工具](examples/word_count.py)。

- [桌面应用技术说明（英文）](desktop/README.md) — 界面快捷键、Trace 执行轨迹视图、工作流面板与工作室架构说明。
- [基准评测表](docs/bench/README.md) — 两款 DeepSeek 模型的评测结果、各部件对比与费用统计。
- [视觉素材与录屏说明](docs/assets/README.md) — 图标绘制方式、终端演示与工作室录屏的制作说明。

## 许可证

代码与文档采用 MIT 许可证，详见 [LICENSE](LICENSE)。

演示中的第三方素材按各自许可使用，详见[素材说明](docs/assets/README.md)。DaVinci Resolve、Fusion 和 Fairlight 等商标归各自权利人所有。Clavilux 是独立项目，与其权利人无关联，也未获其背书。
