<p align="center">
  <img src="docs/assets/columbina-wings.png" width="100%"
       alt="一个展开双翼的身影悬在满月之前，下方是立在静水中的废墟。">
</p>
<p align="center">
  <sub>同人图，由 AI 图像生成工具制作。<a href="#关于哥伦比娅">关于这些图片</a></sub>
</p>

<h1 align="center">Columbina</h1>

<p align="center">
  <strong>用 Python 从零写起的插件化 Agent harness</strong>
</p>

<p align="center">
  <a href="README.md">English</a> · <b>简体中文</b> · <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Yueran-ML/agent-harness/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Python 3.11 和 3.12" src="https://img.shields.io/badge/python-3.11%20%7C%203.12-8b7fd6?labelColor=1b1b2f&logo=python&logoColor=white">
  <img alt="覆盖率 100%" src="https://img.shields.io/badge/coverage-100%25-8b7fd6?labelColor=1b1b2f">
  <img alt="类型检查 pyright strict 模式" src="https://img.shields.io/badge/types-pyright%20strict-8b7fd6?labelColor=1b1b2f">
  <img alt="代码检查 ruff" src="https://img.shields.io/badge/lint-ruff-8b7fd6?labelColor=1b1b2f">
  <img alt="许可证 MIT" src="https://img.shields.io/badge/license-MIT-8b7fd6?labelColor=1b1b2f">
</p>

<p align="center">
  <a href="#关于哥伦比娅">名字</a> ·
  <a href="#这是什么">这是什么</a> ·
  <a href="#下载与部署">下载与部署</a> ·
  <a href="#文档">文档</a>
</p>

## 关于哥伦比娅

项目的名字取自《原神》中的角色哥伦比娅（Columbina）。她登场时的身份是愚人众十一执行官的第三席，代号「少女」。和其他执行官一样，她的名字出自意大利即兴喜剧里的人物，对应的是 Colombina。她的故事发生在挪德卡莱，与月亮有关，所以这里的每张图里都有月亮。她在 2026 年初成为可以使用的角色，是使用法器的 5 星水元素角色。

这些图片是一位爱好者眼中的她。它们由作者用 AI 图像生成工具 ChatGPT 制作，不是官方美术作品。每个文件都保持生成工具输出时的原样，带着说明其制作方式的内容凭证（Content Credentials）。

<p align="center">
  <img src="docs/assets/columbina-ruins.png" width="100%"
       alt="同一个身影坐在水边的废墟之间，双手之间捧着一点微光。">
</p>

<details>
<summary>分镜图</summary>
<br>
<p align="center">
  <img src="docs/assets/columbina-storyboard.png" width="100%"
       alt="同一个身影的十二个小画面，其中有 Columbina 这个名字和为它设计的一个标记。">
</p>

这张图里的文字是画面的一部分，并不是在列举程序的功能。

</details>

