<p align="center">
  <img src="https://raw.githubusercontent.com/Yueran-ML/agent-harness/main/docs/assets/clavilux-icon.svg" width="112" height="112"
       alt="Clavilux icon: a glass prism on black, turning a beam of white light into a fan of color.">
</p>

<h1 align="center">Clavilux</h1>

<p align="center">
  <strong>A plugin-based AI agent harness and multimodal desktop workspace, written from scratch in Python.</strong>
</p>

<p align="center">
  <b>English</b> · <a href="https://github.com/Yueran-ML/agent-harness/blob/main/README.zh-CN.md">简体中文</a> · <a href="https://github.com/Yueran-ML/agent-harness/blob/main/README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Python 3.11 and 3.12" src="https://img.shields.io/badge/python-3.11%20%7C%203.12-8b7fd6?labelColor=1b1b2f&logo=python&logoColor=white">
  <img alt="CI coverage threshold 90%" src="https://img.shields.io/badge/coverage%20threshold-90%25-8b7fd6?labelColor=1b1b2f">
  <img alt="Types: pyright, strict" src="https://img.shields.io/badge/types-pyright%20strict-8b7fd6?labelColor=1b1b2f">
  <img alt="Lint: ruff" src="https://img.shields.io/badge/lint-ruff-8b7fd6?labelColor=1b1b2f">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-8b7fd6?labelColor=1b1b2f">
</p>

<p align="center">
  <a href="#highlights">Highlights</a> ·
  <a href="#benchmark-results">Benchmarks</a> ·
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
  <img src="https://raw.githubusercontent.com/Yueran-ML/agent-harness/main/docs/assets/demo.gif" width="100%"
       alt="Clavilux at the terminal: the agent reads check.py and calc.py, fixes calc.py, asks before running python check.py, and explains the bug.">
</p>
<p align="center">
  <sub>Recorded DeepSeek run replayed in the terminal with real tool execution. <a href="https://github.com/Yueran-ML/agent-harness/blob/main/docs/assets/README.md#the-demo">How it was made</a></sub>
</p>

| Pillar | What you get |
| --- | --- |
| **Plugin Agent Core** | OpenAI Chat Completions (DeepSeek default) and Anthropic Messages API (with prompt caching and thinking), auto-compaction, crash recovery, Docker sandboxing, skills, hooks, and MCP servers. |
| **Multi-Agent Workflows** | Fan out complex tasks across parallel subagents, inspect live agent trees and costs, steer running agents, and save reusable Markdown workflows. |
| **Editing Studio** | Native GPU-accelerated video, audio, color, compositing, and photo studio (Windows & macOS) sharing one timeline and undo history with the agent. |
| **Chat Assistants** | Connect your own Feishu/Lark, WeCom, or QQ bot for direct messages and isolated group chats with per-assistant model and effort settings. |

## Benchmark Results

Clavilux earned full marks on **21 of 27 shot sequencing tasks** in AgenticVBench v1.0. It preserved **318 of 340** consecutive shot pairs in the original order (93.5%). In *Restaurant Bill*, it put all 19 shuffled shots back in place and exported the sequence in 4K.

