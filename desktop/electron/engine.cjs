// The engine of the studio, as the main process starts it and talks to it. See engine/PROTOCOL.md.
//
// The main process starts `clavilux-engine --project <dir>` without `--headless`: the engine is
// its own, keeps its stdin open while it lives, and ends when that is closed. Where another engine
// has the project open already (an agent's, without a window), it is reached there instead. Each
// engine is reached on two connections: one for everything, and one of its own for the view, whose
// `view.attach` may take long.
const { spawn } = require('node:child_process');
const net = require('node:net');
const { createWriteStream, lstatSync, mkdirSync, readFileSync, realpathSync } = require('node:fs');
const path = require('node:path');
const { StringDecoder } = require('node:string_decoder');

const PROTOCOL = 2;
/**
 * The least `features` that an engine must tell in `hello` for this application to use it (PROTOCOL.md, `hello`).
 * An engine that tells none, one built before 0.2.0, is of features 0.
 */
const FEATURES = 1;
/**
 * How long an engine is given to say where it listens, in milliseconds; and again after each step that it says it
 * has made in reading the project (`project_recovery` with a `progress` that grew), up to `RECOVERY_MOST_MS` in all.
 */
const LISTENING_MS = 20_000;
/** The longest that an engine that keeps reading its project is waited for: ten minutes. */
const RECOVERY_MOST_MS = 600_000;
/** How long a connection is given to be made: a busy pipe of Windows is tried again for ever. */
const CONNECT_MS = 5_000;
/** How long an engine is given to end once its stdin is closed, and once it was killed. */
const CLOSE_MS = 5_000;
const KILL_MS = 2_000;
/**
 * How long an engine is started again, or the one that holds the project looked for, before
 * giving up, in milliseconds: another engine may be starting for the project, or ending.
 */
const OPEN_MS = 10_000;
/** How long a headless engine that yields the project is given to end, and how often it is looked for. */
const YIELD_MS = 10_000;
const YIELD_LOOK_MS = 100;
/** The longest request line that an engine takes, without its newline. */
const LINE_MOST = 16 * 1024 * 1024;
/** How much is kept of what an engine wrote on stderr before it listened: so many lines, of so many characters. */
const TAIL_LINES = 20;
const TAIL_LINE_CHARS = 2000;
/** How long the first line on stdout may be. It is a short object. */
const FIRST_LINE_MOST = 64 * 1024;
/** The exit codes of an engine that did not start: it could not, or another engine has the project open. */
const EXIT_CANNOT_START = 2;
const EXIT_HELD = 3;
/** The exit code of a program of Windows that misses a library it was linked with. */
const LIBRARIES_MISSING = 0xC0000135;
/**
 * What the loader of macOS (dyld) writes on stderr of a program that misses a library it was linked with, by the name that
 * it was linked with, before it ends the program by a signal (SIGABRT): the program has no exit code then. The name is the
 * rest of its line, which is read line by line: that of a build for development is a whole path, which may hold blanks.
 */
const NOT_LOADED = /\bLibrary not loaded: (.+)/;

/**
 * The addresses at which an engine listens: a pipe of this machine, or a socket of this user. An engine of Columbina, which
 * may still hold a project that Clavilux opens, named its pipe and the directory of its sockets by the old name.
 */
const PIPE = /^\\\\\.\\pipe\\(?:clavilux|columbina)-engine-[0-9a-f]{16}$/;
const SOCKET = /^[0-9a-f]{16}\.sock$/;

/** An error of the engine, with its code and data where the engine gave them. */
function failure(message, code = null, data = undefined) {
  return Object.assign(new Error(message), { code, data });
}

