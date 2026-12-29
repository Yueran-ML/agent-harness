/**
 * The downloads of the AI models and of the runtime of the graphics card (spec of the photo tiers,
 * §12.7): the engine names the files of an entry of its registry and where each goes, and the main
 * process fetches them, as the shell asks GitHub for its releases, through a session of its own
 * kept in memory only (Chromium's network, with the proxy of the system).
 *
 * The files of the entry that are fetched are those of the device asked (the page asks for the one
 * in force; else the one that the runtime wants) and those of no device, its licence files among
 * them, so that every model on this computer carries its licence (spec of video AI, §8.1, §8.5):
 * a graph that has a file for the processor and one for the graphics card is fetched for the one
 * device only, as the engine judges the entry for that device. A file that another names among the
 * files that go with it (`with`: its external data) is fetched right after that file. A file of the
 * other device is neither fetched nor checked, so that one of them that is not pinned yet refuses
 * nothing.
 *
 * A file is fetched from the addresses of the registry in their order (the mirror first): written
 * into its part as it comes, hashed by SHA-256 and counted as it comes, its part deleted where its
 * size or its hash is not the one that the registry pins (and the next address tried), and renamed
 * into its place once it is whole and right. The engine then checks the entry again (`ai.verify`).
 * What came of a file before the network or the disk failed is kept in its part, and the next
 * download asks only for the rest (`Range`): an answer of the rest (206) is appended to the part,
 * which is hashed from its start again first, and an answer of the whole file (200) writes the part
 * anew. Before anything is fetched, the room left on the volume of the folder of AI is asked of the
 * system: a download whose files left to fetch, and 1 GiB to spare, do not fit is refused
 * (`disk_space`). On macOS that room counts what APFS can purge to make room, as Finder does.
 *
 * Nothing is fetched of an entry that holds a file whose SHA-256 is not pinned (such an entry is
 * imported by hand, never downloaded), that names an address of another host than those of the
 * mirror and of Hugging Face, or that would write outside the folder of AI on this computer
 * (`%LOCALAPPDATA%\Clavilux` on Windows, `~/.clavilux/ai` elsewhere, or what `CLAVILUX_AI_HOME` names, as the engine
 * finds it: `aiRoot`). A
 * redirect goes only to those hosts too. Each download runs until it ends or is cancelled.
 */
const { session } = require('electron');
const { execFile } = require('node:child_process');
const { createHash } = require('node:crypto');
const { createReadStream, createWriteStream } = require('node:fs');
const { mkdir, rename, rm, stat, statfs } = require('node:fs/promises');
const path = require('node:path');

/** The session that the downloads go through: one of their own, kept in memory only. */
const PARTITION = 'clavilux-models';
/** The hosts that a file is fetched from: the mirror on GitHub, Hugging Face, and where each sends its files. */
const HOSTS = new Set([
  'github.com', 'objects.githubusercontent.com', 'release-assets.githubusercontent.com', 'huggingface.co', 'cdn-lfs.huggingface.co',
  'cdn-lfs-us-1.hf.co',
]);
/** The domain of Hugging Face whose every host may give a file (`*.hf.co`). */
const HF_DOMAIN = '.hf.co';
/** How often the page is told how far a file has come, in milliseconds: at most so often, and once it is whole. */
const PROGRESS_MS = 250;
/** A SHA-256 as the registry pins one. */
const SHA256 = /^[0-9a-f]{64}$/i;
/** The id of a model or a runtime, as the registry gives it: a plain name. */
const ID = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/;
/** The states of a file that is in place and checked: nothing of it is fetched again. */
const PRESENT = new Set(['installed', 'imported']);
/**
 * The endings of the files that the dialog of an import offers first, by system: the models, and on Windows the libraries of the
 * runtime of the graphics card. Elsewhere none is downloaded or imported: the runtime that the engine brings runs the card too.
 */
