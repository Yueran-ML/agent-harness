<p align="center">
  <img src="docs/assets/columbina-wings.png" width="100%"
       alt="A winged figure floats before a full moon, above ruins that stand in still water.">
</p>
<p align="center">
  <sub>Fan art, made with an AI image generator. <a href="#the-character-behind-the-name">About the pictures</a></sub>
</p>

<h1 align="center">Columbina</h1>

<p align="center">
  <strong>A plugin-based agent harness, written from scratch in Python.</strong>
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
  <a href="#the-character-behind-the-name">The name</a> ·
  <a href="#what-it-is">What it is</a> ·
  <a href="#download-and-set-up">Download and set up</a> ·
  <a href="#documentation">Documentation</a>
</p>

## The character behind the name

The project is named after Columbina, a character of *Genshin Impact*. She is introduced
as the third of the Eleven Fatui Harbingers and goes by the name Damselette. Like the
other Harbingers she is named after a figure of the Italian commedia dell'arte, in her
case Colombina. Her story is set in Nod-Krai and has to do with the moon, which is why
there is a moon in every picture here. She has been a playable character since early in
2026, a 5-star Hydro character who fights with a catalyst.

The pictures show her as a fan sees her. The author made them with an AI image generator,
ChatGPT, and they are not official artwork. Each file is kept as the generator wrote it,
with the Content Credentials that say how it was made.

<p align="center">
  <img src="docs/assets/columbina-ruins.png" width="100%"
       alt="The same figure sits among ruins by the water, with a small light between her hands.">
</p>

<details>
<summary>A storyboard</summary>
<br>
<p align="center">
  <img src="docs/assets/columbina-storyboard.png" width="100%"
       alt="Twelve small scenes of the same figure, with the name Columbina and a mark for it.">
</p>

The words in this picture belong to the picture. They are no list of what the program
does.

</details>