/**
 * Whether an address is one at which an engine listens, and none other: a project, and its
 * `engine.lock`, may come from anywhere. On Windows a pipe of this machine of the engine's name,
 * never a pipe of another machine, to which Windows would sign in. Elsewhere a socket of that name
 * in a directory that an engine makes its sockets in, of the name that it gives one
 * (`clavilux-<uid>` of this user, or `clavilux`, or those of Columbina), which is this user's, is no link, and no other
 * user may open, as the engine takes it. Where that directory is follows the environment that the
 * engine was started with (`TMPDIR`, `XDG_RUNTIME_DIR`), which need not be this one's: an engine
 * that cron or `env -i` started makes its sockets in `/tmp`, and the desktop's in the `TMPDIR` of
 * the session of macOS. The socket is this user's too, and no link, or it is not there yet:
 * `engine.lock` may name an address at which nobody listens yet. This looks at the disk.
 */
function engineAt(address, rules) {
  if (typeof address !== 'string') return false;
  if (rules.platform === 'win32') return PIPE.test(address);
  // The entries are looked at by paths without the slashes that may end them, as a path that ends with one names what a link
  // there leads to: the directory of `/tmp/clavilux-501//<hash>.sock` is `/tmp/clavilux-501/` to `dirname`.
  const socket = address.replace(/\/+$/, '');
  if (!path.posix.isAbsolute(socket) || !SOCKET.test(path.posix.basename(socket))) return false;
  const directory = path.posix.dirname(socket).replace(/\/+$/, '');
  if (!['clavilux', `clavilux-${rules.uid}`, 'columbina', `columbina-${rules.uid}`].includes(path.posix.basename(directory))) return false;
  try {
    // A directory, not a link to one, of this user, that the group and others cannot open.
    const made = lstatSync(directory);
    if (!made.isDirectory() || made.uid !== rules.uid || (made.mode & 0o077) !== 0) return false;
  } catch {
    return false;
  }
  try {
    // A socket, not a link to one, of this user.
    const there = lstatSync(socket);
    return there.isSocket() && there.uid === rules.uid;
  } catch (error) {
    return error?.code === 'ENOENT';
  }
}

/** The address that `engine.lock` of a project names, if it names one at which an engine listens. */
function locked(project, rules) {
  let said = null;
  try { said = JSON.parse(readFileSync(path.join(project, 'engine.lock'), 'utf8')); } catch { return null; }
  const address = said !== null && typeof said === 'object' ? said.address : null;
  return engineAt(address, rules) ? address : null;
}

/** Wait the moment after which an address that did not answer is looked up again: 50 to 100 ms. */
const moment = () => new Promise((resolve) => { setTimeout(resolve, 50 + Math.floor(Math.random() * 51)); });

/**
 * Whether two paths name one directory, as the system finds them. Windows takes two names that differ in the case of their
 * letters for one; so does macOS, unless its volume was formatted otherwise, and it takes the composed and the decomposed
 * forms of a letter for one too. Its own realpath gives each name as the disk keeps it, as the engine says its project,
 * where that of Node keeps a name as it was asked for.
 */
function sameDirectory(one, other, platform) {
  try {
    const key = (folder) => {
      if (platform === 'darwin') return realpathSync.native(folder);
      const found = realpathSync(folder);
      return platform === 'win32' ? found.toLowerCase() : found;
    };
    return typeof one === 'string' && key(one) === key(other);
  } catch {
    return false;
  }
}

/** Open a connection to an address. Null where none was made in time. */
function connectTo(address) {
  return new Promise((resolve) => {
    let socket;
    try {
      socket = net.connect(address);
    } catch {
      resolve(null);
      return;
    }
    let settled = false;
    const settle = (value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      socket.removeListener('error', failed);
      if (value === null) socket.destroy();
      resolve(value);
    };
    const failed = () => settle(null);
    const timer = setTimeout(failed, CONNECT_MS);
    socket.once('error', failed);
    socket.once('connect', () => settle(socket));
  });
}

/**
 * A connection to an engine: one message of JSON-RPC a line each way. Answers are matched to
 * their requests; notifications are handed on in the order they came. Once it is gone, every
 * request that waits is refused, and `gone` is called once.
 */