const IMPORTED_ENDINGS = ['onnx', 'dll'];
function importedEndings(platform) {
  return platform === 'win32' ? IMPORTED_ENDINGS : ['onnx'];
}
/** The devices that a file of an entry may be for (its `device`), and that a download may be asked for. */
const DEVICES = new Set(['cpu', 'gpu']);
/** The room on the disk that a download leaves free beside the files it fetches: 1 GiB. */
const SPARE = 1024 * 1024 * 1024;
/** The program that runs the script below on macOS. */
const OSASCRIPT = '/usr/bin/osascript';
/**
 * The script, in JavaScript, that asks macOS how many bytes the volume of a folder has for what the user sets out to keep
 * (`NSURLVolumeAvailableCapacityForImportantUsageKey`): of the folder that it is given as its argument, which is never written
 * into the script. It writes them as a whole number, or nothing where the system does not say them.
 */
const IMPORTANT_ROOM_SCRIPT = `ObjC.import('Foundation');
function run(argv) {
  const key = 'NSURLVolumeAvailableCapacityForImportantUsageKey';
  const values = $.NSURL.fileURLWithPath(argv[0]).resourceValuesForKeysError($([key]), null);
  if (values.isNil()) return '';
  const room = values.objectForKey(key);
  return room.isNil() ? '' : String(room.js);
}`;
/** How long the script is given to say that room, in milliseconds: after it, what statfs says counts alone. */
const IMPORTANT_ROOM_MS = 5000;
/** How much of a part is read at a time while it is hashed from its start. */
const READ_AT_A_TIME = 1024 * 1024;
/**
 * The failures of a fetch whose part goes: its bytes are not the file's (`size`, `sha256`), the server would not go on from
 * where it ends (`range`), or its download was cancelled. What came before any other failure (the network, the disk, an answer
 * of the server) is kept, to be gone on from.
 */
const DISCARDED = new Set(['size', 'sha256', 'range', 'cancelled']);

/** Why a download did not happen, or did not end well: its reason, as the page says it, and the file that it was of. */
class Refusal extends Error {
  constructor(reason, message, file = null) {
    super(message);
    this.name = 'Refusal';
    this.reason = reason;
    this.file = file;
    this.data = file === null ? { reason } : { reason, file };
  }
}
const cancelled = (file) => new Refusal('cancelled', 'The download was cancelled.', file);

/** The downloads that run, by the id of their entry: what cancels each. */
const running = new Map();
const latest = new Map();
function activeDownloads() {
  return Array.from(latest, ([model, progress]) => ({ model, ...progress, state: 'running' }));
}
/** The session of the downloads, once it is made, and how many requests of it its filter refused. */
let downloads = null;
let refusedRequests = 0;

/**
 * The folder of AI on this computer of `platform`, as the engine finds it (engine/crates/infer/src/paths.rs): what
 * `CLAVILUX_AI_HOME` names; else, on Windows, Clavilux in the local application data; else `ai` in the user's folder of
 * Clavilux, which `CLAVILUX_HOME` names, else `.clavilux` in the home folder (`USERPROFILE` on Windows, `HOME` elsewhere).
 * Each is taken only where it is a whole path; null where none is.
 */
function aiRoot(env, platform) {
  const whole = (value) => typeof value === 'string' && value !== '' && path.isAbsolute(value);
  if (whole(env?.CLAVILUX_AI_HOME)) return path.resolve(env.CLAVILUX_AI_HOME);
  if (platform === 'win32' && whole(env?.LOCALAPPDATA)) return path.join(env.LOCALAPPDATA, 'Clavilux');
  if (whole(env?.CLAVILUX_HOME)) return path.join(env.CLAVILUX_HOME, 'ai');
  const home = platform === 'win32' ? env?.USERPROFILE : env?.HOME;
  return whole(home) ? path.join(home, '.clavilux', 'ai') : null;
}