If the pictures make you curious about her, you are welcome to meet her in the game.
*Genshin Impact* is free to play. Its official site is
[genshin.hoyoverse.com](https://genshin.hoyoverse.com/), and the one for mainland China is
[ys.mihoyo.com](https://ys.mihoyo.com/).

*Genshin Impact* and its characters belong to HoYoverse (miHoYo). This project is the work
of a fan. It is not affiliated with HoYoverse and not endorsed by it. The pictures are not
part of the software, and the license below does not cover them. See
[`docs/assets`](docs/assets/README.md).

## What it is

Columbina runs an agent against a language model and lets it work in a directory of
yours. The agent reads, searches and changes files and runs commands, and what a call may
do is decided before it runs. Everything that Columbina is made of is a plugin of a small
asyncio kernel: the model adapter, the tool registry, the session log, and the agent loop
itself.

<p align="center">
  <img src="docs/assets/demo.gif" width="100%"
       alt="Columbina at the terminal: the agent reads check.py and calc.py, mends calc.py, asks before it runs python check.py, and says what was wrong.">
</p>
<p align="center">
  <sub>A run of DeepSeek, played again at the terminal: the replies are those of a recorded run, and the tools ran for real. <a href="docs/assets/README.md#the-demo">How it was made</a></sub>
</p>

**Status:** early development. Nine of ten stages are done, and Columbina is on PyPI. Of
the last, the service for other programs is built, and the desktop app on top of it is under way. `columbina` holds a
conversation with an agent at the terminal, and `columbina run` gives it one task and
prints the answer. The agent talks to a model over the OpenAI Chat Completions protocol,
DeepSeek by default, and to Claude over the Messages API of Anthropic. A conversation that
outgrows its model is made shorter by itself,
and a session can be taken up again after the program was killed. Skills, hooks, subagents
and the tools of MCP servers add to the agent without a change to the program. With
Docker, the commands of the agent run in a container that has the working directory and no
network.

## Download and set up

### The desktop application

The desktop application holds a conversation with Columbina in a window. It brings a Python
and the service of its own, so nothing else needs to be installed, and it is downloaded from
the [releases](https://github.com/Yueran-ML/agent-harness/releases) of this repository:

- On Windows 10 or 11 on x64, unpack `Columbina-…-windows-x64.zip` and open `Columbina.exe`.
  The application is not signed, so SmartScreen asks once: choose *More info*, then
  *Run anyway*.
- On macOS 12 or later on Apple silicon, unpack `Columbina-…-macos-arm64.zip` and move
  `Columbina.app` into *Applications*. It is not signed with a certificate of Apple, and
  macOS opens it once this command has been run in a terminal:

```bash
xattr -dr com.apple.quarantine /Applications/Columbina.app
```

The first page leads to a service of models and its key, to GitHub if you like, and to a
project folder. *Just chat* begins a conversation that belongs to no project, in which Columbina
changes no file and runs no command. [desktop/README.md](desktop/README.md) says what the window
does.

### The command line

Columbina needs Python 3.11 or newer, and is installed from
[PyPI](https://pypi.org/project/columbina/):

```bash
pip install columbina
```

With [uv](https://docs.astral.sh/uv/), `uv tool install columbina` installs the command apart
from other projects, and `uv tool upgrade columbina` brings it up to date later. The tools of
servers that speak the Model Context Protocol need a few more packages, which
`pip install "columbina[mcp]"` brings along.

A model comes from a service, and a service wants an API key. Columbina asks for both:

```bash
columbina setup
```

It asks which service the model is to come from, which model to use, and for the key.
DeepSeek, OpenAI, Anthropic (Claude), Google (Gemini), OpenRouter, Moonshot, Zhipu and
SiliconFlow are known by name, and so are Ollama and LM Studio on the same machine. Claude is spoken to in the
protocol of Anthropic itself, which keeps the beginning of a conversation in a cache and
tells what the model thought. Any other service that speaks the OpenAI Chat Completions
protocol is added by its address. The key is typed without being shown. It is
stored in the keyring of the system, such as the Credential Manager of Windows or the
Keychain of macOS, and in a file in `~/.columbina` where the system has none.

A key can be given in an environment variable instead, and the variable goes before a
stored key. Where nothing was chosen, Columbina talks to DeepSeek and reads
`DEEPSEEK_API_KEY`. In PowerShell on Windows:

```powershell
$env:DEEPSEEK_API_KEY = "your-key"
```

In a shell on Linux or macOS:

```bash
export DEEPSEEK_API_KEY="your-key"
```

Set like this, the variable lasts until that window is closed. A key is read when a request
is made. It is never part of a profile or of a stored session, and it is cut out of every
error message before the message is shown or stored.

`columbina doctor` sees whether all of this is in place. It asks the service for its models
with the key, looks for the shell and the sandbox, and says in a line each what would be in
the way of a session.

`columbina balance` says how much money the account of the key has left. DeepSeek is the one
service that tells a program. `columbina reasoning-language zh` has the model reason in
Chinese from the next turn on, in every conversation; `en` and `ja` are the others, and `none`
asks for no language.

A conversation at the terminal begins with this command, and the agent works in the
directory that it is given in:

```bash
columbina
```

A task can also be given on the command line, and the answer is printed:

```bash
columbina run "What does this project do? Answer in three sentences."
```

`--cwd DIR` names another directory for the agent to work in.

Signed in to GitHub, the agent also works on the repositories that you choose for it there.
It reads issues, pull requests and their checks, clones, pushes a branch, opens a pull
request and comments, and it asks you before every push, pull request and comment.

```bash
columbina login github
```

### More that the agent does

- **The web.** `web_fetch` reads a page as text, and `web_search` searches DuckDuckGo with no
  key; `columbina search-key` keeps a key of Tavily or Brave instead. Addresses of this machine
  and of its network are never fetched.
- **Pictures.** `read` shows a picture to a model that takes pictures, and a screenshot pasted
  into the desktop application goes with the message.
- **Language servers.** After a file is changed, what its language server finds wrong is said
  with the result, and the tool `lsp` asks for definitions, references and symbols.
- **Going back.** The files are kept before every turn, apart from the repository of the project:
  `/rewind` lists the turns, and `/rewind N` puts the files back as they were before turn N.
- **Planning first.** In plan mode, `/plan`, the agent reads and thinks and changes nothing.
- **What a conversation is made of.** `/context` says it, and `/compact WHAT TO KEEP` sums it up
  with what to keep. The status line says about what a task cost; `columbina sessions stats`
  sums the sessions up, with what you said of their turns with `/verdict`.
- **A page of a conversation.** `/export` writes the conversation into a page of HTML, and
  `/export md` into Markdown.
- **An answer that fits a schema.** `columbina run --output-schema FILE` has the answer fit a JSON
  Schema, and prints it as JSON.
- **A network of a few hosts.** With Docker, the commands may reach the hosts that the profile
  allows, and no others.
- **Tasks at set times.** `columbina schedules add` has a task run every so many minutes, every
  hour, day or week while the desktop application is open.
- **A worktree for a task.** `columbina worktrees add NAME` gives a task a copy of the project on a
  branch of its own, which is merged into the project, or dropped, when it is done.
- **An editor holds the conversation.** `columbina acp` speaks the Agent Client Protocol, for an
  editor such as Zed.
- **Video.** With `COLUMBINA_VIDEO=1` the agent cuts a film by what is said in it, adds
  subtitles from the speech, grades it on the nodes of the Color page, matches its shots and
  exports it, on the same timeline as the editing studio below. In the desktop application the
  switch *Video tools* in the settings, or its button in the head of the conversation beside the
  studio, gives these tools to the agent of a project; a chat never has them.

### Workflows

A workflow is a script that hands the parts of a task to many agents and gathers what they
return. The agent writes one and runs it with its tool `workflow`, or runs a saved one: a file
of Markdown in `.columbina/workflows` of the project, one kept for all projects, or one of those
that come with Columbina, `review`, `research`, `judge` and `migrate`. In the desktop
application, *Workflows* in the bar of the window, or Ctrl+Shift+J (⇧⌘J on macOS), lists the
runs of the project by task, with how far each has come and what it cost. A run shows its
script, its log and the tree of its agents: an agent that runs can be told something, one that
waits can be given another prompt, one can be skipped, and the run can be saved as a workflow.
The saved workflows are listed there too, and run with a click.

### The editing studio

The desktop application has an editing studio, made after DaVinci Resolve: a media pool, a Cut
page, an Edit page with a source viewer and a timeline viewer, and a Color page; a timeline of
video, audio and subtitle tracks, an inspector, transitions, titles and changes of speed, with
Resolve's keys and mouse gestures. It plays timelines in real time on the graphics card, and
exports H.264, HEVC or ProRes with SRT subtitles beside the film. The agent edits and grades the
same timeline with its video tools, and the person and the agent undo each other's steps in one
history. Films that the agent cut before are made timelines when the studio opens. Its pages
are Media, Cut, Edit, Fusion, Color, Photo, Fairlight and Deliver.

Clips of several cameras become a multicam clip in the media pool, their angles laid against each
other by timecode, by their In or Out points, or by their sound. On the Edit and Cut pages the
source viewer then shows the angles of the multicam clip under the playhead in a grid of up to
3 × 3 (4 × 4 where the setting allows it), and a click on an angle chooses it for that clip,
picture and sound, the picture alone or the sound alone.

The Fusion page builds the composition of one clip as a graph of nodes, as Resolve's Fusion page
does: MediaIn and MediaOut, Merge, Transform, Background, rectangle, ellipse and polygon masks,
Blur, Mosaic, Delta Keyer, Text+, Tracker and Planar Tracker. The node editor lies under the
viewer, the Inspector at the right and the Spline Editor beneath. The node chosen has its
controls on the picture, and a tracker follows its patterns from the playhead.

The Fairlight page works on the same audio tracks as Edit. Clip volume and pan have keyframes;
fade handles, crossfades, channel mapping and Normalize Audio Levels share the same controls
across the pages. The mixer has track and bus faders, sends, surround panning, EQ, Dynamics and
insert effects, with user presets and live meters. Automation lanes can be drawn or recorded,
and follow timeline edits. Loudness analysis and the `video_loudness` and `video_duck` tools
use the engine's mix and the same undo history. Platform loudness presets such as YouTube and
Spotify are working targets, not official delivery requirements. Fairlight, like the rest of
the editing studio, runs on Windows and macOS.

The Color page grades as Resolve does. Each clip has a tree of nodes, serial, parallel and layer
nodes, outside nodes and key mixers among them, and a group of clips and the timeline have
grades of their own. Its palettes are Primaries (wheels, bars and Log), Curves (custom and the
six HSL curves, with Soft Clip), Qualifier (HSL, RGB and LUM, with Matte Finesse), Window,
Tracker, Blur (Blur, Sharpen and Mist) and Key. Power Windows are linear, circular, polygon,
curve and gradient; they are drawn and moved on the viewer, several points of a curve at once,
inverted or taken away from each other, and kept as presets that every project shares, and made
to follow the picture by the tracker, with a cloud of points or with points of your own; a key
adds a node with a window already on it. LUTs are dropped on nodes from a browser that shows
each on a test image, and with Live Preview on the viewer before it is applied; Generate LUT
writes a grade out as a LUT. The Gallery keeps stills and PowerGrades, to wipe against the frame
or to fill a split screen. The video scopes are a waveform, a parade, a vectorscope, a histogram
and a CIE chromaticity diagram, docked or in a window of their own. Shot Match to This Clip
makes clips look alike by an adjustment that no palette shows, as in Resolve, and Auto Color
balances a clip into its Lift and Gain.

Colour management follows Resolve's Project Settings. A new project is graded in DaVinci YRGB,
not managed, as in Resolve; DaVinci YRGB Color Managed, ACEScct and ACEScc are chosen there,
their transforms those of OpenColorIO and its ACES configs, and the input colour space, the LUTs
and the Inverse DRT of each clip are set in the media pool. The viewer shows HDR on a display
for which Windows has HDR on, and on a Mac shows an HDR picture in extended dynamic range (EDR)
on a display that has it; an export to an HDR output space (HLG or PQ) is written in 10 bits and
tagged as HDR.

The Photo page is laid out as the Photo page of Resolve 21: the albums and stills of the project
at the left, the viewer or the LightBox in the middle, an inspector with the tabs Raw, Photo,
Beauty, Effects and File at the right, and the filmstrip of the album at the foot. Its keys are
those of the Library of Lightroom, for ratings, flags and colour labels. A photo is cropped and
straightened on the viewer and compared with its file or another version; the settings of one
photo are copied, pasted or synced onto others, and the photos chosen are exported into a folder.
What the page changes is undone in the one history of the studio.

The Deliver page renders a timeline, as Resolve's does: the render settings at the left, the
viewer in the middle and the render queue, kept beside the project, at the right. A film is
H.264, HEVC, AV1, ProRes or DNxHR in MP4, MOV or MXF, and the sound alone goes into WAV, M4A,
FLAC, MP3 or Opus. The settings take another frame rate, the buses of the mix, a loudness
standard, subtitles beside the film, inside it or burned into the picture, a watermark and a line
of data, and a range from an In to an Out point. A preset keeps the settings that belong to no
one timeline.

The studio runs on Windows and macOS. On Linux its entry is greyed out and says why, and the
rest of Columbina runs there as usual. The agent's video tools and `columbina video` use the same
engine as the studio: each package brings its own (`resources/engine` on Windows,
`Columbina.app/Contents/Resources/engine` on macOS), and in development the desktop application
finds one built from `engine/` of the repository, or the one that `COLUMBINA_ENGINE` names.

### An assistant in Feishu

Columbina can also answer you in [Feishu](https://www.feishu.cn) or Lark, through a custom app
of your own that only you talk to. It reads the documents that you share with the app and the
files of text that you send it, and takes a skill that is sent as a `SKILL.md`. It runs no
commands and changes none of your files: what you send it is kept in a folder of its own,
`~/Columbina/feishu`, and you may let it change the files in that folder. In the desktop
application it is set up under *Settings*, *Assistant in Feishu*, which also lists what to do in
the developer console of Feishu. While it runs, closing the window keeps the application in the
tray (the menu bar of macOS), and the application can start there when you sign in to Windows or
log in to your Mac; macOS may want you to allow it first, in System Settings under General,
Login Items. At the command line, `columbina feishu --setup` takes the app and `columbina feishu`
runs the assistant. The package of its connection comes with `pip install "columbina[feishu]"`.

### An assistant in WeCom

In the same way, Columbina can answer you in [WeCom](https://work.weixin.qq.com), through a smart
bot of your own that uses the API mode with a long connection. It answers you alone, in your
chat with the bot, and reads what you write or say there and the files of text that you send
it. It works in a folder of its own, `~/Columbina/wecom`, and is set up under *Settings*,
*Assistant in WeCom*, with the Bot ID and the Secret from the page of the bot. At the command
line, `columbina wecom --setup` takes the bot and `columbina wecom` runs the assistant. What it
needs comes with `pip install "columbina[wecom]"`.

Put the bot in a group, and it answers whoever mentions it there, in a conversation for each
group. In a group it only reads, and only the files of the folder that the group has in
`groups`: none of your files, skills or own instructions.

### An assistant in QQ

Columbina can chat in [QQ](https://q.qq.com) too, through a bot of your own whose events come by
WebSocket. In a chat of your own it answers you alone; put it in a group, and it answers whoever
mentions it there, in a conversation for each group. It answers quickly with a fast model that
thinks not at all, changes none of your files and runs no command, and is given none of your own
instructions. In a group its one tool is `remember`: whoever writes there may ask it to remember
something, and it writes that down in the memory of the group, a file in the folder of the group
under `~/Columbina/qq/groups`, which holds 4000 characters and is read to it as each turn begins. It is
set up under *Settings*, *Assistant in QQ*, with the AppID and the AppSecret of the bot; there
each group is given a name, and its memory is read or forgotten. At the command line, `columbina qq --setup`
takes the bot and `columbina qq` runs the assistant. What it needs comes with
`pip install "columbina[qq]"`.

Each assistant may ask a model of its own, and think as hard as you choose for it, in its part of
*Settings* or with `--model` and `--effort`. What is left empty follows what holds for all.

## Documentation

- [The tables of the benchmark](docs/bench/README.md) give its results with two models of
  DeepSeek, part by part, and what they cost.

## License

MIT, for the code and the documents. See [LICENSE](LICENSE).