function wireOf(socket, { notified, gone }) {
  const decoder = new StringDecoder('utf8');
  const pending = new Map();
  let pieces = [];
  let number = 0;
  let over = false;
  const heard = (line) => {
    const text = line.endsWith('\r') ? line.slice(0, -1) : line;
    if (text.trim() === '') return;
    let said = null;
    try { said = JSON.parse(text); } catch { return; }
    if (said === null || typeof said !== 'object' || Array.isArray(said)) return;
    if (Object.hasOwn(said, 'id') && (Object.hasOwn(said, 'result') || Object.hasOwn(said, 'error'))) {
      // Requests are answered in the order they were sent: one that the engine could not read
      // whole is answered with no id, and is the first that waits.
      const id = said.id === null ? pending.keys().next().value : said.id;
      const asked = pending.get(id);
      if (!asked) return;
      pending.delete(id);
      if (said.error) asked.reject(failure(String(said.error.message ?? 'The engine refused.'), said.error.code ?? null, said.error.data));
      else asked.resolve(said.result);
    } else if (typeof said.method === 'string') {
      notified(said.method, said.params ?? null);
    }
  };
  socket.on('data', (chunk) => {
    if (over) return;
    try {
      // Only what came now is looked through for the end of a line: a project may be a long one.
      const text = decoder.write(chunk);
      let from = 0;
      let at = text.indexOf('\n');
      while (at >= 0) {
        pieces.push(text.slice(from, at));
        const line = pieces.join('');
        pieces = [];
        heard(line);
        from = at + 1;
        at = text.indexOf('\n', from);
      }
      if (from < text.length) pieces.push(text.slice(from));
    } catch (error) {
      // A line longer than JavaScript holds as a string: the connection cannot go on.
      pieces = [];
      lost(failure(`A line from the engine could not be read: ${error?.message ?? error}`));
      socket.destroy();
    }
  });
  function lost(why = failure('The connection to the engine was closed.')) {
    if (over) return;
    over = true;
    for (const asked of pending.values()) asked.reject(why);
    pending.clear();
    gone();
  }
  socket.on('error', () => lost());
  socket.on('close', () => lost());
  return {
    call(method, params) {
      if (over) return Promise.reject(failure('The connection to the engine was closed.'));
      number += 1;
      const id = number;
      const message = { jsonrpc: '2.0', id, method };
      if (params !== undefined && params !== null) message.params = params;
      const line = JSON.stringify(message);
      if (Buffer.byteLength(line, 'utf8') > LINE_MOST) {
        return Promise.reject(failure('The request is longer than the engine takes (16 MiB).', -32600));
      }
      return new Promise((resolve, reject) => {
        const limit = method === 'hello' ? OPEN_MS : method === 'engine.yield' ? YIELD_MS : 0;
        if (limit) {
          const timer = setTimeout(() => {
            lost(failure(`The engine did not answer ${method} in time.`));
            socket.destroy();
          }, limit);
          pending.set(id, {
            resolve: value => { clearTimeout(timer); resolve(value); },
            reject: error => { clearTimeout(timer); reject(error); },
          });
        } else pending.set(id, { resolve, reject });
        socket.write(`${line}\n`, 'utf8');
      });
    },
    close() {
      lost();
      socket.destroy();
    },
  };
}

/**
 * Refuse an engine older than this application needs, saying both versions; `version` is this application's. Such an
 * engine is not tried again: an older program does not become newer while it is waited for.
 */
function checkFeatures(hello, version) {
  const features = hello?.features === undefined ? 0 : hello.features;
  if (Number.isSafeInteger(features) && features >= FEATURES) return;
  const engine = typeof hello?.engine === 'string' && hello.engine ? hello.engine : 'of an unknown version';
  const told = Number.isSafeInteger(features) ? `features ${features}` : `features ${JSON.stringify(features)}`;
  const error = failure(
    `The engine ${engine} is older than this application ${version ?? 'of an unknown version'} (it tells ${told}, and the application needs ${FEATURES}). `
    + 'Update the engine with the application, or build engine/ of the repository again.',
  );
  throw Object.assign(error, { older: true });
}