/** Whether an address may be fetched: of HTTPS, on a host of the mirror or of Hugging Face, with no port and no name or password of its own. */
function hostAllowed(address) {
  if (typeof address !== 'string') return false;
  let url;
  try {
    url = new URL(address);
  } catch {
    return false;
  }
  if (url.protocol !== 'https:' || url.port !== '' || url.username !== '' || url.password !== '') return false;
  const host = url.hostname;
  return HOSTS.has(host) || (host.endsWith(HF_DOMAIN) && host.length > HF_DOMAIN.length);
}

/** Whether a file lies inside a folder: a whole path that is not the folder itself and does not leave it. */
function insideOf(root, file) {
  if (typeof root !== 'string' || typeof file !== 'string' || !path.isAbsolute(file)) return false;
  const relative = path.relative(root, path.resolve(file));
  return relative !== '' && !path.isAbsolute(relative) && relative.split(/[\\/]/)[0] !== '..';
}

/** The id of a model or a runtime that the page names. */
function modelOf(asked) {
  const model = asked?.model;
  if (typeof model !== 'string' || !ID.test(model)) throw new Error('Name a model or a runtime by its id.');
  return model;
}

/** The runtimes and the models of what `ai.models` answered, as they come. */
function entriesOf(listed) {
  const runtimes = Array.isArray(listed?.runtimes) ? listed.runtimes : [];
  const models = Array.isArray(listed?.models) ? listed.models : [];
  return [...runtimes, ...models];
}

/** The entry of an id in what `ai.models` answered. */
function entryOf(listed, model) {
  const entry = entriesOf(listed).find((one) => one?.id === model);
  if (entry === undefined) throw new Refusal('missing', `${model} is no model or runtime that the engine knows.`);
  return entry;
}

/** The device that a download is for: the one asked where it is a device, else the one that the runtime wants (the processor where it says none). */
function deviceAsked(device, listed) {
  if (DEVICES.has(device)) return device;
  const wanted = listed?.runtime?.wanted;
  return DEVICES.has(wanted) ? wanted : 'cpu';
}

/** The device that a file of an entry is for, where the registry names one; null for a file of every device. */
function deviceOfFile(file) {
  return DEVICES.has(file?.device) ? file.device : null;
}

/** The names of the files that go with a file (its `with`: its external data), in their order. */
function withOf(file) {
  return Array.isArray(file?.with) ? file.with.filter((name) => typeof name === 'string') : [];
}

/**
 * The files of an entry (`id`) that a download for `device` fetches, in the order in which they are fetched: each file of that
 * device or of none, as the engine judges the entry for that device (`Entry::pinned_for`, video spec §8.1), in the order of the
 * registry, each followed by those of them that go with it (`with`), and theirs. A file of the other device is not fetched, even
 * where one of these names it: external data that the registry gives the device of the card is fetched for the card alone.
 * Refused where a `with` of one of them names no file of the entry (`registry`).
 */
function filesFor(id, files, device) {
  const named = new Map(files.map((file) => [file.name, file]));
  const isOwn = (file) => {
    const own = deviceOfFile(file);
    return own === null || own === device;
  };
  const owned = files.filter(isOwn);
  const companions = new Set(owned.flatMap(withOf));
  const taken = [];
  const seen = new Set();
  const take = (file) => {
    if (seen.has(file.name)) return;
    seen.add(file.name);
    taken.push(file);
    for (const name of withOf(file)) {
      const companion = named.get(name);
      if (companion === undefined) throw new Refusal('registry', `${file.name} of ${id} goes with ${name}, which is no file of it.`, file.name);
      if (isOwn(companion)) take(companion);
    }
  };
  for (const file of owned) {
    if (!companions.has(file.name)) take(file);
  }
  // Files that go with one another alone are fetched where the registry has them.
  for (const file of owned) take(file);
  return taken;
}