| Benchmark | Model used with Clavilux | Coverage | Local result |
| --- | --- | ---: | --- |
| [AgenticVBench v1.0](https://agenticvbench.com/leaderboard/v1.0) · Video editing | GPT-6.2 Sol | 62/64 auto-graded tasks | **73.18/100** mean, 36 perfect scores |
| [FrontierHarness](https://frontierharness.org/) · Terminal tasks | DeepSeek V4.1 Flash 1214 | 56/62 tasks | **37/56** passed (66.1%) |
| [CameraLogBench](https://github.com/MediaStorm-Tech/MediaStormBench) · Color charts | GPT-6.1 Sol | 30/30 charts | **83.33%** accuracy averaged over 12 encodings |
| CameraLogBench · Real footage | GPT-6.1 Sol | 120/330 clips, sampled at random | **15.83%** top-1 accuracy (19/120) |

<details>
<summary><strong>Compare with Codex, Claude Code and OpenCode</strong></summary>

Clavilux executed tasks in local Docker containers. We compared these runs with public records available on 2026-12-29. Each score reflects the agent and model together. The local runs were not submitted for an official ranking.

| Metric | Clavilux | Codex | Claude Code | OpenCode |
| --- | ---: | ---: | ---: | ---: |
| Video editing · 64-task estimate out of 100 | **70.89–74.01** | ≈38.91 | ≈31.72 | ≈26.75 |
| Terminal tasks · passes on the same 56 tasks | 37 | 35 | 34 | 39 |
| Color charts · mean accuracy by encoding | 83.33% | 91.67% | 100% | — |
| Real footage · top-1 accuracy | 15.83% | 21.52% | 27.58% | — |

**Video editing.** Clavilux averaged 72.22 on 18 assembly tasks, 87.85 on 27 sequencing tasks and 50.88 on 17 repair tasks. Two tasks lacked the original audio. Scoring both at 0 gives the lower bound, and scoring both at 100 gives the upper bound. We weighted the published category scores by the full task counts (18, 28, 18) and used the highest estimated mean for each agent. Codex used GPT-5.6-sol, Claude Code used Claude Fable 5 and OpenCode used GPT-5.5. Clavilux ran once per task and the published systems ran 3 times.

**Terminal tasks.** All four used DeepSeek V4.1 Flash 1214 at maximum reasoning effort. Clavilux used the DeepSeek API and the public runs used MiniMax hosting. We report the first valid score for each task, recorded before subsequent changes to Clavilux. The public results are for Codex CLI, Claude Code and OpenCode 2.2.7.

**Camera Log identification.** Clavilux identified the encoding correctly on 27/30 charts. Each encoding has equal weight in the chart score. On the [MediaStorm agent leaderboard](https://tech.ysjf.com/mediastormbench/#leaderboard), Codex with GPT-6.1 Sol and Claude Code with Claude Opus 5.5 covered all 330 real clips. OpenCode had no entry. These research results use the [CC BY-NC 4.0 dataset](https://huggingface.co/datasets/mediatech-tech/MediaStormBench).

</details>

## Quick Start

### The desktop application

Download a self-contained build from [Releases](https://github.com/Yueran-ML/agent-harness/releases) (Python and the background service are bundled). See [desktop/README.md](https://github.com/Yueran-ML/agent-harness/blob/main/desktop/README.md) for full UI details.

The Windows studio needs a Direct3D 12 GPU and recent drivers. AI models also need the Microsoft Visual C++ Redistributable (x64). The first launch on Windows asks you to review the DirectX Shader Compiler terms. For updates, quit from the tray or menu bar and unpack the new build into a separate folder. Your data lives outside the program folder.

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
| `clavilux reasoning-language zh` | Set model reasoning language (`zh`, `en`, `ja`, or `none`) from the next turn onward. No output on success. |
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
| **Web access** | `web_fetch`, `web_search` | Fetch public pages as text and search via DuckDuckGo (or configure Tavily / Brave with `clavilux search-key tavily` / `clavilux search-key brave`). Blocks local and private network addresses. |
| **Vision** | `read` / paste image | Send local images to vision-capable models, or paste screenshots directly into the desktop composer. |
| **Language servers** | `lsp` | Automatic diagnostics after file edits, plus definitions, references, and symbol lookups. |
| **Turn rewind** | `/rewind`, `/rewind N` | Git must be on PATH. Restore a retained pre-turn snapshot. Git-ignored files, media and cache folders are excluded. |
| **Plan mode** | `/plan` | Read-only research and planning without modifying files or running edits. |
| **Context & stats** | `/context`, `/compact`, `/verdict` | Use `/context` to inspect usage and `/compact [what to keep]` to summarize. Mark the last turn with `/verdict right` or `/verdict wrong`. `clavilux sessions stats` reports accuracy, costs and wasted spending. |
| **Export** | `/export`, `/export md` | Save any conversation as a standalone HTML page or Markdown file. |
| **Structured output** | `clavilux run --output-schema FILE` | Constrain CLI output to a JSON Schema and emit valid JSON. |
| **Docker sandbox** | `clavilux --sandbox docker` / `CLAVILUX_SANDBOX=docker` | Run commands inside a container mounted to your workspace with no network (or an explicit host allowlist). Configure the network allowlist in a patch with `sandbox.docker.network: allowed` and `allowed_hosts`. |
| **Scheduled tasks** | `clavilux schedules add` | Run recurring tasks every few minutes, hourly, daily, or weekly while a desktop project is open. Home and chat alone do not run schedules. Unattended actions requiring approval are blocked unless permitted by a rule. |
| **Git worktrees** | `clavilux worktrees add NAME` | Give each task an isolated branch copy that merges back or drops cleanly when finished. |
| **Editor integration** | `clavilux acp` | Speak the Agent Client Protocol (ACP) to editors such as Zed. |
| **Video tools** | `CLAVILUX_VIDEO=1` | Let the agent cut clips by transcript, generate subtitles, grade Color nodes, match shots, and export on the shared studio timeline (also toggleable via *Video tools* in desktop settings). The Python wheel omits the engine. Set `CLAVILUX_ENGINE` to the desktop installation’s `resources/engine/clavilux-engine.exe` on Windows or `Clavilux.app/Contents/Resources/engine/clavilux-engine` on macOS. Linux is unsupported. |

## Connect an MCP server

Install `clavilux[mcp]`, then edit `~/.clavilux/config.yml` (or `config.yml` in `CLAVILUX_HOME`). Add a server to the existing `patch` list, or create the file with the example below. Replace the example address with the endpoint of a server you trust.

```yaml
patch:
  - insert:
      - id: docs-server
        plugin: clavilux.mcp.server
        config:
          server: docs
          url: https://example.org/mcp
```

For a local server, replace `url` with `command` (the executable's absolute path) and an `args` list. Restart the project service or terminal and use `/mcp` to check the connection. Profiles that disable MCP skip these servers.

## Multi-Agent Workflows

Workflows let Clavilux split a task across multiple agents and aggregate their results through a script run by the `workflow` tool.

- **Built-in & saved workflows:** Ships with `review`, `research`, `judge`, and `migrate`, and loads custom Markdown workflows from `.clavilux/workflows` (per project or global).
- **Live desktop monitor:** Open *Workflows* (`Ctrl+Shift+J` / `⇧⌘J` on macOS) to track runs by task, progress, cost, script source, logs, and the full agent tree.
- **Interactive steering:** Message running agents, edit prompts of queued agents, skip individual steps, or save any run as a reusable workflow.

## Editing Studio

Open Studio in a project. Import a clip on Media, drag it to the timeline on Edit, split or trim it, then choose a destination on Deliver and start the render.

The desktop application includes a DaVinci Resolve-style editing studio powered by a native GPU engine on Windows and macOS. Humans and the agent edit and grade the exact same timeline with a single shared undo history, and previous agent cuts open directly as timelines.

<p align="center">
  <img src="https://raw.githubusercontent.com/Yueran-ML/agent-harness/main/docs/assets/studio-tour.gif" width="100%"
       alt="Clavilux Editing Studio: Media page, Edit page playing a four-clip timeline, Color page warming the image with Offset and Gain wheels, Fairlight page with live meters, and Deliver page.">
</p>
<p align="center">
  <sub>Screen recording across the studio pages. <a href="https://github.com/Yueran-ML/agent-harness/blob/main/docs/assets/README.md#the-studio">How it was made</a></sub>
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
| **[WeCom](https://work.weixin.qq.com)** | `pip install "clavilux[wecom]"` · `clavilux wecom --setup` | Smart bot (API long connection); reads text, voice transcripts & text files. | Replies to `@mentions` per group; read-only inside group folder (`groups/`). | `~/Clavilux/wecom` (optional write access in direct chats) |
| **[QQ](https://q.qq.com)** | `pip install "clavilux[qq]"` · `clavilux qq --setup` | WebSocket bot that inherits the service’s reasoning settings by default; no file edits, shell commands, or personal instructions. | Replies to `@mentions` per group with `remember` tool (4000-char group memory). | `~/Clavilux/qq` (`groups/<name>/memory.md`) |

All three can also be configured under *Settings* in the desktop app, kept running in the system tray (or macOS menu bar) with optional login startup, and assigned individual `--model` and `--effort` overrides.

## Coming from Columbina

Quit Columbina from the tray or menu bar first and back up your data. The first launch moves the desktop profile from `%APPDATA%\Columbina` or `~/Library/Application Support/Columbina` to the sibling `Clavilux` folder. The old version cannot find the moved data. See the [release notes](https://github.com/Yueran-ML/agent-harness/releases) for rollback steps before reopening it. Re-enable login startup on macOS.

The PyPI package and CLI command are now `clavilux` (with uv, run `uv tool uninstall columbina` then `uv tool install clavilux`):

```bash
pip uninstall columbina
pip install clavilux
```

On first launch, Clavilux automatically migrates `~/.columbina` → `~/.clavilux`, project `.columbina` → `.clavilux`, assistant chats `~/Columbina` → `~/Clavilux`, and Windows AI models `%LOCALAPPDATA%\Columbina` → `%LOCALAPPDATA%\Clavilux`. Existing `COLUMBINA_…` environment variables continue to work whenever the corresponding `CLAVILUX_…` variable is unset.

Update any hard-coded `.columbina` paths in hook commands to `.clavilux`. Both `COLUMBINA_PROJECT_DIR` and `CLAVILUX_PROJECT_DIR` are available to hooks.

## Documentation

The [examples](https://github.com/Yueran-ML/agent-harness/tree/main/examples/) include a [kernel demo](https://github.com/Yueran-ML/agent-harness/blob/main/examples/kernel_demo.py), a [clock](https://github.com/Yueran-ML/agent-harness/blob/main/examples/clock.py), a [Git guard](https://github.com/Yueran-ML/agent-harness/blob/main/examples/no_push.py) and a [word counter with plugin setup instructions](https://github.com/Yueran-ML/agent-harness/blob/main/examples/word_count.py).

- [Desktop application guide](https://github.com/Yueran-ML/agent-harness/blob/main/desktop/README.md) — interface shortcuts, trace view, workflows UI, and studio architecture.
- [Benchmark tables](https://github.com/Yueran-ML/agent-harness/blob/main/docs/bench/README.md) — results across two DeepSeek models, component comparisons, and cost breakdown.
- [Assets and recordings](https://github.com/Yueran-ML/agent-harness/blob/main/docs/assets/README.md) — provenance of the icon, terminal demo, and studio tour recordings.

## License

MIT, for the code and documentation. See [LICENSE](https://github.com/Yueran-ML/agent-harness/blob/main/LICENSE).

Third-party footage in the demos retains its own licenses. See [asset credits](https://github.com/Yueran-ML/agent-harness/blob/main/docs/assets/README.md). DaVinci Resolve, Fusion and Fairlight are trademarks of their respective owners. Clavilux is independent and has no affiliation with or endorsement from those owners.