/** Say hello as the desktop, and check that the engine there has this project open. */
async function greet(wire, project, platform) {
  const hello = await wire.call('hello', { client: 'desktop', protocol: PROTOCOL });
  if (hello?.protocol !== PROTOCOL) throw failure(`The engine speaks protocol ${hello?.protocol}, and this application ${PROTOCOL}.`);
  if (!sameDirectory(hello.project, project, platform)) {
    throw failure(`The engine at that address has another project open: ${hello.project}`);
  }
  return hello;
}

/**
 * Wait until a program of the engine has ended: its stdin is closed, which it takes for a stop,
 * and it is killed where it has not ended after a few seconds.
 */
function stopChild(started, kill) {
  if (started.ended) return started.closed;
  try { started.child.stdin.end(); } catch { /* It has ended. */ }
  const timers = [];
  // One that does not end even when killed is not waited for longer.
  const given = new Promise((resolve) => {
    timers.push(setTimeout(() => {
      kill(started.child);
      timers.push(setTimeout(() => resolve(null), KILL_MS));
    }, CLOSE_MS));
  });
  return Promise.race([started.closed, given]).finally(() => timers.forEach((timer) => clearTimeout(timer)));
}

/**
 * What an engine that ended before it listened said of why: held by another, or not started. One that was ended by a
 * signal (`signal`, with no `code`) is told of by the signal, and by the library that the loader of macOS could not load
 * where that was why.
 */
function endedWith(program, code, tail, signal = null) {
  for (const line of [...tail].reverse()) {
    let said = null;
    try { said = JSON.parse(line); } catch { continue; }
    if (said === null || typeof said !== 'object' || Array.isArray(said)) continue;
    if (code === EXIT_HELD && said.held !== null && typeof said.held === 'object') return { kind: 'held', address: said.held.address };
    if (code === EXIT_HELD && said.contended === true) return { kind: 'contended', address: null };
    if (code === EXIT_CANNOT_START && typeof said.error === 'string') throw failure(said.error);
  }
  if (code === null && typeof signal === 'string') {
    let why = `The engine program ${program} was ended by the signal ${signal} before it listened`;
    const library = tail.map((line) => NOT_LOADED.exec(line)?.[1]).find((name) => name !== undefined);
    if (library !== undefined) why += `: the library ${library} that it was linked with could not be loaded`;
    throw failure(`${why}.`);
  }
  const shown = code !== null && code > 0xFFFF ? `0x${(code >>> 0).toString(16).toUpperCase().padStart(8, '0')}` : String(code);
  let why = `The engine program ${program} ended with exit code ${shown} before it listened`;
  if (code !== null && code >>> 0 === LIBRARIES_MISSING) {
    why += ': the libraries of FFmpeg that it reads media with (avcodec, avformat, avutil, swscale) are neither beside it nor on the search path';
  }
  throw failure(`${why}.`);
}

/**
 * Start the program of the engine for a project, and wait until it says where it listens, or
 * that another engine has the project open. What it logs on stderr is appended to the log file
 * as it comes, and the last lines are kept to tell why it did not start.
 */