/**
 * An entry as it is downloaded for a device (`cpu` or `gpu`): each of the files that the download fetches (`filesFor`), with its
 * name, size, SHA-256, addresses, place and part, and how it stands. Refused, before anything is fetched, where one of those
 * files has no SHA-256 pinned (`unpinned`), where an address is not of the hosts that may be fetched (`host`), or where a place
 * or a part is not inside the folder of AI (`path`); the files of the other device are not looked at.
 */
function checkedEntry(entry, root, device) {
  const id = String(entry?.id ?? '');
  const listedFiles = Array.isArray(entry?.files) ? entry.files : [];
  if (listedFiles.length === 0) throw new Refusal('missing', `${id} has no files to download.`);
  for (const file of listedFiles) {
    if (typeof file?.name !== 'string' || file.name === '') throw new Refusal('registry', `A file of ${id} has no name.`);
  }
  const files = filesFor(id, listedFiles, device);
  for (const file of files) {
    const size = file.size ?? null;
    if (size !== null && !(Number.isSafeInteger(size) && size >= 0)) throw new Refusal('registry', `The size of ${file.name} of ${id} is no size.`, file.name);
  }
  const unpinned = files.find((file) => typeof file.sha256 !== 'string' || !SHA256.test(file.sha256));
  if (unpinned !== undefined) {
    throw new Refusal('unpinned', `${unpinned.name} of ${id} has no SHA-256 pinned yet: it can be imported by hand, not downloaded.`, unpinned.name);
  }
  const elsewhere = files.find((file) => !Array.isArray(file.urls) || file.urls.length === 0 || !file.urls.every(hostAllowed));
  if (elsewhere !== undefined) throw new Refusal('host', `${elsewhere.name} of ${id} names an address that is not of the hosts that may be fetched.`, elsewhere.name);
  const outside = files.find((file) => !insideOf(root, file.path) || !insideOf(root, file.part) || path.resolve(file.path) === path.resolve(file.part));
  if (outside !== undefined) throw new Refusal('path', `${outside.name} of ${id} would be written outside the folder of AI.`, outside.name);
  return {
    id,
    device,
    files: files.map((file) => ({
      name: file.name, size: file.size ?? null, sha256: file.sha256.toLowerCase(), urls: [...file.urls],
      path: path.resolve(file.path), part: path.resolve(file.part), role: typeof file.role === 'string' ? file.role : null,
      state: typeof file.state === 'string' ? file.state : 'missing',
    })),
  };
}

/** The session of the downloads, made once: a request of it that goes to another host, a redirect among them, is not made. */
function downloadsSession() {
  if (downloads === null) {
    downloads = session.fromPartition(PARTITION);
    downloads.webRequest.onBeforeRequest((details, callback) => {
      const allowed = hostAllowed(details?.url);
      if (!allowed) refusedRequests += 1;
      callback({ cancel: !allowed });
    });
  }
  return downloads;
}

/** The bytes that a server says it sends, where it says a whole number of them. */
function lengthOf(text) {
  const length = Number(text);
  return text !== null && Number.isSafeInteger(length) && length > 0 ? length : null;
}

/**
 * A part being written, anew or after what it holds (`append`): what is given is written to the disk in order, and it is closed
 * before it is renamed or deleted (Windows renames and deletes no file that is open).
 */
function partOf(part, append) {
  const out = createWriteStream(part, { flags: append ? 'a' : 'w' });
  let failure = null;
  const closed = new Promise((resolve) => { out.once('close', resolve); });
  out.on('error', (error) => { failure ??= error; });
  return {
    async write(chunk) {
      if (failure !== null) throw failure;
      if (out.write(chunk)) return;
      await new Promise((resolve) => {
        const done = () => {
          out.off('drain', done);
          out.off('error', done);
          out.off('close', done);
          resolve();
        };
        out.on('drain', done);
        out.on('error', done);
        out.on('close', done);
      });
      if (failure !== null) throw failure;
    },
    async finish() {
      if (failure === null) out.end();
      else out.destroy();
      await closed;
      if (failure !== null) throw failure;
    },
    async abandon() {
      out.destroy();
      await closed;
    },
  };
}

