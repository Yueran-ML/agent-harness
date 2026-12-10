<p align="center">
  <img src="docs/assets/clavilux-icon.svg" width="112" height="112"
       alt="Clavilux icon: a glass prism on black, turning a beam of white light into a fan of color.">
</p>

<h1 align="center">Clavilux</h1>

<p align="center">
  <strong>A plugin-based AI agent harness and multimodal desktop workspace, written from scratch in Python.</strong>
</p>

<p align="center">
  <b>English</b> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Python 3.11 and 3.12" src="https://img.shields.io/badge/python-3.11%20%7C%203.12-8b7fd6?labelColor=1b1b2f&logo=python&logoColor=white">
  <img alt="Coverage: 100%" src="https://img.shields.io/badge/coverage-100%25-8b7fd6?labelColor=1b1b2f">
  <img alt="Types: pyright, strict" src="https://img.shields.io/badge/types-pyright%20strict-8b7fd6?labelColor=1b1b2f">
  <img alt="Lint: ruff" src="https://img.shields.io/badge/lint-ruff-8b7fd6?labelColor=1b1b2f">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-8b7fd6?labelColor=1b1b2f">
</p>

<p align="center">
  <a href="#highlights">Highlights</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#agent-capabilities">Capabilities</a> ·
  <a href="#multi-agent-workflows">Workflows</a> ·
  <a href="#editing-studio">Editing Studio</a> ·
  <a href="#chat-assistants">Chat Assistants</a>
</p>

> Named after Thomas Wilfred's 1920s light-playing instrument. Previously called **Columbina** — see [Coming from Columbina](#coming-from-columbina) for upgrade details.

## Highlights

Clavilux connects language models to your local workspace so an agent can read, search, edit files, and run commands with pre-execution permission checks. Every component — model adapter, tool registry, session log, and agent loop — is a plugin on a compact `asyncio` kernel, available as both a terminal CLI and a cross-platform desktop app.

<p align="center">
  <img src="docs/assets/demo.gif" width="100%"
       alt="Clavilux at the terminal: the agent reads check.py and calc.py, fixes calc.py, asks before running python check.py, and explains the bug.">
</p>
<p align="center">
  <sub>Recorded DeepSeek run replayed in the terminal with real tool execution. <a href="docs/assets/README.md#the-demo">How it was made</a></sub>
</p>

| Pillar | What you get |
| --- | --- |
| **Plugin Agent Core** | OpenAI Chat Completions (DeepSeek default) and Anthropic Messages API (with prompt caching and thinking), auto-compaction, crash recovery, Docker sandboxing, skills, hooks, and MCP servers. |
| **Multi-Agent Workflows** | Fan out complex tasks across parallel subagents, inspect live agent trees and costs, steer running agents, and save reusable Markdown workflows. |
| **Editing Studio** | Native GPU-accelerated video, audio, color, compositing, and photo studio (Windows & macOS) sharing one timeline and undo history with the agent. |
| **Chat Assistants** | Connect your own Feishu/Lark, WeCom, or QQ bot for direct messages and isolated group chats with per-assistant model and effort settings. |

## Quick Start

### The desktop application