如果这些图片让你对她有了兴趣，欢迎到游戏里认识她。《原神》可以免费游玩。它的官方网站是 [genshin.hoyoverse.com](https://genshin.hoyoverse.com/)，面向中国大陆的官方网站是 [ys.mihoyo.com](https://ys.mihoyo.com/)。

《原神》及其角色归 HoYoverse（米哈游）所有。本项目是爱好者的作品，与 HoYoverse 没有关联，也未获得其认可。这些图片不是软件的一部分，下面的许可证不涵盖它们。详见 [`docs/assets`](docs/assets/README.md)。

## 这是什么

Columbina 让一个 Agent 接上语言模型，在你指定的目录里工作。Agent 读文件、搜索、改文件、执行命令，每次调用能做什么在执行之前判定。Columbina 的各个组成部分都是一个小型 asyncio 内核上的插件，包括模型适配器、工具注册表、会话日志，以及 Agent 循环本身。

<p align="center">
  <img src="docs/assets/demo.gif" width="100%"
       alt="Columbina 在终端里：Agent 读了 check.py 和 calc.py，修好 calc.py，运行 python check.py 之前先征得同意，最后说明错在哪里。">
</p>
<p align="center">
  <sub>在终端里回放的一次 DeepSeek 运行：模型的回复来自一次录制下来的真实运行，工具是真实执行的。<a href="docs/assets/README.md#the-demo">制作方法</a></sub>
</p>

**状态**：处于早期开发阶段。十个阶段已完成九个，Columbina 已经发布到 PyPI。最后一个阶段里，供其他程序使用的服务已经做好，建在它上面的桌面应用正在进行。`columbina` 在终端里和 Agent 对话，`columbina run` 把一个任务交给它并打印回答。Agent 通过 OpenAI Chat Completions 协议与模型通信，默认接 DeepSeek；和 Claude 则通过 Anthropic 的 Messages API 通信。对话超过模型的上限时会自动压缩，进程被杀之后可以接着原来的会话继续。技能、钩子、子代理和 MCP 服务器的工具可以在不改程序的情况下扩展 Agent。有 Docker 时，Agent 的命令可以在容器里执行，容器里只有工作目录，没有网络。

## 下载与部署

### 桌面应用

桌面应用在一个窗口里和 Columbina 对话。它自带 Python 和服务，不用再装别的东西，从本仓库的 [Releases](https://github.com/Yueran-ML/agent-harness/releases) 下载：

- Windows 10 或 11（x64）：解压 `Columbina-…-windows-x64.zip`，打开 `Columbina.exe`。应用没有签名，SmartScreen 会拦一次：点“更多信息”，再点“仍要运行”。
- macOS 12 或更新的版本（Apple 芯片）：解压 `Columbina-…-macos-arm64.zip`，把 `Columbina.app` 移到“应用程序”文件夹。它没有用 Apple 的证书签名，在终端里运行一次下面这条命令之后，macOS 才会打开它：

```bash
xattr -dr com.apple.quarantine /Applications/Columbina.app
```

首页会带你连上模型服务、填好密钥，愿意的话登录 GitHub，再选一个项目文件夹。不想选项目的话，点“只聊天”就能直接聊，这样的对话不属于任何项目，Columbina 在里面不改动文件，也不运行命令。窗口能做什么，见 [desktop/README.md](desktop/README.md)。

### 命令行

Columbina 需要 Python 3.11 或更新的版本，从 [PyPI](https://pypi.org/project/columbina/) 安装：

```bash
pip install columbina
```

用 [uv](https://docs.astral.sh/uv/) 的话，`uv tool install columbina` 把命令和别的项目分开安装，以后用 `uv tool upgrade columbina` 更新到最新。Model Context Protocol 服务器的工具还需要几个额外的包，`pip install "columbina[mcp]"` 会一并装上。

模型来自某个服务，而服务需要 API 密钥。这两样 Columbina 都会问：

```bash
columbina setup
```

它会问模型来自哪个服务、用哪个模型，以及密钥是什么。DeepSeek、OpenAI、Anthropic（Claude）、Google（Gemini）、OpenRouter、Moonshot、智谱和硅基流动可以直接按名字选，本机上的 Ollama 和 LM Studio 也一样。Claude 走 Anthropic 自己的协议，对话开头会进缓存，也能看到模型的思考。其他支持 OpenAI Chat Completions 协议的服务可以按地址添加。输入密钥时屏幕上不显示。密钥保存在系统密钥环里，例如 Windows 的凭据管理器或 macOS 的钥匙串；系统没有密钥环时，保存在 `~/.columbina` 里的一个文件中。

密钥也可以放在环境变量里，环境变量优先于保存下来的密钥。什么都没选的时候，Columbina 接 DeepSeek，读取 `DEEPSEEK_API_KEY`。在 Windows 的 PowerShell 里这样写：

```powershell
$env:DEEPSEEK_API_KEY = "your-key"
```

在 Linux 或 macOS 的 shell 里这样写：

```bash
export DEEPSEEK_API_KEY="your-key"
```

这样设置的变量只在这个窗口里有效，窗口关掉就没有了。密钥在发请求时才读取。它从不写进清单（profile）或保存下来的会话，每条报错信息在显示或保存之前也会先剔除密钥。

`columbina doctor` 检查这些是否都已就绪。它带上密钥向服务索取模型列表，查看 shell 和沙箱，并逐行说明哪一项会挡住会话。

`columbina balance` 查询密钥所在账户的余额，目前只有 DeepSeek 对程序公开余额。`columbina reasoning-language zh` 让模型从下一回合起在所有对话里用中文推理；也可以选 `en` 或 `ja`，`none` 表示不指定。

执行下面的命令就开始在终端里对话，Agent 在执行命令的那个目录里工作：

```bash
columbina
```

也可以在命令行上直接给出一个任务，程序会打印回答：

```bash
columbina run "What does this project do? Answer in three sentences."
```

`--cwd DIR` 可以让 Agent 在别的目录里工作。

登录 GitHub 之后，Agent 还能处理你在 GitHub 上选给它的仓库：读 issue、PR 和它们的检查结果，克隆仓库、推送分支、开 PR、发评论。每次推送、开 PR 和发评论之前，它都会先问你。

```bash
columbina login github
```

### Agent 还能做的事

- **上网。** `web_fetch` 把网页读成文字，`web_search` 免密钥搜 DuckDuckGo；`columbina search-key` 可以改用 Tavily 或 Brave 的密钥。本机和内网的地址一律不抓。
- **看图。** `read` 把图片交给支持图片的模型；在桌面端输入框里粘贴截图，会随消息一起发出。
- **语言服务器。** 改完文件后，语言服务器发现的问题会附在结果后面；`lsp` 工具可以查定义、引用和符号。
- **回退。** 每轮开始前都会把文件存一份（不碰项目自己的 git 仓库）：`/rewind` 列出各轮，`/rewind N` 把文件恢复到第 N 轮之前。
- **先计划。** 计划模式（`/plan`）下，Agent 只阅读和思考，不改任何东西。
- **对话由什么组成。** `/context` 会说明；`/compact 要保留的内容` 按你的要求压缩。状态栏显示任务大约花了多少钱；`columbina sessions stats` 汇总各次会话，连同你用 `/verdict` 对各轮的评价。
- **导出对话。** `/export` 把对话写成 HTML 页面，`/export md` 写成 Markdown。
- **按 Schema 回答。** `columbina run --output-schema FILE` 让答案符合一个 JSON Schema，并以 JSON 输出。
- **只放行几个网站。** 用 Docker 时，命令只能访问配置里允许的网站。
- **定时任务。** `columbina schedules add` 让任务在桌面端打开期间每隔几分钟、每小时、每天或每周运行。
- **每个任务一个工作树。** `columbina worktrees add 名称` 给任务一份在独立分支上的项目副本，做完后合并进项目或丢弃。
- **由编辑器来对话。** `columbina acp` 支持 Agent Client Protocol，可以接 Zed 这类编辑器。
- **剪视频。** 设 `COLUMBINA_VIDEO=1` 后，Agent 可以按视频里说的话剪片子、根据语音加字幕、在调色页的节点上调色、做镜头匹配并导出，用的是下面剪辑工作室里的同一条时间线。在桌面应用里，设置中的“视频工具”开关，或工作室旁边对话顶栏上的对应按钮，可以把这些工具交给项目里的 Agent；聊天里始终没有这些工具。

### 工作流

工作流是一段脚本，它把一个任务拆给许多 Agent 分头去做，再汇总它们的结果。Agent 可以自己写一段，用 `workflow` 工具运行，也可以运行已保存的工作流：项目 `.columbina/workflows` 里的 Markdown 文件、为所有项目保存的工作流，或 Columbina 自带的 `review`、`research`、`judge` 和 `migrate`。在桌面应用里，点窗口标题栏上的“工作流”或按 Ctrl+Shift+J（macOS 上为 ⇧⌘J），会按任务列出这个项目的各次运行，显示每次运行的进度和花费。打开一次运行可以看到它的脚本、日志和 Agent 树：可以对正在运行的 Agent 说句话，给还在排队的 Agent 换一个提示词，跳过某个 Agent，也可以把这次运行另存为工作流。已保存的工作流也列在这里，点一下就能运行。

### 剪辑工作室

桌面应用里有一个仿照 DaVinci Resolve 的剪辑工作室：媒体池、快编页、带源检视器和时间线检视器的剪辑页，以及调色页；有视频、音频和字幕轨的时间线，检查器、转场、标题和变速，快捷键和鼠标操作都与达芬奇一致。时间线在显卡上实时播放，可以导出 H.264、HEVC 或 ProRes，字幕另存为影片旁的 SRT。Agent 用视频工具剪辑和调色同一条时间线，人和 Agent 共用一条撤销历史。以前由 Agent 剪过的片子，在打开工作室时会转成时间线。工作室有媒体、快编、剪辑、Fusion、调色、照片、Fairlight 和交付八个页面。

几台摄影机拍的片段可以在媒体池里做成多机位片段，各机位按时间码、入点或出点，或者按声音对齐。在剪辑页和快编页上，源检视器会把播放头下多机位片段的各个机位排成宫格，最多 3 × 3（设置允许时可到 4 × 4），点一个机位就把它用到这个片段上，可以同时切换画面和声音，也可以只切画面或只切声音。

Fusion 页和达芬奇的 Fusion 页一样，用节点图搭建一个片段的合成：MediaIn 和 MediaOut、Merge、Transform、Background、矩形、椭圆和多边形遮罩、Blur、Mosaic、Delta Keyer、Text+、Tracker 和 Planar Tracker。节点编辑器在检视器下方，检查器在右边，样条编辑器在节点编辑器下面。选中的节点在画面上有自己的控制手柄，跟踪器从播放头开始跟踪它的特征点。

Fairlight 页与 Edit 页共用音轨和音频控件：片段音量与声像关键帧、淡变把手、交叉淡化、声道映射和音量归一化。调音台提供轨道与总线推子、发送、环绕声像、EQ、Dynamics、插入效果、用户预设和实时电平表；自动化既能画线，也能录制，并随时间线编辑移动。响度分析以及 `video_loudness`、`video_duck` 工具使用引擎里的同一份混音，共用撤销历史。YouTube、Spotify 等平台响度预设是工作参考目标，并非官方交付规范。Fairlight 与剪辑工作室的其他部分一样，支持 Windows 和 macOS。

调色页的调色方式与达芬奇相同。每个片段一棵节点树，有串行、并行、图层节点，外部节点和键混合器；片段组和整条时间线也各有自己的调色。调板有一级校色（校色轮、校色条和 Log 色轮）、曲线（自定义曲线和六种 HSL 曲线，带柔化裁切）、限定器（HSL、RGB、LUM 三种，带遮罩优化）、窗口、跟踪器、模糊（模糊、锐化、薄雾）和键。窗口有线性、圆形、多边形、曲线和渐变五种，在检视器上画和移动，曲线的多个点可以一起改，窗口可以反转、可以从别的窗口中减去，也可以存成所有工程共用的预设，还可以用跟踪器让它跟着画面走（云跟踪或自选的点）；一个快捷键就能添加一个已经带窗口的节点。LUT 从 LUT 浏览器拖到节点上，浏览器里每个 LUT 都有套在测试图上的缩略图，打开实时预览后套用前就能在检视器上看到效果；“生成 LUT”把一张调色导出成 LUT。画廊保存静帧和 PowerGrade，可以和当前画面划像对比，也可以排进分屏。示波器有波形图、分量图、矢量图、直方图和 CIE 色度图，可以停靠，也可以放在独立窗口里。“镜头匹配到此片段”用一个调板上看不到的调整让片段彼此一致，和达芬奇一样；“自动调色”把片段的黑白平衡写进 Lift 和 Gain。

色彩管理与达芬奇的工程设置一致。新工程默认用 DaVinci YRGB、不做色彩管理，和达芬奇一样；在工程设置里可以改用 DaVinci YRGB Color Managed、ACEScct 或 ACEScc，转换来自 OpenColorIO 及其 ACES 配置；每个片段的输入色彩空间、LUT 和反向 DRT 在媒体池里设置。显示器在 Windows 里打开了 HDR 时，检视器显示 HDR；在 Mac 上，显示器支持 EDR（扩展动态范围）时，检视器把 HDR 画面显示为 HDR；输出色彩空间是 HDR（HLG 或 PQ）时，导出按 10 bit 编码并带 HDR 标记。

照片页的布局与达芬奇 Resolve 21 的照片页一致：左边是工程里的相册和静帧，中间是检视器或灯箱，右边是带 Raw、Photo、Beauty、Effects、File 五个标签的检查器，底部是相册的胶片条。快捷键与 Lightroom 图库模块相同，用来打星级、加旗标和颜色标签。照片可以在检视器上裁切和拉直，也可以和原文件或另一个版本对比；一张照片的设置可以复制、粘贴或同步到其他照片上，选中的照片可以导出到一个文件夹。照片页的改动和其他页面共用一条撤销历史。

交付页和达芬奇的交付页一样用来渲染时间线：左边是渲染设置，中间是检视器，右边是渲染队列，队列跟工程保存在一起。影片可以是 MP4、MOV 或 MXF 里的 H.264、HEVC、AV1、ProRes 或 DNxHR，只导出声音时可以是 WAV、M4A、FLAC、MP3 或 Opus。渲染设置可以改帧率，选混音的总线和响度标准，把字幕放在影片旁边、封进文件或烧录进画面，加水印和一行数据，并限定从入点到出点的范围。预设保存与具体时间线无关的设置。

剪辑工作室支持 Windows 和 macOS。在 Linux 上工作室入口是灰的，并说明原因，Columbina 的其他功能照常可用。Agent 的视频工具和 `columbina video` 与工作室使用同一个引擎：安装包自带引擎（Windows 在 `resources/engine`，macOS 在 `Columbina.app/Contents/Resources/engine`）；开发时桌面应用会找到从仓库 `engine/` 构建的引擎，也可以用 `COLUMBINA_ENGINE` 指定。

### 飞书助手

Columbina 也可以在[飞书](https://www.feishu.cn)或 Lark 里回复你：用你自己创建的企业自建应用，只有你能和它聊天。它能读分享给应用的文档和你发给它的文本文件，发给它一个 `SKILL.md` 就装上一个技能；它不运行命令，也不改动你的文件，你发给它的东西存在它自己的文件夹 `~/Columbina/feishu` 里；你也可以允许它修改这个文件夹里的文件。桌面应用里在“设置”的“飞书助手”一节设置，那里也列出了在飞书开发者后台要做的步骤；助手运行时关掉窗口，应用会留在托盘里（macOS 上是菜单栏），在 Windows 和 macOS 上还可以设成登录时启动到这里；macOS 可能要你先在“系统设置”的“通用”里点“登录项”，允许 Columbina。命令行里用 `columbina feishu --setup` 填入应用，用 `columbina feishu` 运行助手，长连接需要的包用 `pip install "columbina[feishu]"` 安装。

### 企业微信助手

Columbina 也可以在[企业微信](https://work.weixin.qq.com)里回复你：用你自己创建的智能机器人，开启“API 模式”并选择“长连接”。助手只在你和机器人的单聊里回复你一个人，能读你写的消息、语音转成的文字和你发给它的文本文件。它在自己的文件夹 `~/Columbina/wecom` 里工作。桌面应用里在“设置”的“企业微信助手”一节设置，填入机器人配置页上的 Bot ID 和 Secret。命令行里用 `columbina wecom --setup` 填入机器人，用 `columbina wecom` 运行助手，需要的包用 `pip install "columbina[wecom]"` 安装。

把机器人拉进群后，群里谁 @ 它都会回复，每个群单独一个对话。在群里它只读，而且只读这个群在 `groups` 下的文件夹，看不到你的文件、技能和私人说明。

### QQ 助手

Columbina 也可以在 [QQ](https://q.qq.com) 里聊天：用你自己创建的机器人，事件接收方式选 WebSocket。私聊里只回复你一个人；把机器人拉进群后，群里谁 @ 它都会回复，每个群单独一个对话。它用不深想的快模型回答，不改你的文件也不运行命令，也读不到你的私人说明。在群里它只有一个工具 `remember`：群里的人可以让它记住一件事，它就写进这个群的记忆，也就是 `~/Columbina/qq/groups` 下这个群的文件夹里的一个文件。记忆最多 4000 个字符，每轮开始时都会告诉它。桌面应用里在“设置”的“QQ 助手”一节设置，填入机器人的 AppID 和 AppSecret；在那里还可以给每个群起名字，查看或清除它的记忆。命令行里用 `columbina qq --setup` 填入机器人，用 `columbina qq` 运行助手，需要的包用 `pip install "columbina[qq]"` 安装。

每个助手都可以单独选模型和思考强度：在“设置”里各自那一节选，或者用 `--model` 和 `--effort`。留空的一项跟随全局设置。

## 文档

- [基准的表](docs/bench/README.md)给出 DeepSeek 两个模型上的结果、各部件的对比和花费。

## 许可证

代码和文档采用 MIT 许可证，见 [LICENSE](LICENSE)。