/** The bytes of a part that are on the disk: 0 where there is none. */
async function partSize(part) {
  try {
    const found = await stat(part);
    return found.isFile() ? found.size : 0;
  } catch {
    return 0;
  }
}

/** A part hashed from its start, its bytes read from the disk: the hash, to go on with what is appended to it; null where it cannot be read. */
async function hashedPart(part) {
  const hash = createHash('sha256');
  try {
    for await (const chunk of createReadStream(part, { highWaterMark: READ_AT_A_TIME })) hash.update(chunk);
  } catch {
    return null;
  }
  return hash;
}

/** Where a server says that the bytes it sends begin (`Content-Range: bytes <first>-<last>/<length>`); null where it does not say. */
function rangeStart(text) {
  const found = /^bytes\s+(\d+)-\d+\/(?:\d+|\*)$/i.exec(typeof text === 'string' ? text.trim() : '');
  return found === null ? null : Number(found[1]);
}

/**
 * How much of a file its part holds that a fetch goes on from: what it holds where that is less than the size pinned (or no
 * size is pinned); the whole size where it is of that size and of the SHA-256 pinned (nothing is fetched then); else nothing,
 * the part deleted.
 */
async function resumedFrom(file) {
  const have = await partSize(file.part);
  if (have === 0 || file.size === null || have < file.size) return have;
  if (have === file.size) {
    const hash = await hashedPart(file.part);
    if (hash !== null && hash.digest('hex') === file.sha256) return have;
  }
  await rm(file.part, { force: true }).catch(() => {});
  return 0;
}

/**
 * Fetch a file from one address into its part, hashing and counting it as it comes: where its part holds a beginning of it,
 * only the rest is asked for. Answers why it failed (`network`, `host`, `http`, `range`, `size`, `sha256`, `disk`,
 * `cancelled`), its part then deleted where its bytes are not the file's, the server would not go on from it or it was
 * cancelled (`DISCARDED`), or null where the part is whole and right; and the bytes of the file that came, those that the part
 * held among them.
 */
async function fetchInto(address, file, onProgress, signal) {
  const fetched = await fetchOnce(address, file, onProgress, signal);
  if (DISCARDED.has(fetched.failed)) await rm(file.part, { force: true }).catch(() => {});
  return fetched;
}

/**
 * Fetch a file from one address into its part, as `fetchInto` says, deleting no part but one that cannot be gone on from
 * (`resumedFrom`). A part of the whole size and of the SHA-256 pinned is the file, and nothing is fetched; a part that holds
 * less is gone on from (`Range: bytes=<size>-`): an answer of the rest (206, from where the part ends) is appended to it, hashed
 * from its start again by reading the part first, and an answer of the whole file (200) writes it anew. Any other range, none
 * that the server can give (416), or a part that cannot be read is `range`.
 */