function start(options, rules) {
  const { program, project, env, logFile, kill } = options;
  return new Promise((resolve, reject) => {
    let settled = false;
    let timer = null;
    // A hung read (a share that does not answer) says nothing new: only a count that grows extends the wait.
    const began = Date.now();
    let progressed = 0;
    const waiting = () => {
      if (settled) return;
      clearTimeout(timer);
      const left = began + RECOVERY_MOST_MS - Date.now();
      const capped = left <= LISTENING_MS;
      timer = setTimeout(() => {
        kill(child);
        settle(reject, failure(capped
          ? `The engine program ${program} did not say where it listens within ${RECOVERY_MOST_MS / 1000} seconds of reading the project.`
          : `The engine program ${program} did not say where it listens within ${LISTENING_MS / 1000} seconds: it made no startup progress.`));
      }, Math.max(0, Math.min(LISTENING_MS, left)));
    };
    const settle = (act, value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      act(value);
    };
    mkdirSync(path.dirname(logFile), { recursive: true });
    const log = createWriteStream(logFile, { flags: 'a' });
    // A log that cannot be written is let go: what the engine writes is still read.
    let logging = true;
    log.on('error', () => { logging = false; });
    let child;
    try {
      child = spawn(program, ['--project', project], {
        cwd: path.dirname(program), env, windowsHide: true,
        detached: rules.platform !== 'win32', stdio: ['pipe', 'pipe', 'pipe'],
      });
    } catch (error) {
      log.end();
      reject(failure(`The engine program ${program} could not be started: ${error.message}`));
      return;
    }
    const started = { child, ended: false, closed: null };
    started.closed = new Promise((ended) => {
      child.once('close', (code, signal) => {
        started.ended = true;
        log.end();
        ended({ code, signal });
      });
    });
    // What it logs is never left unread, also where it cannot be written down: the engine drops
    // what it cannot write, and says so. It is appended to the log as it comes.
    const tail = [];
    const errors = new StringDecoder('utf8');
    let rest = '';
    child.stderr.on('data', (chunk) => {
      if (logging) log.write(chunk);
      const parts = (rest + errors.write(chunk)).split('\n');
      rest = parts.pop().slice(0, TAIL_LINE_CHARS);
      for (const part of parts) {
        const line = part.trim();
        if (line) tail.push(line.slice(0, TAIL_LINE_CHARS));
        try {
          const said = JSON.parse(line);
          const count = said?.event === 'project_recovery' && said.phase === 'reading' ? said.progress : undefined;
          if (Number.isSafeInteger(count) && count > progressed && !started.ended) {
            progressed = count;
            waiting();
          }
        } catch { /* Other log lines do not extend startup. */ }
      }
      if (tail.length > TAIL_LINES) tail.splice(0, tail.length - TAIL_LINES);
    });
    // An engine that ended before it read is told of by how it ended.
    child.stdin.on('error', () => {});
    const output = new StringDecoder('utf8');
    let first = '';
    let said = false;
    child.stdout.on('data', (chunk) => {
      // Nothing else is ever written there, and nothing is held up by what is not read.
      if (said) return;
      first += output.write(chunk);
      const end = first.indexOf('\n');
      if (end < 0) {
        if (first.length > FIRST_LINE_MOST) {
          said = true;
          kill(child);
          settle(reject, failure(`The engine program ${program} did not say where it listens.`));
        }
        return;
      }
      said = true;
      const line = first.slice(0, end).trim();
      let told = null;
      try { told = JSON.parse(line); } catch { /* No such line, as below. */ }
      const address = told?.listening;
      if (told === null || typeof told !== 'object' || told.protocol !== PROTOCOL || !engineAt(address, rules)) {
        kill(child);
        settle(reject, failure(`The engine did not say where it listens in protocol ${PROTOCOL}, at an address where an engine listens: ${line.slice(0, 200)}`));
        return;
      }
      settle(resolve, { kind: 'listening', address, pid: Number.isInteger(told.pid) ? told.pid : child.pid, started });
    });
    child.once('error', (error) => settle(reject, failure(`The engine program ${program} could not be started: ${error.message}`)));
    started.closed.then(({ code, signal }) => {
      if (settled) return;
      const last = errors.end();
      if ((rest + last).trim()) tail.push((rest + last).trim().slice(0, TAIL_LINE_CHARS));
      try {
        const ended = endedWith(program, code, tail, signal);
        settle(resolve, { ...ended, address: engineAt(ended.address, rules) ? ended.address : null });
      } catch (error) {
        settle(reject, error);
      }
    });
    waiting();
  });
}

/** Whether a process is there: one that is somebody else's is there too. */
function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error?.code === 'EPERM';
  }
}

/** Wait until a process has ended, for so long at most. Whether it has. */
async function ended(pid, most) {
  if (!Number.isSafeInteger(pid) || pid <= 0) return false;
  const until = Date.now() + most;
  while (alive(pid)) {
    if (Date.now() >= until) return false;
    await new Promise((resolve) => { setTimeout(resolve, YIELD_LOOK_MS); });
  }
  return true;
}

