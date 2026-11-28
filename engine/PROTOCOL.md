# The engine protocol (version 2)

## FX readers and noise learning

`audio.fx_meters {timeline}` is read-only. It returns `{timeline,playing,generation,
sequence,sample_rate,readings}` from the most recent **active, processed** playback
graph. Each entry is `{owner:{track|bus|clip:id},insert:id|null,slot:index|null,reading}`.
Strip insert IDs are stable within their owner; clip inserts also carry their slot.
No processed graph, stop, or a different timeline yields `playing:false`, null graph/rate,
and `readings:[]`. Replacing a graph retires its readers; pending graphs are not read.
`sequence` counts processed blocks in that generation. Clients may poll while visible
(the desktop shares a 10 Hz poll); this never changes project revision/history.

Typed readings: `dynamics` has `input_db,output_db,expander_db,compressor_db,limiter_db`;
`ducker` has `input_db,source_db,reduction_db`; `limiter` has
`input_db,reduction_db,output_db`; `de_esser` has `reduction_db,output_db`.
Levels are block peak dBFS (Ducker source is end-of-block RMS), reductions are dB;
silence is -200. These are the actual node readers, not strip pre/post meters.
`stereo_width` has `scope` (64 evenly spaced L/R sample pairs from the block output,
linear amplitude) and `input_db,output_db` (peak over the actual L/R sides).
Mono Width has no reader. `noise_reduction` has `input_spectrum_db,
noise_spectrum_db` (128 bands each), plus block input/output peak levels. The bands
divide the 1025 bins of the actual 2048-point FFT uniformly from DC to Nyquist;
power is averaged across bins and channels, divided by analysis-window power 1024,
then converted by 10 log10 (floor -200). Noise is the current DSP estimate, or the
learned profile actually used in Manual mode. Voice mode has no spectral reader.
Readers use fixed seqlock storage allocated at node construction; block processing
does no locking or allocation for telemetry.

`audio.soft_clip_curve {timeline,target:{track|bus|clip:id},slot,inputs:[...]}` returns
`{revision,inputs,outputs}` using the existing DSP `soft_clip::curve`, with Threshold
input gain and Output gain. Bypass returns inputs unchanged. There must be 1–512
finite inputs in [-2,2]. This is a model-static curve, not a live waveform.

`audio.noise_learn {timeline,target:{track|bus|clip:id},slot,range:{from,to},revision}`
starts a job, returning `{job}`. Range is in timeline frames, end exclusive, within
the timeline (and within the clip for clip targets), at least 2048 samples and at
most 30 seconds. The storage bound is explicit for multichannel offline PCM.
If the target or slot has no Noise Reduction insert, the request returns `-32602`
with `reason: "missing_insert"` before starting a job. A sum cannot own an insert.
The shared `audio.analysis` channel reports running/progress, cancelled, failed, or
done `{job,state:"done",method:"audio.noise_learn",target,slot,profile,result}`.
`audio.cancel {job}` cancels it. The profile contains 1025 linear-power bins.

Learn renders a cloned **prefix** graph: the requested NR and all later inserts are
removed; strip EQ/Dynamics stages after FX and their lanes are removed, while earlier
stages remain. Clip analysis isolates the clip, keeps its preceding EQ/FX, removes
later Volume/pan/fades and neutralizes its track processors. It never learns its own
denoised output or a post-fader signal. The original graph/project is untouched until
the result is ready. On completion one revision-bound transaction writes profile and
Manual mode while preserving insert identity. `result` is `{applied:...}` or
`{applied:null,refused:...}` if the project changed meanwhile. Required revision is
checked before starting and again on apply; a refused result never writes stale data.
One undo restores the previous settings. Offline graphs do not publish live meters.

## Audio user presets

`audio_presets.list {}` returns `{presets:[{id,name,payload}]}`. `audio_presets.save
{name,payload}`, `audio_presets.update {preset,payload}`, and `audio_presets.delete
{preset}` save, update, or delete this user's audio parameters. Save/update return the
preset; delete returns `{deleted:id}`. Mutations publish `audio_presets.changed {}`.
They do not change a project revision or its undo history. Recall uses the existing
project transaction API, preserving an insert's ID when changing its parameters.

Payload is `{kind:"eq"|"clip_eq"|"dynamics"|"effect",settings:...}`: respectively
the model's six-band EQ, four-band clip EQ, Dynamics, or tagged Effect. Model validation
applies; update keeps the same processor kind (including the Effect subtype). Sidechain
source references are excluded and its On/Listen are reset, so saved parameters never
refer to another project's track or bus. Other parameters, including a learned noise
profile, are kept. Names are trimmed, unique, and 1–100 characters without controls.
The independent library is `%COLUMBINA_AUDIO_PRESETS%`, else
`%COLUMBINA_HOME%/audio_presets` (the usual user-home fallback applies). It uses the
same atomic file-replacement and inter-engine directory-lock pattern as Window Presets.
Library filesystem, index-format and lock failures return `-32002` with
`reason: "audio_presets"`, `path` and `message`. A missing preset id instead returns
`-32602` with `reason: "missing"`.


`columbina-engine` is the only program that writes a project. The desktop app and the agent
connect to the same running engine, send it changes, and are told of every change in one order.
This is what a client is written against.

## Starting and finding an engine

```
columbina-engine --project <DIR> [--headless] [--idle-seconds <N>] [--no-proxies] [--test-hooks]
```

- `--no-proxies` starts an engine that makes no proxies (`media.make_proxy` is then `-32601`).
  `--test-hooks` opens the test hook of the transport (`transport.frame_digest`, below); it is
  for tests only. The engine takes a few more options for its own tests (`--proxy-ffmpeg
  <absolute file>`, which comes before `COLUMBINA_PROXY_FFMPEG`, `--mute`, `--sound`,
  `--queue-capacity`, `--queue-bytes`, `--read-gate`, `--fail-card-at`, `--proxy-readrate`,
  `--proxy-encoder`, `--proxy-watchdog`, `--proxy-unasked`, which makes proxies with no
  desktop to say that the user is there); clients do not use them. `--sound` takes `device`,
  `null`, `stall`, `fail-after=<ms>` or `capture=<path>`: `capture` plays as `null` does (runs of
  10 ms by the clock of the system, heard 20 ms later) and writes every frame of the timeline
  monitor's sound that it counts as played, in order, as 32-bit floats, little-endian, two
  channels interleaved at 48 kHz: the first session of sound (from a play, a seek, a change of
  speed) into `<path>`, the second into `<path>.2`, the third into `<path>.3`, and so on, so that
  frame `n` of a file is the sample `from + n` of the timeline that its session started at (the
  source monitor then plays on `null`). Frames that the capture could not keep up with are left
  out and counted (`audio_capture_dropped`, below).

- The engine reads media with libav (FFmpeg's libraries, an LGPL shared build), which it finds
  beside itself or on `PATH`: on Windows `avcodec-63.dll`, `avformat-63.dll`, `avutil-61.dll`,
  `swscale-10.dll` (and `swresample-7.dll`, which they may use). Without them it cannot start
  (on Windows it ends at once with `0xc0000135`).
- To make proxies (below), an engine that is not `--headless` runs the `ffmpeg` of the same LGPL
  build, the first of: the file that `COLUMBINA_PROXY_FFMPEG` names, if it is an **absolute**
  path (one that is not is not taken, and is logged); `ffmpeg.exe` (`ffmpeg` elsewhere) **beside
  the engine**; and, in a debug build only, the `bin` of the `FFMPEG_DIR` it was built with. It
  never runs an `ffmpeg` found on `PATH`, which may be of the GPL. Without one, the engine works
  all the same, and each proxy that it would make fails. The `ffmpeg` found is logged
  (`proxy_ffmpeg`).
- The directory is made if it is not there. The engine takes the lock of the project, opens
  `project.json` (a new, empty project if there is none), and listens.
- Its first line on **stdout** is one JSON object, written once it listens:
  `{"listening": "<address>", "pid": 1234, "protocol": 2}`. Nothing else is ever written to
  stdout.
- **stderr** carries logs, one JSON object a line (`{"event": "kicked", ...}`), written by a
  thread of their own: the engine never waits for stderr. Its owner may read it, leave it
  unread, or close it; lines that cannot be written are dropped and counted
  (`{"event": "log_dropped", "lines": n}`).
- **Address.** A client never makes the address itself: it takes it from the first line on
  stdout or from `engine.lock` (below), and opens it as it is given: Node
  `net.connect(address)`, Python `asyncio.open_unix_connection(address)` or, on Windows, the
  proactor loop's `create_pipe_connection` (wrap it in a timeout: it retries a busy pipe for
  ever). For the record, the address is made from `<hash>`, the first 16 lowercase hex digits of
  the SHA-256 of the project directory as a full path (as `std::fs::canonicalize` gives it; on
  Windows `\\?\C:\…` is written `C:\…` and `\\?\UNC\server\…` is written `\\server\…`):
  - Windows: the named pipe `\\.\pipe\columbina-engine-<hash>`.
  - Unix: the socket `<hash>.sock` in `$XDG_RUNTIME_DIR/columbina/`, or, without
    `XDG_RUNTIME_DIR`, in `${TMPDIR:-/tmp}/columbina-<uid>/`. The directory is made with mode
    0700, and the engine refuses to start (exit code 2) if it is not a directory of this user
    that only this user can open. The socket is never in the project directory, whose path may
    be too long for a socket or be on a file system without sockets.
- **Ending.** A `--headless` engine ignores stdin and ends once no connection has been open for
  `--idle-seconds` (30 unless given), counted from its start and from each time the last
  connection closes; a connection made in that time keeps it. An engine that is not headless
  belongs to whoever started it (the desktop) and ends when its **stdin is closed** (the owner
  closes it, or dies); it does not end for lack of connections. So an engine that is not
  headless and is started with stdin closed or empty (`NUL`, `/dev/null`) ends at once: agents
  and command-line tools use `--headless`. Every engine also ends on Ctrl+C, on Ctrl+Break and
  when its console is closed, the user logs off or the system shuts down (Windows), and on
  SIGTERM and SIGHUP (Unix). As it ends, the engine stops listening, closes every connection,
  saves the project, and removes `engine.lock`.
- **Exit codes.**

  | code | meaning | stderr |
  |---|---|---|
  | 0 | ended as asked (idle, stdin closed, a signal, `engine.yield`) | |
  | 1 | stopped by an error after it listened (taking connections failed 20 times in a row, or the last save failed) | `{"event": ...}` lines |
  | 2 | could not start: bad arguments, a `project.json` that cannot be read, no directory for the socket, or the address held by another program for more than about 2 s | `{"error": "..."}` |
  | 3 | the project is open in another engine: connect to it instead | `{"held": {"pid": 1234, "address": "..."}}`, or `{"contended": true}` when that engine has not yet said where it listens (try again shortly) |

- **`engine.lock`** in the project directory is `{"pid": ..., "address": "...", "started":
  "<RFC 3339>"}`, written by the engine that holds the lock. Clients only ever read it. It may
  name an engine that has just died (the lock of the system was let go, but the file stays until
  the next engine writes over it): **a client that cannot connect to the address it names reads
  `engine.lock` again after 50–100 ms and tries what it says then, or starts an engine of its
  own.** The engine writes `engine.lock` before it listens, so a fresh one can fail to connect
  for a moment too.

## Framing

- One JSON-RPC 2.0 message per line, UTF-8, ending in `\n` (`\r\n` is read too). Empty lines are
  ignored.
- A request line may be at most **16 MiB** (without its newline). A longer one is answered with
  `-32600` `"request line exceeds 16 MiB"` (id `null`), skipped up to its newline, and the
  connection goes on. Lines from the engine have no limit (`project.get` of a large project).
- A request carries `"jsonrpc": "2.0"`, a `method`, an `id`, and, where the method takes them,
  `params`. The **id** is a string or a whole number, at most 256 bytes as written (quotes
  included); any other id (`null`, a fraction, an object, a longer one) is refused with
  `-32600` and id `null`. **Params** are an object; a method that takes none takes them left
  out, `null` or `{}`.
- A message without an `id` is a notification; the engine defines none from clients and ignores
  a well-formed one. One that is not well formed (`jsonrpc` not `"2.0"`, no `method`) is
  answered with `-32600` and id `null`, as a request would be. Batches (arrays) are refused (`-32600`).
- Requests on one connection are answered in the order they were sent; a client may send many
  before reading the answers.

## Order of messages

Each connection has one outgoing queue. Every change to the project makes a new **revision**
(0 when the engine opened the project, then +1 per transaction, undo and redo). A change and
everything sent about it happen under one lock:

1. the change is applied;
2. `project.changed` is queued on **every connection that said hello**, the one that asked
   included;
3. the answer is queued on the one that asked.

So every client sees every change in revision order, with no gaps, and a client sees its own
change as a notification **before** the answer to its request. `hello` and `project.get` are
answered in the same order: a client sees exactly the changes with a revision above the one in
those answers.

The one exception is a **gesture** (a control dragged, see Gestures): its transactions are told
at most 10 times a second, several in one `project.changed` whose `base` names the revision
that it applies to, so that the answer to one of them may come before it is told. What a
gesture held is told before anything else of the project (another change, an undo, the end of
the gesture, the answer to `hello` or `project.get`), so every client still sees every change,
in order, with no gaps.

**A client that does not read** fills its queue (4096 messages, or 128 MiB, whichever comes
first; a single message is always queued if the queue is empty). The engine then closes its
connection rather than drop a single message, and logs `{"event": "kicked", ...}`. A client
whose connection was closed reconnects, says hello and calls `project.get`.

## Methods

Before `hello`, every other request is refused with `-32600`.

| method | params | result |
|---|---|---|
| `hello` | `{"client": "desktop" \| "agent" \| "cli", "protocol": 2}` | `{"engine": "0.1.0", "protocol": 2, "revision": n, "project": "<dir>", "pid": 1234, "headless": false}` |
| `engine.yield` | none | `{}` (desktop only, to a `--headless` engine; see below) |
| `project.get` | none | `{"revision": n, "next_id": k, "project": {...}}` |
| `timeline.duration` | `{"timeline": "t1"}` | `{"frames": n}` |
| `project.summary` | none | `{"revision": n, "counts": {"timelines", "tracks": {"video", "audio", "subtitle"}, "clips", "cues", "media", "bins", "markers", "groups"}, "timelines": [{"id", "name", "rate", "width", "height", "frames", "start_timecode"?, "markers", "multicam"?: {"bin", "angles": [names]}, "tracks": [{"id", "kind", "name", "clips" \| "cues", "from"?, "to"?, "enabled"?: false, "locked"?: true}, ...]}, ...], "bins": [{"id", "name", "parent", "media", "bins"}, ...], "media_outside_bins": n}` (see below) |
| `timeline.clips` | `{"timeline": "t1", "track"?: "V1", "range"?: {"from": 0, "to": 250}, "search"?: "text", "offset"?: 0, "limit"?: 200}` | `{"revision": n, "total": k, "clips": [clip_or_cue, ...]}`: a page of the clips and the cues of one timeline, each as the project writes it, with its `"track"` (see below) |
| `timeline.sync_bin` | `{"timeline": "t1", "at": 120, "limit"?: 100}` | `{"revision": n, "reference": {"track", "clip", "media", "timecode": {"frame", "nominal"}} \| null, "why"?: "nothing_at" \| "no_timecode", "of"?, "total": k, "media": [{"media", "name", "frame", "at": {"ticks", "scale"}, "camera"?, "angle"?, "current"?: true}, ...]}`: what the Sync Bin shows at frame `at` (see below) |
| `media.list` | none, or `{"bin"?: "b1" \| "root", "search"?: "text", "offset"?: 0, "limit"?: 200}` | `{"revision": n, "total": k, "media": [media, ...]}`: a page of the media of the project, each as the project writes it (see below) |
| `timeline.export` | `{"timeline": "t1", "format": "otio" \| "edl" \| "fcpxml" \| "marker_edl" \| "marker_csv" \| "cdl" \| "ccc", "track"?: "V1", "cdl"?: "comments" \| "reference", "path"?: "<file>", "replace"?: false, "luts"?: {"folder": "<folder>"}, "flatten"?: false}` | `{"text": "...", "notes": [note, ...], "beyond": [note, ...]}`, or with `path` `{"path": "<file>", "notes": [...], "beyond": [...]}`; with `luts`, also `"luts": [{"track", "clip", "path"}, ...]`; nothing of the project changes (see Exchanging a timeline with other editors) |
| `multicam.create` | `{"media": ["m1", "m2"], "sync": "timecode" \| "in" \| "out" \| "sound", "name"?: "Multicam 1", "bin"?: "b1", "angle_names"?: "sequential" \| "angle" \| "camera" \| "name", "same_camera"?: {"reel", "camera", "folder"}, "revision"?: n}` | as `transaction.apply`, and `"timeline": "t3", "unsynced": [{"media", "reason"}, ...], "alignments": [{"media", "offset": {"ticks", "scale"}, "confidence"}, ...]`: a multicam clip of the media, each an angle of its own in the order given, laid on one clock by their timecode (or the time reference of sound alone), their marks in or out; one step to undo (see Making a multicam clip). By `sound`, `{"job": "sync-1"}` at once, then `sync.analysis`, whose `done` holds the same (see Sync by sound as a job) |
| `multicam.viewer` | `{"on": true, "side"?: 2, "page"?: 0, "large"?: false}` | `{"monitor": "timeline", "multicam": {...} \| null}`: the Multicam Viewer, the angles of the multicam clip under the playhead of the timeline monitor as a grid of `side` × `side` cells in the view of the source monitor, the page `page` of them; `{"on": false}` gives the view back to the source monitor. `side` is 1, 2 or 3, or 4 where `large` is true (`-32602` `reason: side`); a headless engine answers `-32601`. The answer is `multicam` of the state of the timeline monitor (see The Multicam Viewer) |
| `timeline.auto_align` | `{"timeline": "t1", "clips": ["c1", "c2", ...], "by": "timecode" \| "waveform", "revision"?: n}` | as `transaction.apply`, and `"reference": "c1", "aligned": [{"clip", "delta", "confidence"}, ...], "unsynced": [{"clip", "reason"}, ...]`: Auto Align Clips, the clips moved onto the one of the first track; one step to undo. By `waveform`, `{"job": "sync-2"}` at once, then `sync.analysis` (see Sync by sound as a job) |
| `media.auto_sync_audio` | `{"media": ["m1", "m2", ...], "by": "timecode" \| "waveform", "audio"?: "append" \| "replace", "bin"?: "b1", "revision"?: n}` | as `transaction.apply`, and `"synced": [{"media", "audio", "timeline", "offset": {"ticks", "scale"}, "confidence"}, ...], "unsynced": [{"media", "reason"}, ...]`: Auto Sync Audio, a synced clip of each picture and the recording that it was synced with; one step to undo. By `waveform`, `{"job": "sync-3"}` at once, then `sync.analysis` (see Sync by sound as a job) |
| `sync.cancel` | `{"job": "sync-1"}` | `{}`; the job ends `cancelled`, and nothing is made |
| `timeline.import` | `{"path": "<file>", "format"?: "otio" \| "otioz" \| "edl" \| "fcpxml", "rate"?: {"num": 25, "den": 1}, "start"?: 90000, "name"?: "Reel 2", "revision"?: n, "cdl"?: "apply", "dry"?: false}` | as `transaction.apply`, and `"timeline": "t3", "notes": [note, ...], "beside": {"offline": [...], "left_out": [...]}, "cdls": [{"clip", "cdl", "applied"}, ...], "cdl_references": [{"clip", "id"}, ...]`; one step to undo (see Exchanging a timeline with other editors) |
| `transaction.apply` | `{"ops": [op_or_edit, ...], "revision": n, "gesture": {"id": "g1", "end": false}}` (`revision`, `gesture` and `end` optional) | `{"revision": n, "done": [op, ...], "next_id": k, "names": {"$a": "c7", ...}, "clamped": [i, ...]}` |
| `history.undo` | none | `{"revision": n, "done": [op, ...], "next_id": k}`, or `{"revision": n, "done": null}` if there is nothing to undo |
| `history.redo` | none | as `history.undo` |
| `media.import` | `{"paths": ["<file>", ...], "bin": "<bin id>", "rate"?: {"num": 24, "den": 1}, "stills"?: true}` (`bin` optional) | `{"revision": n, "added": ["m3", ...], "next_id": k}`, and `"gaps": [{"media": "m3", "name": "A001_[000001-000240].dng", "missing": 4, "ranges": [[5, 7], [20, 20]]}, ...]` where a sequence of `CinemaDNG` taken in has frames missing (see Camera raw) |
| `media.inspect` | `{"paths": ["<file>", ...], "rate"?: {"num": 24, "den": 1}, "stills"?: true}` | `{"media": [media, ...]}` (empty ids; no project change) |
| `media.refresh` | `{"ids": ["m1", ...]}` | `{"revision": n, "refreshed": [{"id": "m1", "changed": {"rotation": 90, "timecode": {"frame": 90000, "drop_frame": false}, "reel": "A001", ...}}], "failed": [{"id": "m2", "reason": "not_found", "message": "..."}]}` |
| `media.metadata` | `{"id": "m9"}` | `{"id": "m9", "exif": true, "orientation": 6, "taken": {"date": "2026-11-18T21:30:05.25", "offset": 480, "utc": 1795008605}, "make": "...", "model": "...", "lens": "...", "iso": 400, "exposure": [1, 250], "aperture": 2.8, "focal_length": 35.0, "gps": {"latitude": 31.24, "longitude": 121.47, "altitude": -12.5}}` |
| `media.make_proxy` | `{"media": "m1"}` | `{}` (see Proxies) |
| `media.thumbnail` | `{"media": "m1", "frame": 50, "height": 90}` (`frame` optional) | `{"width": 160, "height": 90, "png": "<base64>"}` |
| `media.waveform` | `{"media": "m1", "stream"?: 1}`, or `{"media":"m1","mix":[{"stream":1,"channel":0},{"stream":1,"channel":1}]}`, or `{"media":"m1","remix":2}`; each with `"from"?: 0, "to"?: 6000` (bins, both or neither) | `{"rate": 100, "channels": 2, "peaks": "<base64>"}`, with `"from"` and `"to"` where they were asked, or `{"pending": true}`; `mix` returns 1 channel |
| `view.attach` | `{"monitor":"source" \| "timeline", "parent": "<handle>", "x": x, "y": y, "width": w, "height": h}` | `{"adapter": "<name>", "backend": "Dx12", "compiler": "dxc" \| "fxc" \| "auto" \| null}` |
| `view.place` | `{"monitor":"source" \| "timeline", "x": x, "y": y, "width": w, "height": h}` | `{}` |
| `view.viewport` | `{"monitor": m}` to query; `{"monitor": m, "mode": "fit"}` or `{"monitor": m, "mode": "scale", "scale": 1.0, "center": {"x": 0.5, "y": 0.5}}` to set | The requested setting: `{"monitor", "mode"}` or `{"monitor", "mode", "scale", "center"}` |
| `view.show` | `{"monitor":"source" \| "timeline", "shown": true \| false}` | `{}` |
| `view.detach` | `{"monitor":"source" \| "timeline"}` | `{"detached": true \| false}` |
| `view.display` | `{"hdr"?: true \| false}` | `{"hdr": true, "source": {"hdr_on": true, "hdr_shown": true, "peak_nits": 400.0, "sdr_white_nits": 148.0} \| null, "timeline": ... \| null}` (see The view) |
| `view.sample` | `{"monitor": m}` or `{"timeline": "t1", "frame": n}` or `{"photo": "p1"}`, `"x": 960.5, "y": 540.5, "size"?: 1, "grade"?: target, "node"?: "n1", "clip"?: "c1"`; with a timeline and a frame, `"fusion"?: {"clip": "c1", "node"?: "n4"}` | `{"frame", "x", "y", "size", "width", "height", "region", "rgb": [r, g, b], "node"?: {"grade", "node", "input", "output", "key"}, "fusion"?: {...}}`; of a photo `"photo"` in place of `"frame"` (see Samples and the pointer, Drawing photos) |
| `view.pointer` | `{"monitor": m, "on": true \| false, "cursor"?: "arrow" \| "crosshair" \| "move" \| "resize_ew" \| "resize_ns" \| "none"}` | `{"monitor", "on", "cursor"}`, then `view.pointer` notifications (see Samples and the pointer) |
| `view.overlay` | `{"monitor": "timeline", "overlay": {"canvas": [w, h], "lines"?: [[[x, y], ...], ...], "dots"?: [{"kind": "tick" \| "key" \| "active" \| "current", "at": [[x, y], ...]}, ...], "shade"?: [x, y, w, h]} \| null}` to draw or to clear; `{"monitor": "timeline"}` to ask | `{"monitor": "timeline", "lines": n, "dots": m, "shade"?: true}`: how many lines and dots the view draws over its picture from now on, and whether it shades it (see Marks over the picture) |
| `window.bind` | `{monitor:"timeline",revision,timeline,target,clip?,node,selected,visible,outline,tool}` | `{binding,sequence}`; existing Window controls of every shape (see Circular and Gradient Window controls, Linear and Polygon Window controls, Curve Window controls) |
| `window.input` | `{binding,kind:"down"\|"move"\|"up"\|"cancel"\|"delete"\|"clear_points"\|"delete_points",event?,capture?}` | Down returns `arming` immediately; `window.state` reports the asynchronous result. `delete` names a native middle-button down and answers `{binding,phase:"deleted",selected,point,revision}`; `clear_points` and `delete_points` (Esc and Backspace on a Curve's point selection) answer `{binding,phase:"cleared",cleared}` and `{binding,phase:"deleted",selected,points,revision}` (see Curve Window controls) |
| `window.unbind` | `{binding}` | Ends capture and clears this connection's Window selection, or releases its still-owned retired binding's pointer |
| `track.start` | `{grade,node,window,revision,frame,direction,tracker?,components?}`, or for the patterns of a Tracker of a composition `{fusion:{timeline,clip,node,trackers?},revision,frame,direction}`, or for the region of a Planar Tracker `{planar:{timeline,clip,node},revision,frame,direction}` | `{job,first,last,frame_size,direction}` (and `trackers` with `fusion`) at once, then `track.progress` and `track.state` (see Window tracking, and The patterns of a Tracker and The region of a Planar Tracker there) |
| `track.stop` | `{job}` | `{}`; the track ends between frames, keeping what it tracked (a measure of `track.stabilize` keeps nothing) |
| `track.edit` | `{grade,node,window,revision?,edit:{kind,...}}` | `{revision}`; one step to undo (see Window tracking) |
| `track.stabilize` | `{timeline,clip,revision,method?}` | `{job,first,last,frame_size,method}` at once, then `track.progress` and `track.state`; the motion of the whole picture of the clip measured over every frame that it shows, and written as the analysis of its stabilizer at the end, one step to undo (see The stabilizer) |
| `render.start` | `{"timeline":"t1", "path":"<file>", "codec":"h264", "quality":"high", "range"?:{"from":0,"to":250}, "subtitle_tracks"?:["S1"], "subtitle_formats"?:["srt"], "burn_in"?:{"watermark"?, "data"?}, "use_render_cache"?:false, "replace"?:false, "revision"?:n, "audio"?:{"bus"?, "buses"?, "split_channels"?, "rate"?, "codec"?, "bitrate"?, "normalize"?}, "profile"?:"hq", "alpha"?:false, "size"?:{"width", "height", "scaling"?}, "bitrate"?:{"average", "max"?}, "keyframe_interval"?:n, "b_frames"?:n, "encoder"?:"hevc_nvenc", "start_timecode"?:"01:00:00:00", "rate"?:{"num":30000,"den":1001}, "rate_conversion"?:"nearest", "mode"?:"single", "clips"?:{"tracks"?, "handles"?, "name"?}, "hdr"?:{"light"?, "vivid"?}}`, or with `"video":null` and no `codec` or `quality` (and nothing else of a picture) for the sound alone | `{"job": "render-1"}` (see Rendering a timeline, The sound of an export, and The HDR of an export) |
| `render.files` | the parameters of `render.start` | `{"files": ["<path>", …], "revision": n}`: every file that `render.start` with the same parameters would write, were it started (the film, or with `mode: "clips"` the film of each clip, in the order that they are written, and then the SRT and WebVTT beside it), by the project at `revision`. Nothing is written, started or taken away, and where the files would lie is not looked at: no file that is there, no folder that is not and no path that is not absolute is refused; what `render.start` refuses of the settings themselves is refused alike. A film that falls back to ProRes is written to the `.mov` of its name, which is not among them. |
| `render.cancel` | `{"job": "render-1"}` | `{}` |
| `render.hdr.preview` | `{"timeline": "t1", "frame": 0, "height"?: 270, "scene"?: false, "targets"?: [500], "points"?: 65, "hdr"?: {"vivid"?: {...}}}` | `{"timeline", "frame", "width", "height", "mastering_nits", "light": {"max", "average"}, "statistics": {...}, "scene": {"index", "from", "to", "statistics"?, "drawn"?}, "basis": "frame" \| "scene", "axis": [...], "references": [...], "sets": [...], "faults": [...], "valid"}` (see The HDR of an export, The preview of HDR Vivid) |
| `render.queue.list` | none, or `{}` | `{"jobs": [job, ...], "running": true \| false, "serial": n, "set_aside"?: "<file>"}` (see The render queue) |
| `render.queue.add` | `{"jobs": [{"settings": {...}, "kind"?: "timeline" \| "photos", "name"?: "...", "preset"?: "..."}, ...], "utc_offset"?: 480}` | `{"jobs": [job, ...]}`: the jobs added, each waiting |
| `render.queue.name` | `{"settings": {...}, "preset"?: "...", "utc_offset"?: 480, "job"?: "job-1"}` | `{"name", "path", "output", "files": ["<path>", …], "variables": ["timeline", …], "exists": ["<path>", …], "duplicate": "job-1" \| null, "clips_name"?}`: what a job of these settings would write, were it added now |
| `render.queue.change` | `{"job": "job-1", "name"?: "...", "settings"?: {...}, "preset"?: "..."}` | the job, changed |
| `render.queue.remove` | `{"jobs": ["job-1", ...]}` | `{"removed": ["job-1", ...]}` |
| `render.queue.reorder` | `{"jobs": ["job-2", "job-1", ...]}`: every job of the queue, in its new order | `{}` |
| `render.queue.clear` | `{"which": "finished" \| "all"}` | `{"removed": ["job-1", ...]}` |
| `render.queue.start` | none, `{}`, or `{"jobs": ["job-1", ...]}` | `{"started": ["job-1", ...], "serial": n}` |
| `render.queue.stop` | none, or `{}` | `{"stopped": "job-1" \| null}` |
| `render.queue.retry` | `{"jobs": ["job-1", ...]}` | `{"jobs": [job, ...]}`: the jobs, each waiting again |
| `render.presets.list` | none, or `{}` | `{"presets": [preset, ...], "unusable": [{"id", "file", "message"}, ...]}` (see Render presets) |
| `render.presets.get` | `{"preset": "builtin:youtube_1080p"}` | the preset |
| `render.presets.save` | `{"name", "extension", "settings": {...}, "note"?, "high_rate_bitrate"?: {"average", "max"?}, "keyframe_seconds"?: 0.5, "quick_export"?: false, "preset"?: id}` | the preset |
| `render.presets.rename` | `{"preset", "name"}` | the preset |
| `render.presets.remove` | `{"preset"}` | `{"removed"}` |
| `render.presets.export` | `{"presets": [id, ...], "path": "<file>", "overwrite"?: false}` | `{"path", "presets": n}` |
| `render.presets.import` | `{"path": "<file>"}` | `{"imported": [preset, ...]}` |
| `render.presets.apply` | `{"preset", "timeline": "t1"}` | `{"preset", "extension", "settings": {...}, "warnings": [...]}` |
| `audio.meters` | `{"timeline": "t1", "reset"?: false}` | what the meters of the timeline show now: `{"timeline", "playing", "rate": 30, "scale", "strips": [...], "control_room", "loudness": {...}, "lost"}` (see Meters, loudness and the analysis of sound) |
| `audio.loudness` | `{"timeline": "t1", "action"?: "start" \| "pause" \| "reset" \| "reset_peak"}` | the loudness meter after the action: `{"running", "standard", "target", "momentary", ...}` |
| `audio.monitor` | `{"mute"?: bool, "level"?: dB \| null, "dim"?: bool}` (phase 3, T20b) | the monitor after the change: `{"mute", "level", "dim"}` (see Meters, loudness and the analysis of sound) |
| `audio.standards` | none | `{"standards": [{"id", "name", "target", "tolerance", "true_peak", "measure", "dialogue", "resolve", "official", "verified", "source"}, ...]}` |
| `audio.eq_response` | `{"timeline":"t1", "target":{"track":"A1"}, "frequencies":[20,1000,20000]}`; target is exactly one of `track`, `bus`, `clip` | `{"revision", "sample_rate", "frequencies", "gain_db"}`; static EQ response (see Static processor curves) |
| `audio.soft_clip_curve` | `{timeline, target, slot, inputs}`; target is exactly one of `track`, `bus`, `clip`; 1–512 finite inputs in [-2,2] | `{revision, inputs, outputs}`; see FX readers and noise learning |
| `audio.fx_meters` | `{timeline}` | `{timeline, playing, generation, sequence, sample_rate, readings}`; see FX readers and noise learning |
| `audio.noise_learn` | `{timeline, target, slot, range:{from,to}, revision}`; target is exactly one of `track`, `bus`, `clip` | `{job}`, then `audio.analysis`; see FX readers and noise learning |
| `audio.dynamics_curve` | `{"timeline":"t1", "target":{"track":"A1"}, "inputs_db":[-60,-20,0]}`; target is exactly one of `track`, `bus` | `{"revision", "inputs_db", "outputs_db"}`; static Dynamics curve (see Static processor curves) |
| `audio.analyze` | `{"timeline": "t1", "targets": [{"clip": "c1"} \| {"track": "A1"} \| {"bus": "B1"} \| {"sum": ["A2", "A3"]}, ...], "range"?: {"from": 0, "to": 250}, "standard"?: "ebu-r128", "revision"?: n, "candidate"?: [...]}` | `{"job": "audio-1"}` at once, then `audio.analysis` |
| `audio.normalize` | `{"timeline": "t1", "clips": ["c1", ...], "level"?: "sample_peak" \| "true_peak" \| "<standard>", "target"?: -9, "mode"?: "relative" \| "independent", "apply"?: false, "revision"?: n}` | `{"job": "audio-2"}` at once, then `audio.analysis` with the gains (Normalize Audio Levels) |
| `audio.level_profile` | `{"timeline":"t1", "clip":"c1", "revision":n}` | `{"job":"audio-3"}` then `audio.analysis` with an immutable captured level; no edit |
| `audio.level_match` | `{"timeline":"t1", "reference"?:"c1", "profile"?:{version:1,level_db,basis}, "clips":["c2",...], "apply"?:false, "revision"?:n}` (exactly one of reference/profile; profile requires revision) | `{"job": "audio-3"}` at once, then `audio.analysis` with the gains (Level Matcher) |
| `audio.cancel` | `{"job": "audio-1"}` | `{}`; the job ends `cancelled` |
| `audio.audition` | `{action:"play",target:{kind:"media",media} or {kind:"clip",timeline,clip},at:{ticks,scale},channel:null or index,skim?:false}`, `{action:"stop",audition:id}`, or `{action:"state"}` | `{audition:number or null,playing:boolean,position:Time or null,error:string or null}`; see File audition |
| `transport.frame_digest` | `{"monitor": m}` | test hook only, with `--test-hooks` (see The transport); `-32601` otherwise |
| `transport.*` | see The transport | |
| `automation.record` | `{"timeline": "t1", "on": true, "glide_ms"?: 250}` | `{"on": true, "glide_ms": 250, "pending": 0, "read": false}` (see Recording automation) |
| `automation.touch` | `{"timeline": "t1", "track" \| "bus" \| "vca": "A1", "path": "fader_db", "value": -6.0, "touching": true}` | `{}`, at once (see Recording automation) |
| `automation.punch` | `{"timeline": "t1", "of"?: [{"track" \| "bus" \| "vca": id}]}` | `{"lanes": n, "settings": [{"track" \| "bus" \| "vca": id, "path": path}]}` (Punch In; see Recording automation) |
| `automation.punch_out` | `{"timeline": "t1", "of"?: [{"track" \| "bus" \| "vca": id}]}` | `{"lanes": n}` (Punch Out, T23; see Recording automation) |
| `automation.all_read` | `{"timeline": "t1"}` | `{"read": bool}` (All Read, T16b; see Recording automation) |
| `automation.join` | `{"timeline": "t1"}` | `{"lanes": n, "at": time \| null}` (Join Mix, T16b; see Recording automation) |
| `automation.fill` | `{"timeline": "t1", "from": time, "to": time, "glide"?: false}` | `{"lanes": n}` (Fill Range, Glide Range, T16b; see Recording automation) |
| `clips.copy` | `timeline`, `revision`, `clips: [id]`, `at`, `from?`, `to?`, `linked?` (true), `grouped?` (false) | `{revision, clipboard}`; read-only clip snapshot, see Clip clipboard below. |
| `automation.copy` | `{"timeline": "t1", "of": [{"track" \| "bus" \| "vca": id}], "from"?: time, "to"?: time, "at"?: time}` | `{"lanes": [{of, path, points?, value?}]}` (Copy of automation, T16b; see Recording automation) |
| `scopes.subscribe` | `{"view": "timeline" \| "source", "settings": {"kind": "waveform", ...}}` | `{"scope_id": "scope-1", "size": {"width": 512, "height": 256}, "graticule": {...}, "settings": {...}}`, then `scopes.frame` (see Scopes) |
| `scopes.set` | `{"scope_id": "scope-1", "settings": {...}}` | as `scopes.subscribe` |
| `scopes.unsubscribe` | `{"scope_id": "scope-1"}` | `{}` |
| `scopes.statistics` | `{"view": "timeline" \| "source", "bins"?: 256}`, or `{"timeline": "t1", "frame": n, "bins"?}`, or `{"photo": "p1", "bins"?}`; each with `"grade": target, "node": "n1", "at"?: "input" \| "output"`, the first two with `"clip"?: "c1"`; the second with `"fusion": {"clip": "c1", "node"?: "n4"}` | the figures of the frame shown, of a frame drawn off screen, of a photo, of the picture at a node, or of the picture of a node of a composition (see Scopes, Drawing photos) |
| `luts.list` | none, or `{"folder"?: "Film"}` | `{"roots": [...], "luts": [...], "truncated": false}` (see The library of LUTs) |
| `luts.preview` | `{"luts": ["Film/Look.cube", ...], "height"?: 72, "frame"?: {"timeline": "t1", "frame": 0, "clip"?: "c1", "grade": target, "node": "n1"}, "photo"?: {"photo": "p1", "node": "n1"}}` | `{"previews": [{"lut", "width", "height", "png": "<base64>"} \| {"lut", "error"}, ...]}` (see Previews of LUTs) |
| `plugins.list` | none, or `{"start"?: false, "rescan"?: false}` | `{"folder": "<dir>" \| null, "protocol": 1, "plugins": [{"id", "name", "version", "vendor"?, "directory", "formats": [{"id", "name", "extensions"}], "state": "installed" \| "starting" \| "running" \| "failed" \| "unusable" \| "stopped", "problem"?, "pids": [n, ...], "said"?: {...}}, ...], "known": [{"extension", "format", "plugin", "name", "installed"}, ...], "builtin": [{"id", "name", "format", "problem", "settings"}, ...]}`: the plugins that read camera raw, each as it can be used or why not, and the sources that the engine has itself (see Plugins) |
| `raw.status` | none, or `{"probe"?: false}` | `{"media": [{"id": "m3", "state": "available" \| "needs_plugin" \| "plugin_failed" \| "unreadable", "plugin": {"id", "name"}, "format"?, "reason"?, "message"?}, ...]}`: each media of the project that is camera raw, as its plugin is now (see Camera raw) |
| `raw.get` | `{"clip": "c7"}` or `{"media": "m3"}` | `{"media", "clip": "c7" \| null, "raw": true \| false, "source": "<id>" \| null, "state": {...} \| null, "settings": {"clip", "media", "project", "in_force", "levels"}, "said": {"format", "frames", "sizes", "specs", "camera", "sidecar", "metadata"} \| null}`: what is set of the developing of a clip, and what its source lets be set (see Camera raw) |
| `raw.configure` | none, or `{"sidecars"?: true, "prores_raw"?: true}` | `{"sidecars": true \| false, "prores_raw": true \| false}`: switch the writing of the sidecars of camera raw, and the reading of ProRes RAW, on or off where it is said, and whether they are on now (both on as the engine starts; see Camera raw) |
| `grade.export_lut` | `{"grade": target, "node"?: "n1", "size": 17 \| 33 \| 65, "path": "<name or file>.cube", "frame"?: n, "replace"?: false}` | `{"path", "name", "size", "nodes": [...], "ignored": [{"node", "why"}]}` (see Generate LUT) |
| `viewer.wipe` | `{"on"?: true, "style"?: "horizontal", "position"?: 0.5, ..., "reference": {"kind": "still", "path": "..."}}`, or `{"on": false}` | what the timeline monitor compares with (see Comparisons in the viewer) |
| `viewer.split` | `{"on"?: true, "items": [{"kind": "current"}, ...], "selected"?: 0, "outline"?: true}`, or `{"on": false}` | as `viewer.wipe` |
| `still.grab` | none, or `{"view"?: "timeline", "album"?: "a1", "clip"?: "c3", "level"?: "clip" \| "pre_clip" \| "post_clip", "format"?: "auto" \| "png" \| "exr", "photo"?: "p1"}` | the still (see The Gallery) |
| `still.get` | `{"still": "s1"}` | all the still holds, its grades too, and its `album` |
| `still.apply` | `{"still": "s1", "to": [target, ...], "mode"?: "apply" \| "append", "keyframes"?: "none" \| "source_timecode" \| "start_frame", "preserve_nodes"?: 0, "keep_photo_node"?: false, "revision"?: n}` | as `transaction.apply` |
| `still.label` | `{"still": "s1", "label": "Day exterior"}` | `{"id", "label"}` |
| `still.delete` | `{"stills": ["s1", ...]}` | `{"deleted": [...]}` |
| `still.restore` | `{"stills": ["s1", ...]}` | `{"restored": {"s1": "a1", ...}}` |
| `still.copy` | `{"stills": ["s1", ...], "album": "a3"}` | `{"copied": {"s1": "s9", ...}}` |
| `still.move` | `{"stills": ["s1", ...], "album": "pa1"}` | `{"moved": {"s1": "ps4", ...}}` |
| `still.export` | `{"stills": ["s1", ...], "dir": "<folder>", "prefix"?: "Show", "replace"?: false}` | `{"written": [{"image", "json"}, ...]}` |
| `still.import` | `{"paths": ["<file>", ...], "album"?: "a1"}` | `{"added": [still, ...]}` |
| `gallery.list` | none, or `{"album"?: "a1"}` | `{"albums": [{"id", "name", "kind", "stills": [still, ...]}, ...], "memories": album \| null}` |
| `gallery.thumbnail` | `{"still": "s1", "height"?: 90}` | `{"width": 160, "height": 90, "png": "<base64>"}` |
| `gallery.album.create` | none, or `{"kind"?: "stills" \| "powergrade" \| "memories", "name"?: "Looks"}` | `{"id", "name", "kind"}` |
| `gallery.album.rename` | `{"album": "a1", "name": "Looks"}` | `{"id", "name"}` |
| `gallery.album.delete` | `{"album": "a2"}` | `{"deleted": [still ids]}` |
| `grade.append_node` | `{"from": target, "node": "n4", "to": [target, ...], "keyframes"?: "none" \| "source_timecode" \| "start_frame", "at"?: 120, "revision"?: n}` | as `transaction.apply` (Append Node to Selected Clips, see The Gallery) |
| `viewer.highlight` | `{"mode": "off" \| "highlight" \| "bw", "grade"?: target, "node"?: "n1", "monitor"?: "timeline"}` | `{"monitor": "timeline", "mode", "grade"?, "node"?}` (see Highlight) |
| `viewer.fusion` | `{"clip": "c1" \| null, "node"?: "n4", "monitor"?: "timeline"}` | `{"monitor": "timeline", "fusion": {"clip", "node"?, "shown", "canvas": [w, h], "size"?: {"width", "height"}, "picture"?: {"x", "y", "width", "height"}} \| null}` (see The Fusion view) |
| `viewer.bypass` | `{"on": true, "monitor"?: "timeline"}` | `{"monitor": "timeline", "on"}` (see Bypass Color) |
| `viewer.preview` | `{"grade": target, "node": "n1", "lut": "Film/Look.cube", "frame"?: n, "monitor"?: "timeline"}`, or `{"on": false}` | `{"monitor": "timeline", "preview": {...} \| null}` (see Live Preview and the Color Viewer LUT) |
| `viewer.lut` | `{"on": true \| false, "monitor"?: "timeline"}` | `{"monitor": "timeline", "on"}` (see Live Preview and the Color Viewer LUT) |
| `timeline.thumbnail` | `{"timeline": "t1", "frame": 0, "clip"?: "c1", "height"?: 90}` | `{"width": 160, "height": 90, "png": "<base64>", "frame"}` (see Thumbnails of the Color page) |
| `viewer.photo` | `{"photo": "p1"}` to show a photo on the timeline monitor in place of its timeline, `{"photo": null}` for the timeline again, `{}` to ask; `"monitor"?: "timeline"`; with a photo, `"uncropped"?: true` (the crop tool), `"compare"?: {"before": "original" \| {"version": n}, "layout": "split" \| "side_by_side"}` or `"preset"?: {"preset": "builtin:film_warm", "amount"?: 100}` (a preset tried on it), one at a time | `{"monitor": "timeline", "photo": "p1" \| null, "version"?, "width"?, "height"?, "scale"?, "draft"?, "missing_luts"?, "uncropped"?, "compare"?, "preset"?, "missing_pixels"?}` (see Drawing photos, Presets of the Photo page; `"missing_pixels": true` where a tile or a set of the layers of the photo shown could not be read and is drawn empty, see Layers of photos) |
| `photo.thumbnail` | `{"photos": ["p1", ...], "height"?: 90, "width"?: 160}` | `{"thumbnails": [{"photo", "version", "width", "height", "png": "<base64>"} \| {"photo", "error": {"code", "message", "data"?}}, ...]}` (see Drawing photos) |
| `photo.preset_thumbnails` | `{"photo": "p1", "presets": ["builtin:film_warm", ...], "amount"?: 100, "height"?: 90, "width"?: 160}` | `{"thumbnails": [{"preset", "photo", "version", "width", "height", "png"} \| {"preset", "error"}, ...]}` (see Presets of the Photo page) |
| `photo.lens` | `{"photo": "p1"}` | `{"photo", "database", "camera": {"maker", "model"} \| null, "lens": "…" \| null, "focal_length", "aperture", "distance" (each a number or `null`), "missing": [...], "found": {"maker", "model"} \| null, "embedded": {"distortion", "tca", "vignetting"} \| null, "profiles": [{"maker", "model", "distortion", "tca", "vignetting"}, ...]}` (see Lens corrections) |
| `photo_presets.list` | none, or `{}` | `{"presets": [{"id", "name", "builtin", "category", "look"}, ...]}` (see Presets of the Photo page) |
| `photo_presets.save` | `{"name", "photo", "parts": {"sliders", "grade"}}` | the preset |
| `photo_presets.duplicate` | `{"preset", "name"}` | the copy |
| `photo_presets.rename` | `{"preset", "name"}` | the preset |
| `photo_presets.delete` | `{"preset"}` | `{"deleted"}` |
| `photo_presets.apply` | `{"preset", "photos": [id, ...], "amount"?: 100, "revision"?: n}` | as `transaction.apply` |
| `photo_presets.export` | `{"presets": [id, ...], "path": "<file>", "overwrite"?: false}` | `{"path", "presets": n}` |
| `photo_presets.import` | `{"path": "<file>"}` | `{"imported": [preset, ...]}` |
| `photo.export` | `{"photos": ["p1", ...], "folder": "<directory>", "format": "jpeg" \| "png" \| "tiff", "quality"?: 90, "bits"?: 8 \| 16, "space"?: "srgb" \| "display_p3" \| "adobe_rgb", "size"?: {"mode", ...}, "enlarge"?: false, "strip_gps"?: false, "name"?: "{name}", "suffix"?: "", "overwrite"?: false, "retouched_flag"?: false, "revision"?: n}` | `{"job": "render-1"}` (see Exporting photos) |
| `photo.tool` | `{"photo": "p1", "tool": {"kind": "brush", "layer"?: "y20", "target"?: "pixels" \| "mask", "name"?: "Retouch", "options"?: {...}} \| null, "revision"?: n}` (desktop only) | `{"binding": n \| null, "kind": "brush" \| null}`: a tool of the Photo page bound to the pointer of the timeline monitor, or none bound (`tool: null`); then `photo.tool.state` (see Tools on photos) |
| `photo.tool.set` | `{"binding": n, "options": {...}}` (desktop only) | `{}`: the options given changed, the others kept |
| `photo.tool.action` | `{"binding": n, "action": "cancel" \| "commit" \| "clear_source" \| "reset"}` (desktop only) | `{"phase": "idle" \| "stroke" \| "committing" \| "done" \| "refused" \| "ended"}` |
| `photo.select` | `{"photo": "p1", "shape": {"kind": "rect" \| "ellipse" \| "polygon" \| "wand" \| "range" \| "all" \| "none" \| "invert" \| "layer" \| "modify", ...}, "mode"?: "replace" \| "add" \| "subtract" \| "intersect", "feather"?: 0, "antialias"?: true, "revision"?: n}` | `{"revision": n, "empty": true \| false, "bounds": [x, y, width, height] \| null}`: the selection of the current version made of a shape and the selection that it had, one step (see Selections of photos) |
| `photo.selection.copy` | `{"photo": "p1", "layer"?: "y20", "merged"?: false, "cut"?: false, "revision"?: n}` | `{"layer": layer, "revision"?: n}`: the pixels selected as a new pixel layer, not added (see Selections of photos) |
| `photo.empty` | `{"photo": "p1", "format": "rgba16f" \| "r8" \| "rg16f", "cell"?: 1 \| 4, "fill"?: 0 \| 255}` | `{"hash", "width", "height", "cell"}`: the empty set that a new pixel or liquify layer, or a mask, starts from (see The pixel store of a project) |
| `photo.job` | `{"photo": "p1", "job": {"kind": "subject", ...}, "revision"?: n, "name"?: "Layer"}` | `{"job": "pj3"}` at once, then `photo.job.progress` and `photo.job.finished` (see Jobs on photos) |
| `photo.job.cancel` | `{"job": "pj3"}` | `{}`; the job ends `cancelled`, and nothing of it is applied |
| `photo.analysis` | `{"photo": "p1"}` | `{"photo", "analysed": true \| false, "faces": [{"id", "rect", "width", "score", "subject", "yaw", "pitch", "roll"}, ...], "people": [{"id", "rect", "score", "band"?: [y0, y1]}, ...], "reshape"?: {"bent", "legs_faces"}}`: the analysis of the faces and people of the current version, as it is kept; none is made (see Beauty of photos) |
| `photo.layer_thumbnails` | `{"photo": "p1", "height"?: 64, "layers"?: ["y20", ...]}` | `{"photo", "version", "layers": [{"layer", "width", "height", "png": "<base64>", "mask"?: "<base64>"}, ...]}`: small pictures of the layers of the current version, and of their masks (see Layers of photos) |
| `photo.look` | `{"photo": "p1", "area"?: {"x", "y", "width", "height"}, "scale"?: 1, "bits"?: 16 \| 8, "version"?: n}` | `{"photo", "version", "width", "height", "area", "scale", "bits", "png": "<base64>", "stats": {"min", "mean", "max", "clipped": {"shadows", "highlights"}}}`: a part of the photo as it is shown, for the agent (see The agent's look at photos) |
| `photos.list` | none, or `{"album"?: "l1" \| null, "offset"?: 0, "limit"?: 100}` | `{"albums": [{"id", "name", "parent"?, "photos"}, ...], "photos": [{"id", "media", "file", "width", "height", "rating", "flag", "label", "version", "versions", "layers", "edited", "selection"}, ...], "total", "offset"}`: the photos of the project in pages, for the agent (see The agent's look at photos) |
| `ai.models` | none, or `{}` | `{"runtime": {"available", "device", "wanted", "loaded", "cpu", "gpu", "problem"?, "memory"}, "runtimes": [...], "models": [...]}`: the runtime of inference and the models, each with its state (see Inference) |
| `ai.configure` | `{"device": "cpu" \| "gpu"}` | `{"device", "restart": true \| false}`: the device wanted, which takes the next start where another is loaded |
| `ai.import` | `{"model": "migan", "path": "<file>"}` (the main process only) | `{"state"}`: a model's files taken in by hand from where the system's dialog chose |
| `ai.remove` | `{"model": "migan"}` | `{"state"}`: a model's files deleted, its sessions let go |
| `ai.verify` | `{"model": "migan"}` | `{"state"}`: a download that the main process put in place checked |
| `window_presets.list` | none, or `{}` | `{"presets": [{"id": "wp1", "name": "Face", "windows": [window, ...]}, ...]}` (see Window presets) |
| `audio_presets.list` | none, or `{}` | `{presets:[{id,name,payload}, ...]}`; see Audio user presets |
| `audio_presets.save` | `{name,payload}` | `{id,name,payload}`; see Audio user presets |
| `audio_presets.update` | `{preset,payload}` | `{id,name,payload}`; see Audio user presets |
| `audio_presets.delete` | `{preset}` | `{deleted:id}`; see Audio user presets |
| `window_presets.save` | `{"name": "Face", "grade": target, "node": "n4", "frame": 120}` | the preset `{"id", "name", "windows"}` (Save as New Preset) |
| `window_presets.update` | `{"preset": "wp1", "grade": target, "node": "n4", "frame": 120}` | the preset (Update Preset) |
| `window_presets.delete` | `{"preset": "wp1"}` | `{"deleted": "wp1"}` (Delete Preset) |
| `window_presets.apply` | `{"preset": "wp1", "grade": target, "node": "n4", "revision"?: n}` | as `transaction.apply` (recalling a preset) |

- `hello` says once per connection what the client is; a second `hello` is refused (`-32600`).
  From then on the connection is sent every notification. `protocol` other than 2 is refused
  (`-32600`, `data: {"reason": "protocol", "supported": [2]}`). A refused hello does not
  register the connection: it may retry with version 2. `project` is the directory as the engine writes it (see
  Address); `pid` is the engine's; `headless` whether it was started `--headless` (an agent's or a
  command's engine, with no view, no transport and no proxies) or is the desktop's own.
- `engine.yield` hands the project over from a headless engine to the desktop. When the desktop
  opens a project and finds it held by an engine whose `hello` says `"headless": true` (an
  agent's), it calls `engine.yield` on it, waits for that engine's process (`pid` of `hello`, or
  of `engine.lock`) to end, and starts its own engine on the project. The headless engine tells
  every connection that said hello `engine.yielding` `{"to": "desktop"}` (below), answers `{}`,
  and, once these are written (or after 2 s at most), ends as it does when it is asked to: it
  takes no more connections, closes every one it has (the agent's too), saves the project, lets
  the lock go and ends with 0 (logged `stopping`, with the reason). **A client told
  `engine.yielding`** does not start an engine of its own at once: it waits, up to about 5 s, for
  `engine.lock` to name a new engine (the desktop's, which it then connects to), and only then
  starts one itself; so that it does not take the project in the moment before the desktop's
  engine writes `engine.lock`. Only the desktop may call it (`-32600` from another client); an engine that is
  not headless (the desktop's own) answers `-32601`: it ends when its stdin is closed.
- `timeline.duration` reads the greatest end frame of any clip or subtitle, including disabled
  and locked tracks (0 when empty). It changes no revision or history. A missing timeline is
  `-32602`, `data: {"reason": "missing", "timeline": "..."}`. Unknown params are refused.
- `project.summary`, `timeline.clips` and `media.list` are for a client that does not keep the
  project whole (the agent): of a project of tens of thousands of clips, whose `project.get` is
  hundreds of megabytes, they answer with an amount that does not grow with its clips and its
  media. Any client may call them; they change no revision or history, and each answers the
  `revision` that what it tells is of, so a client that pages sees a change between two pages
  by it and starts again.
  - `project.summary` (no params) counts the whole project: `counts.tracks` by kind (a kind
    that the project has no track of is left out), `counts.clips` the clips of the tracks of
    picture and of sound, `counts.cues` the subtitles, `counts.markers` the markers of the
    timelines and of their clips together, `counts.groups` the groups of grades. Every
    timeline is told in short: `frames` as `timeline.duration`, `start_timecode` only where
    the project writes it, `markers` how many markers it has of its own, and each of its tracks
    with how many `clips` it has (`cues`, of a track of subtitles) and, where it has any, the
    first frame `from` and the frame after the last `to` that they lie within; `enabled` is
    there only where the track is not, `locked` only where it is. Every bin is told as the
    project writes it, with how many `media` and how many `bins` are directly in it;
    `media_outside_bins` is how many media are in no bin. The answer grows with the timelines,
    the tracks and the bins of the project only.
  - `timeline.clips` answers the clips and the cues of one timeline in the order of its tracks,
    and within a track as the project holds them, so each is on one page only. `track` leaves
    one track; `range` those that touch the frames `from` up to `to`, which is not one of them
    (`from` 0 or more, `to` greater); `search` those whose own name, whose media's name, or
    whose text (a cue's) holds it, whatever its case (the text is trimmed and compared in lower
    case; one of spaces alone is refused). The filters narrow together. `total` counts what
    the filters left; `clips` are those from `offset` (0 where left out), `limit` of them at
    most: 200 where left out, and 200 where more is asked for; 0 answers `total` alone. An
    offset beyond the last gives no clips. Each is the clip or the cue as `project.json` writes
    it, and `"track"`, the id of its track.
  - `media.list` answers the media of the project in its order: `bin` leaves the media
    directly in that bin, `"root"` the media in no bin; `search` those whose name or path holds
    it, as above; `offset`, `limit` and `total` as above.
  - A timeline, a track or a bin that is not there is `-32602`, with `data`
    `{"reason": "missing", "timeline": "..."}`, `{"reason": "missing", "timeline": "...",
    "track": "..."}` or `{"reason": "missing", "bin": "..."}`; a `range` that cannot be, a
    `search` of nothing, an `offset` or a `limit` below 0 and unknown params are `-32602` too.
- `timeline.sync_bin` answers what the Sync Bin of the Cut page shows (Reference Manual 20,
  pp. 572–575): the media of the pool in sync by their source timecode with the clip under the
  playhead at frame `at`. That clip is the enabled one at `at` on the highest enabled track of
  picture; `reference` names it, its track, its media and the place on the clock that it shows
  there (`timecode.frame`, the number of the frame from `00:00:00:00`, counted at
  `timecode.nominal` frames a second of timecode). Where no track of picture has a clip at `at`,
  or the clip there is not cut from media with timecode, `reference` is `null`, `why` says which
  (`nothing_at`, `no_timecode`), `of` names the media, or the clip that is cut from none, and
  `media` is empty. Otherwise `media` lists each medium with a moving picture and timecode that
  has a frame at that place: `frame` counted from its first frame, and `at` where that frame
  begins, in ticks of the scale of its duration (as a source viewer seeks). Two frames are in
  sync where their numbers divided by the frames of a second of their timecode are the same
  (a camera of 50 frames a second is in sync with one of 25 at every other frame of its own);
  the clock is not followed past midnight. They are in the order of the Sync Bin: by `camera`,
  then `angle` of their slates (numbers before text, numbers by their value, text whatever its
  case; one with none after one with one), then by name, then by id. `current` marks the media
  of the clip under the playhead. `total` counts them all, and `media` holds 100 at most, or
  `limit`. It changes no revision or history. A missing timeline is `-32602`,
  `data: {"reason": "missing", "timeline": "..."}`; unknown params are refused.
- `transaction.apply` applies basic operations and edits in order, all or none; an empty list or
  a batch that does nothing is refused. Edits are expanded against the project left by earlier
  entries. The whole batch makes one undo step. `done` contains only basic operations, as they
  were done (see below), never edits. `clamped` contains the zero-based input indexes of edits
  that went less far than requested, including repaired transitions that had to be shortened.
  `names` maps each `$name` of the
  transaction (see below) to the id the engine gave it; `{}` if there were none.
  An optional `revision` binds the request to the snapshot used to prepare its ranges. The
  engine checks it under the same lock as the change; a mismatch refuses the whole batch
  with `-32001`, `data: {"reason":"stale_revision","expected":n,"actual":k}` and no history
  change. Omit it for commands meant to operate on the current state. An optional `gesture`
  makes it part of a drag, kept with the others of the drag as one undo step (see Gestures);
  without it, a transaction is exactly as before.
- `media.inspect` reads identities and facts under the same path and read limits as
  `media.import`, returning media in input order with empty ids. It does not change the
  project, revision or undo history, and starts no proxies. Clients may name these media and
  add them alongside a timeline in one `transaction.apply`, so a whole migration is one undo.
- `media.refresh` reads the files of media of the project again, as `media.import` reads them,
  for what an older engine did not read of them: of the picture, whether it is a still, its
  `width` and `height` as stored and its `rotation` and `mirror` (a photo that its EXIF turns, an
  image of HEIF whose grid was read as one tile); and the timecode of its first frame, the
  name of its reel and the time reference of its sound (see The timecode and the reel of
  media). The user asks for it; nothing is
  read again by itself. Each media whose file says otherwise is set by one `set_media` of the
  settings of its picture that differ, and by a `set_media_timecode` where its timecode, its
  reel or its time reference does, all of them in **one transaction**, one step to undo; `refreshed` lists each, in the
  order given, with the new value of each setting that changed (`still`, `width`, `height`,
  `rotation`, `mirror`, `timecode`, `reel`, `time_reference`, the last three `null` where the file says none now),
  and media whose facts are as its file says is in neither list and makes
  no step (nor a revision, where none changed). `failed` lists each that was not refreshed, in
  the order given, with a `reason`: `missing` (no such media), a reason of a file that cannot be
  read (`not_found`, `unreadable`, `not_media`, `unsupported` and the others of `media.import`),
  `other_file` (the file at its path is another one now: its identity is not that of the media),
  `no_picture` (the media or its file has no picture) or `refused` (the change is refused, with
  the refusal as `error`: a still with photos whose frames would not fit, a picture made no
  still while photos are of it). `ids` must name one media at least, each once (`-32602`
  otherwise). The revision is the project's after the transaction, or as it was.
- `media.metadata` reads what the EXIF of the file of a still of the project says, for the File
  tab of the Photo page, as it is asked for: nothing of it is kept in the project, which this
  does not change, and the thumbnail that the EXIF holds is not sent. It is read of the file
  without its picture (of a JPEG its segments up to that of EXIF, of a PNG and a WebP their
  chunks up to that of EXIF, of a HEIF or an AVIF its item of EXIF, of a TIFF the file whole).
  `exif` is false where the file holds no EXIF, or EXIF that cannot be read, and every other
  field is then `null`; each is `null` too where the EXIF does not say it. `orientation` is the
  number that the EXIF says, 1 to 8 (how the media is shown is its facts' `rotation` and
  `mirror`: of HEIF and AVIF their `irot` and `imir` count, not this). `taken` is
  `DateTimeOriginal` with `SubSecTimeOriginal`: `date` the date and time of day of the camera's
  clock, as RFC 3339 writes them without an offset; `offset` the minutes east of UTC that
  `OffsetTimeOriginal` says, written only where it says it; `utc` the second of UTC since
  1970 that it was, only where the offset is known (as a photo's `time` is written, see Photos;
  the fraction of the second is in `date` alone). `make`, `model` and `lens` are the camera's
  maker, its model and the `LensModel`; `iso` the sensitivity; `exposure` the seconds as a
  fraction (`[1, 250]` is 1/250 s); `aperture` the f-number; `focal_length` millimetres. `gps`
  is kept apart, as the EXIF keeps it: `latitude` and `longitude` in degrees north and east
  (south and west below 0), `altitude` metres above the sea where it is said. Media that is not
  there is `-32602` `{"reason": "missing", "media": "..."}`, and media whose picture is not a
  still `-32602` `{"reason": "not_still", "media": "..."}`; a file that cannot be opened or read
  is `-32002`, as for `media.thumbnail`. What a photo's `time` and `place` say, where they are
  set, wins over `taken` and `gps` (see Photos).
- `media.import` reads each file (its identity, and what it holds, as below) and adds it to the
  optional `bin` (otherwise the root) in the same transaction; an unknown bin refuses the
  whole import (`-32001`, `{"reason":"missing","what":"bin","id":…,"index":0}`), without
  changing the project or its history. It adds the media to the
  end of the media as **one transaction** of `add_media` operations, one for each path in order,
  each given an id by the engine; `added` lists them in the same order. Every path must be
  **absolute** and UTF-8; a relative one is refused (`-32602`, `data: {"index": i, "path":
  "...", "reason": "relative"}`) before any file is read. If any file cannot be read, **nothing**
  is added, no revision is made, and the error (`-32002`) names the first path in the list that
  could not be read; once one cannot be read, no other is begun. If the media that was read is
  refused as an operation (`-32001`, as `transaction.apply` is refused: `too_large` for a file
  whose size or duration is beyond 2^53 − 1), nothing is added either. At most 8 files are read
  at once, of all the calls together. Other connections are answered while the files are read
  (requests on the same connection are answered in order, after it). A file that is taken in
  twice is two media, as in an editor. A DNG, or a folder of DNGs, is taken in as the sequence
  of `CinemaDNG` that it is a frame of (see Camera raw): the media's `path` is its first frame,
  its `name` the sequence's (`A001_[000001-000240].dng`), and several paths of one sequence in
  one call are one media, so that `added` then has fewer ids than `paths`; each such media with
  frames missing is told in `gaps` (left out where there are none): its id, its name, how many
  frames are `missing`, and the first five runs of them, each `[first, last]` by the numbers of
  the files. Where its frames say
  no rate, the import is refused with the reason `needs_rate` (`-32002`, `data.path` the path
  given) unless `rate` is given, the rate of every such sequence of the call; a client asks the
  user and calls again. With `stills`, the raw files of cameras, DNGs among them, are taken in
  as stills and never as frames of `CinemaDNG`, as the Photo page takes its files in. A path is
  stored as the system writes it (`C:\media\a.mp4` on Windows). Once they are added, the
  engine makes a **proxy** of each that needs one (see Proxies).
  - `identity`: `size`, `modified_us` (microseconds since 1970, UTC) and `digest`: the SHA-256 of
    the size in decimal, the first 64 KiB, and the last 64 KiB from no earlier than byte 65536,
    as the Python editing makes it, in 64 lowercase hex digits (anything else is refused as
    `out_of_range` `digest`).
  - A file is read as one of the formats MP4/MOV, Matroska/WebM, AVI, MPEG-TS (and M2TS),
    MPEG-PS, WAV, MP3, FLAC, Ogg, AAC, PNG, JPEG and WebP, and as a file only: a playlist (HLS)
    or a list of `concat` is not media.
  - `facts.duration` is in the time base of the picture if there is one, else of the sound: a
    time base of `num/den` seconds is the `scale` `den`, and the duration counts its ticks times
    `num`, from the start of that stream (its first frame, which need not be at 0 in the file)
    to the end of its last frame. Where the file does not say how long the stream lasts (as
    Matroska does not), its end is read from its last packets. A `source_in` of a clip of the
    media is in this scale, from the same start.
  - `facts.video`: `width` and `height` as stored (before rotation); `rate` the rate of the
    timestamps (`r_frame_rate`), or, where the mean rate is more than 1% from it, the standard
    rate nearest to the mean; `codec` as ffprobe names it (`h264`, `hevc`, `prores`); `bits` of
    luma; `rotation` how far the picture is turned **clockwise** to be shown upright (0, 90,
    180, 270; a file made with `-display_rotation 90` has 270, where ffprobe, and the Python
    editing, say 90 counterclockwise: a project of it is moved over as `(360 − r) % 360`). A
    mirrored video keeps its turn, and its mirror is not told. A still of PNG, JPEG, WebP or
    TIFF is turned as its EXIF orientation says, and `mirror` is `true` where that orientation
    mirrors it left to right before it is turned (2, 4, 5 and 7; optional, omitted when false):
    the monitors, exports and thumbnails show it so. No `video` for sound only, no
    `audio` for a picture only; a file with neither cannot be read, and neither can one whose
    picture libav cannot decode.
  - `facts.video.still` is `true` for the PNG/JPEG/WebP image demuxers, and for images of HEIF
    and AVIF (a picture, not a sequence: of the major brands `heic`, `heix`, `heim`, `heis`,
    `mif1` or `avif`), whose `width` and `height` are those of the whole picture, all of its grid
    where it is cut into tiles, and whose `rotation` and `mirror` are those of its `irot` and
    `imir`; it is optional and defaults to `false` (omitted when false). A still clip holds image frame zero for its
    chosen timeline length; the single-packet duration does not limit trims or transitions.
    Insertion without a length or mark out uses five seconds, rounded down to timeline frames.
    Normal video, including a one-frame movie, keeps its source-range limits.
- `history.undo` takes back the latest step **whoever made it** (desktop and agent share one
  line of undo); `history.redo` does again the step undone last, with the same ids. A new
  transaction clears what could be redone. 1000 steps are kept, and no more of them than hold
  1 GiB by the engine's estimate (what the operations of a step and their inverses are written
  at), whichever is reached first: the oldest are let go, and the latest step is always kept. A
  client is not told that a step was let go: `history.undo` with nothing left to undo answers
  `"done": null`, as it always did.
- `view.*`: the viewer, below; `transport.*`: playing a source, below; `scopes.*`: the scopes
  of the monitors, below (Scopes); `luts.list`: below (The library of LUTs); `viewer.*`: below
  (Comparisons in the viewer); `still.*`, `gallery.*` and `grade.append_node`: below (The
  Gallery).

## Gestures

A control dragged on the Color page (a wheel, a slider, a point of a curve) changes the project
many times a second; DaVinci Resolve draws each change at once, and its undo takes the whole drag
back (pp. 3061–3062). A client sends such a drag as transactions of one **gesture**:
`transaction.apply` with `"gesture": {"id": "<1 to 64 characters>", "end"?: true}`.

- **Each is applied and drawn at once.** It is a transaction as any other: applied whole or
  refused, with its own revision and answer, saved, and drawn by the monitors as soon as they
  draw again. So every client's copy and the picture follow the drag as it goes.
- **They are one step to undo.** The first transaction of a gesture is a step of its own, and
  lets go of what could be redone, as any transaction does; each next one of the same gesture is
  put into that step (its operations after the step's, its inverses after the step's inverses).
  `history.undo` takes the whole gesture back, last first, to the project as it was before it,
  whoever asks; `history.redo` does it again, as one step. A gesture that ends with the project
  as it was before it (a drag let go where it began, or put back by Escape) leaves no step at
  all, though each of its changes was told; `next_id` does not go back.
- **What ends a gesture.** A transaction with `"end": true` (the release of the control: it is
  applied, and the gesture ends with it); anything else done to the history in between, by
  anyone: a transaction of another gesture or of none (another client's, or the same client's),
  an undo, a redo; its connection closing; or 10 s with no transaction of it. The next
  transaction of the same id then begins another gesture, another step. A change that the engine
  makes itself (a proxy set) does not end one. The ids are the connection's own: another
  connection's gesture of the same id is another gesture. A refused transaction changes nothing,
  the gesture included, but one with `"end": true` still ends its gesture.
- **Revisions.** Every transaction of a gesture makes a revision. A `revision` given with a
  transaction of the gesture that is going on is taken if it is any revision since the one before
  the gesture began (only the gesture has changed the project since), so a client may send each
  change of a drag at the revision that its copy has, however far behind the gesture its copy is.
  Once another change has ended the gesture, such a `revision` is stale (`-32001`, `reason:
  "stale_revision"`, with the revision of the project in `actual`), as it would be without a
  gesture: the client fetches the project or takes in the change, and begins again.
- **Notifications.** The first change of a gesture is told at once (unless a change was told
  less than 100 ms before); each next one at most every 100 ms (10 a second): what is not told
  yet is held, and told as one `project.changed` of the gesture's `by` and `made_by`, `done`
  every operation held in order, `revision` the last, and `base` the revision that it applies to
  (left out where that is `revision − 1`). What is held is told once 100 ms have gone by since a
  change was last told, as the gesture ends, as another gesture begins, and before anything else
  of the project is told or answered (`hello`, `project.get`, an undo, another transaction). The
  client that sends the gesture may therefore be answered before it is told; it is told in time.
- A client that sends no `gesture` (the Python client, a command) is answered and told exactly
  as before.

## Thumbnails and waveforms

Both methods work in headless engines and change no project revision or undo history. They
read a snapshot of the media without keeping the project locked. Unknown params are refused;
a missing media id is `-32602`, `data: {"reason":"missing", "media":"..."}`. A file that
cannot be opened or decoded is `-32002`, with `path`, `reason` and `message` as for import.

- **Thumbnails.** `height` is an integer from 1 through 270, in display pixels. Width follows
  the display aspect ratio (rounded to the nearest pixel, at least 1); the PNG is upright RGBA,
  with media rotation applied. The first-phase limited BT.709 conversion matches the preview.
  `frame` is a nonnegative frame number at the media's rate. If omitted it is
  `floor(ceil(duration * rate) / 2)`. A number outside the duration is `-32602`, `data:
  {"reason":"out_of_range","frame":n}`; a source without
  video is `-32002`, reason `no_video`. A usable proxy is preferred, with fallback to the
  original if the proxy cannot open or decode. At most two thumbnails are decoded at once.
- **Waveforms.** Bin `n` describes media time `[n/100, (n+1)/100)` seconds. The last partial
  bin is included. For each bin, channel 0's minimum and maximum come first, then channel 1's,
  and so on, in native channel order. Every native sample contributes: the service does not
  resample to 100 Hz. Each extremum is clamped to `[-1,1]`, multiplied by 127, rounded to the
  nearest integer (half away from zero), and stored as a signed i8 byte in two's complement.
  Missing sound is zero. For video media time zero is the first video frame, so audio pre-roll
  is omitted; for audio-only media it is the audio stream start. A source without audio is
  `-32002`, reason `no_audio`. Audio is always read from the original, not the picture proxy.
- **Streams of sound.** Without `stream` the waveform is of the media's sound: its best stream
  of sound, as libav ranks them, in the channels that `facts.audio` counts, laid out by
  swresample in the default layout of libav for that many channels. That is the stream's own
  order where its layout is that default (mono, stereo, 5.1), but not where it is another:
  3.0 (L R C) is mixed into 2.1 (L R LFE), its C into the left and right. A waveform of each
  channel as it is (for the lanes of a track, or to pick a channel) passes `stream`. `stream`
  asks for a stream of the file by its index among all the streams of the file, as `ffprobe`
  numbers them (the sound of a file with a picture is usually stream 1): its channels are given
  as the stream has them, in the order of the layout that the stream says it has, none mixed
  into another, as a clip's channel configuration picks them (RM20 pp. 3833-3835). Its time
  zero is that of the media's sound (the first video frame, or the start of the best stream of
  sound), so a stream that starts later is silent until it starts. An index that is not a
  stream of sound the engine can decode is `-32602`, `data: {"reason":"stream", "stream":n}`.
  The cache of a stream's waveform is read first, by the channels that its header says, without
  opening the file; a file that cannot be opened and has no cache is answered as for the sound
  of the media: pending, then the notification, then the error.
- **Mixed source channels.** `mix:[{"stream":1,"channel":0},{"stream":2,"channel":0}]`
  requests one channel containing the sample-wise arithmetic mean of those native channels,
  before peak extraction and quantization. It is mutually exclusive with `stream` and `remix`; an empty
  list or an absent source channel is refused with `-32602` before any job starts: a stream
  that is not a stream of sound of the media is `data: {"reason":"stream", "stream":n}`, and a
  channel it does not have `data: {"reason":"channel", "stream":n, "channel":c}`. A cached mix
  is answered without opening the file, and a file that cannot be opened is answered as for the
  sound of the media (pending, the notification, then the error). The decoder uses the highest
  sample rate among the selected streams and the same origin alignment and bounded PCM reader
  as playback. These peaks include phase cancellation; they are not a sum of channel peaks.
  Channel level and mute are applied by the display separately, so adjusting level does not
  require another analysis. The exact ordered source list distinguishes both the job and cache;
  cache names append `-mix-<stream>.<channel>-...` to the existing media identity stem, or,
  for a list longer than 64 characters, `-mix-h<32 hex digits>`, the first 16 bytes of the
  SHA-256 of that list, so that a long list cannot exceed a Windows path.
- **Automatic remix.** `remix:1` through `remix:24` converts the best audio stream to that
  many channels with the same libav default layouts and weights as automatic clip playback,
  at the source sample rate. It is mutually exclusive with `stream` and `mix`; values outside
  1–24 are refused with `-32602`. Peaks are extracted after conversion, including its gain
  and phase cancellation. The output is in the default layout order (SMPTE for 5.1); a Film
  display selects lanes in order `[0,2,1,4,5,3]`. Explicit channel selections retain their own
  configured order. Jobs and caches include the output count, appending `-remix-<channels>`
  to the existing media identity stem. No project or source configuration is changed.
- **Bins of a waveform, in chunks.** `from` and `to` ask for the bins from `from` to before
  `to` alone (both are given, `to` after `from`, or neither; else `-32602`, `data:
  {"reason":"range"}`). They are made in chunks of 300 seconds of the media (30000 bins): chunk
  `c` holds bins `30000c` to before `30000(c+1)`, and is made on demand by seeking the decoder
  to its first sample, so that a part of a file of hours is shown without decoding the whole of
  it, and a file whose whole waveform exceeds one message is shown a part at a time. The answer
  is `{"rate":100,"channels":n,"from":f,"to":t,"peaks":"<base64>"}`, the peaks of bins `f` to
  before `t` as above; `t` is `to`, or the number of bins of the media where `to` is beyond it.
  A `from` at or beyond the last bin is `-32602`, `data: {"reason":"range","bins":n}`; bins
  whose peaks exceed one message are `-32002`, reason `too_large`; media longer than 1000 hours
  is `-32002`, reason `too_large`. A cached waveform of the whole file answers the bins without
  chunks. Where a chunk of the bins is not cached, the answer is `{"pending":true}`, a job makes
  the chunks that no job makes already, in order, and each chunk that is done is told by
  `media.waveform` with the params asked for and the bins of the chunk, `"from"` and `"to"`;
  ask again after it. The answer comes once every chunk of the bins is there. Bins of a chunk
  read after a seek are those of the whole waveform wherever the decoder places samples exactly
  after a seek (PCM, and the codecs whose timestamps are exact); a container whose timestamps
  are rounded (Matroska's milliseconds) may shift a chunk by a fraction of a millisecond.
- **Background work.** An uncached waveform returns `{"pending":true}` and runs on a separate
  single-worker queue, leaving the thumbnail queue available. Repeated requests for the same
  pending source share the job. Completion sends `media.waveform` with `{"media":"m1"}` (and
  the `stream`, `mix` or `remix` asked for, if one was) to all clients that said hello, provided the same source is still in the project. Query again
  after this notification to receive the data or a decode error; the notification does not
  assert success. An error is consumed by the next query, and a further query can retry (for
  example after an offline file is restored). Shutdown cancels queued jobs and stops decoding
  at the next audio block.
- **Caches.** PNG files live in `cache/thumbs/<media>-<digest12>-<frame>-<height>.png`;
  waveforms in `cache/waveforms/<media>-<digest12>.bin`, and that of a stream in
  `<media>-<digest12>-s<stream>.bin`; chunk `c` of a waveform in its name with `-part<c>`
  before `.bin` (`<media>-<digest12>-s1-part7.bin`), in the same format. The digest is the existing imported
  identity, not a newly computed hash. Punctuation in media ids is percent-encoded in filenames.
  Files are replaced atomically. Malformed caches are rebuilt; a cache that cannot be written
  does not prevent a computed answer. Valid caches can be read while the source is offline,
  including after restart. A redirected cache directory or a file symlink is not read through.
  Waveform files start with `CWAV1`, a little-endian u16 channel count, then the peak bytes.
- **Size limits.** Thumbnail width must not exceed 16384 pixels (`-32602`). Encoded answers
  must fit the 16 MiB protocol line limit, leaving 1024 bytes for JSON; an oversized waveform
  or PNG returns `-32002`, reason `too_large`. Waveform size is checked before allocation;
  PNG size is checked before base64 response encoding.

### Thumbnails of the Color page

**`timeline.thumbnail`** `{"timeline": "t1", "frame": 0, "clip"?: "c1", "height"?: 90}` gives a
small picture of a frame of a timeline as it is graded: the thumbnails of the Color page "always
show the media as it's currently graded" (p. 3026), where `media.thumbnail` gives a frame of
media as its file has it. It answers `{"width", "height", "png": "<base64>", "frame"}`, as
`media.thumbnail` does: an upright PNG of R'G'B'A of 8 bits, opaque, `height` pixels high (1 to
270, 90 where left out; no higher than the timeline), as wide as the timeline's aspect makes it.

- The frame is drawn off screen as `view.sample` and `scopes.statistics` of a timeline and frame
  draw theirs (its pictures from the original media, through their input transforms, graded,
  and through the output transform; no subtitles), at twice the height asked for (or the
  timeline's height, where that is less, its grades' neighbourhoods and titles scaled with it),
  and made `height` high by the mean of the pixels; its values, the output signal, kept to 0..1.
- With **`clip`**, the layer of that clip alone, fitted to the frame and opaque, by its own
  grades (its group's pre-clip grade, its own, its group's post-clip grade) and not the
  timeline's: the clip's picture as it is graded, whatever its place on the canvas, and on a
  track that is off too (the thumbnail timeline shows every clip); only that clip's picture is
  read. A clip that is itself off is not seen. Without it, the whole frame as an export draws it.
- It changes nothing and works in a headless engine. `-32602` for params that are not the
  method's, with `data` `{"reason": "timeline"}` for a timeline that is not there, `{"reason":
  "clip"}` for a clip that is not seen at the frame, and `{"reason": "height"}` for a height out
  of its range; `-32004` with `{"reason": "draw"}` where the card could not draw it.

## Proxies

Media whose picture is slow to seek in gets a **proxy**: a copy of its picture whose every frame
is a key frame, so that any frame is decoded alone, in a few milliseconds. Scrubbing it shows the
frame itself at once, and playing it backward shows every frame. The engine makes proxies by
itself; a client only sees them, and may turn their use off (`transport.proxies`).

- **Which media.** A picture of long groups of frames (a key frame, then frames decoded from it)
  that also has more than 1080 rows, more than 8 bits, HEVC or AV1, or B-frames: what cameras and
  phones record. Not media whose every frame is a key frame (ProRes, DNxHR, MJPEG, H.264 or HEVC
  of intra frames only), and not H.264 of 8 bits up to 1080p without B-frames. The engine tells
  from the first 64 packets of the picture.
- **When.** After any transaction that adds media (including `media.import` and redo),
  for the media it added, and when the engine starts, for
  every media item of the project that has no proxy, has one made from another file
  (`digest_of_source` is not the digest of its `identity`), or has one whose file is gone (so a
  proxy that a client took away with `set_proxy` comes back at the next start). One is made at a
  time, at a low priority of the system. Only an engine that is not `--headless` makes them (it
  has the transport that reads them): media taken in by a headless engine gets its proxy when
  the desktop's engine opens the project. Media of the same file as other media (the same
  digest, and the same facts: the digest reads only the size and the first and last 64 KiB) is
  given that media's proxy, which is not made twice.
- **What.** HEVC of intra frames only, made by NVENC (on an NVIDIA card; else ProRes 422 Proxy),
  at most 1920 pixels on its long edge, its shape kept; every frame of the media, with its
  timestamp, so that frame `n` of the proxy is frame `n` of the media (the frames of the proxy
  are numbered at the rate of the media, whatever its container says); no sound (the sound is
  always read from the media). Before it is set, it is checked: its first and last 8 frames are
  numbered as those of the media, it has as many frames as the media where the media's index
  says how many (MP4 and QuickTime, not of fragments), and its frames are key frames. A frame of
  the media that comes late (a phone that drops one) leaves a number that no frame has, in the
  media and in the proxy alike, and the frame before it is shown there: such media has fewer
  frames than its duration has numbers. It is written to
  `<project>/cache/proxies/<media id>-<12 hex digits of the digest>.mov`, as `….mov.part` until
  it is whole. Making a proxy takes a fraction of the time the media lasts (some 2 s for 10 s of
  4K HEVC on an RTX 4080).
- **Set on the media** as `proxy` (`project.json`, below) by a change of the **engine** itself: a
  `project.changed` with `by` and `made_by` `"engine"`, and `done` one `set_proxy` (the file of a
  proxy that it takes the place of, beside it in `cache/proxies` and had by no other media, is
  deleted). It is **no step of the history**: an undo never takes it back, and it never lets go of
  what could be redone. A client may set or take away a proxy too, with `set_proxy` in a
  transaction, which is undone as any other.
- **What it is at** is told to every connection that said hello in `media.proxy` (below):
  `queued` once the media is found to need one, `running` as it is made (with `progress` from 0 to
  1, at most once a second), then `done`, or `failed` with a `message`. The proxy of media that is
  **removed** is not made: the one being made is stopped, its `.part` deleted, and it is told
  `failed` with the message that the media was removed; and so is the one being made when the
  engine ends (without a notification), to be made again by the next engine. An `ffmpeg` that
  writes no frame for 60 s is stopped, and its proxy `failed`. On Windows the `ffmpeg` of an
  engine that is killed ends with it (a job object of the system); elsewhere it ends once it is
  done.
- **What could not be made** by any encoder (each failed, or made a proxy that is not numbered as
  the media) is remembered by the digest of the file in `cache/proxies/failed.json`, and not tried
  again, at an import or a start (it is told `failed`, with the message that it failed before),
  until a client asks for it with **`media.make_proxy`** `{"media": "m1"}`: that forgets the
  failure and makes the proxy again if the media needs one (answered `{}` at once; what comes of
  it is told in `media.proxy`). Media not in the project is refused (`-32602`, `reason:
  "missing"`), and that is checked first; an engine that makes no proxies answers `-32601`
  for media that is there. Deleting `failed.json` forgets
  every failure, at the next start. A failure that is not the file's (the engine ended, the media
  was removed, no `ffmpeg`, a file that cannot be read, an `ffmpeg` that wrote nothing for 60 s,
  or one whose `ffmpeg` said that the disk is full or that a file may not be written: "no space
  left", "not enough space", "disk full", "disk quota", "permission denied", "access is denied",
  "read-only file system", "error opening output", "could not open file") is not remembered.
- **The cache.** When the engine starts, the files of `cache/proxies` that no media of the project
  names (the proxies of media removed since; the history is not kept from one engine to the next,
  so nothing could bring them back) are deleted, and so are `.part` files that an engine that was
  killed left. A media item that is removed keeps its proxy file until then, so that an undo has
  it back.
- **The file of the media.** A proxy is made only from a file whose identity is still that of
  the media; one that was changed since it was taken in fails ("the file of the media is not the
  one that was taken in").
- **Camera raw.** Media that a plugin of camera raw read when it was taken in (`read_by`), and
  that its plugin reads now, always gets a proxy (developing it is the slow part); `ffmpeg`
  cannot read its file, so the engine develops its frames through the plugin, at the smallest
  tier that covers the size of the proxy, in words of 16 bits, and writes them to the input of
  the same `ffmpeg`, which scales them and encodes them by the same recipes (in BT.709 of video
  range, tagged so), through the same queue, permit and `media.proxy`. It is developed with the
  settings in force at the level of the media (what the media sets over what the project sets for
  its source; not what a clip sets), whose key (the first 12 hex digits of the SHA-256 of their
  JSON) ends its name: `<media id>-<12 hex digits of the digest>-r<key>.mov`. When those
  settings change, the proxy is no longer read (playback reads the media itself) and is made
  again, fresh; one being made is made again from its start; a proxy of the same key that is
  still there is taken again once it is checked. Its frames are numbered from 0 at the rate of the
  media, as many as the clip has. Media of camera raw whose plugin cannot be used gets none. An
  export never reads a proxy: it develops camera raw at the whole size with the settings of each
  clip.
- **A proxy that cannot be read**: one whose file is gone, or that cannot be opened, is let go for
  the media itself when it is loaded; one whose frames cannot be decoded (a damaged file) is let
  go for the media itself at once, from the frame at the playhead, playing on if it played, and
  its file is deleted. Either is made again, and read as soon as it is made (see The transport).
  A proxy that could not be read is not read again until it is made again.

## The project as it is written

`project.json` is the project as `project.get` gives it (`crates/model/src/project.rs`). A media
item may have `proxy`, which is left out when it has none:

```json
"proxy": {"path": "C:\\p\\cache\\proxies\\m1-0eb91568ee7d.mov", "width": 1920, "height": 1080,
          "codec": "hevc", "digest_of_source": "0eb91568ee7df39f…"}
```

`path` is a file of the engine's own (see Security): `<id>-<12 hex digits>.mov` directly in
`<project>/cache/proxies`; `width` and `height` as stored; `codec` as ffprobe names it
(`hevc`, `prores`); `digest_of_source` the `identity.digest` of the media it was made from. A
project written before proxies has none, and is read as it is. A proxy whose (absolute) `path` is
not of the engine's own is taken away as the project is read (logged `proxy_dropped`), and the
rest of the project is read as it is. So is a proxy whose `path` is not absolute: it is taken
away before the project is checked, so the project is read without it and the engine starts.
(Such a proxy in an operation, `set_proxy` or `add_media`, is still refused as `not_absolute`.)

### Schema 6

The top level is `{schema: 6, next_id, bins: [...], media: [...], timelines: [...], groups: [...], color: {...}}`,
with `photos: [...]` and `albums: [...]` where the project has any (see Photos below).
Schema 3 differs from schema 2 by the grades (see Grades below) and by colour management: the
project's `color` and each media item's `color_override` (see Colour management below). Schema 4
adds the sound of the Fairlight page (see Sound below). Schema 5 lets the settings of a clip's
`transform` have keys, and adds a clip's `crop` and `composite`; a project of schema 4 has
neither, and is read with no crop and the normal composite mode, its picture as it was.
Schema 6 adds the photos of the Photo page and their albums; each list is written only where it
is not empty, and may be left out, as none. So a project without photos is written as it was in
schema 5 but for `schema`, and a project of schema 5 is read with no photos and no albums; one
of schema 5 that has `photos` or `albums` already is refused, as a project of an earlier schema
with a field of a later one is.
A schema 1, 2, 3, 4 or 5 project is upgraded on open, a schema at a time (1→2→3→4→5→6); its
original bytes are kept once in `project.schema1.json`, `project.schema2.json`,
`project.schema3.json`, `project.schema4.json` or `project.schema5.json`.
Unknown fields are refused. `project.get` and `project.changed` are the source of truth for
clients; a client must not write `project.json` itself.
`project.json` is the project as it was last written whole. The engine keeps each revision
after it as a record at the end of `project.journal` beside it (the `done` and `next_id` of
`project.changed`, flushed at most every 500 ms), and writes `project.json` again only as it
ends, once the journal holds more than 64 MiB or 50 000 records, and once nothing has changed
for 5 minutes; the journal then begins again. Opening a project reads `project.json` and does
the whole records of the journal to it: a record at the end that was not written whole is
dropped, and a journal of another `project.json` is not read. So a program that reads
`project.json` alone, without the engine, may read a project that is older than the one that
the engine opens; a copy of a project is both files.
Within schema 6 a timeline may have `start_timecode` and `markers`, a clip `name` and `markers`,
and the facts of media `timecode` and `reel` (see Markers, timecode and names below): each is
written only where it is there, so a project without them is written as it was, and a project
of schema 5 that has one is refused, as one with `photos` is.

- A bin is `{id, name, parent}` (`parent: null` for the root). Bins cannot contain themselves,
  and a nonempty bin cannot be removed. Media adds `name`, nullable `bin`, `mark_in` and
  `mark_out`; marks use the media duration's time scale. The range marked is half open:
  `mark_in` is the start of its first frame and `mark_out` the start of the frame after its Out
  frame, so that the Out frame is in it, as DaVinci Resolve's Out point is the last frame of
  the range (Reference Manual 20, pp. 760, 824). A client that marks frame `n` as the Out keeps
  the start of `n + 1`, and shows the Out as frame `n`. Nullable fields (`parent`, `bin`, the
  marks, a clip's `link`) must be written, as `null` if there is none; of media, only `proxy`
  and `color_override` may be left out, and `facts.video` / `facts.audio` may be `null` or left
  out.
- A timeline is `{id, name, rate: {num, den}, width, height, sample_rate, tracks, grade}`. Width and
  height are even integers, 16–16384; sample rate is 44100, 48000 or 96000. Frames are integers
  at the timeline rate. Video tracks stack in list order, the first at the bottom. It has
  `start_timecode` where it does not start at `00:00:00:00`, and `markers` where it has any
  (see Markers, timecode and names).
- Every track has `id`, `kind`, `name`, `enabled`, `locked`. Video/audio tracks additionally
  have both `clips` and `transitions`; subtitle tracks instead have both `language` and `cues`.
  Fields of another track kind are refused, even empty arrays. Track ids are unique within a timeline.
  A timeline shows one subtitle track at a time, as DaVinci Resolve does: at most one of its
  subtitle tracks is `enabled` (shown in the timeline monitor). A project with two is refused
  when it is read, and so is an operation that would make two (`subtitle_shown`, below).
- A clip is `{id, start, length, source, enabled, speed, reverse, link, transform, crop,
  composite, gain_db, pan, fade_in, fade_out, grade, group}`, and `retime`, `retime_process`,
  `fusion`, `stabilize`, `name` and `markers` where it has them (below; the last two under
  Markers, timecode and names). `grade` is the clip's graph and `group` a group id or `null`
  (see Grades). `start >= 0`, `length > 0`; same-track clips cannot overlap.
  `speed: {num, den}` is a positive rational from 1/100 to 100; direction is the separate `reverse`
  flag. `link` is a group id or `null`. Time conversion uses integer ticks, rounded down, so a
  cut need not be an exact sample boundary for arbitrary source time bases.
- A clip whose speed changes on the way has `retime: {points: [{frame, speed: {num, den}}, ...]}`
  as well, its speed points (Retime Controls, pp. 1070–1082); a clip of one speed has no `retime`
  at all, and is written as it was. A speed point is at a frame of the clip, counted from its
  first, and gives the speed of the segment that begins there and lasts to the next point or to
  the end of the clip: above 0 forward, below 0 backward (`num` is signed), `0/1` a freeze; a
  speed that plays is from 1/100 to 100 either way. The first point is at frame 0, the frames
  rise strictly, each is before the end of the clip, and there are 1024 at the most
  (`out_of_range`, `retime`); the denominators have a least common multiple of 32 bits
  (`retime_unit`). The segments are one path through the source without a jump: each goes on
  from where the one before it stopped. `source.in` is the lowest place of that path within the
  clip. A frame of a segment that goes forward, or of a freeze, shows the place where the frame
  begins, and one of a segment that goes backward the place where it ends, so a clip that plays
  backward all the way shows what `reverse` shows. Beside speed points `speed` is `1/1` and
  `reverse` is false (`retime_speed`), and speed points of one speed are not kept
  (`retime_constant`): `set_retime` writes them as `speed` and `reverse`. Only a clip of media
  that lasts has them, not a title, a colour or a still (`retime_source`). The picture reads its
  source along the path, and so does the sound: each segment that plays sounds as a clip of its
  speed and direction does (its pitch goes with the speed, or is kept where the clip has
  `pitch_correction`; a segment that goes backward is read backward), and a freeze is silent.
  A sample of the timeline is of the segment that it begins in, and what the samples read has
  no jump at a speed point: the sound is laid on the samples from the frame at which the path
  is lowest, so that speed points of one speed read the samples that `speed` and `reverse`
  read. What is of the clip as a whole is not started again at a speed point: its fades rise
  from its first sample and fall to its last, its `eq` and `effects` run through the whole of
  it (through the silence of a freeze too), and the keys of `gain_db` and `pan`, which are at
  times of the source, are read at the time that the path is at, which rises, stands still in
  a freeze, or falls. There is no fade about a speed point, as there is none at a cut between
  two clips: where the sound is resampled it is continuous there, and where its pitch is kept
  or moved (`pitch_correction`, `pitch`) each segment is stretched on its own.
  The edits of the Retime Controls change them (see Edits): `add_speed_point`,
  `set_segment_speed`, `freeze_frame`, `reverse_segment`, `clear_speed_point`, `reset_speed`,
  and `set_speed_points`, which sets them whole as a drag of a speed point does.
  `crates/model/tests/data/retime.json` holds clips with speed points and what the engine reads
  of them (the tick at each frame, what is shown, the frame that shows a tick, the curves, the
  frames of keys, the pieces of sound and the samples they read, a head trimmed and a tail
  moved), for a client to check its copy against (`desktop/src/studio/retime.ts`,
  `src/columbina/video/retime.py`).
- A clip may have `retime_process: "frame_blend"` as well, its Retime Process (Retime and
  Scaling of the Inspector, pp. 1081–1082): what it shows at a frame whose place in its media
  lies between two pictures, as at every second frame of a clip at half its speed, or where
  the media has another rate of frames than the timeline. Without it the clip shows the one
  picture that the place is in, which is `"nearest"`; that is never written, so a clip that
  shows one picture is written as it always was, and `set_clip` of `"nearest"` takes the field
  away. With `"frame_blend"` it shows that picture mixed with the one after it, `(1 − w)` of
  the first and `w` of the second, `w` being how far from the one to the other the place lies
  (see Grades in the picture); a frame whose place is where a picture begins shows that
  picture alone, exactly as `"nearest"` does, and so does every frame of a freeze. With
  `retime_process: "optical_flow"` (Optical Flow) it shows the same two pictures at the same
  frames by the same `w`, each first moved along the motion between them to where it would be
  at the place, so that what moves is shown once, between where it was and where it goes, and
  not twice; where the motion of a point cannot be followed the two are mixed there as
  `"frame_blend"` mixes them, and where the frame lies on a picture, or in a freeze, it shows
  that picture alone. It is of a clip at one speed and of a clip with speed points alike,
  forward and backward. Any clip takes either, as any clip takes a `speed`: on a title, a
  colour, a still and a clip of sound it is kept as it was set and says nothing. Any other
  word is refused.
- A clip of a track of picture may have `fusion` as well, its composition: the graph of
  nodes that makes its picture, as the Fusion page builds one for a clip (see Compositions).
  It is written only on a clip that has one, so a clip without it is written as it always
  was; `set_fusion` gives a clip one or takes it away, and the operations of Compositions
  change its nodes, its links and the keys of its settings. A clip of sound has none.
- A clip of a track of picture may have `stabilize` as well, its stabilizer (Stabilization of
  the Inspector of the Edit and Cut pages): its Method, its controls and what its analysis
  measured (see The stabilizer). It is written only on a clip that has one, so a clip without
  it is written as it always was; `set_stabilize` gives a clip one, puts another in its place
  or takes it away, `set_stabilize_settings` sets some of its controls and keeps its analysis,
  and `track.stabilize` measures the clip and writes its analysis. A clip of sound has none
  (`wrong_track`, `what` `stabilize`).
- A stored `source` is `{kind:"media", media, in:{ticks,scale}}`,
  `{kind:"color", color:"#rrggbbaa"}`, `{kind:"title", text, style}`, or
  `{kind:"nested", timeline, track, in:{ticks,scale}}`: a track of another timeline of the
  project, from a place in that timeline (`in`, from its first frame, in ticks of the frames
  of that timeline in 1024 parts: `scale` is its `rate.num * 1024`, so that each of its frames
  is `rate.den * 1024` ticks, and else `scale` with `media_scale` the one asked). When the
  rate of that timeline is changed (`set_timeline`), the `in` and the markers of every clip
  cut from it are counted in the scale of the new rate in the same operation, at the same
  frames of it, whose clips keep theirs (a place between two frames is rounded down to a
  tick); a rate with no such scale is refused while a clip is cut from it (`out_of_range`,
  `rate`). The timeline and its track are there (`missing`); the track is of the kind of the
  track of the clip (`wrong_track`, `what` `clip of a video track` or `clip of an audio
  track`); the clip shows nothing from before the first frame of that timeline
  (`out_of_range`, `source_in`), and may go on past its end; and that timeline does not show
  the timeline of the clip, itself or through others (`nested`). A timeline or a track that
  such a clip is cut from is not removed (`in_use`, `what` `timeline` or `track`, `by` the
  clip). `set_clip` gives such a clip another `source` of the same `timeline`: another track
  of it, or another place. Only a clip that is one is written so; a project without one is
  written as before. Such a clip of picture shows what its track shows, as a compound clip
  does: its frame shows the frame of that timeline that its place falls in (from `in`, at its
  speed or along its speed points, rounded down to a frame), where the layers of the track are
  each of a clip of that timeline with all of its own (input colour space, RAW settings and
  tier, grades, transform, crop, composition, stabilizer, fades, speed) and the transitions of
  the track, put together on a picture of that timeline's width and height, black where the
  track holds nothing, is off, or lies more than 8 timelines deep; that picture is then graded,
  composed, stabilized, transformed, cropped and laid by the clip's own settings, as a picture
  of media is. The grades inside are those of the clips of that timeline, at its frame, with no
  timeline grade of it; one picture of that timeline is shown at a frame, whatever the clip's
  Retime Process. Such a clip of sound plays the clips of its track over what it reads of that
  timeline, each with all of its own (media, speed, pan, gain, fades, channels, equalizer and
  effects) and the crossfades of that track, with the clip's own gain, fades and crossfades on
  top; the mute, solo, fader and buses of that timeline are not heard. Not yet: a clip of sound
  of another speed than its own, reversed or with speed points, or cut from a timeline of
  another rate of samples, plays nothing, and a clip with speed points inside one is told of
  as not playable; the equalizer, effects and channels of the clip itself are not applied to
  what it plays; such a clip is not tracked, and its keys count its own frames. It is
  exchanged flattened, and in FCPXML as a multicam clip (`timeline.export`, `timeline.import`).
- A timeline that is a multicam clip carries `multicam: {angles: [{name, video?, audio?}, ...],
  sync: "timecode"|"in"|"out"|"sound", bin}`: its angles in the order that they are shown, each
  a name of 1–255 characters and the id of its track of picture, of sound, or both, of that
  timeline (`missing`, `wrong_kind`; no track is the track of two angles, `taken`; from 1 to 64
  angles, `out_of_range` `angles`, `angle` for one with no track, `angle_name`); how they were
  synced when it was made; and the bin of the media pool that it is kept in, or `null` at the
  root (`missing`). It is written only on a timeline that is one. One level only: a `nested`
  clip is cut from a track of a multicam clip and of no other timeline, and the tracks of a
  multicam clip hold no `nested` clip (`one_level`, `timeline` the plain timeline or the
  multicam clip). The track of an angle is not removed while the table names it (`in_use`,
  `by` the multicam clip), nor a bin that keeps one (`not_empty`, `holds` the multicam clip).
  `set_timeline` with `multicam` sets the table of a timeline that is one: angles renamed,
  ordered, or taken out (then their tracks may go), and its bin (`out_of_range` `multicam` on
  a timeline that is not one).
- Making a multicam clip (`multicam.create`): the media are laid on one clock, the earliest at
  frame 0 of the new timeline, at the rate of the first that moves (else that of the first
  timeline). `timecode` lays each by the timecode of its first frame, or the time reference of
  a file of sound alone; `in` and `out` by its mark, so that the marks meet; `sound` by the
  shape of its sound (read by a job, see Sync by sound as a job), each pair judged and the
  surest joined.
  Each laid media is an angle, named in order (`Angle 1`), by the `angle` or `camera` of its
  slate, or by its name; it has a track of picture `V<n>` if it moves and one of sound `A<n>` if
  it has sound, its clip starting at the first frame at or after where it was laid, with less
  than a frame passed over in its source. With `timecode` the timeline starts at the timecode
  of the earliest, else at one hour. Media that cannot be laid is listed in `unsynced` with
  `reason`: `no_timecode`, `no_mark`, `no_audio`, `cannot_read`, `no_overlap`,
  `low_confidence` or `silent`; where none can, the call is refused (`unsynced`). With
  `same_camera` (Detect clips from same camera, each rule `true` or `false`), the media of one
  camera share an angle, one after another on its tracks: those of one reel, of one `camera` of
  their slate, or of one folder, codec, size and rate that do not run together; without it,
  each media is an angle of its own. Not yet: the clips of an angle are not linked inside.
  `alignments` says where each media laid starts, from the earliest (`offset` in flicks,
  705600000 a second), and how surely it was joined (`confidence`, 0 to 1; 1 for the one the
  others are laid about, and by timecode or marks).
- Sync by sound as a job (`multicam.create` by `sound`, `timeline.auto_align` and
  `media.auto_sync_audio` by `waveform`): the params are checked against the project as it is,
  and the call answers `{"job": "sync-<n>"}` at once; the sound of each media is read, mixed to
  one channel at 8000 samples a second, on a thread of its own. Every connection is told
  `sync.analysis`: `{job, state: "running", read, files, matched, pairs, done, total}` at most 4
  times a second (files whose sound was read of all of them, pairs matched of all, seconds of
  sound read of all), and once how it ended: `{job, state: "done", method, ...}` with what the
  method answers when it is not a job, made in one transaction at the end (one step to undo);
  `{job, state: "failed", method?, message, reason?, refused?, unsynced?}` where none could be
  synced (`reason` `unsynced`) or the transaction was refused (`refused`, as an error of
  `transaction.apply`: `stale_revision` where the project changed meanwhile and `revision` was
  given); or `{job, state: "cancelled"}`. `sync.cancel {job}` stops one between two parts of a
  file or two pairs: it ends `cancelled` and nothing is made; a job that is not running (it
  ended, or is making what it found) is `-32001` `{"reason": "missing", "job"}`. At most 2 run
  at once; a third is `-32001` `{"reason": "busy"}`. The features of the sound of each media
  are kept in the project's `cache/sync`, named by its id and identity as its waveform is: a
  second sync of it reads none of its sound but short windows (at most 24 of 2 s for a pair
  that matched) that measure the pair to the sample.
- Auto Align Clips (`timeline.auto_align`, Reference Manual 20, pp. 809–810): 2 to 64 clips of
  the timeline, at most one on a track (`same_track`), are aligned to the one whose track comes
  first in the timeline's list of tracks (`reference`): `timecode` by the timecode of the
  source of each (that of its media at the clip's In), `waveform` by the sound of its media.
  Each other clip is moved by whole frames (`move`, its linked clips with it, nothing
  overwritten: `no_room` refuses the whole) so that it runs in step with the reference; one
  whose linked clip was moved already, or is the reference, is not moved twice. A clip that
  cannot be aligned stays where it is and is listed in `unsynced` with `reason`: `not_media`
  (a title, a colour, a nested clip), `retimed` (a speed other than 100% or speed points),
  `no_timecode`, `no_audio`, `cannot_read`, `no_overlap` (it shares no time or sound with the
  reference where it would be moved), `low_confidence` or `silent`. Where the reference itself
  has no timecode, or no clip can be aligned, the call (or the job) is refused with `unsynced`.
  `aligned` lists each clip moved and by how many frames (`delta`).
- Auto Sync Audio (`media.auto_sync_audio`, pp. 438–443): of the media given, those with
  moving pictures are synced with those of sound alone (recordings), each picture with the
  recording that overlaps it most by `timecode` (the timecode of the picture, the time
  reference of a Broadcast Wave file) or that its sound matches surest by `waveform`. Each
  synced picture becomes a synced clip: a timeline at the rate and size of the picture, named
  as it, with `multicam` of one angle (named as the picture) whose `video` is the picture on
  `V1` from frame 0 and whose `audio` is the recording, laid where it was found, what of it
  starts before the picture passed over; kept in `bin`, else the picture's own bin. With
  `append` (the default, Retain embedded audio) the picture's own sound is kept on a track of
  its own as a second angle of sound alone (named `<name> camera`), so a clip of the synced
  clip may switch its sound to it; with `replace` it is left out. The media are not changed.
  Media not synced is listed in `unsynced`: `no_timecode`, `no_audio` (a picture without sound,
  by waveform), `no_match` (no recording overlaps it, or none matched), `low_confidence`,
  `silent` or `cannot_read`; recordings that no picture took are not listed. Without a
  picture or a recording among the media the call is refused (`media`); where none is synced,
  the call (or the job) is refused with `unsynced`. Not done (Resolve does): channels chosen
  for the match (Use channel number), several recordings joined to one picture, the picture's
  own sound replaced inside its media (here a synced clip is made beside it), the offset
  nudged by tenths of a frame, and the Synced Audio column of the media pool.
  Title style is `{font, size, color, x, y, align}`: size 1–4096 in timeline pixels; `x`/`y`
  place the anchor as shares of the picture (0 at the left or top edge, 1 at the right or
  bottom), any finite number (outside 0…1 the anchor is off the picture); align
  `left|center|right` says which side of the text the anchor is on. Title text may be empty and
  is at most 1000 characters. Each of `size`, `x` and `y` is a number, or
  `{"keys": [{frame, value, interp}, ...]}` as the settings of `transform` are (below): the
  keys count the frames of the title from its first, 0 (see Frames of keys), their frames
  rise strictly, and each value is within the setting's range (`out_of_range` with `what`
  `size` or `position`). A size need not be a whole number: between two keys it seldom is, and
  the letters are drawn at the size of the frame. A setting with no keys is written as a
  number, a whole size without a fraction (`96`), so a project whose titles have no keys reads
  and writes as it did. `set_clip` with a `source` puts the style whole, keys and all;
  `set_clip_keys` and `splice_clip_keys` set one of the three, by `title.size`, `title.x` or
  `title.y`. `font`, `color` and `align` take no keys.
- A title style may also have, each written only where it is there (so a title without them
  reads, writes and draws exactly as before):
  - `stroke: {color, width}`: an outline about the letters, `width` timeline pixels beyond
    their edges, 0–256 (`out_of_range`, `what` `stroke`).
  - `shadow: {color, x, y, blur}`: the letters and their stroke again under them, as opaque as
    they are drawn, times the alpha of `color`, moved `x` right and `y` down (each −1024…1024
    timeline pixels) and blurred by a Gaussian whose standard deviation is `blur` timeline
    pixels, 0–256 (`out_of_range`, `what` `shadow`).
  - `background: {color, padding, radius}`: a box behind the block of all the lines (as wide as
    the widest, as high as all of them), `padding` timeline pixels beyond it on every side,
    0–1024, its corners rounded by `radius`, 0–512 and at most half its width and height
    (`out_of_range`, `what` `background`).
  - `spans: [{from, to, color?, scale?, bold?, italic?, font?}, ...]`: runs of the text, by
    indices of Unicode scalar values (characters, not bytes) of `text`, `from < to ≤` its
    length, in order and not overlapping, at most 256. Each field given takes the place of the
    title's for those characters: `color`, `scale` (the size as a share of the title's,
    0.1–10; a line is as high as its largest letters need), `bold`, `italic` (slanted by the
    engine where the font has no italic face; a font without a bold face draws regular) and
    `font` (a family, `""` for the engine's). Anything else is `out_of_range` with `what`
    `spans`, and so is a `set_clip` whose new `text` is shorter than a span reaches: the client
    sends the spans with the text. Spans take no keys; `bold` and `italic` are written only
    where true, the others only where given, and an empty list is left out.

  `width`, `x`, `y`, `blur`, `padding` and `radius` are each a number or keys, as `size` is
  (a number is written as a number, `4.0`), keyed by `set_clip_keys`/`splice_clip_keys` at
  `title.stroke.width`, `title.shadow.x`, `title.shadow.y`, `title.shadow.blur`,
  `title.background.padding` and `title.background.radius`; on a title that does not have that
  part the path is `missing` with `what` `setting` (`set_clip` gives the part first). Colours
  are as every colour (below). The title is drawn as box, shadow, stroke, letters; the stroke is
  round about every corner at any width, and the shadow may be moved by a fraction of a pixel.
- Colors accept exactly eight hexadecimal digits after `#`, with either letter case; returned
  operations and saved projects normalize them to lowercase `#rrggbbaa` (alpha last).
- `transform` is `{x,y,scale,rotation,opacity}`: offsets as shares of timeline width/height,
  scale in (0,16], clockwise degrees, opacity in [0,1]. Each of the five is a number, or
  `{"keys": [{frame, value, interp}, ...]}` as a setting of a grade is (see Grades): the keys are
  at the frames that the keys of the clip's grade count (see Frames of keys), their frames rise
  strictly and each value is within the setting's range. A setting with no keys is written as a
  number, so a project without keys reads and writes as it did. `set_clip` puts a transform
  whole, keys and all; `set_clip_keys` and `splice_clip_keys` set one setting.
- `crop` is `{left, right, top, bottom, softness}`: how much of the clip's picture is cut away at
  each side, as shares of its width (`left`, `right`) and of its height (`top`, `bottom`) from 0
  to 1, before it is placed by its `transform`; the picture stays where it is, and what is cut
  away shows the tracks below. `softness`, from 0 to 1, is the share of the picture's height
  over which each cut edge fades, inward from the cut (the unit is ours; DaVinci's Softness
  has none in the manual). Each of the five is a number or keys, as the settings of
  `transform` are, and is refused out of its range as `out_of_range` with `what` `crop`.
  It may be left out, as no crop. `composite` is the clip's composite mode, how its picture is
  laid over the tracks below it: one of the modes of a Layer Mixer (see Grades: `normal`,
  `add`, `multiply`, `screen`, `overlay`, ...), `normal` where it is left out. It takes no keys.
  Gain is −96…24 dB; pan is −1…1.
  Fades count timeline frames from the respective ends. A fade and transition at the same end
  are refused; clear the fade explicitly to replace it with a transition.
- A transition is `{id,kind,left,right,length,align}`. Kind is `dissolve|dip_black|dip_white`
  on video or `crossfade` on audio; alignment is `start|center|end`. Its clips must be adjacent
  on one track, have enough source handles and enough length beside their other transitions.
- A subtitle cue is `{id,start,length,text}`, with a nonnegative start and positive length;
  its text is not empty and at most 1000 characters. Cues cannot overlap on the same track. `language` is a short BCP 47 tag or an empty string.

Integers written into the project and edit frame/tick inputs stay within ±(2^53−1), so clients
using JavaScript preserve them exactly. See `crates/model/src/project.rs` for the complete
serialized types and `crates/model/src/ops.rs` for validation.

### Sound (schema 4)

What schema 4 adds (`crates/model/src/audio.rs`, `audio/fx.rs`, `audio/routing.rs`,
`audio/param.rs`). The engine always writes every field; each may be left out where a project or
an operation is read, and is read as its default (a new timeline's, as DaVinci Resolve makes it;
Reference Manual 20 pages in brackets). Levels in decibels of a fader, a send, a VCA and a boom
are at most +10; −100 or below is −∞.

- **Clip.** `gain_db` (−96…24) and `pan` (−1…1) are each a number, as before, or
  `{"keys": [{"at": {ticks, scale}, "value", "interp": "linear"|"ease_in"|"ease_out"}, ...]}`:
  at least one key, in strictly increasing time; `at` is a time of the clip's media from its
  start (it stays on its sound when the clip is trimmed or moved); before the first key the value
  is the first's, after the last the last's. A key that eases in is reached, and one that eases
  out left, with a slope of 0 (cubic Hermite); otherwise straight lines (p. 3838). Added:
  `audio_fade_in`, `audio_fade_out` (`null`, or `{length: {ticks, scale}, curve, skew}`; `null`
  is a straight fade over `fade_in`/`fade_out` frames; `curve`, `skew` ∈ [−1, 1]: rise
  `g(t') = (1−|c|)·t' + |c|·e(t')`, `t' = t^(2^−skew)`, `e = sin(πt'/2)` for c > 0 and
  `1 − cos(πt'/2)` for c < 0; a fade out is `g(1−t)`; the two together no longer than the clip),
  `eq` (4 bands, see below; off), `effects` (inserts, see below, any number, in order: they act
  after the clip's equalizer and before its volume, fades and pan, their latency made up so that
  the clip still sounds on its own samples; an effect of a clip has no sidechain and no lanes, and
  one that cannot work on the channels of the track, a Stereo Width on a mono track, is
  skipped), `pitch_correction` (false), `pitch` (`{semitones: −12…12 whole, cents: −100…100}`)
  and `channels`: `null` (the media's channels mixed to the track's as libav mixes them) or one
  `{source, remix?, enabled, mute, level_db}` per channel of its track (p. 3833); `source` is `null`
  (silence), `{stream, channel}` (a stream as libav/ffprobe number all streams of the file, and a
  channel of it in its own order) or a list of them, whose mean is played (a stereo pair made
  mono is `0.5·(L+R)`); a stream or channel that the media has not plays silence.
  Optional `remix: {channels, channel}` instead selects one output of the best audio stream's
  libav conversion: `channels` is 1–24 and `channel` is zero-based and less than that count.
  Its index uses libav's default order (SMPTE for 5.1), independently of the destination's
  order. A non-null `remix` requires `source` to be null, absent or empty; otherwise the map is
  refused. The conversion count is retained when another lane changes its source or level,
  so the unchanged lanes keep their original mixing gains. `enabled`, `mute` and `level_db`
  apply after conversion. Absent/null `remix` retains the original native-source semantics;
  absent values are omitted when saved. `level_db` is at most 24. A blade leaves no fade of sound at its cut (the first half has no `audio_fade_out`, the
  second no `audio_fade_in`); a blade or a trim shortens a fade of sound that the clip no longer
  holds, the one at the edge that moves first, exactly where a scale of 32 bits holds the new
  length and otherwise rounded down in its own scale.
- **Track of sound.** Beside `clips` and `transitions`: `format` (`mono|stereo|5.1|adaptive`,
  stereo), `channels` (as many as the format has; 1–24 for `adaptive`, which may not leave it
  out), `order` (`smpte|film`, of 5.1), `mute`, `solo`, `solo_safe`, `adc` (true),
  `automation_arm` (the Automation Arm, p. 3906: `false` not armed, `true` armed, `"safe"` or
  `"off"`, T16b; read also as `"armed"`, `"unarmed"`; anything else is refused; see Recording
  automation), `strip` (where it is left out, at unity, out to `B1` where the timeline has it,
  and to none where it has not) and `lanes`. A track of picture or subtitles
  has none of them (refused if given). `enabled: false` is Disable Track (not read, not heard);
  `mute` is the header's button (p. 3885): not heard nor rendered. A track is heard (and
  rendered) where it is on and not muted, its sound reaches a main output through outputs and
  sends that are on and buses that are not muted, and, while any track that is on or any bus is
  soloed, it is soloed, solo-safe or feeds a soloed bus. A track that is off solos nothing. The
  sound that drives a sidechain or a Ducker is taken before the mute and the fader of its track.
- **Strip** (of a track or a bus): `{trim_db (−20…20), invert, track_fx (null or a Ducker; a bus
  has none), order (a permutation of "fx", "dynamics", "eq"; that order), inserts (≤ 6),
  inserts_on (Effects In, true), dynamics, eq (6 bands), fader_db, pan, sends (≤ 10), outputs
  (≤ 10, each bus once), vcas}`. `pan` is `{on, x, y (−1…1), rotate (±180), spread (1…99, 99),
  divergence (0…100), lfe_db (−∞, −100), lfe_on, lfe_pre}`. A send is `{bus, on (true), pre (false: after
  the fader), level_db (0), pan}`; an output `{bus, on}`.
- **Effects.** An insert is `{id, on (true), effect}`; `id` (`fx1`, `fx2`, …) is unique in its strip
  and stays with it as it moves, and an insert of a strip added without one is given the next; `effect` is `{kind, ...settings}` of `gain`,
  `limiter` (with `sidechain`), `soft_clipper`, `stereo_width`, `de_esser`, `de_hummer`,
  `noise_reduction` (with a learned `profile` or `null`, and the `band` that it works on:
  `full` (default), `rumble` (below 250 Hz), `hiss` (above 4 kHz) or `rumble_and_hiss`, as its
  presets set it; it has no lane) or `pitch`. A Ducker is `{on, sources:
  [{"track": id} | {"bus": id}], amount_db (2.7), lookahead_ms (15), rise_ms (10), hold_ms (150),
  recovery_ms (750)}`. Dynamics is `{on, expander: {on, mode: expander|gate, ...}, compressor:
  {on, ..., sidechain: {on, listen, source}}, limiter: {on, ...}, makeup_db}`. An equalizer is
  `{on, bands: [{on, kind, freq, gain_db, q, slope, range}], gain_db}`; kinds
  `low_shelf|bell|high_shelf|high_pass|low_pass|notch`, ranges of the middle bands of a strip
  `low (20–200 Hz)|medium_low (100 Hz–1 kHz)|medium_high (500 Hz–5 kHz)|high (2–20 kHz)`. The
  defaults and ranges of every setting are in `crates/model/src/audio/fx.rs`; a setting out of its
  range is `out_of_range` naming what it is of.
- **Timeline.** Beside `grade`: `buses` (`[{id: "B1", name: "Bus 1", color, format: "stereo",
  strip, lanes}]`), `vcas`, `track_groups` and `audio`. A bus is `{id, name, color, format
  (mono|stereo|3.0|4.0|5.0|5.1|7.0|7.1), strip, mute, solo, solo_safe, automation_arm, lanes}`; its strip's outputs
  are the buses it feeds, and a bus that outputs to none is a main output. A VCA is `{id, name, fader_db,
  mute, solo, vcas, automation_arm, lanes}` (members name it in their strip's `vcas`; a VCA may be a member of
  another). `automation_arm` of a bus or a VCA is as a track's (armed, it is recorded under
  Touch Off, p. 3906; `"safe"`, `"off"`); `false` where it is left out, and so left out where
  it is `false`. A track group is `{id, name, color, members (tracks of sound), linked
  (editing|fader|solo|mute|sends|panning|automation; all), active (true), all_tracks (false)}`.
  At most one group has `all_tracks: true`; it dynamically includes every audio track, including
  tracks added later, regardless of its stored members. `audio.groups_bypassed` (false) suspends
  Editing, mixer and automation group following without changing any group's `active` or `linked`.
  Both flags default to false when absent and are serialized as booleans; the schema version
  stays unchanged. Removing a group never removes its tracks. `audio` is
  `{monitor ("B1"), meter (ppm|vu|custom), custom_meter, prefader_metering (false), loudness:
  {standard (ebu_r128), target (−23, −36…−10), scale (ebu9), relative (true), lock_to_transport
  (true)}, exclusive_solo (false), follows_edit (true; see Edits), groups_bypassed (false), record: {mode, touch, on_stop,
  categories, preview, active_range}}`. At most 64 buses and 64 VCAs; no path of buses longer
  than 6, nor chain of VCAs; no loop through outputs, sends, sidechains and duckers.
- **Lane** (automation of a track, bus or VCA, by the path of its setting): `{points: [{at:
  {ticks, scale}, value}], kind: continuous|switch, scale: linear|log}`, points in time order,
  all of one scale and within 0…2^53−1 ticks (two may share a time: the later holds from it),
  times of the timeline; straight lines between points (worked out in ticks), a switch holds;
  before the first and after the last, their values. `scale` is what a continuous lane goes
  straight on (the decision of T14's review, C-A7): `log` for a frequency (a path whose last part
  is `freq` or ends in `frequency_hz`) and a Q (`q`), where the value at a share `s` of the way
  from `a` to `b` is `exp(ln a + (ln b − ln a)·s)` (100 Hz to 10 kHz passes 1 kHz half way), and
  `linear` for everything else (decibels are straight in decibels, a pan in its units). It is set
  by the path: a lane read or set without it is given the one of its path, the engine always
  writes it, and one given another is refused. The path of a lane is the path of the field of the
  strip that it automates, and its kind is that of the field: a number is continuous, a boolean a
  switch. Paths: `fader_db`, `trim_db`, `mute`, `invert`, `pan.<x|y|divergence>`, `eq.on`,
  `eq.gain_db`, `eq.<band from 0>.<on|freq|gain_db|q>`, `dynamics.<…>` as Dynamics is written
  (`dynamics.compressor.threshold_db`, `dynamics.compressor.sidechain.on`, `dynamics.makeup_db`),
  `track_fx.<…>` of a track with a Ducker (`track_fx.amount_db`, `track_fx.on`),
  `send.<bus id>.<level_db|on|pan.x|pan.y>`, `output.<bus id>.on`, and
  `insert.<insert id>.<on|setting>` (`insert.fx1.ceiling_db`). A VCA has `fader_db` and `mute`.
  No other field has a lane: a kind, a mode, a source or any `listen` (only heard while one
  listens) is refused as `out_of_range: lane`; a whole number (`eq.<band>.slope`, the
  `semitones` of a Pitch) as `out_of_range: lane_integer`; and what the graph does not move as a
  lane would, as `out_of_range: lane_not_wired`: Effects In (`inserts_on`), the pan's `on`,
  `rotate`, `spread`, `lfe_db`, `lfe_on` and `lfe_pre`, a send's `pre` and the rest of its pan, and
  the Lookahead of a Ducker (`track_fx.lookahead_ms`, the latency of the graph). A Pitch has lanes
  of its `cents`, `dry_wet` and `on`, which act on the sound that leaves it (read its latency
  later); its `semitones` move in whole steps and have none. With Effects In off, a lane of the switch of an insert
  (`insert.<id>.on`) turns no insert on. A lane keeps to the range of its setting: each of its
  values is one that the setting may be set to while the rest of the strip is as it is (a fader at
  most +10 dB, a pan −1…1, a frequency within its band, above 0 on a scale of logarithms), and a
  switch is 0 or 1; a lane of a setting that the strip has not, of another kind or scale, or out
  of that range is refused as `out_of_range: lane`. A project read with such a lane is refused
  (none was written before these checks). The engine reads a lane at each sample of the timeline
  exactly as written here: the times are compared in ticks, a point whose time falls between two
  samples acts from the first sample at or after it, and the share of the way between two points
  is worked in doubles (T14).
- **Transition.** Added `fade_in_level_db` and `fade_out_level_db`, each −3, 0 or 3 (0): how the
  clip that starts at the cut rises and the one that ends there falls on a crossfade: 0 dB `t`,
  +3 dB `sin(πt/2)`, −3 dB `t^1.5`; the falling side is the rising curve reversed.
- **Media.** `facts.audio` may have `layout` (libav's name of its layout) and `streams: [{index,
  channels, layout}]`; both are left out where they were not read.
- **Streams read later (T3c).** Media of sound whose `streams` were not read (probed before
  schema 4 read them, or added so by a client) has them read by the engine, from its file, on a
  thread of its own, at once as the project is opened and then every 10 s while the engine runs:
  so media whose file is not there (offline, its drive away) is read once it is back. A file that
  is there but is another file (its `identity.digest` is not the media's) or one that libav
  cannot open is left as it is, and read again only once it changes (its size or the time it was
  modified). What is read is set by `set_media_streams` (`layout` the layout of its best stream,
  `streams` all its streams of sound), the media of a pass in one change of the engine, as a
  proxy that it made is set: no step of the history (an undo never takes it back, and what could
  be redone is kept), told to everyone as `project.changed` with `by` and `made_by` `"engine"`,
  and saved as every change is (the engine saves by itself; there is nothing for a client to
  save, and nothing to ask). Clients that keep a copy apply it as any `done`; a client that shows
  the channels of media (Clip Attributes) shows them from then on.

A schema 3 project is upgraded so that it sounds exactly as it did: each timeline gets bus `B1`,
monitored, which every track of sound outputs to at unity through a strip that changes nothing;
every track of sound is stereo with its clips' channels mixed as before; every crossfade gets
+3 dB on both sides (equal power, as before; a new one is 0 dB); an audio track that was
`enabled: false` becomes `enabled: true, mute: true`. A schema 3 project that has any field of
schema 4 is refused.

## Markers, timecode and names

What a project is exchanged with other editors by (OTIO, FCPXML, EDL), added within schema 6:
the markers of a timeline and of a clip, the timecode that a timeline starts at, a name of a
clip's own, and the timecode of the first frame of media and the name of its reel. Each is
written only where it is there, and may be left out where a project or an operation is read: a
project without them is written as it was before them, to the byte.

An engine of schema 6 that was built before them reads no project and no operation that has
one: it refuses the field as unknown, by its name (`unknown field` and the name), and with it
the whole project where the field is in `project.json`. No engine of schema 6 was released
before them (schema 6 came with the photos); an engine of an earlier schema says that a project
of schema 6 is not its own before it looks at anything else of it.

### Markers

A marker is `{id, at, length?, color?, name?, note?}`, as DaVinci Resolve keeps one (Reference
Manual 20, ch. 41, pp. 865–879):

```json
{"id": "r7", "at": 120, "length": 0, "color": "blue", "name": "Scene 2", "note": "Tighten the cut"}
```

- `at` is where it is. Of a timeline (`timeline.markers`), a frame of the timeline, from 0;
  nothing ripples it. Of a clip (`clip.markers`), a place of the **source** of the clip, so
  that it marks a moment of what was shot and moves with it: for a clip of media, ticks from
  the start of the media, in the scale of the duration of that media, as `source.in` counts
  where the clip begins (a still is counted so too); for a clip of a title or a colour, which
  have no source, a frame of the clip from its first, 0.
- `length` is how long it lasts, in the unit of `at`: 0, a point, where it is left out.
- `color` is one of `blue` (where it is left out), `cyan`, `green`, `yellow`, `red`, `pink`,
  `purple`, `fuchsia`, `rose`, `lavender`, `sky`, `mint`, `lemon`, `sand`, `cocoa` and `cream`.
- `name` has at most 100 characters and `note` at most 1000; each is empty where it is left out.
- `id` names it among the markers of its timeline, or of its clip, only: the engine makes it of
  `r` and `next_id`, and a marker that is added with an id keeps it unless a marker beside it
  holds it (`taken`) or the engine may make it later (`reserved`). A copy of a clip keeps the
  ids of its markers.

The engine writes a marker whole, and the markers of a timeline or of a clip in the order of
their places. **One place has one marker**: a marker that is put or moved to the place of
another of its timeline or of its clip is refused (`out_of_range`, `what: "marker_place"`), as
M at a frame that has a marker opens that marker in DaVinci rather than put a second one there
(p. 869). A timeline or a clip has at most 4096.

A marker of a clip is shown at the frame of the timeline that shows its place: the first frame
of the clip in which that place of its source is on show, whatever its speed, its direction or
its speed points. So nothing is done to the markers of a clip of media where the clip is moved,
slipped, slid, rolled, trimmed or retimed: each stays on its moment of the source.

- **Trimmed past.** A marker whose place the clip no longer shows is **kept**: it is of the
  source, not of the stretch that is shown. It is not shown and not exported, and is shown
  again once the clip is trimmed back over it (the manual does not say what becomes of one).
  So `at` of a clip's marker may lie before or after what the clip shows, and before 0.
- **Cut in two.** The blade, and every edit that cuts a clip, gives each marker to the half
  that shows its place, whole and with its id: a marker stays with the part of the source that
  it marks, and a marker at the frame of the cut goes to the second half, which begins there.
  A marker that the clip does not show goes to the half on its side of the cut in the media,
  the one that would come to show it first if it were trimmed out again (of a clip with speed
  points, to the first half). The first half is given its markers by a `set_markers`, and the
  second is put in with its own.
- **A title or a colour.** Its markers count its own frames, as its keys do: an edit that moves
  its head moves them the other way (a `set_markers`), so that they stay at their frames of the
  timeline, and those of the second half of one that is cut count from its first frame.
  `trim_clip` itself moves nothing.

| op | fields | inverse |
|---|---|---|
| `add_marker` | `timeline`, `clip?` (the clip that the marker is of; left out, a marker of the timeline), `marker` (`{id, at, length?, color?, name?, note?}`, `id` empty for the engine to give it one, or a `$name`). In `done` the marker is whole, with its id. Refused where a marker of that timeline or clip holds its id (`taken`, `what: "marker"`) or its place (`out_of_range`, `marker_place`), where there are 4096 already (`out_of_range`, `markers`), and for a marker that may not be: before frame 0 of a timeline or of less than no length (`out_of_range`, `marker`), a name or a note too long (`out_of_range`, `marker_name`, `marker_note`), a number beyond 2^53 (`too_large`, `marker`) | `remove_marker` |
| `remove_marker` | `timeline`, `clip?`, `id`. A marker of the timeline is not one of a clip, nor the other way: `missing`, `what: "marker"` | `add_marker` of the marker as it was |
| `set_marker` | `timeline`, `clip?`, `id`, `at?`, `length?`, `color?`, `name?`, `note?`: the settings given; another `at` moves it among the others. Refused as `add_marker` refuses what it makes | `set_marker` of the old values of the settings given |
| `set_markers` | `timeline`, `clip?`, `markers: [marker, ...]`: all the markers of the timeline, or of the clip, whole, none (`[]`) to take them all away (Clear All). Each with an empty id is given one (a `$name` is not taken here: `dollar`); in `done` they are whole, with their ids, in the order of their places | `set_markers` of those there were |

A clip, a track or a timeline that is added (`insert_clip`, `add_track`, `add_timeline`) brings
its markers: those with an empty id are given one after the clip, or after the tracks of the
timeline, in the order given, and all are checked as above. `$name`s are given by `add_marker`
only.

### The timecode that a timeline starts at

`timeline.start_timecode` is `{"frame": n, "drop_frame": false}`: the number of the first
frame of the timeline, frame 0, counted from `00:00:00:00` at the rate of the timeline, and
whether it is written dropping frames. Frame `k` of the timeline is frame `n + k` of timecode;
the frames of the timeline, of its clips and of its markers are numbered from 0 as before, so
nothing else changes.

- A second of timecode has the rate rounded to a whole number of frames: 30 at 29.97, 24 at
  23.976. `n` is from 0 to the end of the day (24 hours of timecode), else `out_of_range`
  (`what: "start_timecode"`).
- `drop_frame` may be `true` only at a rate that is a whole multiple of 30000/1001 (29.97,
  59.94, 119.88): else `out_of_range` (`start_timecode`). Drop-frame timecode passes over the
  numbers `;00` and `;01` (at 59.94 `;00` to `;03`) at the start of every minute but each
  tenth, and is written with a `;` before its frames: `{"frame": 107892, "drop_frame": true}`
  at 29.97 is `01:00:00;00`. A `set_timeline` to a rate that drops none is refused while the
  timecode drops frames, and taken with a `start_timecode` that does not, in the same operation.
- It is written only where it is not `{"frame": 0, "drop_frame": false}`, and a timeline that
  is read without it starts at `00:00:00:00`, without drop-frame: so every timeline made before
  it starts where it was shown to.
- **A new timeline starts at `01:00:00:00`**, as one of DaVinci Resolve does: the client that
  makes it writes `start_timecode: {"frame": 3600 × (rate rounded), "drop_frame": false}` in its
  `add_timeline` (90000 at 25, 86400 at 23.976 and 24, 108000 at 29.97). The engine adds
  nothing: an `add_timeline` without it starts at `00:00:00:00`, as the inverse of taking away
  a timeline made before must.

The engine tells frames, never timecode, in what a page shows by timecode (`transport.state`,
`timeline.duration`, the frames of clips and markers): a client shows frame `k` as the timecode
`start_timecode.frame + k`, written with `drop_frame`. One thing the engine writes as text, the
`record_timecode` of a still (see The Gallery), is still counted from `00:00:00:00` without
drop-frame.

### The name of a clip

`clip.name` is a name of the clip's own, of 1 to 100 characters, in its timeline only ("custom
clip names that are tied to a specific timeline", p. 879): the name of its media, and the other
clips of that media, are as they were. It is written only on a clip that has one; a clip
without it is shown and exported by the name of its media, or by what it is (a title, a
colour). `set_clip` sets it with `name`, and takes it away with `name: null`; an empty one, or
one too long, is `out_of_range` (`what: "clip_name"`). Both halves of a clip that is cut have
it, and so has a copy.

### The timecode and the reel of media

`media.facts` has two more fields, read-only as the rest of the facts, each written only where
the file says it:

```json
"facts": {"duration": {...}, "video": {...}, "audio": {...},
          "timecode": {"frame": 90000, "drop_frame": false}, "reel": "A001"}
```

- `timecode` is the timecode of the first frame of the file: its number from `00:00:00:00` at
  the rate of the picture (`facts.video.rate`), and whether it is written dropping frames. It
  is what the file says in a `timecode` tag, as ffprobe shows it: that of the picture's stream
  (which libav takes from the `tmcd` track of a QuickTime or MP4 file, and from the source
  package of an MXF file), else that of the first other stream that has one (a `tmcd` track
  that no picture names), else that of the container (the material package of MXF). Written
  with a `;` at a rate that drops frames, it is drop-frame. A file without a picture, a still,
  and a file that says none or one that is no timecode (an hour from 24 on, more frames than a
  second has) have none.
- `reel` is the name of its reel, or of its tape: the `reel_name` tag, sought in the same
  order (QuickTime keeps it in the `tmcd` track, MXF in its source package; the MP4 that FFmpeg
  writes keeps none). It is trimmed and has from 1 to 255 characters.

Media of sound alone has no frames to count a timecode in. Where its file is a Broadcast Wave
file, as recorders write, its facts say instead where its first sample lies on the clock:

```json
"facts": {"duration": {...}, "video": null, "audio": {"rate": 48000, ...},
          "time_reference": {"ticks": 172800000, "scale": 48000}}
```

- `time_reference` is how long after midnight the first sample of the file was taken: a count
  of samples (`ticks`) at the rate of its sound (`scale`, which is `facts.audio.rate`), as the
  `bext` chunk of the file says (EBU Tech 3285; libav gives it as the tag `time_reference`).
  It is from 0 to less than a day of samples; a file that says a count beyond that has none,
  and so has a file with a picture, and a file without the chunk. A count of 0 is midnight:
  it is also what a program that knows no time writes. It is read-only, and written only where
  the file says it. By it the sound of a recorder is laid against the picture of a camera
  that was set from the same clock: `ticks / scale` seconds after midnight, against
  `timecode.frame · den / num` seconds of a picture of `num / den` frames a second.

`media.import` and `media.inspect` read all three. Media that was probed before they were read
has none of them until its file is read again: `media.refresh` sets them with
`set_media_timecode`, in the same transaction as its `set_media` and told in `changed` as
`timecode`, `reel` and `time_reference` (`null` for one that the file does not say), of media
of sound alone too (a reel, a time reference). Nothing is read again by itself, and no project
is rewritten for them.

| op | fields | inverse |
|---|---|---|
| `set_media_timecode` | `id`, `timecode` (`{"frame", "drop_frame"}`, or `null` or left out for none), `reel` (the name, or `null` or left out for none), `time_reference` (`{"ticks", "scale"}`, or `null` or left out for none): **all** are set, whole, as the file says them. A timecode of media without a picture that moves, out of the day at the rate of its picture, or dropping frames at a rate that does not, is `out_of_range` (`what: "timecode"`); a reel of no character or of more than 255 is `out_of_range` (`reel`); a time reference of media with a picture or without sound, of a scale that is not the rate of its sound, below 0 or of a day or more is `out_of_range` (`time_reference`). In `done` and in the inverse, `time_reference` is written only where there is one | `set_media_timecode` of what the facts said before |

## Exchanging a timeline with other editors

A timeline is written as the files that `DaVinci Resolve`, Final Cut Pro and Premiere exchange,
and read from them: OpenTimelineIO (`.otio`, and the `.otioz` that packs one with its media,
which is read only), FCPXML (`.fcpxml`, and the `Info.fcpxml` of an `.fcpxmld`), and a CMX 3600
EDL (`.edl`); with the grades of its clips as ASC CDLs, and as a LUT for each clip.

### `timeline.export`

Nothing of the project changes. `format` says what the timeline is written as:

- `otio`: the whole timeline, with what the project keeps of it in its metadata, so that the
  engine reads its own file back as the timeline that it was written from.
- `fcpxml`: FCPXML 1.10. The first track of picture is the primary storyline, and every other
  track a storyline connected to it; subtitles are captions, and the markers of the timeline
  chapter markers. A clip of a multicam clip is a multicam clip of the file, unless `flatten`
  is `true` (see below).
- `edl`: the track of picture `track` (the first, where none is named) as a CMX 3600 EDL. With
  `cdl`, the CDL of each clip is written with its event: `comments` as `*ASC_SOP` and
  `*ASC_SAT`, `reference` as `*ASC_CC_XML` and the id that the CDL has in the collection that
  `ccc` writes.
- `marker_edl`: the markers of the timeline, as the EDL of markers of `DaVinci`.
- `marker_csv`: the markers of the timeline and of its clips as a list of CSV (RFC 4180, its
  lines ended by CR and LF), in the order of their frames: `Timecode`, `Frames` (1 for a marker
  of one place), `Color` (as `DaVinci` names it), `Name`, `Notes`, and, of a marker of a clip,
  `Track` and `Clip`, the name of the clip.
- `cdl` and `ccc`: the CDLs of the clips of `track` alone, as a `ColorDecisionList` or a
  `ColorCorrectionCollection`, each by the id that the EDL of the track names it by (the name
  of the timeline, a point, and the number of the event).

The CDL of a clip is that of the Primaries of its first corrector, at the first frame of the
clip, in the working space that the engine grades in (the luma of the timeline space, and "Use
S-curve for contrast"). Where the Primaries are not a CDL exactly, the nearest is written, and
a note says how near it is.

A CDL says the Primaries of one node, and no more of a grade. With `luts`, the whole grade of
each graded clip that is written goes with the file as a LUT: a `.cube` of 33 points, baked as
`grade.export_lut` bakes the grade of a clip (at the first frame of the clip, with what that
method leaves out of a LUT left out), in `folder`, which is absolute and is there. Each is named
by the timeline and the clip, `<name of the timeline>.<id of the clip>.cube`, with every
character of the name that is neither a letter nor a digit of ASCII nor `-` written as `_`. The
clips are those of the track of an EDL or of CDLs, and else those of `track`, or of every
track of picture where none is named. `luts` in the answer lists what was written,
`{"track": "V1", "clip": "c7", "path": "<file>"}` each, and a note of the kind `grade` says the
name of the LUT of each clip; a clip whose grade cannot be baked, or whose LUT is there and is
not to be replaced, has a note with why, and the others are written.

With `path`, which is absolute, the text is written there and the path is answered; a file
that is there is written over only with `replace`. Without it, the text is answered. `notes`
is what the file does not carry of the timeline, and `beyond` what the project has that is
not exchanged by any of them (the grades, the compositions, the mixer). A note is
`{"kind": "transition", "place": {"timeline": true} | {"track": "V1"} | {"track": "V1", "item":
"c3"} | {"media": "m1"}, "reason": "..."}`: its kind for a program, and its reason for a reader.

A clip that is cut from a track of another timeline (`nested`) is written, in every format, as
what it shows there: each run of its frames that shows one clip of that track is an ordinary
clip of what that clip is cut from (named as it is, with the timecode and the reel of its
media), cut to those frames, at the speed of the one times the speed of the other, seen where
both are, with the settings of the clip of the track; frames that show nothing are a gap. A clip
of the track that is itself cut from another timeline is followed the same way, 8 timelines
deep at most. Each is named `<clip>.<clip of the track>` in the file and in `notes`. A note of
the kind `nested` in `beyond`, on the clip, says that it was laid flat; notes of the clip say
what was not composed: where its own picture is put, its crop and composite mode, or the
level and pan of its sound (`transform`, `crop`, `composite`, `clip_sound`); speed points on
either side, played at their mean speed (`speed_points`); and the transitions of the other
timeline, which are carried only where the clip plays it frame for frame, at its own speed,
forward, at its rate (`transition`). A transition of the track beside such a clip that no
longer lies between two clips is left out, with a note of the kind `transition`. A project
without such a clip is written as before.

FCPXML has multicam clips, and writes such a clip as one, where it is cut from the track of an
angle of a multicam clip (which the operations leave every such clip) and `flatten` is not
`true`: an `mc-clip` of the `media` of the multicam clip, which is among the resources once
however many clips are cut from it. That `media` is named as the multicam clip is and holds a
`multicam` of its format and the timecode that it starts at, with an `mc-angle` for each angle
(named as the angle is, `angleID` `a1`, `a2`, … by its place): a storyline of the clips of the
track of picture of the angle, from the timecode of the multicam clip, with the clips of its
track of sound connected below them, each as a clip of the timeline is written. The `mc-clip`
shows what the clip shows of the multicam clip, at its speed, and takes the picture alone on a
track of picture and the sound alone on a track of sound (`srcEnable`), as a clip of a file
does; its `mc-source`s name the angle that is seen and the angle that is heard: the angle of
its own track, and the angle of the clip of the other kind that is linked to it and cut from
the same multicam clip, where there is one (one `mc-source` of `all` where they are one). What
is set on the picture of the clip (where it is put, its crop and composite mode) is not
written, with a note of the kind `transform`. An angle with neither track, which no operation
leaves, is left out with a note of the kind `nested`. Such a file does not carry the timeline
as the engine keeps it, which a note of the kind `nested` says, and is read back by its
elements. A clip of a timeline that is no multicam clip, or of a track that is no angle's, is
laid flat in FCPXML too; with `"flatten": true` every one is, as before, and the file is the
one written before there were multicam clips.

It is refused, as `invalid_params`, for a timeline that is not there or whose rate has no
timecode (`timeline`), a timeline with no track of picture (`track`), a track that is not one of
picture (`edl`), a path that is not absolute (`relative`) and a folder of `luts` that is not
there (`not_a_folder`); as `refused` for a file that is there (`exists`); and as `cannot_read`
for a file that cannot be written (`write`).

### `timeline.import`

A timeline of a file is added to the project, with the files that it is cut from that the
project has not, in one transaction: one step to undo, told to every client as any other.

- `path` is absolute. `format` is what the file is, where its name does not end with `.otio`,
  `.otioz`, `.edl`, `.fcpxml` or `.fcpxmld` (else `format` is refused). A folder is read by the
  `Info.fcpxml` in it.
- An `.otioz` is a zip archive of a `content.otio` and the media that it is cut from. Its
  timeline is read, stored or deflated, and held to its checksum; nothing is unpacked, so the
  media that lies in the archive is offline, and a note says where in the archive each is. An
  archive that is encrypted, of zip64, or packed otherwise is `not_a_timeline`, with why.
- An EDL says neither the rate of its frames nor where its timeline begins: `rate` is the rate
  that it is counted at (that of the first timeline of the project, or 24 frames a second,
  where it is left out), and `start` the number of the first frame of its timeline (its first
  record, where it is left out). The other formats say both.
- `name` is the name that the timeline is given, without the spaces about it: that which the
  file says, where it is left out.
- `cdl`: an EDL may say a CDL of each of its clips, as `timeline.export` writes them. They are
  answered, and with `"cdl": "apply"` each is also put as a corrector, the first node of the
  grade of its clip (`cdl1`, labelled `CDL`), in the same transaction.
- `revision` binds the request as it binds `transaction.apply`.
- With `"dry": true` only the file is read, and nothing changes: the answer is `{"name": "Reel
  2", "media": ["<file>", ...], "notes": [note, ...]}`, the name that its timeline would
  have, the files that an import would read as media (those that the file names and the
  project has not, as the file writes them), and what the file itself does not carry. A client
  that may not read every file asks so first.

The media of the file is found among the media of the project: by its reel and the timecode
of what is shown of it, then by its name, then by the name of its file. A file that the
project has not is read as `media.inspect` reads one, and added. A file that is not there, or
cannot be read, is offline: its clips are left out, as gaps, and nothing else of the import
fails for it. A clip that the project refuses (a speed beyond what it plays, a place outside
its file) is left out with the reason.

The multicam clips of an FCPXML (each `mc-clip` of the timeline itself, not within another
clip) are multicam clips of the project: each `multicam` that one is cut from is added once,
before the timeline and in the same transaction, as a timeline that is one (`$multicam1`,
`$multicam2`, …), named as its `media` is, of its format and the timecode that it starts at;
its angles in their order, named as the file names them (`Angle 1` where it names none), each
with a track of picture `V<n>` and a track of sound `A<n>` of what its storyline holds, read
as the timeline is; synced by `timecode`, at the root of the media pool. Its media is found or
added as the media of the timeline is. A clip of it is a clip (`nested`) of the track of the
angle that its `mc-source` names for the picture (on a track of picture) or for the sound (on
a track of sound), the first angle where none is named, from the place of the multicam clip
that it shows. An angle that holds nothing is left out, and one that holds more than a track
of each keeps the first, with a note of the kind `nested`; a multicam clip that the project
does not take is left out with its clips, with a note of the kind `nested`. An `mc-clip` within
another clip, or whose `multicam` has no angle that is read, is laid flat by its active
angles, as before, with a note.

A file that the engine wrote, an OTIO or an FCPXML with what the project kept of each clip,
is taken by any project: the ids of the nodes of a grade and of a composition that are of the
shape of those that an engine gives (`n12`) are given anew (`in12`), with the links and the
followed tracker that name them, so that the counter of the project that takes them never
refuses one.

The Primaries that a CDL is put as say it exactly on each channel whose power is 1 (the Gain is
its slope, and the Offset its offset), and on each whose slope and offset add up to more than
nothing (a Gain, a Lift and the Gamma of its power); Lum Mix is 0. They are not the CDL exactly
where a channel has a power other than 1 with a slope and an offset that add up to nothing or
less, whose offset is then added after its Gamma, and where a setting lies beyond what the
Primaries take (a Gain above 16, a power below a quarter or above 4, a saturation above 2),
which is held at the nearest: a note of the kind `grade` says so of the clip. A CDL saturates
about the luma of BT.709: where the project works in another space, a note says that the
saturation is about the luma of that space.

The answer is that of `transaction.apply` (`revision`, `done`, `next_id`, `names`, `clamped`),
with `timeline`, the id of the timeline that was added (the name `$timeline` of the
transaction; its clips, transitions and subtitles are `$clip1`, `$transition1`, `$cue1`, …),
`notes`, what was not carried, by the file and by the import, as `timeline.export` writes
notes, and `beside`, what the project cannot hold: `offline`, the media whose files are not
there (`{"id", "name", "path", "reel"}`, as the file names them), and `left_out`, the clips
that were left out (`{"track", "at", "length", "clip", "name"}`). `cdls` is the CDL that the
file says of each clip that was put, `{"clip": "c12", "cdl": {"slope": [r, g, b], "offset":
[r, g, b], "power": [r, g, b], "saturation": 1.0}, "applied": false}` by the id that the clip
has in the project, and `cdl_references` the id that the file names the CDL of a clip by in a
collection beside it (`{"clip": "c12", "id": "Cut.001"}`), which the engine does not read.
Both are empty for a file that is no EDL.

It is refused as `invalid_params` for a name of nothing (`name`); as `cannot_read` for a file
that cannot be read (`read`) or that is no timeline of its format (`not_a_timeline`); and as
`refused` for a timeline that the project does not take as a whole (`import`: a rate or a size
of picture that it has not).

## The view

The engine draws the picture of the viewer itself, with the graphics card, into a native child
window that it makes inside the desktop's window, over the rectangle that the page keeps for
the viewer (`crates/view`). No frame crosses between the processes; the page never sees the
picture.

- **Monitors.** Every `view.*` request but `view.display` must name `monitor: "source"` or
  `"timeline"`. There is one independent native window for each monitor. Missing, null or other
  monitor values are refused (`-32602`); protocol 2 does not default to the source monitor.
- **Who sends them.** Only the desktop (`hello` with `"client": "desktop"`) may call `view.*`;
  another client is refused with `-32600`. Within the desktop, only the **Electron main
  process** sends them: it owns the window and its handle. The page (the renderer) never gets
  the handle and never calls the engine for the view: it tells the main process where the
  viewer is (over IPC), and the main process sends `view.place`. A `--headless` engine draws in
  no window: every `view.*` is answered `-32601`. `view.sample`, `view.pointer`, `view.overlay`,
  `view.display`, and `view.viewport` are the
  exceptions: they touch no window of the desktop's, so the page calls them (through the main
  process, which lets them by), and any client may call `view.sample` (below, Samples and the
  pointer).
- **`parent`** is the native handle of the window, written in **decimal**, as a string: on
  Windows the `HWND` of `BrowserWindow.getNativeWindowHandle()` (a Buffer of 8 bytes: read it
  with `readBigUInt64LE()` and send its `toString()`; a signed reading is taken too).
- **Rectangles** are in **device pixels** (physical pixels of the screen, not CSS pixels),
  relative to the top left corner of the parent's **client area** (the window without its frame
  and title bar). From the page: `getBoundingClientRect()` of the viewer's element, times
  `devicePixelRatio`, rounded (the left and top rounded, then the right and bottom rounded, and
  the width and height taken between them, so that neighbours share their edges). The engine
  is aware of the DPI of each monitor (`PER_MONITOR_AWARE_V2`), as Electron is, so that these
  are its pixels too. **The window must have no menu bar**: a menu takes the top of the client
  area, and the page's rectangles would be off by its height. The app calls
  `setMenuBarVisibility(false)`; it must also never show the menu (no `autoHideMenuBar` that
  Alt brings back; `Menu.setApplicationMenu(null)` or `removeMenu()` is surest). Width and
  height are 0 to 16384; a view of no pixels draws nothing.
- **`view.attach`** makes the view in `parent` at the rectangle, shown, and makes the graphics
  card ready to draw in it; it is answered once both are done (about 100–300 ms; other
  connections are answered meanwhile). `adapter` and `backend` say what draws. The view is
  **black** while nothing is loaded in its monitor. Where something is (media in the source
  monitor, a timeline in the timeline monitor), the engine draws into it at once the frame that
  the monitor shows, as it shows it now (its Fusion view, Highlight, comparison, Viewer LUT),
  with no other request: a view made in place of another, as for a page loaded again, shows the
  paused frame without the playhead moving or the view being placed. There is
  **one view per monitor**: another `view.attach` for that monitor replaces only its view,
  in the same or another parent. Both share the engine's GPU. The view is the engine's, not the connection's: it stays when the
  connection that made it closes, until `view.detach`, another `view.attach`, or the end of the
  engine. A desktop that reconnects attaches again.
- **A connection of its own.** `view.attach` takes about 100–300 ms, and up to some 20 s when
  the graphics card is slow to answer (a driver that is resetting); requests on the same
  connection are answered in order, so they wait behind it. The Electron main process should
  send `view.*` on a **connection of its own**, so that nothing else of the desktop waits for
  the view.
- **`view.place`** moves and sizes the view, as the page's layout changes (the window resized,
  a panel dragged). It is answered at once; the window follows a moment later (it is moved by
  a thread of the engine that serves it, and drawn again at its new size). Send it whenever the
  viewer's rectangle changes, and after the parent's DPI changes.
- **`view.viewport`** changes the picture geometry inside one monitor, independently of
  `view.place` and of project transforms. The default is `mode: "fit"`, keeping the existing
  integer letterbox layout. With `mode: "scale"`, `scale` is physical device pixels per pixel
  of the oriented picture (1 means 100%), and `center` is the normalized picture point at the
  centre of the surface. Its coordinates may lie outside 0..1. The source picture's metadata
  quarter-turn is applied before this map; a timeline canvas is already oriented. Areas outside
  the picture are black, and a magnified picture is clipped to the native surface.
  `{monitor}` queries the setting; `mode: "fit"` accepts no scale or center, and `mode: "scale"`
  requires both. Unknown fields, nulls, nonfinite numbers and invalid numeric geometry are
  `-32602`; values are never silently clamped. Scale must remain a positive normal f32, and
  destination extents for every supported 1..16384-pixel picture/surface must be in
  [2^-126, 2^126], with finite f32 edges. These bounds keep shader division defined, including
  hardware that flushes subnormals to zero (WGSL 15.7.2 and 15.7.4.1).
  Settings can be read or changed before attach and survive detach/replacement/reattach for
  this engine's lifetime. Source and timeline settings are independent; they are not stored
  in the project, do not change revision/history, and do not survive engine restart. The
  response reports the **requested** setting; drawing is asynchronous. This method is only
  for a desktop client in a non-headless engine. The page may call it through Electron's allowlist.
  Navigation uses the same method with an `operation` instead of `mode`:
  - `{monitor,operation:"prepare",instance?}` reads the requested setting plus the current
    native `instance` and `geometry:{surface:[w,h],picture:[w,h]}`. It requires a successful map
    matching both the actual surface size and requested native rectangle; it changes nothing.
    The latest submitted oriented picture dimensions must also match, even when that picture
    has left the pending slot and is still being drawn. A submitted clear is not a picture.
    An optional instance must match. This lets keyboard/header actions work before any mouse move.
    On Windows, prepare also returns `buttons:["left"|"right"|"middle",...]`, one current
    logical-button snapshot; unsupported platforms omit it (absence is not a release).
  - `{monitor,instance,operation:"zoom",factor,at?:{x,y}}` multiplies the latest requested
    scale. `at` is a device coordinate (native integer pointer coordinates plus 0.5); when omitted
    it is the surface centre. Fit starts with the smaller surface/picture ratio and finds its
    anchor through the existing integer Fit map's inverse, including black bars and rotation.
  - `{monitor,instance,operation:"pan",base,geometry,offset:{x,y}}` applies total device-pixel
    displacement from down to the prepared `base` (`{mode:"fit"}` or `{mode:"scale",scale,center}`).
    The original surface/picture dimensions must still match; changing either ends the old pan.
    A normal new frame with the same dimensions does not end it. The client checks prepare's
    dimensions against those of the native down, retains the final position even if Up arrives
    before prepare, and sends no mutation for an unmoved middle click.
  - `{monitor,instance,operation:"scale",scale}` selects a percentage while preserving the
    requested normalized centre; `{monitor,instance,operation:"fit"}` restores centred Fit.
  All mutations resolve and publish in the monitor's view-operation order against the latest
  requested setting, so navigation accumulates while presentation is pending. Every navigation
  reply describes an accepted request, not a completed present. Replaced/missing instances fail
  with `-32003`, reason `instance`; invalid/stale geometry is `-32602`, reason `viewport`.
  The old absolute/query forms still work without a window or picture.
  Color's project defaults are 1.1 per 120 wheel units (fractional units retained), pointer-centred
  wheel zoom, centre-anchored Ctrl+=/-; Alt+Shift+Z is 100%, Shift+Z is Fit. Its sole input owner
  keeps basic navigation active with OSC Off/hidden; Window obtains the pointer only via bind,
  and Wipe/Split alone receive comparison input. While left is physically held navigation is
  ignored; after native Up it waits for that capture's normal ending. A MiddleDown after LeftUp
  may wait for the same capture to finish
  normally while retaining the new pan's Move/Up positions. Middle pan excludes other
  navigation until release. These operations never write project/history or resume playback.
  Keyboard/header intentions pin any instance already known when queued. After a tool handoff,
  an inherited held bit without a current capture/pan may be confirmed once by read-only prepare
  on a navigation intention: still-held or unavailable state discards that intention. A changed
  owner, instance, or pointer event during the query discards the answer; it cannot clear a new
  press. This also handles a release outside the child after the old capture was relinquished.
- **`view.show`** hides the view, and shows it again. A native window covers whatever of the
  page lies over its rectangle ("airspace"): an HTML menu, dialog or tooltip that opens over the
  viewer is hidden under it. So the page hides each affected monitor (`{"monitor":"source",
  "shown":false}` and likewise for `timeline`) as such an overlay opens and shows it again
  as the overlay closes; meanwhile the page beneath shows (it may draw
  the last frame there, or nothing). A view that is hidden draws nothing. The view is put on
  top of the parent's other child windows each time it is moved, shown or hidden (`HWND_TOP`),
  so a native window of the app's own over the viewer (another view of Electron, a
  `WebContentsView` laid over it) is covered too: the app hides the view while such a window
  lies over the viewer, as for an overlay of the page.
- **Input** goes to the page: the view is a disabled window that never takes the focus, so the
  clicks, wheel and keys of the user over the viewer go to the page's own element there, as if
  the view were not there.
- **What is drawn.** Black, until a frame is given by a transport, not by a JSON view method.
  A source picture is fitted into the view, its
  shape kept and centred, with black bars, turned as its media says, its colours taken as
  BT.709. The engine draws only when there is something new to draw (a picture, a new size, the
  window shown or uncovered), never on a clock, and with v-sync. A timeline frame already
  composed as RGBA on the same GPU is sampled directly, fitted with black bars; it is neither
  read back to CPU memory nor converted through YUV again. On device replacement old composed
  textures are cleared and the producer must recompose on the new GPU. CPU source pictures
  can be uploaded again. Window lifecycle logs include `monitor`.
- **`view.detach`** destroys only that monitor's view; `detached` says whether there was one.
- **`view.display`** is the setting "Display HDR On Viewers If Available" of the viewer's menu
  (RM20 p244), for both monitors: `hdr` allows the views to show HDR where Windows has HDR on
  for the monitor that their window is on, or keeps them to SDR. It is **allowed** unless sent
  `false`; it is the engine's, kept until it ends, and given to each view attached since.
  Without `hdr` it changes nothing. Either way it says the setting, and for each monitor what
  its view shows as it last drew (`null` with no view, or before its first frame): `hdr_on`
  whether Windows has HDR on for the monitor of its window, `hdr_shown` whether the view shows
  HDR (`hdr_on` and allowed), and the monitor's `peak_nits` and `sdr_white_nits` (the
  brightness of SDR content in the settings of Windows), each `null` where the monitor does not
  say. The engine reads the monitor through DXGI (`IDXGIOutput6::GetDesc1`, and
  `DisplayConfigGetDeviceInfo` for the white of SDR) when the view is made and, while HDR is
  allowed, at most once a second, so a window moved to another monitor, or HDR or the
  brightness turned in the settings of Windows, is followed within a second.
  - **What is shown in HDR.** The surface is one of half floats in scRGB (linear BT.709, 1.0 =
    80 nits). A picture of SDR, which is every picture for now, is put with its white on the
    white of SDR of Windows, through the sRGB curve, as Windows shows SDR: it looks as it does
    with HDR off. HDR content (PQ or HLG, once the project's colour management says what a
    picture holds) is shown in nits, rolled off to the monitor's peak. With HDR off or not
    allowed, an SDR picture is drawn exactly as before, bit for bit.
  - The setting has no other effect: the scopes, `transport.frame_digest` and exports read the
    picture before it is shown, and are the same either way.
- **Failures.** A view whose window was destroyed with its parent (the window closed) is let
  go: `view.place` and `view.show` are then answered `-32003` with `reason: "gone"`, and the
  desktop attaches again to its new window. If drawing a frame takes more than 1 s (the card
  hangs, a driver resets), the view hides itself, so that the page is seen rather than a frozen
  picture, and shows itself again once the frame returns. The engine has one graphics card,
  made when the first view is attached (`gpu_ready`: its adapter, its API, whether it is the
  system's in software, and `compiler`, what compiles its shaders, with `compiler_path`), which
  the view draws with. On Windows the shaders are compiled by Microsoft's DXC where
  `dxcompiler.dll` and `dxil.dll` lie beside the engine (as the package of the desktop brings
  them), else by FXC; `COLUMBINA_DX12_COMPILER` (`auto`, `fxc`, or the path of a
  `dxcompiler.dll`) names another. The engine says which at its start (`shader_compiler`:
  `compiler`, `path`, `by`); a DXC with which no device can be made is given up for FXC for as
  long as the engine runs (`shader_compiler_fallback`, with why). A device that is lost
  (`gpu_lost`) is made again, a second apart until it can be (`gpu_remaking`), and the view
  draws again on it. For
  10 s after a card was lost only a card is taken, since a driver that resets brings it back; then
  the software adapter is taken if there is no card, and a card is looked for every 30 s while the
  engine draws in software (`gpu_upgraded` once one is taken). A surface that is lost is made
  again. These are logged on stderr (`view_ready`, `view_stalled`, `view_recovered`,
  `view_device_lost`, `view_surface_lost`, `view_error`, `gpu_error`), with
  `view_attached` and `view_detached`; `view_display` says what a view shows each time it
  changes (`hdr_on`, `hdr_shown`, `peak_nits`, `sdr_white_nits`, rounded), and
  `view_hdr_allowed` each time `view.display` changes the setting. `view_ready` says the
  engine's `dpi_awareness`: `per_monitor_v2`, or why not, in which case the rectangles will be
  off.
- **Not tested yet** (phase 0): the border of the window dragged by the user (Windows' modal
  loop of sizing), the window moved to a monitor of another DPI, fullscreen, sleep and resume,
  and a device lost for real (it is lost on purpose in a test).
- **On macOS the view is not available yet**: `view.attach` is answered at once with `-32003`
  and `reason: "unsupported"`, and the desktop must show the preview another way there. A view
  made by the engine cannot be put in Electron's window as on Windows: the handle Electron gives
  is an `NSView *` of Electron's process, and AppKit would have to be served by the engine's
  main thread. Another way (a layer of the engine shown in Electron's window with
  `CALayerHost`, or the pictures handed over as `IOSurface`s) is to be settled before the
  desktop is built for macOS.

| `-32003` `reason` | when |
|---|---|
| `no_view` | `view.place` or `view.show` with no view attached (`data` also names the `monitor`) |
| `gone` | the view's window was destroyed with its parent; the view is let go |
| `window` | the window of the view could not be made |
| `gpu` | no graphics card can draw in the window |
| `unsupported` | views are not made on this system (macOS, for now) |
| `failed` | the engine failed to make the view |

A `parent` that is not a window, or not a handle in decimal, is refused with `-32602` and
`data: {"reason": "parent"}`; a rectangle wider or higher than 16384 with `{"reason": "rect"}`.

### Samples and the pointer

The pickers of the Color page (the black and white points of Lift and Gain, the samples of the
curves and of the HSL curves, p. 3122), the line of a wipe dragged on the viewer, and the windows
of a node drawn on it are tools used on the picture; but the picture is the engine's own window,
and the page is told nothing of what is done on it. So the engine reads the picture for the page,
and tells it what the pointer does there.

**`view.sample`** `{"monitor": m}` or `{"timeline": "t1", "frame": n}`, `"x"`, `"y"`, `"size"?`
gives the colour of a point of a picture: the mean R'G'B' of the square of `size` pixels (an odd
number from 1 to 31, 1 unless given) about the pixel under `(x, y)`, cut by the edges of the
frame. `x` and `y` are pixels of the frame from its top left corner, a pixel's centre at `.5`, as
`view.pointer` tells them: of the timeline for the timeline monitor (its width and height), of
the picture as it is shown (turned as its media says) for the source monitor.

- With `monitor`, it is what that monitor shows now, as its scopes measure it (the comparison
  with its reference, where a wipe or a split screen is on), before the view maps it to its
  display: an engine with no monitor (`--headless`) answers `-32601`, and one whose monitor shows
  nothing `-32004` `not_loaded`. With `timeline` and `frame`, the frame is drawn off screen as an
  export draws it (graded, without subtitles), in a headless engine too.
- With `grade` (a grade target, as the operations on grades name it, see Grades) and `node`, it
  also gives the colour that goes into the node at that point and the colour that comes out of it,
  in the working space of the timeline, as the node sees them (see below, The picture at a node).
  With `monitor` this is of the timeline that the timeline monitor shows, at the frame it shows;
  the source monitor shows media, ungraded, and is refused (`node`).
- With `fusion` `{"clip": "c1", "node"?: "n4"}`, and a `timeline` and a `frame`, the frame is
  drawn off screen as the Fusion view of the timeline monitor shows it (see The Fusion view, in
  Comparisons in the viewer): the picture of that node of the composition of that clip, alone,
  fitted to the frame of the timeline; in a headless engine too, and whatever a monitor shows.
  `rgb` is of that picture, and the answer has `"fusion"`, the view as the state of the monitor
  tells it: whether the picture is drawn at the frame, and where it lies. It is refused as
  `viewer.fusion` is (`clip`, `wrong_track`, `node`), and with `{"reason": "fusion"}` where it
  is given with `monitor` (a sample of a monitor is of what the monitor shows) or with a node
  of a grade.
- Answer: `{"monitor": m` or `"timeline": "t1", "frame", "x", "y", "size", "width", "height"`
  (of the frame), `"region": {"x", "y", "width", "height"}` (the pixels averaged), `"rgb": [r,
  g, b]`, and with a node `"node": {"grade", "node", "input": [r, g, b], "output": [r, g,
  b], "key": k}}`. Values are from 0 to 1, or beyond where the picture is. `key` is the node's
  key there, 0 to 1, the mean of the square: what Highlight BW shows of the node (see
  Highlight), where only the layers of the grade are drawn (0 about them). A picker of the
  Qualifier palette samples `input`, the colour that the qualifier keys.

**The picture at a node** (`view.sample` and `scopes.statistics` with `grade` and `node`) is the
picture that goes into the node (its first picture input, `"at": "input"`) or comes out of it
(`"output"`, the default), drawn by the grade cut there: the node and everything that leads to it,
and nothing after it. The grades before it are done whole and none after it: for a node of a
clip's grade, the pre-clip grade of its group and the clip's grade up to the node; for the
pre-clip grade of a group, that grade up to the node; for its post-clip grade, the pre-clip and
the clip's grades and that grade up to the node; and for these, only the layer of the clip is
drawn (for a grade of a group, the clip shown on top that is in the group, or `clip`), where it
lies on the canvas, not laid over the others nor graded by the timeline. For a node of the
timeline's grade, every layer is drawn and laid together, and that grade done up to the node.
None has an output transform. Its key (`"at": "key"` of `scopes.statistics`, `key` of
`view.sample`) is the grade not cut, its key shown in R, G and B alike as Highlight BW shows it,
the grades after it left out as above. Refused with `-32602` and `reason`: `node` (a node half named, no
such node, a node that gives no picture (a key mixer) or takes none, one whose input has nothing
linked, a grade that cannot be cut there because a node leads to the node only by its key),
`grade` (no such group), `timeline` (the grade is of another timeline than the frame), `clip`
(the clip, or no clip of the group, is shown at that frame).

**`view.pointer`** `{"monitor": m, "on": true, "cursor"?: "arrow"}` has the view of that monitor
take the pointer, showing that cursor over itself (`crosshair` for a picker, `move`,
`resize_ew`, `resize_ns` for the handles of a wipe or a window, `none` to hide the system's
cursor where a tool of the engine draws its own, the ring of a brush, over the picture), and
tell what the pointer does there to this connection alone; `{"monitor": m, "on": false}` lets it
go. Only the desktop may call it (`-32600` from another client; `-32601` in a headless engine),
and only with a view attached (`-32003` `no_view`); a view attached again in place of one takes
the pointer as the one before did. A connection that asks takes it from one that asked before;
one that closes lets it go. While a view does not take the pointer (as at first), the mouse goes
through it to the page, as it always did, and nothing is told.

While it takes it, the view is the target of the mouse over the picture, and the engine tells
`view.pointer` `{"monitor", "kind", "button", "buttons", "x", "y", "inside", "window", "shift",
"ctrl", "alt", "delta", "clicks", "middle_moved", "pen"}` for each press (`down`), move (`move`),
wheel (`wheel`) and release (`up`) of a button: `button` the
one pressed or released (`"left"`, `"right"`, `"middle"`, null for a move), `buttons` those held
after it, `x` and `y` where it is on the frame drawn (as `view.sample` takes them; null where no
frame is drawn), `inside` whether that is on the picture (not on the black about it), `window`
where it is in the view's window in device pixels, and the keys held. A button pressed over the
view captures the mouse until the last button is released, so a drag goes on beyond the view
(`inside` false, `x` and `y` beyond the frame); if another window takes the mouse meanwhile, the
drag ends with `cancel`. Presses and releases are each told; moves as fast as the connection
reads them (the next once the one before was written, those between dropped), and the last place
the pointer stopped at is always told, before the next press, wheel, or release. Each wheel is
told; `delta` is its signed native high-resolution delta (120 per detent, zero otherwise).
Wheel screen coordinates are converted to this child window's client coordinates before the
same pixel-centre mapping. `clicks` is 1 for an ordinary down, 2 for the system's double-click
second down (all three buttons), and 0 otherwise. `middle_moved` latches any device-pixel
movement from middle down before move coalescing, remains true when the pointer returns to
the origin, and is included on Up/Cancel before clearing. The view never takes
the keyboard: keys stay the page's.

**A pen or a touch** on a view that takes the pointer is told as the mouse is, its contact the
left button: `down` as it touches, `move`s while it touches (`buttons` `["left"]`) and, for a
pen, while it hovers within reach above the view (`buttons` `[]`), `up` as it is lifted, and
`cancel` where the system ends the contact otherwise or another window takes the pen. Each is
told with `"pen": {"pressure", "tilt", "eraser", "barrel"}`: `pressure` from 0 to 1 (1 where
the pen tells none, and for a finger), `tilt` `[x, y]` in degrees from -90 to 90 (leaning to the
right, and toward the user; 0 where the pen tells none), `eraser` whether the pen is turned over
or its eraser button held, `barrel` whether its barrel button is held. `pen` is `null` for the
mouse. A move of a pen reports every place that the system put together into one message
(`GetPointerPenInfoHistory`), oldest first: the notifications still merge moves as above, but a
tool of the engine that reads the pointer itself (Tools on photos) is given each of them. A
second finger, while one touches, is not told. The mouse stays the mouse's messages (the engine
never calls `EnableMouseInPointer`); the messages of a pen and of a touch are the view's
alone, so that the system makes no message of the mouse of them, and they never activate it.
`clicks` of the `down` of a pen or a finger is 1: a double tap is not told as a double click.

Pointer off relinquishes capture but remembers which formerly captured buttons still need a
release. On re-enable, one physical snapshot (mapped to logical left/right) synchronizes any
release that happened while off with `up`, `clicks:0`, current `buttons`, and the last known
window point. Still-held buttons retain their pending release until a native Up or later button
snapshot; no Down or Cancel is invented and old capture is never reacquired. Physical state
updates are accepted before the desktop owner's activation reply, with the usual session,
instance and event ordering; gesture dispatch still requires the active owner/binding.

Pointer notifications additionally carry `instance`, `presentation`, and `snapshot`.
`instance` is an engine-local, increasing native attachment number; reattaching creates a
new instance even on the same monitor. Moves still held by the server are discarded on
replacement. Lines already queued to the connection retain their old instance: consumers
must check it, and must not treat an old line as input for the new window.

`presentation` is null before a successful native present or after invalidation; otherwise
it is `{serial, tag, map}`. `serial` increases for each successful presentation in this
instance. `tag` is the producer's opaque number, or null for an untagged frame. `map` is
null for a successful black clear, otherwise `{surface:[w,h], picture:[w,h], dest:[x,y,w,h]}`;
`dest` contains the same once-quantized values used by native rendering and pointer mapping.
A pending texture or viewport request does not replace this successful presentation.

`snapshot` is null for an unrecognized/invalidated/evicted tag or an untagged source-monitor
frame. A known timeline tag gives `{revision,timeline,frame,canvas:[w,h],ready,editable,comparison}`,
where `comparison` is `off`, `wipe`, or `split`. The server retains the matching immutable
project, actual source-frame provenance and final scene placements internally; no source paths,
file identities or project contents are added to pointer notifications. A candidate registration
alone is never proof of display. Each monitor/instance retains its confirmed current frame and
at most eight pending candidates; a late presentation of an evicted candidate remains unknown,
never resolved using the latest project. Unloading retires those descriptions even while the
native clear is pending. Surface/device loss requests a fresh producer redraw; native-window
destruction releases descriptions without scheduling redraws.

`ready` is false while the actual Colour differs from that project's requested Colour or
composition/Viewer LUT used provisional programs. A layer with a late cross-clip/source-frame
fallback or an inexact scrub is not editable, even though the existing preview fallback remains
visible. Split Screen is not editable. The flag describes eligibility of the current scene;
a wipe still contains a reference image, so it does not authorize edits on the reference portion.
These fields preserve the existing `x`/`y` meanings. The Window controller below additionally
uses native evidence retained inside the engine.
The TypeScript fields are optional for compatibility with older recorded notifications.

Pointer coordinates use the map of the last successful native presentation, including its
viewport. Queuing a new frame, viewport, or clear does not change that map before it is shown.
While a resized native window differs from the last presented surface size, `x`/`y` are null
and `inside` is false until a frame is successfully presented at the new size. An invalidated
surface/device also has no pointer map until presentation resumes. `inside` requires both the
picture bounds and the visible native surface bounds; captured drags outside a zoomed viewer
remain outside even if their extrapolated picture coordinates are within the picture.

### Marks over the picture

The page can draw nothing over the viewer, which is the engine's own window. So what a page
shows on the picture and works out itself, it has the view draw: the **motion path** of a clip
in the timeline viewer of the Edit page (DaVinci Resolve Reference Manual 20, pp. 1106–1108), the
line through the places of the clip's anchor over its frames, a dot at each, and a larger point at
each key of its position; and the **crop box** of the Photo page, its edges, its handles, the
thirds while it is dragged and the line drawn along a horizon, with the picture outside the box
shaded.

**`view.overlay`** `{"monitor": "timeline", "overlay": {...}}` has the view of the timeline
monitor draw lines and dots over its picture from now on, in place of those that it drew before;
`"overlay": null` has it draw none; and with no `overlay` at all it changes nothing and says what
is drawn. Each answers `{"monitor": "timeline", "lines": n, "dots": m}`, the lines and the dots
that are drawn after it (0 and 0 for none), with `"shade": true` where the picture is shaded.

```json
{"monitor": "timeline", "overlay": {
  "canvas": [1920, 1080],
  "lines": [[[960, 810], [1200, 810], [1440, 810]]],
  "dots": [
    {"kind": "tick", "at": [[960, 810], [1200, 810], [1440, 810]]},
    {"kind": "key", "at": [[960, 810], [1440, 810]]},
    {"kind": "current", "at": [[1200, 810]]}
  ]}}
```

- **Coordinates** are pixels of the picture from its top left corner, a pixel's centre at `.5`:
  those of the timeline, as `view.pointer` tells `x` and `y` and `view.sample` takes them. A
  point may lie beyond the picture (a clip moved out of it); what lies on the black about the
  picture is not drawn. `canvas` is the width and the height of the picture that the marks were
  made for, each from 1 to 16384: they are drawn over a composed picture of exactly that size,
  and over no other (a timeline of another size, the black of a monitor with nothing loaded),
  where they would lie elsewhere than the page meant.
- **`lines`** are drawn each through its points in order, with straight strokes; `dots` in the
  order given, over the lines, the last on top. Either may be left out, for none. The page says
  what is where, and the engine how it looks: a `tick` is a small dot (a place at one frame), a
  `key` a larger one, `active` the key that is being dragged and `current` the place at the
  playhead, each of these two in a colour of its own. Every mark is drawn light over a dark one a
  little larger, to be seen on any picture. They are drawn in the view alone, after the picture
  is mapped to the display and under the Window controls: a sample of the picture
  (`view.sample`), the scopes, a still and an export never hold them.
- **`shade`** `[x, y, width, height]`, a rectangle of the picture in its pixels, has the view
  darken the picture outside it (by 60 % of black, under the lines and the dots), as Lightroom's
  crop tool dims what its box leaves out; the part of the rectangle beyond the picture shades
  nothing more. Left out or `null`, nothing is shaded. Its numbers are within 10 000 000 pixels
  of the corner, and its width and height no less than 0 (a rectangle of nothing shades the
  whole picture); else it is refused as `{"reason": "overlay"}`.
- **Limits.** The lines and the dots have at most 32768 points together, each within 10 000 000
  pixels of the corner of the picture. More, a `canvas` that is no size of a picture, and
  anything that is not as written above are refused with `-32602`, with `data: {"reason":
  "overlay"}` where the numbers are at fault; the source monitor, which shows media, with
  `{"reason": "monitor"}`. What is refused changes nothing of what is drawn.
- **Whose it is.** Only the desktop may call it (`-32600` from another client; `-32601` in a
  headless engine), and the page does, through the main process. The marks are the view's and
  the connection's that asked last: they are drawn over each picture that the view shows until
  a connection sends others or clears them, or the connection that sent them closes. They are
  kept where no view is attached yet, and given to a view that is attached in place of the one
  that drew them.
- **What it is not.** The marks are no part of the project and of no frame: they change no
  revision and no history, the engine reads nothing from them, and it does not check them
  against the project. The page that sent them keeps them right: it sends them again when the
  project changes what they show, and clears them when it shows them no longer. They are drawn
  again at once as they change, over the picture that the view has, without a new frame; so for
  the moment between a change of the project and the page's next overlay the picture and the
  marks may be a revision apart.
- **The pointer.** Nothing hits a mark in the engine. The page takes the pointer on the view
  (`view.pointer`), is told where each press and move is on the picture, in the same pixels, and
  finds the point that was pressed among those that it sent; `presentation.map` of the
  notification says how many pixels of the screen a pixel of the picture is, for how near a press
  must be, and `snapshot.timeline` which timeline the picture is of. What a drag changes it sends
  as an ordinary transaction (a gesture of `set_clip_keys`), which is checked against the
  revision as every transaction is.

**The engine's own marks.** The tools of the Photo page run in the engine (Tools on photos), and
the engine draws what they show over the photo itself, with the marks of the view of the timeline
monitor, in the same pixels of the picture: beside lines and dots, **rings**, circles drawn as
outlines (the brush of a tool and the ring of its hardness within it), each light over a dark one
as the lines are; and **marching ants**, the outlines of a selection, each closed, drawn as dashes
of 4 device pixels light and dark in turn with no dark beneath them, the dashes moved along their
outline as the engine draws them again (every 120 ms). The ants lie under the lines, the rings
over them, the dots over all. Only what may be seen is drawn; outlines that would take more than
40 000 strokes are simplified, more each time, until they fit (the smallest specks are left out
first). None of this is asked for with `view.overlay`, which says nothing of it: while the engine
draws its own marks, what the page sent is kept, and drawn again once the engine no longer draws
over the photo. A tool that draws its ring hides the system's cursor (`view.pointer` with
`cursor: "none"`).

How the desktop uses it (`desktop/src/studio/motionPath`): with the on-screen Transform controls
of the Edit page's timeline viewer on, the one clip of picture that is chosen, where
`transform.x` or `transform.y` has keys, is drawn its path: the anchor
(`width/2 + x·width`, `height/2 + y·height`, which the zoom and the turn of the clip do not
move) at each frame of the timeline that the clip covers, at the frame that its keys count there
(see Frames of keys; a clip with speed points that shows a picture twice is at one place twice).
A place held over several frames is one dot, and a clip of more than 4096 frames has a dot every
few frames. While the timeline plays the path stays and the `current` dot is left out, since the
page hears of a frame after the view shows it. A point dragged sets `transform.x` and
`transform.y` whole at each move, from the clip as it was at the press, as one gesture; a point
made Smooth has both settings eased in and out at that key (`{"bezier": ...}` with the two
handles at the key flat a third of the way to the keys beside it), and Linear lays them on the
lines again. The engine eases each setting in time and has no Bezier in the plane, so the line
between two points bends only where the two settings go differently.

### Circular and Gradient Window controls

`window.bind`, `window.input`, and `window.unbind` are desktop-only, non-headless methods for
the timeline monitor. They control an existing corrector's Circular and Gradient windows,
including movement, Circular Size/Aspect, rotation and Soft 1, and its Linear and Polygon windows
(see Linear and Polygon Window controls). They do not create nodes/windows, add keyframes, edit
Curve windows, or implement tracking.

**`window.bind`** takes the complete selection:

```json
{"monitor":"timeline","revision":12,"timeline":"t1",
 "target":{"level":"clip","timeline":"t1","clip":"c1"},
 "clip":"c1","node":"n1","selected":"w1",
 "visible":true,"outline":true,"tool":"window"}
```

`target` is the normal grade target. Clip and pre/post-group targets require `clip`, the
current clip in this timeline; a group target requires that clip's membership. A timeline
target uses the canvas and may omit `clip`. `selected` is a local window id or null. The node
must be an enabled, unlocked corrector in a complete grade. `tool` is `window`, `image_wipe`,
or `none`. The answer is `{binding,sequence}`; binding ids increase within the engine and
belong to the connection that bound them. Rebinding ends the previous capture. With visible
Window controls the native view takes the pointer for that connection, using the move cursor.
Hidden controls, outline off, and the other tools release Window pointer ownership. Image Wipe
may then use the existing `view.pointer` route for its divider. Enabling a comparison alone
does not change the selected tool or steal Window OSC.

The worker receives immutable selections. It draws enabled Circular/Gradient outlines and handles evaluated at the
actual displayed frame, after final scene selection, Highlight, comparison and Viewer LUT.
Only the selected window draws a white outline, its feather lines and handles; every other window
is a grey outline without feather lines or handles, whose outline and body still hit as Move.
Unsupported/disabled shapes have no invented handles. Split Screen suppresses the overlay.
An incompatible target, node, current clip, retained layer, revision, source provenance or
Highlight also suppresses it for that frame. The same immutable overlay is retained by the
frame snapshot and submitted native texture. `snapshot.window` is null or
`{binding,selected,points}`, `points` the selected Curve anchors that frame shows (see Curve
Window controls).

Each `view.pointer` also carries an increasing native `event` sequence. On a native left down,
the engine retains that event's connection, instance, successful presentation and exact frame
snapshot **before** sending the notification. The desktop claims it once:

```json
{"binding":2,"kind":"down","event":41}
```

Client coordinates, tags and project revisions cannot supply or replace down evidence. A down
must hit a visible control, outline or shape body inside the actual current-A picture. A soft or
bilinearly mixed A/B sample remains eligible; pure B does not hit or draw a stroke. Mix is
eligible except at pure B; Difference allows the whole picture. Blank/right clicks do not
edit or create history. Hit priority is selected first, then the last supported Window in the list. Within a window, explicit handles win;
overlapping handles choose the nearest device centre, with stable local order breaking ties.

Down returns immediately with `{binding,capture,sequence,phase:"arming",selected,event,
revision,keys}`. The server then freezes playback at the **clicked timeline frame**, waits for
the worker acknowledgment and a matching successful native presentation, and sends
`window.state` with `phase:"armed"`. Worker acknowledgment or a queued texture alone cannot
arm or write history. Arming is bounded to 15 seconds; failure sends `phase:"refused"` and
`reason`. The same RPC connection remains free to send up, Esc, unbind, or transport commands
while this is pending. Legal external transport intent cancels arming before waiting for the
transport command turn, so a late freeze cannot rewind a newer seek.

`window.state` is sent only to the binding owner, on arming, armed, refused, or ended, with:

```json
{"binding":2,"capture":1,"sequence":5,"phase":"armed","reason":null,
 "selected":"w2","event":41,"revision":12,
 "keys":{"pan":0,"tilt":3,"clock":"source","frame":10},"selected_points":[]}
```

`selected_points` are the selected window's selected Curve anchors as that state is sent (empty
for any other shape; see Curve Window controls).

`selected` is the window actually hit, including when it differs from the originally selected
row. Accept that server selection in the list **without sending another bind**. Keep the same
binding across server-owned project revisions; do not rebind on every `project.changed` or
palette interaction notice. Filter notifications by binding/capture and increasing sequence.
`keys.size`, `keys.aspect`, `keys.pan`, `keys.tilt`, `keys.rotate` and `keys.softness`
are optional: an absent field did not participate, while null names a static parameter. Each
present field independently names its captured left key frame. Move retains the original
Pan/Tilt fields. Other controls report only their own participating field. `clock` is `source`, `clip`, or `timeline`; `frame` is the clicked frame in that clock.

If a project change invalidates the bound selection (for example, its grade becomes incomplete),
the server retires that binding and sends its original owner **`window.unbound`**:

```json
{"binding":2,"sequence":8,"revision":13,"reason":"project_changed"}
```

This notification is sent even without an active capture. If a capture exists, its ended
`window.state` comes first; the clear of the worker selection is queued before `window.unbound`.
The sequence shares the increasing Window sequence. Filter by the current binding and sequence,
discard the retired binding, and re-evaluate a project snapshot at least as new as `revision`
before binding again. This event may precede the corresponding `project.changed` notification.
It may also arrive before the matching `window.bind` reply. Retain it by binding/sequence while
that reply is pending, then apply it when the reply identifies the binding; a late bind reply
must not revive a retired binding.
This is necessary even if a refetch already shows a repaired, complete grade. Valid project
changes keep the binding and send no retirement notification; do not rebind on each revision.
Only the original owner receives it. Repeated changes with no selection send no duplicate;
explicit `window.unbind` and owner replacement do not add this notification.

Retirement clears the logical selection, but the desktop must retain its old binding id long
enough to call `window.unbind` and release that Window's native pointer. The server accepts a
retired binding for this cleanup only while its exact connection/binding still owns the Window
pointer claim. Cleanup consumes that claim. A successful new Window bind or an ordinary
timeline `view.pointer` commit replaces or revokes it, including when the same connection takes
the pointer for Image Wipe. Old cleanup must not disable that successor. Source-monitor pointer
changes do not revoke the timeline claim, and failed bind/pointer requests do not consume it.
If the binding retires while its native unbind is being prepared, cleanup still completes; it
does not restore pointer capture. A rejected stale cleanup must not fall back to a global
`view.pointer` off, which could disable a newer owner.

Native moves are consumed by the server, with consecutive pending moves coalesced. The last
held move is consumed before native up/lost capture, even if a client echo wins the session
lock before the background task. The desktop may echo `{binding,capture,kind:"move",event}`
to synchronize and obtain `phase:"arming"|"armed"`; the echo supplies no position. Moves
during arming wait and cannot write. After capture begins, movement continues beyond the
picture or comparison divider using the original native map and original values.

Down copies the original **entire windows array** and independently selects the participating
parameter left key indices: the last key at/before the clicked clock frame, or the first key before all keys.
For Move, each update writes that original array with `pan = original_pan + 100*(u-down_u)` and
`tilt = original_tilt - 100*(v-down_v)`, where `(u,v)` are normalized oriented-picture
coordinates before clip placement. Other windows, keys, interpolation and Bezier handles are
preserved. The outline/hit remains at the displayed interpolated mask; numeric controls edit
the chosen left key. There is no interpolation compensation or auto-key, so between two keys
the displayed movement may be partial.

Circular uses the model's local radius r=.25, and both shapes use half feather f=Soft1/400.
Circular Size handles lie at (+/-r,+/-r), Aspect handles on the four axes, Rotate at (0,-.75r),
and Soft1 on the outer boundary at a local 30-degree ray. Gradient uses its y=0 boundary,
y=+/-f feather lines, centre Move, bottom Rotate arrow at (0,r), and Soft1 handles at (-r,-f)
and (r,f). These positions and increments are project choices, not published Resolve algorithms.
Size0 has no invertible control geometry; numeric Size restores it. Soft0 handles remain
available; a collapsed inner feather circle at Soft100 is not drawn. The feather circles and
lines are display only, like the Linear/Polygon guides: a click on one hits only what lies
under it otherwise (the body, a handle, or nothing), never the ring itself; the Soft1 handles
are the softness controls.

Drag geometry uses the actual down-frame interpolated/clamped transform E; writes use the
original left-key value L plus the observed delta, clamped to the model bounds. Size scales
about the centre; Aspect changes by +/-50*log2(axis stretch) with a positive bounded stretch.
Soft1 changes by 400 times the local normal displacement (the captured side for Gradient).
Rotation removes clip placement, measures in picture-height units about the evaluated centre,
and accumulates adjacent observed angles **before native Move coalescing**. Its compact frame/map
proof runs retain event sequences: the existing arming boundary permits pre-arm playback,
while every post-arm contributing run must satisfy the original frozen-frame/source checks.
Passing through the centre (within one device pixel of it) holds the accumulated angle and
resets its next angular baseline.
No client coordinates or control/angle declarations are accepted by `window.input`.

The desktop's numeric controls show/edit left-key values through the shared palette gesture
queue. A Window field intention resolves to a whole-array wire edit only against the confirmed
predecessor; key ownership follows the actual array field, not just the `windows` container.
Esc snapshots that confirmed whole array. Window selection or a participating key change
permanently retires old callbacks. Grade completeness gates native binding, not numeric editing.

`{binding,capture,kind:"up"}` explicitly finishes without adding a final position. A repeated
up/cancel for the last ended capture is acknowledged. `{binding,capture,kind:"cancel"}` is
Esc: restore the original complete windows array through the same owned gesture, then finish;
an empty restored step disappears from undo. Native lost capture keeps the last successful
move. An external successful edit ends capture and never restores against a fresh revision;
a failed edit does not end it. A live native capture can remain held beyond the normal wire
gesture's 10-second idle limit; multiple moves remain one undo. A no-move click creates none.

Up, lost capture, disconnect, view destruction/replacement, map/placement/source changes,
tool/target changes, project changes and `{binding}` to **`window.unbind`** release capture.
`window.unbind` also clears the selection/overlay. Mouse-up stays paused; playback never
automatically resumes. Ordinary transaction replies and rendered/exported project pixels are
unchanged. Refusals use `-32001` with a narrow `data.reason` such as `binding`, `capture`,
`event`, `map`, `hit`, `selection`, `target` or `stale_revision`; invalid parameter schemas are
`-32602`. The desktop shares one native pointer owner with viewer navigation and Image Wipe.

### Linear and Polygon Window controls

The same binding, native down evidence, arming/freeze, owned gesture, left-key, Esc and undo rules
as Circular and Gradient apply. The worker draws enabled Linear and Polygon outlines through the
displayed (interpolated, clamped) local points, in their stored order; a self-intersecting outline
is filled even-odd and never reordered. Only the selected window draws white handles and grey
feather guides, exactly where its key becomes opaque inside and zero outside: the boundary of the
points on that side at least each edge's extent from that edge (Linear Soft *j*/400 on both
sides, Polygon Inside/Outside Softness/200, local units, so they follow rotation and aspect).
Edge offsets meet in mitres; about a vertex where the outline turns away they are arcs (drawn as
device chords within 1/16 pixel); pieces nearer another edge are dropped, so an inner guide never
leaves the window and disappears when the shape cannot hold its inside softness. Guides are
display only and never hit. Every other window is a grey outline. Size 0 draws nothing.

Handles (RM20 p. 3193): **Linear** has white corner handles, white side handles at each side's
middle, and one magenta softness handle per side on its outer guide, 3/4 of the way from that
side's first point. A **Polygon** has a white handle at each point and no softness handles; its
Inside/Outside Softness are numbers only. Within the selected window, an explicit handle wins,
then a Polygon edge (insert), then the body (move); overlapping candidates choose the nearest
device distance (to a handle's centre, or to an edge segment), then the lower local index.
Linear edge strokes and every unselected window's stroke and even-odd body move the window.

Down `keys` report the participating left keys. A corner or point reports
`"points":[{"point":i,"x":frame|null,"y":frame|null}]`; a Linear side handle reports its two
points; a Linear softness handle reports `"softness"` and `"edge":j` (Soft *j*+1, the side from
point *j* to the next). Points and side handles write `L + delta` to each participating x/y left
key, where delta is the pointer displacement through the captured displayed transform's inverse,
clamped to the coordinate bounds. A softness handle writes `L + 400 * (delta . n)`, n the side's
outward local unit normal at down, clamped to 0–100.

**Insertion.** A down on a selected Polygon's edge inserts one point into that edge for the whole
animation, at the share s (clamped to .001–.999) of the clicked spot along the displayed edge.
The point count is the same on every frame; every other Param is kept. The new x and y are the
exact sums `(1-s)*A + s*B` on the union of the two ends' existing key frames (Fixed, Linear,
Hold, and Bezier easings sharing one time parameterization are supported, including mixtures
that reduce to these), so the shape is unchanged at every instant. Otherwise the whole down is
refused with `data.reason:"insert"` and
`data.topology:{why,axis,points,frames,clock}`: `why` is `jump` (a held jump during a continuous
change), `timing` (different non-linear easings), `overshoot` (an original curve leaves the
coordinate range and is clipped), `range` (the new coordinate would), or `encoding` (the exact
split needs a key handle outside 0–1); `points` are 0-based point indices, `frames` the key
interval in `clock` frames. A Polygon at 128 points refuses with `{why:"maximum",most:128}`.
Nothing is baked, dropped or approximated. The successful down reports `"inserted":i` with the new
point's keys. The insertion is the capture's first owned step once armed, so a drag moves the new
point in the same undo step and Esc restores the original list. A click released before arming
completes still inserts once, as one step against the unchanged down revision, if the native left
button was actually released; otherwise nothing is written.

**Deletion.** A native middle-button down is retained apart from left captures, with its frame
snapshot, until its release. `{binding,kind:"delete",event}` names that down; it is claimed once
by its own connection and only after an unmoved release (`middle_moved` false and the same map).
The engine hit-tests the down's own frame and overlay: only a selected Polygon's point handle
deletes, removing that point (and its Params) from the whole animation as one plain step. A
deletion that would leave fewer than three points is refused entirely with
`data.reason:"delete"` and `data.topology:{why:"minimum",least:3,shape:"polygon"}`; the window
is not deleted.
A moved middle gesture is viewer pan (`data.reason:"moved"` if named), another hit is `hit`, and
an active capture is `capture`. These handle positions, increments, the insertion rule and the
point-count rule are project choices; Resolve instead makes an animated Polygon's points pop on
and off at keyframes (p. 3194).

### Curve Window controls

The same binding, native down evidence, arming/freeze, owned gesture, left-key, Esc and undo rules
as the other shapes apply. A new Curve is an empty open draft and shows no controls (RM20
p. 3193); clicks in the viewer draw it.

**Drawing.** The outline is the mask's own flattening of the displayed (interpolated, clamped)
anchors and handles: each edge a cubic `[A, A+A.out, B+B.in, B]`, cut until straight to a quarter
device pixel, never finer than the mask's own tessellation. An open draft has no closing edge
and no body. Only the selected Curve draws white anchor handles and each non-zero Bezier handle as
a display-only line to a smaller white end; a closed one also draws grey Inside/Outside guides
(the exact offsets of that outline at Inside/Outside Softness/200, as Polygon; display only, never
hit) and two magenta softness handles: the inside one on the inside guide at parameter 1/3 of
edge 0, the outside one on the outside guide at 2/3 (each on the side the even-odd mask reads
as inside or outside there, also on a lobe of a self-intersecting Curve). Every other window is
a grey outline; clicking an unselected Curve's outline or closed body selects and moves it.

**Hit priority** within the selected Curve: an anchor or handle end, then an edge, then the
closed body (move), nearest device distance first. A closed Curve's body also takes a down
within 4.5 device pixels of its drawn outline, selected or not ("drag anywhere within or just
outside a curve to move it", p. 3194): below that Curve's own controls, above the windows
underneath, independent of its softness guides. A draft has no body and so no such margin. While a draft is selected, a down that hits
none of its controls (even over another window) draws: it appends a static corner point at the
clicked spot, through the displayed transform's inverse, for the whole animation, and reports
`"inserted":i` with the point's handle keys. A binding may select no window (`selected:null`,
which the desktop uses when Esc leaves a draft): then a down on any window's body or a draft's
outline selects it and moves, and any other down is `hit`.

**Drafting and closing.** A drag that travels at least 4 device pixels (an anchor's radius, at
any viewer zoom) from the down pulls symmetric Bezier handles out of the new point (out = the
local displacement, in = its negative); a shorter wobble keeps a corner. With two or more points, the draft's first point closes it: a
click closes it with a corner there (its handles' left keys go to 0), a drag closes it with the
pulled symmetric handles; no point is added and `closed` becomes true. A one-point draft's first
point is an ordinary point. The draw or close is the capture's first owned step once armed, so
its drag belongs to the same undo step and Esc during it removes only that point or closing (the
rest of the draft stays); a click released before arming completes still draws or closes once.

**Editing** (p. 3194; open drafts too). An anchor drag writes `L + delta` to its x/y left keys
(its relative handles go with it). A handle drag writes the dragged handle's left keys, and turns
and scales the opposite handle by the same rotation and scale (their angle and length ratio
stay); with Alt the opposite handle stays where it is. A zero opposite handle stays zero; a
handle dragged from zero has no direction, so its opposite stays. Alt with a drag on a corner
(both handles zero as displayed) pulls a symmetric pair; Alt with a system double click on an
anchor writes its handles' left keys to 0 (a corner), then a drag moves it. Down `keys` report
`"points":[{"point":i,"x","y"}]` for an anchor and `{"point":i,"out_x","out_y","in_x","in_y"}`
for its handles. A softness handle writes `L + 200 * (delta . n)` to Inside or Outside Softness
(reported as `"inside"` or `"outside"`), n the local unit normal at down pointing away from the
outline on that handle's side, clamped to 0–100.

**Insertion.** A down on a selected Curve's edge splits that cubic at the parameter of the
nearest point of the cubic itself (clamped to .001–.999) for the whole animation, by de Casteljau:
the new anchor and its two handles, and the two neighbours' shortened facing handles, are exact
fixed combinations of A, A.out, B.in and B on the union of their key frames, so the curve is
unchanged at every instant. Refusals, `"inserted"`, the first owned step and the unarmed click
are as for Polygon (`topology.points` name anchors); a Curve has no point maximum.

**Deletion.** A middle tap on a selected Curve's anchor, including an open draft's first point,
removes it from the whole animation as one plain step. A closed Curve keeps at least two points:
otherwise the whole delete is refused with `data.topology:{why:"minimum",least:2,shape:"curve"}`
and the Curve stays closed; an open draft may become empty. Drawn points are static, and the pull
threshold, the margin just outside, handle placements and the linked rotation and scale are
project choices.

**Multi-point selection** (p. 3195; closed Curves and drafts, not Polygons). A down with Shift
held while a Curve is the selected window, anywhere on the picture, is a band: it hits no
control (`keys` has only `clock`/`frame`), draws a display-only white rectangle from the down to
the pointer while armed, and on release selects the anchors it encloses as that frame displayed
them, each counting within its 4 device pixel radius (so a Shift click on one anchor selects
it). The band replaces the selection; one enclosing none clears it; Esc during it keeps the
previous selection. Selection is not part of the project or its history and is never sent by a
client; the selected anchors are drawn amber. With two or more selected, a display-only white
box stands 8 device pixels off their bounding box (axis-aligned on screen) with blue corner and
side handles. **Hit priority** with that box: its handles (nearest first), then anywhere inside
it (`BoxMove`, over the Curve's own anchors, handles and edges), then a down outside it within
14 device pixels of a corner (rotation), then the Curve's own controls as above; a middle tap
looks through the box to the anchor under it. Dragging inside moves the selected anchors
(`L + delta` to their x/y left keys, handles kept); a corner scales them uniformly and a side
stretches them along its axis so that the handle follows the pointer (along the corner's down
offset from the box centre, or along the side's axis: in device pixels, the box's 8 pixels off
the anchors do not scale, and a down offset reaching less than one pixel past them counts as
one); the rotation turns them by the angle the pointer turns about the centre; all about the box
centre in canvas pixels (factors never below 0). Each map is applied in full to the displayed anchors and by its
linear part to their relative handles, writing each field's `L + delta`, clamped; `keys` reports
every participating anchor (`x`/`y`, and `in_*`/`out_*` for a transform). It is one owned
gesture: one undo step, Esc restores the whole list. A down whose frame does not show the
current point selection is refused `selection`. The selection lasts through its own drags and
undo/redo while that Curve keeps its anchor count; a changed count, another selected window, a
new bind, or any other down clears it. When a project change (an undo or redo, or another
client's edit) clears it, the binding owner is sent **`window.points`**
`{binding,sequence,revision,selected_points:[]}` (the sequence shared with `window.state`), so a
count kept from `window.state` follows. `window.input` `{binding,kind:"clear_points"}` (Esc)
clears it and answers `cleared`, the number it held (0 if none, for the desktop then to leave a
draft). `{binding,kind:"delete_points"}` (Backspace) removes the selected anchors from the whole
animation as one plain step, all or none: a closed Curve keeps at least two, otherwise
`data.topology:{why:"minimum",least:2,shape:"curve"}` and the selection stays; none selected is
`{reason:"points"}`; during a capture `{reason:"capture"}`. Box padding, the rotation reach, the
centre pivot and the anchor radius of a band are project choices.

## Window tracking

T24: the window tracker of the Color page (Resolve 20, chapter 140, pp. 3229–3255), the cloud
tracker and the point tracker of `columbina-track` (Q7). IntelliTrack is not offered; the
stabilizer of the Edit and Cut pages is The stabilizer, below.

**What a window keeps.** A tracked window has

```json
"tracking": {"mode": "clip", "crosshairs": [[0.5, 0.5]],
  "data": {"anchor": [639.5, 359.5], "frame_size": [1280, 720],
    "components": {"pan": true, "tilt": true, "zoom": true, "rotate": true, "perspective": false},
    "curves": {"pan": {"12": 3.25}, "tilt": {"12": -1.5}, "zoom": {"12": 1.01},
               "rotate": {"12": 0.02}, "aspect": {"12": 1.0}, "shear": {"12": 0.0},
               "yaw": {"12": 0.0}, "pitch": {"12": 0.0}},
    "confidence": {"12": 0.97}, "points": [{"12": [600.0, 300.0]}],
    "keys": {"20": {"pan": 4.0, "tilt": 0.0, "zoom": 1.0, "rotate": 0.0, "aspect": 1.0,
                    "shear": 0.0, "yaw": 0.0, "pitch": 0.0}}}}
```

- `mode`: `clip` (the default) or `frame`, how a change made by hand applies (p. 3236), kept
  with the window so that a drag in the viewer does what the palette shows.
- `crosshairs`: the point tracker's crosshairs at the frame its next track starts from, in
  normalized picture coordinates (0 to 1, y down); at most 64; left out when empty.
- `data`: `curves` hold, per component, the motion from where the window was placed at each
  tracked frame (the tracker graph, p. 3236); a frame between samples takes the line between
  them, one before the first or after the last takes that sample (p. 3232). `pan`/`tilt` are
  pixels of `frame_size`, `rotate` radians clockwise, `zoom`/`aspect` factors, `shear`,
  `yaw`/`pitch` (per pixel) the rest of Perspective 3D. `confidence` is 0–1 per tracked frame;
  `points` are the crosshairs' paths; `keys` are Frame mode's keyframes. Frames are those of
  the grade's clock: source frames for a clip (T3c). Every number must be finite, zoom and
  aspect positive, frames within ±(2^53−1), `frame_size` at most 16384 a side and not 0 once
  anything is tracked; otherwise the edit is refused with `out_of_range` and
  `what: "windows.tracking.*"`.

**Where a tracked window is.** With `A(f)` the window's own Transform (the map above, local to
normalized picture), `T(f)` the tracked motion and `K(f)` Frame mode's keyframe about the
tracked anchor (both homographies in pixels of `frame_size`, see `Motion` in
`columbina-track`), and `S` from those pixels to normalized coordinates (pixel `(i, j)`'s centre
at `((i+0.5)/W, (j+0.5)/H)`):

`picture(x, f) = S · K(f) · T(f) · S⁻¹ · A(f) · x`

So the window's own Transform and its keyframes apply first, in the window's untracked place,
then the track, then Frame mode. The frames are tracked upright at the picture's aspect, so
this does not depend on the size the picture is shown at. A mask point is taken back through
the inverse homography; beyond the vanishing line of a Perspective 3D track (where its third
coordinate is not positive) none of the window is there, before Invert. This order is the
project's reading of the manual (pp. 3232, 3236); Resolve publishes no formula.

**On the viewer.** The window controls (above) are drawn, hit and dragged through the same
composition. In **Clip** mode a drag is read back through the track and changes the window's
own Transform (its left key, as before), so the window moves the same way along its whole
path. In **Frame** mode (p. 3236: "changes you make to the position or shape of a window
create a keyframe", for rotoscoping, pp. 3250–3252) a change of the whole window (Pan, Tilt,
Size, Aspect, Rotate) becomes a tracker keyframe at the playhead, the change as it is seen
there, and the Transform is kept; a drag of points of a Linear, Polygon or Curve window keys the
coordinates it changed at the playhead (a linear key at the value shown there plus the change,
other keys kept) and sets the tracker keyframe there at its motion, so the graph's ruler shows
it. A window never tracked is keyed too (p. 3250): its `data` is first set up on the frames a
track of its clip would have (below), anchored at its centre at the playhead; the window of a
grade that is not a clip's moving picture is changed as in Clip mode. Softness, and points added
or a Curve closed, apply to the whole clip. The controls are affine: a Perspective 3D track is
drawn by its derivative at the window's centre, exact there; the mask follows the full
homography.

**`track.start`** `{grade, node, window, revision, frame, direction, tracker?, components?}`:

- `grade` must be a clip's grade whose media has a moving picture: a timeline or group grade,
  a title or colour, or a still is refused with `reason: "untrackable"`, as is a window that is
  off or an unfinished Curve. `revision` must be the project's (`stale_revision`). `frame` is
  the playhead in the grade's clock (source frames) and must be within the frames the clip
  shows (`reason: "frame"`).
- `direction`: `forward` (Ctrl+T), `reverse` (Alt+T), `forward_and_back`, `one_forward`
  (Alt+→), `one_reverse` (Alt+←) (pp. 3231, 3236), on the timeline: a clip played backward is
  tracked backward in its source. A clip with speed points is tracked the way that the segment
  goes in which the picture of `frame` is first shown; a freeze goes as the next segment that
  plays, or, where none does, as the last before it. A track ends at the first or last frame
  the clip shows, which a clip with speed points may show anywhere between its ends.
- `tracker`: `cloud` (the default) or `point`; the point tracker needs at least one crosshair
  (`reason: "no_points"`). `components` are the boxes (p. 3235), default Pan, Tilt, Zoom and
  Rotate on and Perspective 3D off; a track writes all eight curves, those off at no motion.
- One track goes on in an engine at a time (`reason: "busy"`).

The answer comes at once: `{job, first, last, frame_size, direction}`. The track then runs on a
thread of its own: the clip's media (its proxy where usable) decoded on the processor, upright,
scaled to at most 720 lines at its own aspect (`frame_size`; pixels are square, as the engine
shows every picture: the project keeps no pixel aspect), as luma at a fixed scale. A
window tracked before keeps its data and the track continues it from the motion at `frame`
(p. 3232); the frames it reaches are overwritten (p. 3231). The track so far is written into the
window by `set_node` as a change of one native gesture of the connection (`project.changed` to
everyone, `track.progress` to it): the viewer shows the window following, and the whole track is
**one step to undo**. As each write carries the window's whole track, writes are 150 ms apart
while it is short and further apart as it grows: at least its size in bytes over 2 MB/s, and five
times as long as the last write held the engine, but never more than 1 s apart (a track of
10 000 frames writes about 1.75 MB, so about every 0.88 s).

`track.state` ends it: `done`; `stopped` with a `reason`; `failed` with `no_features`,
`no_points`, `missing_frame` or `cannot_read`, and a `message`. The reasons of `stopped`:

| `reason` | why |
|---|---|
| `stop` | `track.stop` (Ctrl+Alt+T), or the Stop button |
| `disconnected` | the connection that started it went |
| `stale_revision` | the project was changed by anyone (the track's next write was not on the revision it last wrote), or Undo or Redo |
| `stale_gesture` | the track's gesture was ended or replaced while the project stayed as the track last wrote it |
| `gesture_owner` | the gesture was not the connection's (not expected: a track writes only its own) |
| `project_changed` | its write was refused with no reason given |
| any other | its write was refused for that reason, as `window` when the window was deleted or `target` when its node or clip was |
Whatever the end, what was written stays as its own undo step (an Undo during a track takes it
away); a track that wrote nothing makes no step. Frames where the tracker lost the subject are
taken off the curves (a line bridges them) and counted in `lost`.

**`track.edit`** `{grade, node, window, revision?, edit}`, one step to undo each:

| `edit` | does (manual) |
|---|---|
| `{"kind":"clear","from":f,"to":g,"components"?:[...]}` | Clear Selected Track Data: the samples of those curves (all where left out) taken away, a line across (p. 3238) |
| `{"kind":"interpolate","from":f,"to":g,"components"?:[...]}` | the samples strictly between made the line between their values at `f` and `g` |
| `{"kind":"reset"}` | Reset Track Data on Active Window; Frame mode's keyframes stay (p. 3238) |
| `{"kind":"mode","mode":"clip" or "frame"}` | Clip/Frame (p. 3236) |
| `{"kind":"add_key","frame":f}`, `{"kind":"delete_key","frame":f}` | Add Keyframe: a Frame mode keyframe at the motion there, and a key at `f` of every coordinate of the window's points at its value there, so later changes interpolate from there (p. 3251); a window never tracked is first set up on its clip's frames, anchored at its centre at `f` (p. 3250), and one of a grade that is not a clip's moving picture is refused (`reason: "untracked"`). Delete Keyframe: the keyframe and the points' keys at `f` taken away, a coordinate left with none keeping its value there (pp. 3238, 3251) |
| `{"kind":"crosshairs","points":[[u,v],...]}` | the point tracker's crosshairs: Add Tracker puts one at `[0.5,0.5]`, Delete Tracker takes one away (p. 3238) |
| `{"kind":"paste","from":"w2"}` | Paste Track Data from another window of the node, as the same motion of the frame about this window's own anchor (p. 3233); `reason: "nothing_to_paste"` if it has none |

Copy Track Data is the client's: it remembers the window to paste from. A window preset never
stores `tracking` (T23). Not yet: Interactive Mode's point cloud editing, the crosshairs and
motion path drawn on the viewer (Show Track) and dragged there, the outline drawn through a
Perspective 3D homography, tracking across a transition's handles, timeline and group grades,
and the move of tracking frames when a grade is copied to another clip with its keyframes.

**The patterns of a Tracker** (T17b). `track.start` `{fusion: {timeline, clip, node,
trackers?}, revision, frame, direction}` follows the patterns of the `tracker` node `node` of
the composition of the clip through the frames of the clip, and writes their paths (see
Compositions, The Tracker). A request gives a window (`grade`, `node` and `window`) or `fusion`,
one of the two, and `tracker` and `components` with a window alone; anything else is `-32602`
with `reason: "fusion"`. The track goes as a track of a window does: one at a time in an engine
(`busy`), `revision` the project's (`stale_revision`), answered at once, run on a thread of its
own, written as the next change of one native gesture of the connection that asked (any client:
`desktop`, `agent` or `cli`), as often as a window's track is written, **one step to undo**;
`track.stop`, the same events, and the same endings and reasons of `stopped` (the table above).

- `trackers`: the places in the node's `trackers` of the patterns to follow, each followed once;
  left out, every pattern that is `enabled`. Refused: no such clip, a clip without a composition
  or a composition without that node (`target`); a node of another kind (`wrong_node`, with
  `node` and its `kind`); a place that the node has not, or of a pattern that is off
  (`tracker`, with `tracker`, the place); no pattern to follow (`no_trackers`); a clip that has
  no moving picture of media, a title, a colour or a still (`untrackable`); a `frame` outside the
  frames the clip shows (`frame`).
- `frame` and `direction` are a window's: `frame` is the playhead as the keys of the clip count
  frames (of media, its source frames, which are the frames of the paths), and `direction` goes
  on the timeline, so that a clip played backward is tracked backward in its source. A clip with
  speed points is tracked over the source frames from the first that it shows to the last.
- **What is read** is the clip's own media, as a window's track reads it (its proxy where
  usable, upright, at most 720 lines at the picture's aspect, as luma): the picture of its
  `media_in`. **Not the picture that comes into the Tracker**: the nodes before it (a
  Transform, a keyer, a mask) are not seen by the track, which follows the source as it is.
- **Where each pattern starts**: where its path has it at `frame` (on the line between two of
  its frames, as a path is read), or at `pattern.x` and `pattern.y` where it has no path. A
  pattern whose middle lies outside the picture there is lost at once.
- **How it is followed**: each pattern on its own, by the pyramidal Lucas–Kanade of the point
  tracker with a square window, the largest of an odd side within its box in pixels of the
  frames read (`pattern.width · W` by `pattern.height · H`), from 7 × 7 to 63 × 63. Its search
  area is centred where it was in the frame before and it is to stay within it: its middle
  moves at most `(search − pattern) / 2` across and down from a frame to the next (and half a
  pixel more), none where the search area is no larger than the box; the pyramid has as many
  levels as the farthest reach needs, at most 6. Each frame the window is taken from the frame
  before (Fusion's Adaptive Mode Every Frame), and the pattern is looked for first where it
  would be if it went on as it went. **A pattern is lost**, and is followed no further that way,
  where its window is too flat, where it leaves the frame, where tracked back it lands more than
  a pixel from where it was, where its windows in the two frames correlate below 0.7, and where
  it is found beyond its search area.
- **What is written**: each frame at which a pattern was found, and the frame that it started
  from, become places of its path, the pixel `(i, j)` of the frames read being the place
  `[(i + 0.5) / W, 1 − (j + 0.5) / H]` (the half pixel of the paths, The Tracker), written to
  the seventh decimal. Those frames are overwritten and the other frames of the path are kept;
  the frames after a pattern was lost keep what they had. The write is `set_fusion_node` with
  `params: {"trackers": [...]}`: the node's whole list as the project has it, with those
  paths. Every client sees the paths grow; a track that found nothing beyond the frames that
  its patterns started from writes nothing.
- The answer is `{job, first, last, frame_size, direction, trackers}`: `frame_size` is the
  `[width, height]` of the frames read (the analysis size: a pixel of it is as fine as a path
  is followed), `direction` the way in the source, and `trackers` the places of the patterns
  followed. `track.progress` adds `following`, the places of the patterns still followed on the
  way going on, and its `lost` counts the patterns lost so far. `track.state` adds `trackers`,
  `[{tracker, frames, lost}]`: for each pattern followed its place, at how many frames it was
  found (the frame it started from not counted), and the frames at which it was lost (at most
  one each way). Its `tracked` is the first and the last frame written into a path, or `null`;
  `frames` the frames stepped through, and `lost` the patterns lost.

Not yet: tracking the picture that comes into the Tracker through the nodes before it, and a
pattern kept from its first frame (Fusion's Adaptive Mode None) or by its best match.

**The region of a Planar Tracker** (T19). `track.start` `{planar: {timeline, clip, node},
revision, frame, direction}` follows the region of the `planar_tracker` node `node` of the
composition of the clip through the frames of the clip as a plane, and writes its `path` (see
Compositions, The Planar Tracker). A request gives one of a window, `fusion` and `planar`, and
`tracker` and `components` with a window alone; anything else is `-32602` with `reason:
"fusion"`. The track goes as a track of a Tracker does: one at a time in an engine (`busy`),
`revision` the project's (`stale_revision`), answered at once, run on a thread of its own,
written as the next change of one native gesture of the connection that asked (any client),
**one step to undo**; `track.stop`, the same events, and the same endings and reasons of
`stopped`; `frame` and `direction` as a window's, and the same frames read: the clip's own
media, the picture of its `media_in`, **not the picture that comes into the Planar Tracker**.

- Refused: no such clip, a clip without a composition or a composition without that node
  (`target`); a node of another kind (`wrong_node`, with `node` and its `kind`); a clip that
  has no moving picture of media, a title, a colour or a still (`untrackable`); a `frame`
  outside the frames the clip shows (`frame`); and a region that cannot be followed where the
  track starts (`region`): fewer than three places, less than a pixel of the frames read in
  area, none of it within the picture, or a plane that the path flattens at the reference frame,
  which cannot be put back.
- **Where it starts**: the region as it was drawn at the reference frame, moved by the motion of
  the path at `frame`, between two of its frames as the path is read there (Compositions, The
  Planar Tracker); where the path has no frame, the region as it was drawn.
- **How it is followed**: by the cloud tracker of a window (Q7): the features within the region
  are found and followed by pyramidal Lucas–Kanade, and the motion of the plane from `frame` is
  fitted to those that agree (RANSAC, then least squares reweighted by Huber's weights), as a
  homography with the `motion` `perspective` and as a shift, a turn and a size with the others;
  of that, the parts that `motion` names are kept, about the middle of the region as it was
  drawn: the shift alone with `translation`, the shift and the turn with
  `translation_rotation`, all three with `translation_rotation_scale`. A frame at which too few
  features agree is lost there: it is not written, and the track goes on, the features found
  anew where the plane was last; a track ends `failed` with `no_features` where the region holds
  nothing that can be followed at `frame`.
- **What is written**: each frame at which the plane was found, and the frame that it started
  from, become frames of the `path`: the motion from the reference frame, put after the
  homography that the path has at the reference frame (so that a path tracked from the reference
  frame has the motion itself), made a homography of places (the pixel `(i, j)` of the frames
  read being the place `[(i + 0.5) / W, 1 − (j + 0.5) / H]`), written to the ninth decimal.
  Those frames are overwritten and the other frames of the path are kept. The write is
  `set_fusion_node` with `params: {"path": {...}}`, a patch of the path with the frames that it
  has not as they were found (a frame already as it was found is not sent again): every client
  sees the path grow, and the inverse of each write gives the frames that it put `null`, which
  takes them away. A track that finds every frame as the path has it writes nothing.
- The answer is `{job, first, last, frame_size, direction}`, as a window's. `track.progress`
  is `{job, frame, timeline_frame, done, total, lost, revision}`, `lost` the frames at which the
  plane was lost so far; `track.state` has `tracked`, the first and the last frame written into
  the path, or `null`, `frames` the frames stepped through and `lost` those of them at which
  the plane was lost.

Not yet: tracking the picture that comes into the Planar Tracker through the nodes before it,
Fusion's Hybrid Point/Area tracker and its Track Channel, the Affine motion, and a region that
is not set whole (its points and the corners take no keys).

## The stabilizer

T18a: the stabilizer of the Edit and Cut pages (Resolve 20, pp. 633–634 and 1064–1065), its
mathematics in `crates/track/src/stabilize.rs`, what a clip keeps of it in
`crates/model/src/stabilize.rs`, its measure in `crates/server/src/session/tracker/stabilize.rs`
and its drawing in `crates/compose/src/fusion.rs` (The stabilizer).

**What a clip keeps.** A clip of a track of picture may have

```json
"stabilize": {"method": "similarity", "camera_lock": false, "zoom": true,
  "cropping_ratio": 0.5, "smooth": 0.25, "strength": 1.0,
  "analysis": {"method": "similarity", "size": [1280, 720], "path": {
    "0": [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0],
    "1": [2.5, -1.25, 1.001, 0.002, 1.0, 0.0, 0.0, 0.0]}}}
```

| field | is | range, and what a clip is given at first |
|---|---|---|
| `method` | how much of the motion of the picture is taken to be the camera's: `perspective` (all of a homography), `similarity` (a shift, a turn and a zoom) or `translation` (a shift alone) | `perspective` |
| `camera_lock` | Camera Lock: the camera is taken to have stood still where it was at the first frame of the analysis; Smooth and the Cropping Ratio then have no say | `false` |
| `zoom` | Zoom: the picture is enlarged about its middle, by one factor for the whole clip, until no frame shows an edge; never by more than one over the Cropping Ratio | `true` |
| `cropping_ratio` | the share of the frame about its middle that the corrected picture always covers: at 1 nothing is corrected, lower values let the stabilizer do more; a frame whose correction would leave less is corrected only as far as it may be | 0 to 1 (`stabilize.cropping_ratio`); 0.5 |
| `smooth` | how much the path of the camera is smoothed: each of its numbers averaged over its neighbours by the weights of a Gaussian whose standard deviation is `smooth · 40` frames (ours: the manual gives no measure); at 0 nothing is corrected but by Camera Lock | 0 to 1 (`stabilize.smooth`); 0.25 |
| `strength` | how much of the correction is made: 1 all of it, 0 none, −1 its opposite, which gives a still picture the shake of the clip | −1 to 1 (`stabilize.strength`); 1 |
| `analysis` | what was measured of the clip (below); left out before it is measured, and nothing is then corrected | `stabilize.analysis` |

The controls are numbers that take no keys. Where `stabilize` is left out the clip shows its
source as it always did. The analysis is `{method, size, path}`: `method` the Method that the
motion was measured for, `size` the `[width, height]` of the frames measured (upright, at most
720 lines at the picture's aspect, as a track reads them; 1 to 16384 a side), and `path`, for
each frame of the source (as the keys of the clip count frames: its source frames), the motion
of the whole picture since the first frame measured, about the middle of the frame, as the eight
numbers of `Motion` in this order: `pan`, `tilt` (pixels of `size`, x right and y down from the
top left corner of the picture, a pixel one unit wide, so that the middle is `[width / 2,
height / 2]`), `zoom`, `rotate` (radians, clockwise on the picture), `aspect`, `shear`, `yaw`
and `pitch` (per pixel), as the curves of a tracked window are. An analysis has one frame at
least, frames within ±(2^53−1), and finite numbers with `zoom` and `aspect` above 0
(`out_of_range`, `stabilize.analysis`); `track.stabilize` writes the shifts to 1e-4 of a pixel,
`zoom`, `rotate`, `aspect` and `shear` to 1e-8, and `yaw` and `pitch` to 1e-12.

**What needs a new analysis.** The analysis holds the motion as it was measured, not what the
controls make of it: a change of Camera Lock, Zoom, the Cropping Ratio, Smooth or Strength is
drawn at once from the analysis that the clip has (the stabilizer works the whole clip out anew
from it, and nothing is measured again for them). A client sets such a change by
`set_stabilize_settings`, which sends the controls that change alone and keeps the analysis as
it is, rather than by `set_stabilize`, which sends the whole analysis again (a long clip's is
megabytes). The Method is the one control that asks for a new one, as the manual has it chosen
before Stabilize is pressed: the motion is measured as a homography for Perspective and as a
similarity for Similarity and Translation. An analysis measured for another Method than the
clip's is kept and still drawn, by the part of its motion that the clip's Method corrects
(Translation of a Similarity analysis is exact; Perspective of a Similarity analysis corrects
no perspective); a client shows that the clip is to be measured again where
`analysis.method` is not `method`.

**The frames.** The analysis counts the frames of the source, so the clips that an edit makes
of a clip keep it as it is and put each picture of the source where the clip put it: a trim,
a blade (both halves), a copy, a slip or a slide, a change of speed or of direction, speed
points and a freeze. The whole analysis is stabilized as one path, whatever part of it the clip
shows; a frame before its first frame is put as the first, and any other that it has not as the
frame before it. A `replace` edit moves the frames of the analysis to those of the new source as
it moves the keys of the grade (Keyframes Aligning Source Timecode): the same frames for the
same media, and the frames of another rate for media of another rate. A title, a colour and a
still have no frames of a source, and are not stabilized whatever they keep.

**Where it is drawn.** The stabilizer is done after the composition of the clip and before its
grade, as Resolve does the Fusion page before the stabilization of the Inspector: what it
stabilizes is what comes out of the composition (the source, of a clip without one). At a
frame, `resolve` works out from the analysis, for the Method and the controls of the clip (its
whole path at once, kept until they change), the transform of the frame of the source that the
frame shows: a 3×3 matrix acting on `[x, y, 1]`, row by row, in shares of the picture (x of its
width and y of its height from its top left corner, y down), which puts each point of the
picture where the stabilizer puts it (`Layer::stabilize`, none of a clip that has no analysis).
Where it moves the picture, the layer has a composition (`Layer::fusion`): the clip's own, or
the one that a clip has at first, with a node put after its last node, `media_out.stabilized`
(an id with a dot, which no node has), that reads what the `media_out` read and draws it
through the transform, and the `media_out` reads that node. So the grade, the `transform`, the
`crop` and the `composite` mode of the clip are done to the picture stabilized, in that order;
but every `media_in` is the source as it is, and no node of the composition reads the picture
stabilized. The Fusion page sees the picture as it was shot: the Fusion view (`viewer.fusion`,
and `view.sample` and `scopes.statistics` with `fusion`) shows the composition, and what comes
out of it, unstabilized, and the patterns of a Tracker (`track.start` with `fusion`) are
followed through the source as the view shows it. The windows of the Color page are drawn on
the picture stabilized, as the grade is done to it, while a track of a window reads the source
unstabilized: a window tracked on a clip that is stabilized does not follow the picture that
it is drawn on (a known limit, left as it is). `track.stabilize` measures the frames of the
source, so the analysis of a clip whose composition moves the whole picture (a `transform`, a
`tracker`) is not the motion of what is stabilized. The node is drawn as a `transform` of the
picture that comes out of the composition would be, by one pass more (Compositions in the
picture): what the picture is not moved over is transparent and shows the tracks below, and
what is moved beyond the frame is cut away. The map of Similarity and Translation is affine; that of Perspective is
projective, the place of each pixel divided by the third row of the map on the card. A frame
where it moves nothing (a Strength of 0, a still camera) is drawn as the clip without it, to
the bit, by the same passes.

**`track.stabilize`** `{timeline, clip, revision, method?}` measures the motion of the whole
picture of the clip and writes it as the analysis of its stabilizer. It goes as a track does
(Window tracking): one at a time in an engine, a track of a window or of a Tracker among them
(`busy`), `revision` the project's (`stale_revision`), answered at once, run on a thread of its
own, `track.progress` while it goes and `track.state` at its end, stopped by `track.stop`, by a
change of the project by anyone (Undo and Redo too) and by the connection going, with the
endings and reasons of a track (the table of Window tracking). What differs:

- `method`: the Method to measure for, which the stabilizer written takes; left out, the
  clip's own, or `perspective` where it has none. Anything else is `-32602`.
- Refused: no such timeline or clip (`target`); a clip of sound, a title, a colour, a still,
  media that the project has not, and a clip that shows no frame of its media (`untrackable`).
- **What is read**: every frame of the source from the first that the clip shows to the last
  (`first` and `last` of the answer, as its keys count frames), in the order of the source,
  whatever the playhead and whichever way the clip plays; the clip's media as a track reads it
  (its proxy where usable, upright, at most 720 lines at its aspect, as luma: `frame_size`).
- **How it is measured**: by the cloud tracker over the whole picture (a region of the frame
  and as much again on each side, so that it holds the frame wherever the picture goes within
  a frame of it), at most 200 features, fitted as a homography for `perspective` and as a
  similarity for the others; started anew every 50 frames from the frame that it reached, so
  that its features are found anew over the whole frame, and, where it has nothing to follow
  (a frame of one colour), at the next frame that has. A frame at which the picture is lost,
  or at which no tracker could start, holds the motion of the frame before it, and is counted in
  `lost`.
- **What is written**: nothing while it goes on. Once every frame is measured, `set_stabilize`
  sets the clip's stabilizer whole: as the project has it (as a clip has one at first where it
  has none), with `method` the Method measured for, and `analysis` what was measured: **one
  step to undo**. A measure that is stopped, or that fails (`missing_frame`, `cannot_read`),
  writes nothing and makes no step: the stabilizer works the whole clip out at once, and has
  no use for a part of it.
- The answer is `{job, first, last, frame_size, method}`. `track.progress` is
  `{job, frame, timeline_frame, done, total, lost, revision}`, told about every 150 ms:
  `frame` the frame of the source reached, `done` the frames measured of `total`
  (`last − first + 1`), `revision` the project's, which does not change while it goes on.
  `track.state` is `{job, phase, reason, frames, lost, frame, revision, analysed, method,
  message?}`: `frames` the frames measured, `analysed` `[first, last]` where the analysis was
  written and `null` where it was not, and `revision` the revision that its write made.

The Inspector of the Edit and Cut pages has the controls and the Stabilize button (T18b). Not
yet: the Camera Gyro and the Stabilizer mode of the Tracker palette of the Color page (pp. 3435–3437), the analysis edited
on the curves of the Color page, and the motion of the picture measured through a transition's
handles (the frames there are put as the nearest frame of the analysis).

## Photos

Schema 6: the photos of the Photo page of DaVinci Resolve 21 and the albums that they are kept
in (`crates/model/src/photo.rs`; their operations in `crates/model/src/ops/photo.rs`). A photo is
a still of the media pool with looks of its own; an album is a list of photos in the order that
a filmstrip shows them. The engine keeps and changes them, grades them as clips are graded, and
draws them at their own size (Drawing photos, below).

**A photo** is

```json
{"id": "p12", "media": "m9",
 "versions": [{"name": "Version 1",
   "grade": {"nodes": [], "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}]},
   "frame": {"crop": null, "angle": 0.0, "turns": 0, "flip_horizontal": false, "flip_vertical": false}}],
 "version": 0, "rating": 0, "flag": "none", "label": null}
```

| field | is |
|---|---|
| `id` | `p` + a number where the engine made it |
| `media` | media of the project whose `facts.video.still` is `true` (`out_of_range` `photo_media` otherwise); it cannot be taken away while a photo is of it (`in_use`, `by` the photo), nor `set_media` to no still |
| `live_video` | the video that plays as the live part of a live photo: media whose picture moves, not a still (`out_of_range` `live_video` otherwise). Written only where there is one |
| `versions` | its looks, one at least, in the order of the version list: each `{name, media?, grade, frame, live_video?, preset?, raw?, lens?, layers?, selection?, effects?, generated?}`. `name` at most 100 characters; `media` the still that the version starts from in place of the photo's own (Apple's render of an edit, the JPEG of a pair of RAW and JPEG; `photo_media` where it is no still), whose picture its frame is of; `grade` a grade as a clip's (see Grades), with no keys and no tracked window, which may begin with the node of the Photo tab (below); `frame` below; `live_video` the video that it plays in place of the photo's (Apple's render of the edit of a live photo; `live_video` where its picture does not move). `media` and `live_video` are written only where they are there; `preset` the last preset of the Photo page applied to it (see Presets of the Photo page), written only where there is one; `raw` how the camera raw that it starts from is developed (see Camera raw) and `lens` its lens corrections (see Lens corrections), each written only where something is set; `layers` its stack of layers, from the bottom to the top, exactly one of them the grade layer (see Layers of photos), written only where it has some; `selection` what is selected of its picture, `{"mask": hash}` (see Selections of photos), and `effects` its effects and detail (see Effects of photos), each written only where there is one; `generated` `true` where its picture holds pixels that a generative model made (the version that Super Resolution makes, see Jobs on photos), written only then. A copy of the look keeps them all |
| `version` | the place of the current version in `versions`, from 0: the look that the photo shows and that the `photo` and `layer` levels of a grade target name |
| `rating` | stars, 0 (unrated) to 5 |
| `flag` | `none`, `pick` or `reject` |
| `label` | a colour label, or `null`: `orange`, `apricot`, `yellow`, `lime`, `olive`, `green`, `teal`, `navy`, `blue`, `purple`, `violet`, `pink`, `tan`, `beige`, `brown` or `chocolate`, the sixteen clip colours of Resolve (Reference Manual 20, p. 756). It must be written, as `null` where there is none |
| `keywords` | its keywords, in order, each once, compared as written (an import puts them in NFC): at most 1000, each of 1 to 255 characters (`out_of_range` `keywords`). Written only where there is one |
| `title` | its title, at most 1000 characters (`title`); none where it is empty, and then not written |
| `caption` | its caption, at most 10000 characters (`caption`); none where it is empty, and then not written |
| `time` | when it was taken, set by hand in place of what its file says: `{"utc": seconds, "offset"?: minutes}`, `utc` the seconds of UTC since 1970-01-01T00:00:00Z from the start of the year 1 (−62135596800) to the end of 9999 (253402300799), `offset` the minutes east of UTC of the clock of the place (60 for UTC+01:00), at most 1080 either way, written only where it is known (`photo_time`). Written only where it is set |
| `place` | where it was taken, set by hand in place of what its file says: `{"latitude", "longitude", "altitude"?}` in degrees (−90…90 north, −180…180 east) and metres above the sea (at most 1000000 either way, written only where it is known), finite numbers (`photo_place`). Written only where it is set |

A photo's `time` and `place`, where they are set, win over what the EXIF of its file says, as
Apple Photos lets a person put both right; where they are not, what the file says is the photo's.
What the file says is read, when a client asks, with `media.metadata` (its `taken` and `gps`).
Media that a photo uses as its live video, or that a version starts from or plays, cannot be
taken away either (`in_use`, `by` the photo).

**A frame** is how the photo is framed in its own pixels, done in this order, as Lightroom and
the Photo page frame a photo: the picture is taken upright (turned by its media's
`facts.video.rotation`); turned clockwise by `turns` quarter turns (0–3), after one or three of
which its width and height change places; flipped as it is then seen, left for right
(`flip_horizontal`) and top for bottom (`flip_vertical`); straightened, turned clockwise by
`angle` degrees (−45…45) about its middle on a canvas of the turned picture's size, the corners
that the turn brings in being empty; and cropped to `crop`, `{x, y, width, height}` in pixels of
that canvas from its top left, or to the whole canvas where it is `null` (which must be
written). A crop is of finite numbers, a pixel each way at least, and within the canvas (to a
millionth of a pixel); nothing keeps it off the empty corners. The photo is of the size of its
crop, each side rounded to a whole pixel. Otherwise `out_of_range` `photo_frame`.

**An album** is `{"id": "l11", "name": "Trip", "parent": "l10", "photos": ["p12", "p13"]}`: `id`
`l` + a number where the engine made it, `name` at most 100 characters, `parent` the album that
it is inside, and photos of the project, each once. A photo may be in any number of albums, or
in none. Albums are inside one another as the folders of Apple Photos hold albums, and one may
hold photos and albums both (a folder is an album with no photos). `parent` is written only
where there is one, and is read as none, the top level, where it is left out or `null`; it is an
album of the project (`missing` `album`), never the album itself or one inside it
(`out_of_range` `album_cycle`), and an album is at most 16 levels down, one at the top being at
level 1 (`out_of_range` `album_depth`).

`albums` is in the order of the tree: each album, then the albums inside it in this order, then
the next album beside it. The albums beside one another, inside one album or at the top level,
keep the order that they have in the list, and are what a place among albums (the `index` of
`add_album` and `move_album`) counts. A project whose albums are written in another order is read
in this one, those beside one another kept in their order; the list is so the same whenever the
tree is, which is what lets the inverses below put it back exactly.

### Operations

| op | fields | inverse |
|---|---|---|
| `add_photos` | `photos: [{photo, index?, albums?: [{album, at?}, ...]}, ...]` | `remove_photos` of them, the last first |
| `remove_photos` | `photos: [id, ...]` | `add_photos` of each where it was, the last first |
| `set_photos` | `photos: [{id, rating?, flag?, label?, keywords?, title?, caption?, time?, place?, live_video?}, ...]` | `set_photos` of the values given as they were |
| `set_photo_frame` | `photo`, `frame` (whole) | `set_photo_frame` of the frame as it was |
| `set_photo_lens` | `photo`, `lens?` (whole, or `null` or left out for none: see Lens corrections) | `set_photo_lens` of the lens as it was |
| `add_version` | `photo`, `look?` (`{name, grade, frame}`, or `null` or left out for a copy of the current one), `index?` | `remove_version` |
| `remove_version` | `photo`, `index` | `add_version` of the look where it was |
| `set_version` | `photo`, `index`, `name?`, `media?` (a still, or `null` for the photo's own), `live_video?` (a video, or `null` for the photo's), `preset?` (the last preset applied, whole, or `null` for none) | `set_version` of the values given as they were |
| `choose_version` | `photo`, `index` | `choose_version` of the one before |
| `set_photo_raw` | `photo`, `raw` (an object of values by ids, or `null` for as its file says) | `set_photo_raw` with the settings as they were |
| `add_layer` | `photo`, `layer` (a layer, see Layers of photos; an empty `id` for `y` + `next_id`), `index?` (its place in `layers` as it is once it is in; where it is left out, where a layer of its kind goes) | `remove_layer` of it |
| `remove_layer` | `photo`, `layer` (an id; not `grade`) | `add_layer` of the layer whole at its place |
| `set_layer` | `photo`, `layer`, `name?`, `opacity?`, `blend?`, `visible?`, `locked?`, `mask?` (a mask, or `null` for none), `content?` (whole, of the same kind) | `set_layer` of the values given as they were |
| `move_layer` | `photo`, `layer`, `index` (its place in `layers` without it) | `move_layer` back |
| `set_photo_selection` | `photo`, `selection` (`{"mask": hash}`, or `null` for none; it must be written) | `set_photo_selection` of the selection as it was |
| `set_photo_effects` | `photo`, `effects` (whole, or `null` for none; it must be written; effects of no group are `null`) | `set_photo_effects` of the effects as they were |
| `add_album` | `album` (empty `id` for `l` + `next_id`; its `parent?`), `index?`: its place among the albums inside its parent, at the end where left out, `descendants?` | `remove_album` |
| `remove_album` | `id` | `add_album` where it was, with `descendants` |
| `set_album` | `id`, `name?`, `photos?` (whole, in order) | `set_album` of the values given as they were |
| `move_album` | `id`, `parent?` (an album, or `null` for the top level; left out, it stays inside the one it is in), `index`: its place among the albums beside it there once it is moved | `move_album` back |
| `put_photos` | `album`, `photos: [id, ...]`, `at?` | `set_album` of the photos it held |
| `take_photos` | `album`, `photos: [id, ...]` | `set_album` of the photos it held |
| `move_photos` | `album`, `photos: [id, ...]`, `at`: the place of the first in the list without them | `set_album` of the photos it held |

- `add_photos` adds the photos one after another, in their order: each into the list of photos
  of the project at its `index`, or at the end, and into each album that it names at that
  album's `at`, or at its end; the place of each is that in the list as it is once the photos
  before it are in. A photo with an empty `id` is given one; one with an id keeps it, unless a
  photo holds it (`taken`) or it is of the engine's shape with a number not made yet
  (`reserved`); the nodes of the grades of its looks have ids, as those of a grade put in whole
  do. Its `done` has every id, every `index`, and each photo's albums in the order of the list
  of albums, each with its `at`. A client adds the photos of media ids by writing each photo
  with one version, `Version 1` (Resolve's name of a first version), whose grade has no node
  and whose frame is the whole picture: what `columbina.video.edits.new_photo` and the
  desktop's `newPhoto` write.
- `remove_photos` takes the photos away one after another, in their order, from the project
  and from every album; its inverse puts each back, the last first, where it was taken from in
  the list of the project and in each album, so that an undo leaves every list as it was.
- `set_photos` sets, of each photo it names, the settings given: a rating of several photos at
  once is one operation, and its inverse gives each photo its own rating back. `label: null`
  takes the label away; so do `time: null`, `place: null` and `live_video: null` theirs (what
  the file says is then the photo's time and place). `keywords` is the whole list, `[]` for
  none, and `title` and `caption` `""` for none. Every setting of every entry is checked before
  any is set, so that one that is wrong changes no photo.
- `set_version` sets, of a version, its name, the still that it starts from, the live video
  that it plays and the last preset of the Photo page applied to it (checked as a version keeps
  it, the ids of the nodes of its look as those of a grade put in whole are: `reserved` where the
  engine has not made them); a still whose picture its frame is not one of is refused (`photo_frame`), so a
  client that changes both sets the frame of a version that is current first, or gives the
  version a frame of the new picture with `add_version`.
- `set_photo_frame` sets the frame of the current version, whole, as a drag of the crop may
  send it again and again in a gesture.
- `set_photo_raw` sets how the current version develops the camera raw that it starts from
  (the Raw tab of the Photo page; see Camera raw), whole, as a drag of a slider may send it
  again and again in a gesture. Its settings are kept as `raw` of the look, written only where
  something is set; a copy of the look keeps them.
- `add_layer`, `remove_layer`, `set_layer` and `move_layer` change the stack of layers of the
  current version (see Layers of photos), and `set_photo_selection` and `set_photo_effects` its
  selection and its effects, each of the current version of `photo`, as `set_photo_frame` is.
  Everything is checked before anything is changed, the stack as it would be (the rules of
  Layers of photos).
- `add_layer` puts a layer at `index`, or, where it is left out, where a layer of its kind goes
  (the table of Layers of photos). A version with no layer is given the grade layer with it:
  `[layer, grade]`, or `[grade, layer]` with `index` 1, which only a pixel layer may be. The grade
  layer itself is never added (`out_of_range` `layer_kind`). A layer with an empty `id` is given
  `y` and a number; one with an id keeps it, unless a layer of the stack holds it (`taken`
  `layer`), it is `grade` (`layer_kind`), or it is of the engine's shape with a number not made
  yet (`reserved`). The nodes of the grade of an adjustment layer have ids as those of a grade put
  in whole do, and its links are put in their order. Its `done` has the layer as the version
  holds it, with its id, and its `index`.
- `remove_layer` takes a layer away, never the grade layer (`layer_kind`) nor a locked one
  (`layer_locked`); its inverse adds it back, whole, at its place. Where the grade layer is then
  left alone and is shown, the stack is emptied, so that the version is written as it was before
  it had layers, and the inverse's `index` makes `[layer, grade]` or `[grade, layer]` again;
  where the grade layer is hidden, it stays alone, and the inverse fills the stack again about it.
- `set_layer` sets the settings given of a layer: its `name` (at most 100 characters, `label`
  otherwise; `""` for none), `opacity` (0 to 1, `layer_opacity`), `blend` (one of the composite
  modes of a layer mixer, see Grades), `visible`, `locked`, `mask` (`null` takes it away) and
  `content`, whole and of the kind that it is (`layer_kind`). Of the grade layer only `visible`
  may be given (`layer_kind`). A `content` of a beauty or reshape layer whose `analysis` is
  `null` or left out keeps the layer's own analysis, the one that the engine put in (see Beauty
  of photos), and the `done` names it, so that a client whose copy is behind never takes it
  away. A locked layer refuses a `mask`, an `opacity`, a `blend` and a `content` that differs
  from its own in more than the analysis of a beauty or reshape layer (`layer_locked`), so that
  the engine puts the analyses of locked layers in too; its `locked`, `visible` and `name` may
  change. Its inverse sets the fields given back as they were. A drag of the opacity of a layer,
  or of a setting of a beauty or reshape layer, sends it again and again with a `gesture`, one
  step to undo (see Gestures); a stroke of a tool is one transaction, never a gesture.
- `move_layer` moves a layer, the grade layer too, to `index` of the layers as they are without
  it (`out_of_list` past their end); no layer but a pixel layer may then be above the grade layer
  (`layer_above_grade`). Moved to where it is, its `done` is its inverse.
- `set_photo_selection` sets the selection whole, or takes it away (`null`), and
  `set_photo_effects` the effects whole; effects of no group are kept as none, `null`.
- `add_version` without a `look` copies the current version, named `Version N`, N the count of
  versions after it is added (or the first number after it that no version has). The current
  version stays the current one where a version is added or taken away before it; the current
  version itself is not taken away (`out_of_range` `version`): another is chosen first.
  `remove_version`, `set_version` and `choose_version` of a place beyond the versions are
  `out_of_list`.
- `add_album` adds an album inside its `parent`, or at the top level, at `index` among the
  albums there (`out_of_list` beyond them). `remove_album` takes the album away with every
  album inside it, as one step; their photos stay in the project. Its inverse is the
  `add_album` of the album at its place among the albums beside it, with `descendants`: the
  albums that were inside it, in the order of the tree, each with its `parent`, its photos and
  its id. So `add_album` may be given `descendants`, written only where there are some: each has
  an id, not held by another album and not of the engine's shape with a number not made yet,
  and is inside the album or inside one before it in the list (so the album has an id too),
  else `out_of_range` `album_descendants`. Its `done` has the id that the album was given, its
  `index`, and its `descendants` in the order of the tree.
- `move_album` moves an album, with every album inside it, to `index` among the albums inside
  `parent` (at the top level for `null`, or among those beside it where `parent` is left out),
  as they are without it; `parent` is never the album or one inside it (`album_cycle`), and
  the deepest album inside it ends no lower than level 16 (`album_depth`). A place past the
  albums there, or the place that it is at, is `out_of_range` `album index`. Its inverse moves
  it back to the parent that it was inside, given where `parent` was given, and to its place
  there; its `done` is as it was given.
- `put_photos` puts the photos into the album in a row from `at`, none of them in it already;
  `take_photos` takes them out (they stay in the project); `move_photos` moves them, in their
  order, to `at` of the list as it is without them. Each is done as the `set_album` of the
  photos that the album then holds, so its `done` is that `set_album`, and taken back by the
  `set_album` of those that it held. A photo that is put into an album that holds it, or taken
  out of or moved in one that does not, is `out_of_range` `album_photos`, as is an album list
  that holds a photo twice.
- An operation names photos that are there (`missing` `photo`), albums that are there
  (`missing` `album`), layers of the current version that are there (`missing` `layer`), and
  lists one photo at least, each once (`out_of_range` `photos`).
- `set_photos`, `set_photo_frame`, `set_photo_raw`, `set_version`, `choose_version`,
  `set_layer`, `move_layer`, `set_photo_selection`, `set_photo_effects` and `set_album` (and so
  `put_photos`, `take_photos` and `move_photos`) that change nothing make no step; alone in a
  transaction they are refused as `empty`.

`$names` may be given to photos by `add_photos`, to an album by `add_album` and to a layer by
`add_layer`; later operations name them where they name a photo (`photo`, `photos`, the `id` of
`set_photos`, a `photo` target of a grade), an album (the `parent` of an album that is added or
moved too) or a layer (the `layer` of `remove_layer`, `set_layer` and `move_layer`, the `layer` of
a `layer` target of a grade, and the `layer` of `set_photo_basic`).
The media that a photo is of, its `live_video`, and the `media` and `live_video` of its versions
(in `add_photos`, `add_version`, `set_photos` and `set_version`) may name media that an
`add_media` before them gave a `$name`, as an import of a live photo does. An
import of a folder of Apple Photos adds the folder with a `$name` and then each album inside it
naming that `$name` as its `parent`, in one transaction. The `descendants` of an `add_album` have
their ids already, as an inverse gives them, and name no `$name` given in the same operation.

### The Photo tab

The basic sliders of the Photo page (the Photo tab of its viewer) are Lightroom's Basic panel,
in its order: Temperature and Tint, Exposure, Contrast, Highlights, Shadows, Whites, Blacks,
Texture, Clarity, Dehaze, Vibrance and Saturation. As DaVinci Resolve 21 puts them on the first
node of a photo's grade, the engine keeps them as the **node of the Photo tab**: a node of kind
`photo` (`crates/model/src/grade/basic.rs`) whose `params` are the thirteen settings, numbers
(never keys: a photo has no frames), each written:

```json
{"id": "n15", "kind": "photo", "label": "", "enabled": true, "locked": false, "pos": null,
 "params": {"temperature": 0.0, "tint": 0.0, "exposure": 0.0, "contrast": 0.0, "highlights": 0.0,
            "shadows": 0.0, "whites": 0.0, "blacks": 0.0, "texture": 0.0, "clarity": 0.0,
            "dehaze": 0.0, "vibrance": 0.0, "saturation": 0.0}}
```

Each is 0 at first and changes nothing there; a node whose every setting is 0 changes nothing,
to the bit. `exposure` is in stops from −5 to 5, every other from −100 to 100 (`out_of_range`
with its name, `exposure`, `dehaze`, …); the White Balance of a photo that is not raw is
relative, as Lightroom shows it for a JPEG. Curves, wheels, windows and qualifiers stay on the
Color page, in the nodes after it.

It has one RGB input and an RGB output, no key. It is in the grade of a photo alone, or of an
adjustment layer of a photo, whose grade is a photo's in this (see Layers of photos)
(`out_of_range` `photo_node` in any other grade: of a clip, a group or a timeline, whether by an
operation, an edit or a project read), once, as the first of the grade's nodes, and where its
input takes the picture it takes it from the source, and no other input of the grade does: so
every node after it works on what it made (`out_of_range` `photo_node_place` otherwise: a node
added before it, `add_serial` after the source, a link from the source into another node, a
second node of the Photo tab, a look whose node of the Photo tab is not first). Taken out of the
tree (`extract_node`), its input not linked, it leaves the grade not complete as any such node
does. `set_keys` and `splice_keys` find no setting of it (`missing` `setting`); `reset_node` sets
every slider to 0.

The edit that the Photo tab sends:

| edit | fields | behavior |
|---|---|---|
| `set_photo_basic` | `photo`, `settings: {temperature?, tint?, exposure?, contrast?, highlights?, shadows?, whites?, blacks?, texture?, clarity?, dehaze?, vibrance?, saturation?}`, `layer?` (an adjustment layer of the current version) | Set the settings given of the node of the Photo tab of the grade of the photo's current version, the others kept: one `set_node` of them. With `layer`, of the grade of that adjustment layer instead, through the target `{"level": "layer", "photo", "layer"}` (see Grades): a layer that is not there is `missing` `layer`, one that is no adjustment layer `out_of_range` `layer_grade`, and a locked one `layer_locked`; its grade is given the node, first, as the version's is. A grade that has none is given one, made with those settings and the others at 0, as one `add_node` at `index` 0 whose links take the picture from the source and give it to every input that the source fed; so a photo that nobody adjusted keeps a grade of no node, and undoing the first move of a slider takes the node away again. `settings` names one setting at least (`out_of_range` `settings`); a setting out of its bounds is refused as `set_node` refuses it; a node that is locked is `node_locked`; a photo that is not there `missing` `photo`. A drag of a slider sends it again and again with a `gesture`, one step to undo. |

Copies keep it first: `add_version` without a `look` copies the current grade, node and all;
`copy_grade` to a photo puts the copied grade in place whole, node of the Photo tab and all (a
grade copied from a clip has none, and the photo then has none); with `preserve_nodes`, a photo's
node of the Photo tab is kept in place of the copy's. To a grade that is not a photo's,
`copy_grade` puts the grade without its node of the Photo tab, what came into that node going
into what it fed; `append_node_graph` (and Append Node Graph of a still) never appends a node of
the Photo tab, so a photo keeps its own, first.

The Color page never changes the node of the Photo tab (Resolve 21: the Photo page's adjustments
cannot be changed there): it copies and applies grades to photos with `keep_photo_node: true`
(`copy_grade`, and `still.apply`). A photo of `to` then keeps its own node of the Photo tab,
sliders and all, and takes the rest of the copied grade after it: the copy without its own node
of the Photo tab (as it goes to a clip), the photo's node put first, taking the picture from the
source and giving it to every input that the source fed in the copy. A photo that has none takes
the copy without its node of the Photo tab, whole. `preserve_nodes` N then counts the nodes after
the node of the Photo tab, of the photo and of the copy alike. It changes nothing of a grade that is
not a photo's, and is written only where it is `true`. Copying the sliders from photo to photo is
the Photo page's (its own copy and paste of settings).

What each slider does (`crates/compose/src/grade/basic.rs`, `basic.wgsl`), on the R'G'B' of the
space that grades are done in (sRGB for `DaVinci YRGB`), in this order, `Y` the luma there; each
step at 0 is left out:

| slider | what it does |
|---|---|
| Temperature, Tint | the Primaries' Temp and Tint (gains of R, G and B that keep the luma of a grey), 100 being a Temp of 4000 and a Tint of 100 |
| Exposure | a gain of R, G and B of `2^(EV / 2.2)`: stops of light of R'G'B' taken as light to the power 1/2.2 |
| Dehaze | above 0, the dark channel: the haze of a pixel the least of its R, G and B over a Gaussian of 8 (and no more than its own), `t = max(1 − 0.95 d haze, 0.1)`, the pixel `1 + (x − 1) / t`; below 0, a veil, `x + (1 − x) 0.5 (−d)`; `d` the setting over 100 |
| Contrast | the Primaries' Contrast as an S-curve about the Pivot 0.435, of slope `2^(c / 100)` at the pivot |
| Highlights, Shadows | a local tone mapping: an edge-keeping base of `Y` (its mean over a Gaussian of 30 pulled towards `Y` by `v / (v + 0.01)`, `v` its variance there) moved by `s B (1 − B / 0.75)²` from black and the same from white, `s` the setting over 100 (Shadows times 2 above 0, Highlights times 2 below), the detail about it kept |
| Whites, Blacks | the ends of `Y`: `± 0.2 t²` from luma 0.5 up to white (beyond white `2t − 1`), and the same from 0.5 down to black |
| Clarity | `c (Y − m) · 0.02 / (v + 0.02) · 4Y(1 − Y)` added, `m` and `v` the mean and variance of `Y` over a Gaussian of 12 |
| Texture | the band of `Y` between Gaussians of 1 and 4, times 1.5 the setting over 100 above 0 and once below (−100 takes it away) |
| Vibrance | the Primaries' Color Boost, `x + (x − Y) v (1 − S)`, `S` the saturation |
| Saturation | the Primaries' Saturation, `x + (x − Y) s / 100` |

The changes of `Y` (Highlights to Texture) are added to R, G and B alike. The Gaussians are in
pixels of a frame 1080 high that is the shorter side of the photo, as the other neighbourhoods of
a photo's grade are, so that a photo drawn in tiles is the photo drawn whole; the light of the
haze is a constant (white), not the brightest haze of the picture, for the same reason. The
constants are the engine's, to be set against Lightroom and Resolve 21.

### Presets of the Photo page

A preset is a named look that one click puts on the photos chosen, as the presets of Lightroom's
Develop module do, with an Amount from 0 to 100 that can be moved afterwards
(`crates/model/src/photo_preset.rs`). The studio comes with 24 (below); the user saves their own
from a photo, and keeps them apart from every project, as the PowerGrades are kept (see the
library, below). No LUT of anyone else's is used: every look is made of the studio's own nodes.

**A look** is what a preset sets, `{"basic"?, "grade"?}`, one at least:

| field | is |
|---|---|
| `basic` | sliders of the Photo tab, any of the thirteen, each to a value within its bounds (`out_of_range` with its name), one at least |
| `grade` | nodes that go after the photo's own: a grade from the source to the output of 1 to 32 nodes, complete, with no node of the Photo tab (`photo_node`), no keys (`photo_keys`) and no tracked window (`photo_tracking`), its links in order once read |

A look that sets nothing, a `basic` of no slider, or a `grade` of no node, of more than 32 or not
complete is `out_of_range` `look`.

**Applying** a preset at an amount `A` (0 to 100; `out_of_range` `amount`) to the current version
of a photo:

1. Where the version's last preset is *live* (below), it is taken away first: the sliders that it
   set go back to what they were, and its nodes are taken away, each as `DaVinci` takes a node
   away (what came into it linked into what it went into). Trying presets one after another so
   puts each in place of the last, not on top of it.
2. Each slider that the preset sets goes from what it is (0 where the grade has no node of the
   Photo tab: `base`) to the preset's value `v`: at 0 it is `base` itself, at 100 `v` itself, and
   between them `(1 − a) · base + a · v` within its bounds, `a` = `A / 100`. A grade with no node
   of the Photo tab is given one, first, as `set_photo_basic` gives it, where a slider is not 0.
3. Its nodes are put after the grade's own, as Append Node Graph puts a grade (p. 3290), with new
   ids of the engine's. Each corrector of them works at the amount: its Key Output Gain, which is
   how strongly a node works (p. 3362), is the preset's times `a`, so that a node of no qualifier
   and no window mixes what came into it with what it makes in the share `a`. A mixer is as it is
   in the preset. At 0 no node is put in, and the grade is the one that the photo had; at 100 every
   gain is the preset's own.

The amount works so on the nodes, rather than by mixing each parameter towards the value that
changes nothing, as there is no such mix of a LUT, a qualifier or the points of a curve; and
rather than by a layer mixer of the whole look over the picture, which would put a node in the
grade that the preset does not have, and so make the photo at 100 another than the preset makes.

**The last preset applied** is kept by the version, as its `preset`, so that its amount can be
moved again, and undone with it:

```json
{"preset": "builtin:film_warm", "name": "Warm Film", "amount": 60.0,
 "look": {"basic": {"temperature": 10.0, ...}, "grade": {"nodes": [{"id": "n31", ...}], "links": [...]}},
 "base": {"temperature": 0.0, ...}}
```

| field | is |
|---|---|
| `preset` | the id of the preset, 1 to 64 characters with no control (`out_of_range` `preset`) |
| `name` | its name when it was applied, at most 100 characters with no control (`preset_name`): of one of the studio's, its name in English, which a client says in its own language |
| `amount` | 0 to 100 (`amount`) |
| `look` | its look as it was put in, its nodes with the ids that they have in the grade (or would have, at 0) |
| `base` | the sliders that it sets as they were before it was applied, exactly those of its look, each within its bounds (`preset_base`); written only where there are some |

It is **live** while its parts are as it left them: each slider that it sets at its value for its
amount (compared to the bit), and each of its nodes in the grade with the settings that it gave
it at its amount; at 0, none of its nodes there. What else the grade has, another slider, another
node, and the labels of its nodes, whether they are enabled or locked and where they lie, do not
count. Once a part of it is changed by hand it is live no more: its amount stays, and the next
preset is put on top of the look as it is.

| edit | fields | behavior |
|---|---|---|
| `apply_photo_preset` | `photos: [id, ...]`, `preset: {id, name?, look}`, `amount?` (100 where left out) | Apply the preset to the current version of each photo, as above, and keep it as the version's `preset`: for each photo a `set_grade` (where the grade changes) and a `set_version` of its `preset`, the whole one step to undo, however many photos. `photos` names one at least, each once (`out_of_range` `photos`), each there (`missing` `photo`). A locked node whose settings it would change is `node_locked`, the node of the Photo tab included. |
| `set_photo_preset_amount` | `photos: [id, ...]`, `amount` | Move the amount of the last preset applied to the current version of each photo: its sliders and its nodes set as the preset at that amount sets them (its nodes taken away at 0, and put after the grade's own again, with the ids that it keeps, from 0), and the amount that the version keeps with it. Each photo has a last preset (`missing` `preset`, the photo's id) that is live (`out_of_range` `preset_changed`); a locked node is `node_locked`. A drag of the amount sends it again and again in a gesture, one step to undo; an amount where it is already changes nothing, which is no step (`empty` alone). |

A client that has the project tells whether the amount can be moved as the engine does, from the
version's `preset` and grade (the desktop's `presetIsLive`).

**The presets of the studio** have ids `builtin:` and a name, are listed first, in this order, in
six groups (`category`), and are not changed (`-32001` `{"reason": "builtin"}` to rename or delete
one; a copy of one is the user's). A slider not named stays as it is; the corrector, where there
is one, has the custom curve of Y (ganged), the Log wheels (Shadow, Midtone, Highlight, R G B,
each moving its zone by a quarter of its value) or the HSL curves named, the rest as a new node
is. Their values are the studio's, to be set against Lightroom and `DaVinci Resolve` on the real
machine:

| id | group | name | sliders | corrector |
|---|---|---|---|---|
| `builtin:portrait_soft` | `portrait` | Soft Light | temperature 4, exposure 0.15, contrast −10, highlights −20, shadows 15, texture −25, clarity −10, vibrance 10, saturation −5 | none |
| `builtin:portrait_clear` | `portrait` | Clear Skin | temperature −3, exposure 0.2, contrast 5, highlights −15, shadows 20, whites 10, blacks −5, texture −15, clarity 5, dehaze 5, vibrance 12, saturation −3 | none |
| `builtin:portrait_warm` | `portrait` | Warm Glow | temperature 15, tint 4, exposure 0.1, contrast −5, highlights −15, shadows 10, texture −10, vibrance 8 | Highlight 0.12 0.06 −0.04 |
| `builtin:portrait_matte` | `portrait` | Matte | contrast −15, highlights −15, shadows 15, texture −15, vibrance 5, saturation −10 | Y curve (0, 0.07) (0.3, 0.31) (0.75, 0.76) (1, 0.96) |
| `builtin:landscape_vivid` | `landscape` | Vivid | contrast 20, highlights −30, shadows 25, whites 10, blacks −10, clarity 15, dehaze 10, vibrance 30, saturation 5 | none |
| `builtin:landscape_golden` | `landscape` | Golden Hour | temperature 25, tint 5, exposure 0.1, contrast 10, highlights −25, shadows 15, vibrance 20, saturation 5 | Midtone 0.06 0.03 −0.03, Highlight 0.16 0.08 −0.1 |
| `builtin:landscape_sky` | `landscape` | Clear Sky | temperature −10, contrast 12, highlights −25, shadows 10, clarity 10, dehaze 20, vibrance 20 | Hue vs Sat (0, 0) (0.42, 0) (0.6, 0.25) (0.75, 0); Hue vs Lum (0, 0) (0.42, 0) (0.6, −0.12) (0.75, 0) |
| `builtin:landscape_moody` | `landscape` | Moody | exposure −0.3, contrast 15, highlights −40, shadows −10, whites −10, blacks −15, clarity 20, dehaze 10, vibrance −10, saturation −15 | Shadow −0.15 0 0.1, Highlight 0.06 0.03 −0.02 |
| `builtin:film_warm` | `film` | Warm Film | temperature 10, tint 3, contrast −10, highlights −20, shadows 10, saturation −8 | Y curve (0, 0.05) (0.25, 0.27) (0.75, 0.76) (1, 0.96); Shadow −0.02 0.02 0.03, Highlight 0.1 0.05 −0.04 |
| `builtin:film_fresh` | `film` | Fresh Film | temperature −5, tint −4, contrast 5, highlights −15, shadows 10, saturation −5 | Shadow −0.1 0.06 0.04, Highlight 0.04 0.06 −0.02; Hue vs Hue (0, 0) (0.2, 0) (0.33, 0.04) (0.45, 0) |
| `builtin:film_cinema` | `film` | Cinematic | contrast 10, highlights −20, shadows 5, blacks −5, saturation −5 | Y curve (0, 0) (0.25, 0.22) (0.75, 0.78) (1, 1); Shadow −0.24 0 0.18, Highlight 0.16 0.06 −0.12 |
| `builtin:film_faded` | `film` | Faded Film | contrast −20, highlights −10, shadows 10, saturation −22 | Y curve (0, 0.12) (0.5, 0.5) (1, 0.9); Shadow 0 0 0.08 |
| `builtin:japanese_airy` | `japanese` | Airy | temperature −8, tint 3, exposure 0.4, contrast −20, highlights −20, shadows 30, whites −10, blacks 15, clarity −10, saturation −15 | Shadow −0.04 0 0.06 |
| `builtin:japanese_morning` | `japanese` | Morning Light | temperature 6, tint 4, exposure 0.3, contrast −10, highlights −15, shadows 20, blacks 10, saturation −10 | Y curve (0, 0.04) (1, 1); Highlight 0.08 0.04 0.02 |
| `builtin:japanese_mint` | `japanese` | Mint | temperature −10, tint −8, exposure 0.25, contrast −15, shadows 20, blacks 10, vibrance 5, saturation −12 | Shadow −0.08 0.04 0.04; Hue vs Hue (0, 0) (0.2, 0) (0.33, 0.06) (0.5, 0) |
| `builtin:japanese_film` | `japanese` | Soft Film | temperature 4, tint −3, exposure 0.2, contrast −12, highlights −20, shadows 15, saturation −18 | Y curve (0, 0.08) (0.3, 0.32) (1, 0.95); Shadow 0 0.06 0.02 |
| `builtin:bw_classic` | `bw` | Classic B&W | contrast 15, highlights −10, shadows 10, clarity 10, saturation −100 | none |
| `builtin:bw_contrast` | `bw` | High Contrast B&W | contrast 50, whites 20, blacks −25, clarity 25, saturation −100 | none |
| `builtin:bw_soft` | `bw` | Soft B&W | contrast −15, highlights −20, shadows 20, texture −10, saturation −100 | Y curve (0, 0.06) (1, 0.96) |
| `builtin:bw_selenium` | `bw` | Selenium | contrast 20, blacks −5, saturation −100 | Shadow 0.08 0 0.22, Highlight 0.05 0.04 0 |
| `builtin:vintage_seventies` | `vintage` | Seventies | temperature 20, tint 8, contrast −10, highlights −15, saturation −10 | Y curve (0, 0.08) (0.5, 0.5) (1, 0.92); Shadow 0.04 0 −0.06, Highlight 0.12 0.06 −0.08 |
| `builtin:vintage_sepia` | `vintage` | Sepia | contrast 5, saturation −100 | Y curve (0, 0.05) (0.25, 0.27) (0.75, 0.76) (1, 0.96); Shadow 0.12 0.04 −0.12, Midtone 0.2 0.08 −0.16, Highlight 0.08 0.05 −0.06 |
| `builtin:vintage_instant` | `vintage` | Instant Film | temperature 5, exposure 0.15, contrast −15, highlights −25, shadows 15, saturation −15 | Y curve (0, 0.07) (0.5, 0.52) (1, 0.94); Shadow −0.04 0.04 0.1, Highlight 0.08 0.06 0 |
| `builtin:vintage_cross` | `vintage` | Cross Process | contrast 20, vibrance 10 | Shadow −0.06 0 0.16, Highlight 0.08 0.12 −0.16 |

**The library** of the user's presets is this user's, shared by every project as the
PowerGrades are: in the folder that `COLUMBINA_PHOTO_PRESETS` names (absolute), else
`%COLUMBINA_HOME%\photo_presets`, else `%USERPROFILE%\.columbina\photo_presets` (`$HOME`
elsewhere): `presets.json` `{"format": 1, "next": n, "presets": [{"id": "pp1", "name", "look"}]}`,
written whole (to a file beside it, then put in its place), and a lock folder `.lock`, one change
at a time of all the engines that share it (waited for at most 5 s, taken over after 30 s). Their
ids are `pp` and a number, never given twice; there are 2000 at most (`-32001` `{"reason":
"too_many"}`). A library of another format, or with a look that is not one, is refused and left as
it is (`-32002` `{"reason": "photo_presets", "path", "message"}`). No project names a preset of the
library, and no change of it is a step of a project's history: a photo keeps the look of the last
preset applied to it whole, so a preset renamed or deleted changes no photo.

| method | params | result |
|---|---|---|
| `photo_presets.list` | none, or `{}` | `{"presets": [{"id", "name", "builtin": true \| false, "category": "portrait" \| "landscape" \| "film" \| "japanese" \| "bw" \| "vintage" \| "user", "look"}, ...]}`: the studio's, then the user's in the order they were saved |
| `photo_presets.save` | `{"name": "Mine", "photo": "p1", "parts": {"sliders": true, "grade": true}}` | the preset, as listed: the look of the current version of the photo, of the parts asked for (`sliders`: every one of the thirteen as it is, 0 where there is no node of the Photo tab; `grade`: the nodes after the node of the Photo tab, the whole of them), as a new preset of the user's |
| `photo_presets.duplicate` | `{"preset": "builtin:film_warm", "name": "Warm Film copy"}` | the copy, a new preset of the user's |
| `photo_presets.rename` | `{"preset": "pp1", "name": "Mine"}` | the preset, renamed |
| `photo_presets.delete` | `{"preset": "pp1"}` | `{"deleted": "pp1"}`: deleted for good (a client asks first) |
| `photo_presets.apply` | `{"preset": "builtin:film_warm", "photos": ["p1", ...], "amount"?: 100, "revision"?: n}` | as `transaction.apply`: the edit `apply_photo_preset` of the preset read from the library |
| `photo_presets.export` | `{"presets": ["pp1", "builtin:film_warm", ...], "path": "<file>", "overwrite"?: false}` | `{"path", "presets": n}`: the presets written into a file of presets |
| `photo_presets.import` | `{"path": "<file>"}` | `{"imported": [preset, ...]}`: each preset of the file kept as a new preset of the user's |
| `photo.preset_thumbnails` | `{"photo": "p1", "presets": ["builtin:film_warm", ...], "amount"?: 100, "height"?: 90, "width"?: 160}` | `{"thumbnails": [{"preset", "photo", "version", "width", "height", "png": "<base64>"} \| {"preset", "error": {"code", "message", "data"?}}, ...]}` |

A name is 1 to 100 characters once trimmed, with no control (`-32602` `{"reason":
"out_of_range", "what": "name"}`), and no other preset of the user's has it (`-32001` `{"reason":
"name_taken", "name"}`). A preset that is not there is `-32602` `{"reason": "missing", "what":
"preset", "id"}`. Saving a look of the parts asked for that is not one (neither part, or a grade
of no node or not complete) is `-32602` `{"reason": "out_of_range", "what": "look"}`; a photo that
is not there `{"reason": "missing", "photo"}`. Every method that changes the library tells every
client `photo_presets.changed` `{}` before it answers; `export` and `apply` change none. They all
work in a headless engine.

**Files of presets.** `photo_presets.export` writes `{"format": "columbina.photo_presets",
"version": 1, "presets": [{"name", "look"}]}` to `path`, absolute (`{"reason": "relative"}`), in a
folder that is there (`{"reason": "not_a_folder"}`), whole (to a file beside it, then put in its
place); a file there is replaced only with `overwrite` (`-32001` `{"reason": "exists", "path"}`),
and a file that cannot be written is `-32001` `{"reason": "write", "path"}`. It writes 1 to 200
presets, each named once (`-32602` `{"reason": "presets"}`). `photo_presets.import` reads a file
of 4 MiB at most with 1 to 200 presets, every one checked before any is kept, so that a file that
is not one changes nothing (`-32002` `{"reason": "photo_presets", "path", "message"}`); the
presets imported are given new ids, and a name that a preset has already is given ` (2)`,
` (3)`, … The desktop's main process calls both with a file chosen in the dialog of the system;
the page names no file.

**Thumbnails with a preset.** `photo.preset_thumbnails` draws small pictures of the current
version of a photo with each preset on it, at `amount` (0 to 100, `{"reason": "amount"}`), as
applying it would make it (in place of the last preset where that one is live), each as
`photo.thumbnail` draws a photo, of 1 to 64 presets (`{"reason": "presets"}`), and of the size
that `photo.thumbnail` takes (`height`, `width`). A preset that is not there has `error`; a photo
that is not there, or whose picture cannot be read, refuses the whole as `photo.thumbnail` refuses
it. Each is kept once drawn, by all that makes its pixels: the look made of the photo's and the
preset's, and what keeps a thumbnail of a photo. Neither the project nor its history changes.

**A preset tried on the viewer.** `viewer.photo {"photo": "p1", "preset": {"preset":
"builtin:film_warm", "amount"?: 100}}` shows the photo as applying the preset would make it, as
the pointer rests on its card, and `{"photo": "p1"}` as it is again. It is shown alone: not
uncropped or compared (`-32602` `{"reason": "compare"}`); a preset that is not there is refused as
`photo_presets.apply` refuses it, and what is shown stays. The answer has `"preset"`, the id; the
project and its history do not change.

### Copying the settings of photos

Copy Settings and Paste Settings of the Photo page put settings of one photo on others, as those of
Lightroom's Develop module do, and as `DaVinci Resolve`'s Paste Attributes puts chosen attributes of a
clip on others; Sync Settings puts those of the current photo on the other photos chosen; Reset
Settings puts those of a photo that nobody touched (`crates/model/src/photo_settings.rs`). A client
chooses the parts and gives their values; the one edit pastes them:

| edit | fields | behavior |
|---|---|---|
| `paste_photo_settings` | `photos: [id, ...]`, `settings: {frame?, basic?, grade?, preset?, raw?, lens?, effects?, beauty?, reshape?, rating?, flag?, label?, keywords?, title?, caption?}` | Paste the parts given of `settings` onto the current version of each photo, each part whole, the others as they are: for each photo a `set_grade`, a `set_version` of its `preset`, a `set_photo_raw`, a `set_photo_lens`, a `set_photo_effects`, the `set_layer`, `add_layer` or `remove_layer` of its beauty and of its reshape layer, and a `set_photo_frame` where they change something, and one `set_photos` of what is written of the photos that it changes, the whole one step to undo, however many photos. `photos` names one at least, each once (`out_of_range` `photos`), each there (`missing` `photo`); `settings` gives one part at least (`out_of_range` `settings`). A locked node whose settings it would change is `node_locked`, the node of the Photo tab included. Settings that a photo has already change nothing of it; where no photo changes, nothing is done (`empty` alone). |

| part | is | pasted |
|---|---|---|
| `frame` | `{crop, angle, turns, flip_horizontal, flip_vertical, canvas?}`: a frame (see Photos), and `canvas`, `{"width", "height"}`, the size of the canvas that its crop is a rectangle of, given where there is a crop (`photo_frame` otherwise, and where the frame is not one of that canvas) | its turns, flips and straightening as they are; its crop as it is onto a canvas of that size, and else of its own shape, its middle at the same share of the canvas, as large as its share of the canvas along the side where that share is the smaller, within the canvas: a crop goes where it lay on the photo copied, as Lightroom pastes a crop of a set aspect. `null` is the whole canvas |
| `basic` | sliders of the Photo tab, one at least (`settings`), each within its bounds | as `set_photo_basic` sets them; a grade with no node of the Photo tab is given one where a slider is not 0 |
| `grade` | the nodes after the node of the Photo tab: a grade from the source to the output, with no node of the Photo tab (`photo_node`), no keys (`photo_keys`) and no tracked window (`photo_tracking`); of no node to take them away | in place of the nodes after the photo's own node of the Photo tab, which stays first, takes the picture from the source and gives it to what the source fed in `grade`. A node keeps its id where the project can take it and the photo's node of the Photo tab does not hold it; else it is given one of the engine's |
| `preset` | the last preset applied, as a version keeps it (see Presets of the Photo page), or `null` | kept by the version as it is given, its nodes named as those of `grade` were named: its amount can be moved there where its parts are as it left them, which they are where the sliders that it sets and its nodes are pasted with it, from a photo where it was as it left it. `null` takes the version's last preset away, its sliders put back and its nodes taken away first where its parts are as it left them, as applying another preset does |
| `raw` | how the camera raw of the current version is developed, as `set_photo_raw` takes it (`out_of_range` `raw` where it cannot be kept), or `null` | as `set_photo_raw` sets it, whole: `null`, and settings of nothing, as the file says. A photo that is not camera raw keeps them and shows nothing of them |
| `lens` | the lens corrections of the current version, as `set_photo_lens` takes them (see Lens corrections; `out_of_range` `lens`), or `null` | as `set_photo_lens` sets them, whole: `null` none |
| `effects` | its effects and detail, as `set_photo_effects` takes them (see Effects of photos; `out_of_range` `effects`), or `null` | as `set_photo_effects` sets them, whole: `null`, and effects of no group, none |
| `beauty` | the settings of a beauty layer without its analysis, its faces and its spots, `{style?, strength?, smoothing, texture, brighten, eyes, teeth, blemishes, moles?, edited?}` (see Beauty of photos; `out_of_range` `beauty`), or `null` | the photo's own beauty layer takes them, its analysis and its faces kept and its spots and rejected spots dropped (one `set_layer`); a photo with none is given one where a layer of its kind goes, of no analysis, which the engine then puts in (one `add_layer`); `null` takes the photo's beauty layer away (one `remove_layer`) |
| `reshape` | the settings of a reshape layer without its analysis, its faces, its band and its person, `{style?, strength?, eyes, face, chin, body, legs, protect?, all_faces?, edited?}` (`out_of_range` `reshape`), or `null` | likewise: the photo's own reshape layer takes them, its analysis, its faces, its band and its person kept; a new one has none of them, so that its legs stretch nothing until a band is written; `null` takes it away |
| `rating`, `flag`, `label`, `keywords`, `title`, `caption` | as `set_photos` takes them | as `set_photos` sets them |

A client copies the settings of the current version of a photo as they are (the desktop's
`settingsOf`): the frame with the size of its canvas, the sliders chosen (each, 0 where there is no
node of the Photo tab), the grade without its node of the Photo tab (`Grade::without_photo_node`), the
last preset where it is as it left it and its sliders and nodes are chosen too, how its camera raw is
developed (`null` where the version sets nothing), its lens corrections and its effects (`null` where
it has none), the settings of its beauty and its reshape layer (`null` where it has none), and what is
written of the photo. The dialog of the desktop chooses the lens corrections and the effects at first,
and the beauty and the reshaping (its deformation) only where they are ticked. Reset Settings pastes
the whole picture (`crop` `null`, no turn, flip or angle), the sliders chosen at 0, a grade of no node,
`preset` `null`, `raw` `null`, `lens`, `effects`, `beauty` and `reshape` `null`, no rating, flag or
label, and no keywords, title or caption.

### Refusals

The operations refuse as the others do (see Errors), with these of `out_of_range`:

| `what` | meaning |
|---|---|
| `photos` | a list of photos that names none, or one twice |
| `photo_media` | a photo of media whose picture is not a still |
| `versions` | a photo with no version, or whose `version` is not one of them |
| `version` | the current version to be taken away |
| `rating` | more than 5 stars |
| `photo_frame` | a frame that is not one of the photo's picture (above) |
| `photo_keys` | a setting of the grade of a photo with keys: `set_keys` of keys, `splice_keys`, a `set_node`, `add_node` or `set_grade` that puts keys there, or a `copy_grade` of a grade with keys to a photo |
| `photo_tracking` | a window of the grade of a photo that is tracked |
| `photo_node` | a node of the Photo tab in a grade that is not a photo's |
| `photo_node_place` | a node of the Photo tab that is not the first of its grade, or not alone fed by the source, or a second one |
| `settings` | a `set_photo_basic` that names no setting, or a `paste_photo_settings` that gives no part or a `basic` of no slider |
| `look` | the look of a preset that sets nothing, a `basic` of no slider, or a `grade` of no node, of more than 32 or not complete |
| `preset` | the id of a preset that is empty, longer than 64 characters or has a control |
| `preset_name` | the name of a preset that a version keeps that is longer than 100 characters or has a control |
| `amount` | an amount of a preset that is not from 0 to 100 |
| `preset_base` | the `base` of the last preset of a version that is not the sliders of its look, or out of their bounds |
| `preset_changed` | `set_photo_preset_amount` of a photo whose last preset was changed by hand |
| `album_photos` | a photo twice in an album, put into one that holds it, or taken out of or moved in one that does not |
| `album index` | `move_album` past the end of the albums beside it there, or to where it is |
| `album_cycle` | an album inside itself, or moved into one inside it |
| `album_depth` | an album more than 16 levels down |
| `album_descendants` | the `descendants` of an `add_album` that are not a tree under the album: one without an id, or not inside the album or inside one before it |
| `hash` | a hash of the pixel store that is not 64 lowercase hexadecimal digits (see The pixel store of a project) |
| `layers` | more than 100 layers in a stack, the grade layer not counted |
| `layer_kind` | a stack without exactly one grade layer, a grade layer that is not `grade` or whose opacity, blend, mask or lock is not as at first, another layer named `grade`, the grade layer added or taken away, a setting of it but `visible` given, or a `content` of another kind than its layer's |
| `layer_opacity` | an opacity of a layer that is not from 0 to 1 |
| `layer_transform` | the transform of a pixel layer that is not finite, has a coefficient beyond 1000000 either way, or turns the layer to nothing (a determinant below 0.000001) |
| `layer_above_grade` | a layer that is not a pixel layer above the grade layer |
| `layer_unique` | a second beauty layer, or a second reshape layer, in one stack |
| `layer_locked` | a locked layer taken away, or given a mask, an opacity, a blend or a content that differs in more than its analysis, and an operation of grades on the grade of a locked adjustment layer |
| `layer_grade` | the grade of a layer that is not an adjustment layer named by a `layer` target or by `set_photo_basic` |
| `layer_media` | the still that a version starts from changed (`set_version` with `media`) where the version has a layer that is not the grade layer, or a selection: their bitmaps are of the size of its picture |
| `smooth` | the settings of a layer of skin smoothing out of their bounds (see Layers of photos) |
| `beauty` | the settings of a beauty layer out of their bounds (see Beauty of photos) |
| `reshape` | the settings of a reshape layer out of their bounds (see Beauty of photos) |
| `effects` | effects of a photo out of their bounds (see Effects of photos) |

`missing` also names `photo`, `album` and `layer`; `taken` `photo`, `album` and `layer`; `in_use`
media that a photo is of, plays as a live video, or starts a version from.

| `what` | meaning |
|---|---|
| `live_video` | the live video of a photo or of a version that is not media whose picture moves |
| `keywords` | more than 1000 keywords, one empty or longer than 255 characters, or one twice |
| `title` | a title longer than 1000 characters |
| `caption` | a caption longer than 10000 characters |
| `photo_time` | a time before the year 1 or after 9999, or a clock more than 18 hours off UTC |
| `photo_place` | a latitude or a longitude out of its range, an altitude more than 1000 km off the sea, or a number that is not finite |

**What is not drawn yet.** The on-screen controls of the windows of a photo's grade are not
drawn in the viewer: `window.bind` of a photo's grade is refused as `-32602` `{"reason":
"photo_not_drawn"}`, as is the grade of a photo named where a frame of a timeline is drawn (a
`frame` of `luts.preview`, a `timeline` and `frame` of `view.sample` or `scopes.statistics`, a
node of a timeline's frame drawn off screen). Tracking a window of a photo is refused as
`untrackable` (it has no frames). The grade of an adjustment layer of a photo is refused alike,
and where a node of it would be shown or measured (`viewer.highlight`, `viewer.preview`,
`view.sample`, `scopes.statistics`) as `{"reason": "layer"}` (see Grades). `grade.export_lut`
bakes the grade of a photo's current version, and window presets are saved from it and recalled
into it. A still grabbed (`still.grab`) is of the
timeline's frame, never of a photo shown in its place, unless it names the photo (`"photo"`, see
Grabbing): it is then of the photo drawn apart, with the grade of its current version.

### Drawing photos

A photo is drawn at its own size, not as a clip on a timeline (`crates/server/src/photo`): its
picture, put upright and framed by the frame of its current version, graded by the grade of that
version through the same nodes as a clip's (the whole Color page grades a photo), in the
project's colour management. Its size is that of its frame (above): the crop, each side rounded
to a whole pixel.

**Its picture.** The still that its current version starts from (the version's `media`, Apple's
render of an edit or the JPEG of a pair of RAW and JPEG; else the photo's own `media`) is read
whole, at the depth of its file, with what its file says of its colours: its ICC profile, or the numbers of a HEIF or AVIF, or else sRGB (see
the media of photographs, `columbina_media::photo`). It is turned and mirrored upright as the
facts of its media say (`rotation` and `mirror`, as a still on a timeline is), then as its
frame says. Pictures are kept once read, with a pyramid of each (halved again and again, each
pixel the mean of those it covers), by their media and their file's length and time of writing,
2 GiB of them, those used longest ago let go first: a setting moved draws the photo again from
what is kept; a file written again is read again.

**Its colours.** The picture comes in in linear light of the primaries and the white (D65) of
BT.2020, 1.0 the white of SDR of its file, and its input transform takes it into the space that
grades are done in, in place of the input transform of its media: with Resolve Color
Management, the timeline space (by OCIO, as a picture whose input space is `Rec.2020 Linear`,
but through no Input DRT and no adaptation of white); with ACES, `ACEScct` or `ACEScc` (through
the reference gamut compression where the project asks for it); with `DaVinci YRGB`, which
manages nothing, sRGB, so that a JPEG of sRGB is graded and shown in the codes of its file, as a
still of it is on a timeline, and one of Display P3 or Adobe RGB in what its colours are in
sRGB. Then the project's Input LUT and the LUTs of its media as a source clip, the grade (read
as at frame 0: a photo has no frames), the Output LUT and the output transform, as a clip's.

**Its windows and blurs.** The windows of a photo's grade are placed on its picture as its
media puts it upright, before its frame turns, flips, straightens or crops it: a window stays on
what it was put on however the photo is framed. A neighbourhood of the grade (Blur, Midtone
Detail) reaches as far on the photo whatever size it is drawn at: its reach is said in pixels of
a frame 1080 high that is the shorter side of the picture.

**In the viewer.** `viewer.photo {"photo": "p1"}` has the timeline monitor show photo `p1` in
place of its timeline (the Photo page, and the Color page as it grades a photo); `{"photo":
null}` shows the timeline again; `{}` asks what it shows. It answers once the photo is drawn:

```json
{"monitor": "timeline", "photo": "p1", "version": 0, "width": 6000, "height": 4000, "scale": 1.0}
```

`width` and `height` are the photo's size; `scale` the pixels of the picture that the view shows
to a pixel of the photo: 1, unless the photo is longer than 16384 pixels, the largest picture a
view shows, when the view shows it made 16384 long (an export draws it whole). `draft` is there,
`true`, while the picture shown is a draft (below), and `missing_luts` lists the LUTs of the
grade and of the project's Lookup Tables that cannot be read, as the state of the timeline
monitor lists those of its timeline. A photo that is not there is refused (`-32602`, `{"reason":
"missing", "photo": id}`), and one whose picture cannot be read as `media.thumbnail` refuses
media (`-32002`); nothing is shown then. A photo taken away from the project is shown no more:
the monitor shows its timeline again. `-32601` in a headless engine.

**Uncropped, to be cropped.** `viewer.photo {"photo": "p1", "uncropped": true}` shows the
current version of the photo framed as it is but for its crop: turned, flipped and straightened,
the whole canvas that its crop is a rectangle of. The answer has `"uncropped": true`, and `width`
and `height` are then the canvas's, so that the page draws its crop box over it with
`view.overlay` in the very pixels that `set_photo_frame` takes the crop in (times `scale`), with
the picture outside the box shaded (`shade`), and `view.pointer` tells it where the box is
dragged in those pixels too. Each `set_photo_frame` of the drag is drawn again uncropped, as a
draft and then sharp. `viewer.photo {"photo": "p1"}` shows it cropped again. This is the
project drawn otherwise, not changed: no revision, no history.

**Compared.** `viewer.photo {"photo": "p1", "compare": {"before": ..., "layout": ...}}` shows
the photo beside a look before it, as Lightroom's Before/After views do: `"before": "original"`
is the photo's own file as it is (upright, with no grade and no frame: its own media, not the
media of a version that starts from another file), `{"version": n}` the version at place `n`
(the current one may be named: it is then compared with itself). Both are drawn whole, each
fitted to the view by its own shape; with `"layout": "side_by_side"` each in a half of the view,
the look before at the left; with `"split"` both over the whole view, the look before at the
left of the middle and the photo at its right, a line of a pixel between them (as the Color page
draws a horizontal wipe). The view is handed a picture of its own size, which it shows with the
viewport fitted (the page fits it as the comparison begins; a zoom would zoom the whole), and
which the overlay of the page is not drawn over (no canvas of the photo's). The answer has
`"compare"` as asked, and `width` and `height` are still the photo's. The scopes measure the
photo alone, and Bypass Color shows both without their grades; the Color Viewer LUT is over
both. A version that the photo does not have is refused (`-32602`, `{"reason": "version"}`) and
changes nothing shown; one taken away later ends the comparison, the photo shown as it is, and
the answer to `{}` then has no `compare`.

Uncropped and compared go with a photo named (else `-32602`, `{"reason": "photo"}`), and not
together (`{"reason": "compare"}`). Each `viewer.photo` says the whole of how it is shown: one
without them shows the photo as it is.

While a photo is shown, the view of the timeline monitor shows the photo: `view.viewport` fits,
zooms (1:1 is a `scale` of 1) and pans it, and `view.pointer` and `view.overlay` count, as they do
the pixels of a frame, the pixels of the photo (of the photo made 16384 long, where `scale` is
less than 1). The engine draws what the view shows: the whole photo at up to twice the size it
is seen at, or, zoomed in, the part of it that is seen and half as much again about it, drawn
again as the view is zoomed, panned, placed or attached. As a setting is dragged (a change of
the project, or of the viewport, while the photo is shown), a draft is drawn from a coarser
level of its pyramid, and the sharp picture once nothing has changed for 150 ms. The timeline's
frames are drawn meanwhile as they were, for no view and no scope; once the photo is shown no
more, the view is cleared and shows the timeline's frame again.

The scopes of the timeline monitor (`scopes.subscribe`, and `scopes.statistics` of `"view":
"timeline"`) measure the photo shown, whole, at the size the view shows it fitted.
`viewer.highlight` and `viewer.preview` of a node of the grade of the photo shown show its key
and a LUT on it on the photo, as they do on a clip; turned off, they are off of the photo and of
the timeline both. `viewer.bypass` and `viewer.lut` are of the monitor: the photo is shown
without its grade, and through the Color Viewer LUT or not, as the timeline's frame is.

**Samples and figures.** `view.sample` and `scopes.statistics` measure a photo, drawn apart from
the monitors, where they name it (`"photo": "p1"`), where their `grade` is a photo's (`{"level":
"photo", "photo": "p1"}`, with its `node`), or where they name the timeline monitor (`"monitor":
"timeline"`, `"view": "timeline"`) while it shows a photo. `view.sample` takes `x` and `y` in
pixels of the photo, from its top left (a pointer on the view divided by `scale`), and averages
the square about them drawn at the photo's own size; its answer has `"photo"` in place of
`"frame"`, `width` and `height` the photo's size, `"monitor"` where it named one, and, with a
node, the colours that go into the node, come out of it and its key, in the space of the grade.
`scopes.statistics` measures the photo whole, its longer side 2048 pixels at most, as a view
shows it, or at a node of its grade, in the space of the grade; its answer has `"photo"`, and
`"node"` where it was at one. A photo named with a `timeline` or `frame` is refused as
`photo_not_drawn`; with a `clip`, a `fusion`, or the source monitor as `-32602` `{"reason":
"photo"}`; a node of another photo's grade, or of a timeline's, as `{"reason": "node"}`.

**Thumbnails.** `photo.thumbnail {"photos": ["p1", ...], "height"?: 90, "width"?: 160}` draws
small pictures of 1 to 64 photos (`{"reason": "photos"}` otherwise) as a view shows them, graded
and framed by their current versions: each `height` pixels high (1 to 512; `{"reason":
"height"}`), or, with a `width` (1 to 512; `{"reason": "width"}`), as large as fits within
`width` × `height`, never larger than the photo. Each is drawn at twice its size (at most the
photo's own) and made its size by the mean of the pixels, opaque R'G'B' of 8 bits, as the
thumbnails of the Color page are:

```json
{"thumbnails": [{"photo": "p1", "version": 0, "width": 135, "height": 90, "png": "<base64>"},
                {"photo": "p9", "error": {"code": -32602, "message": "there is no photo p9 in the project", "data": {"reason": "missing", "photo": "p9"}}}]}
```

in the order asked; one that cannot be drawn has `error`, as an error of the protocol is
written (a photo or its media not there, `-32602`; its picture not read, `-32002`), and the
others are drawn. A thumbnail is kept once drawn, by all that makes its pixels (the photo's
current version, its grade and frame, its file and how its media is turned and mirrored, the
project's colour management, the size asked): asking again draws nothing until one of those
changes. `version` is the place of the
version drawn. The filmstrip and the light box of the Photo page show these in place of the
media's thumbnails.

**Previews of LUTs on a photo.** `luts.preview` with `"photo": {"photo": "p1", "node": "n1"}`
draws each LUT on node `n1` of the grade of the current version of photo `p1`, in place of the
LUT it has, as `photo.thumbnail` draws the photo, `height` high; a photo and a `frame` together
are refused (`{"reason": "photo"}`).

**Exports.** An export of photos (see Exporting photos) draws each whole in tiles, each read
with the pixels about it that its blurs reach, so that a photo larger than the textures of the
card is exported whole, and a tile is that part of the photo drawn whole. What draws a photo
refuses, as `-32602`, a size that is not more than 0 (`{"reason": "scale"}`), an area that is not
of the photo drawn at that size (`{"reason": "area"}`), an area larger than the card draws at
once, which is drawn in tiles (`{"reason": "size"}`), and a photo whose current version is not
one of its versions (`{"reason": "version"}`).

### Lens corrections

A version of a photo may hold `lens`, its lens corrections and the Transform of its perspective,
as Lightroom's Lens Corrections and Transform panels have them; it is written only where it is
set, and a version without it (or whose settings change nothing) is drawn to the bit as before.
`set_photo_lens {"photo", "lens"}` sets it on the current version, whole, or takes it away
(`null`, or left out); out of its ranges it is refused (`out_of_range`, `lens`).

```
"lens": {
  "profile": {"kind": "auto"} | {"kind": "none"} | {"kind": "named", "maker": "Canon", "model": "Canon EF 24-105mm f/4L IS USM"},
  "distortion": 1.0, "tca": 1.0, "vignetting": 1.0,
  "manual_distortion": 0.0, "manual_vignetting": 0.0,
  "transform": {"vertical": 0.0, "horizontal": 0.0, "rotate": 0.0, "scale": 1.0, "aspect": 0.0}
}
```

- `profile`: `auto` takes the profile of the database of Lensfun that the photo's file leads to,
  else what a DNG holds (its `WarpRectilinear` and `FixVignetteRadial` opcodes); `named` the
  lens of the database of that maker and model (none where it is not installed); `none` none.
- `distortion`, `tca`, `vignetting`: how much of the profile's corrections is done, 0 to 2 (1 as
  measured). `manual_distortion` (more than 0 takes out barrel distortion) and
  `manual_vignetting` (more than 0 lightens the corners): -1 to 1.
- `transform`: `vertical` and `horizontal` perspective and `aspect` -1 to 1, `rotate` -10 to 10
  degrees clockwise, `scale` 0.5 to 1.5; about the middle of the picture as it is shown (turned
  and flipped as its media and its frame say).

The corrections are done to the picture that the version starts from, before its frame (crop,
straightening, turns): each pixel of the corrected picture is read from where the Transform
taken back, one's own distortion, the profile's distortion and its TCA of red and blue say it
comes from, times the gains of the profile's vignetting taken out and one's own; what comes from
outside the picture is transparent. The picture keeps its size, so the frame is of the same
pixels. Distortion and TCA are in units of half the shorter side of the picture of the camera
the lens was measured on, vignetting in half its diagonal; a picture of another crop factor
(the database's for its camera, else what its focal length in 35 mm film says) or aspect is
scaled to them.

**Constrain Crop.** `"constrain": true` (written only where it is set; a lens without it does
not constrain) makes the corrected picture as large as it must be that no edge of nothing shows:
it is enlarged about its middle by the least factor of at least 1 at which each of 256 points
along each side of it, its corners among them, reads its red, green and blue from inside the
picture taken (found by halving to 1e-4; 1 where none up to 64 does), as a scale folded into the
Transform's, whose own `scale` stays as it is given. A lens whose settings change nothing is
drawn as before whether or not it constrains. Taking out a pincushion, a turn, a perspective or a
`scale` below 1 leave edges of nothing; taking out a barrel reads every point from nearer the
middle, and needs none.

**Upright.** `transform.upright` (`"auto"`, `"level"`, `"vertical"` or `"full"`, written only
where there is one) tells which mode of Upright set the values of the Transform last; it is told,
not used: a Transform is at rest by its five values alone. The job `upright`
(`photo.job {"photo", "job": {"kind": "upright", "mode"}}`, see Jobs on photos) finds the lines of
the picture that the current version starts from, its lens corrected and its Transform at rest, at the
level of its pyramid at most 1024 pixels long: lines at least 5 % of its long side, none along an
edge of nothing, taken in the orientation that the Transform is made in. A line within 20° of
upright is a vertical, within 20° of level a horizontal. `level` sets `rotate` so that the median
of the angles of the horizontals is level (of the verticals, where there are more of them), each
weighed by its length; `vertical` sets `rotate` and `vertical` so that the verticals are parallel
and upright, by the least squares of their angles after the Transform (as `level` where there are
no verticals); `full` sets `horizontal` too, the horizontals counted; `auto` is `full` with
`vertical` and `horizontal` each held to half its range, and `aspect` 0. Each value is held to its
bounds, and what no line tells is 0; `scale`, and `aspect` but by `auto`, are kept. Its change is
one `set_photo_lens` of the version's lens with that Transform, one step (none where the lens is so
already; a version without lens corrections is given those that a first change makes, the
profile found whole); it fails as `stale` where the photo, its version, its still, its camera raw,
its lens or the turns and flips of its frame changed while it ran. Its result is
`{"transform"}`. The Transform stays editable: the Lens section's Off sets its five values back to
rest, with no `upright`.

**What moves under painted pixels.** The lens corrections and the Transform are of the picture
that the layers of a version lie on (see Layers of photos), and the Transform is made in the
orientation shown. A change of the geometry of its camera raw, of its lens corrections or of its
Transform, and a change of the turns or flips of its frame while its Transform is not at rest,
moves that picture under the version's pixel layers, masks, liquify fields and selection, which
stay where they are, as Photoshop leaves painted pixels where they are when a filter below them
changes: nothing is remapped and nothing refused, and the Lens section and the crop tool say so.
The analyses of beauty are kept by all of it, so beauty and reshape layers follow by themselves.
A change of the media's EXIF orientation moves nothing.

**The database** is the XML of Lensfun (version 2), every `*.xml` of the folder `lensfun` of the
app's resources (beside the folder of the engine's program) and then of `lensfun` in
`COLUMBINA_HOME` (`~/.columbina/lensfun`), whose files win; or of the absolute folders that
`COLUMBINA_LENSFUN` names. It is read once, when it is first wanted. A camera is found by the
`Make` and `Model` of the EXIF, without case; a lens by its `LensModel`, by the words of its name
(the maker's taken out), the numbers of both the same, among the lenses of the camera's mount
and those it takes (`compat`); a camera with a fixed lens finds it by its own mount. Distortion
and TCA are interpolated linearly between the focal lengths measured, vignetting in focal length,
in stops of aperture and in the inverse of the distance.

`photo.lens {"photo"}` tells what is known of the lens of a photo, of the media its current
version is drawn from: `database` (whether any profile is installed), what its file says
(`camera`, `lens`, `focal_length`, `aperture`, `distance`, and `missing`, those of `camera`,
`lens`, `focal_length`, `aperture` and `distance` that it does not say), the profile that `auto`
takes (`found`), what a DNG holds (`embedded`: `distortion`, `tca` where its warp has a plane for
each colour, `vignetting`), and `profiles` to choose from, at most 500: the matches first, then the
calibrated lenses of the camera's mounts, each `{maker, model, distortion, tca, vignetting}`.
EXIF is read from JPEG, PNG, WebP, HEIF, TIFF and the raw files that are TIFFs (DNG, NEF, CR2,
ARW, PEF…), ORF and RW2, and the JPEG of a RAF. Of a raw file of a camera (a DNG too) whose EXIF
does not say its camera or its lens, as of a CR3, which is no TIFF, what it lacks is read with
LibRaw: the camera's maker and model (as LibRaw names them, the model with the maker's name in
front where LibRaw leaves it off), the lens and its maker, the focal length, the focal length in
35 mm film and the aperture; the distance only ever from EXIF. Of an X3F nothing is read (this
build of LibRaw does not open it).

### Exporting photos

`photo.export` writes photos into a folder as files, each drawn whole, graded and framed by its
current version, at the size asked for, in the space asked for, with its metadata
(`crates/server/src/photo/export`). It is a job of the queue of exports that `render.start` makes
jobs of, and is available to every greeted client, including a headless engine (the desktop's
main process calls it with a folder chosen in its dialog, as it calls `render.start`
(`columbina:engine-photo-export`); the page does not call it):

```json
{"photos": ["p1", "p2"], "folder": "C:/Exports/Trip", "format": "jpeg", "quality": 90, "space": "srgb", "size": {"mode": "long_edge", "pixels": 2048}, "enlarge": false, "strip_gps": false, "name": "{name}", "suffix": "-web", "overwrite": false}
```

| field | what it is | default |
|---|---|---|
| `photos` | the photos, by id, one or more, written in this order; one named twice is written twice | |
| `folder` | where the files go: an absolute directory that is there, not inside the project's cache (also through a link) | |
| `format` | `jpeg`, `png` or `tiff` | |
| `quality` | of a JPEG only, 1 to 100: below 90 its chroma is halved both ways (4:2:0), from 90 it is whole (4:4:4) | `90` |
| `bits` | the bits of a sample: `8`, or `16` of a PNG or a TIFF | `8` |
| `space` | the space that its colours are written in, whose ICC profile the file embeds: `srgb`, `display_p3` or `adobe_rgb` | `srgb` |
| `size` | `{"mode": "original"}`; `{"mode": "long_edge", "pixels": n}` or `{"mode": "short_edge", "pixels": n}` (that side `n` pixels long); `{"mode": "fit", "width": w, "height": h}` (as large as fits within `w` × `h`); `{"mode": "percent", "percent": p}` (more than 0, at most 1000). A side is 1 to 65535 pixels | `{"mode": "original"}` |
| `enlarge` | whether a size larger than the photo's own is written larger; without it, the photo is written at its own | `false` |
| `strip_gps` | whether every field of GPS is left out of its EXIF, the file's and the place given by hand alike | `false` |
| `name` | the pattern of the names of the files: text, and `{name}` (the name of the photo's own file, without its extension), `{photo}` (its id), `{version}` (the name of its current version), `{index}` (its place in `photos`, from 1, with as many figures as the last), `{title}` (its title), `{date}` (the day it was taken, `YYYY-MM-DD`: of the time given by hand, else of `DateTimeOriginal`, else nothing) | `{name}` |
| `suffix` | text put after the name made, before its number and its extension: at most 64 characters, none of `<>:"/\\|?*` or a control | `""` |
| `overwrite` | whether a file that is there is replaced | `false` |
| `revision` | as that of `render.start`: refused as `stale_revision` where the project is at another | none |

Unknown fields, formats, spaces and modes are refused (`-32602`). Before a job is made, the
export is refused as `-32602` where it names no photo, where a photo is not there (`{"reason":
"missing", "photo": id}`), where the folder is not an absolute directory that is there or is in
the project's cache (`{"reason": "folder"}`), where a quality is not 1 to 100 or is given to
another format than JPEG (`{"reason": "quality"}`), where `bits` is not 8 or 16, or is 16 of a JPEG
(`{"reason": "bits"}`), where a size is not as above (`{"reason": "size"}`), and where the pattern
names what is not one of its six or has a brace that ends or begins nothing, or the suffix holds
what a name cannot (`{"reason": "name"}`); and as `-32001` where the project is at another
revision (`stale_revision`), while an export (of a timeline or of photos) is running (`busy`), or
while the engine is stopping (`stopping`). The answer is `{"job": "render-2"}`, queued before the
job's first `render.progress`; `render.cancel {job}` cancels it. The export uses a snapshot of the
project taken at the start, and changes neither the project nor its history.

**Progress.** `render.progress` of a job of photos has `"kind": "photos"` (that of a timeline has
no `kind`); `frame` counts the photos done, written or not, of `frames`; `fps` is photos a second;
`path` is the folder, as the system names it; `failed` is how many could not be written. While it
runs, `photo` is the photo being written and `part` how much of it, from 0 to 1:

```json
{"job": "render-2", "kind": "photos", "state": "running", "frame": 1, "frames": 2, "fps": 0.8, "path": "C:\\Exports\\Trip", "failed": 0, "photo": "p2", "part": 0.42}
```

Its end has `files`, what each photo came to, in the order of `photos`: where it was written,
at what size, and what of its metadata was left out (`left_out`, below), or why it could not be
written, as an error of the protocol is written:

```json
{"job": "render-2", "kind": "photos", "state": "done", "frame": 2, "frames": 2, "fps": 1.1, "path": "C:\\Exports\\Trip", "failed": 1, "message": "1 of 2 photos could not be exported",
 "files": [{"photo": "p1", "path": "C:\\Exports\\Trip\\IMG_0042-web.jpg", "width": 2048, "height": 1365},
           {"photo": "p2", "error": {"code": -32002, "message": "...", "data": {"reason": "not_found", "path": "..."}}}]}
```

A photo that cannot be written does not stop the others: the job is `done` where one or more were
written (`message` says how many were not), and `failed` where none was (`message` is why the
first was not). A photo fails as its picture fails to be read (`-32002`), as the card fails to
draw it (`-32004`, `draw`), where a side would be more than 65535 pixels or a TIFF more than the
4 GiB that a TIFF holds (`-32602`, `{"reason": "too_large"}`), where its file cannot be written or
put in its place (`-32001`, `{"reason": "write", "path"}`), or where no name of it is free
(`-32001`, `{"reason": "exists", "path"}`). Cancelled, the job is `cancelled`: the files written
whole stay, listed in `files`, and the one being written is taken away. A card lost while a photo
is drawn fails that photo; the next is drawn on a card made in place of it.

**Size and drawing.** The size of a photo is that of its frame. A size other than its own keeps
its proportions, each side to the nearest pixel and the side asked for exactly. A photo written
at its own size is drawn at it; one made smaller is drawn at the smallest scale of a power of 2
that is not less than the size written (from the level of its pyramid that is read a pixel for a
pixel), and made the size written by a filter of Lanczos of 3 lobes, in linear light, across and
then down the rows; one made larger is drawn at its own size and made larger by that filter. The
photo is drawn in bands of rows (at most 512, fewer of a wide photo) across its width, each band
in tiles at most 4096 pixels wide, each tile drawn as that part of the photo drawn whole; the
filter runs over whole rows put together from their tiles and over the rows on either side of
the ends of the bands, so that no seam is made where tiles meet. At the edges of the photo the
filter takes the pixels at the edge again. Neither the photo nor its file is held whole.

**Colours.** A photo is drawn through its input transform and its grade as it is shown, then
back into linear BT.2020 in place of the project's output transform, and its colours are made
those of `space` by its profile: values beyond the gamut of the space or above its white are
clipped, and the codes are the nearest, with no dither. The profile embedded is that of the
space (of a matrix and curves, D65, with no `cicp` tag): `sRGB IEC61966-2.1`, `Display P3` or
`Adobe RGB 1998`.

**Formats.** A JPEG is baseline, of 8 bits; its EXIF is in APP1 (`Exif\0\0`), its XMP in APP1
(`http://ns.adobe.com/xap/1.0/\0`), its profile in APP2 (`ICC_PROFILE`). A segment holds at
most 65533 bytes: EXIF larger than that is written without its maker's note (`left_out`
`maker_note_dropped`), or not at all where it is larger still (`exif_dropped`), and XMP larger
than that is not written (`xmp_dropped`). A PNG has the profile in `iCCP`, its EXIF in `eXIf`,
and in `iTXt` its XMP (`XML:com.adobe.xmp`), its title (`Title`) and its caption
(`Description`); its samples of 16 bits are big-endian. A TIFF is baseline: uncompressed R'G'B'
in strips of about 64 KiB, its profile in tag 34675, its XMP in tag 700, its EXIF in its main
directory and in those that it points at, in the byte order of the EXIF of the original
(little-endian where it has none), and with a resolution of 72 pixels an inch where the original
says none.

**Metadata.** The EXIF of the still that the photo is drawn from (else of the photo's own file)
is written again: the fields of its main picture, in its byte order, but for those that say how
its pixels were stored (size, samples, strips, tiles, compression), its thumbnail, its profile
and its XMP. Its `Orientation` is 1, as the pixels are written upright; `PixelXDimension` and
`PixelYDimension` are the size written; `ColorSpace` is 1 of sRGB and 65535 of the others, and
the index of interoperability `R98` of sRGB and `R03` of Adobe RGB (none of Display P3);
`Software` is `Columbina`. The maker's note is kept as it is (a note whose places count from the
start of the original's EXIF may not be read rightly where it is now). What the photo was given
by hand is written over what its file says: its caption (else its title) as `ImageDescription`;
its time as `DateTimeOriginal` (the clock of the place; UTC where its offset is not known) and
`OffsetTimeOriginal`, with `SubSecTimeOriginal` left out; its place as the fields of GPS
(version 2.3, degrees, minutes and thousandths of seconds, the altitude to a centimetre). The
XMP, written where the photo has a title, a caption, keywords or a time, has `dc:title`,
`dc:description`, `dc:subject`, `photoshop:DateCreated` and `xmp:CreatorTool`; it holds no GPS.

**Names.** A file is named by `name`, made safe (each of `<>:"/\|?*` and the controls made `_`,
white space at the ends and dots at the end taken away, a name of a device of Windows given a
`_`, at most 180 characters; the photo's id where nothing is left), then `suffix`, and the
extension of its format (`.jpg`, `.png`, `.tif`). A name that is taken is numbered ` (2)`,
` (3)` and on, before its extension: taken is a file or anything else that is there (without
`overwrite`; with it, anything there but a file), the file of media of the project or of its
proxy (always: an export never writes over its sources), or a name that the export gave another
photo, in any case of its letters. A file is written beside where it goes as
`.columbina-photo-*.part` and put in its place once it is whole; without `overwrite` it is put
there only where nothing is there by then (a file made there meanwhile makes it take the next
name), and a file that is not made whole is taken away.

### Layers of photos

A version of a photo may hold a stack of layers above its picture, as Photoshop holds them
(`crates/model/src/layers.rs`; drawn by `crates/server/src/photo/stack`): pixels painted or
pasted, adjustments, skin smoothing, liquify, the beauty items and the automatic reshaping, and
the **grade layer**, where the version's own `grade` is done (the Photo tab and the Color page).
`layers` lists them from the bottom, right above the picture, to the top; a version without
layers writes none, and is drawn to the bit as before. Every bitmap of a stack (the pixels of a
pixel layer, a mask, a selection, the field of a liquify layer and its freeze mask) is a set of
tiles of the project's pixel store, named by its hash (see The pixel store of a project), in
pixels of the **picture**: the still that the version starts from as it is stored (before the
rotation of its media), at its whole size, its camera raw developed and the version's lens
corrections done. A mask, a selection and a field are of the size of that picture; a pixel layer
is of any size, placed on it by its transform.

```json
{"id": "y30", "name": "Paint", "content": {"kind": "pixel", "pixels": "<hash>", "transform": [1.0, 0.0, 0.0, 1.0, 12.0, -4.0]},
 "opacity": 0.5, "blend": "multiply", "visible": false, "locked": true, "mask": {"pixels": "<hash>", "enabled": false}}
```

| field | is |
|---|---|
| `id` | `y` + a number where the engine made it; `grade` for the grade layer |
| `name` | the name shown, at most 100 characters; written only where there is one |
| `content` | what it is, by its `kind` (below) |
| `opacity` | how opaque it is, 0 to 1; written only where it is not 1 |
| `blend` | how it is laid over what is below it: one of the 27 composite modes of a layer mixer (see Grades); written only where it is not `normal` |
| `visible` | whether it is drawn; written only where it is `false` |
| `locked` | whether its content, its mask, its opacity and its blend are kept from changes; written only where it is `true` |
| `mask` | `{"pixels": hash, "enabled"?: false}`: a set of `r8` of the picture's size, 255 showing the layer, not moved with a pixel layer's transform; `enabled: false` draws the layer as if it had none. Any layer but the grade layer may have one; of a liquify or a reshape layer it scales the displacement. Written only where there is one |

| kind | content | does |
|---|---|---|
| `grade` | `{"kind": "grade"}` | the version's grade, at its place in the stack: what is below it is graded, what is above it is not |
| `pixel` | `{"kind": "pixel", "pixels": hash, "transform"?: [a, b, c, d, e, f], "retouch"?: true, "generated"?: true}` | pixels painted or pasted: a set of `rgba16f` tiles, premultiplied, linear BT.2020, of any size, placed on the picture by `transform` (x' = a·x + c·y + e, y' = b·x + d·y + f; the identity where it is not written); `retouch` marks the layer that the retouching tools paint into, and `generated` one that a generative model painted into (AI remove), which merge and flatten keep |
| `adjust` | `{"kind": "adjust", "grade": grade}` | a grade done to what is below it, edited as the grade of `{"level": "layer", "photo", "layer"}` (see Grades): no keys, no tracked window, and a node of the Photo tab first where it has one |
| `smooth` | `{"kind": "smooth", "strength", "texture", "radius"}` | skin smoothing by frequency separation of what is below it: `strength` 0 to 1, `texture` 0 to 1 (1 keeps all the fine texture), `radius` 0.5 to 500 pixels of the picture (`out_of_range` `smooth` otherwise) |
| `liquify` | `{"kind": "liquify", "field": hash, "freeze"?: hash}` | a displacement field (`rg16f`, a sample on each corner of cells of 4 pixels of the picture) that warps what is below it, and the mask (`r8`, of the same cells) of what its tools may not move |
| `beauty` | the beauty items (see Beauty of photos) | smoothing, brighter skin, bright eyes, white teeth and the blemishes of the faces of the picture healed |
| `reshape` | the automatic reshaping (see Beauty of photos) | the eyes, the face, the chin, the body and the legs reshaped |

A stack is checked whole, as an operation would leave it: it is empty, or it holds exactly one
grade layer, whose id is `grade`, of opacity 1, blend `normal`, no mask and not locked
(`out_of_range` `layer_kind`), and at most 100 other layers (`layers`); its ids are unique
(`taken` `layer`) and no other is `grade` (`layer_kind`); a name is at most 100 characters
(`label`), an opacity from 0 to 1 (`layer_opacity`), a hash 64 lowercase hexadecimal digits
(`hash`), a transform finite, each of its numbers within 1000000 either way and its determinant
at least 0.000001 either way (`layer_transform`), the grade of an adjustment layer a grade as a
photo's, and smoothing, beauty and reshaping within their bounds (`smooth`, `beauty`, `reshape`);
only pixel layers lie above the grade layer (`layer_above_grade`), and a stack holds one beauty
layer and one reshape layer at most (`layer_unique`). The model checks only the form of a hash:
what it names is checked against the pixel store as a client's transaction is applied (see The
pixel store of a project). A frame is checked against the picture grown by the rows that the
legs of the version's reshape layer add (see Beauty of photos), whether that layer is shown or
not.

A layer that `add_layer` is given no `index` for goes, in a stack that has layers:

| layer | goes |
|---|---|
| `pixel` with `retouch` (the Retouch layer) | right below the lowest liquify or reshape layer below the grade layer, so that what it repairs is warped with the picture; right below the grade layer where there is none |
| `pixel`, `adjust`, `smooth`, `liquify` | right below the grade layer |
| `beauty` | at the bottom (0, right above the picture) |
| `reshape` | right above the beauty layer, or at the bottom where there is none |

Added to a version with no layer, a layer comes with the grade layer: `[layer, grade]`, or
`[grade, layer]` with `index` 1, which only a pixel layer may be. Taking away the last layer
but the grade layer leaves the version with no layers where the grade layer is shown, so that it
is written as it was before it had any; a hidden grade layer stays, alone, and the version is
then drawn without its grade. A version whose stack is the grade layer alone and shown is drawn
as one of no layers.

**How a stack is drawn.** The picture and the layers below the grade layer are put together on
the processor, in linear light of BT.2020 (1.0 the white of SDR), premultiplied, in pixels of the
picture, from the bottom up, each layer that is shown as far as its opacity times its mask lets
it: a pixel layer laid over what is below it by its blend; an adjustment, a smoothing and a
beauty layer done to what is below it and mixed into it so; a liquify and a reshape layer
warping what is below it by its displacement, scaled so. The legs of a shown reshape layer then
stretch the whole of it, and the layers above the grade layer alike (see Beauty of photos). The
grade of the version is done to that (none where the grade layer is hidden), with its effects
(see Effects of photos), and the pixel layers above the grade layer are laid over the graded
picture, not graded, each by its blend, its mask and its opacity. A tile or a set that cannot be
read (taken away by hand, or unreadable) is drawn as its fill (transparent, showing everything,
moving nothing), said once in the log, and `viewer.photo` answers `"missing_pixels": true` while
such a photo is shown. Thumbnails, comparisons, the scopes and exports draw the stack alike.

The bitmaps of a version are of the size of the still that it starts from: `set_version` with
`media` is refused where the version has a layer that is not the grade layer, or a selection
(`out_of_range` `layer_media`). They stay where they are on the picture while its raw geometry,
its lens corrections or its Transform change (or its frame is turned or flipped while its
Transform is not the identity, whose perspective is made in the orientation shown): the picture
moves under them, as it does under painted pixels in Photoshop when a filter below them changes.
An orientation of EXIF read again (`media.refresh`) moves nothing.

**Layers copied between photos.** Within one project a client copies layers as they are, with
their hashes, and pastes them with `add_layer` (their ids empty) in one transaction, leaving out
the masks and the liquify layers whose picture is not of the size of the photo's that they go to
(pixel layers are kept, placed by their transform), and the analysis, faces, spots, band and
person of beauty and reshape layers (`analysis` `null`), which the engine puts in again. Across
projects their hashes are not in the store, and the paste is refused (`missing_pixels`).
`photo.layer_thumbnails` draws small pictures of the layers of the current version (`height` 64
where it is left out, at most 256; `layers` the ones asked for, every one where it is left out),
each a PNG, with one of its mask where it has one (`mask`), for the Layers panel of the desktop,
which shows the icon of a layer's kind where it has no thumbnail.

### The pixel store of a project

The bitmaps of the layers and the selections of photos, and the analyses of the faces and the
people in them, are side files of the project, kept by their content (`crates/pixels`): the
project names them by their hashes alone, so that its file and its journal stay small and an undo
swaps hashes. A **tile** is 256 × 256 samples of one format, row after row, little-endian:
`rgba16f` (four half floats a pixel, premultiplied RGBA, linear BT.2020), `r8` (a byte a pixel) or
`rg16f` (two half floats a cell, a displacement in pixels of the picture). A **set** is the compact
JSON of `{"format", "width", "height", "cell", "fill"?, "tiles": [[column, row, "hash"], ...]}`,
its tiles sorted by row and then column, each once, and a tile all of its fill (0, or the `fill`
of a set of `r8`) left out; a set of `cell` 1 has a sample centred on each pixel, and one of cell 4
a sample on each corner of its cells (`ceil(W/4) + 1` × `ceil(H/4) + 1` samples over a picture
of W × H). An **analysis** is the compact JSON of what was found of the faces and the people of a
picture (see Beauty of photos). Each is named by the SHA-256 of its bytes (a tile's are
`CLMBTILE`, the version 1, the code of its format, two bytes of nothing, its width and its height
and its samples), 64 lowercase hexadecimal digits, and is kept in the project's folder as
`pixels/tiles/<hh>/<hash>.tile` (zlib of those bytes), `pixels/sets/<hh>/<hash>.json` or
`pixels/analyses/<hh>/<hash>.json`, `<hh>` the first two digits of its hash: written beside its
place first, made read-only there, and never written again. A file whose bytes do not hash to its
name is taken as missing. A tool's stroke under way holds what it paints in memory under hashes
of its own (their first 16 digits 0), which never reach the disk: each file that an operation
names is written before the operation is applied.

Every hash that the operations of a client's transaction name (the pixels and the masks of the
layers of `add_layer` and `set_layer`, the selection of `set_photo_selection`, the fields and the
freeze masks of liquify layers, the analyses of beauty and reshape layers, and the layers and the
selection of every look that `add_version` and `add_photos` carry) is checked against the store
before it is applied: one that is not there is refused as `-32602` `{"reason": "missing_pixels",
"hash"}`, a set of another format or cell than its place needs (pixels `rgba16f` of cell 1, a mask
and a selection `r8` of cell 1, a field `rg16f` of cell 4, a freeze mask `r8` of cell 4) as
`{"reason": "pixels_format"}`, and a mask, a selection, a field or a freeze mask that is not of
the size of the picture of the version that it goes into as `{"reason": "pixels_size"}`. An
analysis is checked only to be there. Undo, redo and the engine's own changes are not checked
again: they name only what is there.

`photo.empty {"photo", "format": "rgba16f" | "r8" | "rg16f", "cell"?: 1 | 4, "fill"?: 0 | 255}`
writes the empty set that a new pixel layer, a liquify layer or a mask starts from, of the
picture of the current version (of a pixel layer and of a mask of the picture's size, cell 1; of
a field and of a freeze mask of the corner samples of cell 4; `fill` of `r8` only, 255 for a mask
that shows everything), and answers its `hash`, `width`, `height` and `cell`; the client then
sends `add_layer` or `set_layer` with it. Files that nothing names any more are deleted once a
start of the engine, a minute after the project is opened, while no job runs and no stroke is
under way: kept are the hashes that the project names as it was opened and as it is then, those
of every step that can be undone or redone, and those that the store wrote, read or held in this
session, with the sets and the analyses that they name; no file is deleted that is younger than
the start.

**The pixel store, as the engine checks it.** A refusal of the pixels that a transaction names
also gives the place of the operation in it (`index`) and the `hash`; `pixels_format` the
`format` and the `cell` of the set, `pixels_size` its `width` and `height` and the size `wanted`.
A hash that a stroke under way holds in memory (its first 16 digits 0) is `missing_pixels`: it
never reaches the disk. The picture that a mask, a selection, a field or a freeze mask is held to
is that of the version that the operation puts it in, as the transaction leaves it so far (a
photo or a version added, a version chosen, the still of a version set earlier in the same
transaction count): the size of its still as it is stored, read once of each file, or what the
facts of its media say where the still cannot be read; where its media is not in the project
yet, only the format and the cell are checked. A `pixels` folder that is a link or a junction is
not used: the engine then keeps the pixels of the session in memory alone, and logs it. The
analysis of a picture is kept by the **key** of the picture: the SHA-256, in hexadecimal, of the
compact JSON `{"media", "raw", "lens", "upright", "shown", "models"}` of the version, in that
order: the digest of the identity of the media that it starts from, its camera raw settings and
its lens corrections (or `null`), how the media puts the picture upright (`[quarters, mirror]`,
quarter turns clockwise and 1 for a mirror), how the Transform of the lens is turned (the media's
turns, then the frame's turns and flips, as `[quarters, mirror]`) where the lens has a Transform
that is not the identity (else `null`), and the versions of the models of an analysis by their
ids. Whatever moves the pixels of the picture gives it another key.

### Selections of photos

What is selected of the picture of a version is its `selection`, `{"mask": hash}`: a set of `r8`
of the picture's size, 255 selected, in pixels of the picture (see Layers of photos), or none.
`photo.select` makes a new one of a shape and of the selection that the version has, as the
selection tools of Photoshop do, and sets it with one `set_photo_selection`, one step (none where
nothing changes); a selection of nothing is none (`null`):

```
photo.select {"photo", "shape", "mode"?: "replace" | "add" | "subtract" | "intersect" (replace), "feather"?: 0, "antialias"?: true, "revision"?}
  → {"revision", "empty": true | false, "bounds": [x, y, width, height] | null}       (output pixels)
shape (by "kind"):
  {"kind": "rect", "x", "y", "width", "height"}        output pixels
  {"kind": "ellipse", "x", "y", "width", "height"}     output pixels
  {"kind": "polygon", "points": [[x, y], ...]}          output pixels, 3 to 100 000 points
  {"kind": "wand", "x", "y", "tolerance"?: 32, "contiguous"?: true, "all_layers"?: true, "layer"?: id}
  {"kind": "range", "qualifier": qualifier}            the qualifier of a corrector, on the photo shown
  {"kind": "all"} | {"kind": "none"} | {"kind": "invert"}
  {"kind": "layer", "layer": id, "of": "mask" | "alpha"}
  {"kind": "modify", "by": "expand" | "contract" | "feather" | "smooth", "px"}
```

A shape is in pixels of the output (the photo as its frame shows it), taken to the picture
through the frame and the legs of the reshape layer, made at the picture's size, feathered by
`feather`, and put together with the selection that the version has: `add` the more of either,
`subtract` the old where the new leaves it, `intersect` the less. `photo.selection.copy {"photo",
"layer"?, "merged"?: false, "cut"?: false, "revision"?}` makes the pixels selected of a pixel layer
(or, `merged`, of everything below the grade layer) a new pixel layer, its tiles written, and
answers it, `{"layer": layer}`, not added: a client adds it (Layer via Copy) or pastes it into
another photo; `cut` also clears them from `layer`, one step. A selection is made the mask of a
layer by `set_layer` with `{"mask": {"pixels": <the selection's mask>}}`.

A rectangle, an ellipse and a polygon are drawn on the picture with 4 × 4 samples a pixel, each of
their points taken to the picture where the output shows it (an ellipse through as many points as
half its length in pixels, 64 to 4096; where the legs bend the lines of the output, its edges
through points 2 pixels apart), so that a rectangle of a straightened photo is a polygon of the
picture; `"antialias": false` makes their edges, and the wand's, hard at 128. `all` is the whole
picture. `none` is a mask of nothing, laid as the others are: `replace` and `intersect` leave no
selection, `add` and `subtract` the selection as it is. `invert` is the inverse of the selection
(of none, the whole picture), and `modify` the selection changed by `px` pixels: `expand` and
`contract` by the exact distance from its edge at 128, with an edge of a pixel; `feather` by a
Gaussian of σ = px / 2; `smooth` by that Gaussian, then cut again at 128 with an edge of a pixel
(no selection stays none). These two take the selection's place whatever `mode` says, and are
feathered by `feather` too. `layer` is the mask of a layer (`"of": "mask"`), or the alpha of a
pixel layer on the picture, through its transform (`"of": "alpha"`).

The wand compares the photo as it is shown, in display values of 8 bits; with `"all_layers":
false`, the pixels of the pixel layer `layer` alone (of the background where it names none) as they
lie under the output, made display values. Their alpha is a fourth value, so that what is
transparent is not like what is black. It compares the output at its own size where it has at most
64 000 000 pixels, else at the largest power of 2 under that: a pixel is like the one at `x`, `y`
where none of its values is more than `tolerance` from that one's, `contiguous` keeps the pixels
joined to it side by side, and `antialias` makes the edge a ramp of a pixel; a point off the photo
finds nothing. `range` keys the picture below the grade layer as a grade sees it: the photo is
drawn with one corrector holding `qualifier` in place of the version's grade (the layers above the
grade layer and the effects left out, the grade layer shown), as Highlight BW shows its key, at the
size of the output, and the key is the mask. What the wand and the range find in the output is
taken to the picture: each pixel of the picture takes what the output pixel that it is drawn at
has, and one that the crop leaves out takes nothing.

The answer's `revision` is the project's after the step, or as it is where nothing changed; `empty`
says that nothing is selected, and `bounds` is the box, in output pixels within the photo, of what
is selected (`null` where nothing is, or nothing on the photo). `revision` in the params must be
the project's revision as the request begins, a change that the engine made of its own since
counting too (`-32001` `stale_revision`), and a photo whose current version changes while the
selection is made is refused as `-32001` `stale`, nothing applied.
Refused as `-32602`: a shape that is none of these (`shape`), a polygon of fewer than 3 or more
than 100 000 points (`points`), a `feather` or a `px` that is not from 0 to 1000 (`feather`,
`px`), a layer that is not there (`missing`), the alpha of a layer, or a wand of the pixels of a
layer, that is not of pixels (`layer`), the mask of a layer that has none (`mask`), and a selection
or a layer whose pixels are not in the store (`missing_pixels`) or not of their kind
(`pixels_format`). It draws on the graphics card (`-32004` without one).

`photo.selection.copy` copies a layer in its own pixels, none of them resampled: each is the
layer's premultiplied colour and alpha times the selection where the layer's transform puts it on
the picture, and the new layer keeps that transform. A merged copy is the picture below the grade
layer (everything below it put together; the background where the version has no layers) times
the selection, with no transform. With no selection the whole is copied. The new layer has no id
(`add_layer` gives it one) and no name, is Normal, opaque, shown and not locked, has no mask, and
is `generated` where what it was copied from was (the layer; of a merged copy, the version or a
shown layer below the grade layer). `cut` sets the layer's pixels to each times what is not
selected, by one `set_layer`, one step, and the answer then has its `revision`. Refused as
`-32602`: a copy that names no layer and is not merged, or is merged and names a layer (`layer`),
a merged copy that is cut (`cut`), a layer that is not of pixels (`layer`), a locked layer cut
(`layer_locked`), and a copy of nothing (`empty`); `revision` binds it as it binds `photo.select`.

`photo.empty` answers `width` and `height` in the set's own samples (of cell 4, its corners), and
refuses as `-32602` a `cell` that the format does not take (`rgba16f` 1, `rg16f` 4, `r8` 1 or 4:
`cell`) and a `fill` other than 0, but 255 of `r8` (`fill`).

### Tools on photos

The tools of the Photo page (brush, eraser, fill, gradient, move, free transform, the selection
tools, the retouching tools, liquify, AI remove and the tools of beauty) run in the engine, on the
photo that the timeline monitor shows, so that a stroke follows the pen with no round trip to the
page: the desktop binds a tool to the pointer of the timeline monitor with `photo.tool`; the
engine reads the pointer from the view itself (with the pressure and the tilt of a pen), draws
the brush and its previews as marks over the picture, shows the stroke as it goes from a look
that it holds aside, and applies the stroke when it ends as one transaction, one step. Only the
desktop binds a tool, as only it binds a window (`window.bind`).

```
photo.tool {"photo", "tool": {"kind", "layer"?, "target"?: "pixels" | "mask", "name"?, "options"?}, "revision"?} | {"photo", "tool": null}
  → {"binding": n | null, "kind": string | null}
photo.tool.set {"binding", "options"}                 → {}       (the options given changed, the others kept)
photo.tool.action {"binding", "action": "cancel" | "commit" | "clear_source" | "reset"}  → {"phase"}
notification photo.tool.state {"binding", "photo", "kind", "phase": "idle" | "stroke" | "committing" | "done" | "refused" | "ended",
  "revision"?, "reason"?, "layer"?, "source"?: [x, y], "selection"?: true | false, "face"?: id, "job"?: id}
```

`layer` is the layer that a tool works on, `target` its pixels or its mask for the brush, the
eraser, the fill and the gradient, and `name` the name of a layer that the tool makes, in the
language of the page (else `Retouch`, `Liquify` or `Layer`). A tool is let go with `tool: null`,
when the connection that bound it ends, when another photo is shown (`ended`, reason `photo`),
and when its pointer is taken (by `view.pointer`, `window.bind` or the view going: reason
`pointer`); a stroke under way is then cancelled. A commit that finds the version, or the layer
that it changes, no longer as its stroke began is refused (`refused`, reason `stale`), and nothing
is applied. `job` names a job that a tool started (see Jobs on photos).

| kind | works on | does |
|---|---|---|
| `brush` | the pixels of a pixel layer, or the mask of a layer that is not the grade layer | paints dabs of a round brush, by its size, hardness, flow and opacity and the pressure of the pen; on a layer without a mask, the first stroke starts from one that shows everything |
| `eraser` | as the brush | lowers the alpha, or paints the mask black |
| `fill` | as the brush | fills the region like the point clicked, within the selection |
| `gradient` | as the brush | paints a linear or a radial gradient, within the selection |
| `move` | a pixel layer | moves it, by its transform |
| `transform` | a pixel layer | scales, turns and moves it by its handles |
| `marquee` | the selection | a rectangle or an ellipse |
| `lasso` | the selection | a freehand or a polygonal outline |
| `wand` | the selection | the region like the point clicked |
| `heal` | the Retouch layer | paints what is sampled from a source, blended into its place |
| `spot_heal` | the Retouch layer | fills what it is painted over from what is about it |
| `clone` | the Retouch layer | paints what is sampled from a source as it is |
| `patch` | the Retouch layer | moves a region over another, blended |
| `red_eye` | the Retouch layer | takes the red out of pupils |
| `remove` | the Retouch layer | paints what is to be removed, which the job `remove` fills by AI |
| `liquify` | the topmost liquify layer, made where there is none | pushes, twirls, puckers, bloats, smooths and reconstructs the field, and freezes and thaws it |
| `blemish` | the beauty layer, made where there is none | adds a spot to heal, or takes one away |
| `ai_select` | the selection | the object or the sky at the point clicked, or the object in the box dragged, selected by AI (the jobs `object` and `sky`) |
| `faces` | nothing: it shows | draws the faces found and the spots of the beauty layer, and tells the face clicked (`face`) |

The Retouch layer is the layer given where it is a pixel layer that is not locked; else the
topmost pixel layer marked `retouch` below the grade layer; else a new one, made with the first
stroke where a layer of its kind goes (see Layers of photos).

**Binding a tool.** `photo.tool` answers `{"binding", "kind"}`: the binding is a number that the
engine gives (counted from 1 while it runs), kept with the connection that bound it, its photo and
its kind. The photo must be the one that the timeline monitor shows, and the project at
`revision` where it is given (else `-32001`, reason `photo` or `stale`). The pointer of the
timeline monitor is taken for the connection as `view.pointer` takes it, with the cursor `none`
for the tools that draw a ring (`brush`, `eraser`, `heal`, `spot_heal`, `clone`, `remove`,
`liquify`, `blemish`), `move` for `move` and `transform`, and `crosshair` for the others. A
connection binds one tool at a time: binding again ends the one before (`ended`, reason
`binding`). `{"tool": null}` answers `{"binding": null, "kind": null}`, ends the connection's tool
(reason `unbound`) and lets go of the pointer that the engine took for it, where it is still the
connection's; a tool whose connection ends is unbound too (reason `connection`). `photo.tool.set`
and `photo.tool.action` name a binding of the connection (else `-32001`, reason `binding`);
`photo.tool.action` answers the tool's phase. Refusals are `-32001` with `data.reason`: `desktop`
(a client that is not the desktop, or an engine that draws in no window), `photo`, `stale`,
`binding`, `pointer` (the pointer was taken by another as the tool was bound), `failed` (the
photo monitor has stopped), `draw` (the photo shown cannot be read, or there is no card),
`not_yet` (a tool that is not there yet), and the tool's own reasons (`layer`: no layer given, or
none of that id; `layer_kind`; `layer_locked`; `options`: an option that the tool does not take,
or out of its bounds; `missing_pixels`); a kind that is no tool is `-32602`, reason `kind`.

**The state of a tool.** Beside what the photo monitor tells (`idle`, `stroke`, `ended`), the
engine tells `committing` as a stroke's commit begins; `done` with `revision` once its transaction
is applied (the revision as it was, where the stroke changed nothing); `refused` with `reason`
and `message` where nothing is applied (`stale`, `missing_pixels`, `pixels_format`,
`pixels_size`, `layer_locked`, `layer_media`, `apply` for any other refusal of the transaction,
`failed`); and `idle` with `job` once a job that a tool asks for is queued for the connection
(`refused`, its reason, where it is not). The commits of a binding are applied one after another,
in the order of their strokes.

**The brush and the eraser.** Their options, each changed alone by `photo.tool.set`:

| option | default | bounds |
|---|---|---|
| `size` | 40 | 1 to 5000 pixels of the picture: the diameter |
| `hardness` | 0.8; 0.5 on a mask | 0 to 1: the share of the radius covered wholly |
| `opacity` | 1 | 0 to 1: the most that a stroke covers |
| `flow` | 1 | 0 to 1: what each dab adds |
| `spacing` | 0.25 | 0.01 to 10: the distance between dabs, as a share of the size |
| `pressure_size` | `true` | the pressure of a pen makes the dabs smaller (to a twentieth of the radius) |
| `pressure_opacity` | `false` | the pressure of a pen makes the dabs lighter |
| `colour` | `[0, 0, 0]` | sRGB, each 0 to 1; of a mask, its luma (black hides, white shows); the eraser has none |
| `smoothing` | 0.1 | 0 to 1: how much the points of the pointer are smoothed |

The points of a stroke are smoothed by a moving average of weight `1 − smoothing`, and dabs are
put along the smoothed line every `spacing · size` pixels (at least half a pixel), the first where
the stroke begins, each with the pressure there. A dab covers a pixel wholly within `hardness` of
its radius, nothing beyond its radius, and between them by a smoothstep; its alpha is the flow
times what it covers, which a stroke buffer accumulates (`S ← S + a·(1 − S)`), and the stroke is
laid once, at `opacity · S`, over the layer as it was when the stroke began: the brush's colour
(linear Rec.2020) laid Normal over the pixels, the eraser lowering them, or on a mask the colour's
luma, or 0 for the eraser, laid on its value. A pixel layer that does not hold the whole picture
is grown to hold it as its first stroke begins, by whole tiles to its left and top (its
`transform` moved with them, so that nothing moves on the picture). The first stroke on the mask
of a layer that has none starts from a mask of 255 of the picture's size (Reveal All), and its
commit sets it. Each stroke is one `set_layer` of the layer's content or mask, applied as one
transaction once the stroke ends (one step to undo); Esc (`cancel`) drops it and applies nothing.
A stroke begun before the one before it has been applied is laid on that one, and is applied
after it. The ring of the brush, and the ring of its hardness within it, are drawn about the
pointer.

### Jobs on photos

Heavy work on a photo (merging and flattening layers, content-aware fill, selections and removal
by AI, Super Resolution, the analysis of faces, one-click beauty, Upright) is a job: asked with
`photo.job`, run one at a time in the order asked, told by `photo.job.progress` and
`photo.job.finished` to the connection that asked, and cancelled by `photo.job.cancel` or when that
connection ends, which stops a running inference too. What a job changes is applied at its end as
one transaction, one step to undo (none where it changes nothing or fails), once it has checked
that what it read (the version, the selection, the layer that it changes) is as it was; else it
fails with the reason `stale`, and nothing is applied.

```
photo.job {"photo", "job": {"kind", ...}, "revision"?, "name"?} → {"job": "pj3"}
photo.job.cancel {"job"} → {}
notification photo.job.progress {"job", "photo", "kind", "stage", "share"}
notification photo.job.finished {"job", "photo", "kind", "outcome": "done" | "cancelled" | "failed", "revision"?, "reason"?, "message"?, "result"?}
```

`progress` begins with the stage `queued`, and `share` goes from 0 to 1. `name` is the name of a
layer that the job makes, in the language of the one who asked. A kind that needs a model that is
not installed fails at once with the reason `model` and `"result": {"model": id}` (see Inference).

| kind | fields | does | result |
|---|---|---|---|
| `merge` | `layer` | merges `layer` into the layer below it, a pixel layer that is not locked on the same side of the grade layer: the lower's pixels become those of the upper done to them, and the upper is taken away | `{layer}` |
| `flatten` | `discard_hidden?` (true) | the layers shown below the grade layer become one pixel layer, `Flattened`, at the bottom; those above it are kept | `{layer}` |
| `fill` | — | content-aware fill of the selection, into the Retouch layer | `{layer}` |
| `subject` | `mode?` | selects the subject | `{empty}` |
| `people` | `parts?: ["person", "face_skin", "body_skin", "hair", "clothes", "others", "background"]` (`person`), `mode?` | selects people, or those parts of them | `{empty}` |
| `object` | `points: [[x, y], ...]` (output pixels), `box?: [x, y, width, height]`, `mode?` | selects the object at the points or in the box | `{empty}` |
| `sky` | `point?: [x, y]`, `mode?` | selects the sky | `{empty}` |
| `remove` | `mask?: hash` (the selection where it is left out), or `point?: [x, y]` (output pixels: the object there) | fills what is removed by AI into the Retouch layer, marked `generated`, its seams blended | `{layer}` |
| `upscale` | `factor: 2 \| 4` | Super Resolution: a new still of the picture of the version made larger by AI, new media, and a new version that starts from it, marked `generated`, made the current one; a side longer than 16384 pixels is refused before anything runs (`too_large`, `"result": {"most_factor"}`) | `{version, media}` |
| `analyze` | `force?` | the analysis of the faces and the people of the current version (see Beauty of photos), kept by its picture unless `force` | `{analysis, faces, people}` |
| `beauty` | `style`, `strength?` (1), `deform?` (true), `faces?` | one-click beauty (see Beauty of photos) | `{layers, faces: [{face, items}]}` |
| `skin` | `strength?` (0.35) | AI skin smoothing: a smoothing layer masked to the skin of the faces and the bodies found | `{layer}` |
| `blemishes` | — | finds the blemishes of the faces, into the beauty layer, made where there is none | `{spots}` |
| `upright` | `mode: "auto" \| "level" \| "vertical" \| "full"` | the Transform of the lens corrections set from the lines found (see Lens corrections) | `{transform}` |

**Jobs on photos, as the engine runs them.** A job is named `pj` and a number, of the session of
the engine, never of the project. `photo.job` refuses a `photo` that is not there (`-32602`
`missing`), a `revision` that the project is no longer at (`stale_revision`), and a job of no kind
of the table, or whose fields are no object (`-32602` `{"reason": "job_kind"}`); it answers every
other at once, before anything is told of the job. A kind is given the fields of its job as they
were asked, `kind` among them. A `result` may name a layer that the changes of its job add by the
`$name` that they give it (see Names of a transaction): the id that the engine gave the layer is
told in its place. A job whose changes change nothing ends `done` with no `revision`; one whose
changes the project refuses ends `failed` with the reason `refused` and the refusal in `result`;
one that breaks down ends `failed` with the reason `failed`; a kind that is not built yet fails
with the reason `not_yet`, as a method that is not built yet is refused
(`-32601`, `{"reason": "not_yet"}`). A job that ends `cancelled` has the reason `cancelled`, and
nothing of it is applied. `photo.job.cancel` ends a job that waits at once; of a job that ended
already it answers `{}`, and a job that was never asked is refused (`-32602` `missing`). As a
connection ends, the job that it asked that runs is cancelled and those that wait are let go,
told to nobody. The engine's own jobs are asked by none and told to nobody, one of a photo and
its fields at a time, what they change the engine's own; and no job starts while the garbage of
the pixel store is collected.

### Effects of photos

A version of a photo may hold `effects`, its effects and detail, as Lightroom's Detail panel
(sharpening and noise reduction) and its Effects panel (the vignetting after the crop, and the
grain) have them (`crates/model/src/photo_effects.rs`; drawn by
`crates/compose/src/photo_effects.rs`). It is written only where it is set, each group only where
it is set, and a version without it is drawn to the bit as before, one of camera raw too (no
default of its own is applied).
`set_photo_effects {"photo", "effects"}` sets it on the current version, whole, or takes it away
(`null`, or effects of no group); out of its ranges it is refused (`out_of_range` `effects`).

```
"effects": {
  "sharpen": {"amount": 0.4, "radius": 1.0, "detail": 0.25, "masking": 0.0},
  "noise": {"luminance": 0.0, "luminance_detail": 0.5, "luminance_contrast": 0.0, "color": 0.25, "color_detail": 0.5, "color_smoothness": 0.5},
  "vignette": {"style": "highlight_priority", "amount": 0.0, "midpoint": 0.5, "roundness": 0.0, "feather": 0.5, "highlights": 0.0},
  "grain": {"amount": 0.0, "size": 0.25, "roughness": 0.5}
}
```

- `sharpen`: `amount` 0 to 1.5 (Lightroom's 0 to 150), `radius` 0.5 to 3 pixels of the output,
  `detail` and `masking` 0 to 1.
- `noise`: each 0 to 1 (Lightroom's 0 to 100).
- `vignette`: `style` `highlight_priority`, `color_priority` or `paint_overlay`; `amount` −1 to 1
  (darker below 0), `midpoint`, `feather` and `highlights` 0 to 1, `roundness` −1 to 1.
- `grain`: `amount`, `size` and `roughness` 0 to 1.

The values above are those that a group starts from when the Effects tab first sets it,
Lightroom's. Sharpening and noise reduction are done before the grade, and the vignette (after
the crop) and the grain after it, as Lightroom orders its panels.

The Effects tab of the Photo page shows Sharpening (Amount 0 to 150, Radius 0.5 to 3, Detail and
Masking), Noise Reduction (Luminance with its Detail and Contrast, Color with its Detail and
Smoothness), Post-Crop Vignetting (its Style; Amount and Roundness −100 to 100, Midpoint, Feather
and Highlights) and Grain (Amount, Size and Roughness), the others 0 to 100: Lightroom's values
over the engine's. A group that a version does not set shows the values that it starts from, and
the first change of one of its sliders sets it from them. Each change is `set_photo_effects` of
the effects whole, to each photo chosen with its own effects otherwise as they were; a drag, or a
run of keys, sends it again and again in a gesture, one step to undo. Reset sets the effects of
the photos chosen that have some to `null`.

### Beauty of photos

The beauty of a photo is two layers of its stack (see Layers of photos), below any liquify layer
of one's own: a **beauty layer** (`"kind": "beauty"`: smoothing, brighter skin, bright eyes, white
teeth and blemishes healed) at the bottom, and a **reshape layer** (`"kind": "reshape"`: the eyes,
the face, the chin, the body and the legs) right above it; one of each at most (`layer_unique`).
Both work from an **analysis** of the picture of the version (`crates/model/src/photo_analysis.rs`):
the faces found (`f1` the widest), each with the 478 points of its mesh, its pose and its width,
the people (`b1` the largest) with the 33 points of their pose and their masks, and the parts of
the picture (skin, hair, clothes, background), kept as a side file of the pixel store by the key
of the picture (its media, how its camera raw is developed, its lens corrections and how they
are turned), so that another version of the same picture uses it again.

```
{"kind": "beauty", "analysis"?: hash, "style"?: "natural" | "refined", "strength"?: 1.0,
 "smoothing": 0.35, "texture": 1.0, "brighten": 0.15, "eyes": 0.25, "teeth": 0.3, "blemishes": "off" | "red" | "red_and_dark", "moles"?: true,
 "edited"?: ["smoothing", "texture", "brighten", "eyes", "teeth", "blemishes"],
 "faces"?: [{"face": "f1", "off"?: true, "smoothing"?, "brighten"?, "eyes"?, "teeth"?}, ...],
 "spots"?: [{"x", "y", "radius"}, ...], "rejected"?: [{"x", "y", "radius"}, ...]}
{"kind": "reshape", "analysis"?: hash, "style"?, "strength"?: 1.0, "eyes": 0.2, "face": 0.2, "chin": 0.0, "body": 0.0, "legs": 0.0,
 "protect"?: 1, "all_faces"?: true, "person"?: "b1", "band"?: [y0, y1], "edited"?: ["eyes", "face", "chin", "body", "legs"],
 "faces"?: [{"face": "f1", "off"?: true, "eyes"?, "face_slim"?, "chin"?}, ...]}
```

Of a beauty layer, `smoothing` is 0 to 0.85, `texture` 0.8 to 1, `brighten` 0 to 0.6, `eyes` and
`teeth` 0 to 0.8 (`out_of_range` `beauty`); of a reshape layer, `eyes`, `face`, `body` and `legs`
0 to 1 and `chin` −1 to 1, `protect` the protection of the background of the body, 1 or 2 (2,
which is not written) (`out_of_range` `reshape`). `strength` is the strength of the style, 1 where
it is not written; the items in `edited` were set by hand, and a change of the style or of the
strength keeps them; a face of `faces` has its own values, or none (`off`); `all_faces` reshapes
every face, not only the subjects (at least 0.4 as wide as the widest). The legs of a shown
reshape layer stretch the rows of its `band` of the upright picture and so make the picture
taller, by `round(0.12 × legs × (y1 − y0))` rows at its bottom, after the layers below the grade
layer; `band` and `person` are written by whoever sets `legs` or `person`, from the `band` of
`photo.analysis`'s `people`, never by the engine on its own, so that what a frame is checked
against is the same at every undo and redo.

A beauty or reshape layer whose analysis is none, or of another picture, draws nothing of its own
(the legs stretch on). The engine then analyses the picture itself (the job `analyze`, asked by
none and told to nobody) and puts the analysis into those layers as a change of its own that is
no step, as it fills in the streams of media; a client never takes an analysis away (`set_layer`
of a content without one keeps the layer's). `photo.analysis {"photo"}` answers the analysis of
the current version as it is kept, and makes none (`"analysed": false` where there is none): its
`faces` (`id`, `rect` in output pixels, `width`, `score`, `subject`, `yaw`, `pitch`, `roll`), its
`people` (`id`, `rect`, `score`, and `band`, the rows that the legs of that person are stretched
over), and, of the reshape layer, `reshape.bent` (the straight lines of the background that the
reshaping of the body bends) and `reshape.legs_faces` (the faces of other people inside the band
of the legs). The job `beauty` (see Jobs on photos) sets the beauty layer and, where `deform`,
the reshape layer of the face, of a style (`natural` or `refined`) at a strength, the items set
by hand kept: it touches the faces alone, never the body or the legs. Copied settings carry the
beauty and the reshaping only where they are chosen (see Copying the settings of photos); presets
carry neither.

### The agent's look at photos

The agent sees a photo as the Photo page shows it, at its own pixels where it asks:
`photo.look {"photo", "area"?: {"x", "y", "width", "height"}, "scale"?, "bits"?: 16 | 8, "version"?}`
draws a part of the current version (or of the version `version`) as it is shown, `area` in pixels
of the output (the whole where it is left out), at `scale` (1 with an area, else the whole fitted
to 1024), at most 2048 × 2048, and answers it as a PNG of R'G'B' of 16 bits a channel (8 with
`"bits": 8`), base64, with its `width` and `height`, the `area` and the `scale` drawn, and for
each channel the least, the mean and the most of its values and the shares clipped to black and
to white (`stats`). `photos.list {"album"?, "offset"?: 0, "limit"?: 100}` (at most 500) lists the
albums of the project as a tree and its photos by pages, each with its file, its size, its
rating, its flag and its label, its versions, how many layers it has, whether it was edited and
whether it has a selection. Neither changes the project.

## Inference

The selections, the removal and Super Resolution by AI, and the analysis of faces and people run
models with ONNX Runtime in the engine (`crates/infer`), loaded as a library when it is first
wanted: the runtime of the processor that the app ships (`onnxruntime/onnxruntime.dll` beside
the engine), or that of DirectML for the graphics card, which is downloaded when it is asked for.
The device wanted is kept for the user, and takes the next start where another runtime is loaded
already.
The engine starts as ever with no runtime: what needs one says why it cannot run, and `ai.models`
tells it. The models, and the licence files that go with each, are downloaded when a feature first
needs them, by the desktop's main process, from the hosts that the registry names, each file
checked by its SHA-256, into the user's folder of AI (`%LOCALAPPDATA%\Columbina` on Windows,
`COLUMBINA_AI_HOME` for tests), or taken in by hand; the engine has no client of the web, and only
names files and paths. An entry of the registry that holds a file of no SHA-256 cannot be
downloaded (its state is `unpinned`), only imported.

```
ai.models {} → {"runtime": {"available", "device", "wanted", "loaded": {"version", "device"} | null, "cpu": {"path", "version"} | null,
                "gpu": {"installed", "version"}, "problem"?, "memory": {"models", "card"?: {"used", "budget"}}},
                "runtimes": [entry + {"state", "files": [{..., "path", "part", "state"}]}],
                "models": [entry + {"state": "missing" | "installed" | "imported" | "corrupt" | "unpinned" | "partial", "loaded", "files": [...]}]}
ai.configure {"device": "cpu" | "gpu"} → {"device", "restart"}
ai.import {"model", "path"} → {"state"}        (the main process only: the path chosen in the system's dialog)
ai.remove {"model"} → {"state"}                 (its files deleted, its sessions let go)
ai.verify {"model"} → {"state"}                 (after the main process put a download in place)
notification ai.changed {}
```

`model` names a model or a runtime by its id; `path` and `part` are absolute paths under the
folder of AI, the only place where the main process writes. An entry of the registry has its
`id`, `version`, `title`, `purpose`, `licence`, `notice` (what the model's card asks to be said),
`source`, `memory` (what it takes when it is loaded) and `files` (each with its `name`, `size`,
`sha256`, `urls` and `role`, the licence files `"role": "licence"`); a model imported without its
licence files is told `licence_missing`, and not refused.

**What `ai.models` tells.** It loads nothing: of the processor's library it reads the version
alone, without keeping it loaded, and it checks each file that is there by its SHA-256, again only
where the file's size or time of change is not what it was (so the first answer after a model of
hundreds of megabytes was put in place may take a second or two). A file's `state` is `missing`;
`partial`, where only its part is there (a download that runs, or one that was let go);
`installed`, of the SHA-256 that the registry pins; `imported`, of the SHA-256 that its import
recorded, where the registry pins none; `corrupt`, of another SHA-256, or of another size than the
registry pins; or `unpinned`, there with nothing to check it against. An entry's `state` is that of
its files that run, its licence files aside: `corrupt` where one is, `installed` where all are,
`imported` where all are there and one at least was imported, `partial` where one is a part, else
`missing`, or `unpinned` where the entry does not pin all its files. An entry whose files that run
are there and one of whose licence files is not says `"licence_missing": true`; a model says
whether a session of it is `loaded`. Of `runtime`, `available` is whether a model can run (a library
is loaded; or the graphics card is wanted and its runtime is installed; or the processor's library
is there and of 1.24 or later); `device` is where models run, the device loaded or else the one
that would be; `loaded` is the library that this engine loaded, which it keeps until it ends; `cpu`
is the processor's library, where it is there; `gpu.installed` is whether the two libraries of the
DirectML runtime are there and checked. `problem` says why models do not run as wanted:
`no_runtime` (there is no library of the processor), `old_runtime` (it is older than 1.24),
`runtime_failed` (it did not load), `gpu_missing` and `gpu_failed` (the graphics card is wanted,
but its runtime is not installed, or it or DirectML failed: models run on the processor),
`restart` (another device than the one wanted is loaded); `detail` says it in words, with the
paths and versions concerned. `memory.models` is what the models loaded are estimated to take,
`memory.card` what this engine uses of the memory of the graphics card and what the system lets
it use, where the system tells it.

**Changes.** `ai.configure` keeps the device in `ai.json` of the folder of AI (`{"device": "gpu"}`)
and answers `"restart": true` where a library of the other device is loaded in this engine already
(ONNX Runtime is loaded once in a process). `ai.import` takes the file at `path` as the entry's file
of its name, the case of its letters aside, or, where the entry has one file that runs, as that
file; it is copied into the entry's folder through its part and checked against the SHA-256 that
the registry pins, or, where none is pinned, its SHA-256 is recorded in `imported.json` of the
entry's folder. A file taken in without the entry's licence files is taken in all the same, and its
answer says `"licence_missing": true`. `ai.remove` lets go of the sessions of a model and deletes
its files, their parts and its `imported.json`, and its folder where that is then empty.
`ai.verify` checks the files of an entry again as they are now; a file that is not right is left as
it is, told `corrupt`, for the desktop to show and remove. Each change is told to every client as
`ai.changed` before it is answered; `ai.models` changes nothing and tells nothing.

| refused | when |
|---|---|
| `-32602` `missing` (`"what": "model"`, `model`) | `model` names nothing of the registry |
| `-32602` `relative` (`path`) | `ai.import` of a path that is not absolute |
| `-32602` `not_a_file` (`path`) | `ai.import` of what is not a file |
| `-32602` `file_name` (`model`, `path`) | `ai.import` of a file named as none of the entry's, where the entry has more than one file that runs |
| `-32001` `desktop` | `ai.import` of a client that is not the desktop, whose main process calls it with the file chosen in the dialog of the system |
| `-32001` `sha256` (`model`) | `ai.import` of a file of another SHA-256 than the one pinned: it is deleted, and nothing is kept |
| `-32001` `loaded` (`model`) | `ai.import` or `ai.remove` of the runtime that this engine loaded: it is changed after the engine restarts |
| `-32002` `ai_folder` (`model` or `path`) | a file of the folder of AI cannot be read or written, as the system's `message` says |

### Smart Reframe and SmartSwitch

Two video jobs of the Edit page, `reframe` and `smart_switch` (see Video jobs), each of which
commits one step that can be undone, and neither of which makes a series of its own: `video.series`
of either answers `{"series": []}`. What they read is made in the job where it is missing, as the
jobs that make it make it: the `scene` series of each clip's media for Smart Reframe (as
`scene_cuts` does, by TransNetV2 where it is installed, else by the classic method), and the `vad`
series of each angle's media for SmartSwitch (as `transcribe` does).

```
video.job {"job": {"kind": "reframe", "timeline", "clips": [ids], "object": {"auto": {}} | {"box": [x, y, width, height], "frame": n}}} → {"job"}
video.job {"job": {"kind": "smart_switch", "timeline", "clip", "settings"?: {...}}} → {"job"}
```

**Smart Reframe** (Reference Manual 20, pp. 811–812) keys the place of clips of media with a moving
picture on tracks of picture, so that a picture of another shape than the timeline's fills it and
keeps what it is about in view; what Resolve does with Mismatched Resolution set to Scale Full
Frame With Crop is done here by the clip's own scale. `object` is `{"auto": {}}`, Auto (the only
one of several clips), or a Reference Point: a box in shares of the clip's upright picture (x right,
y down, 0 to 1 over its width and its height; cut to the picture) drawn at the source frame `frame`,
which the clip shows, of one clip. Of each clip:

- The window is the largest of the timeline's shape that fits in the upright picture, and
  `transform.scale` is set once to the number that makes it fill the timeline (at most 16). A clip
  whose picture has the timeline's shape is left as it is, and is not among the `clips` of the
  result.
- The frames of the media that the clip shows are cut into shots at each frame whose `scene`
  probability is 0.5 or more, above that of the frame before it and no lower than that of the frame
  after it.
- Each shot is looked at 4 times a second, from its first frame, in pictures of at most 640 pixels
  on their long side, colour managed. Auto finds there the objects of D-FINE-N (`dfine_n`; a person
  is COCO's class 0, any other class another thing), or without it the people of `pose_full`, or
  without either the salient part of the picture by `birefnet_lite`; and the faces of
  `blazeface_full` where it is installed. A thing goes on the track of its kind that it overlaps
  most, at an intersection over union of 0.3 or more, across at most 2 samples where it was not
  found; the shot follows the track of most weight: the share of its samples that the track is
  found at, times the mean area of its boxes, times how near the middle of the picture they are (1
  there, 0 at a corner), times 3 for a face, 2 for a person and 1 for another thing. A Reference
  Point is followed from its frame to both ends of the clip: by `vittrack` from frame to frame
  (lost where its score is below 0.2), else by `edgetam_video` from sample to sample given the
  box by its corners, as SAM 2 is, else by the point tracker on the box's corners, which needs no
  model.
  A sample where nothing was found takes the place between its neighbours that were.
- The window of a shot stays still at the mean place where what it follows moves less than a
  tenth of the window's free travel each way; pans on the line of least squares where it goes one
  way (back by at most a twentieth of the travel from one sample to the next); else follows the
  curve of least squares of degree 3 at most, what that leaves of the way smoothed by a One Euro
  filter forward and backward. Every place is held where the window lies within the picture.
- `transform.x` and `transform.y`, in widths and heights of the timeline as the compositor places
  a fitted picture, are keyed at the source frames of as few of the samples as give every sample
  its place on the lines between the keys: one key of a still shot, the two ends of a pan (more
  where it is held at an edge of the picture), and of a follow each sample where it does not go on
  a line; the last key of each shot is `hold`, so that the window moves at the cut, and the others
  `linear`. An axis along which the window cannot move (the height of a wide picture on an upright
  timeline) is set to the number 0.

The changes are `set_clip_keys` of `transform.scale`, `transform.x` and `transform.y` of each clip,
all the clips' in one step, applied where each clip has the source and the transform that the job
read and the timeline its size (else the job fails `stale`). The result is `{"clips": [ids]}`, the
clips keyed. The job's lane is that of D-FINE-N: `gpu` where its sessions run on the graphics
card. Auto fails at once with the reason `model` and `"result": {"model": "dfine_n", "or":
["pose_full", "birefnet_lite"]}` where none of the three is installed.

**SmartSwitch** (pp. 900–902) cuts a clip of a multicam clip, `clip` (its picture, or a clip of its
sound linked to it), to the angle of whoever speaks. It takes the clip whole, which plays forward
at one speed. `settings` holds the controls of the dialog, each of Resolve's name and its default
where it is left out:

| setting | default | what |
|---|---|---|
| `min_edit_s` | 2 | Minimum Edit Duration, 0.1 to 60 s: no piece is shorter, the first and the last among them |
| `delay_s` | 0.5 | Edit Change Delay, 0 to 10 s: how long after the speaker changes the angle does |
| `auto_wide` | true | an angle is wide where most of the times that it was looked at it shows two faces or more, or a largest face below 0.15 of the picture's height, or none (BlazeFace finds no face further than about 5 m) |
| `wide` | `[]` | the angles that are wide besides, by their place in the table of angles |
| `wide_frequency` | `"medium"` | `"low"`, `"medium"` or `"high"`: in each stretch of 30, 20 or 10 s with no wide shot, its quietest 3 s on a wide angle, longer up to 6 s while it stays quiet |
| `wide_at_ends` | true | the first and the last 3 s on a wide angle |
| `wide_in_silence` | true | each silence of more than 2 s, where no angle's speech is 0.5 or more, on a wide angle |
| `switch` | `"video"` | `"video"` (Video Only: the picture changes angle, and the sound is cut with it and keeps its own) or `"both"` (Video and Audio) |
| `fast` | false | Use Audio Only Fast Analysis: nothing is looked at |

Every 100 ms of the clip, each angle with a track of picture is weighed: the mean of its `vad`
series over the block, times the logistic of its level there (the RMS of its sound at 16 kHz, in
dB) above the median level of its blocks of speech, over 6 dB, so that of the angles that hear one
speaker the one whose microphone is nearest hears them most; 0.5 more where the speaker of the
words there, in a transcript of its media that names speakers, is one that it hears best of the
angles. Unless `fast`, the angle is looked at 5 times a second: the faces of `blazeface_full`, and
the gap of the lips of the largest by `face_mesh` (its points 13 and 14) over the face's height; its
weight times one half and half its closeness (the largest face's height over 0.35 of the picture's,
at most 1), times one and its mouth's movement (the deviation of the gap over 0.5 s, over 0.02, at
most 1). A dynamic programme chooses the angle of each block that is worth the most in all, each
change costing 1, every piece at least `min_edit_s` long, the weights moved `delay_s` later, and a
wide angle worth 4 where a wide shot is wanted and nothing elsewhere.

The changes, worked out on the project as the job read it, one step: `switch_angle` of the clip to
the angle of its first piece where it shows another, then `cut_angle` at the first frame of each
later piece, each naming the clip that lies across that frame once the edits before it are made
(`which` as `switch` says, `linked` true); they are applied where the project is still the one read
(else the job fails `stale`), so that the clips that those edits name are the ones that the commit
makes. The result is `{"cuts": [frames], "angles": [angles]}`: the frames of the timeline cut at,
and the angle of each piece from the clip's first frame, by its place in the table of angles. The
job's lane is `cpu`. Unless `fast`, it fails at once with the reason `model` and `"result":
{"model": "blazeface_full"}` (or `face_mesh`) where that is not installed; without Silero VAD it
fails as the `vad` series does.

| failed | when |
|---|---|
| `job_fields` | a field that the kind does not take; `object` of neither shape, or a box with nothing of the picture; a Reference Point of several clips, or at a frame that the clip does not show; `settings` out of their bounds, or naming an angle that is not there |
| `stale` | the timeline, a clip or its media is not there, or the project changed as said above |
| `no_media` | a clip of `reframe` that is not of media with a moving picture on a track of picture; a clip of `smart_switch` that is of no multicam clip, or of one with fewer than two angles of picture |
| `failed` | a clip of `smart_switch` that plays backward or along speed points; a picture or a sound that cannot be read; an edit that is refused (a track locked) |
| `model`, `cancelled` | as every video job |

## The transport

There are two independent transports: the **source monitor** loads one media item, and the
**timeline monitor** loads a timeline and composes its enabled video tracks and its shown
(enabled) subtitle track, of which a timeline has at most one.
Each has its own playhead, loaded item, speed and proxy preference. Every request and state
notification names `monitor: "source" | "timeline"`; protocol 2 requires it. Each draws in its
own view (above), when attached. Starting either monitor waits until the other has stopped
playing, including stopping its sound, before starting the requested monitor.

- **Who sends them.** Any client (`desktop`, `agent`, `cli`); all clients see and move the same
  pair of transports. A `--headless` engine has nothing to show and nowhere to play sound:
  every `transport.*` is answered `-32601`.
- **Answers and what is told.** `transport.load` is answered once the media is open and its frame
  0 is shown (about 100–300 ms; other connections are answered meanwhile), with the state, which
  is also told to everyone **before** the answer. Every other method is answered at once with `{}`
  (or the state, for `transport.state`): the answer is queued before the transport is given the
  command, so what it did is always told **after** the answer, in a `transport.state`
  notification to every connection that said hello. So a page that sends seeks as the playhead
  is dragged is never held up by them.

| method | params | result |
|---|---|---|
| `transport.load` | `{"monitor":"source", "media":"m1"}` or `{"monitor":"timeline", "timeline":"t1"}` | the state |
| `transport.play` | `{"monitor":m, "speed":s}`: a whole number from −8 to 8, not 0; 1 if left out | `{}` |
| `transport.pause` | `{"monitor":m}` | `{}` |
| `transport.seek` | `{"monitor":m, "frame":n, "scrubbing":false}` (`scrubbing` false if left out) | `{}` |
| `transport.step` | `{"monitor":m, "frames":n}` | `{}` |
| `transport.state` | `{"monitor":m}` | the state |
| `transport.proxies` | `{"monitor":m, "on":true \| false}` | `{}` |
| `transport.scrub_audio` | `{"monitor":"timeline", "on":true \| false}` (phase 3, T18) | `{}` |
| `transport.loop` | `{"monitor":"timeline", "on":true \| false}` (phase 3, T20b) | `{}` |
| `transport.play_range` | `{"monitor":"timeline", "from":n, "to":n}`: `from` 0 or more, `to` after it (phase 3, T20b) | `{}` |

Here `m` is `"source"` or `"timeline"`. Missing, null or unknown monitors, unknown parameters,
and fields for the wrong monitor are refused with `-32602`.

**The state** (the result of `transport.load` and `transport.state`, and the params of the
notification `transport.state`):

```json
{"monitor":"source", "media": "m1", "frame": 37, "playing": false, "speed": 1, "exact": true,
 "shown": 37, "last": 99, "sound": "off", "source": "proxy", "proxies": true}
```

- `media`: the media loaded, or `null` (then `frame`, `shown`, `last` and `source` are `null`
  too).
- `frame`: the **playhead**: the frame shown while playing, the frame sought or stepped to
  otherwise. Frames are numbered at the rate of the media (`facts.video.rate`), from 0, its
  first frame, as `media.import` describes; for sound alone, see below.
- `playing`, and `speed`: the speed it plays at, or played at last (1 at first).
- `exact`: whether the picture shown is the frame at the playhead. False while scrubbing, when
  a key frame stands in for it (below), and when the frame sought could not be decoded (the
  picture shown before stays; the engine logs `transport_error`).
- `shown`: the frame whose picture is shown (the key frame standing in, while scrubbing);
  `null` for sound alone.
- `last`: the last frame: from the duration of the media (`round(duration × rate) − 1`), until
  the engine decodes to the end and finds where it truly is.
- `sound`: `"none"` (the media has no sound), `"on"` (played, and the clock of the picture),
  `"off"` (not played now: paused, or, on the source monitor, a speed other than 1), or
  `"unavailable"` (there is no
  output device, or it failed: the picture plays alone, by the clock of the system; the engine
  logs `sound_unavailable` or `sound_failed`). A device fails when it says so (unplugged, turned
  off), when it asks for no sound within 750 ms of being started (a Bluetooth headset takes some
  300 ms to wake), when it stops asking for 500 ms once its sound has started to be heard, or
  when it goes on asking and lets no sound be heard within 2 s of being started: playing goes on
  at once from where it is, by the clock of the system, with `sound: "unavailable"` (logged
  `transport_sound_lost`). The device is opened anew at the next `transport.load` or
  `transport.play` that plays sound, and so is the default device of the system when it is
  another than the one opened (a headset plugged in, or chosen in the settings of the system),
  so that sound is `"on"` again as soon as it can be.
- `source`: where the picture is read from: `"proxy"`, the proxy of the media (see Proxies), or
  `"original"`, the media itself (as is sound alone).
- `proxies`: whether proxies are used (`transport.proxies`; `true` at first).

**The timeline state** has `monitor:"timeline"` and `timeline` in place of `media`, plus `late`:

```json
{"monitor":"timeline", "timeline":"t1", "frame":37, "playing":false, "speed":1,
 "exact":true, "shown":37, "last":249, "late":0, "sound":"off",
 "source":"mixed", "proxies":true, "scrub_audio":true}
```

- `scrub_audio` (phase 3, T18): whether dragging the playhead plays the sound under it (Timeline ›
  Audio Scrubbing, Shift+S, on at first, p. 731), as `transport.scrub_audio` sets it. It is kept
  when another timeline is loaded. `transport.scrub_audio` is of the timeline monitor only: with
  `"monitor":"source"` it is refused with `-32602 {reason:"monitor"}` (the source monitor plays
  no sound while its playhead is dragged).
- `loop` (phase 3, T20b): whether playing goes round (Fairlight's Loop, Ctrl+/, p. 3744), as
  `transport.loop` sets it; left out where it does not. Forward, playing that reaches the last
  frame (or the end of the range played) goes on from frame 0 (or the start of the range) at the
  same speed; backward, from the end to the start. The sound starts again there. While
  automation is recorded, going round stops the pass as a stop does (what it wrote is one step of
  undo, and what is held is let go of as at a stop), and the next round is a pass of its own. It
  is kept when another timeline is loaded.
- `range` (phase 3, T20b): `{"from":n, "to":n}`, the frames that `transport.play_range` plays
  (Play In to Out, Alt+/, p. 3745), while it plays them; left out otherwise. `transport.play_range`
  seeks to `from` and plays forward at speed 1; the playhead stays within the range, and `to`
  is its last frame, played whole: playing stops on it once past it, or goes round to `from`
  where `loop` is on. The last frame of the timeline is played whole likewise. Both ends are clamped to the
  timeline; a range that is then empty plays nothing. `transport.play`, `.pause`, `.seek` and
  `.step` end the range. `transport.loop` and `transport.play_range` are of the timeline monitor
  only: with `"monitor":"source"` they are refused with `-32602 {reason:"monitor"}`, and a range
  that begins before 0 or does not end after it begins with `-32602 {reason:"range"}`.

- Timeline positions use the timeline's frame rate; `last` is `max(duration - 1, 0)`.
  An empty timeline shows black at frame 0. Removing the loaded timeline unloads it and clears
  its view. A missing timeline is refused with `-32602 {reason:"missing", timeline:"..."}`.
- `shown` identifies the last composed timeline frame; individual layers may stand in with a
  key frame while scrubbing, or their track's previous picture when decoding is late. `exact`
  is true only when every media layer is exact. `late` counts playback frames for which at
  least one layer was unavailable, once per frame, and resets when playback starts from pause.
- `compared` (where a wipe or split screen is on): the frame of the timeline that each of its
  references shows for the frame shown (see Comparisons in the viewer).
- `fusion` (where the Fusion view is on, `viewer.fusion`): `{"clip", "node"?, "shown",
  "canvas": [w, h], "size"?: {"width", "height"}, "picture"?: {"x", "y", "width", "height"}}`,
  the node of the composition of a clip whose picture the monitor shows in place of its frame,
  whether that picture is drawn at the frame shown, and where it lies in the frame; left out
  where the monitor shows its frame (see The Fusion view, in Comparisons in the viewer). It is
  let go of when a timeline is loaded or unloaded.
- `recording: true` while automation is recorded as the timeline plays (`automation.record`; see
  Recording automation); left out where it is not. `all_read: true` while All Read is on
  (`automation.all_read`, T16b); left out where it is not.
- `multicam` (where the Multicam Viewer is on, `multicam.viewer`): `{"side", "page", "pages",
  "large", "clip", "timeline", "frame", "angles": [names], "cells": [angles], "active", "audio",
  "width", "height", "level", "late"}`, what its grid shows (see The Multicam Viewer); left out
  where it is off.
- `source` is `"original"`, `"proxy"`, or `"mixed"` when the composition contains both. A frame
  of only titles/colours or black uses `"original"`. Proxy switches and repairs of media that
  the timeline shows invalidate read-ahead and take effect on the next composition,
  immediately when paused; a proxy of other media changes nothing of the monitor.
- Edits and undo/redo redraw the paused frame. During playback the next frame uses the new
  project without stopping; a shortened duration clamps the playhead. Old decode results
  cannot be published into a new project generation. Only what a change touches starts again:
  a change of another timeline, of bins, of media that the timeline does not use (a proxy the
  engine made of it too) keeps the read-ahead pictures and the sound; a change only of what is
  seen (tracks of picture, the media and proxies under them, size, rate) starts the read-ahead
  again and keeps the sound playing; and a change of what is heard never starts the sound
  again (phase 3, T5): a change of a setting that the mix takes as it plays (a fader, a pan, a
  trim, a send's level, a mute, a solo, a parameter of Dynamics, the equalizer or an effect, a
  clip's gain or pan where it is one number) is heard within some 35 ms, ramped over 10 ms; any
  other change of what is heard from where the mix is to the end (clips added, moved or
  trimmed, their keyframes, fades and speeds, effects added or turned on, the routing, the
  lanes) is heard once another mix, built in the background, takes the place of the one that
  plays at a sample some 150 ms ahead (further where the mix takes longer to build), the two
  crossfaded over 10 ms. Only a change of the rates of the timeline starts the sound again at
  the playhead. Where the mix of a play or a seek is not ready within 2 s (a drive that sleeps),
  the picture goes on by the clock of the system (`sound` is `"unavailable"`), and once it is
  ready the sound starts again half a second ahead of the picture and becomes the clock when it
  is heard (`sound` is `"on"` again).
- Each enabled video track reads ahead independently, including upcoming cut/transition
  handles. The shared decoder pool allows twelve decoders, and of one media and source kind
  two for each enabled track of picture that uses it (two at least), so that tracks reading one
  media at once do not take turns with its decoders. At most twelve decoders of the monitor and
  an export together use the graphics card; any more decode on the processor.
  Only unheld composition targets are reused, so a view never samples a target being rewritten.
- **Sound at every speed (phase 3, T18).** At every speed of `transport.play` (−8 to 8) the
  timeline's sound is played and is the clock of the picture, `sound` `"on"`: the mix plays the
  timeline at that speed, forward or backward, each clip resampled to its own speed times the
  speed of playing, so that the pitch follows the speed (2 plays a tone of 440 Hz at 880 Hz, −1
  plays the sound reversed), as a clip's speed without Pitch Correction does; at a speed other
  than 1, Pitch Correction and a clip's own pitch are not applied (in DaVinci Resolve only the
  slow motion of K+L is pitch-corrected, and only on macOS, p. 3745); back at 1 they are applied
  again, the sound as the export has it. Above 2 times (shuttling) the clips are read through a
  shorter filter (3 zero crossings on each side in place of 16), what would fold back staying
  some 44 dB down. Fades, keyframes and lanes are where the timeline is, and the effects run on the sound as it comes out (so that backward
  they hear it reversed, as a clip played in reverse is). Sample `n` heard after playing started
  at sample `f` of the timeline at speed `s` is sample `f + s·n` (at the timeline's rate), so
  the picture keeps to the sound at every speed. A change of speed while the sound plays does not
  start it again: the mix at the new speed is built in the background from where the sound will
  be some 150 ms ahead (further where it takes longer to build) and takes the place of the one
  that plays there, crossfaded over 10 ms; the playhead keeps its speed until then, and changes
  it at the sample where the sound does (`speed` in the state is the new one at once). Speeds
  below 1 (K+J, K+L) cannot be asked for (the speed is a whole number): they are later.
- **Scrubbing with sound (phase 3, T18).** While `scrub_audio` is on, each scrubbing seek
  (`"scrubbing": true`) of the timeline monitor plays a **grain**: 60 ms of the timeline from the
  start of the frame sought, forward at speed 1, through the whole mix (its effects too), faded
  in and out on straight lines over 5 ms at either end, as the export has it (Pitch Correction and
  a clip's pitch too). The first is heard once its mix is built (some 30–100 ms); each next takes
  the place of one that still sounds, crossfaded over its fade of 5 ms, some 20 ms after what is
  mixed (further where the grain before took longer to build), built again further ahead where it
  was not ready in time, so that its sound starts at the frame sought; seeks that come while a
  grain is built are taken together (only the last is played). The sound stops when the dragging
  stops (the last grain plays to its end) and ends a second after the last grain was asked for; a
  seek that is not scrubbing lets the last grain end as it is; pausing or turning `scrub_audio`
  off fades it out over 5 ms, and playing ends it at once. Changes of the project are heard from
  the next grain on, and a change of the rates of the timeline starts the grains again. While
  grains play, `sound` is not `"on"` (the picture is not played, and the sound is no clock).
- At playback speed 1, enabled audio tracks are mixed at the timeline sample rate in stereo,
  then converted to the device's rate and channel layout. Disabled tracks/clips are not decoded.
  Each clip applies its gain, linear fades and equal-power crossfades sample by sample. Pan is
  equal power, `√2·cos θ` on the left and `√2·sin θ` on the right with `θ = (pan + 1)·π/4`, each
  applied to its own channel: centred it preserves level, and on stereo media it is a
  **balance**, not a re-panning of a mono sum, so a hard pan keeps one channel (3 dB louder) and
  drops the other. Combined tracks are limited to [-1, 1]. Clip speed resampling changes pitch,
  with a windowed-sinc low-pass filter for speed-up whose length grows with the speed (16 zero
  crossings each side up to 32 times, 512 samples each side above that), so that what would be
  above the new Nyquist frequency does not fold back; reverse clips read backward. Pitch preservation belongs to a later audio phase.
- The device's played samples (including its latency) drive the picture clock. Pausing and
  monitor handover stop that output. Direct seek preserves playback and starts the mix at the
  new position; edits replace the queued old mix at the current playhead. A failed device falls
  back to the monotonic clock from the last heard position and is retried on the next play.
  Every speed plays its sound (phase 3, above; the source monitor's speeds other than 1 are still
  silent). No enabled audio clips reports `"none"`; paused audio reports `"off"`.

**Test hook.** Only with `--test-hooks`, `transport.frame_digest {"monitor":m}` reads the current
rendered frame and returns `{monitor, frame, width, height, hash, pixels}`. `hash` is SHA-256 of
the entire RGBA frame, for regression comparisons; `pixels` contains the four top-left RGBA
pixels. It is not a playback operation or project identity. Without the flag, or headless,
the method returns `-32601`; before a picture is loaded it returns `-32004` `not_loaded`.
While timeline sound is playing, the hook also returns `audio_samples` (device-rate samples
heard since that output started), `audio_frame` (the corresponding timeline clock frame) and
`audio_sample` (where the mixer is in the timeline, in timeline samples: the sample it started
at plus those heard, at the timeline's `sample_rate`, each times the speed it was heard at, T18),
so a test can tell the sound from the
picture by the mixer itself rather than by the clock that the sound drives.
They are given while the timeline's sound is `"on"`; `audio_frame` or `audio_sample` is `null`
while the output has no clock yet or the mixer has not started. With them come
`audio_short_runs` (runs of the device short of sound since the output started),
`audio_underruns` (reads of a clip whose sound was not read ahead yet, since the monitor first
played), `audio_swaps` (graphs of the mix swapped in as the project changed, likewise),
`audio_late_swaps` (graphs that were ready after their sample and were built again),
`audio_mix_priority` (`"ProAudio"`, `"TimeCritical"` or `"Normal"`: what the thread of the mix
was given by the system) and `audio_capture_dropped` (frames that a `capture` output left out).
These fields are absent after pause and are only for audio/picture regression checks.

The media-specific details below describe the source monitor. Seek, pause, step, speed bounds,
scrub settling and end-of-playback rules also apply to the timeline monitor.

**When it is told.** The notification `transport.state` is sent to every connection that said
hello: at once after each method that does something (even one that changes nothing, so that its
sender hears back), when playing stops (at an end, or paused), when a scrub settles, and when the
media is unloaded; while playing, as the playhead moves, **at most 30 times a second**.

- **`transport.load`** loads the media in place of the one loaded (which stops playing) and shows
  its frame 0, paused. The picture is decoded on the graphics card where it can, else on the
  processor. Media that is not in the project is refused (`-32602`, `data: {"reason": "missing",
  "media": "m9"}`); a file that cannot be opened or decoded is refused as `media.import` refuses
  it (`-32002`, `data: {"path", "reason", "message"}`), and then nothing is loaded (the state says
  `media: null`). When the media loaded, or being loaded, is **removed from the project** (by a
  transaction, an undo or a redo), it is unloaded (once its load is done), and the state is told
  with `media: null`; the view is cleared. While a load is being done, the other methods are
  taken, and done after it (they are not refused as `not_loaded`).
- **Sound alone** (music, a recording) plays as media with a picture does, with no picture: the
  view is black, and `shown` is `null`. Its frames are on a grid of the rate of the **first
  timeline of the project** when it is loaded, or 25 a second if the project has none, from
  frame 0 at the start of its sound to `last` (from its duration). At speed 1 its sound is the
  clock; at the other speeds and backward the playhead moves in silence.
- **`transport.play`** plays from the playhead, or, if it plays already, changes speed from where
  it is (the playhead does not jump). Negative speeds play backward; at speed 1 the sound is
  played, at every other speed (2, 4, 8, and backward) none. It stops at the last frame playing
  forward and at frame 0 playing backward, and the state is told (`playing: false`); playing
  forward from the last frame (or backward from frame 0) stops at once. At 2×, 4× and 8× frames
  are decoded as fast as they can be and those that come too late are passed over (on media of
  long groups of frames, the transport goes on from a key frame when it falls far behind).
  Backward, each frame is sought: on a proxy, and on media whose every frame is a key frame,
  every frame is shown (60 a second of a proxy of 4K at 60); on media of long groups of frames
  read without a proxy, only some are decoded in time, and those are shown.
- **The clock.** At speed 1 with sound, the sound that the device has played (its latency
  counted) is the clock, so that the picture follows what is heard; otherwise the monotonic
  clock of the system. The frame shown at a time is the frame that the clock is at, rounded
  down: `floor(t × rate × speed)` frames from where playing started (playing forward from frame
  `n` starts at the start of `n`, backward at its end, so that `n` is shown for a whole frame
  either way). A frame is never shown before its time; one that comes too late is not shown.
- **`transport.pause`** stops where it is: the playhead is the frame shown, and the sound stops at
  once.
- **`transport.seek`** shows `frame`, clamped to the media (0 to `last`). While playing, it plays
  on from there (unless `scrubbing`). Seeks that come while the engine decodes are taken
  together: only the last is decoded.
- **Scrubbing** (`"scrubbing": true`, while the playhead is dragged; it pauses playing). Send a
  seek at most every 1/30 s while dragging. The engine shows at once the **key frame** at or
  before the frame (`exact: false`, `shown` the key frame; a key frame already shown is not
  decoded again), and once no newer seek has come for **150 ms**, the frame itself (`exact:
  true`). A frame of media whose key frames are not known (MPEG-TS and MPEG-PS where it has not
  been decoded yet) is decoded at once, and so is every frame of a **proxy**, every one of which
  is a key frame: then the first state told of each seek is `exact: true` (some 3–15 ms after the
  seek). Showing a frame that is not a key frame takes up to a few hundred milliseconds on long
  groups of frames (4K HEVC from a camera read without a proxy).
- **`transport.step`** pauses, then moves exactly `frames` frames (negative is back), clamped to
  the media, and shows that frame. Steps sent faster than they are done are added up.
- **Proxies.** Where the media has a proxy (see Proxies) and proxies are used, its picture is read
  from the proxy (`source: "proxy"`), and its sound from the media; the frames, `last` and the
  clock are the media's. **`transport.proxies`** turns their use off (`{"on": false}`: the media
  itself is read, as DaVinci's "Use proxy media" unticked) and on again, for every client, and is
  told in `proxies`. It is taken whether media is loaded or not. A proxy whose file is gone, or
  cannot be opened or decoded, is let go for the media itself (logged `transport_proxy_failed`,
  with `reason: "decode"` for one that could not be decoded), and made again. When the source changes while media is loaded (proxies turned on or off, a proxy made
  or made again while its media is loaded, or one set or taken away by a transaction), the
  picture is read from the new source **at once while it does not play**, and while it plays as
  soon as it stops or is sought: the frame shown stays, and what is decoded next is decoded from
  the new source (told with `source`).
- **The view.** The picture is drawn in the view if one is attached, turned as the media says;
  a view attached later is drawn the picture shown. Without a view the transport plays all the
  same (the state is told as ever).
- **Logs** (stderr): `transport_loaded` (`decoder`: `cuda`, `d3d11va`, `videotoolbox` or
  `software`, and the devices that failed before it, or `null` and the `grid` for sound alone),
  `transport_played` (each time playing stops: how many frames were shown, passed over or
  decoded too late, how late they were shown against the clock of the transport, how far the
  clock of the sound went from the system's, and the latency of the device and the length of
  its runs), `transport_unloaded`, `transport_error`, `transport_device_failed`,
  `transport_sound_lost`, `transport_failed`, `transport_source`, `transport_proxy_failed`,
  `sound_ready`, `sound_unavailable`, `sound_failed`. Of proxies: `proxy_ffmpeg` (the `ffmpeg`
  found, or `null`), `proxy_queued`, `proxy_started`, `proxy_encoding` (the `pid` of each
  `ffmpeg`), `proxy_made` (its `encoder`, size, `frames` written, `frames_of_media` as the
  media's index counts them or `null`, `numbers_of_media` as its duration has them, and seconds;
  `encoder: null` for the proxy of other media of the same file), `proxy_recipe_failed` (an encoder that failed, before the next
  is tried), `proxy_failed`, `proxy_skipped` (media that could not be read to tell whether it
  needs one, or whose proxy failed before), `proxy_deleted` (a file of the cache that no media
  names, as the engine starts), `proxy_dropped` (a proxy that is not the engine's own, taken
  away as the project is read), `proxy_not_deleted` (a file that was not deleted, not being one
  of the proxies of the project).

| `-32004` `reason` | when |
|---|---|
| `not_loaded` | `transport.play`, `.pause`, `.seek` or `.step` with nothing loaded on that monitor (no media on the source monitor, no timeline on the timeline monitor), and nothing being loaded; `transport.frame_digest` with no picture yet |
| `failed` | the transport of the engine (of the source monitor, or the timeline transport) has stopped (a bug of the engine): it told the state with `media: null` as it stopped, and logged `transport_failed`; from then on every `transport.*` is refused so, but `transport.state`, which still answers with that state |
| `draw` | `transport.frame_digest` (a test hook) could not draw or read back the frame it was asked for |


### The Multicam Viewer

`multicam.viewer` (Reference Manual 20, pp. 896–898) shows, in the view of the source monitor,
the angles of the multicam clip under the playhead of the timeline monitor: the topmost layer of
the frame shown that is cut from a multicam clip (see Clip sources). It is drawn by the thread of
the timeline monitor after each frame that it shows, under its one clock, so the grid plays,
seeks and scrubs with the timeline; the source monitor's transport hands its view nothing while
the grid is there, and shows its own picture again once it is turned off. Each cell shows what
the track of picture of an angle shows at the frame of the multicam clip that the playhead maps
to, in the order of the table, `side` × `side` of them a page, in reading order, with the name of
the angle beneath; the cell of the angle that the clip shows is outlined in red. An angle without
picture has a black cell. Nothing is under the playhead: the grid is black, `clip` null.

The grid reads proxies where there are some, with readers of its own, one for each angle on the
page (so at most 9 at 3×3 and 16 at 4×4), of a pool of decoders of their own (at most 12 open, 4
of them on the graphics card), and of 128 MiB of pictures in all: it never takes a decoder from
the picture of the timeline. The grid is not graded. While playing or scrubbing it waits for no
picture: a cell whose picture is not read in time shows the one it showed before, and is counted
in `late`. Paused, it waits a quarter of a second at most for its pictures, after the frame of
the timeline is shown. Where a grid costs more than 40 % of a frame while playing, or more than
half its cells are late, it steps down, `level` 1 to 3: drawn and read every second frame, then
also at half its size, then every third frame; it steps back up after 48 frames that kept up.

`multicam` of the state: `side`, `page` (the last where fewer are asked) and `pages`, `large`;
`clip` (the clip under the playhead), `timeline` (its multicam clip) and `frame` (the frame of
the multicam clip shown), each null where there is none; `angles`, the names of all its angles;
`cells`, the angle of each cell of the page, by its place in the table; `active`, the angle whose
picture the clip shows, and `audio`, the angle whose sound the clip of sound linked to it plays,
or null; `width` and `height`, the size of the picture of the grid, of which `view.pointer` tells
`x` and `y` on the source monitor (a cell is `width / side` wide); `level`; `late`.

A click on a cell is the desktop's: it sends `switch_angle` of the clip under the playhead (and
those linked) to that angle, or, while playing, `cut_angle` at the frame shown (see the edits of
multicam clips), the angle of picture, of sound or both as its three-state switch says.

## Operations

An operation is an object that names itself in `op` (unknown fields are refused, a missing
`index` means "at the end"); the project and its parts are as in `project.json`
(`crates/model/src/project.rs`):

| op | fields |
|---|---|
| `add_media` | `media`, `index?` |
| `remove_media` | `id` |
| `add_timeline` | `timeline` (with its tracks and clips), `index?` |
| `remove_timeline` | `id` |
| `add_track` | `timeline`, `track` (with its clips), `index?` |
| `remove_track` | `timeline`, `id` |
| `insert_clip` | `timeline`, `track`, `clip` |
| `remove_clip` | `timeline`, `id` |
| `move_clip` | `timeline`, `id`, `track`, `start` |
| `trim_clip` | `timeline`, `id`, `source_in?` (leave source in unchanged if absent), `start`, `length` |
| `shift_clips` | `timeline`, `track`, `clips: [id, ...]`, `by` |
| `shift_cues` | `timeline`, `track`, `cues: [id, ...]`, `by` |
| `set_proxy` | `media`, `proxy` (a proxy, or `null` or left out to take it away; its inverse sets the one before). A proxy must be a file of the engine's own (see Security), else it is refused as `not_a_proxy_path`; so must one on media that `add_media` adds |
| `set_media_streams` | `id`, `layout` and `streams` of its `facts.audio` (each `null` or left out for not read; its inverse sets those before). Media without sound is `no_stream` (`kind: "audio"`). Nothing else is checked, as nothing is where a project is read: a channel of a clip that names a stream that the media has not plays silence. The engine sets them of media of an older project (see Streams read later); one that sets them to what they are changes nothing (alone in a transaction, `empty`) |
| `set_timeline` | `id`, `name?`, `rate?`, `width?`, `height?`, `sample_rate?`, `start_timecode?` (`{"frame", "drop_frame"}`: the timecode of its first frame, see The timecode that a timeline starts at), `multicam?` (the table of a multicam clip, see Clip sources) |
| `set_track` | `timeline`, `id`, `name?`, `color?` (`#rrggbbaa`, null restores the unspecified default), `enabled?`, `locked?`, `language?`, `mute?`, `solo?`, `solo_safe?` (the last three of a track of sound only; on another `wrong_track` with `what` of the setting) |
| `move_track` | `timeline`, `id`, `index`: zero-based index in the final complete track list, including video, audio and subtitle tracks; preserves the existing object and every ID/reference. Out-of-range or unchanged indexes are refused as `out_of_range` (`what: "track index"`). Like other basic track operations it can be undone while locked. |
| `set_clip` | `timeline`, `id`, `enabled?`, `speed?`, `reverse?`, `link?`, `transform?`, `crop?` (whole), `composite?`, `retime_process?` (`nearest`, `frame_blend` or `optical_flow`), `gain_db?`, `pan?`, `fade_in?`, `fade_out?`, `audio_fade_in?`, `audio_fade_out?` (an `AudioFade` or `null` for a straight fade over the frames), `eq?`, `effects?`, `pitch_correction?`, `pitch?`, `channels?` (see Operations of sound), `source?`, `name?` (a name of its own, or `null` to take it away; see The name of a clip) |
| `set_clip_keys` | `timeline`, `id`, `path`, `param` (a number, or `{"keys": [...]}`): one setting of a clip that takes keys, by its path in the clip: `transform.x`, `transform.y`, `transform.scale`, `transform.rotation`, `transform.opacity`, and `crop.left`, `crop.right`, `crop.top`, `crop.bottom`, `crop.softness`, and, of a clip whose source is a title, `title.size`, `title.x`, `title.y` of its style, and `title.stroke.width`, `title.shadow.x`, `title.shadow.y`, `title.shadow.blur`, `title.background.padding`, `title.background.radius` of a title whose style has that part (all listed with their bounds under `clip` in `crates/model/tests/data/catalog.json`, whose `default` for the parts of a style is what a client gives a new one: a stroke of 4, a shadow of 4, 4 and 4, a box of 16 with corners of 8; those of `title.x` and `title.y`, as those of `transform.x` and `transform.y`, are what a control offers, and the model takes any finite number). Any other path is `missing` with `what` `setting`, and so is a path under `title` on a clip that is not a title, or of a part that its style does not have. Its inverse is the `set_clip_keys` of the setting as it was. |
| `splice_clip_keys` | `timeline`, `id`, `path`, `at`, `remove`, `keys`: puts `keys` in the place of the `remove` keys of the setting from key `at` on, as `splice_keys` does for a node. `at + remove` beyond the keys is `out_of_list`; a setting keeps one key at least (`out_of_range`, `keys`); a number becomes the keys that are put, and its `done` is then the `set_clip_keys` of those keys, its inverse the `set_clip_keys` of the number. What either makes is checked as the clip is (`out_of_range`, `transform` or `crop`, and `size`, `position`, `stroke`, `shadow` or `background` for the style of a title). |
| `set_retime` | `timeline`, `id`, `retime` (the speed points `{points: [...]}`, or `null`, which must be written, for the speed of the source, forward), `length?` (the new length of the clip in frames, for a change that makes it longer or shorter): sets how the clip plays its source, whole, so a drag may send it again and again. Speed points of one speed are written as the `speed` and `reverse` of the clip. `start` and `source.in` stay: `trim_clip` moves them. Refused for a title, a colour or a still (`out_of_range`, `retime_source`), for speed points that are not those of a clip of that length (`out_of_range`: `retime`, `speed`, `retime_unit`), where the clip would show what is not in its media (`out_of_source`), and where it would cover frames of another clip of its track (`overlap`): nothing is moved out of its way. A clip with speed points refuses the `speed` and `reverse` of `set_clip` (`out_of_range`, `retimed`). Inverse: `set_retime` of how the clip played before, and of its length. |
| `set_stabilize` | `timeline`, `clip`, `value` (the clip's stabilizer whole, `{method, camera_lock, zoom, cropping_ratio, smooth, strength, analysis?}`, or `null`, which must be written, to take it away): sets the stabilizer of a clip of a track of picture, its analysis with it, as the page sets a control or as `track.stabilize` writes what it measured. Refused for a clip of sound (`wrong_track`, `what` `stabilize`) and for controls or an analysis out of their ranges (`out_of_range`, with `what` `stabilize.cropping_ratio`, `stabilize.smooth`, `stabilize.strength` or `stabilize.analysis`; see The stabilizer). One that sets what is there already changes nothing, and makes no step. Inverse: `set_stabilize` of what the clip had. |
| `set_stabilize_settings` | `timeline`, `clip`, `settings` (some of the controls of the stabilizer, each left out where it does not change: `{"method"?: "perspective" \| "similarity" \| "translation", "camera_lock"?: bool, "zoom"?: bool, "cropping_ratio"?: number, "smooth"?: number, "strength"?: number}`): sets the controls given of the stabilizer of a clip of a track of picture and keeps the others and its analysis as they are, so that a change of a control in the Inspector does not send the whole analysis again. A change of `method` keeps the analysis too, which is then one of another Method (see The stabilizer). A clip without a stabilizer is given the one that a clip has at first with the controls given, and no analysis. Refused for a clip of sound (`wrong_track`, `what` `stabilize`) and for controls out of their ranges (`out_of_range`, with `what` `stabilize.cropping_ratio`, `stabilize.smooth` or `stabilize.strength`); a field that is not a control is refused as the reader refuses an unknown field. Controls set to what they are, and `settings` `{}` on a clip that has a stabilizer, change nothing and make no step. Inverse: `set_stabilize_settings` of the old values of exactly the controls given, or, where the clip had no stabilizer, `set_stabilize` of `null`. |
| `add_bin` | `bin`, `index?` |
| `remove_bin` | `id` |
| `set_bin` | `id`, `name?`, `parent?` |
| `set_media` | `id`, `name?`, `bin?`, `mark_in?`, `mark_out?`, `still?`, `width?`, `height?`, `rotation?`, `mirror?` |
| `add_transition` | `timeline`, `track`, `transition` |
| `remove_transition` | `timeline`, `id` |
| `set_transition` | `timeline`, `id`, `kind?`, `length?`, `align?`, `fade_in_level_db?`, `fade_out_level_db?` |
| `add_cue` | `timeline`, `track`, `cue` |
| `remove_cue` | `timeline`, `id` |
| `set_cue` | `timeline`, `id`, `start?`, `length?`, `text?` |

A timeline shows at most one subtitle track. `set_track` with `enabled: true` on a subtitle
track while another subtitle track of its timeline is enabled is refused as `subtitle_shown`
(naming the shown one), and so are `add_track` of an enabled subtitle track then, and
`add_timeline` with two enabled subtitle tracks. The basic operations change no other track; to
show another track, a client disables the shown one first in the same transaction:
`[{"op":"set_track","timeline":"t1","id":"S1","enabled":false},
{"op":"set_track","timeline":"t1","id":"S2","enabled":true}]`. Its undo takes them back in the
reverse order. Disabling every subtitle track is allowed.

Optional settings are unchanged when omitted. Nullable settings (`parent`, `bin`, marks and
`link`) use explicit `null` to clear them. A `set_clip.source` may change title text/style or
color, but not its source kind or media; use the `replace` edit for media replacement.
`set_media.still` refreshes an existing import's image classification from `media.inspect`.
It requires picture without audio for `true`; changing it revalidates existing clips and
transitions before committing. Its inverse restores the old classification. This lets old
media-pool images gain unlimited still duration without new ids, together with migration.
`set_media.width`, `height`, `rotation` and `mirror` set the facts of the picture as its file is
read again (`media.refresh`): the size as it is stored (each at least 1), the clockwise turn (0,
90, 180 or 270) and the mirror before it. The clips of the media are laid out by them as those of
media imported so would be, and nothing keeps the size of before. The inverse sets back the old
value of each that was given.
The settings of `set_media` are checked in a fixed order: `bin`, the marks, then the picture
(`no_stream` without picture; `out_of_range` `still` with sound, `width`, `height`, `rotation`;
then the clips of the media and the photos of it, whose frames must still fit).
A `set_media` that sets every given setting to the value it has already changes nothing: alone
in a transaction it is refused as `empty` and makes no step.

`shift_clips` moves each distinct selected clip by `by` frames on one track, preserving its
source, length and settings, and every transition whose two ends move together. A transition
with only one end selected must be removed first. The operation refuses, atomically, a
clip moved before frame 0 (`out_of_timeline` `start`), past the largest integer (`too_large`),
missing ids, or overlap. It does not look at the kind of the track: on a subtitle track its
clips are `missing`. Its inverse moves the same ids by `-by`. `shift_cues` does
the same for subtitles of one subtitle track, refusing `cue_overlap`, `out_of_range` `start`
(before frame 0) or `wrong_track` for a track of picture or sound; the edits move every later
subtitle of a track with one `shift_cues`, however many there are. Both refuse an empty list
(`out_of_range` `clips` / `cues`) and `by: 0` (`out_of_range` `by`), which would make a step that
changes nothing.

Basic operations can change locked tracks, as undo/redo must. Interactive clients should send
edits for clip manipulation; those implement locks, links, clamping and ripple rules.

A thing added with an empty `id` is given one by the engine (`m`/`t`/`c`/`b`/`x`/`q`/`g`, and `n` for a node, `k` for a group, `p` for a photo and `l` for an album, + a number from
`next_id`, never reused; tracks `V<n>`/`A<n>`/`S<n>` within their timeline). An id that starts with `$` is never
kept (see names below). The rules are in `crates/model/src/ops.rs`.

**`done`** lists the operations as they were applied, each with every id the engine gave and the
place each thing was put at (the `index` of an added thing is filled in): applied in order to a
copy of the project at revision `n - 1` whose `next_id` was first set to the `next_id` sent with
them, they give the project at revision `n`. Without that `next_id`, a copy would refuse the
engine's new ids as `reserved`.

### Operations of sound

The operations on the sound of schema 4 (`crates/model/src/ops/sound.rs`), each taken back by
its inverse:

| op | fields |
|---|---|
| `set_track_audio` | `timeline`, `track` (a track of sound), `patch` |
| `add_bus` | `timeline`, `bus`, `index?` |
| `remove_bus` | `timeline`, `id` |
| `set_bus` | `timeline`, `id`, `patch` |
| `add_vca` | `timeline`, `vca`, `index?` |
| `remove_vca` | `timeline`, `id` |
| `set_vca` | `timeline`, `id`, `patch` |
| `add_track_group` | `timeline`, `group`, `index?` |
| `remove_track_group` | `timeline`, `id` |
| `set_track_group` | `timeline`, `id`, `patch` |
| `add_insert` | `timeline`, `of`, `insert`, `index?` |
| `set_insert` | `timeline`, `of`, `slot`, `insert` (an insert, or `null`, which must be written, to take the one at `slot` away) |
| `move_insert` | `timeline`, `of`, `from`, `to` |
| `set_timeline_audio` | `timeline`, `patch` |
| `set_lane` | `timeline`, `of`, `path`, `lane` (a lane, or `null`, which must be written, to take it away) |
| `splice_lane` | `timeline`, `of`, `path`, `at`, `remove`, `points` |

**Patches.** `set_track_audio`, `set_bus`, `set_vca`, `set_track_group` and
`set_timeline_audio` set their thing by a patch, as `set_color_settings` does: each object in it
is merged into the object of that name, and any other value (a number, a list, `null`) takes the
place of the one there, whole; so `{"strip": {"fader_db": -6, "pan": {"x": 0.25}}}` changes two
settings of a strip and `{"strip": {"sends": [...]}}` replaces all its sends. A patch of a track
names `format`, `channels`, `order`, `mute`, `solo`, `solo_safe`, `adc`, `automation_arm` and
`strip` (not `lanes`, which the operations of automation set); a `format` given without
`channels` sets the channels of the format (and keeps those of the track for `adaptive`), so
`{"format": "mono"}` is done as `{"format": "mono", "channels": 1}`. A patch of a bus or a VCA
names any of its fields but `id` and `lanes`; of a group any but `id`; of a timeline any field of
its `audio`. The inverse is the patch of what was there at the places that the patch names; the
operation as it was done (`done`) is the patch of what is there now at the places of its inverse,
as the engine writes it (`-6` as `-6.0`, a Ducker set where there was none whole, with its
defaults). A patch that is not an object, names a field that is not known or may not be set so,
or holds a value of the wrong kind is refused as `audio_settings` (`why`, serde's message).
Whatever a patch makes is checked as a project that is read is: a setting out of its range is
`out_of_range`, and the routing is checked again (`bus_cycle`, `bus_depth`, `unknown_bus`,
`unknown_vca`, `vca_cycle`, ...). `set_track_audio` of a track that is not of sound is
`wrong_track` (`what: "strip"`).

**Ids.** A bus added with an empty id is given `B` and one above the highest number of the ids of
that shape among the buses of its timeline (`B2` beside `B1`), a VCA `VCA` and such a number, a
group `TG` and one; they do not use `next_id`, so one taken away and added again without an id may
get the id it had; a bus also passes over the ids of the tracks of its timeline (`B3` beside a
track named `B2`). One given an id keeps it, unless another of its kind holds it (`taken`), a
track of its timeline holds it (a bus: `taken`, `what: "track"`) or it starts with `$`. Buses,
VCAs and groups have no names of a transaction; a track may be named by one where a group names
it as a member (`add_track_group`, and `members` of a patch of `set_track_group`) and where it
drives a sidechain or a Ducker (`{"track": "$name"}` anywhere in a patch of `set_track_audio`
or `set_bus`, in the strip of `add_bus`, and in the insert of `add_insert` and `set_insert`).

**Taking away.** `remove_bus` of a bus that a strip outputs or sends to, or whose sound drives a
sidechain or a Ducker, is refused as `in_use` (`what: "bus"`, `by` the track or bus); of the bus
that is monitored, `in_use` with `by` the timeline. `remove_vca` of a VCA that a strip or another
VCA is a member of is `in_use` (`what: "vca"`). A group is taken away whatever it holds; its
tracks stay. A bus, VCA or group that is not there is `unknown_bus`, `unknown_vca`,
`unknown_group`.

**Inserts.** `of` names a chain of inserts: `{"track": id}` (the strip of a track of sound),
`{"bus": id}` (the strip of a bus) or `{"clip": id}` (the effects of a clip, in order). `add_insert`
puts one at `index` (at the end where it is left out), and an insert of a strip with an empty id is
given the next `fx<n>` of its strip, above every id that the strip had before the operation, so
that an insert given no id is always new and never takes the id, and so the lanes, of one that it
replaces (the same for the inserts of a patch of `set_track_audio` or `set_bus`); one of a clip
keeps the id it is given, which may be none.
`set_insert` puts one in place of the one at `slot`, or with `insert: null` takes that one away,
those after it moving up; its inverse puts back what was replaced, or adds back what was taken
away (`add_insert` at `slot`). `move_insert` moves the one at `from` to `to`, those between moving
over; an insert keeps its id as it moves within its chain, and so do its lanes, while an insert
copied or moved to another strip is a new insert there, which takes the next id of that strip:
`copy_effects` gives it an empty id, and a client that moves an insert to another strip takes it
away from the one and adds it to the other with an empty id. A `slot`, `from` or `to` that is not
a place of the chain is `out_of_list`; a strip of more than 6 inserts is `too_many_inserts`; an
effect of a clip with a sidechain on is `out_of_range` (`sidechain`); an insert taken away or
replaced while a lane names its id leaves the lane naming what is not there, refused as
`out_of_range` (`lane`), and so is an insert that keeps its id with an effect of another kind
while a lane names it; so the lane is taken away first: the edits `set_insert`, `move_insert`,
`copy_effects`, `set_track_audio` and `set_bus` (below) do that in the same transaction.

A strip sends to a bus at most once: two sends to one bus are `out_of_range` (`sends`).

**Lanes** (`crates/model/src/ops/automation.rs`). `of` names what a lane is of: `{"track": id}`
(a track of sound), `{"bus": id}` or `{"vca": id}`; `path` names its setting (see Lane above).
`set_lane` puts `lane` in place of the lane of `path`, or adds it where there is none, or with
`lane: null` takes it away; its inverse puts back what was there (`null` where nothing was).
`splice_lane` puts `points` in place of the `remove` points of the lane from its point `at` (from
0) on, as JavaScript's `splice` does; its inverse is the `splice_lane` that puts back the points it
took away in place of those it put, so a change to a few points of a long lane is a short step of
undo. A lane must keep at least one point (`set_lane` with `null` takes one away), and what either
makes is checked as a lane that is read is (`out_of_range: lane`). A lane that is not there is
`missing` (`what: "lane"`, `id` its path) for `splice_lane` and for `set_lane` with `null`; an `at`
and `remove` that reach past the points is `out_of_list` (`at` their sum); a track that is not of
sound is `wrong_track` (`what: "lanes"`); a bus or VCA that is not there `unknown_bus`,
`unknown_vca`. A track may be named by a name of a transaction (`{"track": "$a"}`).

**Clips and crossfades.** `set_clip` also sets `eq` (whole, 4 bands), `effects` (whole),
`pitch_correction`, `pitch` and `channels` (`null` for the media's channels mixed as libav mixes
them; a list of as many as its track has, else `channel_count`). `set_transition` also sets
`fade_in_level_db` and `fade_out_level_db` (−3, 0 or 3) of a crossfade; of another transition,
anything but 0 is `out_of_range` (`level`).

## Edits

An edit uses `edit` instead of `op`; sending both or an unknown field is refused. Every command
below also requires `timeline`. `?` marks optional fields. Where present, `linked` defaults to
true and includes unlocked members of the selected clips' link groups. Naming a locked track
or clip directly is refused; implicitly linked members on locked tracks are left untouched.

A placement `source` is `{kind:"media", media, from?, to?, length?}` (from/to are media ticks,
`to` not included, as `mark_out`),
`{kind:"color", color, length}`, `{kind:"title", text, style, length}`, or
`{kind:"nested", timeline, angle?, audio_angle?, from?, to?, length?}`: a multicam clip, whose
picture is cut from the track of picture of angle `angle` (its place in the table, from 0; left
out, the first angle with picture) and whose sound is cut from the track of sound of
`audio_angle`, else of `angle` (an angle without one puts none); from/to are ticks of one
scale from its first frame, left out its first frame and its end in ticks of the numerator of
its rate. A timeline that is not a multicam clip is `one_level`, an angle that is not there
`out_of_range` `angle`. Media defaults to its
marks or full duration; `length` overrides the span's timeline duration. `video_track` and
`audio_track` omitted select the first track of that kind, explicit `null` suppresses it, and an
id targets that track. Both picture and sound placed together get a new link group.

| edit | fields besides timeline | behavior |
|---|---|---|
| `insert` | `source`, `at`, `video_track?`, `audio_track?` | Cut every unlocked track at the insertion point and ripple later content by the source length. |
| `overwrite` | same | Replace the covered range on target tracks, without rippling other tracks. |
| `replace` | same | Replace the source of the clips at `at`, keeping their positions, lengths and settings; explicit source `from` aligns to `at`. Each clip's grade goes to the new source with its keys aligned by source timecode (see Grades, keys copied to another clip). |
| `place_on_top` | `source`, `at` | Use an unlocked track above occupied tracks, creating one when needed. |
| `source_overwrite` | `source`, `at`, `video_track?`, `audio_track?` | Source Overwrite (Reference Manual 20, pp. 563–564): put media over the clip under the playhead at `at` (as `timeline.sync_bin` finds it) where its source timecode is that of the clip. Media with an In point (`from`, or its mark in) goes from it to its Out point, or for `length` frames, starting at the frame of the timeline whose timecode its In point has; media with none begins at its frame of the timecode at `at`, and goes at `at`; marked neither In nor Out and given no `length`, it lasts five seconds, as a clip chosen in the Sync Bin does (p. 573), or to its end where that is sooner. Picture goes on the first unlocked track of picture above the clip's track that has nothing in those frames, or a new one; sound on the first such track of sound (each configured track of sound on one of its format, above the highest that has something there). A named track is overwritten instead; `null` suppresses it. Refused with `no_timecode` (the source or the clip has none; `of` names it, `null` for a source that is not media), `no_match` (no In point, and no frame of the source has the timecode at `at`), `no_overlap` (the source in sync is beside the clip, not over it), or `nothing_at` (no clip of picture at `at`). One undo step, as every edit. |
| `append` | `source`, `video_track?`, `audio_track?` | Place after the latest clip end on the target tracks. |
| `smart_insert` | `source`, `at`, `video_track?`, `audio_track?` | Insert at the nearest unlocked audio/video cut; ties choose the earlier cut. |
| `ripple_overwrite` | same | Replace the clip range at `at` and ripple by the difference in lengths. |
| `lift` | `clips`, `linked?`, `grouped?` | Remove selected clips and leave their gaps. |
| `ripple_delete` | `clips`, `linked?`, `grouped?` | Remove selected clips and close their occupied ranges on unlocked tracks. |
| `ripple_delete_range` | `from`, `to`, `tracks?`, `grouped?` | Cut out `[from,to)` and close it, on all unlocked tracks or the given tracks. |
| `close_gap` | `track`, `at`, `straddling?:"refuse"\|"stay"` | Close the gap at `at` and ripple unlocked tracks. With `straddling:"stay"`, clips of other tracks across the gap stay where they are instead of refusing (see below). |
| `blade` | `at`, `tracks?`, `linked?`, `grouped?` | Split crossing clips; original ids stay with first halves, second halves get new ids and link groups. |
| `switch_angle` | `clips`, `angle`, `which?`, `linked?` | Give clips of a multicam clip (and, with `linked`, the clips linked to them) angle `angle`, its place in the table from 0: each clip that `which` takes (`both`, the default, `video` or `audio`) is given the track of that angle of its kind, from the same place (`set_clip` of its `source`); one whose angle has no track of its kind stays. A clip not of a multicam clip is `source`, an angle not there `out_of_range` `angle`, and nothing changed `empty_range`. |
| `cut_angle` | `clips`, `at`, `angle`, `which?`, `linked?` | A click on an angle of the Multicam Viewer: cut the clips (and those linked) at `at` as `blade` does, unless they start there, and switch the parts from `at` on as `switch_angle` does. A clip that `at` is not in is `nothing_at`. |
| `flatten_multicam` | `clips`, `linked?` | Put in place of each clip of a multicam clip (and of those linked) the clips of media that its angle shows where it lies, each as long as it shows it, with the settings and the link of the clip but not its markers; what shows nothing is left empty. A clip with a speed other than 1, reversed or with speed points, or of a multicam clip of another rate, is `out_of_range` `flatten`. |
| `move` | `clips`, `delta`, `to_track?`, `overwrite?`, `linked?`, `grouped?` | Move clips; default refuses occupied destinations, `overwrite:true` clears them. With `to_track`, every clip that moves, the linked ones too, goes as many tracks up or down among the tracks of its own kind as `to_track` is from the track of the first clip (see below). |
| `insert_move` | `clips`, `at`, `linked?`, `grouped?` | Lift and close original ranges, then insert at the original timeline coordinate. Noncontiguous selections pack their occupied interval union, not the gaps between it. Subtitles on unlocked tracks within a moved range go with it, keeping their ids and their place on the clips; one across an end of a range is cut there, and only its part inside goes along. |
| `cut_clips` | `clips`, `from?`, `to?`, `linked?`, `grouped?` | Lift whole selected clips or their intersection with `[from,to)`, without rippling; both bounds or neither. Group peers lose only the selected spans. One transaction and undo step. |
| `paste_clips` | `clipboard`, `at`, `tracks?` | Place the independent snapshots at the captured playhead offset, overwrite their destination spans, and copy automation with the current Follows Edit setting. `tracks` maps source track ids to destination ids; unmapped entries keep their ids. |
| `place_copies` | `copies: [{clip, track, start}]`, `grouped?` | Put a copy of each clip on `track` from frame `start` (a track of its kind, not locked: `wrong_kind`, `locked`), as an Alt-drag duplicate (p. 811) or a paste does: what is there is cleared as an overwrite clears it, after every copy is made of its clip as it was; each copy has all the settings of its clip but its id and transitions, copies of two or more clips of one link group are linked in a new group, and with Automation Follows Edit each takes a copy of the lanes over its clip (see below). |
| `trim` | `clip`, `edge:in\|out`, `delta`, `ripple?`, `linked?` | Move one edge; ripple defaults false. |
| `roll` | `left`, `right`, `delta`, `linked?` | Move a shared cut, keeping outer endpoints. |
| `slip` | `clip`, `delta`, `linked?` | Change source in/out while keeping timeline position and length. |
| `slide` | `clip`, `delta`, `linked?` | Move the clip while adjusting neighbors, keeping its source and length. A final clip may slide and change total duration. |
| `add_transition` | `left`, `right`, `length`, `kind?`, `align?`, `linked?` | Default dissolve on video or crossfade on audio, centered; with `linked`, a transition of picture brings the crossfade of its linked sound (see Edits of sound). |
| `remove_transition` | `id` | Remove the transition. |
| `set_transition` | `id`, `kind?`, `length?`, `align?`, `fade_in_level_db?`, `fade_out_level_db?` | Change given transition settings; the levels of a crossfade as the operation sets them. |
| `set_speed` | `clip`, `speed`, `reverse?`, `ripple?`, `linked?` | Preserve source span; optional ripple uses the linked group's change in maximum end, including J/L cuts. |
| `add_speed_point` | `clip`, `at`, `linked?` | Add Speed Point of the Retime Controls: a speed point at frame `at` of the clip. The segment there becomes two of its speed, and no picture moves; no operation is done where a speed point is there already (see below). |
| `set_segment_speed` | `clip`, `at`, `speed`, `ripple?`, `linked?` | Change Speed of one segment: the segment that frame `at` is in plays at `speed` (`{num, den}`, from 1/100 to 100, taken as it is given) the way that it went and shows what it showed, so it and the clip last more frames or fewer (rounded down, one at least). `ripple` as for `set_speed`, false by default (see below). |
| `freeze_frame` | `clip`, `at`, `hold`, `ripple?`, `linked?` | Freeze Frame of the Retime Controls: the picture of frame `at` is held for `hold` frames more (one at least), between two speed points, and the clip lasts `hold` frames more and shows all that it showed. `ripple` as for `set_speed`, false by default (see below). |
| `reverse_segment` | `clip`, `at`, `linked?` | Reverse Segment: the segment that frame `at` is in plays the other way at its speed; the clip keeps its length (see below). |
| `clear_speed_point` | `clip`, `at`, `linked?` | Clear Speed Point: the speed point at the left of the segment that frame `at` is in is cleared, and that segment and the one before it become one of one speed; the clip keeps its length (see below). |
| `reset_speed` | `clip`, `ripple?`, `linked?` | Reset to 100%: the clip plays at the speed of its source, forward, with no speed points, and lasts as many frames as show once what it showed. `ripple` as for `set_speed`, false by default (see below). |
| `set_speed_points` | `clip`, `retime`, `keep?: start\|end`, `linked?` | The speed points of the clip set whole (`retime` as `set_retime` takes it), the clip lasting as long as it did: a drag of a speed point, or of a control point of the Retime Frame curve, sends it at each move. The end `keep` of the path, where it begins by default, stays at the tick of the media that it is at (see below). |
| `add_cue` | `track`, `start`, `length`, `text` | Add one subtitle. |
| `set_cue` | `id`, `start?`, `length?`, `text?` | Change given subtitle settings. |
| `remove_cue` | `id` | Remove one subtitle. |
| `cues_from` | `track`, `items:[{start,length,text},...]` | Replace all subtitles on that track. |
| `add_track` | `kind`, `index?`, `name?`, `language?` | Add an empty track; index is among tracks of its kind; name is its display label. A subtitle track is added disabled (hidden) while another subtitle track of the timeline is enabled, and enabled otherwise. |
| `remove_track` | `track` | Remove the track and its contents, all restored by undo; a track of sound leaves the groups of tracks that it is in, in the same transaction (a sidechain or a Ducker that it drives still refuses it as `in_use`). |

The edits of sound are below (Edits of sound).

Ripples preserve later content's relative timing on unlocked tracks. An unselected clip inside
a range to be closed causes `ripple_blocked`; it is not silently deleted. Subtitles inside a
closed range are trimmed or removed, and later subtitles follow the picture. A ripple that
moves later content later (an insertion, a ripple overwrite with a longer source, a ripple trim
or a change of speed that lengthens) splits a subtitle across its point into two cues with the
same text, with the new frames between them; the first keeps the id. Locked subtitle tracks
remain unchanged. A ripple trim, a `set_speed` ripple or a ripple of an edit of the Retime
Controls of a split edit (J/L cut) is refused as
`ripple_blocked` when a clip starts between the end of one of the group's clips and the end of
the whole group on that clip's track: it would stay while what follows moves, parting the
picture of the next group from its sound.

The edits of the Retime Controls (DaVinci Resolve Reference Manual 20, pp. 1070–1082) change
the speed points of a clip (`retime`, see the project): `add_speed_point`,
`set_segment_speed`, `freeze_frame`, `reverse_segment`, `clear_speed_point`, `reset_speed` and
`set_speed_points`.
A clip of one speed takes them too: its one segment is the whole clip, and it has `retime`
from then on, unless the edit leaves it one speed, which is written as `speed` and `reverse`.
`at` is a frame of the clip that is named, counted from its first, from 0 to `length - 1`
(`out_of_range`, `frame`). With `linked`, the clips linked to it take the change at the same
frame of the timeline, each on its own speed points and counted from its own start, so
picture and sound that lie together stay as long as each other; a linked clip that the frame
is not in (a split edit) is left as it is, though a ripple still counts its end as one of
the group's. A title, a colour and a still are refused (`out_of_range`, `retime_source`).
Each edit is worked out into `set_retime`, into `trim_clip` where the lowest place of the
path, and so `source.in`, is then another, and into the operations of a ripple; the
transitions at the clip are kept where they still fit, shortened and reported in `clamped`
where they do not. An edit that changes nothing (a speed point put where one is, a clip at its
own speed reset, a freeze reversed) does no operation, as `set_speed` to the speed that a clip
has does none: alone in a transaction it is refused as `empty`.

- The frames of the clip before the segment that is changed show the pictures that they
  showed, to the tick, or the tick before it where the lowest place of the path moves by no
  whole number of ticks. `reverse_segment` of the first segment shows what that segment
  showed, the last first, as `set_speed` with `reverse` does for a clip of one speed, and what
  follows goes on from where it then stops. Any other segment that is turned backward goes
  back from where the one before it stopped, so the clip may come to show media from before
  the place where it began, and is refused with `out_of_source` where its media has none. A
  freeze that is reversed stays as it is. `reset_speed` keeps `source.in`, and shows from
  there, forward and once, what the clip showed from the lowest place of its path to the
  highest.
- `set_segment_speed` keeps the direction of the segment: `speed` has no sign, and a segment
  is turned round by `reverse_segment`. A freeze that is given a speed plays forward over the
  frames that it had. A `speed` that is not from 1/100 to 100 is refused (`out_of_range`,
  `speed`), and so is a `hold` of less than one frame (`hold`).
- `clear_speed_point` clears the speed point at the left of the segment, as the Clear Speed
  Point of the pop-up menu of that segment does (p. 1076). The manual does not say at what
  speed the two segments then play. Here they become one segment of one speed, in a straight
  line from the place where the first began to the place where the second stopped, as the
  Retime Frame curve goes where one of its control points, which are the speed points
  (p. 1078), is deleted (p. 1081): the clip keeps its length, and what is before the two
  segments and after them shows what it showed. The speed is counted exactly, and is no round
  number as a rule; as far up as down is a freeze. The first segment has no speed point to
  clear, its own being at frame 0 (`out_of_range`, `speed_point`), and a speed that plays
  and is not from 1/100 to 100 either way is refused (`speed`; `retime_unit` where it is no
  fraction of 32 bits).
- `set_segment_speed`, `freeze_frame` and `reset_speed` make the clip longer or shorter. With
  `ripple` (the Trim mode of the manual, p. 1075), what follows moves by the change of the
  latest end of the linked clips, as for `set_speed`, and is refused as it is
  (`ripple_blocked`). Without it (the Selection mode), nothing else moves: a clip that gets
  shorter leaves the frames after it empty, and one that would cover the next clip of its
  track is cut at its end where that clip starts, the edit being reported in `clamped`. That
  is what `set_speed` does; the Selection mode of the manual overwrites the next clip
  instead.
- `set_speed_points` sets the speed points whole and names no frame: `retime` is checked as
  `set_retime` checks it, for a clip of the length that the clip has, and speed points of one
  speed are written as `speed` and `reverse`. `keep` says which end of the path stays where it
  is in the media: `start` (the default), the place where the first frame of the clip begins,
  or `end`, the place where its last frame ends. The clip then begins in its media
  (`source.in`) as many ticks later as the tick of that end, counted from where the clip
  begins and rounded down, is lower along the new speed points than along the old; so the end
  stays at its tick exactly, and, with `start`, the frames of a first segment that goes
  forward at the speed that it had show the ticks that they showed (where a frame of it lasts
  no whole number of ticks, that tick or the one beside it). The moves of a drag, each made
  on what the one before left, add up to one move from where the drag began, and the speed
  points that the clip had put `source.in` back to the tick. With `linked`, the clips linked
  to it that have its `start`, its `length` and the speed points that it had take the same
  `retime`, each keeping that end of its own path; any other linked clip is left as it is.
  Unlike the other edits, it is the same whatever went before it: sent again it does one
  `set_retime` of the clip that it names, which changes nothing, so a transaction of a
  gesture that repeats it is not refused as `empty`.
- The sound of a clip with speed points follows them (see `retime` above). So a linked clip of
  sound that takes one of these edits sounds along the same path as its picture is shown: it
  slows and quickens with it, plays backward where a segment does, and is silent through a
  freeze.

`close_gap` takes `"straddling"`: `"refuse"` (the default, omitted when written) refuses with
`ripple_blocked` where a clip of another unlocked track covers a frame of the gap, as every
ripple does. `"stay"` (Track 1 of the Cut page; DaVinci Resolve Reference Manual 20, pp.
584–588) leaves such clips where they are: what starts at the end of the gap or later still
moves back by the gap on every unlocked track, so superimposed clips stay in sync, and subtitles
in the gap are cut out with it as in every ripple. Where a clip after the gap would then run into
a clip that stays on its track, the edit is refused with `ripple_blocked` naming that track and
the clip that stays. Any other value makes the edit unreadable (`-32602`).

`move` with `to_track` moves clips across tracks as Linked Move Across Tracks does in DaVinci
Resolve (Reference Manual 20, p. 769, on by default there): the offset is that of `to_track`
from the track of the first clip, among the tracks of its kind, and every clip that moves goes
by that offset among the tracks of its own kind. A picture moved from V1 to V2 takes its linked
sound from A1 to A2, and a sound moved from A1 to A2 takes its picture from V1 to V2. With
`linked:false` only the clips named move, each still within its own kind. A clip linked to one
named that is on a locked track stays where it is. No track is made: a clip with no track of
its kind that far up or down is refused with `no_track` (`kind`), and one whose track to go to
is locked with `locked` (`track`). `to_track` must be of the kind of the first clip
(`wrong_kind`). Without `to_track`, clips stay on their tracks.

**Groups of tracks that link Editing** (Reference Manual 20, p. 3917). `lift`, `ripple_delete`,
`move`, `insert_move`, `place_copies`, `blade` and `ripple_delete_range` take `grouped` (false where it is left
out, and not written then). An editor's own action (a selection deleted, moved or cut by the
user, or by the agent for the user) passes `grouped: true`; edits that a client puts together to
do something else (clearing where copies go, the blades of Backspace over marks) leave it out.
Given `grouped`, where a track of sound is in an active group of tracks whose `linked` has
`editing`, `lift`, `ripple_delete`, `move` and `insert_move` do on each other track of the group,
not locked, what they do over the frames of each clip that they take (after the clips linked to
the named ones): the clips there are cut at the ends of those frames and what is between them
is taken, as `ripple_delete_range` takes a range, and nothing outside them (a music bed under 2 s
of dialogue lifted loses those 2 s only). A `move` with `to_track` takes no other track along.
`blade` and `ripple_delete_range` given `tracks` also cut the other tracks, not locked, of the
groups of the tracks given. It is one edit, so one step of undo. A locked member is left alone
and refuses nothing. `place_copies` staying on its source track also copies the overlapping
timeline spans on those peers, without cutting the source. Overlapping spans with the same
destination offset are united; separate slices retain their own Automation Follows Edit lanes.
Explicit copies are not duplicated by group expansion; copies across tracks stay explicit.
Trims, rolls, slips, slides, changes of speed and the other placing edits are not taken along:
the manual names jumping to cuts as what follows each track's own boundaries; the rest is our
choice.

**Clip clipboard.** `clips.copy` checks `revision` and returns a self-contained project-local
snapshot without changing history:
`{rate, at, clips: [{track, index, kind, clip, lanes}], transitions: [{left, right, transition}]}`.
Each transition names its two entries by index in `clips`; it is captured only when both
adjacent sides are copied. Paste allocates fresh ids, retains transition kind, alignment and
crossfade levels, and converts its duration to the destination rate. Short range copies use
the existing trim fitting rule: a transition is shortened to fit, or omitted if no frames fit,
with the ordinary clamp warning. A capture of only one side does not copy that transition.
`index` is the source track's zero-based position among tracks of its kind. `clip` includes
all its settings and the source mapping after slicing; `lanes` is the model's captured
Follows Edit data and must be retained unchanged. `from` and `to` are timeline frames,
end exclusive, and must be supplied together (`range` otherwise). `at` is the original
playhead alignment anchor, not necessarily the beginning of the selection. Linked clips and
direct active Editing-group peers are captured at copy time; group bypass is honored.

`paste_clips` does not read the original clips or lanes, so cutting/deleting/changing them
cannot change the clipboard. Media and other project references must still exist. Paste is
not supported between different projects; clients clear their clipboard on engine session
change. At a different timeline rate, offsets, durations and legacy frame fades are rounded
to destination frames, with a minimum clip length of one frame; source-time settings and
sample-time fades retain their times. Tracks must exist, be unlocked and have the matching
kind. Linked captures get a new link group; the original link ids are not reused. Any refusal
rolls back all destination clearing, insertions and automation. Invalid snapshot bounds or
lane data return `out_of_range`; negative destinations return `out_of_timeline`. Clients cut
by copying at a revision and then submitting `cut_clips` at that same revision, replacing
their clipboard only once the cut succeeds. This uses the ordinary transaction/history path.

**Automation Follows Edit** (pp. 3910–3911; while the timeline's `audio.follows_edit` is true,
as it is for a new one; `set_timeline_audio` sets it). The lanes of a track of sound go with
what the edits of clips do to its clips, as `splice_lane` (or `set_lane`, for a lane made)
operations of the same transaction, one for each lane that changed, after those of the clips:

- A clip taken away (`lift`, `ripple_delete`, an `overwrite`, `move` or copy over it, the frames
  that `ripple_delete_range` cuts out of it) leaves its lanes, from its start to its end, going
  straight from the value that came to its start to the value at its end (a switch holds the
  first): the points within it are taken away, and the values before and after it stay as they
  were.
- A clip moved (`move`, `insert_move`, `slide`) takes the lanes over it along, to where it is
  now, the points that were at its new place replaced; the lane jumps at each end of it from the
  value that the track had there to the clip's own. To another track, its lanes go to the lanes of
  the same settings there; where the track has no lane of a setting, one is made, holding the
  value that the setting is set to on that track outside the clip. A lane that the track cannot
  have (an insert or a send that it has not) is not taken, and stays behind as on a lift.
- `place_copies` puts copies of clips (an Alt-drag duplicate, a paste) and gives each a copy of
  the lanes over its clip, as a move to that place would, the clip's own lanes staying as they
  are.
- A ripple moves the points after its place on the tracks that it ripples, of tracks with no
  clips there too, and those after the last clip of a track: one that takes frames away takes
  away the points in them, the two sides meeting at the place with their values (a jump); one
  that puts frames in goes straight across them from the value that came to the place to the
  value that was there. (The reference keeps the automation of gaps where it is on a move; on a
  ripple, time itself is taken out or put in, so we move it.) Where a clip that does not move
  lies across the place, or starts after it (`close_gap` with `straddling: "stay"`, a ripple
  `trim` or `set_speed` of a split edit), the lanes are cut at its end, so that they stay with
  it. A ripple `trim` of a clip's start ripples the lanes of its track from the start: the
  points over the frames trimmed away are taken away and what the clip still plays keeps its
  automation (lengthened, the frames put in go straight across as in an insert).
- `trim` without a ripple, `roll`, `slip`, `blade`, `set_speed`, the edits of the Retime
  Controls, `replace` and the transitions
  change no lane over the clip: what a trim shortens is not taken away (it is there again if the
  clip is lengthened), and what it lengthens over holds the values that were there; a change of
  speed does not stretch the lanes. A ripple trim that shortens takes away the points of the
  frames that it takes out of the timeline. A clip placed from its media brings no automation.
  The lanes of buses and VCAs, which have no clips, stay where they are.

Frame `f` is at tick `⌊f · scale · den / num⌋` of a lane (as the graph places the first sample of
a clip), and the points over a clip move by as many ticks as its start does, so that they stay
on the same samples of the clip. At a rate of frames whose frames are not whole ticks (29.97 fps
at 48 kHz) two clips moved by one number of frames can move by ticks that differ by one: a lane
whose sloped line crosses the start of such a clip is held there by points of its values first
(at the tick before the start and at the start), and the last tick of a clip may take the value
of what follows it. A point that an edit adds and that lies on the straight line between the
points beside it is left out. The values at the ends of what is taken away or moved are within
those that the lane had; a lane made on another track also takes the value that its setting is
set to there.

Trims, rolls, slips and slides clamp to available handles and space, reporting their input
index in `clamped`; zero delta or an impossible movement is refused. Editing through a
transition keeps it where its clips still meet, shortens it to available handles/coverage, or
removes it if none fits. A repair shortened to zero removes the transition and is also reported as clamped. Transitions and same-end
fades are not silently substituted. All changes are still one reversible transaction.

### Edits of sound

| edit | fields besides timeline | behavior |
|---|---|---|
| `set_track_audio` | `track`, `patch`, `follow_groups?` | As the operation; with `follow_groups` (true where left out; `false` is the Ctrl+Shift clutch, p. 3920), the other tracks of every active group of tracks that `track` is in follow what the group links of what changed. |
| `clip_gain_keys` | `clip`, `action: add\|remove\|move\|set_interp`, `at`, `param?: gain_db\|pan`, `to?`, `value?`, `interp?` | A keyframe of the volume (or the pan) of a clip, named by its time `at`, a time of the clip's media (pp. 3838–3840). |
| `clip_gain_range` | `clip`, `from`, `to`, `delta_db` | Raise or lower the volume between two times of the clip's media (p. 3840). |
| `nudge_clip_gain` | `clips`, `delta_db`, `linked?` | Move the volume of clips of sound by `delta_db`, keys and all (±1 / ±3 dB, p. 969; a relative drag, p. 3837). |
| `paste_attributes` | `from`, `to: [clips]`, `items: [volume\|plugins\|equalizer]` | Paste the volume (keys and all), the effects or the equalizer of a clip onto others (p. 3842). |
| `remove_attributes` | `clips`, `items` | Put them back as a new clip has them: 0 dB with no keys, no effects, the equalizer off (p. 3804). |
| `fade_to_playhead` | `clips`, `side: in\|out`, `at` | Fade each clip in from its start to frame `at`, or out from it to its end (p. 3812), in one transaction. |
| `set_bus` | `id`, `patch` | As the operation; a bus soloed while the solo is exclusive takes the solo off the others (below). |
| `copy_effects` | `from`, `to: [chains]` | Put the inserts of one chain (`{"track"}`, `{"bus"}` or `{"clip"}`, as `of` of the operations) in place of all those of others (pp. 3855–3860): only the inserts, not Dynamics nor the equalizer. The lanes of the inserts of a strip that they replace are taken away first. |
| `set_insert` | `of`, `slot`, `insert` (an insert or `null`, which must be written) | As the operation, with the lanes of the insert that goes (`insert.<id>.…`) taken away first; an insert of a strip put in place of another is given a new id, one above every id of the strip and the one it replaces. |
| `move_insert` | `of`, `from`, `to`, `to_of?` | Within `of` (or `to_of` equal to it), as the operation: the insert keeps its id and its lanes. To another chain `to_of`: its lanes taken away, the insert taken from `of` and added to `to_of` at `to` with an empty id, so it is a new insert there. |
| `lane_points` | `of`, `path`, `action: add\|remove\|move`, `points?`, `at?`, `by?`, `delta?`, `grouped?` | Points of a lane (pp. 3898–3900, 3911): add `points` (`[{at, value?}]`), take away or move the points at the times `at`. |
| `lane_range` | `of`, `path`, `from`, `to`, `action: delete\|cut\|paste\|shift_value\|thin`, `points?`, `delta?`, `tolerance?`, `grouped?` | A range of a lane (pp. 3898–3899): taken away, pasted over, raised or lowered, or thinned. |
| `lane_draw` | `of`, `path`, `from`, `to`, `points`, `tolerance?`, `grouped?` | The Pencil (pp. 3900, 3911): the points drawn, thinned, in place of the range. |
| `lane_fill` | `lanes: [{of, path, value}]`, `from`, `to`, `glide?` | Fill Range or Glide Range (pp. 3908, 3913; T16b), as `automation.fill` writes it. |
| `automation_paste` | `at`, `to?`, `lanes: [{of, path, points?, value?}]` | Paste of automation (pp. 3913–3914; T16b): what `automation.copy` gave, at `at` or over a range. |
| `automation_erase` | `of: [owners]`, `from`, `to` | Erase of automation (p. 3914; T16b): the points of the range taken away. |
| `clear_lanes` | `of`, `paths?`, `then?: keep\|reset\|hold`, `at?` | Clear Track Automation (p. 3912): the lanes of `paths`, or all, taken away. |
| `record_pass` | `lanes: [{of, path, trim?, runs: [{points, to, then: return\|hold\|event\|cut, glide?}]}]` | What a pass of the recording of automation recorded (T16), as the engine writes it at the stop or a Punch In (see Recording automation). |

`add_transition` takes `linked?` (false where it is left out): a transition of picture with
`linked: true` brings, in the same transaction, a crossfade of the same length and alignment at
each cut where the clips of sound linked to its two clips meet on a track that is not locked and
has no transition, as DaVinci Resolve does with linked selection on (p. 973); one that would need
more of a clip's media than there is is made as long as fits and the edit is `clamped`, and one
that fits no frame is left out. A cut where a clip of sound fades (`fade_out` or `audio_fade_out`
of the one that ends there, `fade_in` or `audio_fade_in` of the one that starts there) gets no
crossfade, since a transition does not go where a fade is, and the edit is `clamped`; the
transition of picture is made all the same. It is off by default so that a client that adds the crossfade
itself, as the migration of old projects does, is not refused with `cut_taken`.

**Groups of tracks (Ch. 179, p. 3917).** `set_track_audio` with `follow_groups` changes, besides
`track`, each other track of sound that shares an active group with it whose `linked` has the
control that changed: `fader` moves the follower's `strip.fader_db` by as much as the track's
moved, up to +10 dB (a level at −∞, −100 dB or below, counts as −100 dB: the track brought up
from −120 to −90 dB moved by 10 dB; and a follower at −∞ stays there while the group goes down);
`panning` moves each number of its `strip.pan` by as much (within its range: `x`, `y` −1…1,
`rotate` ±180, `spread` 1…99, `divergence` 0…100, `lfe_db` as a fader) and sets its switches to
the track's; `sends` moves the level of its send to each bus that the track's send to that bus
moved by as much (as a fader moves), and sets its `on` alike (sends are not added or taken away); `mute`, `solo` and
`automation` (the automation arm) are set to the track's. Nothing else follows; inserts,
Dynamics and the equalizer never do. Each follower is set by its own `set_track_audio` of only
what changes of it, in the one transaction, so one undo takes all of them back. A track that is
locked is not changed: as `track` it is refused as `locked`, and as a follower it is left alone.
While the timeline's `audio.exclusive_solo` is on (p. 3885), a track that is soloed by the edit
`set_track_audio`, or a bus by the edit `set_bus`, takes the solo off every other track that is
not locked (but those soloed with it by a group), every other bus and every VCA, in the same
transaction; the Solo Safe of a track stays, and a track that is solo-safe and soloed loses its
solo like any other. The operations set only what they are given.

**Keyframes.** `clip_gain_keys` `add` puts a key at `at` with `value` (the value of the setting
there where it is left out) and `interp` (linear where left out); one already at `at` (counted
exactly, whatever its scale) is given them instead. `remove` takes the key at `at` away; the
last one taken away leaves its value, fixed. `move` moves the key at `at` to `to`, and to `value`
where it is given; a key at `to` already is `out_of_range` (`to`). `set_interp` sets its `interp`.
A key that is not at `at` is `missing` (`what: "key"`, `id` as `ticks/scale`).
`clip_gain_range` puts keys on a grid of the timeline's sample rate laid on the time of the
clip's media (the scale of the keys is the sample rate): at the points of that grid nearest to
`from` and `to`, a pair at each end one point apart, the outer one at the value that was there and
the inner one at that value plus `delta_db`; every key between them moves by `delta_db`, those
outside stay, and any between the two of a pair are taken away. The grid falls on the samples of
the timeline only where the clip plays at speed 1 from a `source_in` on that grid. So a clip at 0
dB lowered by 6 over [1 s, 2 s) has keys at 1 s − 1 sample (0), 1 s (−6), 2 s − 1 sample (−6) and
2 s (0). A key that stands where one of the four goes keeps its interpolation; an inner key is
linear; an outer key that splits a segment carries the ease of the segment at its side: the outer
key before the range eases in where the key after it eased in, and the one after the range eases
out where the key before it eased out. Values outside the range are the same as before where the
segments are straight lines; under an ease they are close to it but not the same. `from` and
`to` must be within the media that the clip plays (else `out_of_range`, `from` or `to`); a range
of no point of the grid, or `delta_db: 0`, is `empty_range`.
`nudge_clip_gain` with `linked` (true where left out) takes the clips linked to those named too,
passes over clips that are not on tracks of sound (refused as `out_of_range`, `clips`, where none
is), and `delta_db: 0` is `empty_range`. A gain that `clip_gain_range` or `nudge_clip_gain` would
take out of −96…24 dB is kept at that end, and the edit is `clamped`.
`paste_attributes` puts the keys of the volume of `from` as far from where each clip starts on
the timeline, in its media, as they were from where `from` starts: from where a clip begins in its
media, or where it ends there for one that plays backward. A key 1 s into `from` is 1 s into the
clip that it is pasted onto, whichever way each plays; onto a clip that plays the other way the
keys are mirrored, and an ease in becomes an ease out. Times are exact, refused as `too_large`
(`at`) where one would not fit. `remove_attributes` sets only what differs. Both take no linked
clips; an empty `items` or list of clips is `out_of_range` (`items`, `clips`).
`clip_gain_keys`, `clip_gain_range`, `paste_attributes` (from and onto) and `remove_attributes`
refuse a clip that is not on a track of sound as `wrong_track` (`what: "sound"`), while
`nudge_clip_gain` passes such clips over; a key added or moved outside the media that the clip
plays is `out_of_range` (`at` or `to`). `fade_to_playhead` sets `audio_fade_in` or
`audio_fade_out` of a clip of sound (its length the frames from the clip's start to `at`, or from
`at` to its end, as a time of the timeline; its curve and skew kept), and `fade_in` or `fade_out`
of a clip of picture, of each clip named, in one transaction; `at` must be after each clip's first
frame and before its end, else `nothing_at`; a fade that would meet the other fade of its clip
(the two together longer than the clip) is `out_of_range` (`fade`), and one at a cut where a
transition is is `fade_at_transition`. `copy_effects` with an empty `to` is `out_of_range` (`to`); a chain that is `from`
is passed over; the copies are new inserts, which a strip gives the next ids of its own (so a
lane of the target's old inserts names an insert that is not there, and is refused as
`out_of_range`, `lane`, until it is taken away).

**Automation (T14, Ch. 178).** The edits of lanes name a lane by `of` and `path`, as the
operations do, and work in times of the timeline (`{ticks, scale}`), each put on the nearest tick
of the lane's scale (that of its points; the timeline's sample rate for a lane that is not there
yet); a time that falls outside 0…2^53−1 ticks there is `out_of_range` (`at`, `from`, `to`,
`points`, `by`). A lane of a track that is locked is `locked`; a path of no lane is refused as the
operations refuse it (`lane`, `lane_integer`, `lane_not_wired`). Each is one transaction: a lane
made is one `set_lane`, one taken away one `set_lane` of `null`, and any other change one
`splice_lane` of the points from the first that changes to the last; an edit that would change
nothing (a point added where one of that value is, a lane already as thin as asked) is
`empty_range`. A value of a switch is on
(1) at 0.5 and above and off (0) below; a value of a number past the range of its setting is kept
at the end of the range, and the edit is `clamped`.
- `lane_points` `add` puts each of `points` at its time, after any there already, or, where one
  is there, sets the value of the last one there; a point given no `value` takes the value that
  the lane has at its time, so nothing is heard to change (p. 3898). Where the lane is not there,
  it is made, of the kind of its setting, from the value its setting has. `remove` takes away
  every point at each time of `at`; the last taken away takes the lane away, and the setting is
  heard again as it is set. `move` moves every point at the times of `at` by `by` in time (back
  where its ticks are below 0) and by `delta` in value: each run of points moved stays between the
  points beside it and within the timeline, as far as it can (`clamped` where it stops). A time of
  `at` with no point is `missing` (`what: "point"`, `id` the time as `ticks/scale`); a lane that is
  not there is `missing` (`what: "lane"`); `move` with no change is `empty_range`; `points` or `at`
  empty is `out_of_range` (`points`, `at`).
- `lane_range` works on the range from `from` to `to` (`from` before `to`, else `empty_range`).
  The value before `from` and the value from `to` on stay as they were (pp. 3898–3899): the points
  from `from` to `to` (both in) are put in place of by a point at `from` of the value that the lane
  came to it with, what the action makes, and a point at `to` of the value that was there. `delete`
  and `cut` (the same; a client keeps what it cut) leave a straight line between those two. `paste`
  puts `points` (times from `from`, in order, none past `to`; `out_of_range: points` otherwise) in
  between, with a 10 ms ramp at each end inside the range (half the range when shorter than
  20 ms). The source curve is evaluated at those inner endpoints in the lane's interpolation
  domain; source points between them are preserved without thinning, while source points in
  the edge regions give way to the ramps. A switch jumps at the ends instead. `shift_value`
  moves the values of the range by `delta` (0 is `empty_range`): at each end
  a point of the value that was there and, 10 ms within (half the range where it is shorter than
  20 ms), one of the value moved, so it ramps in and out (C-A6); the points between the two within
  move by `delta`, and those within 10 ms of an end go. A switch jumps instead, at `from` and at
  `to`. `thin` keeps of the points from `from` to `to` those that Douglas–Peucker keeps within
  `tolerance` (see `lane_draw`). `delete`, `cut` and `thin` of a lane that is not there are
  `missing`; `paste` and `shift_value` make it, from the value of its setting.
- `lane_draw` puts `points` (times from `from` to `to`, in order; `out_of_range: points`
  otherwise), thinned, in place of the range from `from` to `to`, keeping the original bounding
  values; unlike Paste, Pencil adds no entry or exit ramp.
  Thinning (C-A4) keeps the first and the last point and both points of a jump (two at one time),
  and between them, by Douglas–Peucker, each point without which the lane would go further than
  `tolerance` from a point drawn, in value at its time as its scale measures it (in logarithms
  on a scale of logarithms): where `tolerance` is left out, 0.1 dB for a fader or the level of a
  send, 0.5 % of the range of a pan (`pan.*`, and the pan of a send: 0.01 of `x`), and 0.1 % of
  the range of any other setting as its control shows it (of the logarithms of its ends for a
  frequency or a Q); of a switch, the points where its value changes. The constants are
  `LANE_THIN_*` and `LANE_RAMP_PER_SECOND` of `crates/model/src/audio/automation.rs`. A negative
  or not finite `tolerance` is `out_of_range` (`tolerance`).
- `grouped: true` on `lane_points`, `lane_range` or `lane_draw` of a track (T16b, interaction
  reference §11.6) makes the same edit of the same lane of each other track, not locked, of an
  active group with it that links `automation` and the control of the setting (`fader_db`:
  `fader`; `mute`; `pan.*`: `panning`; `send.*`: `sends`; no other setting follows, a plugin's
  never, p. 3917), in the same transaction: a number moved relatively, each value given plus how
  far that track's setting (its lane, or as it is set) is from this one's at `from` (of
  `lane_points`, at the time of its first point) before the edit; a level (`fader_db`, any
  `*_db`) as a fader of a group follows another (§4.2): by the same change in decibels from this
  one's, −∞ (−100 dB and below) counted as −100, one at −∞ that would go down staying, no higher
  than +10 dB (the same while recording); a switch to the same state; `shift_value` by the same `delta`, and `delete`,
  `cut`, `thin`, `remove` and `move` as they are. A track that the edit cannot be made to (no
  such setting, lane or point, or nothing would change) is passed over. Not where it is left
  out.
- `clear_lanes` takes away the lanes of `paths` (each must be there, else `missing`; an empty
  list is `out_of_range: paths`), or every lane of `of` where it is left out, as one step of undo
  (Clear Track Automation, p. 3912). `then` says what each setting is left at: `keep` (where it is
  left out) as it is set; `reset` as a new strip has it (an insert as a new effect of its kind, a
  send as a new send to its bus; a VCA at 0 dB and not muted); `hold` at the value of its lane at
  `at` (required: `out_of_range: at`). The settings are set by one `set_track_audio`, `set_bus`
  or `set_vca` of what changes, after the lanes are gone.
- The edits `set_track_audio` and `set_bus` take away, first, the lanes that their patch would
  leave naming a setting that is no longer there or is of another kind: of a send, an output or
  an insert that a patch of `sends`, `outputs`, `inserts` or `track_fx` takes away, of a Ducker
  gone, or of an insert that keeps its id with an effect of another kind. A lane left out of its
  range by a patch is still refused.

### Recording automation

The timeline monitor records automation as it plays (T16, pp. 3900–3909), as the controls of
the mix are moved: what a pass writes is heard at once, and written into the lanes when the pass
ends, as one transaction and one step of undo (`record_pass`, made by the kind of client that
turned recording on; passes are written one after the other in the order they end). How it
records is the timeline's `audio.record` (set by `set_timeline_audio`): `mode`, `touch`,
`on_stop`, `categories`, `preview` and `active_range`, and the `automation_arm` of each track,
bus and VCA. The Glide Time (C-A1) is the client's, not the project's: `automation.record`
takes it. Loading a timeline in the monitor (or unloading it) turns recording off, drops a pass
under way and what Preview kept unwritten, and lets go of what is held.

- **`automation.record`** `{timeline, on, glide_ms?}` turns recording of the timeline loaded in
  the timeline monitor on or off (`-32004 {reason:"not_loaded"}` for another), its Glide Time
  `glide_ms` 0–10 000 (250 where it was never given; `-32602 {reason:"glide_ms"}` outside). The
  state says `recording: true` while it is on. On, a **pass** is recorded while the timeline
  plays forward at speed 1 only: it begins where it starts to play so (`transport.play`, or a
  seek while it plays), at once where it plays so already, and otherwise at the first touch once
  it plays at speed 1 again; it ends, and is written, where it stops (pause, the end of the
  timeline, a seek, a load), where its speed is changed (at the sample heard when the change is
  asked for, before the sound changes speed), where scrubbing plays a grain, or where recording
  is turned off. A seek while playing is so two passes, each a step of undo. At another speed a
  touch is heard and not recorded. A pass begins only where the sound plays (a session of the
  device); with no sound, nothing is recorded.
- **`automation.touch`** `{timeline, track|bus|vca, path, value, touching}` is a control of the
  mix touched (`touching: true`, sent as it moves, every 10–20 ms) or let go (`false`), at the
  sample of the timeline heard when the engine takes it (by the device's clock at the instant the
  request is read, not when the monitor gets to it); it is answered at once. `path` is a path
  of a lane of the owner (see Automation; `-32602 {reason:"path"}` otherwise, `missing` for an
  owner or a timeline that is not there, `owner` where not one of track, bus and vca is named,
  `value` where it is not a number), and `value` is in the units of the setting (a switch on at
  0.5 and above), kept within the range of the setting as it is heard and written (+120 dB is
  +10 dB; a frequency of 0 Hz the least of its band), but for a fader (`fader_db`) under Trim,
  where it is the decibels that the lane moves by (the fader at 0 dB is no change, p. 3901),
  kept within ±110 dB. Refused with
  `-32004 {reason:"not_recording"}` while recording is off.
- **Heard at once.** A control touched takes the place of its lane (or of its setting, where it
  has no lane) from the next block of the mix, within 10 ms, as it plays; under Trim the lane is
  moved by the value instead (−∞, −100 dB and below, stays; no higher than +10 dB). Let go under
  Latch it holds its last value; under Snap the lane takes its place back over the Glide Time
  (10 ms at least) on a straight line on the lane's own scale, as it is written (the logarithm of
  a frequency or a Q; a setting with no lane glides back to its value, a gain in the gain; a
  switch at once, and a parameter of Dynamics, the equalizer or an insert with no lane over
  10 ms). A value that moves ramps to its new value over 10 ms. The value is held by every graph
  swapped in as the project changes while it plays, at any speed. Nothing of the project
  changes until the pass ends, and no graph is built for a touch. When a pass ends, what is held
  is let go of over 10 ms (but under `preview`), as is what a Punch In writes. While the timeline
  does not play, a touch changes nothing, but under `preview`, where it is held for the next
  play; a touch of a timeline other than the one loaded is passed over.
- **What a pass writes**, of each setting touched where its category is on (Fader: `fader_db`;
  Mute; Pan: `pan.*`; EQ: `eq.*`; Comp: `dynamics.*` but Gate and Lim; Gate:
  `dynamics.expander.*`; Lim: `dynamics.limiter.*`; Sends: `send.*`; Plugins: `insert.*` and
  `track_fx.*`; Misc: the rest, the outputs and an insert on and off, Trim, the polarity) and,
  under Touch Off, of an armed track, bus or VCA only (`automation_arm`): the values recorded
  from where it was touched, at the samples heard, points a millisecond apart at least (a later
  one taking the value of the one before), thinned as a drawing is (C-A4). A value that comes
  after the control was let go, or more than 10 ms after the last (a value typed, a step of the
  wheel, a drag that paused), was heard as a step ramped over 10 ms, and is written so: the last
  value held to it, the new one 10 ms later (a switch steps).
  - `touch` (when): `off` as `latch`, on armed owners only; `latch`, from the touch to the end of
    the pass; `snap`, from the touch to its release, then back to the lane over the Glide Time,
    and again from the next touch; `snap_latch`, a fader (`fader_db`) as `snap`, the rest as
    `latch`.
  - `mode`: `write` writes the values; `trim` writes, for a fader, the lane as it was moved by
    the offsets recorded (its −∞ staying, kept to +10 dB), and for any other setting the values,
    as `write` does (interaction reference §11.3).
  - `on_stop` (after the last value, where it is still written at the end of the pass):
    `return` back to the lane over the Glide Time (C-A2); `hold` the last value to the end of the
    timeline, the lane after it taken away; `event` the last value to the next point of the lane
    after the end, the lane as it was from there (as `hold` where there is none).
  - `active_range` with `on`: only from `start` to `end` is written. A run touched before the
    start begins there at the value it had there; one that goes past the end is cut there, the
    lane given back at once; a glide or a Hold or Event that would go past it ends there. When the
    timeline passes the end, what is held is let go of over 10 ms (Punch Out, p. 3908), and what
    is touched after it is heard and not written.
  - `preview`: a pass is heard and not written at its end; what it recorded is kept, and what is
    held stays held across the stop and the next play. **`automation.punch`** `{timeline, of?}`
    under Preview writes all that is kept of `timeline` (of the tracks, buses and VCAs `of`
    only, where they are named: what is kept of the others stays kept) as one transaction (Punch
    In, p. 3908) and answers how many lanes it gave to be written (0 where none of that timeline
    were kept) and their settings; turning recording off, loading a timeline, or a pass of another timeline, lets
    go of what was kept. The
    offsets of a Trim kept by several passes are each of the lane as it was before all of them
    (as they were heard, nothing being written in between), the later taking the place of the
    earlier where it writes.
- **`automation.punch`** `{timeline, of}` without Preview (Punch In, p. 3913; T23) puts into
  Write every setting that a lane may be of of each track, bus and VCA of `of` (`[{track|bus|vca:
  id}]`), of a category that is on (not one of an owner that is not there, Safe or Off, nor of
  a track that is locked): from the sample heard where a pass is under way, or else from where
  the next pass begins, to the stop of that pass (by its `on_stop`), once (Write is asked for
  again for the next pass), what is touched of each is written as `latch` writes, whatever the
  `touch` and the Automation Arm, and each is touched at its value there as it is heard (where a
  touch holds it, its last value; else its lane's where it plays one with points; else as it is
  set) and written on. Under `trim`, only the fader is (by 0 dB): the rest is written only where
  it is touched (to be confirmed by the author). A setting being written already is left as it
  is, and what was written of it before the Punch In stays written. One that is not moved after
  it was put into Write, and has no lane (or is a fader under Trim), changes nothing and is not
  written. Answers how many settings it put into Write, and which (`settings`, each `{track|bus|
  vca: id, path}`; none where recording is off). Without `of` and without Preview, it writes
  what was kept, as above. A Punch In turns All Read off; All Read cancels one that has not
  begun.
- **`automation.punch_out`** `{timeline, of?}` (Punch Out, p. 3913; T23) puts back to Read each
  setting of the tracks, buses and VCAs `of` (of every one where it is not given), at the sample
  heard where the timeline plays: what is written of them ends there, as at the end of the
  Active Range (the lane given back over 10 ms; each is let go of: what a client that held it
  sends of that touch, its release included, is passed over, and what is touched of it next is
  written again as the `touch` and the Automation Arm say, as before the Punch In), what a
  Punch In put into Write of them and has not begun to write is dropped, what Preview kept of them to be punched in, and what it holds of them, is
  let go of unwritten, and every value held live of them is let go of over 10 ms. Answers how many
  settings it put back to Read. Unlike All Read, it does not stop what is touched afterwards
  from being written. Owners named that are not there are passed over.
- **The Automation Arm** (`automation_arm` of a track, bus or VCA; T16b, interaction reference
  §11.4): armed (`true`) is recorded under Touch Off too; `"safe"` plays its lanes back but is
  never recorded, whatever the Touch, nor changed by `lane_fill`, `automation_paste` or
  `automation_erase` (skipped where they name it); `"off"` does not play its lanes back (the
  graph reads none of them: its settings stay as they are set) and is never recorded. A touch of
  either is still heard.
- **`automation.all_read`** `{timeline}` (All Read, p. 3913) ends, at the sample heard, every
  run being written (as at the end of the Active Range: the lane given back over 10 ms), lets go
  of what is held over 10 ms, and from then on what is touched is heard and not written, until
  `automation.record` turns recording on again, `automation.punch` or `automation.join`.
  `{"read": false}` where recording is off (nothing changes). Whether it is on is `read` in the
  answer of `automation.record` and `all_read` in the state of the transport.
- **`automation.join`** `{timeline}` (Join Mix, p. 3913): where the last pass that was written
  (not under Preview) stopped, and the last values of what it was still writing at its stop (not
  a Trim's offsets), are kept. Asked, the next pass, where the heard position reaches that stop
  (at once where it starts after it), touches each of those settings at its last value and
  writes it on as `latch` does whatever the `touch` (heard as held, written to the end of the
  pass, by its `on_stop`), once. Answers how many settings and the stop (`{"lanes": 0, "at":
  null}` where there is none of that timeline).
- **`automation.fill`** `{timeline, from, to, glide?}` (Fill Range, Glide Range; pp. 3908,
  3913), while `preview` is on: of the settings touched under it (their last values, a fader
  under Trim excepted), those that may be written (the setting still there, its track not locked,
  its owner neither Safe nor Off, its category on) are written over the range by the edit
  `lane_fill`, as one transaction (told by `automation.written`, its `lanes` those written, and
  its `failed` those that could not be), let go of over 10 ms as their lanes take their place,
  and dropped from what Preview kept to be punched in; the others stay held, to be filled later.
  A pass under way ends first (kept, under Preview). Answers how many lanes it gave to be
  written (0 where Preview is off or holds none). `from` not before `to` is refused (`-32602`,
  `reason: range`). **`lane_fill`** `{lanes: [{of, path, value}], from, to, glide?}`: each lane is written
  `value` from `from` to `to`; with `glide`, from the value the lane has at `from` on a straight
  line to `value` at `to` (a switch is filled). A number ramps in over the first 10 ms of the
  range and back to the lane over the 10 ms after `to`, as `record_pass` with a `cut` run
  writes it. A Safe or Off owner is skipped; nothing written is `empty_range`.
- **`automation.copy`** `{timeline, of: [{track|bus|vca}], from?, to?, at?}` (Copy, p. 3913)
  answers, of each owner named (a Safe one too), each lane of a category of recording that is
  on: with `from` and `to`, `points` of the range at times from `from` in the lane's scale (its
  value at `from` the first, the points within, its value at `to` the last); with `at` alone,
  `value`, the lane's value there (a snapshot), and also, of each fader, mute, pan and send of a
  category that is on and has no lane, its `value` as it is set, so that a static mix is copied.
  A range copies only lanes that are there. Given neither, or a range and `at`, it is refused
  (`-32602`, `out_of_range` `at`); one of `from` and `to` alone, `reason: range`; a `from` or `to`
  out of the timeline, `out_of_range` `from` or `to`. The clipboard is the client's: **`automation_paste`** `{at, to?, lanes: [{of, path,
  points?, value?}]}` puts each lane (any track, bus or VCA, and any setting: a fader's level to
  a send's and back, kept within its range) at `at`: with `to`, it fills the range, `points` as
  far as they go (cut at `to`) and their last value held to `to`, a `value` over all of it; with
  none, `points` whole from `at` (a lane whose points have no length is passed over), and a
  `value` is refused (`out_of_range` `to`: a snapshot fills a range). What was in the range is put in
  place of, the values before it and from its end on kept, as `lane_range` `paste` does: 10 ms
  ramps inside both ends (half the range below 20 ms), preserving the middle source keys and
  replacing source keys in the edge regions. Clipping and ramps use the lane's interpolation
  domain, including logarithmic frequencies; switches remain steps. Times are converted to
  the destination lane's timebase. A Safe
  owner, and a lane of a category that is off, is skipped. **`automation_erase`** `{of: [owners],
  from, to}` (Erase, p. 3914) takes away the points from `from` to `to` of every lane of the
  categories that are on of each owner, not Safe, as `lane_range` `delete` does. Nothing changed
  is `empty_range`; a lane that is not there, or a point out of order, is `out_of_range`
  (`points`).
- **`automation.written`** (a notification to every connection) tells each pass written, and a
  Punch In (and a Fill Range or Glide Range, `punch: false`): `{"timeline", "punch": false, "lanes": n, "revision": r | null, "failed": [{"track" |
  "bus" | "vca": id, "path", "reason"}, ...]}`. A lane whose track, bus, VCA or setting is gone,
  or that the project refuses (a track locked since, say), is left out so that the rest of the
  pass is written, and is told in `failed` with the refusal's `reason`; a lane that would change
  nothing is left out silently; `revision` is that of the transaction, `null` where nothing was
  written. What a Punch In could not write of a setting that is still there is kept again, to be
  punched in once more.
- **`record_pass`** `{lanes: [{of, path, trim?, runs: [{points, to, then, glide?}]}]}`, the edit
  that a pass is written as, may also be sent by a client. For each lane (made from the value of
  its setting where it is not there), each run in the order of time puts `points` (times of the
  timeline, in order, from where the run starts, none after `to`; values kept within the range of
  the setting, a switch on or off; thinned by the default tolerance of `lane_draw`) in place of
  the lane from its first point, the value before it staying as it was, its last value held to
  `to`, and then: `return` back to the lane over `glide` (a time, 10 ms at least; none for a
  switch), as a straight line to the value the lane has there; `hold` nothing more of the lane;
  `event` the last value to the next point of the lane after `to`, into it over the last 10 ms;
  `cut` the lane as it was from `to` on, over 10 ms. A run of a number comes in from the value
  the lane had over 10 ms (its first value 10 ms after its first point, C-T1), as it was heard;
  a switch jumps. A later run takes the place of what an earlier one wrote from where it starts.
  With `trim` (a lane of decibels, `*_db`, only; `out_of_range: trim` otherwise), the points are
  offsets added to the lane as it was before the edit (a setting given twice: before the first),
  where it is above −100 dB, at its points and theirs; the offset ramps in from 0 over 10 ms,
  `return` takes it back to 0 over `glide`, `cut` over 10 ms. Refused as
  `out_of_range` with `lanes` (none), `runs` (none, or one starting before the one before it),
  `points` (none, out of order, or after `to`), `value`, `to`, `glide`, `trim`, and as the edits
  of lanes refuse a path or an owner.

## Grades

Schema 3 adds the grades of the Color page (`crates/model/src/grade.rs`), as DaVinci Resolve
builds them (Reference Manual 20, Chapters 143–147, pp. 3308–3379). The project gains
`groups: [...]`; every timeline gains `grade`; every clip gains `grade` and `group` (a group id
or `null`). The engine always writes them; a client that builds a clip, a timeline or a project
without them (as one written for schema 2 does) may leave them out, and they are read as the
empty grade, no group and no groups. A clip of sound keeps a grade as it was set, as it keeps its
transform. A project of schema 2 is upgraded on open: each timeline and clip gets the empty
grade below, each clip `group: null`, and the project `groups: []`; nothing else changes. Its
original bytes are kept once in `project.schema2.json` (or `project.schema2-<digest>.json`
where that holds another project), as a schema 1 project is kept in `project.schema1.json`.

The picture goes through four levels, in this order (p. 3330): the pre-clip grade of the
clip's group, the clip's grade, the post-clip grade of its group, and, after the tracks are
put together, the timeline's grade. A photo (schema 6, see Photos) has a grade of its own in
each of its versions, apart from any timeline. An operation names one with a `grade` target:

```json
{"level": "clip", "timeline": "t1", "clip": "c4"}
{"level": "pre_clip", "group": "k7"}
{"level": "post_clip", "group": "k7"}
{"level": "timeline", "timeline": "t1"}
{"level": "photo", "photo": "p12"}
{"level": "layer", "photo": "p12", "layer": "y30"}
```

The `photo` level is the grade of the current version of the photo. Every operation and edit
of grades takes it as it takes the others (`copy_grade`, `append_node_graph`, `paste_node`,
`still.apply`, window presets and `grade.export_lut` too), but for what a photo cannot have: it
has no frames, so a setting of its grade takes no keys and none of its windows is tracked (see
Photos, Refusals).

The `layer` level is the grade of the adjustment layer `layer` of the current version of the
photo (see Layers of photos), which is done to what is below that layer. Every operation of
grades (`add_node`, `remove_node`, `set_node`, `set_grade`, `connect`, `disconnect`, …) and every
edit takes it as it takes the `photo` level, with what a photo's grade has and has not: no keys
(`photo_keys`), no tracked window, and a node of the Photo tab that keeps its place first. A
photo that is not there is `missing` `photo`, a current version that is not one of its versions
`out_of_range` `versions`, a layer that is not there `missing` `layer`, one that is not an
adjustment layer `out_of_range` `layer_grade`, and a locked one refuses every change of its grade
(`layer_locked`). `grade.export_lut`, `still.apply`, `grade.append_node` and the window presets
read it as they read a photo's: `grade.export_lut` refuses a photo or a layer that is not there
as `-32602` `{"reason": "missing", "photo" | "layer"}`, and a current version that is not there
or a layer that is not an adjustment layer as `-32602` with the model's `out_of_range` as its
data; the others refuse as the operations do (`-32001`). The monitor's Highlight and Live
Preview, and `view.sample` and `scopes.statistics` at one of its nodes, which show and measure
the grade of the version itself, refuse it (`-32602`, `{"reason": "layer"}`); tracking a window
of its grade is `untrackable`, and `window.bind`, a `frame` of `luts.preview` and a node of a
timeline's frame drawn off screen are `photo_not_drawn`, as for the grade of a photo (see Photos,
Refusals).

A **group** is `{id, name, pre, post}` (`pre`/`post` are grades; `name` at most 100
characters). A clip is in at most one group, named by its `group`; a group that a clip is in
cannot be taken away (`grouped`). Groups are of the project, so clips of several timelines may
share one.

### A grade

```json
{"nodes": [], "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}]}
```

is the empty grade every new clip and timeline has: the source linked straight to the output.
`nodes` are in the order they were added, which is how an editor numbers them (number = place
among the nodes + 1): an added node goes to the end, so a node added between nodes 1 and 2 is
number 4, and taking a node away moves the ones after it up a number (p. 3318).

A **link** `{from, to, kind, input}` goes from the output of `kind` (`rgb` or `key`) of `from`
(a node id or `source`) into input `input` (from 0) of that kind of `to` (a node id or
`output`). An output may feed any number of inputs; an input takes at most one link
(`input_taken`), as in DaVinci (p. 3319). Links never make a loop (`loop`). **Links are kept in
one order**, by `to` (compared as strings, byte by byte), then `kind` (`rgb` before `key`), then
`input`; the engine sorts the links of every grade it is given and of every project it reads,
and a client copy must keep them so to stay equal to the engine's.

Inputs and outputs of each kind of node (`no_port` for any other):

| kind | RGB inputs | key inputs | outputs |
|---|---|---|---|
| `source` | — | — | rgb |
| `output` | 1 | — | — |
| `corrector` | 1 | 1 | rgb, key |
| `parallel_mixer` | `params.inputs` | — | rgb |
| `layer_mixer` | `params.inputs` | — | rgb |
| `key_mixer` | — | `params.inputs.length` | key |
| `photo` | 1 | — | rgb |

A grade whose output has no link, or with a node whose every RGB input (key input, for a key
mixer) is not linked or whose RGB output (key output) feeds nothing, is kept but leaves the
picture as it is, as DaVinci disables such a grade (pp. 3312, 3319); the model's
`Grade::is_complete` tells it.

A **node** is `{id, kind, label, enabled, locked, pos, params}`. `id` is unique within its grade
(not in the project: copying a grade keeps its ids), never `source` or `output`; the engine makes
`n` + `next_id`. `label` is at most 100 characters (an editor shows 12, p. 3313). A disabled node
passes its picture through. The engine always writes `locked` and `pos`, and reads a node
without them as `false` and `null`:

- `locked` is Lock Node (pp. 3297, 3382: "prevent any changes from being made to that track's
  corresponding node", "preventing you from accidentally making adjustments to it"). A locked
  node's `params` are not set (`node_locked`): not by `set_node` `params`, and so not by the
  edits that set them, `reset_node`, `paste_value`, `paste_node` onto it, or a mixer given an
  input by `add_parallel` / `add_layer`. Its label, `enabled` (the button beside the lock in the
  Keyframe Editor, p. 3382), `pos`, its links, and whether it is in the grade at all
  (`remove_node`, `extract_node`, a grade put in whole by `set_grade`, `copy_grade` or
  `collapse_group_grades`) stay free, as the manual names only adjustments. Copied from, it
  gives its settings as any node does.
- `pos` is `{x, y}`, where the node lies in the node editor: the top left corner of its card, in
  the editor's units (a pixel at zoom 1, `x` right, `y` down), each finite and within 10^6 of 0
  (`out_of_range` `pos`); or `null`, where the editor lays it out. DaVinci keeps the layout of a
  node graph with the grade, so that it is found as it was left by the colourist who comes back
  to it or another (p. 3321). It is kept on the node, not in a table of the grade, so that it
  goes wherever the node goes: `remove_node` and its inverse, `extract_node`, `copy_grade`,
  `set_grade`, groups. `copy_grade` with `preserve_nodes` gives a kept node the `pos` of the node
  of the copy whose place it takes, as the layout is the copy's. `append_node_graph` and
  `collapse_group_grades` move the nodes they put after others that have a `pos` right, so that
  the leftmost of them is 148 (a column of the studio's editor) right of the rightmost node
  before them, a node without a `pos` there counted as far right as the editor could lay it (at
  `102 + (n − 1) · 148` for `n` nodes); into a grade without nodes they keep theirs. A node
  without a `pos` stays without one. An editor sends a drag as one transaction of `set_node`
  `pos` (one step to undo), and Cleanup Node Graph (p. 3321) as one `set_grade` with every `pos`
  `null`.

`params` by `kind`:

- `parallel_mixer`: `{"inputs": 2}` — 1…256 inputs, mixed equally (pp. 3334–3335).
- `layer_mixer`: `{"inputs": 2, "composite": "normal"}` — the lowest input is on top
  (p. 3336); `composite` is one of the composite modes of pp. 1055–1058 in snake case
  (`normal`, `add`, `color`, `color_burn`, `color_dodge`, `darken`, `darker_color`,
  `difference`, `divide`, `exclusion`, `hard_mix`, `hardlight`, `hue`, `lighten`,
  `lighter_color`, `linear_burn`, `linear_dodge`, `linear_light`, `luminosity`, `multiply`,
  `overlay`, `pin_light`, `saturation`, `screen`, `softlight`, `subtract`, `vivid_light`).
- `key_mixer`: `{"inputs": [{invert, matte, gain, offset}, ...], "output": {invert, gain,
  offset}}` — two inputs at first, in Mask mode (`matte: false`), gains 1 (pp. 3358–3363).
- `corrector`, in the units DaVinci shows (the page gives the manual's range or default; the
  others are ours, as the manual gives none):

| field | default | range |
|---|---|---|
| `primaries.lift` / `gamma` `{y,r,g,b}` | 0 | −1…1 |
| `primaries.gain` `{y,r,g,b}` | 1 | 0…16 |
| `primaries.offset` `{r,g,b}` | 25 | −75…125 |
| `primaries.contrast` | 1 | 0…2 |
| `primaries.pivot` | 0.435 | 0…1 |
| `primaries.saturation` | 50 (p. 3064) | 0…100 |
| `primaries.hue` | 50 (p. 3064) | 0…100 |
| `primaries.lum_mix` | 100 (p. 3064) | 0…100 |
| `primaries.temperature` | 0 | −4000…4000 (p. 3063) |
| `primaries.tint`, `color_boost`, `midtone_detail`, `shadows`, `highlights` | 0 | −100…100 (pp. 3063–3064) |
| `log.shadow` / `midtone` / `highlight` `{r,g,b}` | 0 | −1…1 |
| `log.low_range`, `log.high_range` | 0.333, 0.55 | 0…1 (p. 3073) |
| `curves.ganged` | `true` | |
| `curves.y` / `r` / `g` / `b` | `{"points": [[0,0],[1,1]], "intensity": 100}` | points `[in, out]` in 0…1, `in` rising, ≥ 2, each of the two a parameter (below); intensity 0…100 (p. 3116) |
| `hsl.hue_vs_hue`, `hue_vs_sat`, `hue_vs_lum`, `lum_vs_sat`, `sat_vs_sat`, `sat_vs_lum` | `[]` (flat) | points `[in, out]`, `in` 0…1 rising, `out` −1…1, 0 changes nothing, each of the two a parameter |
| `lut` | `null` | a path or library name, 1…4096 characters, no NUL |
| `soft_clip.low` / `high` / `low_soft` / `high_soft` `{r,g,b}` | 0 / 100 / 0 / 0 | 0…100, a share of the 10-bit scale (pp. 3119–3121) |
| `blur` | at rest | the Blur palette, below (pp. 3454–3456) |
| `key.input` `{invert, matte, gain, offset}` | `false`, `true`, 1, 0 | gain 0…2, offset −1…1 (p. 3362) |
| `key.output` `{invert, gain, offset}` | `false`, 1, 0 | gain 0…2 (p. 3362), offset −1…1 |
| `key.qualifier` `{invert, matte, gain, offset}` | `false`, `true`, 1, 0 | as `key.input` (p. 3362) |
| `key.input_blur` `{radius, ratio}` | 0, 0.5 | radius 0…2000, ratio 0…1 (p. 3362) |
| `shot_match` | `null` | `null` or `{gamma, gain, offset, contrast, pivot}`, below |
| `qualifier` | `null` | `null` or the Qualifier palette, below |
| `windows` | `[]` | the ordered Power Window list, below |

An Outside node is a corrector with `key.input.invert: true` linked to the key of the node
before it (p. 3361); `add_outside` adds one. Within a corrector the settings apply in the order
of p. 3331. The engine writes `key.qualifier`, `key.input_blur`, `qualifier`, `windows` and `blur` always, and reads
a corrector without them as they are at first.

**`qualifier`** is the Qualifier palette (pp. 3157–3182): the node's own key, made of the
picture that comes into the node (R'G'B' of the working space, held within 0…1). `null`, as a
node is until a colour is picked, is no key of its own. As it is given first it is every pixel,
written whole:

```json
{"mode": "hsl", "invert": false,
 "hue": {"on": true, "center": 50, "width": 100, "soft": 0, "symmetry": 50},
 "sat": {"on": true, "low": 0, "high": 100, "low_soft": 0, "high_soft": 0},
 "lum": {...as sat}, "red": {...}, "green": {...}, "blue": {...},
 "finesse": {"pre_filter": 0, "clean_black": 0, "black_clip": 0, "clean_white": 0,
             "white_clip": 100, "blur_radius": 0, "in_out_ratio": 0,
             "morph": "shrink", "morph_radius": 0}}
```

| field | default | range | what it is |
|---|---|---|---|
| `mode` | `hsl` (p. 3167) | `hsl`, `rgb`, `lum` | which components key: hue, saturation and luma; red, green and blue; or luma alone (p. 3175: `lum` is `hsl` with hue and saturation off, and shares its `lum`). The 3D qualifier is not kept. |
| `invert` | `false` | | the palette's Invert (p. 3182), after Matte Finesse |
| `hue.on`, `sat.on`, …, `blue.on` | `true` | | whether the component limits the key (the toggles of p. 3173) |
| `hue.center` | 50 | 0…100 | a turn of hue: red 0, green 33.3, blue 66.7, going round |
| `hue.width` | 100 | 0…100 | the hues kept, about the centre; 100 every hue |
| `hue.soft` | 0 | 0…100 | the fall beyond them each side, in hundredths of a turn |
| `hue.symmetry` | 50 | 0…100 | lower, the right (higher hues) steeper; higher, the left (p. 3173): the left fall is `soft · (100 − symmetry)/50`, the right `soft · symmetry/50` |
| `sat`, `lum`, `red`, `green`, `blue` `.low` / `.high` | 0 / 100 | 0…100 | the range kept, black to white (saturation `(max − min)/max`, luma by the weights of the working space) |
| `….low_soft` / `.high_soft` | 0 | 0…100 | the fall below `low` and above `high` |
| `finesse.pre_filter` | 0 | 0…100 | a Gaussian of `0.05 ×` it pixels (of a frame 1080 high) over the picture before it is keyed (p. 3178) |
| `finesse.clean_black`, `clean_white` | 0 | 0…100 | specks out of the black, holes out of the white (pp. 3178–3179), below |
| `finesse.black_clip`, `white_clip` | 0, 100 (pp. 3179–3180) | 0…100 | the levels of the key from Black Clip to White Clip made 0 to 1 |
| `finesse.blur_radius` | 0 (p. 3180) | 0…2000 | a Gaussian of `0.1 ×` it pixels over the key |
| `finesse.in_out_ratio` | 0 | −100…100 | the blur both sides of the edge at 0, inside alone at −100, outside alone at 100 (p. 3180) |
| `finesse.morph` | `shrink` | `shrink`, `grow`, `opening`, `closing` | Morph Operation (p. 3181) |
| `finesse.morph_radius` | 0 | 0…100 | its radius, in pixels of a frame 1080 high |

Each number is a parameter (keyframes too); `mode`, `invert`, the toggles and `morph` are not. A
qualifier is set with `set_node`: given whole where the node has none (a part of one onto `null`
is `params`), patched in part where it has one, and taken away with `{"qualifier": null}`; out
of range is `out_of_range` with the path, such as `qualifier.finesse.blur_radius`. `reset_node`
takes it away.

**`windows`** keeps the Power Window palette (Resolve 20, pp. 3185–3199). Each corrector owns
an ordered list of complete windows; `[]`, including an older file without this field, has no
window key. A window's `id` is stable and unique only in that node; copying a grade or loading
a preset keeps these ids without using the project's id counter. The schema is:

```json
{"id": "w1", "label": "Subject", "enabled": true, "invert": false, "combine": "add",
 "opacity": 100,
 "transform": {"size": 50, "aspect": 50, "pan": 50, "tilt": 50, "rotate": 0},
 "shape": {"kind": "circular", "softness": 1}}
```

`combine` is `add` (Mask on, the default) or `subtract` (Mask off). This is the project's
explicit interpretation of conflicting Mask descriptions on pp. 3190 and 3197. `label` has
at most 100 characters; `id` is nonempty and cannot start with `$`. `enabled`, `invert`,
`combine`, ids, labels and Curve's `closed` are not animated. Every geometry, transform,
softness and opacity number is a `Param`: a fixed number or `{"keys": [...]}`. As with the
rest of the grade, clip window keys use source frames, timeline window keys timeline frames.
Keyframe-copy remapping includes points and Bezier handles. Tracking data is separate from
the manual window transform: an optional `tracking` field, left out when there is none (see
Window tracking).

| field | default | range |
|---|---|---|
| `transform.size` | 50 | 0…1000 |
| `transform.aspect` | 50 | 0…100 |
| `transform.pan`, `transform.tilt` | 50 | −1000…1000 |
| `transform.rotate` | 0 | −36000…36000 degrees |
| `opacity` | 100 | 0…100 |
| `shape.softness` (or each Linear element) | 1 | 0…100 |
| `shape.inside`, `shape.outside` | 0 | 0…100 |
| each point or handle `x`, `y` | shape-dependent | −16…16 image heights |

Only the Transform defaults and increasing Pan right, Tilt up and Rotate clockwise are
documented by the manual (pp. 3191–3192). **All ranges in this table, Opacity 100, Soft 1,
the initial geometry and the coordinate formulas below are project choices, not published
Resolve values.** They are centralized in `model::grade::window::bounds` for real-application
comparison. Transform values are clamped to their ranges after interpolation, including
Bezier overshoot. The stored parameters and key values themselves must be in range.

`Point` below means `{"x": Param, "y": Param}`. Shapes are tagged by `kind`:

| `kind` | additional fields | initial geometry and rules |
|---|---|---|
| `linear` | `points: [Point; 4]`, `softness: [Param; 4]` | corners top-left, top-right, bottom-right, bottom-left at `(±0.25, ±0.25)`; independent Soft 1–4 for edges 0→1, 1→2, 2→3, 3→0 |
| `circular` | `softness: Param` | a local circle of radius 0.25; Transform Aspect makes it elliptical |
| `polygon` | `points: Point[]`, `inside: Param`, `outside: Param` | starts as the same rectangle; 3…128 points (the upper limit is documented on p. 3194); insertion and deletion change the list |
| `curve` | `points: {position: Point, in: Point, out: Point}[]`, `closed: bool`, `inside: Param`, `outside: Param` | starts empty and open; handles are offsets from their anchor, both zero makes a corner; a closed path has at least 2 anchors, without the Polygon-specific 128-point limit |
| `gradient` | `softness: Param` | through the local origin, white on negative local y and black on positive local y; Transform sets its centre and direction |

Outline point order is preserved, with even-odd filling for self-intersections. An unfinished
Curve is saved as a draft and does not participate in the key, even if inverted; neither
does a disabled window. Shape topology and point count are not interpolated. A preset
applies a copy of the whole list; removing the user-level preset cannot change the project.

Local coordinates have origin at the shape's centre, x right, y down, and one unit equal to
the input picture's height. Let `A = picture width / height`, `s = size / 50`,
`r = 2^((aspect − 50) / 50)`, and `R` be clockwise rotation in y-down coordinates. The map is:
`q = R · (s·r·x, s/r·y)`, `u = pan/100 + q.x/A`, `v = 1 − tilt/100 + q.y`.
This keeps the default circle round in landscape and portrait images. Clip grades use the
source picture's dimensions; timeline grades use the canvas. Viewer controls then apply the
same clip-to-canvas placement, black bars, zoom and display scaling as the picture. None of
those viewer pixels is saved in the window. `WindowTransform.affine_at` and `inverse_at`
share six coefficients `[a,b,c,d,tx,ty]`: `u=a*x+c*y+tx`, `v=b*x+d*y+ty`.

Size 0 collapses the forward matrix to the centre; `inverse_at` returns `None`. Its raw mask
is 0, then Invert, Opacity and Add/Subtract apply in that order, so an inverted collapsed
window can cover the whole picture. This differs from an ignored draft or disabled window.
Invalid aspect/frame inputs and unrepresentable transforms also return `None` from the
helpers. No enabled complete windows leaves the node's previous key behavior unchanged.

**Window rendering (project formulas).** Masks use the shown input picture after metadata
rotation, before clip placement/scaling; timeline masks use the canvas. Generated Title and
Color clips use their complete transparent source canvas, not the visible glyph/texture
bounding box. Cropping a title for rasterization keeps its original canvas coordinates for
windows; neighbourhood lookup remains in the cropped texture. Its dimensions used by windows
provide the source aspect ratio, not an antialiasing pixel-size estimate. All feather distances
are local image-height units and therefore follow the Window Transform. Circular and Gradient
Soft `s` have total transition width `0.5*s/100`, centered on the boundary. Circular uses signed
radial distance, positive inside; Gradient uses `-local_y`, with negative y white at Soft 0.
Polygon and Curve use nearest-outline distance, positive for even-odd inside: their inside
and outside reaches are `0.5*inside/100` and `0.5*outside/100`. Each uses
`smoothstep(-outside_reach, inside_reach, signed_distance)`; zero total reach is a hard fill.
Linear uses its four segment distances independently with half of each edge's transition
width on either side: inside takes the minimum of the four inward ramps, outside the maximum
of the four outward ramps. This avoids nearest-edge switching seams. At corners a soft edge
can contribute beyond the adjacent hard edge's extension; this is the project's corner
blend, not a published Resolve algorithm.

Each enabled complete window's raw mask is inverted if requested, then multiplied by
`opacity/100`. Starting at 0, Add is `min(1, accumulated + mask)` and Subtract is
`max(0, accumulated - mask)`, in list order. The resulting window key meets the processed
qualifier key by `key.qualifier.matte`: product in Matte mode, saturated sum in Mask mode.
With only one of these internal keys, that key is used. The internal key next meets the
processed external key via `key.input.matte`, then `key.output` applies. These same keys feed
Highlight/BW, Key Mixers and Layer Mixers. Windows limit the correction's RGB contribution;
they neither change image alpha nor clamp HDR RGB. Later neighbourhood operations read the
preceding windowed result at each input-image position, including uniform colour sources.

Curve cubics use their relative handles and adaptive double-precision de Casteljau subdivision.
The control-hull-to-chord bound after the largest Window Transform scale is at most
`1/(8*16384)` image heights: at most 0.125 pixels for an image 16384 pixels high, scaling with
height beyond that. This is the tessellation bound; f32 packing and evaluation have additional
rounding (the extreme-control/40x-scale regression measured about 0.267 pixels at 16384 high).
A threaded bounding-box tree prunes even-odd crossing and distance queries; distances beyond
the feather support do not need searching. Window/Curve counts have no extra rendering cap.
Geometry, transforms, softness, opacity and point counts are parameter-buffer data, so animated
values and point-count edits do not compile pipelines. A node with no enabled complete windows
keeps the original corrector block and shader path.

The positionless CPU `evaluate`, `evaluate_with` and `evaluate_showing` APIs ignore spatial
window constraints; they do not invent a sample position. `evaluate_picture[_showing]` evaluates
positions throughout the graph, including neighbourhood sources. Generate LUT excludes an
entire enabled node with any enabled complete window, including Size 0 or Opacity 0. When
several exclusion reasons apply, `why` reports the first in the order `qualifier`, `windows`,
`midtone_detail`; a windowed node without a qualifier therefore reports `why: "windows"`.
Disabled windows and open Curve drafts do not cause exclusion.

`set_node` applies `{"windows": [complete windows...]}` as one atomic list replacement.
Adding, removing, reordering, editing a point or applying a preset all use that operation;
an object patch indexed into the array is not supported. `{"windows": []}` clears the list
and `reset_node` clears it with the other parameters. Undo restores the previous whole list;
a locked node refuses the change. Unknown fields or malformed shapes are `params`, invalid
numeric values or counts are `out_of_range`, duplicate ids are `taken` with `what: "window"`.

**The key of a corrector**, in this order (the engine's `compose::grade` has the formulas; the
manual gives none):

1. The qualifier keys each pixel of the node's input (blurred first by Pre-Filter): the product
   of how much each component that is on lies within its range, 1 within it, falling smoothly
   (a smooth step) to 0 over the softness beyond, at once where the softness is 0; hue by its
   distance round the circle from the centre.
2. Clean Black and Clean White weigh the key `q` against its mean `m` about the pixel (a
   Gaussian of 3 pixels of a frame 1080 high): `q · smoothstep(0, cb, m)`, then
   `1 − (1 − q) · smoothstep(0, cw, 1 − m)`, `cb` and `cw` over 100: a speck in the black and a
   hole in the white go, translucent edges are eroded or grown, and dark or light greys pushed
   to black or white.
3. Black Clip and White Clip: `clamp((q − bc)/(wc − bc))`.
4. Blur Radius and In/Out Ratio `t` (over 100): the key through its Gaussian `b`, then
   `clamp((b − lo)/(hi − lo))` with `lo = max(−t, 0)/2`, `hi = 1 − max(t, 0)/2`; with In/Out Ratio
   not 0 the Gaussian is at least 2 pixels, so that it fills small holes or takes small specks
   even without a blur (p. 3181).
5. Morph Operation: the mean `a` of the key in the box of Morph Radius about the pixel; grown,
   `max(q, clamp(a / 0.05))`, shrunk, `min(q, 1 − clamp((1 − a) / 0.05))`: the edge moves by the
   radius, about `0.05 · (2r + 1)` pixels soft. Opening shrinks then grows, Closing grows then
   shrinks.
6. The palette's `invert`; then the Key palette's `key.qualifier` (invert, then offset with white
   held, `k + o(1 − k)`, then gain, held within 0…1). `key.qualifier.matte` tells how it meets
   the node's windows by product in Matte mode or saturated sum in Mask mode (formulas above).
   With only one internal key, that key is used.
7. The key coming in at the node's key input (if one is linked), blurred by `key.input_blur` (a
   Gaussian of `0.1 × radius` pixels, `2 · ratio` of it across and `2 · (1 − ratio)` down),
   through `key.input`, and met with the internal qualifier/window key (`key.input.matte` true, Matte mode: the
   product) or added to it (Mask mode: the sum, held at 1) (p. 3362). Without an internal key, the
   key coming in is the key; without either, the key is full.
8. `key.output` (invert, offset, gain). The node gives `input + (made − input) · k` with this key,
   and it is what goes out of its key output along key links, into other nodes' key inputs and
   key mixers.

Every part of it is the identity at its default, to the bit: a node without a qualifier, or with
one as it is first, changes nothing that the rest of the node does not. Steps 1, 3 and 6–8 are of
the pixel alone; Pre-Filter, Clean, the blur and Morph read the pixels about each (the
neighbourhoods of `compose`), each only where its settings are ever other than their defaults
(a setting keyframed through its default reads them at every frame). The shape of the grade (a
qualifier or none, which of those neighbourhoods, one pass of Morph or two) makes the shader;
every number, the mode, the toggles and the inverts are parameters, so a drag or a keyframe
compiles nothing.

**`shot_match`** is the adjustment that Shot Match puts on the node that was selected, "applied
invisibly, as the very last adjustment to the node … similar to a LUT" (p. 3048): no palette
shows it, but it is in the model, undone, copied, pasted and reset with the node, and evaluated
after Soft Clip (and so after the LUT), inside the node's key mix. The engine always writes it
(`null` for none) and reads a corrector without it as `null`. Its shape, for a solver to fill:

| field | neutral | range |
|---|---|---|
| `gamma` `{r,g,b}` | 1 | 0.1…10, an exponent |
| `gain` `{r,g,b}` | 1 | 0…16 |
| `offset` `{r,g,b}` | 0 | −1…1, white being 1 |
| `contrast` | 1 | 0…4 |
| `pivot` | 0.435 | 0…1 |

Each channel `x` goes to `S(gain · x^gamma + offset)` (the power keeps the sign of `x`), with `S`
the S-curve of `contrast` `k` about `pivot` `p`: `p (v/p)^k` below `p`,
`1 − (1 − p)((1 − v)/(1 − p))^k` above, black, white and beyond kept. `S` is the S-curve
whatever the project's "Use S-curve for contrast" says. At its neutral values it is the
identity, to the bit. It is set with `set_node`: given whole where the node has none
(`{"shot_match": {...}}`, all five fields; a part of one onto `null` is `params`), patched in
part where it has one, and taken away with `{"shot_match": null}`. Out of range is
`out_of_range` with the path, such as `shot_match.gain.r`.

**`blur`** is the Blur palette (pp. 3454–3456): one set of settings that its three tabs show,
Blur, Sharpen and Mist (`mode`), each using a part of it; what one tab sets is kept, unused, in
another (the manual does not say; going from tab to tab and back so changes nothing). As it is
first, and as an old file without it reads:

```json
{"mode": "blur",
 "radius": {"r": 0.5, "g": 0.5, "b": 0.5}, "ratio": {"r": 0.5, "g": 0.5, "b": 0.5},
 "scaling": {"r": 0.25, "g": 0.25, "b": 0.25},
 "coring_softness": 0, "level": 0, "mix": 100,
 "linked": {"radius": true, "ratio": true, "scaling": true}}
```

| field | default | range | used by | what it is |
|---|---|---|---|---|
| `mode` | `blur` | `blur`, `sharpen`, `mist` | | the tab shown |
| `radius` `{r,g,b}` | 0.5 | 0…1 | all | 0.5 nothing; above, a Gaussian blur of `25 · t²` pixels (of a frame 1080 high), `t = (r − 0.5)/0.5`; below, an unsharp mask of a Gaussian of 1 pixel, `x + 3u · s/0.25 · w · D`, `u = (0.5 − r)/0.5`, the detail `D` being `x − blur` of both rounded to half floats (as the neighbourhood's texture keeps them), less 3 steps of half floats either way, so that a flat field or a slow gradient is not sharpened at all (no bands) |
| `ratio` `{r,g,b}` | 0.5 | 0…1 | all | H/V Ratio: the filter `2h` of itself across and `2(1 − h)` down |
| `scaling` `{r,g,b}` | 0.25 | 0…1 | `sharpen`, `mist` | `s` above, for a Radius below 0.5 (the Blur tab takes 0.25) |
| `level` | 0 | 0…1 | `sharpen` | `w` is 1 where the detail `max(abs(D))` of the channels sharpened is at least `0.2 · level`, and below it 0; at 0, 1 everywhere ("sharpen the entire image", p. 3455) |
| `coring_softness` | 0 | 0…1 | `sharpen` | `w` rises smoothly to 1 from `0.2 · (level − coring_softness)` (0 at least) up to the Level: it blends the border below the threshold, and does nothing at Level 0 |
| `mix` | 100 | 0…100 | `mist` | each channel mixed with a Gaussian of 12 pixels of the picture, `m + (y − m) · mix/100` |
| `linked.radius`, `.ratio`, `.scaling` | `true` | | | whether the three columns are ganged (p. 3454); it changes no picture |

The palette works on what the rest of the node made (after Soft Clip and Shot Match) and before
its key, so a qualifier, windows, the key coming in and Key Output Gain limit it as any setting of
the node (p. 3453), and a window draws nothing from outside it into its edge. The constants are
the engine's (the manual publishes none), kept in `compose/src/grade/blur.rs` to be set against
DaVinci. A node reads the pixels about each one (neighbourhoods, as Midtone Detail does) only
where a Radius is ever off 0.5 or, in `mist`, Mix ever below 100: one for each different
Radius and H/V Ratio of its channels (one when ganged), and one more for each H/V Ratio of Mist.
At rest in any tab, with any Scaling, Level, Coring Softness, gang or Mix that does nothing, it
is the node of before, to the bit, and makes no other shader; keyframes across 0.5 make none from
frame to frame. Set by `set_node` as any setting (`{"blur": {"radius": {"r": 0.3}}}`); out of
range is `out_of_range` with the path, such as `blur.radius.r`, and a `mode` not named, or a field
not of it, is `params`.

Every number setting above is a **parameter**: a number, or keyframes
`{"keys": [{"frame": 0, "value": 1.0, "interp": "linear"}, ...]}`. Frames rise strictly, are
within ±(2^53−1), and there is at least one key; every value is within the range. What a frame
counts (below, **frames of keys**) depends on the grade: of a clip of media, a frame of its
media; of a title, a colour or a still, a frame of the clip; of a timeline, a frame of the
timeline. Before the first key the value is the
first's, after the last the last's. `interp` says how the value goes to the next key: `"linear"`,
`"hold"` (a static keyframe, p. 3384) or `{"bezier": {"out": [t, dv], "in": [t, dv]}}`, a cubic
curve whose handles are each a share `t` (0…1) of the frames between the keys and a change of
value `dv` (any finite number): `out` from this key forward, `in` from the next key back
(`[0.33, 0]` for both eases out and in, p. 3385). `Param::value_at(frame)` evaluates it.

The `in` and the `out` of a **point of a curve** are parameters too, so that a curve changes its
shape through a clip (p. 3384): `[0.5, {"keys": [...]}]` is a point that goes up or down where it
is. A point that does not move is two numbers, as it always was, and a curve has the same points
at every frame. The points are checked to have their `in` rising where they do not move, and
else at every frame at which any number of a point of the curve has a key (`out_of_range` with
`curves.y.points` or `hsl.hue_vs_sat`). Between two keys each point goes its own way, and where
one would pass another there the engine holds it a millionth beyond it, so the curve that is
drawn has its points in their order at every frame. The paths of the two numbers of a point are
`curves.y.points.1.0` and `curves.y.points.1.1`, `hsl.hue_vs_sat.0.1`: the place of the point, then
0 for `in` or 1 for `out`.

The four ways of the Edit page to come to a key and leave it (Linear, Ease In, Ease Out, Ease In
and Out; pp. 1105 and 1117) are no kinds of key: they are handles (`crates/model/src/grade/ease.rs`).
A handle reaches over a third of the frames between its two keys. An ease is a handle that lies
flat at the key, `[1/3, 0]`: Ease In in the `in` of the key before, Ease Out in the `out` of the key
itself. The side that is not eased points straight at the other key, `out` `[1/3, rise/3]` and `in`
`[1/3, −rise/3]` with `rise` the value of the next key less that of this one, and a stretch whose
two handles are both those of the line is written `"linear"`. A stretch that holds is not eased.
The time of a curve is found by halving 64 times, and a client that draws a curve does its sums in
the same order: `crates/model/tests/data/param-values.json` holds settings with the values that the
engine finds at frames between their keys, and keys with what each ease makes of them, for a client
to check its copy against, to the last bit (`desktop/src/studio/keyframes/value.ts`).

**Frames of keys.** DaVinci ties the keys of the Color page to the source of a clip: a grade is
linked to "a default one on the first frame of the master clip" (p. 3383), and a copied grade's
keys are "placed at matching frames that correspond to the source timecode" (p. 3393); the
Keyframe Editor's ruler only "mirrors the record timecode" of the clip (p. 3382). So
(`crates/model/src/keyframes.rs`):

- A key of a **clip's grade**, or of its group's pre-clip and post-clip grades as they apply to
  that clip, is at a frame of the clip's **media**, numbered at the media's own rate from its
  first frame (0), the number of the picture: key `n` is the setting at the moment that picture
  `n` is shown. The picture shown at frame `f` of the timeline is the one read there:
  `k = f − start` (backward, `k = length − 1 − k`); `tick = in.ticks + floor(k · speed.num ·
  rate.den · scale / (speed.den · rate.num))` with `rate` the timeline's (`span::source_tick`);
  then `n = ceil((tick + 1) · m.num / (scale · m.den)) − 1`, the tick clamped to
  `0 … duration.ticks − 1`, `m` the media's rate and `scale` that of its duration
  (`span::media_frame`). Frames are of the media, not the timeline, so a key names a picture
  whatever the timeline's rate; a source of frames at changing times is numbered on the grid of
  its rate, as its picture is read.
- So an edit that changes which pictures a clip shows leaves every key on its picture: a trim of
  either end, `slip`, `slide` and `roll` keep the keys of the pictures still shown where they
  were (pictures newly shown before the first key or after the last hold it); `blade` gives both
  halves the grade, each with the keys of its pictures, and the two play as the clip did (a
  through edit runs "with continuous timecode", p. 804); a change of **speed** or **direction**
  keeps each key on its picture, which is shown sooner or later: at 2× the keys come twice as
  close on the timeline, played backward they come last first, and a picture shown on several
  frames (slower than the media) has one setting on them all. The speed dialog's Maintain
  Timing / Stretch Keyframes is for the keys of the Edit page's Composite, Transform and
  Cropping only (p. 1073).
- The keys of a clip's **transform** and **crop** count the same frames as the keys of its grade, and so stay
  on their pictures through the same edits; through a change of speed they come sooner or
  later with their pictures, which is what Stretch Keyframes does. (Maintain Timing, which
  would keep them at their frames of the timeline, is not offered.)
- A **title**, a **colour** and a **still** (one picture held) have no frames of their own: the
  keys of their grades, transforms and crops, and those of the style of a title (its `size`,
  `x` and `y`, and the lengths of its stroke, shadow and box), count the frames of the clip
  from its first (0).
  An edit that moves the head of such a clip (a `trim` of its start, with or without a ripple,
  a `roll`, a `slide`, a `blade`, and whatever else cuts it in two) moves its keys the other
  way by as many frames, with a `set_clip` (which carries the `source` of a title whose style
  has keys) and a `set_grade` in the same step, so that each key
  stays at its frame of the timeline, as the keys of media stay on their pictures. The basic
  operations do not: after a `trim_clip` alone, the keys are as far from the new head as they
  were from the old.
- The keys of a **timeline's grade** count the frames of the timeline; they are apart from those
  of clips (p. 3394).

**Keys copied to another clip** follow the Gallery's "Apply Grades Using" setting (pp. 3264,
3287), the edit's `keyframes`:

- `"source_timecode"` (Keyframes Aligning Source Timecode; the default where it is left out, as
  DaVinci places copied keys by source timecode, p. 3393): each key goes to the frame of the
  other clip's media at the same time from the start of the media (the frame of that rate that
  the key's time is in), so a grade copied to another clip of the same media keeps its keys on
  the same pictures. "If there is no source timecode overlap" (the stretches of media that the
  two clips show do not meet in time, or either clip has no media), the keys are aligned by
  start frames, as below.
- `"start_frame"` (Keyframes Aligning Start Frames): the frame at the start of the copied
  grade's clip goes to the frame at the start of the other clip, and every key keeps its time
  from it. A clip's start is the first picture of its media it shows, at its in point (shown
  last where it plays backward), or frame 0 of a title, a colour, a still or a timeline.
- Keys that come to one frame (from a higher rate to a lower) are one key there, the last. The
  grades of a group are of no one clip: copied to or from one, keys stay at their frames.
  `paste_node` and `paste_value` copy settings with their keys as they are. DaVinci's third
  choice, No Keyframes, takes the settings at the frame a still was saved at, and comes with
  stills.

### Operations

| op | fields | inverse |
|---|---|---|
| `add_node` | `grade`, `node` (empty `id` for the engine to make one), `index?`, `links?` | `remove_node` with `links` |
| `remove_node` | `grade`, `id`, `links?` | `add_node` with its links |
| `connect` | `grade`, `link` | `connect` of the link the input had, or `disconnect` |
| `disconnect` | `grade`, `to`, `kind`, `input` | `connect` |
| `set_node` | `grade`, `id`, `label?`, `enabled?`, `locked?`, `pos?` (`{x, y}` or `null`), `params?` | `set_node` with the values as they were |
| `set_keys` | `grade`, `id`, `path`, `param` (a number, or `{"keys": [...]}`) | `set_keys` of the setting as it was |
| `splice_keys` | `grade`, `id`, `path`, `at`, `remove`, `keys` | `splice_keys` of the keys taken away, or `set_keys` of the number |
| `set_grade` | `grade`, `value` (a grade, its nodes with ids) | `set_grade` of the grade as it was |
| `add_group` | `group` (empty `id` for `k` + `next_id`), `index?` | `remove_group` |
| `remove_group` | `id` (no clip in it) | `add_group` |
| `set_group` | `id`, `name?` | `set_group` |
| `set_clip_group` | `timeline`, `clip`, `group` (an id or `null`) | `set_clip_group` |

- `add_node` links each come from the node or go into it, and name it by its id as given (by
  `""` when it is given none, or by its `$name`); a link into an input that has one takes its
  place (p. 3319). Two links into one input, or one that does not touch the node, are
  `out_of_range` `links`. Its `done` has the id the engine gave, the `index`, and the links in
  order; its inverse is `remove_node` with `links` set to the links it took the place of.
- `remove_node` without `links` links what came into the node's first linked input of each kind
  into every input its output of that kind went into, as DaVinci links the nodes on either side
  of a deleted node (p. 3318). With `links`, those are put instead: each must go into an input the
  node fed, and not touch the node (`out_of_range` `links`). Its `done` always carries the
  `links` it put.
- `set_keys` and `splice_keys` change one setting of a node that takes keys, named by its
  `path` in the node's `params` as the errors name it: `primaries.lift.r`, `key.output.gain`,
  `windows.0.transform.pan`, `inputs.1.gain` of a Key Mixer; a place in a list is its number
  from 0. The settings that take keys, with their bounds, are listed by the engine
  (`crates/model/src/catalog.rs`, written out in `crates/model/tests/data/catalog.json`, where a
  place in a list is `*`). A path that is listed for no setting of the node's kind, or that leads
  to a palette that the node has not (no qualifier, no such window), is `missing` with `what`
  `setting`; a node that is locked is `node_locked`. `set_keys` puts a number or keys in the
  place of the setting, whole. `splice_keys` puts `keys` in the place of the `remove` keys from
  key `at` on, as `splice_lane` does with the points of a lane, so that a key is added, moved or
  taken away without the others being sent: `at + remove` beyond the keys that there are is
  `out_of_list`. A setting that is a number has no keys, and becomes the keys that are put: its
  `done` is then the `set_keys` of those keys, and its inverse the `set_keys` of the number. A
  setting keeps one key at least (`params`): `set_keys` of a number takes its keys away. What
  either makes is checked as any change of the node is (`out_of_range` with the path): values
  within the range, frames rising strictly, handles within their shares.
- `set_node` `params` is a patch of the node's `params`: each object in it is put into the
  object of that name, and any other value (a number, a `{"keys"}` parameter put where a number
  was, an array, a string, `null`) takes the place of the one there, whole. What it makes must
  be the params of the node's kind (`params`, with serde's message) within their ranges
  (`out_of_range` with the path, such as `primaries.saturation`); a mixer cannot lose inputs
  that links go into (`no_port`). Its `done` and inverse carry the values at the patch's paths
  as the engine writes them (`60` comes back as `60.0`). `params` of a node that is locked
  before and after the change are `node_locked`: a node is unlocked and set in one `set_node`
  (`"locked": false` with `params`), or set and locked, so the inverse of a change is never
  refused for the lock. `pos` left out leaves where the node lies; `null` gives it back to the
  editor's layout.
- Nodes of a grade put in whole (`set_grade`, `add_group`, a clip of `insert_clip`, `add_track`
  or `add_timeline`, a timeline's) have ids (`no_id`), unique in the grade (`taken` `node`), of
  which an `n…` id must be below `next_id` (`reserved`).

`$names` (see below) may be given to a node by `add_node` — its links name it by the same
`$name` — and to a group by `add_group`; later operations name them where they name a node, a
group or a clip's `group`.

### Edits

Each names a `grade` target as above; none needs `timeline`. They are worked out into the
operations above when applied, as the other edits are.

| edit | fields | behavior |
|---|---|---|
| `add_serial` | `grade`, `node` (a node with an RGB output, or `source`), `windows?` (`[window, ...]`, default none) | Add a corrector after it, taking what its RGB output fed (Add Serial, Option-S, p. 3318). With `windows`, the corrector has those Power Windows (see Power Windows) from the start, checked as `set_node` checks `params.windows`, in the one `add_node` that adds it: Add Serial Node + CPW, LPW, PPW and PCW (Option-C, -Q, -G and -B, p. 3187) are one edit and one step to undo. An invalid window refuses the edit as `set_node` would. |
| `add_serial_before` | `grade`, `node` (a corrector, or `output`) | Add a corrector before it, taking what came into it (Add Before Current, Shift-S). |
| `append_node` | `grade` | `add_serial_before` the output (Append Node, Option-K): the first node of an ungraded clip. |
| `add_parallel` | `grade`, `node` (a corrector) | Add a corrector taking what the node takes; if the node's picture goes only into a parallel mixer, the mixer gets one more input for it, else a new parallel mixer takes the node at input 0, the new corrector at input 1, and the node's place (Option-P, pp. 3334–3335). |
| `add_layer` | `grade`, `node` (a corrector) | As `add_parallel`, with a layer mixer; the new corrector is at the lowest input, on top (Option-L, p. 3336). |
| `add_outside` | `grade`, `node` (a corrector) | Add an Outside node after it (Add Outside Node, Option-O, pp. 3318, 3341–3342): a corrector with `key.input.invert: true`, taking what the node's RGB output fed, with the node's picture linked into its RGB input and the node's key into its key input, so that it works where the node does not. Done as one `add_node`. |
| `extract_node` | `grade`, `node` | Take the node out of the tree, bridged as by `remove_node`, and keep it unlinked (E, p. 3319). |
| `reset_node` | `grade`, `node` | Set the node as a new one of its kind, keeping its label, `enabled`, `locked`, `pos` and inputs (`node_locked` where it is locked). |
| `copy_grade` | `from`, `to: [target, ...]`, `preserve_nodes?` (0…10, default 0), `keyframes?` (`"source_timecode"`, the default, or `"start_frame"`), `keep_photo_node?` (default `false`; see The Photo tab) | `set_grade` each `to` to the grade `from`, ids kept (pp. 3286, 3290), its keys put on the frames of each `to` as `keyframes` says (above; kept nodes keep theirs). With `preserve_nodes` N (Copy Grade: Preserve number of nodes, p. 3285), a `to` of at least N nodes keeps its first N: they take the places of the first N nodes of the copy, whose links are kept, so "the first N nodes of a copied grade are ignored"; a node of the copy after them whose id one of them holds gets a new id. A `to` of fewer than N nodes gets the copy whole. Each kept node must be of the kind of the node of the copy it replaces, with as many inputs (`wrong_node` naming the kept node), and the copy must have N nodes (`out_of_range` `preserve_nodes`, as is N over 10). |
| `append_node_graph` | `from`, `to: [target, ...]`, `keyframes?` (as `copy_grade`) | Add the nodes of `from` after the end of each `to`, with new ids, their keys put on the frames of each `to` as `keyframes` says: what fed the output feeds what the source fed, and what fed the output of `from` feeds the output (Append Node Graph, p. 3290). `append_grade`, its old name, is read as it. |
| `collapse_group_grades` | `timeline`, `clips: [clip id, ...]` | For each clip, in a group (`ungrouped` if not): put the nodes of the group's pre-clip grade before the clip's nodes and those of its post-clip grade after them, chained as `append_node_graph` chains (the picture goes through them in the order of p. 3330, keyframes at their frames), with new ids for the group's nodes, the clip's keeping theirs; then `set_clip_group` it to `null`. The group keeps its grades and other clips (Collapse Group Grades, pp. 3306–3307). A group grade without nodes adds none; one that is not complete is copied as it is, leaving the clip's grade not complete. The timeline grade is not touched. Done as `set_grade` (when there are nodes to add) and `set_clip_group`. |
| `paste_value` | `from`, `from_node`, `to`, `to_node`, `param` | Set one field of `params`, by its path with dots (`primaries.saturation`, `primaries.lift`), to its value in the other node (Paste Value, p. 3286). A path that either node lacks is `out_of_range` `param`. |
| `paste_node` | `from`, `from_node`, `to`, `to_node` | Set the `params` of `to_node` to those of `from_node`, of the same kind (p. 3320). |

A wrong node for an edit is `wrong_node`; an empty `to` is `out_of_range` `to`, empty `clips`
`out_of_range` `clips`.

### Refusals of grades

| reason | fields | meaning |
|---|---|---|
| `no_port` | `node`, `kind`, `input` (`null` for an output) | a link from an output, or into an input, that the node or end does not have |
| `input_taken` | `node`, `kind`, `input` | two links into one input |
| `loop` | `node` | the links would go round in a loop through `node` |
| `grouped` | `group`, `clip` | `remove_group` of a group that clip `clip` is in |
| `ungrouped` | `clip` | `collapse_group_grades` of a clip that is in no group |
| `params` | `node`, `why` | `set_node` params that are not those of the node's kind |
| `wrong_node` | `node`, `kind` (the node's kind, `source` or `output`) | an edit that cannot be done to or about that node; of a composition, the node that a `center` is to follow is no `tracker` (see Compositions, Following a Tracker) |
| `node_locked` | `node` | the `params` of a locked node set, by `set_node` or an edit that sets them (Lock Node, p. 3382). Not `locked`, which is the refusal of a locked track (`track`) |

`missing` also names `group`, `node` and `link`; `taken` `node` and `group`; `out_of_range` also
`label`, `inputs`, `links`, `lut`, `param`, `to`, `clips`, `preserve_nodes`, `pos` and the paths
of corrector settings. Of the grade of a photo, `out_of_range` names `photo_keys`,
`photo_tracking` and `photo_node_place`, and of any other grade `photo_node` (see Photos, The
Photo tab).

**The default node 01.** A clip new to DaVinci's Color page has one ungraded corrector, 01
(pp. 3309, 3312); a new grade of the engine has no node, which colours the picture as that one
does. An editor may show a grade without nodes, whose source feeds its output, with a node 01 of
the id `n` + `next_id`, and make it with the first change to it, in the transaction of the
change: `add_serial` after `source` first (in a grade without nodes the engine gives exactly that
id, as it passes over only the ids that the grade holds), then the change naming that id. Undone,
the grade has no node again. A change that leaves the node as it is (taking it away, resetting
it) sends nothing; a whole grade put in place (Reset All Grades and Nodes, Ctrl+Home, which
gives back the grade without nodes) is sent as it is.

### Grades in the picture

The timeline monitor and an export draw the grades alike (one code path, `grading.rs`): each
layer of a clip is graded by its group's pre-clip grade, its own grade and its group's post-clip
grade, in that order, after its picture is decoded and before it is moved, scaled and laid on
the canvas with its opacity; the timeline's grade is done over the canvas once every layer is on
it; the subtitles of the monitor are drawn over that, ungraded (p. 3330). An export burns no
subtitles in. A grade that is not complete, or has no node, changes nothing. A layer is cut by
its clip's `crop` in its own picture, before it is moved and scaled (of media, the picture as it
is fitted to the frame of the timeline; of a title or a colour, that frame): each cut edge fades
inward over `softness` of that picture's height, an edge that is not cut does not, and what is
cut away shows the layers below. A layer whose clip's `composite` is not `normal` is laid by that
mode over the picture of the layers below it, as a Layer Mixer lays one input over another (its
own grade done first, its opacity scaling what the mode does, luma by the weights of the
timeline's space), under the timeline's grade; where no layer is below it, it is laid as it is.

A layer of a clip whose `retime_process` is `frame_blend` is, at a frame whose place in the
media lies between two pictures, made of two: the picture that the frame shows alone and the
one after it in the media (the last picture of the media has none after it, and is shown
alone), mixed `(1 − w)` to `w`. The place is counted exactly, in frames of the media from the
picture that the clip begins in, and `w` is its fraction: 1/2 at every second frame of a clip
at half its speed, where media and timeline have one rate. The two are mixed as the media has
them, in the codes of the file with their gamma (Y'CbCr, or the R'G'B' of a still format; with
alpha, premultiplied), before they are made R'G'B': so before the input transform of colour
management, the grades, the crop and the transform, which are all done once, to the mixed
picture, as they are to one. (A dissolve mixes later, on the canvas: its two pictures are of
two clips, each graded by its own grade first. The two pictures of a retime are of one source,
coded and graded alike, and what is mixed is what the rest of the pipeline takes for the
picture of the source.) The frame of keys is that of the picture read for the frame, the one
that `nearest` shows. The monitor, an export,
a still, the scopes and a thumbnail show the mixed picture alike; the tracker reads the
pictures of the media one by one, since a track is kept for each frame of the source. The
second picture is read ahead and kept with the first; while scrubbing the first is shown
alone, and so it is until the second is read, the frame then not being `exact`. The ticks of a place are rounded down,
so the picture read for a frame may be the one before the picture that the place has come to
exactly (see `crates/model/src/span.rs`); the frame then shows that next picture, alone.

A layer of a clip whose `retime_process` is `optical_flow` is made of the same two pictures at
the same frames, read, kept and mixed by the same `w` as of `frame_blend`, and as the media has
them; but each is first moved along the motion between the two (`crates/compose/src/flow.rs`).
The motion is found on the card, by Dense Inverse Search (Kroeger et al., ECCV 2016) over a
pyramid of the luma of the two, both ways: how far each point of the first moves to be in the
second, and each point of the second to be in the first. Pictures up to 2K are searched at
their own size and larger ones halved until they are no larger, from a coarsest level 32 to 63
pixels long; each level is searched in patches of 8 × 8 of its pixels, every 4 pixels, each
patch and the other picture taken less their means, so that a change of brightness alone moves
nothing. A point of the frame is shown from the point of the first picture that the motion
brings there `w` of the way, and from that of the second that it brings there `1 − w` of the
way back; each counts by its share of the mix times how far the motion back from where it
goes ends where it began, and a point that comes from beyond the edges of a picture counts for
nothing. Where neither counts, as where something is uncovered or hidden between the two, the
two are mixed there as `frame_blend` mixes them. The motion between two pictures is found once
and kept for the frames that lie between the same two, as those of a clip at a quarter of its
speed, for the last few pairs that are shown. The monitor, an export, a still, the scopes and
a thumbnail show the picture so made alike; nothing of the motion is read back from the card.

- **What is graded**: every clip of a track of picture, titles and colours as much as media (the
  model lets any clip carry a grade; DaVinci grades a Text+ title "like any other clip", p. 1047).
  The colour that a dip transition goes through is no clip and has no clip grade; the timeline
  grade is over it.
- **Frames of keys**: a layer of a clip of media is graded at the frame of its media whose
  picture it shows (Frames of keys, above), worked out from the same place in the media that
  the picture is read at, so the picture and its grade are always of one frame, in the monitor
  and in an export alike, at any trim, slip, speed or direction, and within a transition, where
  a clip is seen beyond its ends. A title, a colour or a still is graded at the frame of the
  clip from its first. The timeline's grade is at the frame of the timeline.
- **Cost**: a grade is made into code once, when it changes (any of its settings, or the card);
  each frame takes only its parameters at that frame, so playing keyframes or dragging a setting
  compiles nothing, and a change of grades alone does not start the read-ahead again.
- **A new shape of a grade** (a node added, removed, enabled or linked otherwise; a LUT of
  another shape) is compiled on threads of the engine's own, a tenth of a second to a few
  seconds, while the timeline monitor goes on: until it is made, a layer is drawn with its
  grade as the frame before drew it, or ungraded where the layer at its place before was other
  media, and the timeline grade (and the output transform) as before. The monitor draws the
  frame again once it is made, playing or still. `transport.frame_digest` and
  `scopes.statistics` of the timeline monitor measure the frame drawn with the grade as it is
  (they wait for it); an export always waits for its grades.
- **LUTs**: a corrector's `lut` that is an absolute path is read there; another is looked for in
  the folder of the project, then in the library of LUTs: the folders that the environment
  variable `COLUMBINA_LUTS` of the engine lists (absolute paths, separated as `PATH` is: `;` on
  Windows), or, where it is not set, `luts` in `COLUMBINA_HOME`, else in `.columbina` in the
  user's home. Only `.cube` is read; a cube is read between its points trilinearly (DaVinci's
  default, p. 152). A LUT is read again when the grade that names it changes; one that could not
  be read is looked for again at every change of the project.
- **Missing LUTs**: a LUT that cannot be read (no such file, not a `.cube`, a file that does not
  parse) leaves its node as though it named none, and is told as DaVinci marks it (p. 3413):
  `missing_luts: [{"name": "looks/film.cube", "message": "there is no LUT looks/film.cube in the
  folder of the project or in the library"}]`, by name, once each, of every grade of the timeline
  (its clips' on tracks of picture, their groups', its own), and of the project's Input, Output
  and Color Viewer LUTs (What colour management does to the picture), in the **timeline state**
  (left out where there is none, so a state without it has none missing; told again as soon as
  a change of the project's colour, made on a thread of its own, finds or loses one) and in each
  `render.progress` of an export of that timeline (left out likewise). The view of the timeline
  monitor also shows it, as "an overlay at the bottom right of the screen indicating the name of
  the LUT if a single LUT is missing, or an indicator that multiple LUTs are missing": the
  engine writes `Missing LUT: <name>` or `Multiple LUTs missing` (DaVinci's words, in English)
  into the picture that it hands the view, after the Color Viewer LUT, white letters outlined in
  black on a black plate, 2.8% of the frame high, 2.5% of its height from its lower right corner
  (a white of 0.9 in SDR; of PQ 0.58 and of HLG 0.75, about 203 nits); the page cannot draw over
  the native view. The scopes, `view.sample`, a still grabbed and an export see the picture
  without it. Words that do not fit on the frame are not written.
- **Highlight**: the timeline state has `highlight: {"mode", "grade", "node"}` while a Highlight
  mode is on (`viewer.highlight`, in Comparisons in the viewer), and none while it is off.
- **The Fusion view**: the timeline state has `fusion: {"clip", "node"?, "shown", "canvas",
  "size"?, "picture"?}` while the monitor shows the picture of a node of the composition of a
  clip in place of its frame (`viewer.fusion`, The Fusion view in Comparisons in the viewer),
  and none while it shows its frame. No grade is seen in that view.
- **Bypass Color**: the timeline state has `bypass: true` while the monitor shows its picture
  without its grades (`viewer.bypass`, in Comparisons in the viewer), and none while it shows them.
- **Live Preview**: the timeline state has `preview: {"grade", "node", "lut", "frame"?}` while a
  LUT is previewed on a node (`viewer.preview`), and none while none is; `viewer_lut: false`
  while the view leaves the Color Viewer LUT out (`viewer.lut`), and none while it shows it
  (see Live Preview and the Color Viewer LUT).
- **Colour being made**: the timeline state has `color_pending: true` while a change of the
  project's colour management (its settings, or the colour of media) is being made on a thread
  of the engine's own, the monitor showing the colour it had until then, and none once the new
  one is shown (told at once both ways; up to a second and a half for an ODT of ACES 2.0; see
  What colour management does to the picture). `color_error: "<OCIO's message>"` where the
  colour management that the project asks for could not be made: the monitor goes on showing
  the colour it had, and the change is not tried again until the project's colour changes
  again; none where it was made.

### Generate LUT

`grade.export_lut` bakes a grade into a 3D LUT and writes it as a `.cube`, as Generate LUT of
DaVinci Resolve does from a clip's thumbnail (Generate 3D LUT (17/33/65 Point Cube), pp.
3413–3414). It answers once the file is written, and changes neither the project nor its
history; a headless engine has it too.

```json
{"grade":{"level":"clip","timeline":"t1","clip":"c3"},"size":33,"path":"looks/day.cube"}
```

- **`grade`** is any grade (`clip`, `pre_clip`, `post_clip`, `timeline`); **`node`**, where
  given, a corrector of it baked alone (between the source and the output, whether or not it is
  on). **`size`** is the points on an edge: 17, 33 or 65. **`frame`** is where its keys are
  read: a frame of the timeline for a clip's grade (turned into the frame of its keys as the
  monitor does; the clip's first frame where left out) and for a timeline's (0), the frame of
  its own keys for a group's (0).
- **What is baked** (p. 3413: Primaries and Custom Curves adjustments "mathematically combined",
  nodes with Qualifiers, Windows or filtering "completely ignored"): what the grade does to each
  colour on its own, by the engine's reference of the grades on the processor: the Primaries
  in both modes (wheels and Log), Contrast and Pivot as the project's S-curve setting says,
  Temperature, Tint, Color Boost, Shadows and Highlights, the custom and HSL curves, Soft Clip,
  Shot Match, and the LUT of a node (between its points as the project's
  `lut_interpolation` says), through each node's key settings and the mixers as the grade links
  them, with the luma of the timeline space. A node that reads the pixels about each one
  (Midtone Detail other than 0) is left out whole, as though it were off, and named in
  `ignored` (`{"node": "n2", "why": "midtone_detail"}`); asked for alone, it is refused.
  A node with a qualifier is left out so too (`"why": "qualifier"`), and one whose Blur palette
  changes the picture at some frame (`"why": "blur"`: a Radius ever off 0.50, or Mist with a Mix
  ever below 100), named after `qualifier`, `windows` and `midtone_detail` where several apply;
  a Blur palette at rest in any mode is baked as the rest of its node. The node of the Photo tab
  of a photo is left out so where Highlights, Shadows, Texture or Clarity is not 0, or Dehaze is
  above 0 (`"why": "photo_detail"`); with only its other sliders moved it is baked, alone too. The project's Input, Output
  and Viewer LUTs and the transforms of colour management are not of the grade, and are not
  baked.
- **The cube**: a `TITLE`, `LUT_3D_SIZE` and `size`³ rows, red fastest (Adobe's form, as
  `crates/lut` writes it, every value the shortest decimal that reads back as the same float);
  over 0–1 of the timeline space, its values as the grade gives them (beyond 0–1 too). A point
  of it is the grade's at that colour, to the float; between the points it is as near as a cube
  of its size is (the test: within 2e-2, 8e-3 and 4e-3 of a contrast, lift and saturation for
  17, 33 and 65).
- **`path`**: a name relative to the folder of the project, of plain names (no `..`, root,
  drive or `:`; through no link or junction; not in `cache`), its folders there already: the
  folder of LUTs of the project, so that `luts.list` lists it and a corrector's `lut` may name it
  by that name. Or an absolute path, which the user chose (a dialog of the desktop), as
  `render.start` takes one: its folder there already and not in the project's cache, and no
  file of the media of the project or its proxy. Either ends in `.cube` (any case). It is
  written beside its place and then moved there, so that nothing reads half of it; a file there
  is replaced only with `replace: true`, and only a file.
- **Answer**: `path` (the file, absolute), `name` (what a corrector's `lut` names it by: relative
  to the root of LUTs it lies in, with `/`, else the path), `size`, `nodes` (those baked, in the
  order of the grade) and `ignored`.
- **Refused** with `-32602` and `data.reason`: `size` (not 17, 33 or 65), `path` (with
  `message`), `missing` (with `timeline`, `clip`, `group` or `node`: no such grade or node),
  `not_a_corrector` (`node` is a mixer), `cannot_bake` (`node`, `why`). With `-32001`:
  `missing_luts` (`missing_luts: [{"name", "message"}]`: a LUT of a node that is baked cannot be
  read, so the cube would not be the grade), `exists` (`path`, without `replace`), `source`
  (`path`, `media`), `write` (`path`, `message`). `-32002`, where the luma of the timeline space
  cannot be found. Nothing is written when it is refused.

## Compositions

A clip of a track of picture may have a composition, `fusion`: the graph of nodes that makes
its picture, as the Fusion page of DaVinci Resolve builds one for a clip (Reference Manual 20,
pp. 1211–1274; `crates/model/src/fusion.rs`). A clip of media, a title, a colour and a still
take one; a clip of sound takes none (`wrong_track`, `what` `fusion`). The field is written
only on a clip that has one: a clip without it is written as it always was, and a project
without compositions is read and written to the byte as before. `set_fusion` gives a clip one,
puts another in its place, or takes it away.

What comes out of the composition is taken for the source of the clip: it is made before the
clip's stabilizer (The stabilizer), its grade and its `transform`, `crop`, `composite` and
opacity, which are done to it as they are to a source ("MediaOut's alpha returns to the Edit
page", p. 1266). The pictures
of a composition are of the size of the source of its clip (p. 1265): of media, its picture as
it is shown upright (a picture turned a quarter has its width for its height); of a title or a
colour, the picture of the timeline.

```json
{"nodes": [
  {"id": "MediaIn1", "kind": "media_in", "label": "", "pass_through": false, "pos": null, "params": {}},
  {"id": "MediaOut1", "kind": "media_out", "label": "", "pass_through": false, "pos": null, "params": {}}],
 "links": [{"from": "MediaIn1", "to": "MediaOut1", "input": "input"}]}
```

is the composition that DaVinci gives a clip when the Fusion page is first opened on it
(p. 1265), which shows the clip as it is. The engine gives a clip none of its own accord: a
client sends this one with `set_fusion` (the model's `Composition::default()`).

**Nodes.** A node is `{id, kind, label, pass_through, pos, params}`. `id` is unique within its
composition (not in the project: a clip that is cut in two or copied keeps the ids of its
nodes), has no `.` in it (`out_of_range` `fusion_id`: a dot ends it in the path of a setting),
and is `n` + `next_id` where the engine makes it. `label` is at most 100 characters; `pos` is
`{x, y}` or `null`, where the node lies in the node editor, as a node of a grade has it (see
Grades). `pass_through` is Fusion's Pass Through (Ctrl-P): a node that is passed through hands
on the picture of its **first** input as it is (a `merge` its `background`, a `transform`, a
`blur`, a `mosaic`, a `delta_keyer`, a `tracker` and a `planar_tracker` their `input`, a mask
node the mask that comes into it), and one that has no such input, a `media_in`, a
`background` or a `text_plus`, then gives no picture: the effect mask of a node is not a picture
that it hands on, and neither are the mattes of a `delta_keyer` nor the `foreground` of a
`tracker` or of a `planar_tracker`. The engine always writes `pass_through` and `pos`, and reads a node without
them as `false` and `null`. A composition has at most 256 nodes (`out_of_range`
`fusion_nodes`).

| kind | inputs, the first first | output | `params` |
|---|---|---|---|
| `media_in` | — | yes | `{}`: the picture of the clip's own source at the frame, as a clip without a composition shows it (along its speed points, of two pictures where its `retime_process` is `frame_blend` or `optical_flow`; not stabilized: the stabilizer of the clip is done to what comes out of the composition, see The stabilizer). A composition may have several: they are the same picture; it need not have one |
| `media_out` | `input` | — | `{}`: the picture that goes back to the timeline. A composition has **exactly one** (`one_media_out`). Where its input is not linked the clip is transparent |
| `merge` | `background`, `foreground`, `mask` | yes | the foreground laid over the background, below |
| `transform` | `input`, `mask` | yes | its picture moved, made larger or smaller, turned and flipped, below |
| `background` | `mask` | yes | `{"color": {"r", "g", "b", "a"}}`: one colour over the whole picture (the Solid type; no gradients), each channel from 0 to 1 and not premultiplied by `a`; opaque black at first |
| `rectangle` | `mask` | yes | the mask of a rectangle, below (Masks) |
| `ellipse` | `mask` | yes | the mask of an ellipse, below (Masks) |
| `polygon` | `mask` | yes | the mask of a polygon of straight sides, below (Masks) |
| `blur` | `input`, `mask` | yes | its picture blurred, below (Blur and Mosaic) |
| `mosaic` | `input`, `mask` | yes | its picture laid out in cells of one colour each, below (Blur and Mosaic) |
| `delta_keyer` | `input`, `garbage_matte`, `solid_matte`, `mask` | yes | its picture keyed, the screen that it was shot against made transparent, below (The Delta Keyer) |
| `tracker` | `input`, `foreground`, `mask` | yes | the picture that was tracked (`input`) held still, or the `foreground` made to follow it, by the paths of its patterns, below (The Tracker) |
| `planar_tracker` | `input`, `foreground`, `mask` | yes | the plane that was tracked in its picture (`input`) held still, or the `foreground` laid on it, by the homographies of its path, below (The Planar Tracker) |
| `text_plus` | `mask` | yes | Text+: lines of text in a font, laid out about a place, written on, moved unit by unit and character by character, and shaded by a fill, an outline and a border, over a transparent picture of the size of the composition, below (Text+) |

An input that is not linked gives no picture: a transparent one of the size of the
composition; but a `mask` that is not linked is **no mask** (Masks, below), and a
`garbage_matte` or a `solid_matte` that is not linked is no matte (The Delta Keyer, below).
A `kind` or an `input` that is not listed cannot be read.

**Links.** A link `{from, to, input}` goes from the output of node `from` into the input
`input` of node `to`. An output may feed any number of inputs; an input takes at most one link
(`input_linked`); a link into an input that its node has not is `no_input`, and one from a
`media_out`, which has no output, `no_output`; a node that is not there is `missing` `node`.
Links never make a loop (`loop`), through a `mask` neither. Links have no types: any output
may go into any input. **Links are kept in one order**, by `to` (compared as strings, byte by
byte) and then by the name of `input` (so `background`, `foreground`, `garbage_matte`, `input`,
`mask`, `solid_matte`); the
engine sorts the links of every composition it is given and of every project it reads, and a
client copy must keep them so to stay equal to the engine's.

**Coordinates.** The settings of the nodes are in Fusion's own units, so that a number is what
DaVinci shows for it and what a tracker gives: a place `center: {x, y}` is a share of the
width and of the height of the picture from its **lower left** corner, `x` to the right and
`y` **up**, so that the middle is `{0.5, 0.5}`; `size` is a factor, 1 as it is; `angle` is in
degrees, **counter-clockwise**. (A clip's `transform` counts from the middle, `y` down and
clockwise: the two are not the same.) A `center` may also follow what a `tracker` publishes,
`center: {x, y, follow}` (Following a Tracker, below); one that follows nothing is written
`{x, y}`, as it always was.

`params` of a `merge` (pp. 2162–2170; the mathematics is `crates/compose/src/merge.rs`, whose
settings these are, by the same names):

| field | default | range |
|---|---|---|
| `apply` | `normal` | Apply Mode: one of the composite modes of a Layer Mixer (see Grades: `normal`, `add`, `multiply`, `screen`, `overlay`, ...); it takes no keys |
| `operator` | `over` | Operator: `over` alone; it takes no keys |
| `subtractive_additive` | 1 (Additive) | 0…1; read in the Normal mode alone |
| `alpha_gain` | 1 | 0…1 |
| `burn_in` | 0 | 0…1 |
| `blend` | 1 | 0…1 |
| `center.x`, `center.y` | 0.5 | −15.5…16.5: where the middle of the foreground is in the background (p. 2164) |
| `size` | 1 | 0…16: how many times as large the foreground is made, about its middle; 0 leaves nothing of it |
| `angle` | 0 | −3600…3600 |

`params` of a `transform` (Fusion's Transform, its daily controls): `center.x`, `center.y`,
`size` and `angle` as above, of its picture, and the flags `flip_horizontal` and
`flip_vertical` (`false` at first), which take no keys. The picture that comes out of a
`merge` is of the size of its background, and that of a `transform` of the size that came in.

Each of these numbers is a number or `{"keys": [...]}`, as a setting of a grade is (see
Grades), and is refused out of its range as `out_of_range` with `what` the kind and the path:
`merge.blend`, `merge.center.x`, `transform.size`, `background.color.a`, `ellipse.soft_edge`,
`blur.size.x`, `mosaic.frequency`, `delta_keyer.gain`, `text_plus.outline.thickness`.
The ranges are the engine's own (the manual gives none but that of a Corner Radius); they are
listed with the defaults and the units under `fusion_merge`, `fusion_transform`,
`fusion_background`, `fusion_rectangle`, `fusion_ellipse`, `fusion_polygon`, `fusion_blur`,
`fusion_mosaic`, `fusion_delta_keyer` and `fusion_text_plus` in
`crates/model/tests/data/catalog.json` (page and
palette `fusion`; an angle is in `degrees_counterclockwise`, a Blur Size and the lengths of a
keyer in `pixels1080`, pixels of a picture 1080 high, an offset of a mosaic in `pixels`,
pixels of the picture of the composition, and the size, the offsets and the reach of the border
of a Text+ in `heights` of the picture). A `tracker` and a `planar_tracker` have no entry
there: none of their numbers takes keys. Every field
of the `params` of a node is written, and all of them must be there where a node is given whole
(`add_fusion_node`, `set_fusion`), but those of a `text_plus`, any of which may be left out
(Text+, below).

**Masks.** A `rectangle`, an `ellipse` and a `polygon` each make a mask (Reference Manual 20,
Chapter 108, pp. 2386–2426): 1 where the shape is and 0 where it is not. Their settings are
those of the mathematics of the masks (`crates/compose/src/mask.rs`, which says what each makes
of a pixel), by the same names, in the same units, within the same ranges and with the same
values at first. Every mask has these controls:

| field | default | range |
|---|---|---|
| `level` | 1 | 0…1: what the mask is multiplied by |
| `soft_edge` | 0 | 0…1, in widths of the picture: how wide the ramp across the edge is; 0 is a crisp edge |
| `border_width` | 0 | −1…1, in widths of the picture: solid, it is added to the shape, half of it on each side of the edge, or taken from it below 0; not solid, it is the line that is drawn |
| `invert` | `false` | the mask is 1 where the shape is not; it takes no keys |
| `solid` | `true` | the shape is filled; without it only its border is drawn; it takes no keys |
| `paint_mode` | `merge` | how the mask is combined with the one that comes into its `mask`: `merge` (`i + m · (1 − i)`), `add` (`min(i + m, 1)`) or `subtract` (`max(i − m, 0)`), `m` this mask and `i` the incoming one; it takes no keys, and is read only where a mask comes in |

and its shape:

| kind | field | default | range |
|---|---|---|---|
| all three | `center.x`, `center.y` | 0.5 | −10…10: its middle, and of a `polygon` the place that its points are counted from |
| `rectangle` | `width` | 0.5 | 0…10, in widths of the picture |
| `rectangle` | `height` | 0.5 | 0…10, in **heights** of the picture: `width` 1 and `height` 1 are the whole picture |
| `rectangle` | `corner_radius` | 0 | 0…1: from sharp corners to the short sides as half circles |
| `ellipse` | `width`, `height` | 0.5 | 0…10, **both in widths** of the picture: alike, they are a circle in a picture of any shape |
| `rectangle`, `ellipse`, `polygon` | `angle` | 0 | −36000…36000, degrees counter-clockwise, about `center` |
| `polygon` | `size` | 1 | 0…10: what its points are multiplied by |
| `polygon` | `points` | `[]` | a list of `{x, y}`, each from `center`, `x` to the right and `y` **up**, both in widths of the picture, each −16…16 (`polygon.points.x`, `polygon.points.y`); at most 128 points (`out_of_range` `polygon.points`); fewer than three are a mask of nothing |
| `polygon` | `fill` | `alternate` | Fill Method: `alternate` (even-odd: a hole where the outline lies over itself) or `non_zero_winding`; it takes no keys |

The `x` and the `y` of a point of a `polygon` each take keys on their own, as those of a point
of a Polygon window do (see Grades); the list of points is set whole, by `set_fusion_node`
with `params` `{"points": [...]}` (a list is put in place of a list, whole), so that a polygon
has as many points at every frame. Its sides are straight: the Bezier handles of Fusion's
polyline are not kept.

A mask is a picture, so that a link need have no type (ours: Fusion keeps a mask as a picture
of one channel):

- What comes out of a mask node is **white premultiplied by the mask**: R, G, B and A are all
  the value of the mask. It may be linked into any input, as the foreground of a `merge`.
- A `mask` input reads the **alpha** of the picture that is linked to it, whatever made it: a
  mask node, or the picture of a clip with an alpha of its own.
- A `mask` that is not linked, or whose link brings no picture (it comes from a node that is
  passed through and has nothing to hand on), is no mask: the node is not limited.

What a mask does to the node whose `mask` it comes into:

- a `transform`, a `blur`, a `mosaic`, a `delta_keyer`, a `tracker`, a `planar_tracker` and a
  `merge`, which have a
  picture to hand on (`input`; of a `merge`, `background`): where the mask is 1 the result is
  the node's own, where it is 0
  it is the picture of that first input as it came in (transparent where that is not linked),
  and between them the two are mixed by the value of the mask, channel by channel:
  `first + (own − first) · mask` (a `mosaic` with `whole_cells_only` reads its mask cell by
  cell: Blur and Mosaic, below);
- a `background` and a `text_plus`, which make their pictures of nothing: the picture
  multiplied by the mask, all four channels;
- a mask node: the mask that comes in is combined with its own by its `paint_mode`. With
  nothing coming in the mask is its own, whatever the mode.

A node that is read through a `mask` alone is one that the picture depends on.

**Blur and Mosaic.** A `blur` is Fusion's Blur node (Reference Manual 20, Chapter 93,
pp. 2059–2061), with its daily controls; of its filters the Gaussian and the Box are kept, and
it has no Clipping Mode: a picture is blurred within its own size, the pixels beyond its edges
being those at its edges. The pictures are premultiplied, so the alpha is blurred with the
colour. Its `params`:

| field | default | range |
|---|---|---|
| `filter` | `gaussian` | Filter: `gaussian` or `box`; it takes no keys |
| `lock_xy` | `true` | Lock X/Y: the blur across and the blur down are both `size.x`; `size.y` is kept, checked and not read; it takes no keys |
| `size.x`, `size.y` | 5 | 0…500: the Blur Size across and down. **Unit (the engine's own; the manual gives none):** that of the filters of the Color page (Grades, `blur`), so that a number is the same blur on either page: of a `gaussian` a standard deviation and of a `box` a radius (the mean of the pixels whose middles are within it), in pixels of a picture **1080 pixels high**. In a picture of another height it is as many pixels as that height is of 1080 (5 is 5 pixels of a picture 1080 high, 10 of one 2160 high): the same share of the picture. 0 across and down blurs nothing |
| `blend` | 1 | 0…1: from the picture as it came in to the blurred picture |

What comes out is `input + (blurred − input) · blend · mask`, of each of R, G, B and A
premultiplied, `mask` being 1 where the node has no effect mask.

A `mosaic` is the Mosaic Blur of Resolve FX (p. 3465) as a node (Fusion has none of its own):
the picture is laid out in a grid of cells and each cell is shown in one colour, the mean of
the picture under it (of R, G, B and A premultiplied). Its settings are those of the
mathematics of the mosaic (`crates/compose/src/mosaic.rs`, which says where the grid lies and
what each makes of a pixel), by the same names, in the same units, within the same ranges and
with the same values at first. Its `params`:

| field | default | range |
|---|---|---|
| `frequency` | 32 | 1…16384: Pixel Frequency, how many cells lie across the width of the picture; a cell is never less than a pixel |
| `aspect` | 1 | 0.0625…16: how many times as wide as high a cell is |
| `offset.x`, `offset.y` | 0 | −16384…16384: how far the grid is moved, to the right and **down**, in pixels of the picture of the composition (an offset of the size of a cell puts the grid where it was) |
| `whole_cells_only` | `false` | Whole Cells Only: a cell is shown only where the effect mask is 1 at every pixel of it, and every other cell is the picture as it came in; without a mask it changes nothing; it takes no keys |

The grid is anchored at the middle of the picture: with no offset a side of cells lies on the
middle across and down. The cells are squares, or rectangles by `aspect`: there is no Cell
Shape. The effect mask is the key of the mosaic: each pixel is `input + (cell − input) · mask`,
`cell` the colour of its cell, which is the mean of all of the cell, what the mask does not
cover too. Without a mask every cell is shown.

**The Delta Keyer.** A `delta_keyer` is Fusion's keyer of green and blue screens (Reference
Manual 20, pp. 2440–2448, and its use pp. 1664–1668), with the controls of its Key, Matte and
Fringe tabs. Its settings are those of the mathematics of the keyer
(`crates/compose/src/keyer.rs`, which gives the formulas and says what each makes of a pixel),
by the same names, in the same units, within the same ranges and with the same values at
first. The manual publishes neither the formulas nor the ranges nor the defaults: they are the
engine's own. The tabs of the advanced tier (Pre Matte, Tuning, the shape and the colour of
the fringe) are not kept. Its `params`, all of which are written:

| field | default | range |
|---|---|---|
| `screen.r`, `screen.g`, `screen.b` | 0, 1, 0 | 0…65504 each: Background Color, the colour of the screen, picked from the picture. One channel is to be above the other two by 0.0001 (`out_of_range` `delta_keyer.screen`): any colour that has one will do, a blue or a red screen too |
| `gain` | 1 | 0…10: Gain; more of it makes more of what is of the screen colour transparent, and 0 keys nothing |
| `balance` | 0.5 | 0…1: Balance, in what shares the two channels that are not the screen's are compared with it, from the lesser of them to the greater |
| `pre_blur` | 0 | 0…100: Pre-Blur, the standard deviation of the Gaussian that the picture is blurred by before it is keyed, in pixels of a picture **1080 pixels high**, as a Blur Size is. The colours that come out are not blurred |
| `low`, `high` | 0, 1 | 0…1 each: the lower and the upper Threshold; a matte at or below `low` is made transparent, one at or above `high` solid, and the levels between them keep their places. `low` is to be at most `high` (`out_of_range` `delta_keyer.low`) |
| `erode_dilate` | 0 | −100…100: Erode/Dilate, the radius of the box that the matte is eroded over, below 0, or dilated over, above 0, in pixels of a picture 1080 pixels high |
| `matte_blur` | 0 | 0…100: Matte Blur, the standard deviation of the Gaussian that the matte is blurred by, in pixels of a picture 1080 pixels high |
| `clean_foreground` | 0 | 0…1: Clean Foreground, how much the holes of what is solid are filled |
| `clean_background` | 0 | 0…1: Clean Background, how much the specks of what is transparent are taken away |
| `replace` | `soft_color` | Replace Mode, what fills the part of a pixel that the key took away and the matte gave back: `none`, `source` (the colour of the picture itself), `hard_color` (the Replace Color) or `soft_color` (the Replace Color, by how much of the colour of the screen was taken away); it takes no keys |
| `replace_color.r`, `replace_color.g`, `replace_color.b` | 0.5 each | 0…65504 each: Replace Color |
| `garbage_invert` | `false` | Invert of the Garbage Matte: the garbage matte is read the other way round; nothing where no garbage matte is linked; it takes no keys |
| `spill_method` | `medium` | Spill Method, from the weakest: `none`, `rare`, `medium` (the one that the manual gives for green screens), `well_done` (for blue ones) or `burnt`; it takes no keys |
| `spill_suppression` | 1 | 0…1: Spill Suppression, how much of what the method takes is taken |
| `view` | `final_result` | View Mode, what comes out of the node: `pre_matte`, `matte`, `status` or `final_result`. It is a setting of the node, kept with the project, as Fusion keeps it; it takes no keys |

The sixteen numbers take keys, each by its path (`n9.screen.g`, `n9.gain`, `n9.low`,
`n9.replace_color.b`); the modes, the view and `garbage_invert` take none. Two things are
checked of **numbers that have no keys** alone, since keys cannot be checked at every frame:

- the screen colour is refused where none of its channels is above the other two; with keys, at
  a frame where it has none **the keyer keys nothing**: every pixel is kept (its spill is
  suppressed still);
- `low` above `high` is refused; with keys, at a frame where they have crossed the matte is a
  **step at `low`**: solid above it, and transparent at it and below.

What is done to the picture that comes into `input`, in this order:

1. The key: the picture, through the Pre-Blur where that is above 0, is compared with the
   screen colour by Gain and Balance, which gives the pre-matte: 1 where the picture is kept
   and 0 where it is the screen.
2. The matte: the pre-matte through the thresholds; then Erode/Dilate; then the Matte Blur;
   then Clean Foreground and Clean Background.
3. The mattes that come in: where the `solid_matte` is 1 the matte is made 1, `m + (1 − m) · s`;
   then where the `garbage_matte` is 1 the matte is made 0, `m · (1 − g)` (with
   `garbage_invert`, `g` is 1 less what is linked). The garbage matte wins where both are 1
   (the engine's own order).
4. The result: the screen is taken from the picture by the pre-matte, the spill is suppressed,
   and what the matte gave back is filled as `replace` says. The alpha is the matte.
5. The view: `pre_matte` shows the pre-matte and `matte` the matte **before** the solid and
   garbage mattes (p. 2442), both as opaque pictures of grey; `status` shows, opaque, what is
   solid (white), transparent (black) and in between (grey), in green where the matte made a
   pixel more opaque than the key did and in red where it made it less; `final_result` is the
   keyed picture, premultiplied. `status` and `final_result` are of the matte after the solid
   and garbage mattes.
6. The effect mask, as of every node that hands a picture on:
   `first + (own − first) · mask`, `own` what the view shows.

A `garbage_matte` and a `solid_matte` read the **alpha** of the picture that is linked to
them, within 0 and 1, as a `mask` does, whatever made it: a mask node, or any picture. One
that is not linked, or whose link brings no picture, is not there. A node that is read as a
matte alone is one that the picture depends on, and a loop through a matte is a `loop`. No
other kind has these inputs (`no_input`).

The picture that comes in is premultiplied. Its colour is that not premultiplied (black where
its alpha is not above 0), and the final result is made of that colour and then multiplied,
all four channels, by the alpha that came in: a picture that is seen through in part is keyed
as what is seen of it, and its alpha is the matte times the alpha that it had. The mattes and
the status are opaque whatever that alpha. **The values are keyed as they are**, in the
working space of the timeline: where the project is not colour managed they are coded with
their gamma, and the keyer makes nothing of linear light of them.

**The Tracker.** A `tracker` is Fusion's Tracker node (Reference Manual 20, Chapter 82,
pp. 1724–1759, and pp. 2773–2784): its patterns with their paths, and the Match Move of its
Operation tab. Corner Positioning and Perspective Positioning are not kept. The mathematics is
`crates/track/src/matchmove.rs`, which says what a motion is; the node is
`crates/model/src/fusion/tracker.rs`. **Following a pattern through the pictures of a clip is
not an operation of the model**: a path is a setting, set as any other, which the tracking
writes (`track.start` with `fusion`: The patterns of a Tracker, in Window tracking). Its
`params`, all of which are written:

| field | default | meaning |
|---|---|---|
| `operation` | `none` | Operation (p. 2778): `none` (the node is its `input`; what it publishes is published all the same) or `match_move` |
| `merge` | `bg_only` | Merge (p. 2779), which pictures are drawn and which way the motion goes: `bg_only`, `fg_only`, `fg_over_bg` or `bg_over_fg` |
| `position`, `rotation`, `scaling` | `true` each | the boxes (p. 2782): the parts of the motion that are corrected; one that is off is left as no motion. A turn and a size take two patterns |
| `pivot` | `tracker_average` | Pivot Type (p. 2783), the point that the turn and the size are about: `tracker_average` (the mean of where the patterns are at the reference frame), `selected_tracker` (where the pattern `pivot_tracker` is there; the average where it is not there, is off or has no path) or `manual` (`pivot_point`) |
| `pivot_tracker` | 0 | 0…15: a place in `trackers`; read with `selected_tracker`, and kept otherwise (`out_of_range` `tracker.pivot_tracker`) |
| `pivot_point.x`, `pivot_point.y` | 0.5 | −15.5…16.5 each: a place, as a `center` is; read with `manual`, and kept otherwise (`tracker.pivot_point`) |
| `reference` | 0 | Reference (p. 2783): the frame, of the keys of the clip, that the picture is brought back to, at which nothing moves; a whole number within ±(2^53−1) (`tracker.reference`). Each pattern is where its path has it there, as at any frame: so a reference before the first frame of the paths is that frame, and one after the last the last |
| `trackers` | `[]` | its patterns, at most 16 (`tracker.trackers`), below. The list is set whole, by `set_fusion_node` with `params` `{"trackers": [...]}` |

None of these takes keys (`set_fusion_keys` of any of them is `missing` `setting`): the paths
are what moves the node. A pattern is

```json
{"name": "Left", "enabled": true,
 "pattern": {"x": 0.25, "y": 0.5, "width": 0.05, "height": 0.05},
 "search": {"width": 0.125, "height": 0.125},
 "offset": {"x": 0.0, "y": 0.0},
 "path": {"10": [0.25, 0.5], "11": [0.2531, 0.5012], "20": [0.3125, 0.625]}}
```

| field | range | meaning |
|---|---|---|
| `name` | at most 100 characters (`tracker.trackers.name`) | the name that it was given, or empty |
| `enabled` | | `false` leaves it out of the motion, as if it had no path; it publishes its own place all the same |
| `pattern.x`, `pattern.y` | −15.5…16.5 | where the pattern was put: its middle, as a `center` is (`tracker.trackers.pattern`) |
| `pattern.width`, `pattern.height` | 0…1 | how large it is, in widths and in **heights** of the picture; 0.05 at first (the engine's own: the manual gives none) |
| `search.width`, `search.height` | 0…1 | how large the area is that it is searched for in, in widths and in heights of the picture; 0.125 at first (`tracker.trackers.search`) |
| `offset.x`, `offset.y` | −16…16 | X and Y Offset (pp. 1741, 2777), right and **up**, in widths and in heights of the picture: how far from the middle of the pattern the thing lies that the path is wanted for. It shifts what the pattern publishes, and has no say in the motion (`tracker.trackers.offset`) |
| `path` | frames within ±(2^53−1), numbers −15.5…16.5 (`tracker.trackers.path`) | where the middle of the pattern was found: an object of the frames, each `"<frame>": [x, y]`, a place as a `center` is. The frames are whole numbers written as the names of the fields (`params` otherwise), of the keys of the clip (Frames of keys, below): of media, the frames of the media |

The numbers of a pattern are plain numbers: they take no keys. **A place of a path is where
`x · W` and `(1 − y) · H` pixels from the left and from the top of a picture `W` wide and `H`
high lie, a pixel `p` reaching from `p` to `p + 1`**: the middle of the pixel in column `i` and
row `j` from the top is `[(i + 0.5) / W, 1 − (j + 0.5) / H]`, as the masks and the pictures of
the compositor have it. (The tracker of a window counts the middle of pixel `i` as `i`: what
tracks for a `tracker` adds the half.) A frame that a path has not was not tracked. **Between
two frames of its path a pattern is on the line between them, before its first frame it is
where it was at that one, and after its last where it was at that one**, as the curves of a
window are read; a pattern with no path is not tracked at all.

**The motion.** At a frame the node has the motion of its patterns since the reference frame,
of those that are `enabled` and have a path: of one pattern a shift alone; of two or more the
shift, the turn and the size that fit them best (least squares), about the pivot; by the three
boxes. The places are made pixels of the pictures of the composition for it (Sizes, below), so
that a turn is a turn of the picture as it is seen. Where no pattern counts, and where the
mathematics has no solution (two patterns that were at one place at the reference frame, or
that have come together), there is **no motion**, and the picture that would be moved lies as
it is. What the node draws, by `operation` and `merge`:

| `operation`, `merge` | the picture of the node |
|---|---|
| `none`, any | its `input`, as it is |
| `match_move`, `bg_only` | its `input` **held still**: drawn through the inverse of the motion, which brings each frame back to where it was at the reference frame (Stabilize) |
| `match_move`, `fg_only` | its `foreground` drawn through the motion, alone, over nothing |
| `match_move`, `fg_over_bg` | its `foreground` drawn through the motion, laid over its `input` as it is (Normal, Over) |
| `match_move`, `bg_over_fg` | its `input` as it is, laid over its `foreground` drawn through the motion |

The effect mask limits it as it limits every node that hands a picture on, the picture of its
`input` being the first: `input + (own − input) · mask`. Passed through, it is its `input`.

**What it publishes.** A `tracker` publishes places for the centres of other nodes to follow
(pp. 1745–1748, 2784), whatever its `operation` and its `merge`, from its settings alone:

| `output` | the place |
|---|---|
| `tracker` | where one pattern is at the frame, and its `offset` (the Offset Position): `path + offset`. A pattern that is off publishes it too; one that has no path, or that the node has not, publishes nothing |
| `steady_position` | `[0.5, 0.5]` less the shift of the motion, as shares of the picture (p. 1745): at the reference frame the middle |
| `unsteady_position` | `[0.5, 0.5]` and that shift (p. 1746) |

The two positions are published where there is a motion. The angles and the sizes of the
mathematics (Steady Angle, Steady Size, which is one over the size, and the others) are not
yet places that a setting may follow.

**Following a Tracker.** The `center` of a `merge`, of a `transform`, of a `rectangle`, of an
`ellipse` and of a `polygon` may follow what a `tracker` of the same composition publishes
(Fusion's Connect To of a Center):

```json
"center": {"x": 0.5, "y": 0.5, "follow": {"node": "n5", "output": "tracker", "tracker": 1}}
```

- `node` is the id of a `tracker` of the composition: `missing` `node` where there is none,
  and `wrong_node` (with `node` and its `kind`) where it is of another kind. `output` is
  `tracker`, `steady_position` or `unsteady_position`. `tracker` is the place of a pattern in
  the `trackers` of the node, 0…15 (`out_of_range` `center.follow.tracker`); it is read with
  the output `tracker` alone, **always written**, and 0 where it is left out.
- At a frame the centre **is** the place that is published there, held within the range of
  the centre (−15.5…16.5 of a `merge` and a `transform`, −10…10 of a mask); its own `x` and
  `y` are kept, checked and not read. Where nothing is published at the frame (the pattern is
  not there or has no path, there is no motion, or the `tracker` is passed through) the centre
  is its own `x` and `y`.
- `follow` is written only where there is one: a centre that follows nothing is `{x, y}`, and
  a project without a `tracker` and without a `follow` is read and written to the byte as
  before. It is set with the centre, by `set_fusion_node` (`params`
  `{"center": {"follow": {...}}}`, a patch, so that `{"center": {"follow": {"output":
  "steady_position"}}}` changes the output alone); and **let go of by `"follow": null`**
  (`{"center": {"follow": null}}`): a patch that leaves `follow` out leaves it as it is.
- Following makes **no link** and no dependency: what is published is made of the settings of
  the `tracker`, not of a picture, so the `tracker` need not be linked to anything, and the
  node that follows is its numbers at the frame (Compositions in the picture, below). A
  `tracker` has no centre, so nothing follows in a circle.
- A `tracker` that a centre follows **is not taken away**: `remove_fusion_node` of it is
  `in_use` (`what` `node`, `id`, and `by` the node that follows it), and a composition put in
  whole whose centre follows a node that it has not is `missing` `node`. The centres let go of
  it first, in the same transaction where that is wanted. So every operation is undone by its
  inverse.

**The Planar Tracker.** A `planar_tracker` is Fusion's Planar Tracker node (Reference Manual
20, Chapter 83, pp. 1760–1766, and pp. 2749–2758): a region of the picture taken to be a plane,
the homography by which the plane moves from frame to frame (its path), and what the node draws
with it. The node is `crates/model/src/fusion/planar.rs`. **Following the region through the
pictures of a clip is not an operation of the model**: the path is a setting, set as any other,
which the tracking writes (`track.start` with `planar`: The region of a Planar Tracker, in
Window tracking). Its `params`, all of which are written:

| field | default | meaning |
|---|---|---|
| `operation` | `none` | Operation Mode (p. 2750): `none` (the node is its `input`), `steady` (its `input` held still: the plane brought back to where it was at the reference frame; Fusion's Stabilize) or `corner_pin` (its `foreground` laid on the plane over its `input`). Fusion's Track is the engine's track of the node, which writes the path |
| `motion` | `perspective` | Motion Type (p. 2752), which the track reads: `translation`, `translation_rotation`, `translation_rotation_scale` or `perspective`; a path is as it was tracked, and a change is seen once the region is tracked again. Fusion's Affine is not kept |
| `reference` | 0 | Reference Frame (p. 2751): the frame, of the keys of the clip, at which the region was drawn and the plane is at rest, at which nothing moves; a whole number within ±(2^53−1) (`out_of_range` `planar_tracker.reference`) |
| `region` | the box from 0.25 to 0.75 across and up, `[{x, y}, ...]` from its lower left corner round | the polygon of the plane at the reference frame: 3 to 64 places, each a place as a `center` is, −15.5…16.5 (`planar_tracker.region`). The list is set whole. The box is the engine's own: Fusion has none until one is drawn |
| `corners` | the corners of that box | Corner Pin (p. 2754): `{tl, tr, br, bl}`, each `{x, y}`, a place as a `center` is, −15.5…16.5 (`planar_tracker.corners`): where the upper left, the upper right, the lower right and the lower left corner of the `foreground` go at the reference frame. A client that draws the region may set them with it, for example to the corners of its box: the engine does not |
| `path` | `{}` | an object of the frames, each `"<frame>": [h11, h12, h13, h21, h22, h23, h31, h32]`: the homography that takes the plane from where it is at the reference frame to where it is at that frame, row by row but for `h33`, which is 1. It acts on places as a `center` counts them: `[x, y]` goes to `[(h11 x + h12 y + h13) / w, (h21 x + h22 y + h23) / w]`, `w = h31 x + h32 y + 1`. The frames are whole numbers written as the names of the fields, of the keys of the clip (Frames of keys, below), within ±(2^53−1), and the numbers are finite (`planar_tracker.path`); **a frame written `null` is not there**, so that `set_fusion_node` with `params` `{"path": {"12": null}}` takes frame 12 away, as the inverse of a write of a new frame does |

None of these takes keys (`set_fusion_keys` of any of them is `missing` `setting`): the path is
what moves the node. A `planar_tracker` publishes nothing for a centre to follow (a `follow` of
it is `wrong_node`).

**The path between its frames.** At a frame of the path the homography is the one written
there, exactly. Between two frames of it, it is the homography that puts the four corners of the
box that bounds the region (of the picture where that box is less than a millionth of the
picture across or up) on the lines between where the homographies of the two frames put them,
as far along as the frame is between them; where a corner is sent to infinity, that of the frame
before. Before its first frame it is that of the first, after its last that of the last, and
the identity where the path has no frame. **The motion** of the plane at a frame is that
homography after the inverse of the one at the reference frame, so that nothing moves at the
reference frame whatever the path has there: a path tracked from the reference frame has the
identity there, and its motion is the path itself. Where the homography at the reference frame
cannot be undone there is no motion, and the node is its `input`.

What the node draws:

| `operation` | the picture of the node |
|---|---|
| `none` | its `input`, as it is |
| `steady` | its `input` **held still**: drawn through the inverse of the motion at the frame, which brings the plane back to where it was at the reference frame; what the picture is not moved over is transparent |
| `corner_pin` | its `foreground`, its four corners put on `corners` and that moved by the motion at the frame, laid over its `input` (Normal, Over); no `foreground`, its `input`. Corners that make no quadrilateral (all at one place, or on one line) pin nothing |

The effect mask limits it as it limits every node that hands a picture on, the picture of its
`input` being the first: `input + (own − input) · mask`. Passed through, it is its `input`.

**Text+.** A `text_plus` is Fusion's Text+ node (Reference Manual 20, Chapter 104,
pp. 2311–2331), its everyday part, with Fusion's Follower modifier for its characters
(`crates/model/src/fusion/text_plus.rs`). It makes its picture of nothing, as a `background`
does: a picture of the size of the composition, premultiplied, transparent where nothing is
drawn. Its only input is its effect mask, which multiplies its picture, all four channels;
passed through, it gives no picture. **Every field of its `params` may be left out**, at any
depth (a `center` or a `color` given in part too), and is then as it is at first; one that it
has not is `params`. The engine writes every field but `outline`, `border` and `follower`, which
it writes only where the node has one. The ranges and defaults are the engine's own.

The **characters** of a Text+ are the Unicode scalars of its `text` but its line breaks (`\n`),
counted from 0 in the order of the text.

| field | default | range |
|---|---|---|
| `text` | `""` | what it says, its lines broken by `\n`: at most 4096 characters, the line breaks among them (`out_of_range` `text_plus.text`); it takes no keys |
| `font` | `""` | the family of its font, as a title's `font`: empty for the engine's own; at most 256 bytes (`text_plus.font`); it takes no keys |
| `size` | 0.08 | 0…1: the height of the em of its letters, in heights of the picture |
| `center.x`, `center.y` | 0.5 | −15.5…16.5: where it is laid out about, a `center` as those of the other nodes are (`y` up), which may follow a `tracker` as theirs may |
| `justify` | `center` | `left`, `center` or `right`: each line's left end, middle or right end at `center.x`; it takes no keys |
| `vertical` | `center` | `top`, `center` or `bottom`: the top, the middle or the bottom of the block of the lines at `center.y`; it takes no keys |
| `line_spacing` | 1 | 0…10: how far apart the lines are, in lines of its font (a line is a quarter higher than its em, as a line of a title is) |
| `tracking` | 0 | −1…10: the advance added between its characters, in ems |
| `angle` | 0 | −3600…3600: all of it turned about `center`, degrees counter-clockwise, its border with it |
| `write_on.start`, `write_on.end` | 0, 1 | 0…1 each, shares of its characters: with `n` characters, character `i` is drawn where `floor(start · n + 0.5) ≤ i < floor(end · n + 0.5)`; a `start` at or beyond the `end` draws nothing, and is no refusal |
| `transform.select` | `characters` | what a unit is: `characters`, `words` (characters between whitespace) or `lines`; it takes no keys |
| `transform.offset.x`, `transform.offset.y` | 0 | −10…10 each: how far each unit is moved, right and **up**, in heights of the picture |
| `transform.angle` | 0 | −3600…3600: how far each unit is turned about its own middle, degrees counter-clockwise |
| `transform.scale` | 1 | 0…100: how many times as large each unit is made about its own middle |
| `fill.color.r`, `.g`, `.b`, `.a` | 1, 1, 1, 1 | 0…1 each: the colour of its glyphs, not premultiplied (the first element of shading) |
| `outline` | none | `{color, thickness}` or none (left out, or `null`, which takes one away): a line about the outside of its glyphs, under the fill (the second element). `color.r`, `.g`, `.b`, `.a`: 0, 0, 0, 1 at first, 0…1 each; `thickness`: 0.02, 0…0.5, ems of the glyph wide |
| `border` | none | `{color, extend, round}` or none: a filled box behind the whole block of the text (the third element): the box of the cells of its glyphs as they are laid out (each glyph's advance across and its line down), before the units are moved, grown by `extend` on every side, and turned with `angle`. `color`: 0, 0, 0, 0.6 at first, 0…1 each; `extend`: 0.02, 0…1, heights of the picture; `round`: 0, 0…1, the radius of its corners as a share of half its shorter side |
| `follower` | none | `{order, delay, delay_type, opacity, offset, angle, scale}` or none: Fusion's Follower, below |

**The follower.** Each character reads the numbers of the follower at the frame less its delay,
on the clock of the other keys of the clip (Frames of keys, below), so that the characters do
in turn what the keys of those numbers do:

| field | default | range |
|---|---|---|
| `order` | `left_to_right` | the rank of character `i` of `n`: `left_to_right` `i`; `right_to_left` `n − 1 − i`; `inside_out` how far `i` is from `(n − 1) / 2`, rounded down; `outside_in` the greatest `inside_out` rank less that; it takes no keys |
| `delay` | 2 | 0…10000 frames (`out_of_range` `text_plus.follower.delay`); a number, which takes no keys |
| `delay_type` | `each` | `each`: the delay of a character is its rank times `delay`; `first_to_last`: its rank times `delay` over the greatest rank (0 where that is 0); it takes no keys |
| `opacity` | 1 | 0…1: what the alpha of the character is multiplied by, in every element, its outline too |
| `offset.x`, `offset.y` | 0 | −10…10 each: added to `transform.offset` |
| `angle` | 0 | −3600…3600: added to `transform.angle` |
| `scale` | 1 | 0…100: what `transform.scale` is multiplied by |

**What it draws**, in this order. Its text is laid out line by line in its font, its em `size`
heights of the picture; each line is justified about `center.x`, and the block of the lines
about `center.y`. Each glyph of a character that is written is made `transform.scale` (times the
follower's `scale`) times as large and turned by `transform.angle` (plus the follower's) about
the middle of the box of its unit, moved by `transform.offset` (plus the follower's), and turned
with the whole by `angle` about `center`. Over the `border`, the outlines of those glyphs are
laid, and then their fills; the colours are held within 0 and 1 and premultiplied, as that of a
`background` is, and are taken as values of the working space as they are (Space, below).

The numbers that take keys are those above but `text`, `font`, the menus and the follower's
`delay`, by their paths: `n5.size`, `n5.center.x`, `n5.write_on.end`, `n5.transform.offset.y`,
`n5.fill.color.a`, `n5.outline.thickness`, `n5.border.color.a`, `n5.follower.opacity`. Those of
an `outline`, a `border` or a `follower` are settings only where the node has one: of a node that
has none, `set_fusion_keys` of them is `missing` `setting`, as of a path that names nothing. Taking
an element away (`{"outline": null}`) takes its keys with it, and its inverse puts them back.

**Frames of keys.** The keys of a composition count the frames that the other keys of its clip
count (Frames of keys, in Grades): of media, the frames of the media, so that a key stays on
its picture where the clip is trimmed, slipped, cut or played at another speed; of a title, a
colour or a still, the frames of the clip from its first, 0. The frames of the paths of a
`tracker`, and its `reference`, are frames of the same count, and are moved where the keys are
moved, a place of a path with its frame; of places that come to one frame the last is kept. So
are the frames of the `path` of a `planar_tracker` and its `reference`. The edits carry a composition as
they carry the clip's transform: a trim of the head or a roll moves the keys of a clip that
counts its own frames so that they stay at their frames of the timeline; `blade` leaves both
halves the composition, each its keys where they were; a clip that is copied and pasted, or
moved, takes it along; and `replace` leaves the clip its composition, its keys put on the
frames of the new source as those of its grade are (see Grades). Where an edit changes the
keys of a composition it is done as `set_fusion`.

### Operations

They name the clip by `timeline` and `clip`; each is refused on a clip that has no composition
(`missing` with `what` `fusion`), but `set_fusion`.

| op | fields | inverse |
|---|---|---|
| `set_fusion` | `timeline`, `clip`, `value` (a composition, its nodes with their ids; or `null`, which must be written, to take the clip's away) | `set_fusion` of what the clip had |
| `add_fusion_node` | `timeline`, `clip`, `node` (empty `id` for the engine to make one), `index?`, `links?` | `remove_fusion_node` with `links` |
| `remove_fusion_node` | `timeline`, `clip`, `id`, `links?` | `add_fusion_node` with its links |
| `connect_fusion` | `timeline`, `clip`, `link` | `connect_fusion` of the link the input had, or `disconnect_fusion` |
| `disconnect_fusion` | `timeline`, `clip`, `to`, `input` | `connect_fusion` |
| `set_fusion_node` | `timeline`, `clip`, `id`, `label?`, `pass_through?`, `pos?` (`{x, y}` or `null`), `params?` | `set_fusion_node` with the values as they were |
| `set_fusion_keys` | `timeline`, `clip`, `path`, `param` (a number, or `{"keys": [...]}`) | `set_fusion_keys` of the setting as it was |
| `splice_fusion_keys` | `timeline`, `clip`, `path`, `at`, `remove`, `keys` | `splice_fusion_keys` of the keys taken away, or `set_fusion_keys` of the number |

- They are the operations of a grade (see Grades, Operations), on the composition of a clip:
  `add_fusion_node` as `add_node`, with links that each come from the node or go into it and
  name it by its id as given (`""`, or its `$name`), a link into an input that has one taking
  its place; `connect_fusion` and `disconnect_fusion` as `connect` and `disconnect`;
  `set_fusion_node` as `set_node`, its `params` a patch of the node's `params` (`params` where
  what it makes is not of the node's kind); `set_fusion` as `set_grade`. Their `done` carries
  what the engine filled in, as theirs does. A node has no lock.
- `remove_fusion_node` takes the node away with its links, and links nothing in its place:
  what the node fed is left without a picture. With `links`, those are put instead: each must
  go into an input that the node fed, and not touch the node (`out_of_range` `links`). Its
  `done` always carries the `links` it put (`[]` for none), and its inverse adds the node
  again with the links that it had. A `tracker` that the `center` of another node follows is
  not taken away (`in_use`: Following a Tracker, above).
- The `params` of `set_fusion_node` are a patch: an object is put into an object, field by
  field, and anything else in the place of what was there, whole. So the `points` of a
  `polygon`, the `trackers` of a `tracker` and the `region` of a `planar_tracker`, which are
  lists, are set whole, the paths of the patterns with them; the `path` of a `planar_tracker`,
  an object, is set frame by frame, the frames that a patch leaves out kept and those that it
  gives `null` taken away; and what a `center` follows is let go of by `"follow": null`.
- Every one of them is checked on the composition as it would be, whole: so taking the
  `media_out` away, or adding a second, is `one_media_out` (with `count`, how many there would
  be), and a link that would close a loop is `loop`.
- `set_fusion_keys` and `splice_fusion_keys` change one setting of a node that takes keys,
  named by `path`: the id of the node, a dot, and the path of the setting in the node's
  `params`: `n4.blend`, `n4.center.x`, `n7.color.a`, `n8.soft_edge`, `n10.size.x`,
  `n11.offset.y`; a number of a point of a `polygon` by the place of the point in `points`,
  from 0, written as a plain number: `n9.points.2.x`. A node that is not there is `missing`
  `node`; a path that names no setting of the node's kind that takes keys (`n4.apply`, `n4`,
  `n8.invert`, `n9.points`, `n10.lock_xy`, `n10.size`), or a point that the polygon has not,
  is `missing` with `what` `setting` and the path. They are
  `set_keys` and `splice_keys`
  otherwise: `at + remove` beyond the keys is `out_of_list`, a number becomes the keys that
  are put (its `done` then the `set_fusion_keys` of those keys), a setting keeps one key at
  least (`params`), and what either makes is checked as the node is. They are operations of
  their own, and not `set_keys` with another target, because the `grade` target of `set_keys`
  names a grade, and every operation and edit that takes one would have to refuse a
  composition.
- A `set_fusion`, `set_fusion_node` or `set_fusion_keys` that sets what is there already, a
  `connect_fusion` of the link that the input has, and a `splice_fusion_keys` that takes no
  key away and puts none, change nothing: alone in a transaction each is refused as `empty`
  and makes no step.
- Nodes of a composition put in whole (`set_fusion`, a clip of `insert_clip`, `add_track` or
  `add_timeline`) have ids (`no_id`), unique in the composition (`taken` `node`), of which an
  `n…` id must be below `next_id` (`reserved`).

`$names` (see below) may be given to a node by `add_fusion_node`, whose links name it by the
same `$name`; later operations name it where they name a node, at the start of a `path`
(`$over.blend`), and as the `node` that a `center` follows (`{"center": {"follow": {"node":
"$track", ...}}}` of a node that is added or set, and of a composition put in whole).

### Refusals of compositions

| reason | fields | meaning |
|---|---|---|
| `no_input` | `node`, `input` | a link into an input that the node's kind does not have |
| `no_output` | `node` | a link from a node that has no output, a `media_out` |
| `input_linked` | `node`, `input` | two links into one input |
| `one_media_out` | `count` | the composition would have `count` `media_out` nodes, and it has exactly one |

`missing` also names `fusion` (the composition of a clip that has none), and `node`, `link`
and `setting` as for a grade; `wrong_track` `fusion` (a composition on a clip of sound);
`loop`, `taken` `node`, `params`; and `out_of_range` `fusion_nodes`, `fusion_id`, `label`,
`pos`, `links`, `polygon.points` (more points than a polygon may have), `delta_keyer.screen`
(a screen colour with no channel above its other two), `delta_keyer.low` (a lower threshold
above the upper one, too) and the settings of nodes by kind and path (of a point of a polygon,
`polygon.points.x` and `polygon.points.y`). Of a `tracker`: `out_of_range` `tracker.trackers`
(more than 16 patterns), `tracker.trackers.name`, `tracker.trackers.pattern`,
`tracker.trackers.search`, `tracker.trackers.offset` and `tracker.trackers.path` (a number of
a pattern, or a place or a frame of its path, out of its range), `tracker.pivot_tracker`,
`tracker.pivot_point` and `tracker.reference`; a path that is not written as frames and
places is `params`. Of a `planar_tracker`: `out_of_range` `planar_tracker.region` (fewer than
3 places or more than 64, or one out of its range), `planar_tracker.corners`,
`planar_tracker.path` (a number that is not finite, or a frame beyond ±(2^53−1)) and
`planar_tracker.reference`; a path that is not written as frames and homographies of eight
numbers (or `null`) is `params`. Of a `text_plus`: `out_of_range` `text_plus.text` (more than
4096 characters), `text_plus.font` (more than 256 bytes), `text_plus.follower.delay`, and each
number that takes keys by its path (`text_plus.size`, `text_plus.write_on.start`,
`text_plus.border.extend`, ...); a field that it has not, or a menu that is none of its ways, is
`params`. Of a `center` that follows: `missing` `node` (the composition has no such
node), `wrong_node` with `node` and `kind` (it is no `tracker`), `out_of_range`
`center.follow.tracker`, `params` (a `follow` that is not written as one, or on a kind that
has no `center`); and `in_use` with `what` `node`, `id` and `by` (a `tracker` that node `by`
follows is to be taken away).

### Compositions in the picture

`resolve` gives the layer of a clip that has a composition the composition as it is at the
frame (`crates/model/src/resolve.rs`, `Layer::fusion`): the nodes that the picture of its
`media_out` is made of, each after the nodes whose pictures it reads, each with its settings
as the numbers that they are at the frame of the clip's keys. A node that nothing reads is not
among them, and a node that is passed through is left out for the node that it hands on. A node
names its mask as it names its pictures, after them; a `mask` that is not linked, or that
brings no picture, is none, and a node that is read as a mask alone is among them. So it is
with the `garbage_matte` and the `solid_matte` of a `delta_keyer`, which it names between its
picture and its mask, and with the `foreground` of a `tracker`. A `center` that follows a
`tracker` is the place that is published at the frame, as the numbers that it is there, and
the `tracker` is not among the nodes for it: a `tracker` is there where its picture is read.
A `tracker` is given as its `operation`, its `merge` and how the picture that is moved is put
at the frame, in the numbers of a `transform`: where its middle is put (`center`), how large
it is made about its middle (`size`) and how far it is turned there (`angle`); a turn and a
size about a pivot and then a shift is the same map. With no motion, and with `operation`
`none`, they are `[0.5, 0.5]`, 1 and 0. A `planar_tracker` is given as its `operation` and a
matrix of shares of the picture from its top left corner, `y` down, as the stabilizer's below:
where each point of the picture that is moved (its `input` with `steady`, its `foreground` with
`corner_pin`) is put; the identity where nothing moves, and `operation` `none` where there is
no motion or the corners pin nothing. A `text_plus` is given as its settings at the frame (its
`center` where what it follows publishes, as any centre), the characters that Write On draws
(the first and the one after the last, by the formula above), and the numbers of its follower
for each of its characters, each at the frame less its delay (`TextPlused`). The composition is made at a frame for the size of
its pictures (`Composition::at_size`), which the motion of a `tracker` is counted in; a
composition with keys or with a path is another at another frame. Of a clip whose stabilizer
moves the picture at the frame, the composition of its layer has a node more after its last,
`media_out.stabilized`, which reads what the `media_out` read and is what the `media_out` shows
(see The stabilizer): it is drawn as a `transform` of that picture laid over nothing, by a map
that may be projective. The composition made for the picture of one node, below, has none.

**The picture of one node.** The composition is made the same way for the picture of any one
of its nodes in place of what comes into the `media_out`
(`crates/model/src/fusion.rs`, `Composition::at_node`; `resolve::fused_for` for a clip at a
frame of its timeline): the nodes that the node depends on, each as above, and the node itself
as what is shown. A node that the `media_out` does not read is made for as any other; one that
is passed through shows what it hands on. The compositor draws it by the passes that it draws
those nodes by within the whole composition, and none of a node after it. It is what the Fusion
view of the timeline monitor shows (`viewer.fusion`, see The Fusion view, in Comparisons in the
viewer), and what `view.sample` and `scopes.statistics` read with `fusion`.

**The masks are drawn.** A `rectangle`, an `ellipse` and a `polygon` are each drawn into a
picture of the composition: white premultiplied by the value of the mask, which is that of
`crates/compose/src/mask.rs` for a frame of the size that the pictures are drawn at (Sizes,
below), so that a mask is the same share of the picture however large it is drawn, a Soft Edge
and a Border Width with it. A crisp edge is not smoothed between the pixels. The mask that
comes into a `mask` input is the alpha of the picture that is linked to it, at the pixel, held
within 0 and 1 (an alpha below 0, or one that is no number, is 0; one above 1 is 1). A `merge`
and a `transform` that have a mask are limited as they are drawn, `first + (own − first) ·
mask` of each of R, G, B and A premultiplied; where the mask is 1 the pixel is the node's own
to the bit, and where it is 0 it is that of its first input. A `background` that has one is its
colour, premultiplied, times the mask. A node without a mask is drawn as it was before there
were masks, by the same passes and to the bit. A `mask` that is linked to a node which gives no
picture as the compositor draws it (a `media_in` of a clip whose source shows nothing; a
`background` whose `a` is 0; a `transform` of nothing) is no mask, and the node is not limited:
but a mask node always gives a picture, and one whose mask is 0 everywhere limits what reads it
to nothing. Every kind of node is drawn: `fusion_node_not_drawn`, which the engine logs once
with the ids of the nodes of a kind that it does not draw, in the first composition that has
any, is logged of none of these kinds.

**A Blur and a Mosaic are drawn.** A `blur` is blurred by the filters that the Color page's
blurs are made by (`crates/compose/src/neighbourhood.rs`): two passes, across and down, a
Gaussian out to three standard deviations or the mean within the radius, the pixels beyond the
edges being those at the edges; a wide filter is taken at fewer points (a Gaussian from a
standard deviation of 4 pixels as the picture is drawn, a box from a radius of 8), into a
smaller picture that is read between its points. A third pass mixes that with the picture as
it came in, `input + (blurred − input) · blend · mask`: where `blend · mask` is 0 the pixel is
that of the input to the bit, and where it is 1 that of the blurred picture. The Blur Size is
made pixels of the picture as it is drawn (Sizes, below), so that a frame drawn smaller shows
the same blur.

A `mosaic` is drawn as `crates/compose/src/mosaic.rs` lays it out, and is held to it: the
colours of the cells are made in two passes, across and down, and a third draws each pixel from
its cell, mixed with the picture as it came in by the mask at the pixel; with
`whole_cells_only` and a mask, two more passes make the least of the mask over each cell, and
a cell is shown where that is 1. Every pixel is in the cell that the mathematics puts it in,
exactly (the grid is counted in whole numbers, 256 steps to a pixel); a pixel under a mask of 0
is that of the input to the bit; which cells are whole is exact; and the colour of a cell is
within three thousandths of the mean, of a picture from 0 to 1 (it goes through two half
floats). Where the pictures are drawn smaller than the composition, the grid is that of the
settings for the picture as it is drawn, the offsets made as many times smaller: the same cells
cover the same parts of the picture, their sides at the nearest 256th of a pixel as it is
drawn, and no cell is less than a pixel as it is drawn.

A `blur` costs three passes and a `mosaic` three, or five with `whole_cells_only` and a mask.
Neither is drawn, and each is its input at no cost, where it changes nothing: a `blur` whose
`size` is 0 across and down (with `lock_xy`, whose `size.x` is 0) or whose `blend` is 0, and a
`mosaic` whose cells are a pixel wide and high as it is drawn, each whatever its mask. One
whose `input` gives no picture gives none. A composition without a `blur` and without a
`mosaic` is drawn as it was before there were any, by the same passes and to the bit.

**A Delta Keyer is drawn.** A `delta_keyer` is drawn by a shader that is held to
`crates/compose/src/keyer.rs` (`fusion_keyer.wgsl`): one pass makes its picture, of the key,
the thresholds, the mattes that come in, the result, the view and the effect mask, as told
above. It is within a thousandth of the mathematics, of a pixel from 0 to 1, and of its size
where it is above 1. The mattes and the mask are read as a `mask` is: the alpha of the picture
at the pixel, within 0 and 1, and a matte that is linked to a node which gives no picture as
the compositor draws it is not there. Where its effect mask is 1 the pixel is what the view
shows, to the bit, and where it is 0 it is that of the picture as it came in.

The controls that read the pixels about each one are done with the filters that a `blur` is
blurred by (`neighbourhood.rs`) and with the mathematics of Matte Finesse of a qualifier (see
Grades), neither of which is written a second time: with a `pre_blur`, two passes blur the
picture, and the key is taken of that, read between its points; with an `erode_dilate`, a
`matte_blur` or a clean, one pass draws the matte of the key alone, and each of the three, in
that order, costs three more: the two passes of its filter over the matte (a box of the
radius of `erode_dilate`; a Gaussian of `matte_blur`; the Gaussian of 3 pixels of a picture
1080 high that Clean Black and Clean White of a qualifier have), and one that draws the matte
anew. `erode_dilate` is a pass of the Morph Operation of a qualifier (Grow above 0, Shrink
below), `matte_blur` its Blur Radius with no In/Out Ratio, `clean_foreground` its Clean White
and `clean_background` its Clean Black. The lengths are made pixels of the picture as it is
drawn (Sizes, below). The matte is kept in half floats between two of them: it is within a
hundredth of the mathematics, and within four hundredths at the pixels where `erode_dilate`
takes it through its edge.

A `delta_keyer` costs from one pass to thirteen. A control at 0 costs none, and a keyer that
keys nothing (a `gain` of 0, or a screen colour that keys have left with no channel above its
other two) reads no pixel about another. It is not drawn, and is its input at no cost, where
it changes nothing: its `view` is `final_result`, it keys nothing, its `low` is below 1, it
has no `garbage_matte`, and it suppresses no spill (`spill_method` `none`, or
`spill_suppression` 0), whatever its `solid_matte` and its mask. One whose `input` gives no
picture gives none, whatever its `view`. A composition without a `delta_keyer` is drawn as it
was before there were any, by the same passes and to the bit.

No colour is converted for a keyer: it keys the pictures of the composition as they are, in
the working space of the timeline (Space, below).

**A Tracker is drawn.** A `tracker` is drawn by the passes of a `transform` and of a `merge`
(Placing, Sampling and The merge, below), and has no shader of its own. With `operation`
`none` it is its `input`, at no cost. `bg_only` is the pass of a `transform` of its `input`,
put as the motion holds it still; where the picture lies as it is (at the reference frame, and
where there is no motion) it is its `input`, at no cost, whatever its mask. `fg_only` is the
pass of a `transform` of its `foreground`. `fg_over_bg` is the pass of a `merge` as it is at
first (`normal`, the plain over) of its `foreground`, put so, on its `input`. `bg_over_fg` is
two passes: its `foreground` put so, and its `input` as it lies merged over that. Its effect
mask is that of the pass, `input + (own − input) · mask`, of each of R, G, B and A
premultiplied; with `fg_only` over an `input`, what the node makes is not made of its `input`,
and the two are mixed by one pass more. Where its `input` gives no picture, what it makes is
multiplied by the mask. A picture held still or made to follow by a whole number of pixels
comes out pixel for pixel; a turn that the fit of two patterns found is drawn by its sine and
its cosine, within a rounding of a quarter turn where it is one. A composition without a
`tracker` is drawn as it was before there were any, by the same passes and to the bit.

**A Planar Tracker is drawn.** A `planar_tracker` is drawn by one pass of the shader that lays
(Placing, Sampling and The merge, below), whose map may be projective as the stabilizer's is,
and has no shader of its own. With `operation` `none` it is its `input`, at no cost. `steady` is
the pass of a `transform` of its `input` read through the inverse of the matrix, laid over
nothing; where the matrix moves nothing (at the reference frame, and with no path) or cannot
be undone it is its `input`, at no cost, whatever its mask. `corner_pin` is the pass of a
`merge` as it is at first (`normal`, the plain over) of its `foreground` read so, on its
`input`; with no `foreground` it is its `input`, at no cost. Its effect mask is that of the pass,
`input + (own − input) · mask`. A plane held still by a whole number of pixels comes out pixel
for pixel; one in perspective is read between the pixels, and where a pixel is made of several
points they lie as the affine part of the map puts them. A composition without a
`planar_tracker` is drawn as it was before there were any, by the same passes and to the bit.

**A Text+ is drawn.** A `text_plus` is drawn on the processor, as a title is
(`crates/compose/src/text/plus.rs`), in the fonts that titles are drawn in: each line shaped
alone, each glyph that is written drawn at the size that it is made (up to an em of 1024
pixels, beyond which it is read between its pixels), and read through its map between the
pixels of its image; its outline is the stroke of a title about the glyph (`thickness` ems
wide, which the fill over it hides within the glyph), and its border the box of a title, with
its rounded corners. Its picture is drawn at the size that the pictures are drawn at (Sizes,
below), as half floats, and only the block of it that something covers: the compositor keeps it
on the card by all that decides it (the size, the settings and the follower's numbers for each
character), so that a Text+ that does not change is drawn on the processor once, and copies it
into the picture of the node, the rest of which is transparent. A picture of more than 4096 ×
2048 pixels is drawn as many times smaller and laid as large by the pass of a `transform`. With
an effect mask it is the pass of a `merge` as it is at first that lays it over nothing, limited
by the mask. One that draws nothing (its `text` is empty, Write On draws none of it, or its
letters are less than a quarter of a pixel high) is no picture, at no cost.

The compositor draws it (`crates/compose/src/fusion.rs`): the monitor, an export, a still, the
scopes, a thumbnail, a comparison and a frame drawn off screen show a clip that has a
composition as what comes out of it. (The tracker of a window reads the media of the clip
itself, which is what a `media_in` shows.) A composition changes no place in the media: the
same pictures are read for the clip as without it.

**Where it is in the frame.** The source of the clip is read and decoded as it always is, and
goes through its input transform (colour management, the Input LUT and the LUTs of the source
clip): that is what a `media_in` shows. The nodes are drawn from it, each into a picture of its
own. What comes into the `media_out` then takes the place of the source: the grade of the clip
(its group's with it), its `crop` (of the picture of the composition as it is fitted to the
timeline), its `transform`, its `composite` mode and its opacity, with its fades and
transitions, are done to it as they are to a source, and its alpha goes with it. A clip whose
`media_out` reads nothing shows nothing. A composition whose `media_out` shows its `media_in`,
as the one that a clip has at first, is drawn as the clip is without a composition, to the
bit, and at the same cost.

**Space.** The pictures of a composition hold R, G, B and A **premultiplied** by the alpha, in
the **working space of the timeline**, the one in which the layers of a frame are laid over
each other: the values as they are coded there (R'G'B' of Rec.709 with its gamma where the
project's colour is not managed; the working space of colour management where it is). They are
kept as half floats: what is above 1 or below 0 stays as it is, and nothing is clamped between
nodes. The mathematics of a `merge` is done on those values (`crates/compose/src/merge.rs`).
The `color` of a `background` is taken as values **of that space, as they are**: it goes
through no input transform (a clip of a colour, whose colour is of the space of graphics, does),
and is premultiplied by its `a`. Of a title and of a clip of a colour, a `media_in` is the
title or the colour on a transparent picture of the size of the timeline, through the input
transform of graphics.

**Sizes.** Every picture of a composition is of one size, that of the composition (above):
what a `media_in` shows fills it; a `background` covers it, and a `text_plus` is of it; a
`transform` gives a picture of
the size that came in, and what it moves beyond the edges is cut (a `blur`, a `mosaic`, a
`delta_keyer`, a `tracker` and a `planar_tracker` give one of the size that came in too); a
`merge` gives a picture of
the size of its background, and one whose `background` is not linked lays its foreground over
a transparent picture of the size of the composition. The settings are shares of the picture,
and the engine draws the pictures at the pixels that are seen: at the size of the composition
where the clip is shown as large or larger; and at fewer pixels where it is shown smaller (a
source larger than the timeline, a frame drawn smaller than the timeline, a clip whose
`transform` makes it less than half as large), as large as it is fitted to the frame, so that a
clip that is not made larger or smaller shows each pixel as the composition made it.

**Placing.** A `transform` puts the middle of its picture at `center`, makes it `size` times
as large about its middle and turns it by `angle` there, counter-clockwise; a picture that is
flipped is flipped in its own frame first. A `merge` places its foreground the same way on its
background, and then merges the two. A `size` of 0 leaves nothing: a `transform` then gives no
picture (one that has a mask gives its picture as it came in where the mask is 0, and nothing
where it is 1), and a `merge` its background. What a picture does not cover is transparent.

**Sampling.** A picture that is moved is read between its four nearest pixels (bilinear), and
its edges are smoothed over a pixel, as a layer of the timeline is; where it is made smaller,
each pixel is made of up to 8 × 8 points of it, weighed as a tent, as a picture drawn smaller
is. There is no choice of filter (Fusion's Filter Method). A picture moved by a whole number of
its pixels, flipped, or turned by a quarter turn about a middle that lies between pixels the
same way across and down (a square picture, or one whose width and height are both even or both
odd), is read at the middles of its pixels, and comes out as it was, pixel for pixel.

**The merge.** Each pixel of the foreground as it lies is merged with the pixel of the
background under it by `merge.rs`, in its order: Alpha Gain, the Apply Mode (the formulas of
the composite modes of a Layer Mixer, with the weights of luma of the working space),
Subtractive/Additive (read in the `normal` mode alone), Burn In, the operator, and Blend. A
`merge` as it is at first is the over of a premultiplied foreground. A node that changes
nothing costs nothing: a `transform` as it is at first, a `merge` whose `foreground` gives no
picture or whose `blend` is 0 (it is its background), each whatever its mask, and a `merge` as
it is at first with no `background` and no mask (it is its foreground; with a mask it is its
foreground times the mask, and is drawn).

**While a shader is being made.** A monitor draws its frames without waiting for the shaders
of the card. Until the one that lays a foreground over a background is made (once for each
card, the first time a composition with a `merge`, a `transform`, a `tracker`, a
`planar_tracker` or a `text_plus` that has a mask that is drawn is shown), and the one that draws masks (once for each card, the first time a composition with a mask node, or with a
`background` that has a mask, is shown), a clip is shown as its source, without its
composition, and the frame is drawn again when they are made; an export, a still and a frame
drawn off screen wait for them. So it is with the one that mixes a blurred picture, the one
of the mosaics and the one of the keyers, each made the first time a composition with a
`blur`, a `mosaic` or a `delta_keyer` that is drawn is shown.

## Scopes

The video scopes of a monitor, as the Color page of DaVinci Resolve has them (pp. 3007–3022):
the waveform, the RGB parade, the vectorscope, the histogram and the CIE 1931 chromaticity
diagram. A client subscribes a scope to a monitor and is sent a picture of it for each frame
that the monitor shows; the agent reads the figures of the frame shown instead
(`scopes.statistics`). They are of an engine that is not `--headless` (one with monitors): in a
headless engine every `scopes.*` method is `-32601`, but `scopes.statistics` of a frame drawn off
screen (below).

**What is measured.** The frame as the monitor shows it, before the view maps it to its
display. For the timeline monitor, that is the frame composed with its grades: the signal that
an export writes, with the subtitles that the monitor draws over it. For the source monitor it
is the picture of the media alone, ungraded, composed as a timeline would show it: DaVinci's
scopes show the image of the viewer, on every page that has them (Media, Cut, Edit, Color and
Deliver, p. 692). R', G' and B' are signals from 0 to 1, 1 being the code 1023 of 10 bits
whatever the range of the file (DaVinci's data levels, p. 3008). A scope counts every pixel of
a frame of up to 4096 × 2160, one in two each way up to 8K, and one in four beyond.

**`scopes.subscribe`** `{"view", "settings"}` answers `{"scope_id", "size": {"width",
"height"}, "graticule", "settings"}`: the id of the scope (`"scope-<n>"`, of this connection
alone), the size of its pictures, its graticule, and the settings as they were taken, with every
field written. A connection may have 16 scopes at once (DaVinci's floating window shows 9).

**`scopes.set`** `{"scope_id", "settings"}` gives a scope of this connection other settings,
and answers as `scopes.subscribe`. Every frame sent after the answer is of the new settings.

**`scopes.unsubscribe`** `{"scope_id"}` answers `{}`, and no frame of the scope is sent after
the answer. The scopes of a connection are let go when it closes.

**Frames.** A scope is sent `scopes.frame` once it is subscribed or set, if its monitor has
something loaded (the monitor draws its frame again for it), and each time its monitor shows a
frame: playing, seeking or paused, and when a change of the grades changes what is seen. A
scope is sent at most **30 frames a second**. While its monitor shows frames faster, those in
between are passed over, and the last frame shown is always sent once its time comes, so a
scope rests on the frame that the monitor rests on. A scope is not sent another frame while its
last one has not been written to the client, so a client that reads slowly is sent fewer
frames, and is not closed for them. A paused monitor that shows nothing new sends nothing.

`scopes.frame` `{"scope_id", "view", "frame", "width", "height", "rgba"}` is sent to the
connection that subscribed the scope, and to no other. The protocol has one framing, lines of
JSON, and the picture is carried in it as thumbnails and waveforms are: `rgba` is the base64 of
`width × height × 4` bytes, RGBA of 8 bits, by rows from the top, opaque (the default waveform,
512 × 256, is 512 KiB, some 700 KB as base64). `frame` is the frame of the timeline, or of the
media for the source monitor. A scope is counted on the graphics card from the very texture
that the monitor shows, in the submission to the card's queue that follows the frame's own (the
compositor submits each frame by itself), and read back on a thread of the scopes, so that
neither monitor waits for it. When the card is lost, the scopes are made again on the next one;
a frame that cannot be counted or read is tried again a second later, or passed over for the
next frame shown.

**Settings.** `kind` and the kind's own fields side by side, then `signal` and `look`. Every
field but `kind` may be left out, and is then as this table says; a field that is not one of the
kind's is refused.

| field | kinds | default | values |
|---|---|---|---|
| `kind` | | (required) | `"waveform"`, `"parade"`, `"vectorscope"`, `"histogram"`, `"chromaticity"` |
| `width` | waveform | 512 | columns, 16–4096 |
| `width` | parade | 256 | columns of each of R, G and B, 16–1365; the picture is three times as wide |
| `width`, `height` | chromaticity | 512, 576 | 16–1024 each; x is 0–0.8 across and y 0–0.9 up, so 8 to 9 keeps their units alike |
| `levels` | waveform, parade | 256 | the height of the picture: levels of a signal from 0 to 1, 16–1024 |
| `channels` | waveform | `"luma"` | `"luma"`, or `"rgb"`: R, G and B over one another, white where they meet |
| `channels` | histogram | `"rgb"` | `"rgb"`, or `"yrgb"`: luma above them, each in a strip of its own |
| `scale` | waveform, parade, histogram | `"10-bit"` | `"10-bit"` (0–1023), `"percent"`, `"nits"`: on the curve of PQ, or of HLG on a display of 1000 nits where `signal.transfer` is `"hlg"` (p. 3009) |
| `size` | vectorscope | 256 | its side, even, 16–1024 |
| `zoom` | vectorscope | 1 | 1–8 (2 is DaVinci's 2X Zoom) |
| `tones` | vectorscope | `"all"` | `"all"`, `"low"` (luma below `low`), `"mid"`, `"high"` (luma above `high`) (p. 3020) |
| `low`, `high` | vectorscope | 0.30, 0.70 | 0–1, `low` not above `high` |
| `targets` | vectorscope | `"75"` | the boxes of colour bars: `"off"`, `"75"`, `"100"`, `"both"` (p. 3010) |
| `skin_tone` | vectorscope | `true` | whether the skin tone line is drawn, 123° from Cb |
| `bins` | histogram | 256 | 16–1024, the width of the picture |
| `height` | histogram | 256 | 16–4096, shared by its strips |
| `space` | chromaticity | `"rec709"` | the primaries of the signal: a gamut (`"rec709"`, `"rec2020"`, `"dci-p3"`, `"p3-d65"`, `"rec601-pal"`, `"rec601-ntsc"`), or `{"red": [x, y], "green", "blue", "white"}` |
| `gamuts` | chromaticity | `[{"name": "Rec.709", "primaries": "rec709"}]` | the triangles drawn, each `{"name", "primaries"}` with primaries written as `space` is; the first is the space's own as a rule, and the next one is to compare with (p. 3017) |
| `signal.project` | all | `true` where `signal` is left out | measure by the signal of the output space of the project's colour management, followed as it changes (the `luma` and `transfer` written are then Rec.709's, and not used); `false` to measure by `luma` and `transfer` |
| `signal.luma` | all | `"rec709"` | the luma coefficients: `"rec709"`, `"rec601"`, `"rec2020"`, or `[red, green, blue]`, red and blue above 0 and at most 0.5 |
| `signal.transfer` | all | `"rec709"` | a gamma of the model (`"rec709"`, `"gamma22"`, `"gamma26"`, `"gamma28"`, `"srgb"`, `"linear"`, `"st2084"`, `"hlg"`): what the chromaticity diagram makes the signal linear by, and the curve of a scale of nits |
| `look.mapping` | all | `"log"` | how a count is made a brightness: `"log"`, or `"gamma"` (2.2), which keeps more of the strong parts apart |
| `look.brightness` | all | 0.5 | 0–1; each 1/16 doubles the trace (DaVinci's slider of each scope) |
| `look.graticule` | all | 0.5 | 0–1: how brightly the graticule is drawn into the picture; 0 for none, the client then drawing `graticule` itself |

A scope whose settings leave `signal` out (or give `"project": true`) measures the timeline
monitor's frame by the luma coefficients and transfer of the project's output space (Rec.709 in
`DaVinci YRGB` and for a space of a camera; BT.2020 and PQ for `Rec.2100 ST2084`; of a bypassed
output, the timeline's), and is sent a frame by them as soon as a change of the colour
management changes them. The source monitor's are Rec.709. `scopes.statistics` measures luma
the same way; of a frame drawn off screen (`{timeline, frame}`), which is drawn through the same
input and output transforms as the monitor shows it, by its output space; of the picture at a
node, which is before the output transform, by the primaries of the timeline space.

**The graticule** is `{"width", "height", "lines": [{"from": [x, y], "to": [x, y], "colour":
[r, g, b]}], "labels": [{"at": [x, y], "text": "512", "colour": [r, g, b]}]}`, in pixels of the
picture from its top left corner; a label is written from `at`, its left at the middle of its
height. It holds the scale, the targets and the skin tone line, the spectral locus and the
triangles. It is given once for each settings, in the answer. The same lines are drawn into the
picture as brightly as `look.graticule` says, so that a picture reads alone (as when the agent
is shown it).

**`scopes.statistics`** `{"view", "bins"?}` (`bins` 16–1024, 256 unless given) measures every
pixel of the frame that the monitor shows now, on the card, and answers at once; it needs no
scope:

```
{"view": "timeline", "frame": 120, "width": 1920, "height": 1080, "samples": 2073600,
 "red": {"min", "max", "mean"}, "green": {...}, "blue": {...}, "luma": {...},
 "chroma": {"centroid": [cb, cr], "spread": [σcb, σcr], "radius", "saturation", "hue"},
 "percentiles": {"red": {"1", "50", "99"}, "green": {...}, "blue": {...}, "luma": {...}},
 "histogram": {"bins": 256, "red": [n, ...], "green": [...], "blue": [...], "luma": [...]}}
```

- Signals are from 0 to 1, or beyond where the frame is: `min` and `max` are its true extremes.
- Luma and chroma are made with Rec.709's coefficients until the colour settings of the project
  say otherwise.
- `chroma` is in Cb and Cr, from −0.5 to 0.5 within the gamut, as the vectorscope shows it
  unzoomed. `centroid` is their means (a cast where it is off the centre), `spread` their
  standard deviations, `radius` the root mean square distance from the centroid, `saturation`
  the mean distance from the centre, and `hue` the angle of the centroid in degrees
  counterclockwise from Cb (0–360; the skin tone line is at 123).
- A percentile is the signal of the bin below which that share of the pixels is.
- The same frame gives the same figures, to the last bit.

**Off screen, and at a node.** `scopes.statistics` `{"timeline": "t1", "frame": n, "bins"?}`
measures that frame of that timeline drawn off screen, as an export draws it (graded, without
subtitles; see Samples and the pointer, in The view): in a headless engine too, as an agent that
runs its own engine reads the figures of a shot. With `"grade": target, "node": "n1", "at"?:
"input" | "output" | "key"` (and `"clip"?` for a grade of a group), with `{"view": "timeline"}` (the
timeline and frame that the timeline monitor shows) or with `timeline` and `frame`, it measures
the picture that goes into the node or comes out of it, drawn as The picture at a node says (the
Auto Color of a node, and the histogram of the Curves palette, p. 3110). The answer is as above,
with `"timeline"` beside `frame`, `"node": {"grade", "node", "at"}` for a node, and `view` only
where a monitor was named. Refused with `-32602` for both or neither of `view` and `timeline`
with `frame`, the source monitor with a node (`reason: "node"`), `at` or `clip` without a node,
and the refusals of The picture at a node; with `-32004` `not_loaded` where the timeline monitor
shows no timeline.

With `"fusion": {"clip": "c1", "node"?: "n4"}`, and `timeline` and `frame`, it measures the
picture of that node of the composition of that clip, drawn off screen as the Fusion view shows
it (see The Fusion view, in Comparisons in the viewer), through the output transform, as the
scopes of the monitor measure the view. The answer has `"fusion"`, the view as it is told.
Refused as `view.sample` with `fusion` is: `clip`, `wrong_track`, `node`, and `{"reason":
"fusion"}` with `view` or with a node of a grade.

**Refusals.** `-32602` for params that are not the method's; with `data` `{"reason":
"settings", "message"}` for settings that cannot be read or are out of range, `{"reason":
"missing", "scope_id"}` for a scope that is not this connection's, `{"reason": "too_many",
"most": 16}`, and `{"reason": "bins"}`. `scopes.statistics` is `-32004` with `{"reason":
"not_loaded"}` when the monitor shows nothing, and with `{"reason": "draw"}` when the frame could
not be measured (the card was lost: ask again).

## Comparisons in the viewer

The timeline monitor can show its frame compared with a reference, as the viewer of the Color
page of `DaVinci Resolve` does (Reference Manual p. 2999–3006, 3260–3261): a wipe of the frame
(A) against one reference (B), or a split screen of up to 16 pictures in a grid. It is of the
monitor alone: an export renders the timeline as it is, whatever is compared. The methods are of
an engine that is not `--headless` (`-32601` there). A wipe and a split screen are one at a time:
setting one turns the other off; turning one off leaves the other as it is. Each method answers
what is compared now, and the monitor draws its frame again at once where it is not playing.

**`viewer.wipe`** `{"on"?, "style"?, "position"?, "angle"?, "softness"?, "border"?,
"border_color"?, "invert"?, "gain"?, "reference"}` sets the whole wipe (what is left out takes its
default, not what was set before); `{"on": false}` turns it off.

| Field | Default | What it is |
|---|---|---|
| `style` | `"horizontal"` | `"horizontal"` (an upright border, A on the left), `"vertical"` (a level border, A above), `"diagonal"` (a border at `angle`), `"mix"`, `"difference"`, `"box"` (A in a box about the centre, B about it), `"venetian_blind"`, `"checkerboard"` |
| `position` | 0.5 | 0–1: where the border is across the canvas (1: all A, 0: all B, its softness included); the size of the box (1: all A); the share of B of a mix; the size of the strips (a pixel at 0, half the canvas at 1) and the width of the checks (a check is an eighth of the canvas high) |
| `angle` | 45 | −360–360: of `"diagonal"`, the degrees of its border from upright, turned clockwise |
| `softness` | 0 | 0–1: the width of a straight ramp across the border, as a share of the shorter side of the canvas (lines and box) |
| `border` | 0 | 0–64: the width of a line drawn on the border, in pixels (lines and box) |
| `border_color` | `[1, 1, 1]` | the R'G'B' of that line, each 0–1 |
| `invert` | false | the sides swapped (Invert Wipe): B where A was |
| `gain` | 1 | 0–100: of `"difference"`, which shows `\|A − B\| · gain` (black where they are alike), opaque |

A wipe at 0 or 1, and a mix at 0 or 1, show A or B exactly. The Alpha style is not done (it needs
the alpha output of the node graph). Softness, the border line and the gain are not in the manual
for the viewer and are off unless set.

**References** (`reference` of a wipe, each of `items` of a split screen):

- `{"kind": "still", "path"}`: a picture file (PNG, TIFF, OpenEXR; the first picture of the
  file), read when the method is called, shown as it is stored (a still holds its grade),
  fitted to the canvas. It is not graded again. `{"kind": "still", "still": "s3"}` names a still
  of the Gallery by its id instead (see The Gallery): its picture is read the same way, and the
  answer gives the reference with the `path` the engine found; a still not in the Gallery (or an
  id of no still, or both `still` and `path`) is `-32602` `{"reason": "still", "still"}`.
- `{"kind": "frame", "frame"}`: the timeline at that frame (held within it), graded as it is
  there. It stays where it is as the playhead moves.
- `{"kind": "clip", "clip", "frame"?: 0}`: the timeline at `frame` frames from the first frame of
  `clip` (held within the clip), as Wipe Timeline Clip shows another clip.
- `{"kind": "neighbour", "side": "previous" | "next", "steps"?: 1, "current"?: "c2"}`: the clip
  before or after the current one (`steps` 1–7 clips away, 1 where left out: 2 is the clip two
  before or after, as the Neighbor Clips split screen shows "the previous two clips", p. 3004), at
  the same offset from its first frame as the playhead is from the current clip's (held within
  it); it follows the playhead, as a timeline wipe ganged with the current clip does. The current
  clip is `current` where it is given (the clip that the client shows as current), else the one on
  top at the playhead; clips are in the order of their start, then of their track from V1 up.
  `steps` is written back only where it is not 1.
- `{"kind": "current"}` (a split screen only): the frame of the playhead.
- `{"kind": "black"}` (a split screen only): a black cell, as Neighbor Clips leaves one where
  there is no clip (before the first, after the last), since a neighbour that is not there is
  refused when it is set.

A reference of the timeline is drawn as the frame is (its media read, not proxies; each clip and
the timeline graded at that frame; no subtitles). One that is not there where the playhead has
moved (the clip before the first) is black. What was drawn is kept until the project changes, or
the frame that it is, so a wipe while playing costs a pass over the frame (under 0.4 ms at 4K on
an RTX 4080 Laptop).

**`viewer.split`** `{"on"?, "items", "selected"?, "outline"?: true}`: 1–16 items, laid in a grid
in reading order, as many columns as the square root of their number rounded up and as many rows
as they need; each fitted into its cell keeping its shape, black about it. The item at
`selected` is outlined in grey where `outline` is true. The modes of `DaVinci Resolve` (Selected
Clips, Selected Still Images, Neighbor Clips, Playheads, Current Group) are lists of items that
the client makes; those of grades, LUTs and versions applied to the current clip are not done.

**What it answers.** `{"mode": "off"}`, `{"mode": "wipe", "wipe": {every field, "reference"}}`
or `{"mode": "split", "split": {"on", "items", "selected"?, "outline"}}`. A reference of the
timeline is given with `"at"`: the frame of the timeline it shows now, or `null` where there is
none. That `at` is of the moment of the answer: as the playhead moves (playing), the **timeline
state** tells `compared`, the frame of the timeline that each reference shows for the frame shown
now, in their order (one of a wipe), `null` for one that is no frame of the timeline (a still,
the frame shown, black, a neighbour beyond the ends), told with the frame as the state is told
(at most 30 times a second while playing), and at once when a wipe or split screen is set; left
out where nothing is compared. A wipe of `"steps": 2` before frame 61 of the blue clip of green,
red and blue of 24 frames each: `"compared": [13]`.

**The scopes** (`scopes.*`) and `transport.frame_digest` measure what the viewer shows: the
comparison, where there is one.

### Highlight

**`viewer.highlight`** `{"mode": "off" | "highlight" | "bw", "grade"?: target, "node"?: "n1",
"monitor"?: "timeline"}` shows the key of a node on the timeline monitor in place of its picture,
as the Highlight modes of the viewer do (pp. 3170–3171): Shift-H is `highlight`, Alt-Shift-H
`bw`, and the page sends the grade and the node chosen in the node editor, again whenever another
is chosen. It answers `{"monitor": "timeline", "mode", "grade"?, "node"?}` (the mode now), and
the monitor draws its frame again at once where it is not playing. It is of the preview alone: an
export, a frame drawn off screen (`view.sample` and `scopes.statistics` of a timeline and frame)
and the references of a wipe are drawn as they are; the comparison of a wipe or a split screen,
and the scopes, are of the frame as it is shown, highlighted. A still grabbed is of the frame as
it is graded, not highlighted (see Grabbing). The timeline state tells the mode (`highlight`, see
Grades in the picture). It is of the monitor, which the pages share: the desktop shows it on the
Color page alone, and turns it off as that page is left. A `--headless` engine answers
`-32601`.

- **`highlight`**: the picture where the node's key is, and a flat grey (0.5) where it is not,
  "the selected portion of the image with the original colors, and the unselected portion of the
  image with a flat gray", mixed by the key; the picture is the frame shown, every grade and
  transform done, so the adjustments are seen as they are made. The grey is put in place in the
  node's grade: the grades after it (a group's post-clip grade, the timeline's) and the output
  transform do to it what they do to the picture, and with none of them, as in a project of
  `DaVinci YRGB` whose timeline is not graded, it is flat. Layers that are not of the grade (a
  clip's other layers, for a node of a clip's grade) are shown as they are. A node with no key of
  its own (a corrector without a qualifier or a key linked into it; a parallel or layer mixer) is
  shown alone instead: "if you turn on Highlight while you're selecting a node with no key, then
  only the currently selected node is output" (p. 3171), the node's picture in place of its
  grade's, the rest as it is.
- **`bw`**: the key itself, a "high-contrast" highlight, white where it is full and black where
  it is none. For a node of a clip's grade, or of its group's grades, only the layers of those
  clips are drawn (opaque), without the grades after it, the timeline's grade, the output
  transform or subtitles; for a node of the timeline's grade, every layer, the timeline's grade
  showing the key, and no output transform or subtitles.
- A node that its grade does not run through (no such node, a grade that is not complete, a grade
  of another timeline, a clip not shown) leaves the picture as it is: the mode stays on, and shows
  the node again once it is there.
- **Refusals**: `-32602` for params that are not the method's, with `data` `{"reason":
  "monitor"}` for the source monitor (it shows no grade) and `{"reason": "node"}` for a mode on
  without both `grade` and `node`.

### The Fusion view

**`viewer.fusion`** `{"clip": "c1" | null, "node"?: "n4", "monitor"?: "timeline"}` has the
timeline monitor show **the picture of one node of the composition of a clip, alone**, in place
of the frame of the timeline, as the viewers of the Fusion page of `DaVinci Resolve` show the
node that is viewed; `{"clip": null}` has it show the frame of the timeline again. `clip` is
always written. It is how a page looks at a node while it edits a composition (see
Compositions), and how it learns where the picture of the composition lies in the frame, to
draw the controls of a node over it (`view.overlay`) and to read the pointer on it
(`view.pointer`). It answers `{"monitor": "timeline", "fusion": {...} | null}`, the view as it
is now, and the monitor draws its frame again at once where it is not playing. A `--headless`
engine answers `-32601`: it has no monitor (a frame off screen is drawn there, see below).

```json
{"monitor": "timeline", "fusion": {
  "clip": "c1", "node": "n4", "shown": true, "canvas": [1920, 1080],
  "size": {"width": 1440, "height": 1080},
  "picture": {"x": 240.0, "y": 0.0, "width": 1440.0, "height": 1080.0}}}
```

- **The node.** `clip` is a clip of a track of picture of the timeline that the monitor shows,
  and `node` a node of its composition, by its id: the monitor shows the picture of that node,
  made of the node and of everything that leads to it, and of nothing after it, each node as it
  is at the frame of the keys of the clip, as The picture at a node is of a grade. The node need
  not be one that the `media_out` reads: a mask that is not linked yet, and a branch that is not
  merged yet, have their pictures as any node has. Without `node`, or with the id of the
  `media_out`, it is what comes out of the composition. A `media_in` shows the source of the
  clip; a mask node the picture that it is, white premultiplied by its mask, so that over the
  black of the frame it is the mask itself in R, G and B; a node that is passed through what it
  hands on, the picture of its first input, and black where it has none; a node that reads
  nothing that gives a picture, black. A clip that has no composition is viewed as though it
  had the one that a clip has at first, a `media_in` `MediaIn1` linked to a `media_out`
  `MediaOut1`: it shows its source, and those are the ids that it may be given.
- **What is not drawn.** Nothing of the timeline but that picture: not the other layers, not
  the subtitles; not the stabilizer of the clip (see The stabilizer), nor its `transform`, its
  `crop`, its `composite` mode or its opacity, its fades or the transition that it is in; and
  no grade: not the clip's, not its group's, not the timeline's. The source of the clip goes
  through its input transform before
  the composition, as it always does, and the frame through the output transform of the
  project (with its Output LUT) after it, and the view shows the Color Viewer LUT where
  `viewer.lut` has it on: the colour is that of the timeline's picture without its grades.
- **Where it lies.** The picture is of the size of the composition, `size` (that of the source
  of the clip, see Compositions; of a title and of a colour, that of the timeline), and it is
  fitted whole into the frame of the timeline, as large as it fits, its shape kept, in the
  middle, as the source of a clip that is not moved is fitted: a picture less wide than the
  frame has black at its left and right, one less high black above and below it. What is
  transparent in the picture shows black too: there is no checkerboard. `picture` is the
  rectangle that it lies in, `x` and `y` of its top left corner and its `width` and `height`,
  in the pixels of the frame drawn from its top left corner, those in which `view.pointer`
  tells `x` and `y`, `view.sample` takes them and `view.overlay` takes its points; they need
  not be whole numbers. `canvas` is the width and the height of that frame, those of the
  timeline, as `view.overlay` takes `canvas`. A place of a composition, a share `(u, v)` of the
  width and of the height of its picture from its lower left corner, `v` up (see Coordinates,
  in Compositions), is at `x + u · width` and `y + (1 − v) · height` of the frame: the middle of
  a picture of 1440 × 1080 in a timeline of 1920 × 1080 at `(960, 540)`, and its `(0.25,
  0.75)` at `(600, 270)`. The pictures of the composition are drawn at the pixels that are seen
  (see Sizes, in Compositions in the picture).
- **`shown`** is whether the picture is drawn at the frame shown: the clip is seen there (the
  playhead is on it, it and its track are on, and its media is in the project) and the node is
  in its composition. Where it is not, the frame is black, and the view stays on: it shows the
  picture again when there is one. `size` and `picture` are told while the clip is in the
  timeline, whatever the frame, and are left out once it is not.
- **The state.** The timeline state tells the view as the method answers it (`fusion`; left out
  while the view is off), at once when it is turned on or off, and again whenever it changes:
  as the playhead comes on the clip or leaves it, and as the project changes the size of the
  timeline or of the source of the clip, or takes the clip or the node away. An edit of the
  composition is drawn at once where the monitor is not playing, as an edit of a grade is,
  and from the next frame where it plays. Playing and scrubbing show the view frame by frame;
  the sound of the timeline plays as it does. The view is of the monitor, not of the project:
  it changes no revision and no history, and it is let go of when a timeline is loaded or
  unloaded.
- **With the other modes.** While the Fusion view is on it is all that the monitor shows: a
  Highlight mode, Bypass Color, a Live Preview of a LUT, and a wipe or a split screen are not
  drawn (`compared` is left out of the state), and each is as it was set once the view is
  turned off; they may be set meanwhile. The Window controls of the Color page are not drawn
  over it. The scopes, `view.sample` and `transport.frame_digest` of the monitor are of the
  frame as it is shown, the view. A still grabbed is of the frame of the timeline as it is
  graded (see Grabbing); an export, a thumbnail, the references of a wipe and a frame drawn
  off screen without `fusion` are of the timeline as it is.
- **Off screen.** `view.sample` and `scopes.statistics` of a `timeline` and a `frame` take
  `"fusion": {"clip": "c1", "node"?: "n4"}` and draw the same picture off screen, whatever the
  monitor shows and in a headless engine too (see Samples and the pointer, and Scopes); their
  answers have `"fusion"`, the view as it is told above.
- **Refusals**: `-32602` for params that are not the method's, with `data` `{"reason":
  "monitor"}` for the source monitor (it shows media, and no composition); `{"reason": "clip",
  "clip"}` for a clip that the timeline shown has not; `{"reason": "wrong_track", "clip"}` for
  a clip of sound, which has no composition; and `{"reason": "node", "node"}` for a node that
  the composition of the clip has not (every node has a picture to view, the `media_out` that
  of the composition). A view that is turned on while the monitor shows no timeline is `-32004`
  with `{"reason": "not_loaded"}`. A call that is refused changes nothing. A clip or a node
  that is taken away while the view is on is not refused: the frame is black (`shown` false)
  until it is there again or another is viewed.

### Bypass Color

**`viewer.bypass`** `{"on": true | false, "monitor"?: "timeline"}` shows the timeline monitor's
picture without its grades, or with them again: Bypass Color of the viewer's title bar (Bypass
Color and Fusion, p. 2987; View › Bypass Color and Fusion; Shift-D on the Cut and Edit pages, pp.
504, 550, which the desktop takes on the Color page too; the compositions of clips are not
bypassed here, see Compositions). Every
grade is left out (each clip's, its group's pre-clip and post-clip grades, Shot Match with them,
and the timeline's); the input and output transforms of colour management, the project's Input
and Output LUTs and the Color Viewer LUT stay, so the picture is the media as the project
manages its colour. While it is on, a Highlight mode shows the picture as it is. It answers
`{"monitor": "timeline", "on"}` (the setting now); the monitor draws its frame again at once
where it is not playing, and the timeline state tells it (`bypass`, see Grades in the picture).
It is of the preview alone, as Highlight is: an export, a frame drawn off screen, the
references of a wipe and a still grabbed (see Grabbing) are graded. It is of the monitor and is
kept from page to page, as `DaVinci Resolve`'s is on the Cut, Edit and Color pages (pp. 550,
672): the desktop shows it and turns it on each. A `--headless` engine answers `-32601`; `-32602` for params
that are not the method's, with `data` `{"reason": "monitor"}` for the source monitor.

**Refusals.** `-32602` for params that are not the method's, with `data` `{"reason": "range"}`
for a value out of its range (or no items, more than 16, or `selected` not one of them),
`{"reason": "reference", "reference"?}` for a wipe that is on with no reference, with `current`,
or with a reference not found in the timeline (no such clip, or none before the first or after
the last), and `{"reason": "still", "path", "message"}` for a still that cannot be read. A
reference of the timeline needs a timeline loaded: `-32004` with `{"reason": "not_loaded"}`
otherwise. A refused call changes nothing.

### Live Preview and the Color Viewer LUT

**`viewer.preview`** `{"grade": target, "node": "n1", "lut": "Film/Look.cube", "frame"?: n,
"on"?: true, "monitor"?: "timeline"}` shows on the timeline monitor what the LUT `lut` of the
library (named as `luts.list` names it) would do in place of the LUT of the node `node` of the
grade `grade`: Live Preview of the LUT browser, which "will display how the current clip will
appear with the LUT you select applied to the currently selected node of the current grade"
(p. 3411). `{"on": false}` ends it, and so does the end of the connection that turned it on last,
which no client would be left to end otherwise (another connection that turned it on before, or
one that never did, ends nothing as it ends). The frames are drawn from a copy of the project whose node has
that LUT, as `set_node` of `{"lut"}` would make it, and nothing else: the project, its revision
and history, and every other client are as they were, and an export, a frame drawn off screen
(`view.sample` and `scopes.statistics` of a timeline and frame, `luts.preview`,
`timeline.thumbnail`), the references of a wipe and a still grabbed (see Grabbing) are of the
project as it is. What the monitor shows (the comparison of a wipe, the scopes, `view.sample`
and `transport.frame_digest` of the monitor) is the frame as it is previewed. `frame`, where it
is given, is the frame of the timeline shown while the monitor is still (Hover Scrub Preview,
"the duration of the current clip in both the thumbnail and Viewer", p. 3259): `shown` of the
state is it, the playhead (`frame`) stays where it is, and playing shows the playhead's frames.
A node that cannot take the LUT (one that is not there, a node that is not a corrector, a locked
node) leaves the picture as it is, the preview staying on, as a Highlight mode does. It answers
`{"monitor": "timeline", "preview": {...} | null}`, the monitor draws its frame again at once
where it is not playing, and the timeline state tells it (`preview`). Bypass Color, which leaves
every grade out, leaves the previewed LUT out too. Refusals: `-32602` for params that are not
the method's, with `data` `{"reason": "monitor"}` for the source monitor, `{"reason": "lut"}`
for a preview on without its grade, node and LUT, and `{"reason": "name"}` for a LUT not named
relative to the folders of LUTs; a `--headless` engine answers `-32601`.

**`viewer.lut`** `{"on": true | false, "monitor"?: "timeline"}` puts the project's Color Viewer
LUT (`viewer_lut`, What colour management does to the picture) on the view of the timeline
monitor, or leaves it off: "The Color Viewer Lookup Table options … only affect the GUI Viewer in
the Color page. They do not affect the viewers in the Edit page" (p. 672). The engine does not
know which page its view is on: it shows the LUT until it is told not to, and the desktop turns
it off on every page but the Color page and on again there. It answers `{"monitor": "timeline",
"on"}`, the view shows the frame again at once where it is not playing, and the timeline state
says `viewer_lut: false` while it is off. Nothing but the view ever has the Color Viewer LUT.
Refusals as `viewer.bypass`'s.

## The Gallery

Stills of the timeline monitor, with the grades that made them, kept in albums, as the Gallery
of the Color page of `DaVinci Resolve` keeps them (Reference Manual ch. 141–142, pp. 3256–3297,
3393). Two galleries, neither in `project.json` and neither undone by `history.undo` (the
Gallery is apart from the project's history; a still deleted is restored by `still.restore`):

- **The project's**, in `<project>/gallery`: its still albums (ids `a1`, `a2`, …; stills `s1`,
  `s2`, …), "available only to the project in which they were saved" (p. 3266). It starts with
  one album, `Stills 1` (p. 3265).
- **The PowerGrades**, shared by every project of the user (p. 3266): in the folder that
  `COLUMBINA_POWERGRADES` names (absolute), else `%COLUMBINA_HOME%\powergrades`, else
  `%USERPROFILE%\.columbina\powergrades` (`$HOME` elsewhere). Its albums are `pa1`, …, its stills
  `ps1`, …; it starts with `PowerGrade 1`. Every engine of the user reads and writes it, one
  change at a time (a lock folder `.lock` in it, waited for at most 5 s, and taken over after
  30 s as left by an engine that ended).

Each holds `gallery.json` (`{"format": 1, "next": n, "albums": [{"id", "name", "stills": [ids in
order], "memories"?: true}], "recycled"?: [{"id", "album", "at"}]}`), and in `stills/` for each
still `<id>.json` (what it holds, below), its picture `<id>.png` or `<id>.exr`, and
`<id>.thumb.png` (at most 270 high, R'G'B'A of 8 bits); in `recycle/` the files of the stills
deleted that can be restored (see Albums and stills). Ids are never given twice in a gallery,
nor taken back from a still deleted. A still is named by its id only.

`format` 2 adds `recycled` and `"memories": true` to format 1, whose engines read no field they
do not know. An index is written as format 2 only while it holds one of them, else as format 1,
so that the PowerGrades, which every engine of the user shares, stay readable by an engine of
format 1 until a still is deleted from them. An engine reads formats 1 and 2, and refuses any
other (`-32002` `{"reason": "gallery", "path", "message"}`, the message naming the formats it
reads).

### What a still holds

`still.get` gives it whole; `gallery.list` and the other methods give it without `grades`,
`frozen`, `keyframes` and `color`, and with `source` cut to its ids, frames and timecodes, and
`grades` as `{"clip": bool, "timeline": bool}`.

| Field | What it is |
|---|---|
| `id`, `album` | its id, and the album it is in |
| `name` | its number, Track.Shot.Version (pp. 3258, 3261): the track of picture of its clip (V1 is 1), the clip's place in the order of the thumbnail timeline (by start, then track from V1 up; from 1), and 1 (versions are not done); `""` where it is of no clip or was imported |
| `label` | what it is labelled (Change Label, p. 3262), at most 100 characters: `""` at first (of an import, the name of its file) |
| `created` | when it was grabbed or imported, RFC 3339 in UTC |
| `image` | `{"file", "format": "png" \| "exr", "width", "height"}` |
| `level` | which grade of its clip `grades.clip` is: `clip`, or its group's `pre_clip` or `post_clip` (the Node Editor's mode when it was grabbed, p. 3306) |
| `grades` | `{"clip": grade \| null, "timeline": grade \| null}`: the grade of its clip at `level` (null where it is of no clip) and the timeline's (null where the timeline's has no node: "if one is applied", p. 3286), with their keys |
| `frozen` | the same grades without keys: each keyed setting at the value of its key at the frame grabbed or the nearest before it (the first, before them all), "whatever parameter values are contained by the next keyframe to the left of the position of the playhead" (p. 3393: halfway between keys of 50 and 0, 50) |
| `keyframes` | of each grade, `null` or `{"counts", "rate", "start", "last", "frames", "from_start"}`: what frames its keys count (`source`: of the clip's media, at the media's rate; `clip`: of a title, colour or still clip from its first; `group`: of whatever clip a group's grade is on; `timeline`), from what `start` (the frame of the source at the clip's in point, or 0) to what `last` (of `source` only; of a clip with speed points, the first frame of its media that it shows and the last, wherever in the clip), the frames of its keys, and the same counted from `start`: the keys "reference the source timecode, or start frame of the original clips" (p. 3393) |
| `source` | where it came from (Still Properties, p. 3258): `project` (`""`, kept for later), `timeline` `{"id", "name", "rate"}`, `frame` and `record_timecode` (`HH:MM:SS:FF`, not drop frame, of a whole number of frames a second, the rate rounded up), `clip` (the clip as the project had it, its grade left out), `media` (as the project had it, or null), `group`, `track`, `shot`, `source_frame` (the frame its keys count there) and `source_timecode` (of `source_frame` at the media's rate, from the start of the media, which has no timecode of its own; null of a clip of no media); null of an imported picture |
| `color` | the project's `color` when it was grabbed |
| `imported` | of an imported still, the path it was taken from |

**Its picture** is what the viewer shows of the frame, after the output transform, as half
floats: of image A, never the wipe or split screen it is compared with, and with no subtitles.
It is written as a PNG of R'G'B' of 16 bits (each value of 0..1 times 65535, rounded) where every
value is within 0..1, and as an OpenEXR of half floats (channels B, G and R, uncompressed,
`INCREASING_Y`), every value as it is, where one is not (an output of scene-linear light, values
above white); `format` `"png"` or `"exr"` chooses instead (a PNG clamps). An HDR output of PQ or
HLG codes is within 0..1, and is kept as a PNG. `DaVinci Resolve` saves a DPX (p. 3259), which is
not done. A wipe shows a still as it is stored (see Comparisons in the viewer).

### Grabbing

`still.grab` (Grab Still, Ctrl+Alt+G, p. 3257) takes the frame that the timeline monitor shows
into `album` (the project's first album where it is left out); of the clip `clip` (the one the
client shows as current), else the one on top at the playhead; its grade at `level` (the Node
Editor's mode; `pre_clip` and `post_clip` need the clip in a group, `-32602` `{"reason":
"ungrouped", "clip"}` otherwise). A frame of no clip is grabbed with no clip grade. It needs the
timeline monitor: `-32601` in a headless engine; `-32004` `{"reason": "not_loaded"}` where no
timeline is loaded, `{"reason": "draw"}` where the frame cannot be read back. A still keeps
"that clip's embedded grade" (p. 3256), and the manual says nothing of Bypass Color or the
Highlight modes at a grab: where either shows the frame otherwise, the frame is drawn again
aside, graded and not highlighted, for the still alone (no view or scope sees it), and the
monitor goes on showing it as it did. So it is where the monitor shows the Fusion view
(`viewer.fusion`): the still is of the frame of the timeline, not of the picture of a node.
`view` is
`"timeline"` (`-32602` `{"reason": "view"}` otherwise). Grab All Stills, Grab Missing Stills and
One Still Per Scene are not done. Each grab is logged as `still_grabbed` `{"width", "height",
"format", "read_ms", "written_ms"}`: of a frame of 3840 × 2160 (66 MB of half floats), a release
build reads it back in some 30 ms and writes it in some 0.3 s as a PNG (deflated fast) or 0.2 s
as an OpenEXR (RTX 4080 Laptop).

**A still of a photo.** `still.grab {"photo": "p1", "album"?, "format"?}` grabs photo `p1` (the
Color page as it grades a photo) in place of the frame of the monitor: the current version of the
photo drawn apart from the monitors, as `photo.thumbnail` draws it, graded and framed, through the
output transform, never highlighted, bypassed or compared, its longer side 3840 pixels at most (a
photo longer than that drawn smaller, a shorter one at its own size). It needs no monitor, and so
works in a headless engine too. It holds the grade of the version, node of the Photo tab and all,
as its clip grade, in `grades.clip` and in `frozen.clip` alike (a photo has no keys), no timeline
grade, `keyframes` `{"clip": null, "timeline": null}`, `level` `clip`, and an empty number (`name`
`""`); its `source` has no timeline, frame, clip, group, track or shot (each `null`), the media
that the version starts from as `media`, and `photo` `{"id", "version", "name"}`: the photo, the
place of its version and the version's name. `gallery.list` gives the id of the photo as
`source.photo`. A `clip`, or a `level` other than `clip`, with a photo is refused (`-32602`
`{"reason": "photo"}`); a photo that is not there is `{"reason": "missing", "photo"}`; one whose
file cannot be read is refused as `media.thumbnail` refuses media (`-32002`), nothing kept. Applied
to a photo (`still.apply` with `{"level": "photo", ...}`), its grade is put in place whole, as
`copy_grade` puts one, or, with `keep_photo_node`, after the photo's own node of the Photo tab,
without the still's; to a clip, without its node of the Photo tab.

### Applying a still's grade

`still.apply` sets the grades of `to` (targets as in Grades) from the still, as one transaction:
one `set_grade` of each target (each once), worked out while the project is locked, so one undo
step, answered and told as `transaction.apply` is (with `revision` as there). It is worked out
exactly as `copy_grade` and `append_node_graph` work out a grade of the project, from the still's
grade given whole. A timeline's grade
takes the still's timeline grade, any other its clip grade: which grade is applied depends on
the Node Editor's mode, and a group's grade takes the clip grade (p. 3287). A still without that
grade is refused (`-32001` `{"reason": "no_grade", "still", "grade"}`).

- `mode` `"apply"` (Apply Grade, p. 3290; the default): the grade in place of the target's, as
  `copy_grade` sets it: the ids of its nodes kept; with `preserve_nodes` N (0–10, Copy Grade:
  Preserve number of nodes, p. 3285) a target of at least N nodes keeps its first N in place of
  the first N of the still's, each of their kind and inputs (`wrong_node` otherwise; a still of
  fewer nodes is `out_of_range` `preserve_nodes`). With `keep_photo_node: true` (the Color page
  grading photos), a photo keeps its own node of the Photo tab, the still's grade going after it
  without one of its own, and N counts the nodes after it, as `copy_grade` with `keep_photo_node`
  does (see The Photo tab); of an append, which never appends a node of the Photo tab, it changes
  nothing.
- `mode` `"append"` (Append Node Graph, p. 3290): its nodes after the target's, chained as
  `append_node_graph` chains them, with new ids, and those that lie somewhere of their own moved
  right of the target's nodes as `append_node_graph` moves them. `preserve_nodes` is of applying
  (`-32602` `{"reason": "preserve_nodes"}`).
- `keyframes` (Apply Grades Using, pp. 3264, 3287; `"none"` by default, as the Gallery's own
  setting): `"none"` sets `frozen` (No Keyframes); `"source_timecode"` and `"start_frame"` set
  `grades` with its keys put on the frames of the target as `copy_grade` puts them, from the clip
  the still came from (`source.clip`, `source.media`): to the same time of the source, or as far
  from the start; where the two show no time of the source alike (or one has no source), from
  the start. A grade of a group, and one applied to a group, keeps its keys where they are.

Applied, the ids of the still's nodes are kept where the project could have made them, as
`copy_grade` keeps them; one of the engine's shape that this project has not made yet (of a still
of another project, a PowerGrade) is given a new id of the engine's, in the order of the nodes.
Appended, every node is given a new id of the engine's, as `append_node_graph` gives them.

`grade.append_node` is Append Node to Selected Clips (Color menu, p. 3297): the node `node`, a
corrector, of the grade `from`, alone, after the end of each grade of `to`, chained and given a
new id as above, its keys put as `keyframes` says (`"source_timecode"` by default, as
`copy_grade`). With `"none"` (No Keyframes, p. 3393) each keyed setting of the node is the value of
its key at the frame `at` of the timeline (the playhead; for a clip's grade, the frame of its
source there) or the nearest before it, and of its first key where `at` is left out. `at` is
of No Keyframes alone: given with `"source_timecode"` or `"start_frame"` (or no `keyframes`), it
is refused (`-32602` `{"reason": "at"}`). One `set_grade` of each, one undo step.

Refusals are those of a transaction (`-32001`, the project as it was): `{"reason":
"out_of_range", "what": "to" | "preserve_nodes"}`, `{"reason": "missing", "what": "timeline" |
"clip" | "group" | "node", "id"}`, `{"reason": "wrong_node", "node", "kind"}`, `no_grade`, and
those of the `set_grade` worked out.

### Albums and stills

- `gallery.list`: the project's albums, then the PowerGrade albums at the bottom (p. 3265), each
  `{"id", "name", "kind": "stills" | "powergrade", "stills"}` with its stills in order, and apart
  from them the project's album of the memories (`memories`, `"kind": "memories"`, or null where
  there is none), which the Gallery does not show; the one album where it is named, the memories'
  too.
- `gallery.thumbnail`: the thumbnail of a still `height` high (1–270, 90 by default, at most its
  own), as `media.thumbnail` answers.
- `gallery.album.create`: an album of the project (`"stills"`, the default) or of the
  PowerGrades, named `name` (1–100 characters), else `Stills N` or `PowerGrade N`, N one more
  than the most of that name ("numbered incrementally", p. 3265). `"memories"` gives the
  project's album of the memories A–H (pp. 3271–3272), made the first time (named `name`, else
  `Memories`): one a project, kept as a still album is, not listed among the albums, and taken by
  a grab or an import only where it is named. `gallery.album.rename` renames one;
  `gallery.album.delete` removes one with its stills for good (Remove Current Album, p. 3265), but
  not the last of its gallery that the Gallery shows (`-32001` `{"reason": "last_album",
  "album"}`; the manual says so of the PowerGrades, and the project keeps one too, for a grab to
  go into).
- `still.label` (Change Label; at most 100 characters, may be empty); `still.delete` (Delete
  Selected, p. 3258), every id checked first: each taken out of its album, its files moved into
  the gallery's `recycle/`, and where it was kept, so that it can be undone; a gallery keeps so
  the last 64 stills deleted, and one deleted before them is deleted for good, but never one of
  the same call, so that a call is always restored whole, however many it deletes. The index is
  written before the files are moved: where a file cannot be moved (another program holds it
  open), those moved are put back, the index is as it was and the call is refused (`-32002`
  `{"reason": "gallery"}`), nothing deleted; where the engine ends between the two, the gallery
  is set right the next time it is opened (logged as `gallery_settled`). A still of the album of
  the memories is deleted for good and takes none of the 64 places: it goes when its memory is
  saved over or cleared ("the previous memory is overwritten", p. 3272), not as the user's
  deletion.
  `still.restore` undoes it (Ctrl+Z in the Gallery, the interaction reference §9.2): each still
  back in its album at its place (the last deleted first, so that stills deleted together go back
  as they were; at the end where the album has fewer now; in the first album shown where its
  album is gone), under its id, its index and files changed as a deletion changes them, every
  one of a gallery checked first (`missing`
  `"what": "deleted still"` for one not deleted, or restored already); `restored` gives the album
  of each. `still.move` to another album (a still dragged onto an album, p. 3265): within a
  gallery it keeps its id, into the other it is copied under a new id and taken out of the first;
  `moved` gives where each is now. `still.copy` copies each into `album` under a new id (a still
  dragged onto a memory, p. 3272), within its gallery or into the other; `copied` gives the id of
  each copy.
- `still.export` (p. 3271): for each still its picture and its JSON into `dir` (absolute, a
  folder that is there), as `<prefix>_<name>.png|exr` and `.json` (`<name>` its number, or its id
  where it has none; without `prefix`, the name alone). A file there is `-32001` `{"reason":
  "exists", "path"}` unless `replace`. No `.drx` is made: the JSON holds the grades instead.
  Export With Display LUT is not done.
- `still.import` (p. 3270): each file (absolute) a still, read as media reads a still (PNG,
  TIFF, OpenEXR; not Y'CbCr, as JPEG), kept as a PNG of 16 bits or an OpenEXR as above; with the
  grades, label and source of a still's JSON of the same name beside it (as an export leaves
  it), else with none, labelled by the name of its file. A file that cannot be read is `-32002`
  `{"path", "reason": "not_a_still", "message"}`, and nothing is imported.

Every method that changes the Gallery tells every client `gallery.changed` `{}` before it
answers, so that each can call `gallery.list` again. They work in a headless engine (an
agent's), but for `still.grab` of the timeline monitor (of a photo, it does).

**Refusals.** `-32602` for params that are not the method's; `{"reason": "missing", "what":
"still" | "album", "id"}` for an id of no still or album of the Gallery (of one of no shape of
theirs, as `../s1`, too); `{"reason": "out_of_range", "what": "name" | "label" | "height" |
"prefix"}`; `{"reason": "relative", "path"}` for a path that is not absolute; `{"reason":
"not_a_folder", "path"}`. `-32002` `{"reason": "gallery", "path", "message"}` where a folder or
file of the Gallery cannot be made, read or written; `{"reason": "link", "path"}` where
`gallery`, the folder of the PowerGrades or `stills` in one is a link or a junction (see
Security); `{"reason": "write", "path", "message"}` where an export cannot be written.

Memories (Alt+1…8, p. 3271) are not kept by the engine: a client keeps which still each holds.

## Window presets

Window presets (RM20 pp. 3198–3199) are windows saved to be recalled on any node. As the
PowerGrades, they are this user's and shared by every project (`%COLUMBINA_HOME%\window_presets`,
else `%USERPROFILE%\.columbina\window_presets`, or the folder that `COLUMBINA_WINDOW_PRESETS`
names: `presets.json` `{"format": 1, "next", "presets"}` and a lock folder `.lock`, written whole,
one change at a time of all the engines that share it; one of another format is refused). No
project names a preset, and no change of the library is a step of a project's history.

- **`window_presets.save`** (Save as New Preset) keeps every window of the corrector `node` of
  the grade `target` (see Grades), in the list's order, ids, labels, On/Off and all, each as it is on
  `frame` of the grade's keys (see Frames of keys; the playhead): every parameter interpolated
  and clamped there as the mask uses it, and no keyframes or tracking data. It goes after the
  others, with a new id `wp<n>` (never given twice). `name` is 1 to 100 characters, trimmed.
- **`window_presets.update`** (Update Preset) puts the node's windows, kept so, in place of the
  preset's; its id, name and place stay.
- **`window_presets.delete`** (Delete Preset) removes it at once and for good, "no warning" and
  no undo (p. 3199). Projects whose nodes it was recalled on keep their windows.
- **`window_presets.apply`** (choosing a preset in the option menu) "overwrite[s] whatever other
  windows were set up in that node" (p. 3199): it is worked out, while the project is locked,
  into one `set_node` of the node's whole `windows`, the preset's in full, one transaction and
  one undo step, answered as `transaction.apply`. The windows can then be animated or tracked.
- There is no Rename Preset: the manual lists none.

Every method that changes the library tells every client `window_presets.changed` `{}` before it
answers. They all work in a headless engine.

**Refusals.** `-32602` for params that are not the method's; `{"reason": "missing", "what":
"preset", "id"}` for no such preset; `{"reason": "out_of_range", "what": "name"}`. `-32001`
`{"reason": "name_taken", "name"}` for a name a preset has already; `{"reason": "no_windows",
"node"}` to save a node without windows; `{"reason": "missing", "what": "timeline" | "clip" |
"group" | "node", "id"}`; `{"reason": "wrong_node", "node"}` for a node that is not a
corrector; and an apply refused as a transaction is (`stale_revision`, a locked node, windows of
a hand-edited library that are not valid). `-32002` `{"reason": "window_presets", "path",
"message"}` where the library cannot be made, read or written, or is of another format.

## The library of LUTs

**`luts.list`** (no params, or `{"folder"}`) lists the folders that a corrector's `lut` is
looked for in (see Grades in the picture), and the LUTs in them by the names that a node gives
them:

```
{"roots": [{"place": "project", "path": "C:\\…\\studio", "exists": true},
           {"place": "library", "path": "C:\\Users\\…\\.columbina\\luts", "exists": false}],
 "luts": [{"name": "LUTs/Film.cube", "root": 0, "size": 1234,
           "modified_us": 1790000000000000, "shadowed": false, "kind": "3d", "status": "ok"},
          {"name": "Log.cube", "root": 0, "size": 40, "modified_us": 1790000000000000,
           "shadowed": false, "kind": "1d", "status": "error",
           "message": "line 3: the file ends after 1 of the 2 rows of its tables"}],
 "truncated": false}
```

- `roots` are in the order a name is looked for in them: the folder of the project, then each
  folder of the library (`COLUMBINA_LUTS`, else `luts` in `COLUMBINA_HOME`, else in
  `.columbina` in the user's home). A folder of the library that is not there is listed with
  `"exists": false`.
- `luts` are the `.cube` files (the extension in any case) under each root, by root, then by
  name (code points). `name` is the path from the root, with `/` between folders, which is what
  a corrector's `lut` names it by; `root` is the index of its root; `size` is in bytes; and
  `modified_us` is when it was last written, in microseconds since 1970 (UTC), or `null`.
  `shadowed` is `true` where a root before it has a file of the same name (compared as the
  system compares names, without case on Windows): a node of that name reads that file instead.
- `kind` is what tables the file has: `"1d"`, `"3d"`, or `"shaper+3d"` (a 1D shaper before the
  cube, as Resolve writes them); `null` where it cannot be told. `status` is whether it parses
  as the engine reads it when it grades: `"ok"`; `"error"`, with `message` saying why (`line N:
  ...`, as `missing_luts` would; such a file cannot be used, and a node that names it grades as
  though it named none); or `"unchecked"`, not parsed by this list, its `kind` read from the
  keywords before its first row alone. `.3dl` and other formats are not listed.
- How a file is checked, and what it costs: each is parsed whole once, and what came of it is
  kept by its path, size and time of writing until one of them changes; the tables are not
  kept. A list parses only the files it does not know yet, four at a time, and begins none once
  2 s have passed since the list began, nor one longer than 64 MiB: those are `"unchecked"`,
  and a later list goes on with them. A file longer than any LUT the engine reads (1 GiB) is an
  `"error"` without being read. (A library of 50 cubes of 33³ and 65³, 107 MB, is parsed in
  about 0.2 s the first time, and listed in microseconds after.)
- `folder` lists only the LUTs under that folder of each root, still named from the root. It is
  a relative path of plain names, with `/` or `\`. One with `..`, a root or a drive is refused
  with `-32602`, `data: {"reason": "outside_roots", "folder": "<as sent>"}`; a root that does not
  have the folder lists nothing.
- At most 10000 files are listed, 100000 entries of folders looked at, and folders 16 deep; past
  that, `truncated` is `true` and what was found is given.

### Previews of LUTs

**`luts.preview`** draws small pictures of what LUTs do, for the thumbnails of the LUT browser
(pp. 2970, 3410–3411). It changes neither the project nor its history; a headless engine has it
too.

- `luts`: 1 to 64 LUTs, each named as `luts.list` names it, relative to the folders of LUTs
  (not empty, not absolute, never going up: `-32602` `{"reason": "name"}`; none or more than 64:
  `{"reason": "luts"}`). `height`: 1 to 270 pixels (`{"reason": "height"}`), 72 where left out.
- **On the test image** (no `frame`): "By default, all LUTs appear with a test thumbnail that
  give a preview of that LUT's effect" (p. 3410). The test image is the engine's own, 16:9: a
  sweep of hues across its top, full at the top and paler to its middle; a row of six patches
  (skin, sky, foliage, shadow, highlight, a grey of 0.5); and a ramp of grey from black to white
  along its bottom fifth, in R'G'B' read as shown. Each LUT is done to it on the processor by the
  tables and the reading between points that grade on the card, as `lut_interpolation` says, and
  its values clipped to 0..1 and made 8 bits.
- **On a frame** (`frame`: `{"timeline", "frame", "clip"?, "grade", "node"}`): how the current
  clip looks with the LUT on the node chosen (p. 3410: "a live preview of how the current clip
  looks with that LUT"; p. 3411), as Hover Scrub Preview shows it in the thumbnail (p. 3259): the
  frame drawn as `timeline.thumbnail` draws it (of the clip's layers alone, by its own grades,
  where `clip` is named), from a copy of the project whose node has the LUT in place of its own.
  A timeline, clip or frame refused as `timeline.thumbnail` refuses them; a node that cannot
  take the LUT (`set_node` would refuse it) is `-32602` `{"reason": "node"}`.
- It answers `{"previews": [...]}`, one for each LUT in the order asked: `{"lut", "width",
  "height", "png"}` (an opaque PNG of 8 bits, in base64), or `{"lut", "error"}` with why for a
  LUT that cannot be read (not there, or not parsed: the message of `luts.list`), the others
  drawn.

## Colour management

The colour management of a project is its `color` object, and the colour of media set by hand
the `color_override` of each media item (`crates/model/src/color_management.rs`), as DaVinci
Resolve's Project Settings › Color Management and its Media Pool menu set them (Reference Manual
20, pp. 149–153, 220–252). These are settings: what they do to the picture is done by the
compositor (see Grades in the picture), not by the model.

Both are always written; any field of them, or the whole object, may be left out where a
project is read, and is read as its default. A schema 2 project is upgraded with the defaults:
not managed, no media set.

### Spaces

A colour space is named as the engine's catalogue names it, in the style of Resolve's menus, and
is kept by that name, never by OCIO's. The catalogue has 68 spaces, and every one may be chosen
wherever a space is:

- the 48 spaces of media: each gamut of Rec.709, Rec.601 (PAL), Rec.601 (NTSC), Rec.2020,
  DCI-P3 and P3-D65 with each gamma of Gamma 2.4, Gamma 2.2, Gamma 2.6, Gamma 2.8, sRGB,
  Linear, ST2084 and HLG, named `<gamut> <gamma>` (`Rec.709 Gamma 2.4`, `P3-D65 ST2084`), but
  `sRGB` (Rec.709 sRGB), `Rec.2100 ST2084` and `Rec.2100 HLG` (Rec.2020 with PQ or HLG);
- the 20 spaces of cameras and of grading: `Rec.709 (Scene)`, `Apple Log`, `Apple Log 2`,
  `DJI D-Gamut/D-Log`, `Sony S-Gamut3/S-Log3`, `Sony S-Gamut3.Cine/S-Log3`,
  `Panasonic V-Gamut/V-Log`, `Canon Cinema Gamut/Canon Log 2`, `Canon Cinema Gamut/Canon Log 3`,
  `ARRI Wide Gamut 3/LogC3`, `ARRI Wide Gamut 4/LogC4`, `FujiFilm F-Gamut/F-Log2`,
  `Blackmagic Design Wide Gamut Gen 5/Film Gen 5`, `RED Wide Gamut RGB/Log3G10`,
  `DaVinci Wide Gamut/DaVinci Intermediate`, `DaVinci Wide Gamut/Linear`, `ACEScct`, `ACEScc`,
  `ACEScg`, `ACES (AP0) Linear`.

The input and the output space, and the input of media, may also be `bypass` (Bypass, p. 245).
The model's list and the catalogue of the OCIO crate are checked to be the same, one for one
(`crates/ocio/tests/names.rs`).

### The project's `color`

A field applies only where it says (see Refusals): **all** = always; **RCM** = `science` is
`yrgb_managed`; **manual** = RCM with `automatic` off; **Custom** = manual with `preset`
`custom`; **ACES** = `science` is `acescct` or `acescc`. Defaults that the manual does not give
are ours (marked *ours*), to be checked against Resolve.

| field | values | default | applies | page |
|---|---|---|---|---|
| `science` | `yrgb` (DaVinci YRGB), `yrgb_managed` (DaVinci YRGB Color Managed), `acescct`, `acescc` | `yrgb` | all | 149, 224–226 |
| `automatic` | Automatic color management | `false` *ours* | RCM | 230 |
| `processing_mode` | `sdr`, `hdr` (Color processing mode) | `sdr` *ours* | RCM with `automatic` on | 230 |
| `preset` | `sdr_rec709`, `sdr_p3_broadcast`, `sdr_p3_cinema`, `sdr_rec2020`, `davinci_wide_gamut`, `hdr_p3_broadcast`, `hdr_rec2020`, `custom` | `sdr_rec709` | manual | 230–232 |
| `output` | a space, or `bypass` | `Rec.709 Gamma 2.4` *ours* | RCM | 227, 232 |
| `separate_gamma` | Use Separate Color Space and Gamma (how the menus show a space; it is kept by one name) | `false` | Custom | 150, 234–235 |
| `input` | a space, or `bypass`: of media that says none | `Rec.709 Gamma 2.4` | Custom | 230, 235 |
| `timeline` | a space | `Rec.709 Gamma 2.4` | Custom | 226, 236 |
| `working_luminance` | `sdr_100`, `hdr_500`, `hdr_1000`, `hdr_2000`, `hdr_4000`, `hdr_er_1000_2000`, `custom` | `sdr_100` *ours* | Custom | 238 |
| `custom_luminance` | nits, 1–10000 | `100` *ours* | Custom, `working_luminance` `custom` | 238 |
| `hdr_203_nits` | Use 203 nits reference for Rec.2100 HDR (a client shows it only for an HDR output and an SDR timeline) | `false` | Custom | 238–239 |
| `limit_gamut` | `null` (None) or a gamut: `rec709`, `rec601-pal`, `rec601-ntsc`, `rec2020`, `dci-p3`, `p3-d65` | `null` | Custom | 239 |
| `input_drt` | `none`, `simple`, `luminance`, `davinci`, `saturation_preserving` | `none` *ours* | Custom | 239–240 |
| `input_sat_rolloff` | `{start, limit}` nits, 1–10000, `start < limit` | `{100, 1000}` *ours* | Custom, `input_drt` `saturation_preserving` | 240 |
| `output_drt` | as `input_drt` | `none` *ours* | Custom | 240–242 |
| `output_sat_rolloff` | as `input_sat_rolloff` | `{100, 1000}` *ours* | Custom, `output_drt` `saturation_preserving` | 242 |
| `inverse_drt` | Use inverse DRT for SDR to HDR conversion | `false` *ours* | Custom | 242 |
| `white_point_adaptation` | Use white point adaptation | `true` *ours* | Custom | 242 |
| `color_space_aware_tools` | Use color space aware grading tools | `true` | Custom | 243 |
| `resize_in` | `timeline`, `log`, `linear`, `linear_mapped`, `gamma`, `gamma_mapped` | `linear` | Custom | 243 |
| `graphics_white` | Graphics white level, nits, 1–10000 | `100` *ours* | RCM | 243 |
| `aces_version` | `1.3`, `2.0` | `2.0` *ours* | ACES | 150, 247 |
| `idt` | a space (ACES Input Device Transform) | `Rec.709 Gamma 2.4` *ours* | ACES | 247–248 |
| `odt` | an ODT of `aces_version` (below) | `Rec.709` *ours* | ACES | 248–250, 252 |
| `gamut_compress` | Apply ACES reference gamut compress | `false` *ours* | ACES | 251 |
| `node_luts_in` | `timeline` (ACEScc AP1 Timeline Space), `ap0_linear` (ACES AP0 Linear) | `timeline` | ACES | 250 |
| `lut_interpolation` | `trilinear`, `tetrahedral` (3D Lookup Table Interpolation) | `trilinear` | all | 152–153 |
| `input_lut`, `output_lut`, `viewer_lut` | `{"1d": name or null, "3d": name or null}`: Input, Output and Color Viewer Lookup Table; the 1D is done before the 3D | none | all | 151–152 |
| `s_curve_contrast` | Use S-curve for contrast (General Options) | `true` | all | 156 |

- A LUT is named relative to the folders of LUTs, as `luts.list` names it: not empty, at most
  4096 characters, not absolute (no leading `/` or `\`), with no `:`, NUL or `..` part.
- A **preset** other than Custom sets what is in force for the timeline, the working luminance,
  the DRTs and the gamut limit, and keeps the input at `Rec.709 Gamma 2.4` (p. 230); the stored
  Custom fields stay as they are and come back into force with Custom. The manual names each
  preset's gamut and range but not its settings, so the table is ours
  (`Preset::settings`, one place to change):

  | preset | timeline | luminance | DRT in / out | limit | output chosen with it |
  |---|---|---|---|---|---|
  | `sdr_rec709` | Rec.709 Gamma 2.4 | SDR 100 | none / none | – | Rec.709 Gamma 2.4 |
  | `sdr_p3_broadcast` | P3-D65 Gamma 2.4 | SDR 100 | none / none | – | the same |
  | `sdr_p3_cinema` | DCI-P3 Gamma 2.6 (no P3-D60 in the catalogue) | SDR 100 | none / none | – | the same |
  | `sdr_rec2020` | Rec.2020 Gamma 2.4 | SDR 100 | none / none | – | the same |
  | `davinci_wide_gamut` | DaVinci Wide Gamut/DaVinci Intermediate | HDR ER 1000/2000 | davinci / davinci | – | Rec.709 Gamma 2.4 |
  | `hdr_p3_broadcast` | P3-D65 ST2084 | HDR 1000 | davinci / none | P3-D65 | the same |
  | `hdr_rec2020` | Rec.2100 ST2084 | HDR 1000 | davinci / none | – | the same |

  Choosing a preset does not set `output`: a client that wants the output to follow it sends
  both in one patch. Automatic colour management is taken as `sdr_rec709` (`processing_mode`
  `sdr`) or `hdr_rec2020` (`hdr`) (ours; p. 230 only says it chooses for the media).
- **Tone mapping**: `none` is a plain transform, clipped out of gamut. Resolve publishes the
  mathematics of none of the others; `simple`, `luminance`, `davinci` and
  `saturation_preserving` are the engine's own, made to behave as pp. 239–242 describe, and are
  approximations of Resolve's. RED IPP2 (Output DRT) is not offered. The ODTs of ACES are OCIO's
  own, exact.
- **ACES versions and ODTs** are those of OCIO's built-in studio configs:
  `ocio://studio-config-v2.2.0_aces-v1.3_ocio-v2.4` for `1.3` and
  `ocio://studio-config-v5.0.0_aces-v2.1_ocio-v2.6` for `2.0` (Resolve's 1.0.3, 1.1 and 1.2 are
  not offered). Each ODT is a display and a view of that config (every tone-mapped view of
  every display), the spaces `ACEScct`, `ACEScc`, `ACEScg`, or `No Output Device Transform`
  (ACES2065-1, p. 252). ADX and DCDM are not in the configs and not offered.
  - `1.3`: `Rec.709`, `Rec.709 (D60 sim.)`, `sRGB`, `sRGB (D60 sim.)`, `Display P3`,
    `Display P3 (D60 sim.)`, `P3-D60`, `P3-D65`, `P3-D65 (D60 sim.)`, `P3-D65 (Rec.709 Limited)`,
    `P3-DCI (D60 sim.)`, `P3-DCI (D65 sim.)`, `Rec.2020`, `Rec.2020 (P3-D65 Limited)`,
    `Rec.2020 (Rec.709 Limited)`, `Rec.2020 HLG (1000 nits)`, `Rec.2020 ST2084 (1000 nits)`,
    `(2000 nits)`, `(4000 nits)`, `P3-D65 ST2084 (108 nits)`, `(1000 nits)`, `(2000 nits)`,
    `(4000 nits)`.
  - `2.0`: `Rec.709`, `Rec.709 (Gamma 2.2)`, `sRGB`, `Display P3`, `Display P3 HDR (1000 nits)`,
    `P3-D65`, `P3-D65 (Rec.709 Limited)`, `P3-D65 ST2084 (108 nits)`, `(500 nits)`,
    `(1000 nits)`, `(2000 nits)`, `(4000 nits)`, `Rec.2020 ST2084 (500 nits)`, `(1000 nits)`,
    `(2000 nits)`, `(4000 nits)`, the same four `…, P3-D65 Limited)`,
    `Rec.2020 HLG (1000 nits, P3-D65 Limited)`, `Display P3 HDR (100 nits, Rec.709 Limited)`,
    `Rec.2020 ST2084 (100 nits, Rec.709 Limited)`, `P3-D65 ST2084 (100 nits, Rec.709 Limited)`.

  The display and view of each are in `AcesVersion::odts` of the model.
- Not modelled: Dolby Vision, HDR10+, HDR Vivid, HDR mastering, Broadcast Safe, ACES AMF, the
  Video Monitor and Scopes LUTs, Display HDR On Viewers (a preference of the viewer, T12).

### Media's `audio_config`

At normal speed the source monitor plays the configured active channels, including source
selection, mix-to-mono, mute and channel level, through the same routing and mixing graph as
timeline clips. A configuration change also updates an already loaded source; while playing,
its audio restarts from the current playhead and playback continues. Renaming or changing source
marks does not restart it. Clearing the configuration restores the original single-file decoder.
An empty configuration is silent. This does not change existing timeline instances, add source
audio scrubbing, or enable sound at source playback speeds other than 1.

An optional array of source audio tracks, each `{name, format, order?, channels}`.
`format` is `mono`, `stereo`, `5.1` or `adaptive`; `order` defaults to `smpte`
(`film` is allowed only for 5.1). `channels` contains 1–24 clip channel maps,
with the same source, optional remix, enabled, mute and level semantics as timeline clips. Fixed
formats require 1, 2 or 6 maps respectively. Names have at most 100 characters.
The media must have audio. Invalid layouts return `out_of_range`.
`set_media_audio` requires `config`; `null` restores the original layout and
removes the stored field. An empty array deliberately places no sound.

Insert, overwrite, append, smart insert, place on top and ripple overwrite copy
the active source tracks into independent, linked clips. Disabled channels are
omitted; muted channels and their levels remain. Reduced layouts become mono
(one active channel), stereo (two), or adaptive (more). From the requested audio
track onward, matching unlocked formats are reused; missing formats get new tracks.
Existing track formats are never changed. An explicitly locked target is refused.
Place on top starts after the highest occupied audio track. Replace preserves
existing instance settings and track layout, including channel maps.
Changing the pool configuration leaves existing clips unchanged. Placement,
including any created tracks, is one ordinary undo step.

### Media's `slate`

What a person writes of media in the Media Pool, as the Shot & Scene group of Resolve's Metadata
Editor has it: an optional object `{camera?, angle?, scene?, shot?, take?}`, each a text of 1 to
255 characters. A field that is not set is not written, and media with none has no `slate`
at all, so a project that does not use them is written as before. The fields are the user's:
the engine fills none of them from the file. They are in every place that media are told
(`project.get`, `project.changed`), and a multicam clip will name its angles by `angle` or
`camera` and tell the clips of one camera by `camera`.

| op | fields | inverse |
|---|---|---|
| `set_media_slate` | `id`, `camera?`, `angle?`, `scene?`, `shot?`, `take?` (each a text, or `null` for none) | `set_media_slate` with the given fields as they were |

- A field left out stays as it is; `null` takes it away. An empty text or one of more than 255
  characters is refused as `out_of_range` with `what` the name of the field.
- Several media are set by one transaction of one `set_media_slate` each, which is one undo
  step. One that sets every given field to the value it has already changes nothing: alone in
  a transaction it is refused as `empty` and makes no step.
- It may name media by a `$name` given in the same transaction.

### Media's `color_override`

`{"input": null, "levels": "auto", "lut": {"1d": null, "3d": null}, "inverse_drt": true}`:

- `input`: a space, `bypass` (Bypass Color Management, p. 245) or `null` (the project's default,
  the menu's Project Default). It decides the input space over the file's metadata and the
  project's default, in the order of p. 228: camera raw (`prores_raw`, `braw`, `r3d`, `arriraw`,
  `cinemadng`, `camera_raw`) is its maker's and cannot be set (`camera_raw`; `prores_raw`,
  `cinemadng` and `camera_raw`, which the engine develops itself, are in `Rec.2020 Linear`, see
  Camera raw); a space set by hand; the file's metadata; the
  project's `input` (or `Rec.709 Gamma 2.4` under a preset), or `idt` in ACES.
- `levels`: `auto`, `video`, `full` (Data Levels, pp. 221–222).
- `lut`: the LUTs of the source clip (Applying LUTs to Source Clips, pp. 3409–3410: the 1D LUT ▸
  and 3D LUT ▸ menus of the media pool and of the Color page's thumbnails), each named relative
  to the folders of LUTs as the project's are (else `out_of_range`, `what: "media_lut"`), or
  `null`. They are the media's, not a grade's (`ColorTrace` "cannot" copy them); see What colour
  management does to the picture.
- `inverse_drt`: Inverse DRT for SDR to HDR Conversion of the clip (p. 233): `true`, the default,
  lets the project's `inverse_drt` map its picture up; `false` keeps it from being mapped up
  where the project's would ("you can disable this behavior on a clip by clip basis in the Media
  Pool clip contextual menu, or the Thumbnail Timeline contextual menu").
- Media without a picture keeps the defaults (`no_stream`).
- Each field is written; one left out, as by a project written before, is read as its default.

### Operations

| op | fields | inverse |
|---|---|---|
| `set_color_settings` | `settings`: a patch of `color` | `set_color_settings` with the values as they were |
| `set_media_color` | `id`, `input?` (a space, `bypass`, or `null`), `levels?`, `lut?` (`{"1d", "3d"}`, both, each a name or `null`), `inverse_drt?` | `set_media_color` with the given fields as they were |
| `set_media_audio` | `id`, `config` (an array of source audio tracks, or `null` to reset) | `set_media_audio` with the previous configuration |

- `settings` is merged as `set_node` merges `params`: each object in it (a LUT pair, a rolloff)
  is put into the object of that name, and any other value takes the place of the one there,
  whole. `{"output_lut": {"3d": "Film/Kodak 2383.cube"}}` keeps the 1D LUT. What it makes is
  checked whole, every field whether it applies or not.
- Its `done` and inverse carry the values at the patch's paths as the engine writes them (`500`
  comes back as `500.0`). Every field stays as it was set when the science or preset changes,
  as Resolve keeps them; switching back puts them in force again.
- A `set_color_settings` or `set_media_color` that sets every given field to the value it has
  already changes nothing: alone in a transaction it is refused as `empty` and makes no step.
- `set_media_color` may name media by a `$name` given in the same transaction.

### What colour management does to the picture

The timeline monitor and an export draw a project as its `color` says
(`crates/server/src/managed.rs`; the transforms are OCIO's, the tone mappings ours):

- **`yrgb`**: nothing. Decoded R'G'B' is held to 0..1, as before; an export is tagged BT.709:
  a project that is not managed is drawn to the bit as before colour management.
- **`yrgb_managed`** (RCM): each picture from its input space (`media_input`: by hand, else as
  its file says, else the project's) into the timeline space, never clipped; through the Input
  DRT where it maps (from the most of the space, 100 nits for SDR, 1000 for HLG, the mastering
  display's or 10000 for PQ, 10000 for linear light and the spaces of cameras, to the working
  luminance; up only with `inverse_drt`, and the media's own `inverse_drt` on); titles and colours from Rec.709 Gamma 2.4, their white
  at `graphics_white`. Grades are done in the timeline space, whose primaries give their luma.
  Then into the output space: the Output DRT (from what the timeline holds to the most of the
  output), the reference of 203 nits, `limit_gamut` (clipped below 0 in the smaller gamut) and,
  where `white_point_adaptation` is off, the adaptation of white undone; then clipped to 0..1. A
  preset other than Custom maps between SDR and HDR by the rule of pp. 232–233 where its output
  is of the other range. `bypass` is no transform.
- **`acescct`, `acescc`**: each picture by its IDT into the timeline (with the reference gamut
  compression of ACES 1.3 where `gamut_compress`), titles as Rec.709, grades in AP1, and out
  through the ODT, a view of the built-in config of `aces_version`, clipped.

The DRTs (`simple`, `luminance`, `davinci`, `saturation_preserving`) are ours: the curve of the
rule of pp. 232–233 (no change below half the target, then cubics of Hermite through its knots:
for 1000 to 100 nits, 50 → 50, 100 → 90, 1000 → 100), on each channel (`simple`, from 55 times
the target, as "5500 nits to 100", p. 2089) or on luminance (the others), `davinci` greying the
brightest and darkest, `saturation_preserving` by its Sat. Rolloff (`crates/compose/src/tone.rs`).

**The project's LUTs** (`input_lut`, `output_lut`, `viewer_lut`, the Lookup Tables of pp.
151–152) are done in every science, `yrgb` too, each level's `1d` before its `3d` (p. 152), a
cube read between its points as `lut_interpolation` says, at the places of the overall order of
p. 3330:

- the **Input LUT** on each picture of media after its input transform (RCM's into the timeline
  space, or the IDT of ACES) and before its grades, "before every other image processing
  operation" of the Color page; not on titles and colours, which are no source;
- the **LUTs of a source clip** (`color_override.lut`, its `1d` before its `3d`) on the pictures of
  its media alone, after the Input LUT and before their grades, in every science, read as the
  project's are; one that cannot be read is told likewise;
- the **Output LUT** on the frame after the timeline grade and the subtitles, before the output
  transform (RCM's, or the ODT of ACES): "after the operations applied in the Color page, but
  before" the display LUT;
- the **Color Viewer LUT** over the frame as the view of the timeline monitor shows it, after
  any comparison of the viewer (wipe or split screen), and before the view's own mapping to the
  display (HDR or SDR): on that view only. An export never has it, nor the frame that the scopes
  measure ("unbiased", p. 152: there is no Scopes LUT), `view.sample` reads, a still is grabbed of
  and `transport.frame_digest` hashes; nor the source monitor, which shows the media as they are.

A cube clips what is beyond its domain (0–1 where the file says none, p. 225), so a level whose
LUT is of display-referred values clips a timeline of scene-referred ones, as in Resolve. A LUT
that cannot be read is left out of its level, and told as `missing_luts` (Grades in the
picture); a project whose LUT could not be read makes its colour again at the next change of the
project, so that a file put in its place is found. With none of the three named, nor any of a
source clip, `yrgb` is drawn to the bit as before. The view leaves the Color Viewer LUT out while
`viewer.lut` says so (Live Preview and the Color Viewer LUT).

A change of the colour management, while a timeline is loaded in the monitor, is made ready on a
thread of the engine's own and its shaders compiled there; the monitor shows the colour it had
until then (up to a second and a half for an ODT of ACES 2.0), and then draws again; the
timeline state says `color_pending: true` meanwhile, and `color_error` where it cannot be made
(Grades in the picture). A load, and an export, wait for it. The timeline monitor's view is told to show HDR (PQ or HLG, and its most
nits) where the output space is of HDR; the source monitor's where the media's file says PQ or
HLG.

An export is tagged with its output space: its primaries, transfer and matrix (BT.2020
non-constant luminance for Rec.2020 and P3, the Y'CbCr made by that matrix), limited range; and
of PQ, the mastering display (the primaries of `limit_gamut` or of the output, D65, 0.0001 to
the most nits of the output) and the light of its content, `MaxCLL` and `MaxFALL`, measured of
every frame it writes. The tags are said by the file (`colr`), by the stream (the VUI of H.264
and HEVC) and by every frame given to the encoder, so that the header of each frame of ProRes
says them too. The mastering display is said by the file (`mdcv`) and, of HEVC, by the stream
(an SEI), whichever encoder writes it (NVENC, Quick Sync, AMF): every frame given to the encoder
carries it. The light of the content is known once the last frame is written, so the file alone
says it (`clli`), unless it is given or measured before the first frame (`hdr.light` of
`render.start`, see The HDR of an export). An output of HDR is written in 10 bits (HEVC Main 10, or ProRes); H.264,
which is written in 8, is refused for it (`render.start`, `-32602` with `{"reason":
"hdr_codec"}`). A space of a camera or of grading as the output is tagged unspecified.

### Refusals of colour

| reason | fields | meaning |
|---|---|---|
| `unknown_space` | `setting`, `name` | `input`, `timeline`, `output` or `idt` names no space of the catalogue (or `bypass` where it may not be); `odt` names no ODT of `aces_version` (so does a change of `aces_version` alone, whose ODT the other version lacks: set both); media's `input` names no space |
| `inapplicable` | `setting` | a field of the patch applies neither to the settings before nor to those after it (an `odt` while not in ACES, a `timeline` under a preset, `custom_luminance` while the working luminance is not `custom`). Before *or* after, so that the inverse of any change, which sets back what it set, is never refused |
| `color_settings` | `why` | `settings` is not an object, or what it makes is not colour settings: an unknown field (`{"gamma": 2.4}`), a value of the wrong kind or out of its list (`"science": "legacy"`, `"aces_version": "1.2"`, `"input_drt": "red_ipp2"`), a LUT pair that is not an object; serde's message |
| `camera_raw` | `media` | `set_media_color` of a space on camera raw (`bypass` and `null` are allowed) |

`out_of_range` also names `custom_luminance` and `graphics_white` (not 1–10000 nits),
`input_sat_rolloff` and `output_sat_rolloff` (not 1–10000, or not `start < limit`),
`limit_gamut` (`camera-native`), and `input_lut`, `output_lut`, `viewer_lut` (a name that is not
relative to the folders of LUTs). `missing` `media` and `no_stream` (media without a picture set
to anything but the defaults) as elsewhere. A project read with colour settings or a colour of
media that the operations would refuse is refused as invalid.

## Names of a transaction (`$name`)

Within one `transaction.apply`, a thing that an operation adds may be given an id of the form
`$name`: `$` and 1–32 of `A–Z a–z 0–9 _`. The thing is added as if its id were empty, and given
one by the engine. Every **later** operation of the **same** transaction that names `$name` where
it names a thing (its `timeline`, `track` or `id`, the `media` of a clip, the `media` of
`set_proxy`, and the ids listed in `clips` of `shift_clips` and `cues` of `shift_cues`) is made
to name that
id before it is applied. Edit references use the same rules. The ids are answered in `names`; `done` and `project.changed` carry only
real ids. For example:

```json
{"ops": [
  {"op": "add_timeline", "timeline": {"id": "$t", "name": "Cut",
    "rate": {"num": 25, "den": 1}, "width": 1920, "height": 1080, "sample_rate": 48000, "tracks": []}},
  {"op": "add_track", "timeline": "$t", "track": {"id": "$v", "kind": "video",
    "name": "Picture", "enabled": true, "locked": false, "clips": [], "transitions": []}},
  {"edit": "insert", "timeline": "$t", "at": 0, "video_track": "$v",
    "source": {"kind": "color", "color": "#000000ff", "length": 50}, "name": "$c"},
  {"edit": "trim", "timeline": "$t", "clip": "$c", "edge": "out", "delta": -10}
]}
```
→ in a new project, `"names": {"$c": "c2", "$t": "t1", "$v": "V1"}`.

- Names may bind media, bins, timelines, tracks, clips, transitions, cues, nodes and groups (see
  Grades), the nodes of a composition (see Compositions), photos (each of `add_photos`),
  albums (`add_album`, see Photos) and the layers of a photo (`add_layer`, named by the `layer`
  of `remove_layer`, `set_layer`, `move_layer`, a `layer` target of a grade and
  `set_photo_basic`; see Layers of photos), including those
  inside an added timeline or track. A name can be referenced only by a **later input entry**,
  not elsewhere inside the same added object.
- A clip's `link` (including `set_clip.link`) may declare a new `$group` on its first use. Later
  input entries use it to join that group. An empty link also creates a group but does not name
  it; `null` unlinks. Media bin references, transition endpoints and all edit id fields support
  names; display names, title text and subtitle text remain literal, even if they start with `$`.
- Creating edits `insert`, `overwrite`, `append`, `smart_insert`, `ripple_overwrite`,
  `place_on_top`, `source_overwrite`, `add_transition` and `add_cue` accept `name:"$result"`. It binds the intended
  new clip (picture first, otherwise sound), transition or cue; never a fragment split from
  existing content or a restored transition.
- To address several outputs, use `name:{"video":"$v","audio":"$a","link":"$g"}`.
  Selectors are `primary`, `clip`, `video`, `audio`, `link`, `transition`, `cue`; every requested
  output must exist. An empty name object, an unknown selector or a value that is not a string
  cannot be read: the transaction is refused as `-32602` `{"index": i, "reason": "invalid_op"}`. A missing output refuses the **whole** transaction with `-32001`,
  `data:{reason:"missing",what:"named output",id:"$a",index:i,message:...}`, preserving the
  project, revision, id counter and undo/redo.
- `replace` retains ids; batch splits (`blade`, `cues_from`) expose their resulting basic
  operations in `done` rather than a single named output. `add_track.name` remains its display
  label; to name a new track within a transaction use basic `add_track` with `track.id:"$v"`.
  Names live only for the current transaction and are never written into the project.
- The id of a track is unique only within its timeline, so **a track's name is named only
  together with its timeline**, written as the operation that gave the name wrote it (the same
  `$name` or the same id). A track named in a timeline added without an id cannot be named
  later in the transaction.
- An id that starts with `$` is always a name. These are refused, as `-32602` with
  `data: {"index": i, "name": "$x", "reason": "..."}`, and nothing is applied:

  | reason | meaning |
  |---|---|
  | `invalid_name` | a name given as a string that is not of the form `$` + 1–32 of `A–Z a–z 0–9 _` |
  | `unknown_name` | named before (or without) an operation that gives it |
  | `duplicate_name` | given twice |
  | `name_elsewhere` | a track's name used with another timeline than the one it was given in |

## Notifications

| method | params |
|---|---|
| `project.changed` | `{"revision": n, "base"?: b, "by": "<kind>", "made_by": "<kind>", "done": [op, ...], "next_id": k}` (`base` where several changes of a gesture are told together, see Gestures) |
| `engine.error` | `{"message": "...", "kind": "save"}`, or `{"message", "kind": "sidecar", "media": "m3", "path": "<file>"}` (see Camera raw) |
| `transport.state` | the state of the transport (see The transport) |
| `engine.yielding` | `{"to": "desktop"}`: the engine is about to end, to yield the project to the desktop's engine (see `engine.yield`) |
| `media.proxy` | `{"media": "m1", "state": "queued" \| "running" \| "done" \| "failed", "progress": 0.5, "message"?: "..."}` (see Proxies) |
| `media.waveform` | `{"media": "m1"}`, with the requested `stream`, exact `mix` array or `remix` count when present, and `from` and `to` of the bins of the chunk that is done where bins were asked for (background analysis finished; query again for data or error) |
| `render.progress` | `{"job", "state": "running" \| "done" \| "failed" \| "cancelled", "frame", "frames", "fps", "path", "encoder"?, "fallback"?, "message"?, "missing_luts"?, "measuring"?, "normalization"?, "light_pass"?, "light"?, "vivid"?, "clips"?, "written"?}`; of an export of photos `{"job", "kind": "photos", "state", "frame", "frames", "fps", "path", "failed", "photo"?, "part"?, "files"?, "message"?}` (see Rendering a timeline, Each clip as a file of its own, Grades in the picture, The sound of an export, and Exporting photos) |
| `render.queue.changed` | `{"jobs": [job, ...], "running": true \| false, "serial": n, "set_aside"?: "<file>"}`: the render queue as `render.queue.list` answers it, each time its table or whether it runs changes; a client keeps the one of the greatest `serial` (see The render queue) |
| `render.queue.progress` | as `render.progress`, of a job of the render queue: `job` is the job of the queue (`job-1`) and `render` its export (`render-7`) |
| `render.presets.changed` | `{}`: the user's render presets were changed; call `render.presets.list` again (see Render presets) |
| `scopes.frame` | `{"scope_id": "scope-1", "view": "timeline", "frame": n, "width": w, "height": h, "rgba": "<base64>"}`: a picture of a scope, to the connection that subscribed it only (see Scopes) |
| `gallery.changed` | `{}`: the Gallery was changed; call `gallery.list` again (see The Gallery) |
| `window_presets.changed` | `{}`: the window presets were changed; call `window_presets.list` again (see Window presets) |
| `photo_presets.changed` | `{}`: the presets of the Photo page were changed; call `photo_presets.list` again (see Presets of the Photo page) |
| `audio_presets.changed` | `{}`: the audio presets were changed; call `audio_presets.list` again (see Audio user presets) |
| `view.pointer` | `{"monitor", "kind": "down" \| "move" \| "wheel" \| "up" \| "cancel", "button", "buttons", "delta", "clicks", "middle_moved", "x", "y", "inside", "window": {"x", "y"}, "shift", "ctrl", "alt", "pen": {"pressure", "tilt", "eraser", "barrel"} \| null}`: what the pointer did on a view that takes it, to the connection that asked only (see Samples and the pointer) |
| `window.state` | `{binding,capture,sequence,phase,reason,selected,event,revision,keys,selected_points}`: owner-only arming, armed, refused and ended states (see Circular and Gradient Window controls) |
| `window.unbound` | `{binding,sequence,revision,reason:"project_changed"}`: original-owner-only retirement when a project change invalidates the binding, even without capture |
| `window.points` | `{binding,sequence,revision,selected_points:[]}`: owner-only, when a project change drops the selected Curve's point selection (see Curve Window controls) |
| `track.progress` | `{job,frame,timeline_frame,done,total,lost,revision}`, and `following` of a track of a Tracker: to the connection that started the track, each time the track so far is written (see Window tracking), and about every 150 ms of a measure of `track.stabilize`, which writes nothing while it goes on (see The stabilizer) |
| `track.state` | `{job,phase,reason,frames,lost,frame,revision,tracked,message?}`, and `trackers` of a track of a Tracker; of a measure of `track.stabilize`, `{job,phase,reason,frames,lost,frame,revision,analysed,method,message?}`: how the track ended (`done`, `stopped`, `failed`), to the connection that started it |
| `automation.written` | `{"timeline", "punch", "lanes", "revision", "failed": [...]}`: a pass of the recording of automation, or a Punch In, written, to every connection (see Recording automation) |
| `audio.analysis` | `{job, state: "running", done, total}` (seconds of sound measured, at most 4 a second), then `{job, state: "done", method, ...}`, `{job, state: "failed", message}` or `{job, state: "cancelled"}`: how an `audio.analyze`, `audio.normalize`, `audio.level_profile`, `audio.level_match` or `audio.noise_learn` goes and ends, to every connection (see Meters, loudness and the analysis of sound) |
| `sync.analysis` | `{job, state: "running", read, files, matched, pairs, done, total}` (at most 4 a second), then `{job, state: "done", method, ...}`, `{job, state: "failed", message, ...}` or `{job, state: "cancelled"}`: how a sync by sound of `multicam.create`, `timeline.auto_align` or `media.auto_sync_audio` goes and ends, to every connection (see Sync by sound as a job) |
| `photo.tool.state` | `{"binding", "photo", "kind", "phase": "idle" \| "stroke" \| "committing" \| "done" \| "refused" \| "ended", "revision"?, "reason"?, "layer"?, "source"?: [x, y], "selection"?: true \| false, "face"?: "f1", "job"?: "pj3"}`: how a tool of the Photo page that is bound stands, to the connection that bound it only (see Tools on photos) |
| `photo.job.progress` | `{"job", "photo", "kind", "stage", "share"}`: how a job on a photo goes, from its stage `queued`, `share` 0 to 1, to the connection that asked it (see Jobs on photos) |
| `photo.job.finished` | `{"job", "photo", "kind", "outcome": "done" \| "cancelled" \| "failed", "revision"?, "reason"?, "message"?, "result"?}`: how a job on a photo ended, to the connection that asked it (see Jobs on photos) |
| `ai.changed` | `{}`: what `ai.models` answers has changed; call it again (see Inference) |

- `by` is the kind of the client that asked (for an undo or a redo, the one that asked for
  that); `made_by` is the kind of the client that made the transaction (for an undo or a redo,
  the one that made the step taken back or done again). Both are `"engine"` for a change that
  the engine made itself (a proxy set on its media), which is no step of the history.
- **Keeping a copy.** Call `project.get` after `hello`; then for each `project.changed`: ignore
  it if `revision` is not above yours; if it applies to yours (its `base`, or `revision − 1`
  where it has none), set your `next_id` to its `next_id` and apply `done` in order; if it
  applies to another revision (which the engine never sends on one connection), call
  `project.get` again. A client that does not read `base` stays right: it fetches the project
  again where a gesture's changes were told together.
- `engine.error` with `kind: "save"`: the project could not be saved; the engine keeps it and
  tries again, more slowly while it keeps failing (at least every 32 s).
- `engine.error` with `kind: "sidecar"`: the sidecar of the file of `media` (at `path`) could not
  be written; the settings are kept in the project all the same. It is told once of each media,
  until its sidecar is written again.

## Security

`project.json` lives in the user's repository (`.columbina/studio`), and may come from anyone who
commits to it; and any client may send transactions. So:

- **Proxies are the engine's own.** The engine reads the file of a proxy, and deletes it when it
  cannot be decoded, when it makes another in its place, and when no media names it as the
  engine starts. A proxy is therefore only ever a file `<id>-<12 hex digits>.mov` (`<id>` of
  `A–Z a–z 0–9 - _`, the id of the media it was made for, or of other media of the same file)
  directly in `<project>/cache/proxies`, compared as the system finds the paths: no `..`, and
  neither `cache` nor `cache/proxies` a link or a junction to elsewhere. `set_proxy` (or
  `add_media`) with another path is refused (`not_a_proxy_path`); a `project.json` that names one
  is read without it (logged `proxy_dropped`). Before each deletion the same is checked again,
  and only a file (not a link) is deleted; anything else is left as it is (logged
  `proxy_not_deleted`).
- **The library of LUTs is listed within its roots.** `luts.list` reads the names of folders
  and files only under the folder of the project and the folders of the library, and the
  contents of the `.cube` files listed there (to tell their kind, never written). It does not go through a link or a junction, neither one that the `folder` asked for
  passes through nor one found below (nor into `cache` of the project, the engine's own), and it
  refuses a `folder` that is not a path of plain names within them. A corrector's `lut` itself
  may still name any absolute path, which the engine reads as a `.cube` when it grades (see
  Grades in the picture).
- **A LUT is written where it is asked for.** `grade.export_lut` writes one `.cube`: by a name
  within the folder of the project (plain names, through no link or junction, not into
  `cache`), or at an absolute path that the client names, as an export of a timeline is, its
  folder there already and not the project's cache, and never over a file of the project's
  media or proxies, a folder or a link; over another file only with `replace`.
- **The Gallery is the engine's own.** Its folders are `<project>/gallery` and the folder of the
  PowerGrades (see The Gallery), which the engine makes; it does not use one that is a link or a
  junction (nor `stills` in it), and reads, writes and deletes only `gallery.json` and the files
  `stills/<id>.json|png|exr|thumb.png` of ids of its own shape, never through a link. A client
  names a still or an album by its id only. `still.export` writes into the folder a client
  names, and `still.import` reads the files it names, as an export and an import of media do.
- **Media paths are the user's sources**, and may be anywhere: `add_media` takes any absolute
  path, and the engine reads (never writes or deletes) the file there when it is loaded,
  scrubbed or made a proxy of. A `project.json` from elsewhere may name a path on another
  computer (`\\server\share\…` on Windows), which the system may sign in to as the media is
  read. This is left to the desktop (which does not let its page send `add_media`) and to a
  later decision.

## Errors

| code | when | `data` |
|---|---|---|
| `-32700` | the line is not JSON (id `null`) | |
| `-32600` | not a request object, `jsonrpc` is not `"2.0"`, no `method`, a bad `id` (answered with id `null`), a request before `hello`, a second `hello`, a `hello` of another protocol, a line over 16 MiB, `view.*` or `engine.yield` from a client that is not the desktop | `{"reason": "protocol", "supported": [2]}` for a `hello` of another protocol |
| `-32601` | no such method; `view.*` (but `view.sample` of a frame drawn off screen), `transport.*` and `scopes.*` (but `scopes.statistics` of a frame drawn off screen) in a `--headless` engine; `media.make_proxy` in an engine that makes no proxies; `engine.yield` in an engine that is not headless | |
| `-32602` | params are not what the method takes (or not an object); an operation that cannot be read; a bad `$name`; a speed of `transport.play` out of −8…8 or 0; `transport.scrub_audio`, `transport.loop` or `transport.play_range` of the source monitor (`{"reason": "monitor"}`); a range of `transport.play_range` that begins before 0 or does not end after it begins (`{"reason": "range"}`); a `level` of `audio.monitor` over 0 dB (`{"reason": "level"}`); `transport.load` of media or a timeline not in the project; `timeline.duration` of a timeline not there; `media.import` or `media.inspect` with no paths or a relative path; `media.thumbnail`, `media.waveform` or `media.make_proxy` of media not there; `media.metadata` of media not there or whose picture is not a still (`{"reason": "not_still", "media": "..."}`); `media.waveform` of a `stream` that is not a stream of sound of the media, or of a `mix` naming a source channel that the media does not have, or of `from` without `to`, `to` without `from`, `to` not after `from`, or `from` at or beyond the last bin (`{"reason": "range"}`, with `bins` for the last); `media.thumbnail` of a frame outside the media, a height outside 1…270 or a width over 16384; a bad parent or rectangle of `view.*`; `render.start` with a bad path, codec, quality, `profile`, `alpha`, `size`, `bitrate`, `keyframe_interval`, `b_frames`, `encoder`, `start_timecode`, timeline, range (an empty timeline has none, so it cannot be exported), `subtitle_tracks` or `audio` (see The sound of an export), and `render.cancel` of a job that is not there; `scopes.*` with bad settings, a scope that is not the connection's, too many scopes or bins out of range; `luts.list` with a `folder` outside the roots; `grade.export_lut` of a size, path, grade or node that it does not take; `transaction.apply` with a `gesture` id that is empty or longer than 64 characters; `view.sample` off the frame or of an even size, and `view.sample` or `scopes.statistics` naming a node that cannot be drawn; `viewer.fusion`, or a `fusion` of `view.sample` or `scopes.statistics`, naming a clip or a node of a composition that the timeline has not | `{"index": i, "reason": "invalid_op"}` for an operation that cannot be read; see names above; `{"reason": "speed"}`; `{"index": i, "path": "...", "reason": "relative"}`; `{"reason": "parent"}` or `{"reason": "rect"}` (`view.*`); `{"reason": "missing", "media": "..."}` or `{"reason": "missing", "timeline": "..."}` (`render.start` too); `{"reason": "stream", "stream": n}` (`media.waveform`, also of a `mix`); `{"reason": "channel", "stream": n, "channel": c}` (a `mix` of `media.waveform`); `{"reason": "out_of_range", "frame": n}`; `{"reason": "subtitle_track", "track": "..."}` for a `subtitle_tracks` entry that is not a subtitle track of the timeline, or is named twice; `{"reason": "subtitle_format"}` for `subtitle_formats` that cannot be; `{"reason": "burn_in"}` for a `burn_in` that cannot be; `{"reason": "clips"}` for a `mode` or `clips` that cannot be; `{"reason": "profile" \| "alpha" \| "size" \| "video_bitrate" \| "keyframe_interval" \| "b_frames" \| "encoder" \| "start_timecode" \| "frame_rate" \| "hdr_codec"}` (the picture of `render.start`, see The picture of an export); `{"reason": "hdr" \| "hdr_light" \| "hdr_vivid", "field"}` (the `hdr` of `render.start`, see The HDR of an export); `{"reason": "bus" \| "rate" \| "audio_codec" \| "bitrate" \| "standard" \| "target" \| "channels" \| "tracks" \| "normalize", ...}` (the `audio` of `render.start`); `{"reason": "settings" \| "missing" \| "too_many" \| "bins", ...}` (`scopes.*`, see Scopes); `{"reason": "outside_roots", "folder": "..."}` (`luts.list`); `{"reason": "size" \| "path" \| "missing" \| "not_a_corrector" \| "cannot_bake", ...}` (`grade.export_lut`, see Generate LUT); `{"reason": "gesture"}`; `{"reason": "outside" \| "size" \| "monitor" \| "node" \| "grade" \| "timeline" \| "clip"}` (see Samples and the pointer); `{"reason": "clip" \| "wrong_track" \| "node" \| "monitor" \| "fusion", ...}` (see The Fusion view) |
| `-32001` | a transaction, undo or redo was refused; the project is exactly as it was; or `render.start` or `photo.export` was refused before anything was written or taken away (with `{"reason":"stopping"}` while the engine is stopping; with no `data` when the export could not be started) | the refusal, below |
| `-32002` | `media.import` or `media.inspect`: a file cannot be read; nothing was added. `transport.load`, `media.thumbnail`, `media.waveform`: the file of the media cannot be opened or decoded. `media.metadata`: the file of the still cannot be opened or read. The analysis of the engine stopped (no `data`) | `{"path": "<as sent>", "reason": "...", "message": "..."}`, below |
| `-32003` | `view.*`: the view cannot be made, there is none, or its window is gone | `{"reason": "..."}`, see The view |
| `-32004` | `transport.*`: no media is loaded, the transport has stopped, or the test hook could not draw; `scopes.statistics`: the monitor shows nothing, or its frame could not be measured; `viewer.fusion` of a clip while the timeline monitor shows no timeline | `{"reason": "..."}`, see The transport; `not_loaded` or `draw` (see Scopes); `not_loaded` (see The Fusion view) |

The connection stays usable after every error.

**Files that cannot be read (`-32002`).** `reason` is one of `not_found` (no such file),
`unreadable` (it may not be read, or it is a directory), `not_utf8` (its path is not UTF-8 or
holds a NUL), `not_media` (libav cannot open it as media of the formats above), `no_streams`
(neither picture nor sound), `unsupported` (what it holds cannot be used: a picture that libav
cannot decode, no duration, a picture with no size or rate), `read` (it cannot be read on, once
opened), or `failed` (the engine failed to read it). `transport.load` gives these too, and
`decode` (its first frame cannot be decoded) and `seek`; `media.thumbnail` and `media.waveform`
may also give `no_video`, `no_audio`, `too_large` or `encode`, and the reading of media may give
`device`, `out_of_range`, `no_encoder` or `write`. Of camera raw (see Plugins): `needs_rate` (a sequence of `CinemaDNG` whose frames say no
rate, taken in without `rate`), `needs_plugin`
(it is of a format that a plugin reads, and that plugin is not installed or cannot be used;
`message` names the plugin), `plugin` (the plugin that reads it failed: it could not be
started, ended, did not answer in time, or answered what it was not asked) and, where what was
asked was given up by who asked, `cancelled`.

**Refusals (`-32001`).** `data` is `{"reason": "...", "message": "...", ...fields}` for a refused
transaction, undo or redo, with
`"index": i` (the place of the refused operation in `ops`) when an operation was refused, and
`{"reason": "empty", "message": ...}` for a transaction with no operations. An undo or a redo is
refused only through a bug of the engine. The refusals that are not of a transaction
(`stale_revision`, and `busy`, `exists`, `part_exists`, `source` and `stopping` of `render.start`,
and `busy` and `stopping` of `photo.export`) carry no
`message` in `data`: it is the `message` of the error. Each `reason` and its fields:

| reason | fields | meaning |
|---|---|---|
| `missing` | `what` (`media`, `bin`, `timeline`, `track`, `clip`, `transition`, `cue`, `named output`, `key`), `id` | the thing named is not there (a `key` of `clip_gain_keys` is named `ticks/scale`) |
| `taken` | `what`, `id` | the id of an added thing is held by another of its kind |
| `reserved` | `id` | an id of the engine's own form (`m`/`t`/`c`/`b`/`x`/`q`/`g`/`n`/`k` + number) not made yet |
| `dollar` | `id` | an id that starts with `$` (only names of a transaction do; the engine replaces or refuses them before this) |
| `out_of_list` | `at`, `len` | an `index` past the end of its list |
| `no_stream` | `media`, `kind` (`video`, `audio`) | the media has no stream for the track |
| `wrong_kind` | `track`, `kind` | a clip moved to a track of the other kind |
| `out_of_source` | `media`, `why` (`length`, `before_start`, `past_end`, `handles`, `marks`) | the clip lasts no frame, shows what is not in its media, a transition needs more of it than there is, or a mark is outside the media (or `mark_in` is not before `mark_out`) |
| `scale` | `scale`, `media_scale` | a time of scale 0, or not of the scale of its media |
| `overlap` | `with` | the clip covers frames that clip `with` covers |
| `out_of_timeline` | `start` | the clip starts before frame 0 |
| `in_use` | `what`, `id`, `by` | media (`what: "media"`) still used by clip `by`; a track of sound (`what: "track"`) that group of tracks, track or bus `by` names (as a member, or as the source of a sidechain or a Ducker); a bus (`what: "bus"`) that track or bus `by` outputs or sends to or drives a sidechain or Ducker of, or that timeline `by` monitors; a VCA (`what: "vca"`) that track, bus or VCA `by` is a member of; a `tracker` of a composition (`what: "node"`) that the `center` of node `by` follows |
| `too_large` | `what` | an integer further than 2^53 − 1 from 0 |
| `zero_rate` | | a rate with a 0 in it |
| `negative_duration` | `ticks` | media lasting less than no time |
| `ids_exhausted` | | the engine has made every id it can |
| `no_id` | | (only for a project that is read, never from an operation) |
| `not_absolute` | `path` | the `path` of a proxy is not absolute (`C:\…`, `\\server\…` or `/…`) |
| `not_a_proxy_path` | `path` | the `path` of a proxy is not a file of the engine's own: `<id>-<12 hex digits>.mov` directly in `<project>/cache/proxies` (see Security) |
| `empty` | | the transaction has no operations |
| `stale_revision` | `expected`, `actual` | `transaction.apply`, `render.start` or `photo.export` with a `revision` that is not the project's (see Methods, Rendering a timeline, and Exporting photos) |
| `busy` | | `render.start` or `photo.export` while an export (of a timeline or of photos) is running |
| `exists` | `path` | `render.start` without `replace` onto an existing movie or SRT |
| `part_exists` | `path` | `render.start` where the partial file `<path>.part` of the movie or an SRT is there (see Rendering a timeline) |
| `source` | `path`, `media` | `render.start` onto the file of media of the project, or of its proxy |
| `stopping` | | `render.start` or `photo.export` while the engine is stopping |

### Additional schema 2 and edit refusals

| reason | fields | meaning |
|---|---|---|
| `locked` | `track` | an edit directly names content on a locked track |
| `ripple_blocked` | `track`, `clip` | an unselected clip occupies frames a ripple would close |
| `no_room` | `track` | there is no usable space for the edit |
| `no_handles` | `clip`, `need`, `have`, `longest?` | insufficient source/coverage; `longest` is the maximum possible transition length |
| `empty_range` | | zero-length range/delta or an edit that cannot move |
| `nothing_at` | `track` (nullable), `frame` | no target clip at the requested frame |
| `no_track` | `kind` | no track for the requested source, or, for a `move` with `to_track`, no track of `kind` for a clip that moves to go to |
| `wrong_track` | `what`, `kind` | content or settings on an incompatible track kind (`what` `fusion`: a composition on a clip of sound) |
| `cue_overlap` | `with` | subtitles overlap on one track |
| `subtitle_shown` | `track` | a subtitle track would be enabled (by `set_track`, `add_track` or `add_timeline`) while subtitle track `track` of its timeline is enabled; a timeline shows one at a time |
| `out_of_range` | `what` | an invalid setting: `width`, `height`, `sample_rate`, `start`, `length`, `speed`, `transform`, `crop`, `gain_db`, `pan`, `fade`, `keys` (a `splice_clip_keys` that would leave a setting no key), `retime`, `retime_unit`, `retime_constant`, `retime_speed` and `retime_source` (speed points that a clip cannot have), `frame`, `hold` and `speed_point` (an edit of the Retime Controls at a frame that the clip has not, a freeze of less than a frame, and the speed point of the first segment, which is not one to clear), `retimed` (what is done to a clip of one speed only, asked of a clip with speed points), `text`, `size`, `position`, `language`, `still`; `rotation` for media whose `facts.video.rotation` is not 0, 90, 180 or 270; `digest` for media whose `identity.digest` is not 64 lowercase hex digits; `by`, `clips` or `cues` for a shift that would change nothing |
| `has_transition` | `transition` | `remove_clip`, `move_clip` or `trim_clip` of a clip that has a transition (remove it first), a `set_clip` that its transition cannot follow, or a `shift_clips` that moves just one end of a transition |
| `not_adjacent` | `left`, `right` | transition endpoints do not meet |
| `cut_taken` | `with` | a transition is already at this cut |
| `too_long` | `transition`, `clip` | transitions cover more than the available clip length |
| `source` | `clip` | `set_clip` cannot change the kind or media of a source, and `trim_clip` gives no `source_in` to a title or color clip (not the `source` of `render.start`, which carries `path` and `media`) |
| `cycle` | `bin` | cyclic bin parenting |
| `nested` | `clip`, `timeline` | clip `clip` is cut from a track of a timeline that shows `timeline`, the timeline of the clip, itself or through others |
| `one_level` | `clip`, `timeline` | clip `clip` is cut from a track of `timeline`, which is not a multicam clip, or is a clip of another timeline on a track of the multicam clip `timeline` |
| `fade_at_transition` | `clip`, `edge` | fade and transition at the same clip end |
| `not_empty` | `bin`, `holds` | removing a bin that still holds content |

As with basic operations, edit refusal indexes refer to the original mixed `ops` array, not
the expanded operation list. Refusal emits no `project.changed` and adds no history step.

### Refusals of sound (schema 4)

| reason | fields | meaning |
|---|---|---|
| `bus_cycle` | `id` | the sound would go round in a loop through track or bus `id`, by outputs, sends, sidechains or duckers |
| `bus_depth` | `id` | a path of buses, each feeding the next, would be more than 6 buses long, ending at bus `id` |
| `too_many_inserts` | | a strip with more than 6 inserts |
| `too_many_sends` | | a strip with more than 10 sends |
| `too_many_outputs` | | a strip with more than 10 outputs |
| `channel_count` | `track` | a track's `channels` do not fit its format (an adaptive one has 1–24), or a clip on it names another number of channels |
| `unknown_bus` | `id` | an output, a send, a sidechain, a ducker or the monitor names a bus that is not there |
| `unknown_vca` | `id` | a strip or a VCA names a VCA that is not there |
| `order` | | a strip's `order` is not `fx`, `dynamics` and `eq` each once |
| `vca_cycle` | `id` | VCAs would be members of each other in a loop |
| `vca_depth` | `id` | a chain of VCAs would be more than 6 long |
| `unknown_group` | `id` | an operation names a group of tracks that is not there |
| `audio_settings` | `why` | a patch of sound (`set_track_audio`, `set_bus`, `set_vca`, `set_track_group`, `set_timeline_audio`) is not an object, names a field that is not known or may not be set so (`id`, `lanes`), or holds a value of the wrong kind; `why` is the reason |

Of automation (T14): `missing` with `what: "lane"` (`id` its path) or `what: "point"` (`id`
`ticks/scale`); `out_of_range` with `what` `lane` (a lane of no setting, of another kind or scale,
of no point, out of the range of its setting, or a switch that is neither 0 nor 1; an insert that
keeps its id with an effect of another kind while a lane names it), `lane_integer` (of a whole
number), `lane_not_wired` (of a setting that the graph does not move as a lane would), `points`, `at`,
`from`, `to`, `by`, `value`, `delta`, `tolerance` or `paths` (see Automation, above);
`wrong_track` with `what: "lanes"`; `empty_range` of a range or a move of nothing. Of
`record_pass` (T16): `out_of_range` with `lanes`, `runs`, `points`, `value`, `to`, `glide` or
`trim` (see Recording automation). Of `lane_fill`, `automation_paste` and `automation_erase`
(T16b): `out_of_range` with `lanes`, `of`, `value`, `points`, `at` or `to`; `empty_range` where
nothing would change (every owner Safe, every category off).

A track that a group, a sidechain or a ducker names is refused as `missing` (`what: "track"`)
where it is not there; `remove_track` of it while it is named is refused as `in_use`. `out_of_range` also
names (schema 4): of a clip `gain_db`, `pan` (also their keys), `fade`, `eq`, `pitch`,
`channels` (a level above 24; a stream or channel that the media has not is silence, never
refused), `sidechain`; of a transition `level` (a level other than 0 dB on one that is not a
crossfade); of a strip `trim_db`, `track_fx` (on a bus), `fader_db`, `pan`, `send`, `outputs`
(two to one bus), `inserts` (two of one id), `vcas` (one twice, or one and a VCA that it is a
member of), `eq`, `dynamics`, `ducker`, the kind of an effect, `lane`; of a VCA `vcas` (as of a
strip); of a timeline `buses`, `vcas` (more than 64), `audio` (its settings), `label` (a bus name
over the longest label); of a group `members`, `linked` (one twice), `label` (a name of a VCA or a
group over the longest label); of the edits of sound `items`, `clips`, `to` (a move onto a key, or
`copy_effects` to none), `at` (a time of scale 0), `interp` (`set_interp` without one) and
`gain_db` (a `delta_db` that is not finite). `set_track_audio` and the operations on the inserts
of a track that is not of sound are `wrong_track` (`what: "strip"`); a `slot`, `from` or `to`
outside a chain of inserts is `out_of_list`. A bus named as a track of
its timeline is refused as `taken` (`what: "track"`). A project read with one of these is
refused with `what` of `bus`, `vca` or `track_group` where the thing at fault is one.

## Rendering a timeline

`render.start` is available to every greeted client, including a headless engine:

```json
{"timeline":"t1","path":"C:/Exports/film.mp4","codec":"h264","quality":"high","range":{"from":0,"to":250},"subtitle_tracks":["S1","S2"],"replace":false,"revision":42}
```

`codec` is `h264`, `hevc`, `prores`, `av1` or `dnxhr`; `quality` is `high`, `medium`, or `small`.
`profile` is optional. Of `prores` it is one of the six profiles of ProRes: `proxy` (422 Proxy),
`lt` (422 LT), `422`, `hq` (422 HQ), `4444` or `4444xq`. Left out, the quality chooses it as it
always did: `high` is 422, `medium` 422 LT and `small` 422 Proxy. Of `h264` it is `baseline`,
`main` or `high` (`high` where it is left out), and of `hevc` `main` for a picture of 8 bits or
`main10` for one of 10 (as its bits say where it is left out). The four of 4:2:2 are given
frames read back from the card as 4:2:2, the two of 4:4:4 frames read back as 4:4:4. `alpha`
(false by default) is of `4444` and `4444xq` alone: the film then has alpha, in 16 bits and
apart from its colours (straight): opaque where a layer lies whole, and nothing where the
timeline has nothing (no clip, or what a crop, an opacity or the alpha of a picture lets
through), where a film without alpha is black. A `profile` of another codec, or of other bits, is refused with
`-32602` and `{"reason":"profile"}`, and `alpha` without one of those two profiles with
`{"reason":"alpha"}`, before anything is written. The other settings of the picture are below
(The picture of an export).
`range` is optional and half-open; when omitted, it covers the full timeline. A client that
exports from a timeline In to an Out frame sends `to` as the frame after the Out, so that the Out
frame is exported. It must be
nonempty and inside the timeline. The first exported frame becomes frame zero in the file.
`subtitle_tracks` lists the subtitle tracks of the timeline to write beside the film as SRT,
as the checkboxes of DaVinci Resolve's Deliver page choose them; it defaults to none. Each must
be a subtitle track of the timeline, named once, shown or hidden: a hidden track is exported
too. Otherwise `render.start` is refused with `-32602` and
`{"reason":"subtitle_track","track":"S9"}` before anything is written. `replace` defaults to
false. `revision` is optional: a client that prepared the export by the project at a revision
(for example the names of the SRT files, which it read with `project.get`, to tell what
`replace` would replace) gives it, and the export is refused with `-32001` and
`{"reason":"stale_revision","expected":n,"actual":k}`, as `transaction.apply` is, where the
project is at another revision, before anything is written or taken away. Unknown fields are
refused, including the `subtitles` of earlier drafts.

The path must be absolute, its parent directory must exist, and its extension must be `.mp4`
(H.264, HEVC, AV1), `.mov` (H.264, HEVC, ProRes, DNxHR) or `.mxf` (DNxHR), in either letter case. Export cannot write inside the project's cache, including
through a directory link, or replace a directory or symbolic link. An existing destination or
SRT with `replace: false` is refused with `-32001` and `{reason:"exists",path}`. A destination
(movie or SRT, or the `.mov` of a ProRes fallback) that is the file of any media of the project
or of its proxy, compared as the system resolves the paths (case-insensitively on Windows), is
refused before anything is written with `-32001` and `{reason:"source",path,media}`. Invalid path,
codec, quality, timeline or range is `-32602`; a timeline that is not there is
`{"reason":"missing","timeline":"..."}`, as for `timeline.duration`. One export runs at a time;
a second start is refused with `-32001` and `{reason:"busy"}`, and one asked for while the engine
is stopping with `{reason:"stopping"}`.

The answer is `{job:"render-1"}` and is queued before that job's first `render.progress`:

```json
{"job":"render-1","state":"running","frame":36,"frames":250,"fps":48.2,"path":"C:/Exports/film.mp4","encoder":"h264_nvenc"}
```

`frame` counts frames completed, not absolute timeline frames; `frames` is the total. Running
notifications are sent at most once per 250 ms. The terminal notification is always sent,
with `state` equal to `done`, `failed`, or `cancelled`. `encoder` is present once opened:
the name of the libavcodec encoder (`h264_nvenc`, `hevc_amf`, `prores_ks`). ProRes is written
by FFmpeg's encoder, not by Apple's, and each frame of it says so: its creator is `Lavc`.
`fallback` is `true` where the film was not written by an encoder of the graphics card as it
was asked: Media Foundation wrote it (`encoder` is `h264_mf` or `hevc_mf`), or ProRes was
written in the place of the codec asked for; `message` says which, and why.
`message` explains a failure, a codec fallback, or a graphics device that was lost and made
again. `path` reports the actual destination.
The project revision and undo history are not changed by an export.

The export uses a snapshot taken at start, independent original-media decoders, the same
scene compositor as preview, and the same graph of the sound (see The sound of an export). It
never uses proxies.
Edits, undo, or deletion of that timeline after start do not change the export. Titles are
composited into the picture. Subtitle tracks are **not burned into the picture**.
The GPU is shared with preview: a waiting preview composition takes the next turn; export
submits and reads back one frame at a time. If the graphics device is lost during an export
(a driver reset), the export waits up to 30 s for a new device, draws the frame it was at
again and goes on: no frame was written for it yet, so the file is whole; the final `message`
says the device was made again. If none can be made, or it is lost three times on one frame,
the export fails, saying so. An encoder that fails after it opened (a frame, the sound or
finishing the file) fails the export with a message naming the encoder and the frame; the
ProRes fallback is only ever taken when no encoder opens, never in the middle of a file. The
sound is AAC at 192 kb/s by default, at the rate of the timeline, in the channels of the bus
monitored (see The sound of an export); a film of a timeline with no enabled clip on an enabled
audio track has no sound. H.264 uses 8-bit picture; HEVC uses
10 bits when the project contains media of more than 8 bits or its output is of HDR; ProRes always
10 bits. The frames are read back from the card as the encoder takes them, so that no sample of
chroma is made of others on the way: 4:2:0 for H.264 and HEVC, 4:2:2 for ProRes 422, 4:4:4 for
ProRes 4444 and 4444 XQ. The picture is tagged with the colours of the project's output space (Colour management,
What colour management does to the picture). If no hardware
encoder can open H.264/HEVC for the picture, the engine writes it, on Windows, with Media
Foundation, the encoders of the system (`h264_mf`, in High, on the processor where the hardware
has none; `hevc_mf`, in Main, by a transform of the hardware): into the file asked for, in 8
bits, at a quality of its own scale (80, 65 and 50 of 100 for `high`, `medium` and `small`, with
a mean of 0.15, 0.10 and 0.06 bits a pixel said beside it, which a transform that sets no rate
by quality goes by) or at the `bitrate` asked for, with the `keyframe_interval` asked for; it has no B-frames and
takes no `profile`. Before a film is given to it, it is given one frame of the size to see that
it encodes it. Where that does not open either (a picture of 10 bits, a system without it), the
engine tries ProRes in a `.mov`, reports that change, and checks the new destination against
the same overwrite rules. Either way `fallback` is `true` and `message` says what wrote the
film. An `encoder` asked for by name is no fallback, and has none.

Each track in `subtitle_tracks` gets an SRT, in the order of the tracks of the timeline: one
track uses `film.srt`; multiple tracks use `film.<language-or-track-name>.srt`. Unsafe filename characters are
replaced, the label is cut to 80 characters (`subtitles` if nothing is left), and names that
are the same regardless of letter case get the suffixes `-2`, `-3`, …, without hashes. Cue times are clipped to
the export range and rebased to zero; frame times use the exact rational frame rate, rounded
down to milliseconds. The file is UTF-8 without a BOM, and every line ends with CRLF, as SubRip
wrote it: the lines of a cue's text (its newlines, `\n`, `\r\n` or `\r`, are normalized), and the
blank line between cues. An empty line inside a cue is written as one space, so
it does not end the cue early. Text is written as it is: players do not
decode entities, so `&`, `<` and `>` are not escaped. Only what a player would read as a tag is
broken up: players (ffmpeg, mpv) read `<` up to the next `>` on a line as a tag (`<i>`, `</b>`,
`<font color=…>`, and drop any other), so a word joiner (U+2060, invisible and zero-width) is
written after each `<` that a `>` follows on its line, and `<i>x</i>` is shown as typed. A `<`
with no `>` after it (`<3`, `a<b`) is written as it is. `{\…}` override codes are written as they
are, so `{\an8}` places a line at the top as players expect.
Tracks not listed are omitted, shown or not; a listed track with no cue in the range produces
an empty SRT.

`subtitle_formats` says how the tracks of `subtitle_tracks` are written: a list of `srt`,
`vtt`, `embedded` and `burned`, each once and in any order; left out, `["srt"]`, as it always
was. An empty list, a way named twice, `embedded` for a file that holds no track of subtitles
(an `.mxf`, or the sound alone), or `burned` for the sound alone is refused with `-32602` and
`{"reason":"subtitle_format"}` before anything is written. `burned` draws the cues into the
picture (see What is burned into the picture); it writes nothing beside the film unless `srt`
or `vtt` is asked for with it.

- `srt`: the SRT beside the film, as above.
- `vtt`: WebVTT beside the film, a file for each track named as its SRT is but `.vtt`
  (`film.vtt`, or `film.<language-or-track-name>.vtt`), checked against the same rules of
  overwriting. It begins with `WEBVTT` and an empty line; its cues are those of the SRT, clipped
  and timed alike, each with its number, its times written `00:00:01.400` (a point before the
  milliseconds); every line ends with LF; `&`, `<` and `>` are written as `&amp;`, `&lt;` and
  `&gt;`, so that no text is read as a tag and none holds the arrow of a cue; an empty line
  inside a cue is one space. `{\…}` override codes are written as they are, and WebVTT has no
  meaning for them. A track with no cue in the range is its header alone.
- `embedded`: each track is a track of the film itself, in `.mp4` and `.mov` (3GPP Timed
  Text, libavformat's `mov_text`: `tx3g` in MP4), in the order of the tracks of the timeline,
  after the sound. It says its language where the track has one that the file has a code for
  (the first part of its BCP 47 tag: ISO 639-2 in MP4, `eng`, `zho`, `deu`; the language of
  QuickTime that libavformat knows by `eng`, `chi`, `ger`; else none, `und`) and its name (the
  name of the track and of its handler). Each cue is a sample from its frame for its frames,
  timed in frames of the film, its text as it is (lines parted by LF; at most 65535 bytes of
  UTF-8); between cues the film shows nothing; a cue that another starts in is cut short
  there, and cues that start at one frame are one sample, a line each. The text has the
  default style of libavcodec's `mov_text` (centred at the bottom, 18 points, white). Where
  ProRes is written in the place of the codec asked for, the `.mov` holds the tracks too.

### The picture of an export

Beside `codec`, `quality`, `profile` and `alpha`, `render.start` takes these of the picture, each
optional. **Without them a request is rendered as it always was**: the encoder is opened with the
same settings, and the file is the same, byte for byte. Unknown fields of `size` and `bitrate`
are refused.

| field | what it asks | left out |
|---|---|---|
| `size` | `{"width", "height", "scaling"?}`: the size of the picture of the file, each side even, from 2 to 16384. The picture of the timeline is made that size on the card, each pixel the mean of what it covers of the timeline: `scaling` `fit` (the default: the whole timeline, as large as fits, in the middle, with bars above and below or at the sides where the shapes differ, black, or nothing of a film with `alpha`), `fill` (the picture filled: the middle of the timeline kept, and what lies beyond the picture cut away) or `stretch` (the whole timeline over the whole picture). The size of the timeline itself scales nothing, whatever `scaling` says. | the size of the timeline |
| `bitrate` | `{"average", "max"?}`, bits a second, of `h264` and `hevc`: the rate is set by a mean of bits (100000 to 800000000) with a most (`max`, no less than the mean, to 1600000000; one and a half times the mean where it is left out), in the encoder's mode of a varying rate (NVENC `vbr`, Quick Sync VBR, AMF `vbr_peak`), and `quality` then chooses nothing of the rate. | a constant quality, by `quality` |
| `keyframe_interval` | the most frames from a key frame to the next, 1 to 6000, of `h264` and `hevc` | about 2 s of frames |
| `b_frames` | the most B-frames between two frames that are not, 0 to 7, of `h264` and `hevc`. Asked (above 0) of an encoder that has none, it is refused with `{"reason": "b_frames", "encoder"}` before anything is written: the `encoder` named, where it has none at all (`hevc_amf`) or opens on this machine without them and not with them; or, with none named, every encoder of the codec that opens here | as the encoder has it |
| `encoder` | the encoder, by the name that libavcodec has for it (as `render.progress` tells it): `h264_nvenc`, `h264_qsv`, `h264_amf`, `hevc_nvenc`, `hevc_qsv`, `hevc_amf`, `prores_ks`, `av1_nvenc`, `av1_qsv`, `av1_amf`, `libsvtav1`, `dnxhd`, and on Windows `h264_mf`, `hevc_mf` (and `h264_videotoolbox`, `hevc_videotoolbox` on macOS). Only that one is tried: where it does not open, the export fails and nothing else is written in its place. | the first that opens for the picture itself (NVENC, Quick Sync, AMF, and then Media Foundation on Windows): each is opened once for its size, its bits and what else is asked of it, and that it opened is kept |
| `start_timecode` | the timecode of the first frame of the file, `HH:MM:SS:FF` (hours to 23, the frame one of the second of the timeline), or `HH:MM:SS;FF` to drop frames, at 29.97 and 59.94 frames a second alone, where the numbers that are dropped do not exist and are refused: the first two of each minute (four at 59.94) but of every tenth, so `00:01:00;00` is none and `00:01:00;02` and `00:10:00;00` are. The file says it by a timecode track (`tmcd`). | the timecode that the timeline starts at (see The timecode that a timeline starts at), where it is not `00:00:00:00` and is a timecode at the rate of the film too; else the file says no timecode |
| `rate` | `{"num", "den"}`, the frames a second of the film, as the project writes a rate, from 1 to 240: the film lasts as long as the range does (it is no change of speed), and frame *n* of it shows the timeline at the time *n* / rate. It has as many frames as last as long as the range, to the nearest, one at the least; `frames` of `render.progress` counts those. The sound is that of the range, untouched: each frame of the film takes the sound of its own time, and the last the rest. `start_timecode`, the cues of subtitles that the film holds (`embedded`) and what is burned in are counted in frames of the film (drop-frame where its rate, 29.97 or 59.94, has it); SRT and WebVTT beside the film say times, which are the same. The rate of the timeline itself, however it is written (`50/2` for `25/1`), converts nothing. An `.mxf` takes its own rates alone (`{"reason": "frame_rate"}`). | the rate of the timeline |
| `rate_conversion` | how a frame of a film of another rate is made, as the Retime Process of a clip: `nearest` (the frame of the timeline nearest its time, a half counted up), `blend` (Frame Blend: the frame at or before its time and the one after, mixed by how far the time lies beyond the first) or `flow` (Optical Flow: the two moved along the motion between them, then mixed). `blend` and `flow` go by the path that shows a retimed clip between two pictures of its media: each layer of media is shown between the picture that its clip shows at the first frame and the one that it shows at the next, mixed as the media has them, before its grade; a layer whose clip is not there at the next frame, or shows the same picture there (a still, a freeze), a clip that is itself retimed by Frame Blend or Optical Flow, a title and a colour are as they are at the first frame, as the transform, crop, opacity, composition and grade of every layer are. It goes with `rate` (`{"reason": "frame_rate"}` without). | `nearest` |

What cannot be is refused with `-32602` before anything is written, with `{"reason": "size" |
"video_bitrate" | "keyframe_interval" | "b_frames" | "encoder" | "start_timecode" |
"frame_rate"}` (`encoder` beside it). ProRes is written at the rate of its profile, every frame a key frame: `bitrate`,
`keyframe_interval` and `b_frames` are refused for it. Where no hardware encoder opens for H.264
or HEVC and ProRes is written instead, the ProRes is of the size and the timecode asked for, and
of nothing else that was asked of the codec that could not be written.

**AV1.** `codec` `av1` is written into `.mp4` alone (libavformat's QuickTime takes none), in 8
bits, or in 10 where the project has media of more than 8 bits or its output is of HDR, by the
first of `av1_nvenc`, `av1_qsv`, `av1_amf` and `libsvtav1` (SVT-AV1, on the processor, which
every machine has) that opens for the picture. `quality` is a constant quality at the
quantizers 23, 29 and 35 of AV1's scale (a constant rate factor of SVT-AV1, at its preset 8),
for about what `h264` and `hevc` keep at theirs. It takes `size`, `bitrate` (SVT-AV1 aims at
the average, and takes no `max`), `keyframe_interval`, `encoder`, `start_timecode`, and
`b_frames` of NVENC and Quick Sync; it has the one profile, and `profile` is refused for it.
An output of HDR is tagged as that of `hevc` is, and of PQ the mastering display is said by the
file (`mdcv`) and by the stream (a metadata OBU).

**DNxHR.** `codec` `dnxhr` is written by libavcodec's `dnxhd`, on the processor, into `.mov`
or `.mxf` (OP1a). `profile` is `dnxhr_lb`, `dnxhr_sq`, `dnxhr_hq` (4:2:2 in 8 bits), `dnxhr_hqx`
(4:2:2 in 10 bits) or `dnxhr_444` (4:4:4 in 10 bits); left out, the quality chooses it: `high`
is HQ, `medium` SQ and `small` LB. The frames are read back from the card as 4:2:2 or 4:4:4 in
10 bits, as the profile samples its chroma, and for the profiles of 8 bits each code is rounded
to the nearest of 8. It is written at the rate of its profile, every frame a key frame:
`bitrate`, `keyframe_interval` and `b_frames` are refused for it, as `alpha` is; it takes `size`
and `start_timecode`. Its picture is 256 × 120 at the least (`{"reason": "size"}`, of the
timeline or of the `size` asked for). An output of HDR is written in `dnxhr_hqx` or `dnxhr_444`
alone (`{"reason": "hdr_codec"}`). An `.mxf` holds DNxHR and no other picture, at 24, 25, 30,
48, 50, 60, 72, 75, 90, 96, 100 or 120 frames a second, or at 1000/1001 of one of those but 25,
50, 75 and 100 (a timeline of another rate is refused with `{"reason": "frame_rate"}`), and its
sound is PCM of 24 bits at 48 kHz and no other (see The sound of an export).

### Each clip as a file of its own

`"mode": "clips"` (`"single"` where it is left out) renders each clip of the range as a file
of its own instead of one film, as the Individual Clips of DaVinci Resolve's Deliver page do
(Reference Manual 20, p. 4046). `clips` says which, and is refused without the mode:

- `"tracks"`: the tracks of picture whose clips are rendered, each named once; the lowest
  track of picture where it is left out. The clips that are on of those tracks that the range
  reaches, in the order of their start (and of the tracks as they are named, where they start
  together): each **whole**, never in part, as Resolve snaps the range to the clips (p. 4060).
  1 to 4096 clips.
- `"handles"`: 0 to 1000 frames (0 where left out) that each film has before the first frame
  of its clip and after its last (Resolve's Add X frame handles, p. 4053), where the source has
  them: as many as the media has before
  the place that the clip begins at and after the place that it ends at (a frame less than it
  says, at its end), and no more before it than the timeline has frames before the clip. A
  clip that is no media (a title, a colour) and a clip that is retimed (another speed than its
  source's, backwards, or with speed points) has none. The clip is lengthened in its place:
  its fades and its keys lie at its new ends.
- `"name"`: the name of each file without its extension, `{stem}_{index}` where left out:
  `{stem}` is the name of the file that `path` names, `{index}` the number of the clip among
  those rendered, from 1, in three digits at the least, `{clip}` the name of the clip (its own
  where it has one, else that of its media), `{reel}` the name of the reel of its media
  (nothing where the media says none) and `{track}` the id of its track; what else it holds is written as it is. Another
  `{…}`, an empty name and one that names a folder are refused. Each name is made safe as the
  names of SRT files are (`clip` where nothing is left), and names that are the same whatever
  the case of their letters get `-2`, `-3`, …. The files lie in the folder of `path`, with its
  extension; `path` itself is not written. A client that has variables of its own for names
  (the queue) works them out first and hands on a `name` in which only these five are left.

**What a film of a clip holds.** It is rendered as any film is, with every other setting of
the request, of the timeline with that clip alone: the clip as its track shows it were the
track on (its source, its composition and its stabilizer, its transform, crop, composite mode,
opacity and fades, its grade and its group's), then the timeline's grade and the output
transform; and the sound of the clips that are linked with it (its link group), through the
tracks and the buses of the timeline, by the `audio` of the request. It holds **nothing of
the other tracks of picture** (no title or picture that lies over or under it), **no
transition** into a neighbour (the clip is whole, to its own first and last frame), **no
subtitle** (`subtitle_tracks` is refused with the mode, burned in or beside), and no sound of
clips that are not linked with it. The film of a clip without linked sound has the sound
that the request asks for, silent. The grade of the timeline is always rendered into the films
(Resolve's Render Timeline Effects, on).
`burn_in` is burned into each film; its timecode is `start_timecode` counted from the first
frame of each film. (Resolve writes the timecode of the source into each file, and can render
at the source's size and rate: this model's media says no timecode, and the films are of the
size and the rate of the request.)

`render.progress` of such an export tells of the film that is being written as it does of one
film (`frame`, `frames`, `path`, `encoder`), and beside it `"clips": {"index", "count", "clip",
"frame", "frames"}` (the number of that film, from 1, of how many; its clip; and the frames
written of all the films, of how many) and `"written": ["<path>", …]`, the films that are
finished. Each film is published when it is finished: an export that is cancelled or fails
keeps the films in `written` and takes away the one that it was at. What cannot be is refused
with `-32602` and `{"reason": "clips"}`; a film that is there is refused as `exists`, as the
one film is. `render.files` says the files beforehand.

### What is burned into the picture

Subtitles (`"burned"` in `subtitle_formats`), a watermark and a line of data (`burn_in`) are
drawn into the picture itself. They are one scene of their own for each frame, of the size of
the pictures of the file, composed on the card over the picture **once it is scaled to the
size of the file (`size`) and went through its output transform**, the last thing before it is
made Y'CbCr and read back: so letters are drawn at the size that they are written at, whatever
the size of the timeline, and are as sharp as that size has them. Their colours are those of
titles: Rec.709, white at the Graphics White Level of the project's colour management, and
then through the Output LUT and the output transform; so in an output of HDR what is burned in
is where a title of the timeline is, not at the peak. A film with `alpha` takes none of it
(`{"reason": "burn_in"}`), nor does the sound alone. A film into which nothing is burned is
rendered as it always was.

- **Subtitles.** The cues of the tracks of `subtitle_tracks`, shown or hidden, that cover the
  frame of the timeline that the frame of the film shows, a track at a time in their order:
  drawn as the viewer draws the subtitles of a timeline, white with a black outline, in the
  middle, their bottom a twentieth of the height above the bottom, letters a twentieth of the
  height of the picture of the file high. (The model has no style of a track or of a cue;
  where it has one, it is read where these are drawn.)
- **`burn_in.watermark`**: `{"image": "<absolute path>"}` (a still, as media of stills is read:
  PNG, TIFF, OpenEXR, with its alpha) or `{"text": "…"}` (one line of 1 to 256 characters,
  white), one of the two, with where it is put (below).
- **`burn_in.data`**: one line of the parts asked for, in this order, two spaces between them:
  `"timecode": true` (the record timecode: `start_timecode` counted on by the frames of the
  film, at the rate of the film, passing over the numbers that a drop-frame timecode drops;
  from the start timecode of the timeline where no `start_timecode` is given, which is
  `00:00:00:00` where the timeline says none), `"source_timecode": true` (the timecode of the
  source of the clip on top: what its media says of its first frame, counted on by the frames
  of the media that the clip has come to; left out where the media says none),
  `"clip_name": true` (the name of the clip seen on top of the others that has one: its own,
  else that of its media), `"frame": true` (the number of the
  frame of the film, from 0), `"text": "…"` (one line). One part at the least. `"background"`
  (true where left out) lays a box of half-opaque black behind the line, a third of the height
  of its letters about it.
- **Where each is put**: `"anchor"` is one of `top_left`, `top`, `top_right`, `left`,
  `center`, `right`, `bottom_left`, `bottom`, `bottom_right` (`bottom_right` of a watermark and
  `bottom` of the data where left out): that place of the thing lies at that place of the
  picture, 0.025 of the height of the picture in from the edges that the place lies on; `"x"`
  and `"y"` (−1 to 1, 0 where left out) move it by that share of the width to the right and of
  the height down. `"size"` is the height of the letters of a text as a share of the height of
  the picture (0.01 to 0.5; 0.04 of a watermark and 0.035 of the data where left out), and the
  width of an image as a share of the width of the picture (0.01 to 1; 0.15), its shape kept.
  `"opacity"` is above 0 and at most 1 (1 where left out).

The watermark lies under the line of data, and the subtitles over both. What cannot be is
refused with `-32602` and `{"reason": "burn_in"}` before anything is written; unknown fields
are refused.

### The HDR of an export

Plan T5 of phase 5. `hdr` of `render.start` is optional, every field of it too; unknown fields
are refused. **Without it a request is rendered as it always was.** It is of a film whose output
is of PQ (the output space of the project, see Colour management): of any other output, or of
the sound alone, `light` and an enabled `vivid` are refused with `-32602` and `{"reason":
"hdr", "field": "hdr"}` before anything is written.

```json
{"hdr": {"light": "measure", "vivid": {"enabled": true, "statistics": "frame", "curve": "display"}}}
```

**The light of the content** (`MaxCLL` and `MaxFALL`, CTA-861.3). Every frame of a film of PQ is
measured as it is given to the encoder: after the output transform, at the size of the file, as
the Y'CbCr of 10 bits that the encoder takes, made R'G'B' again by the matrix of the file, each
pixel with the sample of chroma that it lies in. A pixel is measured by the greatest of its R, G
and B in linear light (`maxRGB` of CTA-861.3, Annex P), not by its luminance; `MaxCLL` is the
greatest of that over every pixel of every frame, and `MaxFALL` the greatest over the frames of
its mean over the pixels of a frame, each in whole nits, rounded up. The pixels are those of the
whole frame, with the bars of a picture fitted into another shape. A code is counted to the
4095th of the range of PQ.

`hdr.light` says how the file comes by it:

| `light` | what is written | where |
|---|---|---|
| left out | what was measured of the frames as they were written | the file alone (`clli`), written with its index at the end; the stream says nothing of it, its first frames being written before the last is seen |
| `{"max_cll", "max_fall"}` | these numbers (`max_cll` 1 to 10000, `max_fall` 1 to `max_cll`; else `{"reason": "hdr_light", "field": "light"}`) | the file (`clli`), and the encoder is given them with the mastering display, on its context and on every frame, so that an encoder that writes them into the stream does from the first frame (the SEI of HEVC, the metadata OBU of AV1) |
| `"measure"` | what a pass of its own over the whole range measured | as given numbers. The pass draws every frame as the film does and writes none, so the export takes about twice as long; `render.progress` carries `light_pass`: `{"frame", "frames"}` while it runs, and `frame` stays 0. It is run for `hevc` and `av1`, whose streams carry the light; `prores` and `dnxhr` say it in the file alone, which is written at the end either way, so no pass is run for them |

Whichever it is, the terminal `render.progress` of a film of PQ carries `light`:
`{"max_cll", "max_fall", "written": {"max_cll", "max_fall"}, "stream"}`: what was measured of
the frames written, what the file says, and whether the encoder was told it before the first
frame (`stream`). Which encoders then write it into the stream is theirs to say: NVENC (HEVC
and AV1), Quick Sync, AMF and SVT-AV1 are given it as FFmpeg 9.0 has them read it.

**HDR Vivid.** `hdr.vivid` writes the dynamic metadata of HDR Vivid (T/UWA 005.1-2022 of the UHD
World Association, first of CUVA) into the film: of an output of PQ, written as `hevc` in 10
bits into `.mp4` or `.mov`. The standard carries it in HEVC, VVC, AVS2 and AVS3 and defines no
carriage in AV1; here it is written into HEVC alone. Anything else is refused with
`{"reason": "hdr_vivid", "field"}` (`codec`, `path`, `targets`, `sets` or `saturation`) before
anything is written. A film whose codec could not be written (no encoder of HEVC of 10 bits
opens, and ProRes would be written in its place) fails at its first frame instead.

| field | what it asks | left out |
|---|---|---|
| `enabled` | whether the metadata is written; `false` asks for nothing, whatever else is said | required |
| `statistics` | `frame`: each frame carries the statistics of its own picture. `scene`: each frame carries those of its whole scene, the frames between two cuts (wherever a clip of picture that is on, of a track that is on, begins or ends in the range), measured in a pass before the film is written, as `"measure"` of the light is | `frame` |
| `curve` | `display`: no curve is written (`tone_mapping_enable_mode_flag` 0), and a display makes its own of the statistics, as 9.2.2 of the standard has it. `base`: a set of tone mapping parameters for each display of `targets`, its base curve that which a display of that luminance would make of the statistics itself (9.2.2 and 9.2.3 with the values that the standard presets), with no cubic spline and no adjustment (`base_param_Delta_enable_mode` and its factor 0). `given`: the sets of `sets`, of every frame | `display` |
| `targets` | of `base`: the most nits of one or two displays, each more than 100 and no more than 10000, none twice. A set for SDR (about 100 nits, the code 2080) is not made: its curve is that of another process of the standard | required of `base`, refused of the others |
| `sets` | of `given`: one or two sets, each `{"target", "base"?, "splines"?}` by the codes of the syntax (7.3 and 7.4 of the standard): `target` (12 bits: PQ × 4095 of the display, 2080 for SDR); `base`: `{"m_p"` (14 bits, `m_p` × 16383 / 10)`, "m_m"` (6, × 10)`, "m_a"` (10, × 1023)`, "m_b"` (10, × 1023 / 0.25)`, "m_n"` (6, × 10)`, "k1"`, `"k2"` (0 or 1)`, "k3"` (1, or 2 for the maximum of the frame)`, "delta_mode"?` (3 bits)`, "delta"?` (7 bits)`}`; `splines`: none, one or two of `{"mode"` (0 to 3)`, "mb"` (8 bits, of the modes 0 and 2 and no other)`, "th"` (12)`, "delta1"`, `"delta2"` (10)`, "strength"` (8)`}`. A value that its field does not hold, or that the standard reserves, is refused | required of `given`, refused of the others |
| `saturation` | the gains of colour saturation, no more than seven, each a code of 8 bits (the gain × 128) | none (`color_saturation_mapping_enable_flag` 0) |

The statistics are those of 7.4.2 to 7.4.5 of the standard, of the same count of the frame
that its light is measured by: the least and the greatest `maxRGB` of its pixels in PQ, their
mean taken of their linear light and said in PQ (A.6), and what 90% of them are at or below
less what 10% are (A.7), each as PQ × 4095. Each frame's metadata is an SEI of its access unit:
a prefix SEI (NAL unit type 39) of `user_data_registered_itu_t_t35` (payload type 4), country
code 0x26, `terminal_provide_code` 0x0004, `terminal_provide_oriented_code` 0x0005 (version
1.0), then `dynamic_metadata()` with `system_start_code` 0x01, put into each packet as the
encoder gives it, before its first slice and after what precedes that slice, of the temporal
layer of the slice; a frame keeps its own metadata whatever order the encoder gives its packets
in (B-frames). Once the file is whole, the sample entry of its track of HEVC (`hvc1`) is given
a `cuvv` box after its own boxes (`cuva_version_map` 0x0001, `terminal_provide_code` 0x0004,
`terminal_provide_oriented_code` 0x0005, 30 bytes), every box around it made as much longer and
every chunk offset of every track moved by it; and the file is read back, its box and the SEI
of every frame in the order that the frames are shown in. A file that does not say what was
written fails the export, and nothing is published.

The terminal `render.progress` of such a film carries `vivid`: `{"frames", "statistics",
"curve", "verified": true}`: how many frames carry the metadata, and that the file was read
back.

What is **not** made: the curve that Appendix A of the standard (informative) would choose for
a scene before it is encoded, and its cubic splines. The published text does not fix it (the
gains by which one of its four processes is chosen have no value, a threshold is given in two
units, and the splines are given no mode), and nothing of it is guessed; `base` is the curve of
the display itself, said outright, and `given` writes whatever a client works out. HLG, AV1,
AVS2, AVS3, VVC, and the signalling of HLS, DASH and TS are not written.

The metadata is **not certified**. No device was at hand to show it: what is held to is the
syntax, read back here and readable by FFmpeg (`ffprobe -show_frames` prints it as "HDR
Dynamic Metadata CUVA 005.1 2021 (Vivid)"). A page that offers it names it
"HDR Vivid 元数据（未经认证）" / "HDR Vivid metadata (uncertified)", and shows no logo of HDR
Vivid: the name and the mark are the UHD World Association's.

### The preview of HDR Vivid

`render.hdr.preview` says what an export of PQ would say of the light of one frame of a
timeline and of its HDR Vivid metadata, for the panel that sets `hdr.vivid`: nothing is
written, and nothing of the project changes. It is refused as `render.start` refuses `hdr`
where the output of the project is not of PQ (`-32602`, `{"reason": "hdr", "field": "hdr"}`);
a timeline that is not there is `{"reason": "missing", "timeline"}`, a frame that it has not
`{"reason": "out_of_range", "frame"}`, and a `height`, `points` or `targets` beyond what it
takes `{"reason": "height" | "points" | "targets"}`. A frame that cannot be drawn or read is
`-32004` with `{"reason": "draw"}`.

| field | what it asks | left out |
|---|---|---|
| `timeline`, `frame` | the frame of the timeline that is measured | required |
| `height` | how many pixels high the frame is drawn, 16 to 2160 (no higher than the timeline) | 270 |
| `scene` | whether the statistics of the scene of the frame are measured too, which draws its frames | `false` |
| `targets` | the most nits of up to four displays whose own curve is told | those of `hdr.vivid.targets` |
| `points` | how many points each curve is told as, 2 to 257 | 65 |
| `hdr` | the `hdr` of `render.start`: its `vivid` is looked at (`light` and `enabled` are taken and not looked at); a number of a set may be any whole number, to be said wrong and not refused | nothing given is checked or drawn |

**The frame that is measured is not a frame of an export.** It is drawn off screen as
`timeline.thumbnail` draws its own, through the same grades and the same output transform, and
counted as an export counts its frames (each pixel by the greatest of its R', G' and B' in PQ,
to the 4095th); but it is the R'G'B' of the output as the card has it, not the Y'CbCr of 10
bits and 4:2:0 that the encoder takes; it is small, 270 pixels high by default, since the
statistics are of the whole picture and hardly move with its size, while the greatest light is
that of the brightest pixel, and a highlight of a few pixels is dimmer in a small picture (a
`height` of the timeline's measures every pixel); and it is the frame of the timeline itself,
not scaled to another size of file, with nothing burned in, and not mixed of two where the film
has another rate. `width` and `height` of the answer say the size that it was drawn at.

- `light`: the greatest and the mean light of the frame in nits, as `MaxCLL` and `MaxFALL`
  count one frame. `mastering_nits`: the most nits of the display that the film is mastered on.
- `statistics`: `{"minimum", "average", "maximum"}`, each `{"code", "pq", "nits"}` (the code
  of 12 bits that the stream carries, the value of PQ from 0 to 1, and the nits), and
  `"variance": {"code", "pq"}`, a width of PQ that has no nits.
- `scene`: the scene of the frame among those of the timeline (the frames between two cuts,
  wherever a clip of picture that is on, of a track that is on, begins or ends): its `index`
  from 0, its first frame `from` and the frame after its last `to`. The first scene of an
  export of a range begins where the range does. With `scene: true`, `statistics` of the scene
  as above and `drawn`, of how many frames of it they are: all of them, or of a scene of more
  than 240 frames, no more than 240 evenly apart (an export measures every one). They are kept
  for the next request of the same scene of the project at the same revision.
- `basis`: of which statistics the curves below are made: `scene` where `hdr.vivid.statistics`
  is `scene` and the scene was measured, else `frame`.
- `axis`: the decades of nits from 0.01 to 10000, each `{"nits", "pq"}`, for the axes of a plot.
- `references`: for each display asked for, what a display of that luminance makes of the
  statistics itself (9.2.2 and 9.2.3 of the standard, with the values that it presets), which
  is the set that `curve: "base"` writes for it: `{"target", "target_nits", "max_lum": {"pq",
  "nits"}, "base": {...}, "values": {...}, "points": [...]}`. `target` is the code of the
  display; `max_lum` the highest luminance correction value of the frame for it, the light
  that the curve shows at the most of the display; `base` the base curve as the codes of
  `hdr.vivid.sets`, so that a client copies it into a set; `values` the same parameters as
  numbers (`m_p`, `m_m`, `m_a`, `m_b`, `m_n`, `k1`, `k2`, `k3`); `points` the curve from black
  to `max_lum`, evenly apart in PQ, each `{"in", "out", "in_nits", "out_nits"}`. A display of
  100 nits or less, or of more than 10000, has `{"target_nits", "fault"}` alone.
- `sets`: for each set of `hdr.vivid.sets`: `{"target", "sdr", "faults": [...]}`, and, of a set
  with nothing wrong, `target_nits`, `values` and `delta` (the factor of adjustment) of its
  base curve, `points` of that curve from black to the `max_lum` of its display (of a set
  without a base curve, the curve of its display), and `reference`, the curve of its display
  as above, for a client to put back. A set for SDR (`target` 2080, `sdr` true) is checked and
  not drawn.
- `faults`: everything that `render.start` would refuse of `hdr.vivid`, each `{"field",
  "reason", "message"}`: `field` the path of what is wrong (`targets`, `sets`,
  `sets[0].base.m_p`, `sets[1].splines[0].mb`, `saturation[3]`); `reason` `range` (no code of
  the bits of its field), `reserved` (a value that the standard reserves), `mb` (carried of
  another mode, or missing of one that carries it), `count` (more or fewer than the syntax
  has), `curve` (what is of another curve; or parameters whose curve has no value at some
  light) or `syntax` (the writer's own word); `message` the sentence. `valid` is whether there
  is none. The faults of a set are in its own `faults` too.

**What a curve here is.** The base curve of formula 16 of the standard, of a display whose most
luminance is the target of its set, which uses the parameters as they are (9.2.1). What a
display does after it is not drawn: the linear and cubic splines of 9.3 (those that a display
puts in the dark itself, and those of a set), and the conversion of 9.4. The splines of a set
are checked, and written by an export as they are given.

### The sound of an export

Plan T6 of phase 3. The export runs the same graph of the sound as playback (the timeline's
tracks, buses, VCAs, effects and lanes), built for export from the snapshot: a Listen of a
sidechain is never exported, every clip is read by a reader that waits for it (a clip that is
heard and cannot be read fails the export), and the graph starts at the first sample of the
range with the preroll that playback from the same sample has (what the strips need to settle,
and what each clip under way there needs, its equalizer and effects and the strips after them,
but no further back than where its effects start; at most 10 s). So the sound exported from a sample is, to the bit, the sound that playback from that
sample gives the device (the null test: a playback captured with `--sound capture=<path>` less an
export as `pcm_f32le` is nothing but zeros), where:

- the file is at the rate of the device (another rate is made by another filter);
- the bus is stereo, or is compared as the device hears it (another format is folded into two
  sides by the device);
- no sample goes beyond ±1, or the file is of floats (the device's copy, and AAC and PCM of 24
  bits, are clipped);
- the playback started where it was asked: a playback whose graph is not built and prerolled
  within 2 s goes on by the clock of the system and starts its sound again half a second ahead of
  the picture (see The transport), at a sample of its own and not at the requested frame. The
  session that a playback starts as the device is first made ready starts where the clock is by
  then, a sample or so after the frame; the digest's `audio_sample` less `audio_samples` is where
  each session started.

An export of a range and one of the whole timeline come within −90 dBFS of each other after the
preroll where the graph settles within 10 s.

`audio` is optional, every field of it too; unknown fields are refused:

- `bus`: the bus rendered, a main output (a bus that outputs to no bus) or the bus monitored; by
  default the bus monitored, else the first main output. The file has the channels of its format
  (mono, stereo, 3.0, 4.0, 5.0, 5.1, 7.0, 7.1), laid on the speakers of the file in the order of
  libav's channels: 5.0 and 5.1 with the surrounds at the back (5.1 is `FL FR FC LFE BL BR`, as
  WAV and AAC have it), 7.0 and 7.1 with the surrounds at the sides and the rears at the back
  (`FL FR FC LFE BL BR SL SR`), the S of 4.0 at the back centre.
- `rate`: samples a second of the file, 7350 to 192000; by default the timeline's
  (`sample_rate`), and 48000 in `.mxf`, which holds no other. Another rate is made by the windowed sinc that makes the device's rate. AAC
  takes only the rates of the table of MPEG-4 audio: 7350, 8000, 11025, 12000, 16000, 22050,
  24000, 32000, 44100, 48000, 64000, 88200 and 96000.
- `codec`: which file holds which is this table, and what a file does not hold is refused
  (`{"reason": "audio_codec"}`); by default the codec of the file, the first of its row that
  the table marks so.

  | `codec` | written by | `.mp4` | `.mov` | `.mxf` | `.wav` | `.m4a` | `.flac` | `.mp3` | `.opus` |
  |---|---|---|---|---|---|---|---|---|---|
  | `aac` | libavcodec's `aac` | default | default | | | default | | | |
  | `pcm_s24le` | | | yes | default | default | | | | |
  | `pcm_f32le` | | | yes | | yes | | | | |
  | `flac` | libavcodec's `flac`, in 24 bits | yes | | | | | default | | |
  | `mp3` | LAME (`libmp3lame`) | yes | yes | | | | | default | |
  | `opus` | `libopus`, in Ogg where it is alone | yes | | | | | | | default |

  All but PCM of floats are clipped to −1…1, the one place where the sound of an export is
  clipped; PCM of floats is written as the graph gives it, over 1 too. FLAC keeps every
  sample to the step of its 24 bits. MP3 and Opus are written with one or two channels (a bus
  of more is refused with `{"reason": "channels", "bus"}`, unless each of its channels is a
  track, `split_channels`), MP3 at 32000, 44100 or 48000 samples a second and Opus at 8000,
  12000, 16000, 24000 or 48000 (`{"reason": "rate"}` at another).
- `bitrate`: of AAC, MP3 and Opus, 128000, 192000 (the default), 256000 or 320000; PCM and
  FLAC take none.
- `buses`: in the place of `bus`, several buses (1 to 16), each a main output or the bus
  monitored and each named once: the film has a track of sound for each, in this order, named
  after its bus (the name of the track and of its handler, in MP4 and QuickTime). Each bus is
  rendered by a graph of its own, started at the same sample. Of a film only (`.mp4`, `.mov`,
  `.mxf`): the sound alone is one track (`{"reason": "tracks"}`). `bus` and `buses` together
  are refused (`{"reason": "bus"}`), and Audio Normalization is of one bus
  (`{"reason": "normalize"}` with several).
- `split_channels`: `true` writes each channel of each bus as a track of its own, of one
  channel, in the order that the file has the channels of the bus, named after its bus and its
  speaker (`Bus 1 L`, `Bus 1 R`; `C`, `LFE`, `S`, `Ls`, `Rs`, `Lrs`, `Rrs`; after its bus alone
  where it has one channel). Of a film only, and of 16 tracks at the most
  (`{"reason": "tracks"}`). Audio Normalization, of one bus, is done before its channels are
  taken apart.
- `normalize`: Audio Normalization of the Deliver page (p. 4055), of this export only, never of
  the project: `{"standard", "target"?, "mode": "normalize" | "optimize"}`. `standard` is an id
  of the table of loudness standards (`ebu-r128`, `spotify`, `apple-podcasts`, …); `target`, in
  LUFS from −60 to 0, is the standard's target by default (the timeline's Target Loudness for a
  standard without one). The bus is measured first over the whole range (BS.1770, its true peak
  by 8 times oversampling), then: `normalize` adds the gain that brings it to whichever of the
  target and the standard's highest true peak it meets first; `optimize` adds the gain that brings
  it to the target and, where its true peak would go over the highest, a limiter of true peaks
  after it (the Limiter effect, its ceiling at the highest true peak, release 100 ms), and
  measures again: the loudness that the limiter took is given back once where it is more than
  0.1 LU, and the ceiling is lowered by what the true peak still goes over, twice at the most.

Without `audio`, a film of a timeline that has no clip of sound that is on has no sound and
needs no bus. Audio Normalization asked for of a film without sound is not done, and `message`
says so.

While Audio Normalization measures, before the first frame is written, `render.progress` carries
`measuring`: `{"pass", "passes", "frame", "frames"}` (pass `pass` of at most `passes`, `frame` of
`frames` samples of it measured); each pass is told as it starts. `fps` counts from the end of
the measuring.

With `"video": null` the sound is exported alone, without `codec` or `quality`, into a `.wav`,
an `.m4a`, a `.flac`, an `.mp3` or an `.opus`, in the codec of that file where none is asked
for; the range is still in frames of the timeline, and the progress counts them. `encoder` of
`render.progress` is then the encoder of the sound (`pcm_s24le`, `aac`, `flac`, `libmp3lame`,
`libopus`). A bus, rate, codec, rate of bits, standard or target that cannot be is refused with
`-32602` and `{"reason": "bus" | "rate" | "audio_codec" | "bitrate" | "standard" | "target" |
"channels" | "tracks" | "normalize"}` (`bus`, `rate`, `bitrate` or `standard` beside it) before
anything is written.

`render.progress` carries, once Audio Normalization has measured, `normalization`:
`{"standard", "mode", "target", "true_peak_max", "gain_db", "ceiling_db" | null,
"before": {"integrated", "true_peak"}, "after": {"integrated", "true_peak"}, "met"}`
(LUFS and dBTP; `after` measured again where a limiter was put in, else `before` raised by the
gain; `null` for silence). Where it could not meet the standard (`met` false: a sound of no
loudness, left as it is, or one that came as near as it could), `message` says so too.

`render.cancel {job}` answers `{}` and requests cancellation; wait for the terminal progress
notification before assuming its files have been cleaned up. An unknown job is `-32602`.
Cancellation of the most recently completed job is harmless. Engine shutdown cancels and
joins its export before releasing the project.

The movie and SRTs are first written beside their destinations as `<path>.part`. Existing
partial files are not overwritten: one that is there when an export starts (left by an engine
that ended while it exported, or by another program) is refused before anything is written
with `-32001` and `{reason:"part_exists",path}`, `path` naming the partial file. With
`replace: true` it is deleted once every other check of the export has passed (a refused export
deletes nothing), unless a program still has it open (as ffmpeg has the file it writes; Windows
then refuses to delete it) or it is not a file: then it is refused so too.
On cancellation or failure these owned partials are
removed. At publication, sidecars are renamed first and the movie last; previous destinations
are retained in temporary backups until all renames succeed, then removed. A publication
failure rolls back previously renamed files. If the filesystem prevents restoring a backup,
the old file is retained and its recovery path is logged as `render_restore_failed`.

## The render queue

Plan T9 of phase 5 (the Render Queue of the Deliver page, p. 4031–4032, p. 4061–4063). A project
has a table of **jobs**: exports that wait, are rendered one at a time in the order of the table,
and stay in the table once they have ended, until they are taken away.

| method | params | result |
|---|---|---|
| `render.queue.list` | none, or `{}` | `{"jobs": [job, ...], "running": true \| false, "serial": n, "set_aside"?: "<file>"}`: the jobs in the order they are rendered, whether a run goes on, and how many times the queue changed since the engine started |
| `render.queue.add` | `{"jobs": [{"settings": {...}, "kind"?: "timeline" \| "photos", "name"?: "...", "preset"?: "..."}, ...], "utc_offset"?: 480}` | `{"jobs": [job, ...]}`: 1 to 64 jobs added after those of the table, all of them or none, each `queued` |
| `render.queue.name` | `{"settings": {...}, "preset"?: "...", "utc_offset"?: 480, "job"?: "job-1"}` | `{"name", "path", "output", "files": ["<path>", …], "variables": ["timeline", …], "exists": ["<path>", …], "duplicate": "job-1" \| null, "clips_name"?}`: the name of the file of a job of a timeline with these settings worked out, as `render.queue.add` works it out, and what is in its way; nothing is kept (see The name of the file) |
| `render.queue.change` | `{"job": "job-1", "name"?: "...", "settings"?: {...}, "preset"?: "..."}` | the job: what is given of a job that waits is changed (its `settings` whole), what is not is left |
| `render.queue.remove` | `{"jobs": ["job-1", ...]}` | `{"removed": ["job-1", ...]}`: all of them or none; never the one that renders |
| `render.queue.reorder` | `{"jobs": ["job-2", "job-1", ...]}` | `{}`: the table in that order, which names every job once |
| `render.queue.clear` | `{"which": "finished" \| "all"}` | `{"removed": ["job-1", ...]}`: the jobs that ended (`finished`), or all but the one that renders (`all`) |
| `render.queue.start` | none, `{}`, or `{"jobs": ["job-1", ...]}` | `{"started": ["job-1", ...], "serial": n}`: a run of every job that waits, or of the jobs named alone (Render Selected); `serial` is that of the queue once the run is made |
| `render.queue.stop` | none, or `{}` | `{"stopped": "job-1" \| null}`: the run ended; the job that renders is cancelled, the others go on waiting |
| `render.queue.retry` | `{"jobs": ["job-1", ...]}` | `{"jobs": [job, ...]}`: jobs that ended wait again, with nothing kept of their last rendering |

**A job.**

```json
{"id":"job-3","name":"Timeline 1","kind":"timeline","settings":{"timeline":"t1","path":"C:/Exports/{timeline}_{resolution}.mp4","codec":"h264","quality":"high"},"preset":"YouTube 1080p","utc_offset":480,"status":"done","output":"C:/Exports/Timeline 1_1920x1080.mp4","progress":{"frame":250,"frames":250,"fps":48.2},"added":"2026-11-20T07:30:45Z","started":"2026-11-20T07:31:00Z","ended":"2026-11-20T07:31:06Z","revision":42,"result":{"path":"C:/Exports/Timeline 1_1920x1080.mp4","bytes":10485760,"frame":250,"frames":250,"fps":48.2,"encoder":"h264_nvenc"}}
```

- `id`: `job-<n>`, never given twice in a project.
- `kind` and `settings`: what it renders. A job of a `timeline` (the default) has the params of
  `render.start` as its `settings` (the picture, the sound, the range, the subtitle tracks,
  `replace`), and a job of `photos` those of `photo.export`: an export of photos is a job of the
  same queue. Neither takes a `revision`.
- `name`: for a person to read; the name of the timeline (`Photos (n)` for photos) where none is
  given. `preset`: the name of the preset that the job was made from, for a person to read; it
  binds nothing. Each is of 1 to 200 characters (`out_of_range` with `what`).
- `utc_offset`: the minutes that the clock of the client is ahead of UTC (−720 to 840, else
  `utc_offset`), by which `{date}` and `{time}` of the name of its file are filled; UTC where it
  is left out. The engine reads no time zone.
- `status`: `queued`, `rendering`, `done`, `failed`, `cancelled` (it was stopped) or
  `interrupted` (its engine ended while it rendered).
- `output`: the file that it writes (of photos, and of a job that renders each clip as a file
  of its own, the folder): as its name is made when the job is added or changed, then as it is
  made when the job starts, then the file that was written.
- `files`: every file that it writes, as `render.files` says them of its settings (the film, or
  the film of each clip, and the SRT and WebVTT beside it), by the project as it was when the job
  was added or changed, and again as it started; once it is done, with the film as it was
  written (a `.mov`, where it fell back to ProRes), and of a job of clips the films that were
  written. Left out of a job of photos, whose files are named as they are written.
- `progress`, `started`, `ended` (RFC 3339, UTC), and while it renders `render`, the job of its
  export.
- `revision`: the revision of the project that it rendered.
- `result`, once it is `done`: what the last `render.progress` of its export told (`path`,
  `frame`, `frames`, `fps`, `encoder`, `fallback`, `message`, `missing_luts`, `normalization`,
  `light`, `vivid`; of photos `files` and `failed`; of a job of clips `clips` and `written`, the
  films that it wrote), and the `bytes` of its file, or of all its films together. A job of
  clips that failed or was stopped keeps the films that it had finished: its `result` is then
  `{"written": ["<path>", …]}`. `error`, once it is `failed`, `cancelled` or `interrupted`: why.

**When the project is read.** A job that waits is no snapshot: **the snapshot of the project is
taken when the job starts**, and the job keeps the revision that it rendered. Edits made after a
job was added and before it starts are rendered; edits made while it renders are not.

**What is checked, and when.** As it is added or changed, a job is refused with its `index` among
the jobs given, before anything is kept, where its settings are not of the shape that its export
takes or hold a `revision` (`-32602`, `settings`); where its timeline or a photo is not there
(`missing`); where its path is not an absolute file in a folder that is there; where the name of
its file is no pattern (`name`, `variable`, see below); where its export cannot be, as
`render.files` refuses it of the same settings by the project as it is (a codec that its
container does not hold, a size that cannot be, a bus that is not there, no clip in the range of
a job of clips: each with the code and the reason that `render.start` gives it); where a file
that it would write is there and it does not say `replace` (`-32001`, `exists`, `path`); or
where another job that waits or renders writes one of its files (`-32001`, `duplicate`, with
that `path` and the other `job`), in the same request or in the table, compared as the system
resolves paths. The files of a job are those that `render.files` says, and no other rule: the
film or the film of each clip, and what is written beside it, so that a job of one film and a
job of clips are in each other's way where they would write the same file. No more than 64 jobs
are added at once, each named once where jobs are named (`-32602`, `jobs`), and the table holds
500 (`-32001`, `too_many`). The job is checked again, whole, when it starts, by the project as
it is then: one that cannot be then is `failed`, its `error` the message of the refusal, and
the next job goes on.

**A run.** `render.queue.start` makes a run of the jobs that wait (or of those it names, each of
which must wait: `-32001`, `not_queued`; with none waiting, `-32001` and `empty`): they are
rendered in the order of the table, one at a time, each as an export of the engine. Jobs added
while a run goes on wait for the next; `start` called again adds jobs to the run that goes on.
`render.queue.stop` ends the run. A job that waits may be changed, taken away and moved while
another renders; the one that renders is not changed (`not_queued`) or taken away (`-32001`,
`rendering`), and a job that has not ended is not tried again (`-32001`, `not_ended`).
`render.queue.reorder` takes every job of the table once, else `-32602` and `order`. A job that
is not there is `-32602` and `missing`.

**The queue and `render.start`.** The engine runs one export at a time, of the queue or not.
While a run goes on (`running`), `render.start` and `photo.export` are refused with `-32001` and
`{"reason":"busy","queue":true}`, as they are while any export runs. A run that is started while
an export asked for apart from it runs is accepted: its first job waits for that export to end
(it is told as `rendering` and then `queued` again once, as it finds the engine busy).

**What is told.** Each change of the table, and of whether a run goes on, is told to every client
as `render.queue.changed`, with the queue as `render.queue.list` answers it, before the request
that made it is answered. `serial` only grows: changes are told by several threads, so a client
keeps the one of the greatest serial, whatever order they come in. A client that follows a run
takes it to be over at the first `render.queue.changed` whose `serial` is no less than the one
that `render.queue.start` answered and whose `running` is false; how each job ended is in its
table (a job that cannot be started tells no progress). What the export of a job
tells is told as `render.queue.progress` and **not** as `render.progress`: the same params, with
`job` the job of the queue and `render` the job of the export (which `render.cancel` takes; a job
cancelled so ends as `cancelled`). The progress of a job that renders is in the table too, but
the table is not told for each step of it.

**The file.** The table is kept in `<project folder>/renders.json`, beside the project and no
part of it: `{"format": 1, "next": 4, "jobs": [job, ...]}`. No change of the queue is a step of
the history of the project, and none changes its revision. The file is written whole (beside
itself, then put in its place) each time a job is added, changed, moved, taken away, starts or
ends; a change that cannot be written is refused with `-32002` and `{"reason":"renders","path"}`.
The table survives the engine: a job that the file says was rendering when the engine starts is
`interrupted`, never `rendering`, and so is the job that renders when the engine is asked to end.
A file that is no table of this format is set aside as `renders.json.unreadable`, not written
over, and the queue starts empty; `set_aside` names it until the engine ends.

**The name of the file.** The name of the file of a job of a timeline (not its folder, nor its
extension, which is what follows the last dot) may hold variables, written in braces as those of
the names of exported photos are. They are filled when the job **starts**:

| variable | filled with |
|---|---|
| `{timeline}` | the name of the timeline |
| `{project}` | the name of the folder of the project |
| `{preset}` | the `preset` of the job; nothing where it has none |
| `{codec}` | the codec of the picture (`h264`); of the sound alone, that of the sound, else `audio` |
| `{resolution}` | the size of the picture of the file: `1920x1080` |
| `{width}`, `{height}` | each side of it |
| `{fps}` | the frames a second of the film (its `rate`, else the timeline's): `25`, `29.97`, `23.976` |
| `{date}` | the day the job starts, `2026-11-20`, by the clock of `utc_offset` |
| `{time}` | the time of that day, `153045` |
| `{counter}` | the first number from `001` whose file is not there when the job starts; of a job of one film alone |
| `{clip}`, `{reel}`, `{index}`, `{track}` | of a job that renders each clip as a file of its own (`"mode": "clips"`) alone: the name of each clip, of its reel, its number and its track, which the export fills for each film (see below) |

A variable is named in any case of its letters, and by the name that DaVinci Resolve has for it
too (`{Timeline Name}`, `{Project Name}`, `{Render Codec}`, `{Render Resolution}`,
`{Frame Rate}`, `{Current Date}`, `{Current Time}`, `{Clip Name}`, `{Reel Name}`). One that is
none is refused as the job is added with `-32602` and `{"reason":"variable","variable":"shot"}`,
and a brace that is not of a variable with `{"reason":"name"}`. The name made is made safe as
the names of exported photos are: what Windows refuses in a name (`<>:"/\|?*` and controls) is
`_`, blanks at its ends and dots at its end are taken away, a name of a device (`CON`, `COM1`)
is given a `_`, it is cut to 180 characters, and a name of nothing is `export`. Two jobs whose
names are the same as they are added are refused as `duplicate` unless the name has a
`{counter}`, which keeps them apart as they start.

**The names of the clips.** A job that renders each clip as a file of its own (`"mode":
"clips"`, see Each clip as a file of its own) names its films by the pattern of the export,
`clips.name`, which takes exactly `{stem}`, `{index}`, `{clip}`, `{reel}` and `{track}`. In a job
of the queue the variables above may be written in `clips.name` too
(`"{timeline}_{clip}_{index}"`): the queue fills its own as the job starts and hands the
pattern on to the export with only those five left in it. What a variable of the queue is
filled with is written into the pattern plainly: a brace or a stroke of a folder in it is `_`.
The pattern may be written in the name of the file instead, where the job gives no
`clips.name`: `"path": "C:/Out/{timeline}_{clip}_{index}.mov"` names the films
`Cut_<clip>_001.mov`, …, and the file that `path` names (which a job of clips never writes) is
then named by what is left without what is of each clip. `{clip}`, `{reel}`, `{index}` and
`{track}` are refused (`variable`) in the name of the file of a job of one film, and where they
are written both in the name of the file and in `clips.name`; `{stem}` is of `clips.name`
alone; and `{counter}` is refused in a job of clips, whose films are numbered by `{index}`. The
`output` of such a job is the folder of its films, its `files` the films, and it is in the way
of another job by those films.

**The name beforehand.** `render.queue.name` works out what a job of a timeline with `settings`
(and `preset`, `utc_offset`) would write if it were added now, by the same rules and the same
code as `render.queue.add`, for a page to show as the name is typed. It answers `name` (the
name of the file that `path` names, made), `path` (that file), `output` and `files` as the job
would have them, `variables` (the variables found, by their names, each once, in the order they
are written: `["timeline", "clip"]`), and of a job of clips `clips_name`, the pattern handed on
to the export. What would refuse the job for its settings or its name refuses the method alike
(`settings`, `missing`, `name`, `variable`, `utc_offset`, `out_of_range`, and what `render.files`
refuses). What is in its way does **not** refuse it, and is answered: `exists`, the files of it
that are there (whether or not the job says `replace`), and `duplicate`, the job that waits or
renders and writes one of its files, or `null`. `job` names the job that would be changed to
these settings, which is not in its own way. Nothing is kept, and no one is told.

## Render presets

Plan T10 of phase 5 (the presets of the Deliver page, p. 4034–4044). A render preset is the
settings of an export under a name: those that come with the studio, and the user's own.

| method | params | result |
|---|---|---|
| `render.presets.list` | none, or `{}` | `{"presets": [preset, ...], "unusable": [{"id", "file", "message"}, ...]}`: the studio's in their order, then the user's by their names; and the files of the library that are no presets |
| `render.presets.get` | `{"preset": "builtin:youtube_1080p"}` | the preset, as listed |
| `render.presets.save` | `{"name": "Mine", "extension": "mp4", "settings": {...}, "note"?: "...", "high_rate_bitrate"?: {"average", "max"?}, "keyframe_seconds"?: 0.5, "quick_export"?: false, "preset"?: "Mine"}` | the preset, as listed: a new preset of the user's, or with `preset` (the id of one of the user's) that one replaced, under its id |
| `render.presets.rename` | `{"preset": "Mine", "name": "Mine 2"}` | the preset, renamed; its id stays |
| `render.presets.remove` | `{"preset": "Mine"}` | `{"removed": "Mine"}`: removed for good (a client asks first) |
| `render.presets.export` | `{"presets": ["builtin:youtube_1080p", "Mine", ...], "path": "<file>", "overwrite"?: false}` | `{"path", "presets": n}`: the presets written into a file of presets |
| `render.presets.import` | `{"path": "<file>"}` | `{"imported": [preset, ...]}`: each preset of the file kept as a new preset of the user's |
| `render.presets.apply` | `{"preset": "builtin:youtube_1080p", "timeline": "t1"}` | `{"preset": "YouTube 1080p", "extension": "mp4", "settings": {...}, "warnings": [{"warning", "message", ...}, ...]}`: the settings of an export of that timeline by the preset |

**A preset.**

```json
{"id":"builtin:youtube_1080p","builtin":true,"group":"youtube","official":true,"name":"YouTube 1080p","note":"...","extension":"mp4","settings":{"codec":"h264","quality":"high","profile":"high","size":{"width":1920,"height":1080,"scaling":"fit"},"bitrate":{"average":8000000,"max":12000000},"audio":{"codec":"aac","bitrate":320000,"rate":48000}},"high_rate_bitrate":{"average":12000000,"max":18000000},"keyframe_seconds":0.5,"quick_export":true}
```

- `settings`: params of `render.start`, those that are of no one export: the picture (`codec`,
  `quality`, `profile`, `alpha`, `size`, `bitrate`, `keyframe_interval`, `b_frames`, `encoder`),
  another frame rate (`rate`, `rate_conversion`), what is burned in (`burn_in`: a line of data
  and a watermark of text), HDR (`hdr`), how subtitles are written (`subtitle_formats`), each
  clip as a file of its own (`mode`, and `clips` with its `name` and `handles`), the sound
  (`audio`, without its `bus`), or `"video": null` for the sound alone. A preset holds nothing
  of `timeline`, `path`, `range`, `replace`, `revision`, `subtitle_tracks` or `start_timecode`,
  no `clips.tracks` (the tracks of one timeline) and no `burn_in.watermark.image` (a file of
  one computer: the shell adds the picture of a watermark to an export, not a preset). It is of
  a picture, with a `codec` and a `quality`, or of the sound alone.
- `extension`: of the file that it writes, which says its container (`mp4`, `mov`, `wav`,
  `m4a`), in lower case.
- **What follows the timeline.** The frame rate, where `settings` has no `rate`. The size,
  where `settings` has no `size`. `high_rate_bitrate` is the `bitrate` of a film of more than 30
  frames a second (a preset that has one has a `bitrate`), and `keyframe_seconds` (0.1 to 60)
  the seconds from a key frame to the next, made frames of the film (a preset that has it has
  no `keyframe_interval`): by the `rate` of the preset where it has one, else by the timeline's.
- `name` (1 to 100 characters, known by it among the user's and the studio's), `note` (to 1000
  characters: what it is for, and where its numbers are from), `quick_export` (whether Quick
  Export offers it).
- `id`: of the studio's, `builtin:<key>`; of the user's, the name of its file. `builtin`; `group`:
  `bilibili`, `douyin`, `youtube`, `master` or `audio` of the studio's, `user` of the user's.
  `official`, of the studio's alone: whether its numbers are those that its platform publishes.

**The presets of the studio** are one table in the engine (`render_presets::builtin`); the
clients keep no copy of it, and are tested against the file that the engine's tests keep of it
(`crates/server/tests/data/render-presets.json`).

| id | what it writes |
|---|---|
| `builtin:bilibili_1080p`, `builtin:bilibili_4k` | MP4; H.264 High at 1920×1080 and HEVC at 3840×2160, fitted; 8 and 40 Mb/s (12 and 60 above 30 frames a second); AAC 320 kb/s at 48 kHz. Bilibili publishes no upload specification and encodes every upload again: `official` is false, and the rates are those that YouTube asks for |
| `builtin:douyin_vertical` | MP4, H.264 High at 1080×1920, **filled** (a landscape timeline is cut to its middle), 8 Mb/s (12 above 30 frames a second), AAC 256 kb/s. TikTok publishes its container, codec, frame rates and sizes but no rate of bits, and Douyin nothing: `official` is false |
| `builtin:youtube_720p`, `builtin:youtube_1080p`, `builtin:youtube_1440p`, `builtin:youtube_4k` | YouTube's recommended upload settings: MP4, H.264 High, fitted, a key frame every half second, 5, 8, 16 and 40 Mb/s (7.5, 12, 24 and 60 above 30 frames a second), AAC at 48 kHz (320 kb/s, the most that the engine writes). B-frames are left to the encoder |
| `builtin:youtube_720p_av1`, `builtin:youtube_1080p_av1`, `builtin:youtube_1440p_av1`, `builtin:youtube_4k_av1` | the same as AV1 (`"codec": "av1"`, in an MP4, a key frame every half second), for which YouTube publishes no rates of its own (`official` is false) |
| `builtin:prores_master` | QuickTime, ProRes 422 HQ, PCM of 24 bits, at the size of the timeline |
| `builtin:h264_master`, `builtin:h265_master` | QuickTime, H.264 High or H.265 at the highest constant quality, AAC 320 kb/s, at the size of the timeline |
| `builtin:audio_only` | the sound alone, a WAV of 24 bits |

**The library.** The user's presets are this user's, shared by every project, as the presets of
the Photo page are: `%COLUMBINA_HOME%\render-presets`, else `%USERPROFILE%\.columbina\render-presets`
(`~/.columbina/render-presets`), or the folder that `COLUMBINA_RENDER_PRESETS` names. Each is a
file of its own, `<id>.json`: the preset as above without `id`, `builtin`, `group` and
`official`, with `"format": "columbina.render_preset"` and `"version": 1`. Its id is the name of
its file: the name that it was first saved under, made safe as the name of a file, and numbered
(` (2)`) where a file of that name is there; it stays when the preset is renamed. A file is
written whole (beside itself, then put in its place). Each file is checked as it is read, as a
preset is checked when it is saved; one that is no preset (not JSON, of another format or
version, or of settings that cannot be) is listed in `unusable` with why, and the others are
listed all the same; asked for by its id, it is refused with `-32002` and
`{"reason":"render_presets","path","message"}`. No project names a preset: a job of the queue
keeps the settings that a preset gave it, and its name to read, so a preset renamed or removed
changes no job. A change of the library tells every client `render.presets.changed` `{}` before
it is answered; `export` and `apply` change nothing.

**Refusals.** A preset that is not there is `-32602` and `missing`. One of the studio's is not
saved over, renamed or removed (`-32001`, `builtin`: save a copy of it). A name that a preset
has already is `-32001` and `name_taken`; the library holds 1000 (`too_many`). A preset that is
not one is `-32602`: a name or a note that is too long (`out_of_range`, with `what`), an
extension that is not of 1 to 8 letters and figures (`extension`), settings that hold what is of
one export or the bus of a timeline, that are neither of a picture nor of the sound alone, or
that `render.start` does not read (`settings`), a size whose sides are not even or not from 2 to
16384 (`size`), a `high_rate_bitrate` without a `bitrate` or whose most is less than its mean
(`video_bitrate`), `keyframe_seconds` out of its range or beside a `keyframe_interval`
(`keyframe_interval`).

**Files of presets.** `render.presets.export` writes presets (of the studio or of the user's, 1
to 200, each once, else `-32602` and `presets`) into a file of JSON that `render.presets.import`
reads back, here or on another computer: `{"format": "columbina.render_presets", "version": 1,
"presets": [preset, ...]}`, each as a file of the library holds it. The path is absolute, in a
folder that is there (`relative`, `not_a_folder`); a file there is replaced only with
`overwrite` (`-32001`, `exists`), and one that cannot be written is `-32001` and `write`. A file
is read whole, 4 MiB at most; every preset of it is checked before any is kept, so that a file
that is not one changes nothing (`-32002`, `render_presets`); the presets imported are given
new ids, and a name that a preset has already is given ` (2)`, ` (3)`, …

**Applying a preset.** `render.presets.apply` gives the settings that the preset makes of a
timeline (`-32602` and `missing` where it is not there): the preset's, with `timeline`, with
`bitrate` its `high_rate_bitrate` where the film has more than 30 frames a second (by the `rate`
of the preset, else the timeline's), and with `keyframe_interval` the frames that
`keyframe_seconds` last at that rate (rounded, 1 to 6000). They are the
params of `render.start`, and the `settings` of a job of the render queue, lacking only what is
of the one export: its `path` (a file of `extension`), and its `range`, `subtitle_tracks` and
`replace` where it has them. `warnings` are for the page to show; none refuses anything:

- `{"warning": "crop", "message", "timeline": {"width", "height"}, "size": {"width", "height"}}`:
  the preset fills a picture of another shape than the timeline's (a vertical preset on a
  landscape timeline), so that the middle of the timeline is kept and the rest cut away;
- `{"warning": "enlarged", ...}`: the picture of the timeline is made larger than it is.

It is refused where the preset asks for what cannot be, as far as that is known without asking
the hardware: with `-32602` and `hdr_codec` where the output of the project is of HDR and the
preset writes H.264, and with `-32001` and `{"reason":"unsupported","preset"}` where its
settings are not read as `render.start` reads them, as those of a codec that this engine does
not write. Whether an encoder of the card opens is found when the export starts.

## Static processor curves

`audio.eq_response` and `audio.dynamics_curve` are read-only views of the current **model
static settings**. They reuse the graph's model-to-DSP conversion and the actual EQ response
and Dynamics steady-state functions. They do not evaluate automation at the playhead, report
attack/release transients, or expose real-time input/output/reduction meters. Dynamics uses its
own input level even when an external sidechain is selected, and includes Dry Mix and Make Up.
EQ bypass returns zero gain; Dynamics bypass returns its input. Clip EQ uses four bands; track
and bus EQ use six.

The target must name an audio track, a bus, or (for EQ only) a clip on an audio track in the
requested timeline. Each request contains 1–512 finite points: EQ frequencies from 20 Hz to
`min(20000, 0.45 * sample_rate)`, or Dynamics input levels from −60 to 0 dBFS. The 512-point
limit bounds allocation and repeated control reads while covering a processor window's width.
Unknown fields, invalid owners, empty/oversized arrays and out-of-range/non-finite values are
refused with `-32602`; neither errors nor successful reads change revision or history. Point
order is preserved. Values are evaluated at DSP float precision.

Replies carry the revision of the locked snapshot; clients discard replies older than their
current revision and replies for an obsolete session/owner. Accepted gesture previews are
model changes and therefore appear in subsequent responses. A client must not label these
curves as instantaneous automation or display a synthetic moving meter ball from them.

## Meters, loudness and the analysis of sound

Plan T9b of phase 3 (p. 3688, p. 3804–3805, p. 3840–3841, p. 3887–3888, p. 3979–3987). None of
these changes the project but `audio.normalize` and `audio.level_match` with `apply`. Levels are
in dBFS, loudness in LUFS and LU, true peaks in dBTP, to a hundredth; silence (−∞), and a measure
that there is none of, is `null`.

### The meters of the timeline as it plays

While the timeline monitor plays, the engine reads the levels of every track and bus before and
after its fader, the sum of the channels of the bus that is monitored (the Control Room meter,
p. 3983) and the loudness of that bus (BS.1770-4: Momentary, Short Term, their maxima, Integrated,
Loudness Range, the true peak by 8 times oversampling; the LFE not counted), in cells of 10 ms,
30 times a second, so that nothing is missed however seldom a client asks. What the meters show
(the bars, the peak indicators, the loudness) goes on across the graphs of the sound that a change
of the project, a seek or a change of speed swaps in, and falls as on silence once nothing has
played for 0.1 s. What is metered is what goes to the device, before it is clipped; the loudness
hears only what plays. The meter type (IEC 60268-18, Digital VU, or Custom with its detector,
scale, decay and peak indicator), the standard and target of the loudness and Lock Metering to
Transport are the timeline's (`audio.meter`, `audio.custom_meter`, `audio.loudness`), read at
each request.

`audio.meters {timeline, reset?}` answers what they show now; a client polls it (the desktop at
the rate it draws, 30 a second at the most). `reset: true` first lets the meters of the tracks and
buses go of their peaks (a click on the meters: the only end of Infinite hold).

- `timeline`; `playing`: whether a graph of it gave sound in the last 0.1 s; `rate`: 30, how often
  the engine reads the meters; `scale`: `iec` (−60 to −20 dB in the lower half of a meter, −20 to
  0 dB in the upper) or `linear` (Quasi Linear).
- `strips`: one for each track that is on and each bus, tracks first in the order of the
  timeline: `{"owner": {"track": "A1"} | {"bus": "B1"}, "pre": [channel, ...], "post": [...]}`, a
  channel being `{"bar", "peak", "bar_position", "peak_position"}`: the bar of the meter type (the
  sample peak falling 20 dB in 1.7 s, the VU, or the RMS of 300 ms) and the peak indicator (`null`
  where it is Off), in dB, and where they stand on the scale, from 0 to 1. `pre` is after the
  strip's processing and before its mute and solo, `post` after its mute, solo, fader and VCAs
  (Pre fader metering on tracks picks which one a track shows, p. 162). A timeline that does not
  play, or another than the one that played last, has none.
- `control_room`: a channel as above, of the sum of the channels of the bus that is monitored;
  `null` where none is.
- `loudness`: as `audio.loudness` answers.
- `lost`: cells written over before they were read since the engine started (0 unless the engine
  was held up for a third of a second).

`audio.monitor {mute?, level?, dim?}` (phase 3, T20b) is the monitor of Fairlight's transport
(p. 3668): what every output of the engine plays at, never a render, the project or its undo.
`level` is in dB from −∞ (`null`) to 0 (C-M2; 0 at first), `dim` takes 20 dB more off it while it
is on (C-M1), and `mute` silences it; the gain moves to a new value over 10 ms. What is left out
stays; with `{}` it only reads. A level over 0 is `-32602 {reason:"level"}`. It answers the
monitor after the change, `{"mute": false, "level": 0, "dim": false}` at first.

`audio.loudness {timeline, action?}`: `start` (or resume), `pause` (what plays is not heard, what
was measured is kept), `reset` (nothing measured), `reset_peak` (phase 3, T20b: the true and sample
peaks start again, all else measured kept, as a click on the TP readout does, p. 3983); without
`action`, only what it reads. Only
playing switches the meters to a timeline: for another timeline than the one that played last,
a read is of nothing measured, and an action is `-32001` with `{"reason": "not_metered",
"timeline"}`. With Lock
Metering to Transport on (the default), each start of playing where the playhead was put (a play,
a seek) resets it as it is first heard. It answers `{"running", "standard", "target",
"momentary", "short_term", "momentary_max", "short_term_max", "integrated", "range",
"true_peak", "sample_peak", "seconds", "verdict"}`: `standard` its id (the table of loudness
standards, see The sound of an export), `target` its target or the timeline's Target Loudness,
`integrated` as the standard measures it (BS.1770-1 ungated, the others gated), `verdict` `low`,
`within` or `high` against the target and the standard's tolerance (±1 LU where it gives none),
by the integrated loudness to a tenth, `null` before there is one.

### Analyses

`audio.standards` reads the 15 rows of `columbina_audio::standards::STANDARDS`, in menu order,
without changing the project or starting a job. Each row has `id`, `name`, `target` (LUFS or
`null` for the timeline's Target Loudness), `tolerance` (LU or `null`), `true_peak` (dBTP or
`null`), `measure` (`gated` or `ungated`), `dialogue`, `resolve`, `official`, `verified`, and
`source`. A `null` target is not an official numeric target. Unofficial or unverified rows
keep that provenance; clients must not replace it with an official claim.

`audio.analyze`, `audio.normalize` and `audio.level_match` check their params against the project
as it is, answer `{"job": "audio-<n>"}` at once, and measure on a thread of their own, as fast as
the clips can be read (never through the device). Every connection is told `audio.analysis`:
`{job, state: "running", done, total}` (seconds of sound measured, of all the job measures) at
most 4 times a second, and once how it ended. `audio.cancel {job}` stops one (it ends
`cancelled`); a job that is not running is `-32602` with `{"reason": "missing", "job"}`. At most
4 run at once; a fifth is `-32001` with `{"reason": "busy"}`. A clip that cannot be read ends the
job `failed`, the reason in `message`.

What is measured is what an export would carry (a Listen never):

- a track or a bus: after its fader, mute, solo and VCAs, over `range` (frames of the timeline,
  `to` not included) or the whole timeline;
- a clip: its sound after its Volume (keys and all) and before its pan, as its track takes it (its
  channels configured, at its speed, through its equalizer and its effects, which come before its
  Volume), without its fades and crossfades, and without the track's Trim, polarity, Ducker,
  inserts, Dynamics, equalizer and lanes, over the part of it on the timeline, intersected with
  `range` for `audio.analyze`. An empty intersection measures zero seconds with null levels.
  Normalize and Level Matcher still measure whole clips. The gain they find is what the Volume is moved
  by, and a clip normalized again is moved by nothing (a gain under 0.001 dB is not applied).

`audio.analyze {timeline, targets, range?, standard?, revision?, candidate?}`: `targets` from 1 to 256, each
`{"clip"}`, `{"track"}` (a track of sound that is on), `{"bus"}` or `{"sum": [track, ...]}`,
each once (the tracks and buses are measured in one run of the mix, each clip and sum in a run
of its own); `standard` an id of the table,
the timeline's by default. Done: `{job, state: "done", method: "audio.analyze", standard, level,
results: [{target, integrated, range, momentary_max, short_term_max, true_peak, sample_peak,
seconds, verdict}, ...]}` in the order of `targets`, `level` the target of the standard. Of the
bus that is exported, the integrated loudness and the true peak are what `ebur128` of ffmpeg reads
of the exported file (within 0.1 LU and 0.2 dB).
When `revision` is supplied, it is checked under the snapshot lock before a job is started;
a mismatch returns `-32001`, `data.reason: "stale_revision"`, with `expected` and `actual`,
without a job or history change. Omitting it retains the existing unbound behavior.

A `sum` names 1 to 255 distinct enabled audio tracks. It measures their actual aligned PCM
sum in stereo, after their strips, mute/solo, faders and panners, before any original downstream
bus processing; it does not add their loudness numbers or energies. Each track contributes
once irrespective of how many original outputs or sends it has. A private graph snapshot
adds a neutral stereo, solo-safe sink and one output per named track. Original outputs,
sidechains and the audibility of original strips are unchanged. This private sink also works
when the project already uses all 64 buses or a track's 10 outputs; it is not a public model
edit and is never saved, returned as an operation, or added to history. The result echoes the
ordered `sum` target. Invalid length gives `out_of_range`, duplicate tracks `twice`, and
missing, disabled or non-audio tracks `missing`. The same revision and candidate rules apply.

`video_duck` measures dialogue and each background through single-member sums at the same
stereo post-pan point, and uses the actual combined sum for the overall verdict with multiple
background tracks. Its per-track checks also use that stereo post-pan point; the result states
`measurement_point: "stereo_post_pan"`. The original `track` target retains its pre-pan
after-fader contract. A dialogue rendered silent by Pan yields null, never a passing margin.
It measures up to two 3 dB corrections before
one final transaction. Its `keyframes` mode requires transcript words and adds a piecewise
linear dB envelope to clip Volume in media-source time (including trim, speed and reverse):
15 ms advance, full attenuation during speech, 600 ms recovery, holding across overlapping
recovery/advance windows. Existing key times remain; unaffected curves remain unchanged.
An outward easing flag at the original first/last key, previously unused by endpoint hold,
becomes linear only when new keys extend that held region; this preserves the original curve.
An affected eased segment, or a breakpoint not exactly representable by model Time, is
refused with a suggestion to use `ducker`. The -96 dB floor is represented with exact linear
crossing keys when possible. No keyframe edit replaces Track FX or its automation.

`candidate`, when present, is a nonempty list of operations/edits using the same transaction
format and local names as `transaction.apply`. It requires `revision` (`revision_required`
otherwise), applies the changes only to a cloned project through the normal model validation,
and measures that clone. Targets must exist before and after the candidate; the requested
range is evaluated against the candidate timeline. Invalid or locked changes refuse before
a job starts. No live revision, undo/redo stack, gesture, id counter, playback or saved project
is changed. Successful results add `candidate: true`. These trial results must not replace
the cached measurements of the actual project. To accept a candidate, send its original list
once through `transaction.apply` with the same revision; an intervening edit is refused.

`audio.normalize {timeline, clips, level?, target?, mode?, apply?, revision?}` (Normalize Audio
Levels, p. 3840–3841): `clips` from 1 to 256 clips of sound, each once; `level` `sample_peak` (the
default), `true_peak`, or the id of a standard (its integrated loudness, as the standard measures
it); `target` from −60 to 0, dBFS for a peak (−9 by default) and LUFS for a loudness (the
standard's target by default); `mode` `relative` (the default: the clips as one programme, heard
one after another in the order of the timeline, the highest peak among them for a peak, one gain
for all) or `independent` (each clip by its own level). Done: `{job, state: "done", method:
"audio.normalize", level, target, mode, measured, clips: [{clip, gain_db, clamped, measured},
...], applied}`: `measured` the level of the clips together (`relative`; `null` for
`independent`) and of each clip; `gain_db` what is added to the clip's Volume (the target less the level measured after it),
`null` for a clip that has no level (silence, or shorter than 400 ms for a loudness), which is left as it is;
`clamped` where the Volume, or a key of it, moved by the gain would go out of −96…24 dB, so that
the clip does not come to the target.

`audio.level_profile {timeline, clip, revision}` captures one whole visible clip through the same
post-Volume/pre-pan measurement as Level Matcher. It is a cancellable analysis job, without
history or project changes. Revision is required and checked under the snapshot lock before
starting. Later project changes do not change that snapshot. Done:
`{job, state:"done", method:"audio.level_profile", source:{timeline,clip,revision},
profile:{version:1,level_db,basis}, seconds}`. `level_db` retains the unrounded finite value of
gated integrated loudness, falling back to the ungated cell mean for short/below-gate material;
`basis` is `integrated` or `mean`. Silence yields both fields null. This mean is not the
400 ms block-based `integrated_ungated`. The profile has no dependency on a surviving source
clip, file, timeline or revision. The desktop retains successful profiles in its page session
across timeline changes, but clears them for a new engine session; cancelled/failed/silent
recapture does not replace a prior usable profile. It is not a project or preset setting.

`audio.level_match {timeline, profile, clips, apply?, revision}` accepts that profile instead of
`reference` (exactly one); providing both or neither returns `-32602` with
`reason: "reference_required"` before starting a job. This branch measures only the targets;
it never reads the source of
the capture. Version must be 1, basis `integrated`/`mean`, and level_db finite and non-null
(`no_level` otherwise); unknown fields and versions are rejected. It has no Normalize target
range restriction. Revision is required even for dry-run (without it, `-32602` with
`reason: "revision_required"` before a job starts), checked before the job, and again
at commit for apply=true. Done includes `profile` instead of `reference`, with the same clips,
applied and refused fields as the legacy branch. Its gains use the unrounded profile minus
each target's C-C7 level, preserving nulls for silence, clamping and one-transaction Undo.
Python's `latest_sound` does not cache profile captures as project measurements.

`audio.level_match {timeline, reference, clips, apply?, revision?}` (Level Matcher,
p. 3804–3805): the gain that brings each clip to the loudness of `reference`, the difference of
their integrated loudness, each its ungated mean where it has none (shorter than 400 ms, or under
the gates). Done: `{job, state: "done", method: "audio.level_match", reference: {clip, measured},
clips: [{clip, gain_db, clamped, measured}, ...], applied}`.

With `apply: true`, once they are found, the gains are applied in one transaction made by the
client that asked, one step to undo: a `nudge_clip_gain` of each clip by its gain (`linked:
false`; the whole curve of a clip with keys moved, clamped to −96…24 dB), none where no clip has
a gain. `applied` is what `transaction.apply` answers, `null` where nothing was applied.
`revision`, where it is given with `apply: true`, is checked before the snapshot is taken and
again when applying the result. An initial mismatch refuses the request without a job; a change
during measurement is reported in `refused` when the job finishes. It binds the commit as it
binds `transaction.apply`: where the project changed
since, nothing is applied and `refused` holds the refusal (`stale_revision`); without it, the
gains are applied to the project as it is when they are found. A transaction refused otherwise (a
clip removed meanwhile) is told in `refused` too.

The classic agent tool `video_loudness` exposes `measure` for clip/track/bus/main, including
timeline-frame ranges, and `apply` for whole-target clip_gain, track_fader and main. Clip gain
uses Normalize; track/main proposals use disposable candidate analysis before one live apply.
Main resolves a bus with no outputs; multiple main outputs require an explicit bus id. Main
optimization keeps an already accepted result unchanged and reuses the last active insert
when it is a non-automated Limiter, preserving its ID and other settings. It reports the actual
measured result, clamping and whether the target was met; it never guarantees every input can
meet the requested loudness and peak together. Fader apply does not accept a partial range.
`measured_revision` identifies the checked snapshot; `session` identifies the connection.
`video_duck`, candidate analysis and the audio summary of `video_info` are available as described
above. They do not imply the phase's full validation gates or hardware checks have passed.

Analysis results also include `k_weighted_mean`, the ungated mean of K-weighted 10 ms cells in
LUFS, and `silence`, true only after a positive measured duration with exactly zero PCM peak.
Mean is null before one full cell and for silence. It is distinct from gated Integrated and
from the 400 ms-block mean of BS.1770-1. Duck compares Integrated when both sides have it;
otherwise it uses this same cell mean on both sides, explicitly naming the metric. Measured
silence can establish unchanged quiet or a silent background, but never a speaking voice.
Intervals without enough data remain unverified; peak differences are not used as LU.

Params that cannot be are `-32602` with `data.reason`: `missing` (`timeline`; or `what`: `clip`,
`track` or `bus`, and `id`), `disabled` (`track`), `standard` (`standard`), `twice` (`clip`, or `target`),
`out_of_range` (`what`: `targets`, `clips`, `range` or `target`).

### Session automation playback and parameter metadata

| method | params | result |
|---|---|---|
| `automation.playback` | `timeline`, `on: bool` | `{on}` |
| `automation.parameters` | `timeline`, `of: {track} or {bus} or {vca}` | `{revision, of, parameters: [{path, kind, scale, value, min, max, display_min, display_max}]}` |

`automation.playback` changes only the loaded timeline monitor. Disabling ends recording and bypasses track, bus and VCA automation in preview graphs, including scrubbing. Static settings remain. Project, history, export and analysis are unchanged. Loading another timeline restores playback. Desktop leaves Fairlight with recording off and playback on; F4 only selects lane views and never changes this playback switch. Replies acknowledge the requested state; a running graph swaps with the existing asynchronous graph build/crossfade mechanism.

`automation.parameters` is read-only and returns the model's paths, kinds, scales, static values and validated ranges at `revision`; it never changes history. Clients discard stale owner/revision replies. IDs and paths are opaque.

The catalogue keeps legal model `min/max` separate from display bounds. Unbounded negative dB values display at the shared audio silence stop (`SILENCE_DB`), while their stored values are preserved.

Timeline `transport.state` includes `automation_playback` (default true), reporting the acknowledged session preview playback setting. A request to enable recording while playback is disabled is refused.

### File audition

`audio.audition` plays only the File inspector's source channels and channel levels.
A media target uses its media-pool configuration, or the original native stream channels.
A clip target uses that instance's channel maps, or its track's automatic channel layout
(including Film order). `channel:null` mixes all active, unmuted channels; an integer solos
one flattened displayed lane, numbered from zero before inactive lanes are removed. Solo
retains that lane's Active, Mute, level, source selection, remix and output routing.
Clip gain, pan, pitch, EQ, fades, automation, track/bus processing and other clips are absent.
The temporary mix does not change the project, undo history or either monitor's loaded item.

`at` is source-relative time (`scale` must be positive). Playback runs forward at the original
speed. It clamps to the whole media extent, or the displayed clip's source extent from its In
to In plus timeline duration times clip speed, bounded by available media. Seeking to the end
returns stopped state. `skim:true` plays at most 80 ms from the clamped time; while either
monitor plays, a skim is ignored and returns the current state. Unknown targets,
media without audio, empty channel layouts, invalid channels and malformed times are refused
with `-32602`. Device/decode failures end playback and appear in the state's `error`.
Invalid play requests leave current playback unchanged. A project revision change while
waiting for the monitors to pause refuses the prepared play with `reason:"stale_revision"`.
`position` is source-relative time at a 48000-tick scale.

A play allocates a monotonically increasing audition ID. Stop affects only that ID belonging
to the requesting connection; a stale or foreign stop is a no-op. State is a read-only snapshot
and sends no notifications: clients poll while their own audition is active. A project change
plans a continuous audition again from its heard position with the same ID, so channel edits
are heard at once; a skim, or a target that no longer plans, stops. EOF, stop, failure, the
owning connection's departure, monitor load or engine shutdown cancels playback. Audition waits for both monitors to acknowledge pause; normal playback, seeks and
steps await audition output stopping before their command is sent. A headless engine refuses
play with `-32601`; state and stop remain harmless.

Decoding/mixing and device operations run off the RPC/UI threads, with a bounded command
mailbox and bounded PCM feeder/cache. With `--sound capture=<path>`, audition captures use
`<path>.audition`, then `<path>.audition.2`, `.3`, etc. independently of monitor capture files.

## Plugins

Camera raw of some makers is read by **plugins**: programs apart from the engine, each holding
the library of a maker, which the engine itself never holds or loads (plan of phase 6, R1). A
plugin runs as a process of its own that the engine starts and speaks with over its pipes (see
The protocol of plugins); when one crashes or hangs, the engine says so of the clips that it
reads, and goes on. This phase knows one format that a plugin reads: Blackmagic RAW (`.braw`),
by the plugin `blackmagic-raw`.

**Where they are.** A plugin is a folder of this user's, shared by every project:
`%COLUMBINA_HOME%\plugins\<id>`, else `%USERPROFILE%\.columbina\plugins\<id>`, or a folder of
the folder that `COLUMBINA_PLUGINS` names (an absolute path; for the tests). It comes in a
package of its own, never with the studio. The folder holds the program of the plugin, what
that program needs, and its manifest, `plugin.json`:

```json
{"manifest": 1, "id": "blackmagic-raw", "name": "Blackmagic RAW", "version": "1.0.0",
 "executable": "columbina-braw.exe", "args": [], "protocol": 1, "vendor": "Blackmagic Design",
 "formats": [{"id": "braw", "name": "Blackmagic RAW", "extensions": ["braw"]}]}
```

The manifest is all that the engine reads of a plugin before it is first needed: nothing is
started to list it. It is held to strictly, since it names a program that the engine runs.
`manifest` is 1. `id` is 1 to 64 of `a`–`z`, `0`–`9`, `_` and `-`, a letter first, and is the
name of its folder. `name` (1 to 100 characters), `version` (1 to 40, no space) and `vendor`
(optional) are shown. `executable` is the name of a file of that folder, and nothing else: no
folder, no drive, no `..`, no link that leads out of it; nothing is ever looked for on `PATH`.
`args` (optional, at most 32) are what the program is started with. `protocol` is the major
version of the protocol of plugins that it speaks, which must be one that the engine speaks (1).
`formats` are 1 to 16, each with an `id`, a `name` and 1 to 8 `extensions` of 1 to 16 of `a`–`z`
and `0`–`9`, without their dots; none may be one that the engine reads itself (`mp4`, `mov`,
`mxf`, `wav`, `png`, `dng` and the like), nor one that a plugin before it, by their ids, claims.
A member that the engine does not know is not looked at, so that a plugin made for a later
engine is read by this one. The file is at most 64 KiB.

A plugin whose manifest is not so is listed as one that cannot be used, with why, and is never
started.

**`plugins.list`** (no params, or `{"start"?: false, "rescan"?: false}`; any client, in a
headless engine too) answers the plugins that are installed, in the order of their ids:

```json
{"folder": "C:\\Users\\me\\.columbina\\plugins", "protocol": 1,
 "plugins": [{"id": "blackmagic-raw", "name": "Blackmagic RAW", "version": "1.0.0",
              "vendor": "Blackmagic Design", "directory": "C:\\Users\\me\\.columbina\\plugins\\blackmagic-raw",
              "formats": [{"id": "braw", "name": "Blackmagic RAW", "extensions": ["braw"]}],
              "state": "running", "pids": [4312], "said": {...}}],
 "known": [{"extension": "braw", "format": "Blackmagic RAW", "plugin": "blackmagic-raw",
            "name": "Blackmagic RAW", "installed": true}]}
```

- `folder` is where plugins are looked for (`null` where this user has no home), and `protocol`
  the major version of the protocol of plugins that the engine speaks.
- `state` is `installed` (it can be used, and was not needed yet: no process of it runs),
  `starting` (a process of it is being started), `running`, `failed` (its process could not be
  started, ended, did not answer in time, or answered what it was not asked: it is started
  again when it is next needed, after a wait that doubles with each failure in a row, from half
  a second to 30 s), `unusable` (its manifest is not right, or it greeted as another plugin than
  its manifest says or in another version of the protocol: it is not started again until the
  folder is read again), or `stopped` (the engine is ending). `problem` says why, in English, of
  `failed` and `unusable`. A folder whose manifest cannot be read is listed with the name of the
  folder as its `id` and its `name`, an empty `version` and no `formats`.
- `pids` are the processes of it that run: one, or a few of a plugin that says that it answers
  one request at a time.
- `said` is what it answered when it was last greeted by this engine (the reply to `hello`, see
  The protocol of plugins): what it is, the tiers and the pixels that it develops in, whether it
  develops on the graphics card, and `settings`, the settings of the developing of its clips,
  which a client makes its controls of. It is there only once the plugin was started.
- `known` are the formats that the engine knows a plugin to read, each with the `plugin` (its
  id) and the `name` of that plugin, and whether a plugin that can be used claims it.
- `builtin` are the sources of camera raw that the engine has itself, which no folder holds:
  `{"id": "prores-raw", "name": "ProRes RAW (FFmpeg decoder)", "format": "ProRes RAW",
  "problem": null, "settings": [...]}` (see Camera raw), `problem` saying why it cannot be read
  now (`it is switched off in the settings of camera raw`, or that libav is before FFmpeg 9)
  and `null` where it can, and `settings` the settings of its developing, as `said.settings`
  of a plugin, which a client makes the defaults of a project of. After it come
  `{"id": "cinema-dng", "name": "CinemaDNG (LibRaw)", "format": "CinemaDNG", "problem": null}`
  and `{"id": "camera-raw", "name": "Camera raw (LibRaw)", "format": "Camera raw", "problem":
  null}`, whose settings are those of ProRes RAW.
- With `start`, each plugin that can be used and does not run is started before the answer,
  which then waits for each to greet (20 s at most each), so that `said` is there. Without it
  nothing is started: a plugin is started when a file of it is first read.
- With `rescan`, the folder is read again first: a plugin whose manifest is as it was goes on
  as it is, with its process; one whose manifest changed or is gone is stopped, and what is
  there now is taken in its place. So a plugin that is installed while the engine runs is found.
- Plugins develop on the graphics card where they can, unless the engine was started with
  `COLUMBINA_PLUGIN_GPU=0`.

**Files of plugins.** Before any file is given to libav, by `media.import` and by whatever else
reads a file, the engine asks which plugin that can be used claims its extension. A file that
one claims is read by it: `media.import` and `media.inspect` answer its facts as the plugin
says them (its picture at its whole size, its `codec` the name that the plugin gives the
format, `braw`; its `bits` those of the sensor; its sound as one stream; its `timecode` and
`reel`; no `color`), and the plugin is started for it. A file of a format in `known` that no
plugin that can be used claims is refused with `-32002` and the `reason` `needs_plugin`, its
`message` naming the plugin (`it is Blackmagic RAW, which the plugin Blackmagic RAW
(blackmagic-raw) reads, and that plugin is not installed`, or `… cannot be used: <why>`);
nothing is added. A plugin that fails as a file is read gives the `reason` `plugin`. Neither
kind of file ever reaches libav. How the frames of such media are drawn, how its developing is
set, what is told of media whose plugin is gone, and how its sound is read are under Camera
raw; its thumbnails and its proxies are of a later task of the plan (R9).

**The log.** `{"event": "plugins", "folder", "plugins": [{"id", "version", "state",
"problem"}]}` as the engine starts; `plugin_started` (`plugin`, `pid`, `version`, `gpu`),
`plugin_failed` (`plugin`, `message`, `failures`, `again_in_ms`), `plugin_unusable`,
`plugin_stopped`; and what a plugin writes on stderr, a line at a time, as `plugin_said`
(`plugin`, `pid`, `line`), up to 256 KiB of each process (then `plugin_said_no_more`, once).

## Camera raw

Media that a plugin reads (see Plugins) is camera raw: its frames are developed as they are
read, at a size (a tier: `full`, `half`, `quarter` or `eighth` of its width and of its height)
and with settings. The settings are values by the ids that the plugin gives them (`said.specs`
of `raw.get`, each as `settings` of the `hello` of the protocol of plugins describes it): the
engine knows no setting by its name. A value is `true` or `false`, a finite number, or a text of
1 to 256 characters (a choice of a list).

**Where settings are kept.** At three places of the project, each an object of values by ids,
written only where something is set (a project that sets nothing is written as it was):

- `raw` of a clip of a timeline: what the clip sets, as `DaVinci Resolve` keeps the settings of
  camera raw with the clip. It is copied with the clip.
- `raw` of media: what the media sets, for every clip of it.
- `raw` of the project: `{"<source id>": {...}, ...}`, what the project sets for every file
  that the source of that id reads (`blackmagic-raw`).

The settings in force of a clip are, setting by setting, the first of these that says one; a
setting that none says is developed as the file, and its sidecar, say. Only settings that the
source describes for the clip, with a value that it takes (of its kind, within its range, among
its options), are sent to it; any other is kept in the project and not sent.

| op | fields | inverse |
|---|---|---|
| `set_clip_raw` | `timeline`, `clip`, `raw` (an object of values by ids, or `null` for none of its own) | `set_clip_raw` with the settings as they were |
| `set_media_raw` | `id`, `raw` (an object, or `null`) | `set_media_raw` with the settings as they were |
| `set_raw_default` | `source` (the id of a source), `raw` (an object, or `null`) | `set_raw_default` with the settings as they were |

- Each sets the settings of its place whole; `raw` is always given, `null` to take them away.
  An object of nothing is none: the project then keeps no `raw` there, and a client that
  applies the operation to its copy does the same.
- **A photo** keeps its settings in each of its versions (`raw` of a look, `set_photo_raw` of
  the current one; see Photos), as the Raw tab of the Photo page sets them, and nothing else
  applies to it: neither what its media nor what the project sets, which are of the clips of
  timelines. The settings of a raw photograph (`raw.get` of its media, whose source is
  `camera-raw`, tells them as `said.specs`, and the file's own values as `said.camera`) are
  those of CinemaDNG and ProRes RAW: `white_balance` (`as_shot` or `custom`), `temperature`
  and `tint` (of `custom`), `exposure` in stops, `highlight_recovery`, and `debayer` (`auto`,
  the demosaic of Menon, `directional` or `menon`). A picture of a photo drawn while a setting
  is dragged (a draft) is the last picture of the file that was developed, its colours made
  those of the new settings by a matrix in linear light: exact of the exposure, near of the
  white balance, and blind to `highlight_recovery` and `debayer`, which the sharp picture that
  follows shows. The sharp picture is developed as large as it is drawn: a quarter of each side
  (a superpixel of each two by two periods of the pattern) or half of each (a superpixel of
  each period) where it is drawn at that size or smaller, and whole, with its demosaic, where it
  is drawn larger, by a view zoomed in and by an export; that last one takes seconds of a large
  sensor. Thumbnails and the views of the Color page are drawn so too.
- At most 256 settings at a place; an id is 1 to 64 of `a`-`z`, `0`-`9`, `_` and `-`. Else the
  operation is refused with `out_of_range` and `what` `raw` (or `raw_source`, of the id of a
  source).
- **The sidecar of a file** (a file beside it that its plugin reads and writes, as the
  `.sidecar` of Blackmagic RAW) holds what its **media** sets, and nothing else: it lies beside
  the file and speaks for the file, while what a clip sets is of that clip alone (two clips of
  one file may set two things) and what the project sets is of every file of a source; both
  stay in the project. It is to be written by the engine when `set_media_raw` changes the
  settings of media (as a transaction, or as an undo or a redo takes it back or does it again):
  once, after the changes have stopped for half a second, by the plugin of the file (`sidecar.write`
  of the protocol of plugins), with the settings that the plugin describes for the file; never
  where a switch of the settings turns it off; of a change of the agent, only where the folder
  of the file is one that the agent may write to. A sidecar that cannot be written fails no
  operation: it is told once of its media (`engine.error` of the kind `sidecar`, see
  Notifications) and not tried again until its settings next change.
- **Who writes.** A change that the desktop asked for (`by` `desktop`) is written. The engine
  has no notion yet of the folders that the agent may write to, so a change asked for by the
  agent, or by the command line (which the agent runs), is kept in the project alone and
  writes no sidecar.
- **`raw.configure`** (`{"sidecars"?: true, "prores_raw"?: true}`, or no params; any client)
  switches the writing of sidecars, and the reading of ProRes RAW (below), on or off for as
  long as the engine runs, and answers `{"sidecars": true, "prores_raw": true}` (each `true` or
  `false`), whether they are on now. Both are on as the engine starts: the desktop keeps the
  switches among its settings and sends them after `hello`. Switched off, what was to be
  written and was not yet is let go.

**ProRes RAW** is read by the engine itself, not by a plugin: a source of the id `prores-raw`
and the name `ProRes RAW (FFmpeg decoder)`, which decodes the picture through libav's own
decoder (`prores_raw`) and develops it on the graphics card (on the processor for what reads
pixels there, as thumbnails do). It is found by what a file holds, not by its name: a `.mov` (or
any file that libav opens) whose picture is of the codec `prores_raw` (the tags `aprn` and
`aprh`). Its media keeps `facts.video.codec` `prores_raw` and `read_by` `prores-raw`; its sound
and its timecode are those of any QuickTime file, read as they are (not through the source:
`raw.status` tells no `sound` of it). It is read only where the libav of the engine is FFmpeg 9
or later (libavcodec 63), whose decoder makes the samples linear and says their colours, and
the switch `prores_raw` is on; else a file of it is refused as `media.import` refuses a file
whose plugin cannot be used (`needs_plugin`, the message saying why: `it is switched off in the
settings of camera raw`, or `it needs FFmpeg 9 (libavcodec 63 or later), …`), its media is
`needs_plugin` in `raw.status` by the id and the name above, nothing of the file is read (its
picture, its thumbnails, its sound), as nothing of a file whose plugin is not installed is, and
an export of it is refused as above. Nothing ever writes ProRes RAW, no sidecar of it is read or written, and no proxy of it
is made (an export reads it at its whole size). Its tiers are `full` and `half` (libav decodes
it at no smaller size, so a tier is a way of developing: `half` takes each 2 × 2 of the mosaic
as a pixel; `full` interpolates along the direction of least change while a timeline plays and
by the method of Menon, Andriani and Calvagno for an export). Its settings (`said.specs`):

| id | kind | what |
|---|---|---|
| `white_balance` | choice `as_shot` \| `custom` | the gains of the file, or those of `temperature` and `tint` |
| `temperature` | number, 2000 to 25000 (K), of the file by default | the white made neutral, on the locus of Planck, with `custom` |
| `tint` | number, -150 to 150 | the white moved across the locus, toward green where positive (150 is a Δuv of 0.05), with `custom` |
| `exposure` | number, -5 to 5 (stops) | the developed light times 2 to its power |
| `highlight_recovery` | toggle | what the sensor could not measure made up from the sites about it, not cut to white |
| `debayer` | choice `auto` \| `directional` \| `menon` | how `full` interpolates: `auto` as above, or one of the two always |

A frame says one matrix, for the white that it was taken under: a temperature and a tint are made
gains by the engine's own reckoning (the white adapted as the file's white is, taken back through
that matrix), which gives the gains of the file at its own temperature and no tint, and has not
been compared with what Apple's software makes of the same numbers. The developed picture is
linear light in the primaries of BT.2020: under colour management its input space is
`Rec.2020 Linear`, decided as camera raw (`basis` `camera_raw`, and not to be set by hand); in a
project whose colour is not managed it is made Rec.709 Gamma 2.4, what is above its white cut.

**CinemaDNG** is read by the engine itself with LibRaw 0.22.3 (linked into the engine, CDDL-1.0):
a source of the id `cinema-dng` and the name `CinemaDNG (LibRaw)`. A clip is a folder of DNG
files whose names are one prefix, a number and `.dng` (any case), from the least number to the
most; the media's `path` is its first frame, `facts.video.codec` is `cinemadng` and `read_by`
`cinema-dng`. A number between the first and the last that no file has is a gap, shown as the
frame before it (`said.metadata` of `raw.get` tells them: `missing_count`, and `missing_frames`
the first five runs, `3-4, 9`; `media.import` tells them in `gaps`); a sequence of which more
than half is missing,
a single DNG (a photograph, refused with `unsupported`), a folder of more than one sequence, and
a DNG behind other than a Bayer pattern of red, green and blue (X-Trans), of three colours a
pixel, of floats, or whose samples are compressed as lossy JPEG, Deflate, JPEG XL or VC-5 (the
engine's LibRaw has no libjpeg or zlib) are refused (`unsupported`); uncompressed DNGs and those
of lossless JPEG are read. Its rate is the `FrameRate` of its first frame (or the `rate` given
to `media.import`, see `needs_rate`), its timecode the first of its `TimeCodes`, its reel its
`ReelName` or else the name of its folder; it has no sidecar and no proxy. Its sound is the WAV
that the camera writes beside its frames: in their folder, the one whose name is the prefix of
the frames without the separator that ends it (`A001_C002_0101XY_000123.dng`,
`A001_C002_0101XY.wav`; any case), else the only `.wav` there, else none (then the media has no
sound). `facts.audio` is the WAV's, as one stream numbered 0 (`said.metadata` names it in
`sound_file`), and every reader of sound (the monitors, an export, `media.waveform`, the sync by
sound) hears it through the media, its rate and its channels changed as those of camera raw are.
It starts with the first frame; where the WAV says a time reference (Broadcast Wave) and the
first frame a timecode, and the two lie within a second of each other, it is placed by them
(`said.metadata` `sound_offset_samples`: the sample of the WAV heard with the first frame), as
the camera writes both from one clock; a larger difference is of another clock, and is not
followed. It ends with the WAV or with the last frame, whichever is first. The WAV is no part of
the identity; media taken in before its WAV was heard gains its sound when it is taken in
again. Its identity is its own: `size` the bytes of all its frames,
`modified_us` the later of its first and its last frame, and `digest` the SHA-256 of
`cinemadng <frames> <first> <last> <digest of the first> <digest of the last>` (each frame's
digest as of any file), so that a frame added or taken away at an end makes it another file.
Its tiers, its settings and its developing are those of ProRes RAW, but that a `temperature`
and a `tint` are made gains the way of DNG: the white is taken through the `ColorMatrix` (with
`AnalogBalance` and `CameraCalibration`) that lies between the file's two calibration
illuminants by the reciprocal of the white's colour temperature, and the matrix to the working
space is that of the white that the gains make neutral (its `ForwardMatrix` where it has one).
Frames are decoded ahead of the one asked for, on threads of their own.

**Raw stills.** The raw files of cameras (`.3fr .arw .cr2 .cr3 .crw .dcr .erf .iiq .kdc .mef
.mos .mrw .nef .nrw .orf .pef .raf .raw .rw2 .rwl .sr2 .srf .srw .x3f`, and a `.dng` taken in
with `stills`) are read with the same LibRaw by a source of the id `camera-raw`: a still of the
codec `camera_raw`, of the size of the picture that is developed (its default crop), turned as
its camera says, developed on the graphics card on a timeline with the settings of its clip as
CinemaDNG is, and on the Photo page developed as its file says with the method of Menon,
Andriani and Calvagno into linear light of BT.2020. The same compressions as of CinemaDNG are
refused, and the same patterns but X-Trans: a still behind Fujifilm's X-Trans pattern of six by
six (a `.raf`, or a DNG of one) is read, and developed in two ways of the engine's own, on the
card and on the processor alike: its `half` tier is a pixel of each three by three sites, a
third of its width and of its height (as its `sizes` say), and its whole size (on the Photo
page, and at `full` whatever the setting `debayer` says) is green weighed over four directions,
then red and blue by their differences from it. A frame of CinemaDNG behind X-Trans is refused
(`unsupported`).

**How frames are read.** The timeline monitor and an export read camera raw through the same
readers as every other media. A developed frame is kept by its media, the number of the frame,
its tier and its settings: a change of the settings, or of the tier, never shows a frame that
was developed otherwise. The timeline monitor develops at the smallest tier whose frames are at
least as large as the timeline; an export develops at the whole size. Where the media has a
proxy that can be used and proxies are on, the proxy is shown, as of any media.

The other readers of pictures read camera raw through its source too, never by libav. The
source monitor (`transport.load`) develops it with the settings of its media over those of the
project (it has no clip), at the smallest tier that covers the first timeline of the project
(the whole size where there is none), every frame a key frame, and develops the frame shown anew
when those settings change; it shows a proxy only where the proxy was developed with them. The
tracker, the trackers of compositions and the stabilizer (`track.start`, `track.stabilize`)
develop the frames of the clip at the whole size with the clip's settings. A thumbnail
(`media.thumbnail`) is developed as the file says, at the smallest tier that covers it. A still
named by its path (a `still` of `viewer.wipe` or `viewer.split`, a `watermark` `image` of
`burn_in`) is developed as the file and its sidecar say, at the whole size; a DNG named so is a
still. Media whose plugin cannot be used is refused by its name (`needs_plugin`) by each of them.
A camera raw file is no still of the Gallery: `still.import` takes PNG, TIFF and `OpenEXR`.

**`raw.status`** (no params, or `{"probe"?: false}`; any client) answers each media of the
project that is camera raw, in the order of the media:

```json
{"media": [
  {"id": "m3", "state": "available", "plugin": {"id": "blackmagic-raw", "name": "Blackmagic RAW"}},
  {"id": "m4", "state": "needs_plugin", "plugin": {"id": "blackmagic-raw", "name": "Blackmagic RAW"},
   "format": "Blackmagic RAW",
   "message": "it is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, and that plugin is not installed"}]}
```

- `available`: a plugin that can be used claims the file.
- `needs_plugin`: its format is one that the engine knows a plugin to read, and that plugin is
  not installed, or is installed and cannot be used (`message` says which, and why). The engine
  knows the plugins of a few formats by itself (`.braw`). Of every other, media says which
  plugin read it: `read_by` of media is the id of the source that read its file when it was
  taken in (written by the engine, and only of media that a plugin read; `out_of_range` with
  `what` `read_by` where it is not an id of a source). Where no plugin claims the file of such
  media now, it is `needs_plugin` by that id: `{"id": "m5", "state": "needs_plugin", "plugin":
  {"id": "acme-raw", "name": "acme-raw"}, "format": "acme", "message": "it was read by the
  plugin acme-raw when it was taken in, and that plugin is not installed"}`, the plugin named
  by its id and the format by the extension of the file, since what named them is gone. Media
  taken in by a version of the engine that did not write `read_by` is known only by a format
  that the engine knows.
- `plugin_failed`: a plugin claims the file, and failed when a frame of it was last read (it
  could not be started, it ended, or it did not answer in the time that the engine lets a
  request take): `message` says what happened. The plugin is started again when the file is
  next read, and the state is `available` again once a frame is read.
- With `probe`, each file that a plugin claims is asked of its plugin now, which may take as
  long as the engine lets a probe take: a plugin that fails is `plugin_failed`, and a file that
  cannot be read `unreadable`, each with the `reason` and the `message` of the error.
- `sound`, of media that is `available` or `plugin_failed` and whose sound could not be read
  when it was last read (see Sound, below): `{"state": "silent", "reason", "plugin", "message"}`,
  `reason` `plugin` (the plugin failed as the sound was read; `plugin` is its id) or
  `unsupported` (the plugin reads no sound: `the plugin of the clip reads no sound`), or another
  reason of a file that cannot be read (see Errors). It is left out where the sound was read, or
  was not read yet, and is gone once it is read again.

**Sound.** The sound of a file that a plugin reads is read through the plugin (`audio` of the
protocol of plugins), by whatever reads sound: the playback, an export, `media.waveform`, the
analyses of sound and the audition of a file. It is one stream of sound, numbered 0, as its
facts say (`facts.audio.streams` of media), which starts with the first picture of the file: its
sample `s` is at `s / rate` seconds of the file, and its frame `n` at `n / rate of frames`. It is
read at the rate of the timeline and in the channels of its track, as the sound of every file
is: at another rate than its own through a windowed sinc; a mono sound made stereo at -3 dB on
each side (on the centre of a layout of four channels or more), stereo made mono as the left and
the right at -3 dB each, and else the channels that both have, each on its own. A plugin that
does not name `audio` among its `requests` (as one written before sound was read) is used for
pictures as any other, and the sound of its files is silent: `media.waveform` is refused with
`-32002` and the `reason` `unsupported`, and `raw.status` tells it as `sound`. A plugin that
fails as sound is read is started again when the sound is next read. What a clip whose sound
cannot be read is: silence in the playback, which goes on (and logs `sound_failed` once of the
clip); a refusal of its waveform, with why; and an export that fails, naming the plugin, where
the clip is heard (no sound of such a clip is ever written as silence, as no picture of it is
written as nothing), and the silence that it is where it is muted. Media whose plugin is not
installed has no sound that is read, as it has no picture.

The state is not written into the project: it is what the plugins are now. A project that uses
a file whose plugin is not installed is opened as any other, its timelines as they were (what
the file holds was written into the project when it was taken in); the clips of that media show
no picture, and the rest plays. After the plugin is installed, `plugins.list` with `rescan`
finds it, and the next `raw.status` and the next frame that is read are of it: the project is
not opened again.

**`raw.get`** (`{"clip": "c7"}`, or `{"media": "m3"}` for the media itself; any client) answers
what is set of the developing of the clip, and what its source says of the file:

```json
{"media": "m3", "clip": "c7", "raw": true, "source": "blackmagic-raw",
 "state": {"id": "m3", "state": "available", "plugin": {"id": "blackmagic-raw", "name": "Blackmagic RAW"}},
 "settings": {"clip": {"exposure": 0.5}, "media": null, "project": {"iso": 400.0},
              "in_force": {"exposure": 0.5, "iso": 400.0},
              "levels": {"exposure": "clip", "iso": "project"}},
 "said": {"format": "braw", "frames": 1200,
          "sizes": [{"tier": "full", "width": 6144, "height": 3456}, {"tier": "half", "width": 3072, "height": 1728}],
          "specs": [{"id": "exposure", "label": "Exposure", "type": "number", "min": -5.0, "max": 5.0}],
          "camera": {"iso": 800.0}, "sidecar": null, "metadata": {"camera": "URSA"}}}
```

`raw` is whether the media is camera raw; of media that is not, `source`, `state` and `said`
are `null`. `levels` says where each setting in force was set: `clip`, `media` or `project`.
`said` is what the plugin says of the file now (its settings as it narrows them for the clip,
their values as the camera and the sidecar wrote them), and `null` where the plugin cannot be
used or failed; this asks the plugin, and may take as long as the engine lets a probe take.

**An export** (`render.start`, and a job of the render queue as it starts) whose frames hold a
clip, seen, of a track of picture that is on, of media whose plugin is not installed or cannot
be used is refused before anything is written, with `-32002`, the `message` naming the clip and
the plugin (`the clip c7 (A001_C003.braw) of track V1, at frames 0 to 99, cannot be exported: it
is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, and that plugin is
not installed`) and `data` `{"reason": "needs_plugin", "clip", "media", "track", "from", "to",
"plugin", "name", "format"}`. A plugin that fails while the export reads a frame ends the export
as failed, its message naming the clip and the plugin (`the clip c7 (A001_C003.braw) cannot be
read: the plugin blackmagic-raw failed: …`). No frame of such a clip is ever written as a
picture of nothing.

## Render cache

What the render cache is asked to keep is kept in the project, as `DaVinci Resolve` keeps it
(Reference Manual 20, pp. 144–145, 200–205); where it is kept, how much room it may take and
when the engine may work on it unasked are of the machine, and are told to the engine.

**In the project.** Each is written only where it is not its default, so that a project that
does not use them is written as it was, to the byte:

- `cache` of a clip: its marks, `{"fusion_output"?: "auto" | "on" | "off", "color_output"?:
  false}`. Render Cache Fusion Output (default `auto`): its picture before its grade (its
  source, its retime, its composition, its stabilizer) is cached where it is `on`, never where
  it is `off`, and where it is `auto` as the mode of the project says (in Smart mode where the
  engine finds the clip heavy; in User mode where it has a composition and
  `user_fusion_effects` is on). Render Cache Color Output (default `false`): the frames that
  the clip lies over are cached as the timeline shows them after every layer, before the grade
  of the timeline. The marks decide no pixel, and are in no key of the cache, but where they
  turn a clip's intermediate picture on or off (below).
- `cache` of the project: `{"mode"?: "off" | "smart" | "user", "format"?: "lossless" |
  "lossy", "user_transitions"?: false, "user_composites"?: false, "user_fusion_effects"?:
  true}`, the defaults shown (`smart`, `lossless`). `lossy` entries are of the player only: an
  export reads only lossless ones.

| op | fields | inverse |
|---|---|---|
| `set_clip_cache` | `timeline`, `clip`, `cache` (the marks, whole: a mark left out is its default) | `set_clip_cache` with the marks as they were |
| `set_cache_settings` | `settings` (the settings, whole: a setting left out is its default) | `set_cache_settings` with the settings as they were |

A client that applies one to its copy writes `cache` as the engine does: without the marks and
the settings that are their defaults, and not at all where nothing is left.

**Drawn through an intermediate picture.** A clip of media retimed by Optical Flow
(`retime_process` `optical_flow`), or of camera raw (its media has `read_by`, or the codec of
its picture is `prores_raw`, `cinemadng` or `camera_raw`, which the engine develops itself:
what the project holds, whatever plugins are installed), that has no composition and no
stabilizer with its analysis, has no picture of its source drawn by itself for the cache to
keep. Where the mode is not `off` and the clip's `fusion_output` asks for it to be cached
(`on`, or `auto` in `smart` mode), it is drawn through one: its source is drawn alone, as the
source of a composition is (its two pictures moved along their flows, or its camera raw
developed), and laid as what comes out of a composition is. The route is the project's alone,
so that the timeline monitor and an export draw such a clip alike, whether a picture of it is
cached or not; its pixels are a little apart from those of the same clip drawn directly, which
it is where it is marked `off` or the mode is `off`, as before. Whether a clip is drawn so is in
its keys: a change of the mode or of a mark that turns it on or off asks for other entries
(Frame Blend is never drawn so). The entries of a clip of camera raw are of its whole size,
developed as an export develops it, with the settings in force (the clip's, over its media's,
over the project's for the source that reads it) in their keys; the timeline monitor, which
develops camera raw at the size that it shows, draws from them and never writes them: they
are made in the background, or by `cache.render` (below).

**An export** reads the cache only where `render.start` asks for it (`use_render_cache`,
Use render cached images of the Deliver page; default `false`), and never writes it. It is of
the picture: an export of the sound alone (`video: null`) that asks for it is refused. It reads
the pictures of clips that come out of a composition (their own, or that of a clip drawn
through an intermediate picture), of entries kept lossless (never `lossy` ones) whose keys are
those of its frames, and only of a film at the rate of its timeline; it
does not read spans. An entry that cannot be read is drawn as if it were not there, and goes.
What it reads is what it would draw: its frames are those of the same export that does not
read the cache, to the bit.

**Work done unasked.** Proxies are made, and the cache will be filled, only while the user is
at the desktop and has stopped working for a moment: the desktop tells the engine of it
(`app.presence`), and the engine allows the work while all of these hold:

- the desktop said so in the last 60 s (an engine with no desktop, headless or with an agent
  alone, does none);
- the window of the studio is in front (`front`);
- the user did something in the last 3 minutes, and nothing in the last 5 s (`idle_ms` is
  how long since the user last did something, counted on from when it was told);
- the work is not paused (`background.pause`).

A proxy waits to be started while it is not allowed. One being made goes on while the user
works (it is at a low priority of the system), and is stopped, to be made again from its start,
when the window leaves the front, the user is away, the desktop stops telling, or the work is
paused: it is told `queued` again. A proxy asked for (`media.make_proxy`) is made at once.

**Room.** The cache folder of a project (`<project>/cache`) holds the entries of the render
cache (`render`), the proxies (`proxies`), the thumbnails (`thumbs`) and the waveforms
(`waveforms`), and may hold other folders. The entries and the proxies together may take
`project_bytes` (100 GiB unless told), and `free_bytes` (20 GiB unless told) are left free on
the volume whatever the room of the project: where either is reached, no entry is written, and
entries are deleted to make room (those that no timeline asks for, then the longest unused,
those that the user marked last). Proxies, thumbnails and waveforms are counted and never
deleted for room.

| method | params | result |
|---|---|---|
| `app.presence` | `{"front": true, "idle_ms": 1200}` | `{"allowed": bool, "why": null \| "not_told" \| "stale" \| "behind" \| "away" \| "busy" \| "paused", "paused": bool}`: whether work unasked may be done now, and why not |
| `background.pause` | `{"paused": true}` | as `app.presence` |
| `cache.status` | none | `{"dir": "<project>/cache", "used": {"render": n, "proxies": n, "thumbnails": n, "waveforms": n, "other": n}, "counted": n, "project_bytes": n, "free_bytes": n, "volume_free": n \| null, "full": bool, "background": {"allowed", "why", "paused"}, "settings": {…}}`: bytes; `counted` is what takes of the room (the entries and the proxies); `full` where no entry may be written now; `settings`, the `cache` of the project as it is written |
| `cache.budget` | `{"project_bytes"?: n, "free_bytes"?: n}` | as `cache.status`; the room is made at once |
| `cache.clean` | `{"what": "render" \| "render_unused" \| "proxies_unused" \| "analysis" \| "all"}` | `{"deleted": n, "bytes": n}` and what `cache.status` answers, beside them |

`cache.clean` deletes: `render`, every entry of the render cache (Delete Render Cache > All);
`render_unused`, the entries that no timeline of the project asks for (> Unused): by the keys of
every timeline of the project as it is now, drawn as the timeline monitor draws them (until the
monitor has made the keys of a timeline once since the engine started, every entry is taken as
asked for, and none is deleted so); `proxies_unused`, the files of `proxies` that no media names;
`analysis`, the thumbnails and the waveforms, which are made again when they are asked for; `all`,
the four. An entry that is being read is not deleted. `cache.budget` brings the cache within the
room at once, the entries that no timeline asks for first, by the same keys. A `project_bytes`
below 1 GiB or a `free_bytes` above 1 TiB is refused (`-32602`).

**Filled in the background.** While work done unasked is allowed (above), neither monitor plays
and no job of the render queue runs, the engine makes the pictures that the cache wants of the
timeline that the timeline monitor has loaded and that the cache lacks, the nearest the playhead
first, then outward. It makes them of the clips that have a composition, or are drawn through
an intermediate picture, as the monitor writes the frame where playback stops (and those of
camera raw, which the monitor does not write): in `user` mode those marked `on`, and the others
that have a composition where `user_fusion_effects` is on; in `smart` mode those marked `on`,
and those left `auto` that are heavy: whose composition draws a picture of its own (its
`MediaOut` does not take its picture straight from a `MediaIn`), whose stabilizer has its
analysis, or that are drawn through an intermediate picture, and whose frames take at least
half the length of a frame of the timeline to make (a frame is stored only where it did; a clip
is judged on its first 3 frames, and taken as heavy at once where the timeline monitor drew a
frame of it late while playing); never those marked `off`. It draws with a compositor and
decoders of its own, after the monitors and the exports that wait for the card, one frame at a
time, and lets go of what it holds on the card after 30 s with nothing to do. A frame being made
is dropped where the work is no longer allowed (the user being at work only keeps the next frame
from starting). It writes as the monitor does, in `format`, within the room; where there is no
room, it stops for a minute.

**Spans.** The frames that the clips marked `color_output` lie over are cached as spans, in
either mode: the picture of the timeline once every layer is on it, before the grade of the
timeline, the subtitles and the output transform, always lossless. The timeline monitor draws a
frame whose span is cached from it, to the bit, reading none of its layers, and draws the grade
of the timeline, the subtitles and the output transform over it; not in the Fusion view, with
Bypass Color, a Highlight or a Live Preview, nor while a colour management is being made. It
writes the span of the frame where playback stops (not of a frame that shows a clip cut from
another timeline); the engine fills the others in the background, after the pictures of clips.
In `smart` mode the engine caches as spans besides, after everything else, the runs of frames
that the timeline monitor drew late while playing (three or more, each less than four frames
after the one before and still showing what it showed then), for the session, and bands them.
No frame over which a clip of camera raw may be seen is cached as a span, nor banded.

The engine tells which frames of the timeline loaded are cached as two bands, as Resolve draws
them under the ruler: blue over the frames that are cached, red over those that the cache wants
and lacks, and nothing over a frame that it does not want. `clip` is of the pictures of the
clips that the cache wants, as above (a frame of two such clips is red where either lacks its
picture); `span` is of the frames of the clips marked `color_output`, after every layer (where
the mode is not `off`). The bands are told whole, and only when they changed, at most every
250 ms. A render asked for (`cache.render`, Render Cache for the selected clips or between In
and Out) makes the frames that it names of every clip that comes out of a composition (its
own, or the one of a clip drawn through an intermediate picture, as the mode and its mark say)
and is not marked `off`, whatever the mode, as the user's (deleted for room last); it does not
wait for the user to stop working nor for the pause, but waits while the window of the studio
is not in front (`paused`). One runs at a time. Asked with `span` (Render Sequence Cache
between In and Out, or of the whole timeline), it makes instead the spans of the frames from
`from` to the one before `to` (from the first frame or to the last where either is left out, of
the whole timeline where neither is given) that a clip of picture of a track that is on lies
over, in their order, whatever the mode and the marks: as the background makes those of the
clips marked `color_output`, always lossless, and as the user's; not of a frame over which a
clip of camera raw may be seen. The frames so asked for are wanted for the session as those of
the clips marked `color_output` are: they are banded in `span`, made again in the background
where an edit changed them (where the mode is not `off`), and not deleted as unused.

| method | params |
|---|---|
| `cache.changed` | `{"timeline": "t1", "revision": n, "clip": [{"from": n, "to": n, "cached": bool}], "span": [{"from": n, "to": n, "cached": bool}]}`: the bands of the timeline loaded; each run is of the frames from `from` to the one before `to`, in order |
| `cache.progress` | `{"job": "cache-1", "state": "running" \| "paused" \| "done" \| "cancelled" \| "failed", "done": n, "total": n \| null, "message": null \| "the render cache is full"}`: how far a render asked for is, at most every 250 ms and at each change of its state; `total` is known once the keys of the timeline are made |

| method | params | result |
|---|---|---|
| `cache.bands` | none | what `cache.changed` told last, or `null` |
| `cache.render` | `{"clips"?: ["c1"], "from"?: 0, "to"?: 100, "span"?: false}` (the clips, the frames from `from` to the one before `to`, or both; every clip that comes out of a composition where neither is given; with `span`, the spans of the frames, and no `clips`) | what `cache.progress` tells of the render started; refused (`-32001`) while one asked for before is not over, or where the cache of the project could not be opened; `-32602` where `to` is not after `from`, or of `span` with `clips` |
| `cache.cancel` | `{"job": "cache-1"}` | as `cache.progress`, `cancelled`; the frame being made is dropped. `-32602` of a render not known |

## The protocol of plugins

What the engine and a plugin say to each other. This is **version 1.0**. A plugin is written
against this section alone: it needs to know nothing else of the engine.

### The pipes

The engine starts the program of the plugin with the `args` of its manifest, in the folder of
the plugin, with no window, and with three pipes:

- **stdin**: the engine writes requests. When it closes, the engine is gone or lets the plugin
  go: the plugin ends, at once, whatever it was doing.
- **stdout**: the plugin writes answers and events, and **nothing else**. A library that
  writes text to stdout breaks the protocol: a plugin keeps the pipe for itself as it starts
  (on Windows, it duplicates the handle of stdout, points stdout at stderr or `NUL`, and writes
  messages to the duplicate), and writes bytes as they are (no translation of line ends).
- **stderr**: text, a line at a time, for the log of the engine. The engine always reads it;
  it logs 256 KiB of it at most.

A plugin is one process that serves every clip that is open in it. On Windows the engine puts
it into a job of the system that ends with the engine.

### Messages

Each direction is a sequence of messages. A message is a header of 28 bytes, a **body** of JSON
(UTF-8, an object) and a **payload** of bytes that are no JSON (pixels, samples), one after
another with nothing between. Every number of the header is little-endian.

| offset | bytes | what |
|---|---|---|
| 0 | 4 | `CLBP` (`43 4C 42 50`) |
| 4 | 1 | the kind: 1 a request, 2 a reply, 3 an error, 4 an event |
| 5 | 1 | flags: 0 |
| 6 | 2 | the length of the header: 28 |
| 8 | 8 | the id of the request that is made or answered; 0 of an event |
| 16 | 4 | the length of the body |
| 20 | 8 | the length of the payload |

- A **request** (engine to plugin) has the body `{"method": "<name>", "params": {...}}`. Its id
  is above 0, and given once in the life of the process.
- Every request is answered **exactly once**, by a **reply** (the body is the result, an object)
  or an **error** (`{"code": "...", "message": "..."}`, no payload) of the same id. Answers may
  come in any order: several requests are with a plugin at once, up to what it said it takes
  (`concurrency.requests`), and a request beyond that is answered `busy`.
- An **event** (plugin to engine) is told and not answered: `{"event": "log", "level": "warn",
  "message": "..."}` goes into the log of the engine. An event that the engine does not know
  is ignored.
- The engine makes no request of a kind other than those below, and a plugin makes none of the
  engine (one is answered `unsupported`).

### Versions, and what stays compatible

The version is `major.minor`. The **minor** grows when something is added that the other side
can ignore: a request, a member of a body, a name among names (a tier, a format of pixels, a
kind of setting, a code of an error, an event). The **major** changes when a plugin written for
the version before would no longer be understood or would no longer understand: the bytes of a
message are laid out otherwise, something is taken away, or what something means changes. The
manifest says the major version of the plugin, so that one that the engine does not speak is
refused without being started; in `hello` the engine offers every major version that it
speaks, and the plugin answers in one of them.

Both sides keep these rules, which are what makes a minor version compatible, and which are a
promise once a plugin is released: an engine of 1.x speaks with every plugin of 1.y.

- A member of a body that is not known is not looked at. A member that may be left out is.
- A request that is not known is answered with the error `unsupported`, and the plugin goes
  on.
- A name that is not known among names is left aside: the engine does not offer a tier that it
  does not know, nor show a setting of a kind that it does not know.
- A header may be longer than 28 bytes (its length says so): what is beyond 28 is read and let
  go. A message of a kind that is not known is read whole (its header says its lengths) and
  let go. Flags that are not known are not looked at, and none is set that the other side did
  not say it knows.
- The engine asks only for what a plugin said it can do: a request of its `requests`, a tier
  of its `tiers`, pixels of its `pixel_formats`.
- The engine keeps speaking a major version for as long as plugins of it are in use.

### The requests

| request | params | reply |
|---|---|---|
| `hello` | `{"protocol": {"major": 1, "minor": 0}, "majors": [1], "engine": "0.1.0", "gpu": true}` | what the plugin is and can do, below |
| `probe` | `{"path": "<file>"}` | what the file holds, below; nothing stays open |
| `open` | `{"path": "<file>"}` | as `probe`, and `"clip": n`, by which the clip is asked for until it is closed |
| `close` | `{"clip": n}` | `{}` |
| `frame` | `{"clip": n, "frame": 12, "tier": "half", "pixel_format": "rgba16", "settings": {...}, "target"?: "<id>"}` | `{"frame": 12, "width": 3072, "height": 1728, "pixel_format": "rgba16", "color": {...}}`, and the pixels as the payload |
| `audio` | `{"clip": n, "start": 48000, "frames": 4800, "format": "f32"}` | `{"start": 48000, "frames": 4800, "rate": 48000, "channels": 2}`, and the samples as the payload |
| `sidecar.read` | `{"path": "<file>"}` | `{"exists": true, "settings": {...}}`, or `{"exists": false}` |
| `sidecar.write` | `{"path": "<file>", "settings": {...}}` | `{}` |
| `cancel` | `{"id": 42}` | `{}` |
| `bye` | `{}` | `{}`; then the plugin ends |

`hello` is the first request, and is made once. `probe`, `open`, `frame`, `cancel` and `bye`
are answered by every plugin; the others by those that name them in `requests`. A path is
absolute, as the system writes it, in UTF-8.

**`hello`.** The engine says the version that it speaks, every major version that it speaks
(`majors`), its own version, and whether the plugin may develop on the graphics card (`gpu`;
where it is `false` the plugin develops on the processor, whatever it could do). The plugin
answers within 20 s:

```json
{"protocol": {"major": 1, "minor": 0},
 "plugin": {"id": "blackmagic-raw", "name": "Blackmagic RAW", "version": "1.0.0",
            "vendor": "Blackmagic Design", "sdk": "Blackmagic RAW SDK 6.0"},
 "formats": [{"id": "braw", "name": "Blackmagic RAW", "extensions": ["braw"], "codec": "braw"}],
 "requests": ["hello", "probe", "open", "close", "frame", "audio", "sidecar.read", "sidecar.write", "cancel", "bye"],
 "tiers": ["full", "half", "quarter", "eighth"],
 "pixel_formats": ["rgba16", "rgbaf16"],
 "gpu": {"decodes": true, "active": "cuda", "pipelines": ["cuda", "opencl"]},
 "concurrency": {"requests": 4, "processes": 1},
 "settings": [...],
 "targets": [{"id": "linear_rec2020", "color": {"gamut": "rec2020", "gamma": "linear"},
              "pixel_format": "rgbaf16", "overrides": ["gamut", "gamma"]}]}
```

- `protocol.major` is one of `majors`; `plugin.id` is the id of the manifest; `formats` name at
  least every extension that the manifest claims; `tiers` has `full`; `pixel_formats` has
  `rgba16` or `rgbaf16`. A plugin that answers otherwise, or with an error, cannot be used.
- `formats[].codec` is the name that the codec of the pictures of the format is kept by in the
  facts of media (its `id` where it is left out).
- `requests` are the requests that it answers (the five that every plugin answers where it is
  left out).
- `gpu`: whether it can develop on a graphics card at all (`decodes`), what it develops on now
  (`active`, by a name of its own; `null` on the processor), and what it could (`pipelines`).
  Frames are given in memory either way.
- `concurrency.requests` is how many requests one process answers at once (1 where it is left
  out; at most 64), and `concurrency.processes` how many processes of the plugin may run at
  once (1). The engine runs more than one process only of a plugin whose `requests` is 1, and
  at most three: each clip is then open in one of them.
- `targets` are colours that it develops to when a frame asks for one by its `id`, whatever
  the settings of the clip say of its colours: what colour management asks for, which decides
  the space of camera raw itself. `overrides` are the ids of the settings that mean nothing
  while a target is asked for; `pixel_format` the pixels that it is to be asked in.

**Settings.** `settings` describes each setting of the developing of clips that can be set, in
the order that they are shown in. The engine knows no setting by its name: a client makes its
controls of these descriptions.

| member | of | what |
|---|---|---|
| `id` | every setting | what it is set by: 1 to 64 of `a`–`z`, `0`–`9`, `_` and `-` |
| `type` | every setting | `number`, `integer`, `toggle` or `choice` |
| `label` | every setting | its name, in English |
| `default` | every setting | its value where neither the file nor anyone says one |
| `min`, `max`, `step` | `number`, `integer` | its range, and the step of its control |
| `unit` | `number`, `integer` | what it counts (`K`, `stops`) |
| `options` | `choice` | `[{"value": "film", "label": "Blackmagic Design Film"}, ...]` |
| `group` | every setting | the name of the group that it is shown in |
| `formats` | every setting | the formats, by their ids, that it is a setting of; all where left out |
| `when` | every setting | `{"gamma": ["film", "extended_video", "custom"]}`: for each setting named, the values of it with which this one can be set; always where left out |

A value is a number (`number`, `integer`), `true` or `false` (`toggle`), or the `value` of an
option (`choice`). `settings` of a request is an object of values by ids,
`{"exposure": 0.5, "gamma": "film"}`: a setting that is not in it is developed as the file, and
its sidecar where it has one, say. A plugin holds a value that it cannot take to the nearest
that it can, and ignores an id that it does not know.

**`probe` and `open`.** What a file holds:

```json
{"format": "braw",
 "video": {"width": 6144, "height": 3456, "rate": {"num": 24, "den": 1}, "frames": 1200, "bits": 12},
 "sizes": [{"tier": "full", "width": 6144, "height": 3456}, {"tier": "half", "width": 3072, "height": 1728},
           {"tier": "quarter", "width": 1536, "height": 864}, {"tier": "eighth", "width": 768, "height": 432}],
 "timecode": {"frame": 86400, "drop_frame": false},
 "reel": "A001",
 "audio": {"rate": 48000, "channels": 2, "frames": 2400000, "codec": "pcm_s24le"},
 "metadata": {"camera_type": "Blackmagic Pocket Cinema Camera 6K", "iso": 800},
 "settings": [...],
 "camera": {"exposure": 0, "iso": "800"},
 "sidecar": {"exposure": 0.5}}
```

- `format` is the id of one of the formats of the plugin. `video` is the picture at its whole
  size (1 to 32768 each way), its rate as a fraction of frames a second (at most 1000), how
  many frames it has (numbered from 0), and the bits of a sample of the sensor.
- `sizes` are the tiers that this clip is developed at, each with the size of its frames,
  which is the whole size divided by 2, 4 or 8 and rounded either way. A tier that is not
  listed is not asked for; `full` is the size of `video`.
- `timecode` is the number of the first frame from `00:00:00:00` at the rate of the clip, and
  whether it is written dropping frames; `reel` the name of its reel; both may be left out.
- `audio` is its sound, where it has any: its rate, its channels, and how many samples of each
  channel there are. Left out, the clip has no sound that the plugin reads.
- `metadata` is what the camera wrote of the clip, by names of the plugin's own: texts, numbers,
  `true` or `false` (256 of them at most are kept).
- `settings` describes again, whole, each setting that this clip narrows (the ISOs of its
  camera), and any that it alone has: each takes the place of the setting of `hello` of its id.
- `camera` is the value of each setting as the file says it; `sidecar` the values that its
  sidecar says, where it has one (left out where it has none).

`open` answers the same and `"clip": n`, a number of the plugin's choosing, above 0, by which
`frame`, `audio` and `close` name the clip. A file may be open several times at once, as
clips of their own. Clips are of the process: after a plugin was started again, the engine
opens again those that it still needs.

**`frame`.** Develop one frame: `frame` is its number, `tier` and `pixel_format` are among
those of the clip and of the plugin, `settings` are the values that it is developed with, and
`target`, where it is there, the id of a target. The reply says the frame again, with its
`width` and `height`, which are those of the tier in `sizes`, and its `color`; its payload is
the pixels: `height` rows of `width` pixels from the top, each R, G, B and A in that order,
with nothing between rows or after them, so `width · height · 8` bytes exactly.

- `rgba16`: four little-endian words of 16 bits, each a code at full scale (65535 is the
  most). For a picture encoded as log, or for a display.
- `rgbaf16`: four little-endian half floats (IEEE 754 binary16). For linear light, whose
  values go beyond 1 and below 0.
- Alpha is opaque (65535, or 1.0). The codes are of full range.
- `color` says the colours of the pixels: `{"gamut": "rec2020", "gamma": "linear"}` by the
  names of the engine's spaces where they are among them (`gamut`: `rec709`, `rec2020`,
  `dci-p3`, `p3-d65`, `rec601-pal`, `rec601-ntsc`; `gamma`: `rec709`, `gamma22`, `gamma26`,
  `gamma28`, `srgb`, `linear`, `st2084`, `hlg`), and else, or besides, `"ocio": "<name>"`, the
  name of a colour space of the configuration of OCIO (`BMDFilm WideGamut Gen5`).
- Every frame of camera raw is a key frame: frames are asked for in any order.

**`audio`.** Read `frames` samples of each channel from the sample `start` (from 0, at the rate
of the clip's sound). The payload is little-endian floats of 32 bits, a value of each channel
after another, a sample after another: `frames · channels · 4` bytes, where `frames` of the
reply is how many were read, at least 1 and no more than were asked; fewer only at the end of
the clip. The engine asks for no more than 1 048 576 samples at once.

**`sidecar.read` and `sidecar.write`.** The settings that the sidecar of a file says, and
settings written into it, where other programs read them. A plugin writes a sidecar only when
it is asked to.

**`cancel`.** Give up the request `id`, which is not answered yet. `cancel` is answered `{}` at
once. The request that it names is still answered, once: with the error `cancelled` where it
was given up, or with its reply where it was done already. The engine does not wait for either.

**`bye`.** The plugin answers `{}`, closes every clip, and ends within 2 s; the engine closes
its stdin, and ends a plugin that has not ended by then.

### Errors

| code | when |
|---|---|
| `unsupported` | the request, or what it asks for (a tier, pixels, a target), is not known to the plugin |
| `invalid` | the params are not what the request takes |
| `not_found` | there is no such file |
| `unreadable` | the file cannot be read |
| `not_media` | the file is not of a format of the plugin, or is broken |
| `no_clip` | there is no such clip: it was never opened, or was closed |
| `out_of_range` | there is no such frame or sample; `"last": n` may say the last that there is |
| `decode` | the frame cannot be developed |
| `cancelled` | the request was cancelled |
| `busy` | more was asked at once than the plugin said it takes |
| `device` | the graphics card that the plugin develops on failed |
| `write` | the file cannot be written (a sidecar) |
| `internal` | anything else |

`message` says what went wrong, in English, and is shown and logged. A code that the engine does
not know is taken as `internal`. An error ends nothing: the plugin goes on. The engine gives
these to its own clients as the reasons of files that cannot be read (see Errors): `not_found`,
`unreadable`, `not_media`, `unsupported` (of `unsupported` and `invalid`), `out_of_range`,
`decode`, `write`, and `plugin` of the others.

### What the engine holds a plugin to

Nothing that a plugin writes is trusted.

- **Lengths.** A body is 4 MiB at most. The payload of a reply is at most what the request can
  give: `width · height · 8` of the tier that was asked of a `frame`, `frames · channels · 4` of
  an `audio`, nothing of the others. An error and an event carry no payload. A header that says
  more is not followed by a read of it: the plugin is ended.
- **Answers.** A reply to `frame` that says another frame, another size or other pixels than
  were asked, or whose payload is not of that size exactly, and a reply to `audio` whose
  samples are not those that were asked, end the plugin. So do bytes that are no message, an
  answer to a request that was never made, and what a plugin says of a file that cannot be (a
  picture with no size, no rate or no frames, a tier that is not the whole size divided).
- **Time.** `hello` may take 20 s from the start of the process; `probe`, `open`, `close` and
  the sidecars 15 s; `frame` 30 s; `audio` 15 s; `bye` 2 s. A plugin that does not answer a
  request in its time is ended at once, with every clip that was open in it.
- **Afterwards.** A plugin that was ended, or ended by itself, is started again when it is next
  needed, after a wait: half a second after its first failure, doubled with each failure in a
  row, 30 s at most, and forgotten once a request is answered. Until then every request of its
  clips fails at once, saying why. A plugin whose greeting is not right is not started again.
- **Ending.** The engine ends every plugin as it ends (`bye`, then its stdin closed, then the
  process ended); on Windows a plugin whose engine was killed is ended by the system.