async function fetchOnce(address, file, onProgress, signal) {
  const have = await resumedFrom(file);
  if (have > 0 && have === file.size) return { failed: null, received: have };
  const refusedBefore = refusedRequests;
  const asked = have > 0 ? { signal, cache: 'no-store', headers: { Range: `bytes=${have}-` } } : { signal, cache: 'no-store' };
  let response;
  try {
    response = await downloadsSession().fetch(address, asked);
  } catch {
    if (signal.aborted) return { failed: 'cancelled', received: 0 };
    return { failed: refusedRequests > refusedBefore ? 'host' : 'network', received: 0 };
  }
  const resumed = have > 0 && response.status === 206;
  if (have > 0 && (response.status === 416 || (resumed && rangeStart(response.headers.get('content-range')) !== have))) {
    if (response.body !== null) await response.body.cancel().catch(() => {});
    return { failed: signal.aborted ? 'cancelled' : 'range', received: 0 };
  }
  if (!response.ok || response.body === null) {
    if (response.body !== null) await response.body.cancel().catch(() => {});
    return { failed: signal.aborted ? 'cancelled' : 'http', received: 0 };
  }
  const hash = resumed ? await hashedPart(file.part) : createHash('sha256');
  if (hash === null) {
    await response.body.cancel().catch(() => {});
    return { failed: signal.aborted ? 'cancelled' : 'range', received: 0 };
  }
  const length = lengthOf(response.headers.get('content-length'));
  const total = file.size ?? (length === null ? null : length + (resumed ? have : 0));
  const out = partOf(file.part, resumed);
  const reader = response.body.getReader();
  const stop = () => { reader.cancel().catch(() => {}); };
  signal.addEventListener('abort', stop);
  let received = resumed ? have : 0;
  let shown = 0;
  let failed = null;
  try {
    for (;;) {
      let read;
      try {
        read = await reader.read();
      } catch {
        failed = 'network';
        break;
      }
      if (read.done) break;
      const chunk = read.value;
      received += chunk.byteLength;
      // More than the registry pins is not the file: it is not read on.
      if (file.size !== null && received > file.size) {
        failed = 'size';
        stop();
        break;
      }
      hash.update(chunk);
      try {
        await out.write(chunk);
      } catch {
        failed = 'disk';
        stop();
        break;
      }
      const now = Date.now();
      if (now - shown >= PROGRESS_MS) {
        shown = now;
        onProgress({ file: file.name, received, total });
      }
    }
  } finally {
    signal.removeEventListener('abort', stop);
  }
  if (signal.aborted) failed = 'cancelled';
  if (failed === null) {
    try {
      await out.finish();
    } catch {
      failed = 'disk';
    }
  } else {
    await out.abandon();
  }
  if (failed === null && file.size !== null && received !== file.size) failed = 'size';
  if (failed === null && hash.digest('hex') !== file.sha256) failed = 'sha256';
  return { failed, received };
}

/**
 * Download one file of an entry (as `checkedEntry` gives it): from each of its addresses in turn
 * until one gives it whole and right, its part then renamed into its place; an address that would
 * not go on from the part is asked once more, for the whole file. Answers the file and its bytes;
 * fails with the reason of its last address (`network`, `host`, `http`, `range`, `size`,
 * `sha256`), at once where the disk failed (`disk`), or as `cancelled`.
 */
async function download(entry, file, onProgress, signal) {
  try {
    await mkdir(path.dirname(file.part), { recursive: true });
  } catch {
    throw new Refusal('disk', `The folder of ${entry.id} could not be made.`, file.name);
  }
  let reason = 'http';
  for (const address of file.urls) {
    if (signal.aborted) throw cancelled(file.name);
    let fetched = await fetchInto(address, file, onProgress, signal);
    // Its part is deleted by now: the address is asked for the file from its start.
    if (fetched.failed === 'range') fetched = await fetchInto(address, file, onProgress, signal);
    if (fetched.failed === 'cancelled') throw cancelled(file.name);
    if (fetched.failed === 'disk') throw new Refusal('disk', `${file.name} of ${entry.id} could not be written.`, file.name);
    if (fetched.failed === null) {
      try {
        await rename(file.part, file.path);
      } catch {
        await rm(file.part, { force: true }).catch(() => {});
        throw new Refusal('disk', `${file.name} of ${entry.id} could not be put in its place.`, file.name);
      }
      const done = { file: file.name, received: fetched.received, total: fetched.received };
      onProgress(done);
      return done;
    }
    reason = fetched.failed;
  }
  throw new Refusal(reason, `${file.name} of ${entry.id} could not be downloaded from any of its addresses (${reason}).`, file.name);
}