/**
 * Reach the engine at an address on two connections, and say hello on each. `started` is the
 * program that this process started, which it owns, or null for an engine that is somebody else's.
 *
 * Where `takeOver` is true and that engine is headless (an agent's, with no view and no
 * transport), it is asked to yield the project instead: it tells its clients, ends, and the answer
 * is null once its process is gone (or after a while), for the desktop to start its own engine.
 * One that does not yield is reached as it is.
 */
async function sessionAt(socket, address, started, options, rules, takeoverAttempts = null) {
  const { project, onEvent, kill } = options;
  let ready = false;
  let ending = null;
  let exit = { code: null, signal: null };
  let main = null;
  let view = null;
  let media = null;
  let openingMedia = null;
  // Use the main connection for broadcasts and the media connection for request-local progress.
  const mediaConnection = async () => {
    const socket = await connectTo(address);
    if (!socket || ending) {
      socket?.destroy();
      throw failure('Cannot open the media connection.');
    }
    const wire = wireOf(socket, { notified: (method, params) => {
      if (['still.import.progress', 'timeline.import.progress', 'ai.import.progress', 'media.import.progress'].includes(method)) onEvent({ kind: 'notification', method, params });
    }, gone: () => {
      // An isolated read failure must not close the active project or retry an edit.
      if (media === wire) {
        media = null;
        openingMedia = null;
      }
    } });
    media = wire;
    try {
      await greet(wire, project, rules.platform);
      return wire;
    } catch (error) {
      wire.close();
      throw error;
    }
  };
  const end = (expected) => {
    // Set before anything is closed: a connection that closes now calls this again.
    ending ??= Promise.resolve().then(async () => {
      main?.close();
      view?.close();
      media?.close();
      if (started) exit = (await stopChild(started, kill)) ?? exit;
      onEvent({ kind: 'exited', expected, code: exit.code, signal: exit.signal });
    });
    return ending;
  };
  const gone = () => { if (ready) void end(false); };
  main = wireOf(socket, { notified: (method, params) => onEvent({ kind: 'notification', method, params }), gone });
  let hello;
  try {
    hello = await greet(main, project, rules.platform);
    if (!started && takeoverAttempts && hello.headless === true && !takeoverAttempts.has(hello.pid ?? address)) {
      onEvent({ kind: 'taking-over', pid: Number.isSafeInteger(hello.pid) ? hello.pid : null });
      let yielded = false;
      try {
        await main.call('engine.yield');
        yielded = true;
      } catch (error) {
        if (error.data?.reason === 'busy' && (error.data?.render || error.data?.jobs)) {
          if (!await options.confirmYield?.()) throw Object.assign(error, { keptExport: true });
          await main.call('engine.yield', { force: true });
          yielded = true;
        }
      }
      if (yielded) {
        main.close();
        // A process that acknowledged the request can remain alive. Reattach
        // after one wait, but let a different process yield a newly acquired lock.
        if (!await ended(hello.pid, YIELD_MS)) takeoverAttempts.add(hello.pid ?? address);
        return null;
      }
    }
    // After the yield: a headless engine that is older is asked to yield all the same, and one of this application started.
    checkFeatures(hello, options.version);
    const other = await connectTo(address);
    if (!other) throw failure(`The engine did not answer a second connection at ${address}.`);
    // Every connection that said hello is told of every change: the main one hands them on.
    view = wireOf(other, { notified: (method, params) => {
      if (method === 'view.status') onEvent({ kind: 'notification', method, params });
    }, gone });
    await greet(view, project, rules.platform);
  } catch (error) {
    main.close();
    view?.close();
    if (started) await stopChild(started, kill);
    throw error;
  }
  ready = true;
  if (started) {
    started.closed.then((ended) => {
      exit = ended;
      void end(false);
    });
  }
  return {
    owned: started !== null,
    pid: started ? started.pid : hello.pid,
    address,
    hello,
    get alive() { return ending === null; },
    call(method, params) {
      if (['media.import', 'media.inspect', 'media.refresh', 'media.thumbnail', 'media.waveform', 'timeline.thumbnail', 'photo.thumbnail', 'still.export', 'still.import.cancel', 'timeline.import', 'timeline.import.cancel', 'still.import',
        'media.import.cancel', 'ai.import.cancel',
        'ai.import', 'ai.verify', 'luts.preview', 'render.hdr.preview', 'render.hdr.preview.cancel', 'transport.load'].includes(method)) {
        if (!openingMedia) {
          const pending = mediaConnection();
          openingMedia = pending;
          void pending.catch(() => { if (openingMedia === pending) openingMedia = null; });
        }
        return openingMedia.then(wire => wire.call(method, params));
      }
      return main.call(method, params);
    },
    /** Ask on the connection of the view. */
    view: (method, params) => view.call(method, params),
    /** Close the connections, and end the engine where it is this process's own. */
    close: () => end(true),
    /** Let go of everything at once, without waiting: the application ends. */
    abandon() {
      main.close();
      view.close();
      media?.close();
      if (started) { try { started.child.stdin.end(); } catch { /* It has ended. */ } }
    },
  };
}