Download a self-contained build from [Releases](https://github.com/Yueran-ML/agent-harness/releases) (Python and the background service are bundled). See [desktop/README.md](desktop/README.md) for full UI details.

- **Windows 10/11 (x64):** Unpack `Clavilux-…-windows-x64.zip` and open `Clavilux.exe`. Because the build is unsigned, choose *More info* → *Run anyway* in SmartScreen once.
- **macOS 12+ (Apple silicon):** Unpack `Clavilux-…-macos-arm64.zip`, move `Clavilux.app` into *Applications*, and clear quarantine once:

```bash
xattr -dr com.apple.quarantine /Applications/Clavilux.app
```

On first launch, Clavilux guides you through choosing a model service, API key, optional GitHub sign-in, and a project folder. You can also choose *Just chat* for a read-only conversation outside any project.

### Command line

Requires Python 3.11+ from [PyPI](https://pypi.org/project/clavilux/) (or isolated installs via [uv](https://docs.astral.sh/uv/)).

```bash
pip install clavilux          # or: uv tool install clavilux
clavilux setup                # choose provider, model, and API key
clavilux                      # interactive session in current directory
clavilux run "What does this project do? Answer in three sentences."
```

| Command | Purpose |
| --- | --- |
| `clavilux doctor` | Verify model API connectivity, shell availability, and sandbox setup. |
| `clavilux balance` | Check remaining account credit (currently supported by DeepSeek). |
| `clavilux login github` | Sign in to GitHub to read issues/PRs/checks, clone, push, open PRs, and comment (asks before every write). |
| `clavilux reasoning-language zh` | Set model reasoning language (`zh`, `en`, `ja`, or `none`) from the next turn onward. |
| `clavilux --cwd DIR` | Run the agent against a specific working directory. |
| `pip install "clavilux[mcp]"` | Install optional dependencies for Model Context Protocol (MCP) servers. |

<details>
<summary><strong>Supported providers, keyring storage &amp; environment variables</strong></summary>

Built-in providers include **DeepSeek**, **OpenAI**, **Anthropic (Claude)**, **Google (Gemini)**, **OpenRouter**, **Moonshot**, **Zhipu**, **SiliconFlow**, plus local **Ollama** and **LM Studio**; any other OpenAI Chat Completions endpoint can be added by URL. Keys are stored in your system keyring (Windows Credential Manager / macOS Keychain, falling back to `~/.clavilux`), never saved in profiles or sessions, and redacted from all error messages.

Environment variables override stored keys for the active shell session. By default, Clavilux talks to DeepSeek and reads `DEEPSEEK_API_KEY`:

```powershell
# PowerShell (Windows)
$env:DEEPSEEK_API_KEY = "your-key"
```

```bash
# Bash / Zsh (Linux & macOS)
export DEEPSEEK_API_KEY="your-key"
```

</details>

## Agent Capabilities

| Capability | Command / Tool | Description |
| --- | --- | --- |
| **Web access** | `web_fetch`, `web_search` | Fetch public pages as text and search via DuckDuckGo (or configure Tavily / Brave with `clavilux search-key`). Blocks local and private network addresses. |
| **Vision** | `read` / paste image | Send local images to vision-capable models, or paste screenshots directly into the desktop composer. |
| **Language servers** | `lsp` | Automatic diagnostics after file edits, plus definitions, references, and symbol lookups. |
| **Turn rewind** | `/rewind`, `/rewind N` | Snapshots files before each turn (outside git) so you can roll back cleanly to any turn. |
| **Plan mode** | `/plan` | Read-only research and planning without modifying files or running edits. |
| **Context & stats** | `/context`, `/compact`, `/verdict` | Inspect context usage, compact with retention rules, estimate cost, and summarize sessions via `clavilux sessions stats`. |
| **Export** | `/export`, `/export md` | Save any conversation as a standalone HTML page or Markdown file. |
| **Structured output** | `clavilux run --output-schema FILE` | Constrain CLI output to a JSON Schema and emit valid JSON. |
| **Docker sandbox** | Docker profile | Run commands inside a container mounted to your workspace with no network (or an explicit host allowlist). |
| **Scheduled tasks** | `clavilux schedules add` | Run recurring tasks every few minutes, hourly, daily, or weekly while the desktop app is open. |
| **Git worktrees** | `clavilux worktrees add NAME` | Give each task an isolated branch copy that merges back or drops cleanly when finished. |
| **Editor integration** | `clavilux acp` | Speak the Agent Client Protocol (ACP) to editors such as Zed. |
| **Video tools** | `CLAVILUX_VIDEO=1` | Let the agent cut clips by transcript, generate subtitles, grade Color nodes, match shots, and export on the shared studio timeline (also toggleable via *Video tools* in desktop settings). |

## Multi-Agent Workflows

Workflows let Clavilux split a task across multiple agents and aggregate their results through a script run by the `workflow` tool.

- **Built-in & saved workflows:** Ships with `review`, `research`, `judge`, and `migrate`, and loads custom Markdown workflows from `.clavilux/workflows` (per project or global).
- **Live desktop monitor:** Open *Workflows* (`Ctrl+Shift+J` / `⇧⌘J` on macOS) to track runs by task, progress, cost, script source, logs, and the full agent tree.
- **Interactive steering:** Message running agents, edit prompts of queued agents, skip individual steps, or save any run as a reusable workflow.

## Editing Studio

The desktop application includes a DaVinci Resolve-style editing studio powered by a native GPU engine on Windows and macOS. Humans and the agent edit and grade the exact same timeline with a single shared undo history, and previous agent cuts open directly as timelines.

<p align="center">
  <img src="docs/assets/studio-tour.gif" width="100%"
       alt="Clavilux Editing Studio: Media page, Edit page playing a four-clip timeline, Color page warming the image with Offset and Gain wheels, Fairlight page with live meters, and Deliver page.">
</p>
<p align="center">
  <sub>Screen recording across the studio pages. <a href="docs/assets/README.md#the-studio">How it was made</a></sub>
</p>

| Page | Key Capabilities |
| --- | --- |
| **Media** | Media pool, multicam sync (timecode, In/Out, or audio), per-clip input color space, LUTs, and Inverse DRT. |
| **Cut & Edit** | Dual source/timeline viewers, multi-track video/audio/subtitle editing, multicam grid (up to 3 × 3 / 4 × 4), transitions, titles, speed changes, and Resolve-style shortcuts. |
| **Fusion** | Node-graph clip compositing (`MediaIn`/`MediaOut`, Merge, Transform, Background, shape masks, Blur, Mosaic, Delta Keyer, Text+, Tracker, Planar Tracker), Inspector, and Spline Editor. |
| **Color** | Serial/parallel/layer node trees, clip/group/timeline grades, Primaries/Log, Custom & 6 HSL Curves, HSL/RGB/LUM Qualifier, tracked Power Windows, LUT browser with Live Preview & Generate LUT, Gallery stills/PowerGrades, 5 scopes, Shot Match, and Auto Color. |
| **Color Mgmt & HDR** | DaVinci YRGB, Color Managed, ACEScct, and ACEScc via OpenColorIO; Windows HDR and macOS EDR viewing with 10-bit HLG/PQ HDR export. |
| **Photo** | Resolve 21-style albums, viewer/LightBox, Raw/Photo/Beauty/Effects/File inspector, Lightroom-style rating/flag/color-label keys, crop/straighten, version compare, settings sync, and folder export. |
| **Fairlight** | Shared audio tracks, keyframed volume/pan, track/bus mixer, sends, surround pan, EQ, Dynamics, insert FX, automation lanes, live meters, loudness analysis (`video_loudness`, `video_duck`), and platform working targets (YouTube, Spotify). |
| **Deliver** | Render queue and reusable presets; H.264, HEVC, AV1, ProRes, DNxHR (MP4/MOV/MXF) and WAV/M4A/FLAC/MP3/Opus; custom frame rate, loudness standard, SRT/embedded/burned subtitles, watermarks, and data burn-in. |

The studio engine is bundled in Windows (`resources/engine`) and macOS (`Clavilux.app/Contents/Resources/engine`) releases, and discovered from `engine/` or `CLAVILUX_ENGINE` during development. On Linux, the studio entry is grayed out while all other Clavilux features work normally.

## Chat Assistants

Talk to Clavilux from your messaging apps using your own bot credentials.

| Platform | Install & CLI Setup | Direct Message | Group Chat | Workspace |
| --- | --- | --- | --- | --- |
| **[Feishu](https://www.feishu.cn) / Lark** | `pip install "clavilux[feishu]"` · `clavilux feishu --setup` | Custom app (you only); reads shared docs & text files; installs `SKILL.md` skills; no shell commands. | — | `~/Clavilux/feishu` (optional write access) |
| **[WeCom](https://work.weixin.qq.com)** | `pip install "clavilux[wecom]"` · `clavilux wecom --setup` | Smart bot (API long connection); reads text, voice transcripts & text files. | Replies to `@mentions` per group; read-only inside group folder (`groups/`). | `~/Clavilux/wecom` |
| **[QQ](https://q.qq.com)** | `pip install "clavilux[qq]"` · `clavilux qq --setup` | WebSocket bot with fast model; no file edits, shell commands, or personal instructions. | Replies to `@mentions` per group with `remember` tool (4000-char group memory). | `~/Clavilux/qq/groups` |

All three can also be configured under *Settings* in the desktop app, kept running in the system tray (or macOS menu bar) with optional login startup, and assigned individual `--model` and `--effort` overrides.

## Coming from Columbina

The PyPI package and CLI command are now `clavilux` (with uv, run `uv tool uninstall columbina` then `uv tool install clavilux`):

```bash
pip uninstall columbina
pip install clavilux
```

On first launch, Clavilux automatically migrates `~/.columbina` → `~/.clavilux`, project `.columbina` → `.clavilux`, assistant chats `~/Columbina` → `~/Clavilux`, and Windows AI models `%LOCALAPPDATA%\Columbina` → `%LOCALAPPDATA%\Clavilux`. Existing `COLUMBINA_…` environment variables continue to work whenever the corresponding `CLAVILUX_…` variable is unset.

## Documentation

- [Desktop application guide](desktop/README.md) — interface shortcuts, trace view, workflows UI, and studio architecture.
- [Benchmark tables](docs/bench/README.md) — results across two DeepSeek models, component comparisons, and cost breakdown.
- [Assets and recordings](docs/assets/README.md) — provenance of the icon, terminal demo, and studio tour recordings.

## License

MIT, for the code and documentation. See [LICENSE](LICENSE).