/** Download every file of an entry (as `checkedEntry` gives it) that is not in place and checked, in its order. Answers the last that came, or null where none had to. */
async function downloadEntry(entry, onProgress, signal) {
  let last = null;
  const totalOfModel = entry.files.every(file => file.size !== null) ? entry.files.reduce((sum, file) => sum + file.size, 0) : null;
  let done = entry.files.reduce((sum, file) => sum + (PRESENT.has(file.state) ? file.size ?? 0 : 0), 0);
  for (const file of entry.files) {
    if (PRESENT.has(file.state)) continue;
    if (signal.aborted) throw cancelled(file.name);
    last = await download(entry, file, progress => {
      if (totalOfModel === null) onProgress(progress);
      else onProgress({ ...progress, doneOfModel: done + progress.received, totalOfModel });
    }, signal);
    done += last.received;
  }
  return last;
}

/** The bytes of a file that are not on the disk yet: its size, less what its part holds where it is gone on from; 0 where no size is pinned. */
async function leftOf(file) {
  if (file.size === null) return 0;
  const have = await partSize(file.part);
  return have <= file.size ? file.size - have : file.size;
}

/**
 * The room on the volume of a folder, as the system says it (`statfs`) of the folder, or of the nearest folder above it where it
 * is not there yet: the folder that it was said of, and the bytes free there for this user, null where the system says none.
 * Null where no folder above it is there either.
 */
async function roomOn(folder) {
  let at = path.resolve(folder);
  for (;;) {
    let found;
    try {
      found = await statfs(at);
    } catch {
      const above = path.dirname(at);
      if (above === at) return null;
      at = above;
      continue;
    }
    const free = Number(found.bavail) * Number(found.bsize);
    return { at, free: Number.isFinite(free) && free >= 0 ? free : null };
  }
}

/**
 * The bytes that macOS has on the volume of a folder that is there for what the user sets out to keep, as a download is: those
 * that statfs counts, and those that APFS can purge to make room besides, such as the copies of files kept in iCloud and the
 * local snapshots, which Finder counts as free too. Asked of osascript, which is given a few seconds; null where it says no whole
 * number of bytes in that time.
 */
function importantRoomOn(folder) {
  return new Promise((resolve) => {
    const said = (error, out) => {
      const text = typeof out === 'string' ? out.trim() : '';
      const room = /^\d+$/.test(text) ? Number(text) : null;
      resolve(!error && Number.isSafeInteger(room) ? room : null);
    };
    try {
      execFile(OSASCRIPT, ['-l', 'JavaScript', '-e', IMPORTANT_ROOM_SCRIPT, folder], { timeout: IMPORTANT_ROOM_MS }, said);
    } catch {
      resolve(null);
    }
  });
}

/**
 * Refuse a download (`disk_space`) whose files left to fetch, and 1 GiB to spare, do not fit in the room left on the volume of
 * the folder of AI. Where the system does not say how much room is left, nothing is refused: a disk that fills fails the file
 * that it fills on (`disk`). On macOS, where they do not fit in what statfs counts, the room for what the user sets out to keep
 * is asked of the same folder (`importantRoomOn`), and the larger of the two counts, in the refusal too. Elsewhere no program
 * is started.
 */
async function checkRoom(entry, root) {
  let left = 0;
  for (const file of entry.files) {
    if (!PRESENT.has(file.state)) left += await leftOf(file);
  }
  const room = await roomOn(root);
  let free = room === null ? null : room.free;
  if (free !== null && left + SPARE > free && process.platform === 'darwin') {
    const important = await importantRoomOn(room.at);
    if (important !== null && important > free) free = important;
  }
  if (free !== null && left + SPARE > free) {
    const failure = new Refusal('disk_space', `${entry.id} needs ${left} bytes on the disk and 1 GiB to spare, and ${free} bytes are free.`);
    failure.data = { ...failure.data, need: left + SPARE, free };
    throw failure;
  }
}

/** The reason of a failure: that of a refusal of this module, or of the engine, else `failed`. */
function reasonOf(error) {
  if (error instanceof Refusal) return error.reason;
  const reason = error?.data?.reason;
  return typeof reason === 'string' ? reason : 'failed';
}