/**
 * Open the engine of a project: start one, or reach the one that has the project open already.
 *
 * Options: `program`, the engine; `project`, its directory; `env`, its environment; `logFile`,
 * where what it logs is appended; `kill`, how a program and what it started are ended; and
 * `onEvent`, which is told `{kind: 'notification', method, params}` for every notification, in
 * the order they came, and once `{kind: 'exited', expected, code, signal}` when the engine is
 * gone or was closed. Before it opens, it is told `{kind: 'taking-over', pid}` where a headless
 * engine had the project and is asked to yield it.
 *
 * Throws where no engine could be started or reached, with what the engine said where it said why.
 */
async function openEngine(options) {
  const rules = { platform: process.platform, uid: typeof process.getuid === 'function' ? process.getuid() : 0 };
  let why = 'no engine answered';
  let until = Date.now() + OPEN_MS;
  // An agent can reacquire the lock between a successful handoff and our next startup.
  // Bound retries even if it keeps doing so.
  let takeovers = 0;
  const takeoverAttempts = new Set();
  do {
    const started = await start(options, rules);
    if (started.kind === 'listening') {
      const socket = await connectTo(started.address);
      if (!socket) {
        await stopChild(started.started, options.kill);
        throw failure(`The engine that was started did not answer at ${started.address}.`);
      }
      started.started.pid = started.pid;
      return sessionAt(socket, started.address, started.started, options, rules);
    }
    // Another engine has the project open: an agent's may, without a window. It is reached where
    // it said it listens, or where `engine.lock` says so a moment later.
    let { address } = started;
    let socket = address === null ? null : await connectTo(address);
    if (!socket) {
      await moment();
      address = locked(options.project, rules);
      socket = address === null ? null : await connectTo(address);
    }
    if (socket) {
      try {
        const session = await sessionAt(socket, address, null, options, rules, takeoverAttempts);
        if (session) return session;
        // It yielded, and has ended: an engine of this application is started at once, and
        // given its time from now.
        if (++takeovers >= 3) {
          why = 'Another client keeps restarting the headless engine. Close that client and reopen Studio';
          break;
        }
        until = Date.now() + OPEN_MS;
        continue;
      } catch (error) {
        if (error.older || error.keptExport) throw error;
        why = error.message;
        await moment();
        continue;
      }
    }
    why = started.kind === 'held' ? `the engine that has it open did not answer${address ? ` at ${address}` : ''}` : 'another engine is starting for it';
    await moment();
  } while (Date.now() < until);
  throw failure(`No engine for the project ${options.project} could be reached: ${why}.`);
}

module.exports = { openEngine, engineAt, PROTOCOL, FEATURES };
