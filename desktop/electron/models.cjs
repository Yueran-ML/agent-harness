/**
 * The downloads of the AI models and of the runtime of the graphics card (spec of the photo tiers,
 * §12.7): the engine names the files of an entry of its registry and where each goes, and the main
 * process fetches them, as the shell asks GitHub for its releases, through a session of its own
 * kept in memory only (Chromium's network, with the proxy of the system).
 *
 * Every file of the entry is fetched, its licence files among them, so that every model on this
 * computer carries its licence. A file is fetched from the addresses of the registry in their
 * order (the mirror first): written into its part as it comes, hashed by SHA-256 and counted as it
 * comes, its part deleted where its size or its hash is not the one that the registry pins (and
 * the next address tried), and renamed into its place once it is whole and right. The engine then
 * checks the entry again (`ai.verify`).
 *
 * Nothing is fetched of an entry that holds a file whose SHA-256 is not pinned (such an entry is
 * imported by hand, never downloaded), that names an address of another host than those of the
 * mirror and of Hugging Face, or that would write outside the folder of AI on this computer
 * (`%LOCALAPPDATA%\Columbina`, or what `COLUMBINA_AI_HOME` names, as the engine finds it). A
 * redirect goes only to those hosts too. Each download runs until it ends or is cancelled.
 */
const { session } = require('electron');
const { createHash } = require('node:crypto');
const { createWriteStream } = require('node:fs');
const { mkdir, rename, rm } = require('node:fs/promises');
const path = require('node:path');

/** The session that the downloads go through: one of their own, kept in memory only. */
const PARTITION = 'columbina-models';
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
/** The endings of the files that the dialog of an import offers first: the models, and the libraries of a runtime. */
const IMPORTED_ENDINGS = ['onnx', 'dll'];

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
/** The session of the downloads, once it is made, and how many requests of it its filter refused. */
let downloads = null;
let refusedRequests = 0;

/** The folder of AI on this computer, as the engine finds it: what `COLUMBINA_AI_HOME` names, else Columbina in the local application data; null where neither is a whole path. */
function aiRoot(env) {
  const named = env?.COLUMBINA_AI_HOME;
  if (typeof named === 'string' && named !== '' && path.isAbsolute(named)) return path.resolve(named);
  const local = env?.LOCALAPPDATA;
  return typeof local === 'string' && local !== '' && path.isAbsolute(local) ? path.join(local, 'Columbina') : null;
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

/**
 * An entry as it is downloaded: each of its files with its name, size, SHA-256, addresses, place
 * and part, and how it stands. Refused, before anything is fetched, where a file has no SHA-256
 * pinned (`unpinned`), where an address is not of the hosts that may be fetched (`host`), or where
 * a place or a part is not inside the folder of AI (`path`).
 */
function checkedEntry(entry, root) {
  const id = String(entry?.id ?? '');
  const files = Array.isArray(entry?.files) ? entry.files : [];
  if (files.length === 0) throw new Refusal('missing', `${id} has no files to download.`);
  for (const file of files) {
    if (typeof file?.name !== 'string' || file.name === '') throw new Refusal('registry', `A file of ${id} has no name.`);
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
 * A part being written: what is given is written to the disk in order, and it is closed before it
 * is renamed or deleted (Windows renames and deletes no file that is open).
 */
function partOf(part) {
  const out = createWriteStream(part);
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

/**
 * Fetch a file from one address into its part, hashing and counting it as it comes. Answers why
 * it failed (`network`, `host`, `http`, `size`, `sha256`, `disk`, `cancelled`), its part then
 * deleted, or null where the part is whole and right; and the bytes that came.
 */
async function fetchInto(address, file, onProgress, signal) {
  const refusedBefore = refusedRequests;
  let response;
  try {
    response = await downloadsSession().fetch(address, { signal, cache: 'no-store' });
  } catch {
    if (signal.aborted) return { failed: 'cancelled', received: 0 };
    return { failed: refusedRequests > refusedBefore ? 'host' : 'network', received: 0 };
  }
  if (!response.ok || response.body === null) {
    if (response.body !== null) await response.body.cancel().catch(() => {});
    return { failed: signal.aborted ? 'cancelled' : 'http', received: 0 };
  }
  const total = file.size ?? lengthOf(response.headers.get('content-length'));
  const hash = createHash('sha256');
  const out = partOf(file.part);
  const reader = response.body.getReader();
  const stop = () => { reader.cancel().catch(() => {}); };
  signal.addEventListener('abort', stop);
  let received = 0;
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
  if (failed !== null) await rm(file.part, { force: true }).catch(() => {});
  return { failed, received };
}

/**
 * Download one file of an entry (as `checkedEntry` gives it): from each of its addresses in turn
 * until one gives it whole and right, its part then renamed into its place. Answers the file and
 * its bytes; fails with the reason of its last address (`network`, `host`, `http`, `size`,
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
    const fetched = await fetchInto(address, file, onProgress, signal);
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

/** Download every file of an entry that is not in place and checked, in the order of the registry. Answers the last that came, or null where none had to. */
async function downloadEntry(entry, onProgress, signal) {
  let last = null;
  for (const file of entry.files) {
    if (PRESENT.has(file.state)) continue;
    if (signal.aborted) throw cancelled(file.name);
    last = await download(entry, file, onProgress, signal);
  }
  return last;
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
 * and `tell` tells the page how far it has come and how it ended (`{file, received, total, state,
 * reason?}`). Answers what `verify` answered; fails with a `Refusal`, or with the engine's error.
 * One download of an entry runs at a time.
 */
async function downloadModel(model, { root, listed, verify, tell }) {
  if (running.has(model)) throw new Refusal('running', `${model} is being downloaded already.`);
  const controller = new AbortController();
  running.set(model, controller);
  let at = { file: null, received: 0, total: null };
  const progress = (now) => {
    at = now;
    tell({ ...now, state: 'running' });
  };
  let outcome;
  try {
    if (root === null) throw new Refusal('folder', 'There is no folder of AI on this computer.');
    const entry = checkedEntry(entryOf(await listed(), model), root);
    if (controller.signal.aborted) throw cancelled(null);
    await downloadEntry(entry, progress, controller.signal);
    // Where the engine cannot check it now, the next `ai.models` does.
    outcome = { stood: await verify().catch(() => null) };
  } catch (error) {
    outcome = { error };
  }
  if (running.get(model) === controller) running.delete(model);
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
  tell({ ...at, file, state: 'failed', reason: reasonOf(error) });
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
  PARTITION, IMPORTED_ENDINGS, Refusal, aiRoot, hostAllowed, insideOf, modelOf, entryOf, checkedEntry, download, downloadEntry,
  downloadModel, cancelDownload, downloading, licenceOf,
};
