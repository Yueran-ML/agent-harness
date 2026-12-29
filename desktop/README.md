# Clavilux desktop

The desktop application is a window for a conversation with Clavilux. An Electron
shell opens the window, lets the user choose a project folder and starts the service
process `clavilux serve` in it. A React interface shows the session and turns what
the user does into requests. The two talk in JSON-RPC, one message to a line, over the
standard input and output of the service process.

A package for Windows on x64 and one for macOS on Apple silicon are downloaded from the
releases of the repository, as the [README](../README.md#the-desktop-application) says.
Each bundles Python with Clavilux, and nothing else needs to be
installed. The application also runs from source.

The icon of the application, a prism of glass on black, and its opening, a beam of light,
are drawn by code, the icon at each build and the opening as it plays, and the MIT license
covers them as it covers the rest. [ASSETS.md](ASSETS.md) says where the typefaces come from.

## Run from source

Node.js 22.12 or newer is needed.

```console
npm install
npm run dev
```

`npm run dev` serves the interface in a browser against a replay of a recorded session.
Nothing is asked of a model, no command is run and no file is changed.

```console
npm run desktop
```

`npm run desktop` builds the interface and opens it in Electron. Without further
settings it starts the same replay as a process of its own.

## The interface

A task is shown turn by turn: what was said, what the agent did on the way, and what
came of it. Once a turn has its answer, the steps fold into one line that says how long
it took. A turn that did not end as it should says what happened and why, and offers
what can be done next.

When the agent needs a yes, a card with the full command or path stands above the
input field, and the conversation stays readable. What is sent while a turn runs is
read at its next step. Sent with Ctrl+Enter (⌘Enter on macOS), it is read at once: the
reply that is being written stops, what had arrived of it stays, and the turn goes on
with what was said. A tool that only reads is stopped, and one that changes files or
runs a command finishes first. If the turn is stopped first, what was not read comes
back into the input field. If the task is left first, it is the draft of that task when the task
is opened again.

A pet can stand on the desktop, over the other windows, and follow the task: it thinks while
the model does, reads while a tool runs, waits with you for a yes and waves when a turn is done.
A click on it brings the window back. On macOS it stands on every desktop, over a window in full
screen too, such as that of the application, and is not listed in the menu Window. Three pets
come with the application, the settings show and choose one, and a pet of your own is a folder
put in the folder that they open. What the task is doing is written to a file by the plugin
`clavilux.pets`, which a pet program of your own can read too.

Files go with a message through the paperclip at the foot of the field, or when they are
dropped on it: ten at most, of up to 25 MB each. A MB is a million bytes on macOS, as the
Finder counts it, and 1,048,576 bytes elsewhere, as Windows counts it, both in that limit and
in the sizes that are shown. Each is shown with its name and size, and for a picture the field
notes that vision-capable models inspect it with the read tool. When the message is sent, the shell
copies the files into `.clavilux/attachments/` of the project, into a folder named for the
second it was sent at, and the message ends with a line for each file that says where it is. A
`.gitignore` there keeps them out of git, and in the mode `workspace-write` the tools of the
agent read them and write nothing there. A message may be files alone. A command takes none,
and they wait for the next message. Where the files cannot be copied, the message is not sent,
and it stays in the field with them. Each task keeps the files of its message as it keeps its
draft. Files are attached where the application runs the service itself, and not in a replay.

The page of a new task says what the task may do and names the skills that there are.
A click on a skill writes the command that hands it to the agent into the input field.

The line under the field says how far the task has come: its turns and steps, how many
tokens the model wrote a second on average, from when a request was made to when its
answer was in, and the tokens of all its requests with how many of those that were read came
from the cache. Pointed at, it gives the exact numbers, and a click opens the details.

A task can also be shown as its trace, with the switch in the middle of the bar of the window
or Ctrl+J (⌘J on macOS). Above, its steps stand side by side, one column each: whether input
came in for the step, how long its request to the model took, and how its calls went, in red
where one went wrong. A column leads to the step. Below, turn by turn, are what was said, each
answer of the model with what it took and read and wrote, and each call with its arguments,
its result and how long it ran, as the program measured it. A call that the end of its turn
cut short, or did not run, is shown cut short, and what was said while a step ran belongs to
the step after it, which reads it. Kinds of rows can be left out, what the model thought is
shown when it is asked for, and a switch shows only what went wrong. A search looks through
the rows, Enter goes to the next find, and a row opens to show all that it holds, to be
copied. Each task keeps the view that it was last shown in.

*Workflows*, beside the switch of the views, or Ctrl+Shift+J (⇧⌘J on macOS), shows the
workflows of the project: the scripts that the agent ran to hand the parts of a task to many
agents. The runs are listed by the task that ran them, each with its state, how many of its
agents are done and what it cost. A run that is chosen shows its script, its log, the
questions it asks and the tree of its agents. An agent that runs can be told something, which
it reads at its next step; one that waits can be given another prompt; and one can be skipped.
A run can be saved as a workflow, for the project or for all projects, and the saved
workflows, with those that come with Clavilux, are listed there to be run.

| Key | On macOS | What it does |
|---|---|---|
| Enter | Enter | Sends what is written. Shift+Enter (⇧Enter on macOS) starts a new line |
| `/` | `/` | Opens the list of commands. Up and Down choose, Enter or Tab takes one, Esc closes the list |
| Esc, twice | Esc, twice | Stops the turn that is under way |
| Ctrl+Enter | ⌘Enter | Says yes, for this once, to what the agent asks. Where it asks nothing, sends what is written, and while a turn runs has it read at once |
| Ctrl+N | ⌘N | Begins a new task |
| Ctrl+B | ⌘B | Shows or hides the list of tasks |
| Ctrl+Shift+B | ⇧⌘B | Shows or hides the conversation beside the studio, while the studio is open |
| Ctrl+K | ⌘K | Goes to the input field. On an empty field it opens the list of commands |
| Ctrl+J | ⌘J | Shows the task that is open as its conversation or as its trace |
| Ctrl+Shift+J | ⇧⌘J | Shows the workflows of the project, or the conversation again |
| Ctrl+, | ⌘, | Opens the settings |

On macOS ⌘ is held where the table says Ctrl, and the window writes its shortcuts with ⌘.
Control does the same there, except where the keyboard types, in a field of text, a text area
or a text that can be edited, unless it is read only: there ⌃N, ⌃B, ⌃K, ⌃J, ⌃⇧J, ⌃⇧B and ⌃
with the comma do nothing, and are left to the keys of macOS that edit text, with which ⌃B goes
back a character, ⌃N goes down a line and ⌃K deletes to the end of the paragraph. With ⌘ they
work there too. Elsewhere, as in a list to choose from, a slider, a check box, a radio button
or a field that is read only, Control does what ⌘ does, as Ctrl does on Windows.

While the window is in the background, the system tells of a question that waits and
of a turn that has ended. The settings switch that off. The first page offers the
projects that were opened before. If the service process ends, the page shows the last
lines that it wrote, which most often say why.

Before any project is open, the first page goes through the steps that come before the
work: a model service with its key, GitHub if the user likes, and the project. The
keyboard begins at the first step that is still to be done. Once all that is offered is
done or left for later, the steps fold into one line under the button that opens a
project, such as `DeepSeek · deepseek-flash · @octocat`, and a click on it opens them
again. They come back where a key was deleted meanwhile. The page asks again what is set
up whenever the window comes back to the front.

*Just chat*, under the button that opens a project and at the foot of the list of tasks,
begins a conversation that belongs to no project. The shell starts the service with the
profile `chat` in a folder of its own beside the home of the program, `~/Clavilux/chat`, and
its agent changes no file there, runs no command and reaches no GitHub.
The window calls it *Chat*, the list of tasks holds the conversations of the chat, and the foot
of the list leads into a project from there. It is not among the recent projects.

The interface speaks English, Chinese and Japanese and follows the language of the
system unless another is chosen in the settings. It has a dark theme and a light one,
and three sizes of type.

A package looks for a newer version of itself a few seconds after it starts and once a day
after that. It asks GitHub for the list of releases of Clavilux and sends nothing else.
Where a newer version is out, a button at the end of the bar of the window names it and
opens the page of its release, from which it is downloaded: the application does not
replace itself. The settings show the version that runs and what the last look found. They
look again when asked, skip a version, and stop the looking. An application that runs from
source does not look.

While a Feishu, WeCom or QQ assistant runs, closing the window puts the application in the
tray, where the assistant goes on answering and nothing in the page is heard. A click on the icon
of the tray opens the window again, and its menu opens it or quits, which stops the assistants as
the closing of the window did before. Only one application runs at a time: starting it again shows
the window of the one that runs. On Windows and on macOS, a package can start with the system, in
the tray (the menu bar of macOS), which the settings switch on under *Startup*; each assistant
starts with it where it ran when the application last quit. On Windows the entry is the program
with `--hidden`. On macOS the application itself is the login item (SMAppService on macOS 13 and
later) and learns from the system that it was opened at login; where macOS waits for the user to
allow the item, under General, Login Items in System Settings, the settings say so.

The first start begins with a short opening, a beam of light that the application draws. Any
key or a click leaves it, and the starts after that go without it unless the settings say that
it is to play every time.

## The editing studio

*Studio* in the side bar opens the editing studio of the project folder, on Windows and macOS. It is made
after DaVinci Resolve, with a Media, a Cut, an Edit, a Fusion, a Color, a Photo, a Fairlight and
a Deliver page, and its project,
`.clavilux/studio`, is the one that the agent's video tools edit too. The shell starts
`clavilux-engine` for the folder, which draws the source and timeline viewers in windows of its
own laid over the page (on macOS in layers of its own, which the shell lays over the page through
`build/view-host`, built by `node scripts/build-view-host.mjs`; the page tells the engine what the
pointer does over them); the page sends its edits to the engine, and never a path to write: an
export asks for its file in the save dialog of the system, through the shell. When the studio
opens a folder, the shell runs `clavilux video migrate` in the background, and the page tells
what came of it. On Linux the entry is grayed out and says that the studio runs only on Windows
and macOS; the shell starts no engine there.

The Color page grades each clip on a tree of nodes, with the palettes, Power Windows, tracker,
LUTs, Gallery and scopes of Resolve, and the Fairlight page mixes the audio tracks of the Edit page
with faders, buses, sends, effects and automation. The Fusion page builds the composition of a
clip as a graph of nodes, with its Inspector and Spline Editor, and shows the node chosen and its
controls on the viewer. On the Edit and Cut pages a multicam clip, made in the media pool from
clips laid against each other by timecode, In or Out points or sound, shows its angles as a grid
in the source viewer, and a click chooses one. The Photo page keeps albums of stills, rated,
flagged and labeled with the keys of Lightroom, and develops each photo in an inspector of its
own. The Deliver page puts renders of a timeline in a queue that the engine keeps beside the
project: Add to Render Queue asks for the folder in the dialog of the system, and the page names
no folder and no file. What the pages edit is undone in the one history of the engine.

The agent of a project edits the same project with its video tools where *Video tools* in the
settings, or its button in the head of the conversation beside the studio, lets it. The shell
then starts the service of a project with `CLAVILUX_VIDEO=1`, and never that of a chat. The
service starts again at once where nothing is under way; while a turn runs or the agent waits
for a yes, the choice waits for the next start, and the settings offer to start it again.

## The service of the model, and its key

The settings list the services that are set up and say where the key of each comes
from. A service is chosen and a key is given in a window of its own. That window shows
nothing that a model wrote, and it is the only part of the application that ever holds
a key. What is typed there goes to the shell, and the shell writes it to the standard
input of `clavilux setup --from-stdin`, which stores it: in the keyring of the system,
or in a file where no keyring takes it, and the window says which. The key is on no
command line, in no environment and in no message of the protocol. Its field is given
no value by the page, so the key is in no markup of the window either. The window that
shows the conversation is told only that something was stored. A service of the user's
own gets a name there, which the window holds to what the program takes for one.

Before anything is stored, the window can check a service: it hands the service, its
address and the key that is typed to `clavilux setup --check`, which asks the service for
its models and stores nothing. The window then offers those models for the field of the
model, and says so where the model that is written is none of them. A check that fails
says what to look at: the network and the proxy, the key, an account without money, the
address, or a busy service. A service on this computer, such as Ollama, is checked as soon
as it is chosen, and the window says how to start one that does not answer. The window
marks a model that looks like a key and a key with a blank inside it, and links to the
page of the service on which a key is made, naming the machine that it lies on. A key that
is stored can be deleted there, once the window has asked whether it should be.

The button at the foot of the field shows the model in use, and the settings show the same
button where the model is set. It opens the models of the service in use, which the shell
asks for with `clavilux setup --check` and the key that a session would send, so that no key
comes to the page this way either. A filter goes over them: the model that is written comes
first, then those that begin with it, then the others that hold it. A name that the service
does not list can be used as it is written, unless it looks like a key, so a model can be
chosen where the service lists none or cannot be asked. A list is asked for again once it is
five minutes old, and at once after a failure, which says what to look at as the window for
the key does. The model that is chosen is used from the next request on, and it is stored
for its service through `clavilux setup --from-stdin`, without a key, so that the next start
uses it too. While Clavilux is at work the list can be looked at, and nothing in it chosen.
Where another service was chosen in the window for the key and waits for the next start, a
model that is chosen is used and not stored, and the other service stays chosen.

Where more than one service is set up, the head of the list names them, the one in use
marked, and a click on one shows its models. A service is set up where its key is in its
variable or is stored, where it is one of the user's own, and, for one that asks for no key,
where a model was said for it. A model of another service is stored for that service through
`clavilux setup --from-stdin`, which chooses the service, and the service process is started
again at the task that is open, which goes on with the other service. This too is done at
rest only. The Feishu, WeCom and QQ assistants read the service when they start, so one is
stopped and started again to follow a switch.

Beside the model, a button shows how hard it thinks, and opens the levels that its service
offers, each with a line on what it does. A service of the style of DeepSeek takes all of
them: the default, which leaves it to the service, off, low, high, max, and ultra. Ultra asks
for the most thinking there is, and tells the agent to plan, to hand the parts of the work
that stand alone to subagents that work side by side, and to have one of them review the
result before it answers. A service of the style of Anthropic, which Claude is, takes all of
them but off, since not every model of Claude lets its thinking be turned off. Another
service is offered the default and ultra, and there ultra asks for the team and not for more
thinking. A level is used from the next request on, by
the subagents that are made from then on too, and it is kept for its service through
`clavilux setup --from-stdin` for the next start, except ultra, which holds for the run.
While Clavilux is at work the levels can be looked at, and none chosen.

This works where the application runs the service itself, and not in a replay. The
service looks for the key with every request, so a key is used as soon as it is stored,
and a turn that failed for want of it can be tried again with the button under it.
Another service, address or model is read when the service starts. Where nothing is under
way when the window for the key is closed, the service is started again at once, at the
task that is open. A turn is not cut off for it: the settings offer the new start for when
the turn has ended.

## GitHub

The first page and the settings sign in to GitHub with the device flow of the GitHub App of
Clavilux. The page shows the code large, copies it, and opens the page of GitHub on which
it is entered, with its full address written beside the button. A clock says how long the
code holds, and a code that has run out offers a new one. The sign-in can be stopped at any
time. Each kind of failure says what to look at: the network and the proxy, a code that ran
out, a sign-in that was turned down on GitHub, a pause that GitHub asks for, or a build of
Clavilux that has no app to sign in with.

Once somebody is signed in, the settings show the picture, the name and the login, and the
repositories that Clavilux may reach in that name. Repositories are chosen on GitHub: a
user who has chosen none is led there, and the list is asked for again when the window
comes back to the front. A sign-out is asked first, and then says where on GitHub the right
that was given to the app is taken back.

The shell runs `clavilux login github --json` for a sign-in, `clavilux login --status
--json` to say who is signed in and `clavilux logout github --json` for a sign-out. No
token comes to the page: the program keeps the tokens, and tells the page only who signed
in and with which picture, as an address of data that the content security policy allows.
In the conversation a call on GitHub says what it does there, such as `Push fix-parser`, and
a question asks with a sentence of its own whether Clavilux may push, open a pull request or
comment, above the whole of what it would send.

## The assistant in Feishu

The settings have a part for the assistant that answers its owner in Feishu or Lark. The app
of Feishu and its App Secret are given in a window of their own, which lists what to do in the
developer console step by step, with the permissions to add, and opens the console. Feishu is
asked for a token of the app and for the address of a connection before it is stored. Where
the app is one of the other platform, the window says so, and a button chooses that platform;
the App Secret that was typed stays for the next try. Once the app is stored, the window says
whether the keyring of the system took the App Secret and lists the steps that are left.

The settings start and stop the assistant, and show how it is doing: connecting, connected, or
waiting for the code of pairing, which they show large with a way to copy it. They show what
went wrong last, and the last line that an assistant wrote before it ended badly. An assistant
that runs elsewhere, such as in a terminal, is said to run there and is left alone. Deleting
the app is asked first. The assistant runs while the application runs, in the tray where its
window was closed, and starts again with the application where it ran when the application
quit. A switch lets the assistant change the files in its folder, which the program changes only
while no assistant runs, so an assistant that runs is stopped first and started again after; a
button opens that folder.

The shell runs `clavilux feishu --json` for the assistant, `clavilux feishu --status
--json` to say how it is doing and where its folder is, `clavilux feishu --from-stdin` to
store the app or whether its files may change, and `clavilux feishu --forget --json` to delete
it. Where the page speaks Chinese or English, the
assistant is given `--language` for it, and keeps it when it starts again with the
application. The assistant tells the page how it is doing in lines of JSON, and what it writes
for errors goes into `clavilux-feishu.log` in the folder of the logs.

## The assistant in WeCom

The assistant in WeCom has a part of the settings of its own, below the one in Feishu, and does
there what that one does: it is started and stopped, shows the code of pairing and how it is
doing, and is let change the files of its folder, `~/Clavilux/wecom`. The Bot ID and the
Secret of the smart bot are given in a window of their own, which lists the steps in the admin
console of WeCom and opens it. WeCom is asked whether it takes the bot before it is stored.

The shell runs `clavilux wecom` with the same options as `clavilux feishu`, and the two
assistants run side by side, each in a process of its own with a log of its own,
`clavilux-wecom.log`. While any assistant runs, closing the window keeps the application in the tray,
and quitting stops both.

## The assistant in QQ

The assistant in QQ has its part of the settings below the one in WeCom, with the AppID and the
AppSecret of its bot. Under it are the groups that the bot was asked in. Each can be given a
name, which its folder takes, and its memory, what the people of the group asked the assistant to
remember, is shown with how many of its 4000 characters it holds, and forgotten after a question.
The shell asks `clavilux qq --groups` for the list, and `--name-group`, `--memory` and
`--forget-memory` for the rest.

## On Windows and on macOS

The page draws the bar of the window, and leaves room for the buttons of the system. On
Windows they lie over its right end, in the colors of the theme. On macOS they stand at its
left end, in the middle of its height, and the bar gives their room back in full screen.

On Windows the window has no menu, which would take the top of the viewers of the studio, and
the keys of the menu that it has no more work without it: Ctrl with plus or =, minus and 0
zooms the page, F11 puts the window in full screen and, from source, Ctrl+R loads the page
again and Ctrl+Shift+I or F12 shows the tools of the page. The studio keeps Ctrl with plus and
minus, F11 and F12 for itself where it uses them, as DaVinci Resolve does.

On the keyboard of a Mac the function keys of the studio, such as F2, F4 and F9 to F12, are
pressed with Fn, unless they are made standard function keys under Keyboard, Keyboard Shortcuts, Function Keys in System
Settings. macOS takes F11 for Show Desktop, so F11, which replaces a clip in the studio,
reaches Clavilux only once Show Desktop is turned off under Keyboard, Keyboard Shortcuts,
Mission Control there.

A sheet of macOS, such as the dialog for a folder or the window for the key, comes down from
under the bar and has no bar of its own: a dialog for files or folders says in its message
what Windows shows as its title. The menu of the application there has what copies and
pastes, closes the window and leaves the application, and a menu View that zooms the page with
⌘ and plus or =, minus and 0, as Ctrl does on Windows, puts the window in full screen with ⌃⌘F
and, from source, shows the tools of the page with ⌥⌘I. Nothing in it loads the page again.
The menu speaks the language of the interface, as the tray does, and changes with it at once.
Each item has the words that macOS has for it, but the one that shows the tools of the page is
put together from words of macOS, and the name of the application is set apart by a space, as
in the tray. The items that macOS adds by itself, such as Start Dictation in Edit and the
services that Services lists, speak the language of the system.

An application that is opened from the Finder is given a short `PATH`, without Homebrew or
`/usr/local/bin`, and no proxy. So a package asks the login shell of the user once, as a
terminal starts it, for its `PATH` and for `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and
`NO_PROXY`, in either case. The service and the commands of the agent then find what the
user has installed and reach what the user reaches through the proxy. A proxy that the
application was given goes first. A shell that says nothing within five seconds leaves the
`PATH` as it is, with those two places added.

## The service

A package starts the Python that it brings, in `resources/python`
(`Clavilux.app/Contents/Resources/python` on macOS): `python -I -B -m clavilux serve`. `-I`
reads no `PYTHON` variable and no site of the user, and puts no folder of the project before
the packages of the package. `-B` writes nothing into the package, whose modules are all
compiled ahead. The environment of the service is that of the application, and the commands
of the agent inherit it. A package never replays a recorded session: where its Python is
missing, it says so.

From source, without further settings, the shell replays a recorded session. Two
environment variables of the shell that starts Electron choose another service process, in
a package as well.

| Variable | Value |
|---|---|
| `CLAVILUX_SERVICE_EXECUTABLE` | The absolute path of the program to start, for example the `python` of an environment that has Clavilux installed |
| `CLAVILUX_SERVICE_ARGS` | Its arguments as a JSON array of strings. Without it they are `["-m", "clavilux", "serve"]` |

```powershell
$env:CLAVILUX_SERVICE_EXECUTABLE = 'C:\path\to\python.exe'
npm run desktop
```

On macOS:

```console
CLAVILUX_SERVICE_EXECUTABLE=/path/to/.venv/bin/python npm run desktop
```

The service process runs in the folder that the user chose and inherits the environment
of the shell, the key of the model service included. The key is in no message of the
protocol, and the interface cannot read it. What the service process logs goes to
`clavilux-service.log` in the log directory of the application.

## What the shell allows

- The window runs with context isolation and a sandbox, and without Node integration.
  Every call from the interface is checked to come from the page of the application.
- A service process can start in a folder selected in the system picker or kept in
  the recent list, a Git worktree of a selected project, the private chat folder
  (`~/Clavilux/chat`), or a task folder registered by `clavilux schedules`.
  The shell chooses the program and arguments.
- The window for the key has a bridge of its own, with six calls: read what is set up,
  store, check a service, delete a key, open the page on which a key is made, and close.
  The main window cannot make them. A key is deleted only for a service that the window
  was told of, and a page is opened only where a service links to it over https.
- The page knows a file that goes with a message by an id, its name and its size, and never
  by where it is. The shell takes the paths from the file dialog of the system and from
  files that were dropped on the window, and holds 200 at most. It checks each file again
  before it copies any, and copies them only into `.clavilux/attachments/` of the project
  that the service works in, never over a file that is there.
- The window for the app of Feishu has a bridge of its own, with four calls: read what is set
  up, store, open the developer console of one of the two platforms, and close. The App
  Secret goes from it to the standard input of the program and nowhere else, and the main
  window is told only whether an app was stored.
- The shell runs one assistant in Feishu at most. It stops it by closing its input, and ends
  it and what it started where it has not ended six seconds later. The assistant is stopped
  while an app is stored and started again after, and stopped before an app is deleted.
- One sign-in to GitHub runs at a time. One that is begun takes the place of one that runs,
  whose page no longer waits for it. The page hears only the documents of JSON that the
  program writes, each line at most 2 MB, and that it has ended. A sign-in is stopped by
  closing its input, and ended with what it started where it has not ended three seconds
  later; it is stopped when the page is gone and when the window is closed.
- The shell can fetch requested AI models over HTTPS from the GitHub mirror and
  Hugging Face. It checks each file against the registry's SHA-256 before installation
  in the AI folder.
- A package asks GitHub for Clavilux releases. It caches the list for an hour unless the user asks
  again, and tells the page only the newer version and the page of its release, whose
  address the shell writes itself.
- The page loads only files of the application. Its content security policy allows no
  connection to the network, no frame and no script from elsewhere. Navigation and new
  windows are blocked. A link is opened in the browser of the system, after its full
  address was shown.
- When the window is closed, the interface is given a moment to send `shutdown`. The
  shell then closes the standard input of the service process, waits for it to end, and
  ends it and what it started if it has not ended after a few seconds.

## Packages

```console
npm run package
npm run package:try
```

`npm run package` builds the interface, puts the Python of the package together and makes
the application around them, with the icon of the system, and a zip of it in `release/`. It
runs on Windows on x64 and on macOS on Apple silicon, and makes the package of the system
that it runs on. The Python is a CPython of python-build-standalone at a fixed version,
fetched by uv. Clavilux is built from the checkout, and what it needs is installed at the
versions and with the hashes of `uv.lock`. What a service never uses is taken out, and every
module is compiled ahead. On macOS the host of the studio's view is built for the package, and
the application is signed without a certificate, which Apple silicon needs, and zipped with its
links as they are.

`npm run package:try` tries the package as someone who downloads it has it: the pages and the
artwork are in it, and its Python runs a task with a scripted model, greets and leaves as the
window has it do, and writes nothing into the package. On macOS the seal of the application holds,
and the host of the view is signed, built for the processor, and loads.

The package brings the engine of the studio too, built before for release (`cargo build
--release --locked -p clavilux-server --bin clavilux-engine` in `engine/`), with the LGPL
shared build of FFmpeg 9.0 that it is built with, named by `--ffmpeg=` or `FFMPEG_DIR`: on
Windows the unpacked zip of Clavilux's own build (`.github/scripts/ffmpeg-lgpl-windows.sh`,
an asset of the release `ffmpeg-build-1`), on macOS the one that
`.github/scripts/ffmpeg-lgpl-macos.sh --prefix <dir>` builds from the source of its release, against which the engine is built with
`MACOSX_DEPLOYMENT_TARGET=12.0`. Before compiling, point `OCIO_DIR` to static OpenColorIO
(built with `engine/crates/ocio/ci/build-ocio.ps1` or its `.sh` counterpart) and `LIBRAW_DIR`
to the LibRaw 0.22.3 sources from `.github/scripts/libraw.sh`. Packaging also requires
`--lensfun=<checkout>` and `--ort=<dir>` or the corresponding `CLAVILUX_LENSFUN_DB`
and `CLAVILUX_ORT` variables. Use `--lensfun=none --ort=none` for a local build without them.
`node scripts/try-engine.mjs` then tries that engine with nothing but the system on PATH.

The workflow `desktop.yml` does both on GitHub, for both systems. A tag such as
`desktop-v0.1.0`, the version of `package.json`, publishes the two zips as a release.

## Checks

Before a release, run the following from `desktop`. Run the timing checks on
an idle machine, with other test suites and builds stopped.

```console
npx vitest run --project unit
npx vitest run --project perf --maxWorkers=1
npm run build
npm run test:layout
```

`npm test` runs both Vitest projects. The performance project includes the
large timeline and media bin. The layout check opens the built app in Electron.

The unit tests cover the state that is computed from events, the grouping
into turns, the words for every way a call or a turn can end, the matching of requests
and answers, the shell, and the replay process. Four of the files mount the page in a
DOM without a browser, part by part and as a whole, and read what stands there and what
a click or a key calls: the conversation, the question of the agent, the field, the
status line, the list of tasks, the page of a new task, the settings and the panel
beside the conversation. The whole page is mounted with a workspace that the test
holds, so what one part does to another is tried without a service process. None of the
tests asks a model for anything, and none sees how the page is laid out or what it looks
like.

## Studio keyboard shortcuts

Open the keyboard icon beside Project Settings for a localized list. Use Command for Ctrl on macOS.
The focused panel handles its own keys. Text fields keep text editing shortcuts.

| Page | Keys | Action |
| --- | --- | --- |
| Playback | Space, J / K / L | Play or pause, reverse / pause / forward |
| Playback | Left / Right, Home / End | Step one frame, jump to start / end |
| Timeline | I / O / Alt+X | In / out / clear marks |
| Timeline | A / T / B, N, D | Select / trim / blade, toggle snapping, enable or disable clips |
| Timeline | Ctrl+X / C / V, Ctrl+Z / Ctrl+Shift+Z | Cut / copy / paste, undo / redo |
| Timeline | Backspace / Delete | Leave a gap / ripple delete |
| Timeline | Up / Down, Ctrl+arrow | Previous / next edit point, select adjacent clip |
| Timeline | Ctrl+B, Ctrl+T / Shift+T | Split at playhead, add video / audio transition |
| Timeline | R / Ctrl+R | Change speed / show retime controls |
| Timeline | Alt+Shift+1–9 / Alt+Shift+F1–F9 | Lock video / audio tracks. 9 selects all. |
| Edit and Cut | F9 / F10 / F11 / F12 / Shift+F12 | Insert / overwrite / replace / place on top / append |
| Color | Shift+H / Alt+Shift+H | Highlight / black and white |
| Photo | B / E / J / Shift+J, [ / ] | Brush / eraser / spot healing / healing, brush size |