/**
 * Download a model or a runtime, by its id: `listed` asks the engine what it is (`ai.models`),
 * `verify` has the engine check it once it is in place (`ai.verify`), `root` is the folder of AI,
 * `tell` tells the page how far it has come and how it ended (`{file, received, total, state,
 * reason?}`), and `device` (`cpu` or `gpu`; else the one that the runtime wants) is the device
 * whose files are fetched, beside those of none. Answers what `verify` answered; fails with a
 * `Refusal` (`disk_space` where the files left to fetch do not fit), or with the engine's error.
 * One download of an entry runs at a time.
 */
async function downloadModel(model, { root, listed, verify, tell, device = null }) {
  if (running.has(model)) throw new Refusal('running', `${model} is being downloaded already.`);
  const controller = new AbortController();
  running.set(model, controller);
  let at = { file: null, received: 0, total: null };
  latest.set(model, at);
  let expired = false;
  let timer;
  const watch = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      expired = !controller.signal.aborted;
      controller.abort();
    }, 120_000);
    timer.unref?.();
  };
  const progress = (now) => {
    watch();
    at = now;
    latest.set(model, at);
    tell({ ...now, state: 'running' });
  };
  let outcome;
  try {
    if (root === null) throw new Refusal('folder', 'There is no folder of AI on this computer.');
    const answered = await listed();
    const entry = checkedEntry(entryOf(answered, model), root, deviceAsked(device, answered));
    if (controller.signal.aborted) throw cancelled(null);
    await checkRoom(entry, root);
    if (controller.signal.aborted) throw cancelled(null);
    watch();
    await downloadEntry(entry, progress, controller.signal);
    clearTimeout(timer);
    // Where the engine cannot check it now, the next `ai.models` does.
    outcome = { stood: await verify().catch(() => null) };
  } catch (error) {
    outcome = { error };
  }
  clearTimeout(timer);
  latest.delete(model);
  if (running.get(model) === controller) running.delete(model);
  if (expired) {
    tell({ ...at, state: 'failed', reason: 'network' });
    throw new Refusal('network', 'No download progress for two minutes.', at.file);
  }
  if ('stood' in outcome) {
    tell({ ...at, state: 'done' });
    return outcome.stood;
  }
  const { error } = outcome;
  const file = typeof error?.file === 'string' ? error.file : at.file;
  if (controller.signal.aborted || reasonOf(error) === 'cancelled') {
    tell({ ...at, file, state: 'cancelled' });
    throw error instanceof Refusal && error.reason === 'cancelled' ? error : cancelled(file);
  }
  tell({ ...at, file, state: 'failed', reason: reasonOf(error),
    ...(error?.data?.need == null ? {} : { need: error.data.need, free: error.data.free }) });
  throw error;
}

/** Cancel the download of a model or a runtime, where one runs: its part is deleted. Whether one ran. */
function cancelDownload(model) {
  const controller = running.get(model);
  if (controller === undefined) return false;
  controller.abort();
  return true;
}

/** Whether a model or a runtime is being downloaded. */
function downloading(model) {
  return running.has(model);
}

/** The licence file of a model or a runtime that is in place inside the folder of AI, the first of its registry, or null. */
function licenceOf(listed, model, root) {
  if (root === null) return null;
  const entry = entriesOf(listed).find((one) => one?.id === model);
  const files = Array.isArray(entry?.files) ? entry.files : [];
  const licence = files.find((file) => file?.role === 'licence' && PRESENT.has(file.state) && insideOf(root, file.path));
  return licence === undefined ? null : path.resolve(licence.path);
}

module.exports = {
  PARTITION, IMPORTED_ENDINGS, importedEndings, Refusal, aiRoot, hostAllowed, insideOf, modelOf, entryOf, filesFor, checkedEntry, download, downloadEntry,
  downloadModel, cancelDownload, activeDownloads, downloading, licenceOf,
};
