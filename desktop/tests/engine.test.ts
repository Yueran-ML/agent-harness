import { EventEmitter } from 'node:events';
import path from 'node:path';
import { StringDecoder } from 'node:string_decoder';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { EngineWorld, loadEngine, PIPE_A, PIPE_B, settle, type EngineStart } from './engineFakes';

const PROGRAM = path.resolve('/engine/clavilux-engine.exe');
const PROJECT = path.resolve('/film/.clavilux/studio');
const LOG = path.resolve('/logs/clavilux-engine.log');

/**
 * An entry of the disk as `lstat` tells of it, which follows no link, with where a link leads; or the code of the error that
 * `lstat` meets there.
 */
type DiskEntry = { kind: 'directory' | 'socket' | 'file' | 'link'; uid: number; mode: number; to?: string } | { error: string };
/** The bits of the mode of an entry that say what kind of entry it is, as the system sets them. */
const KINDS = { directory: 0o040000, socket: 0o140000, file: 0o100000, link: 0o120000 } as const;
/** An entry of a kind, of a user, with the permissions that it has. */
const entry = (kind: keyof typeof KINDS, uid: number, permissions: number): DiskEntry => ({ kind, uid, mode: KINDS[kind] | permissions });
/** A link of a user to a path, which anyone may follow, as links are made. */
const link = (uid: number, to: string): DiskEntry => ({ kind: 'link', uid, mode: KINDS.link | 0o755, to });

/**
 * The module of the engine of the shell, with everything around it made up: the programs that it
 * starts, the network, the files, and the system.
 */
function engineHarness(system: {
  platform?: string; env?: Record<string, string>; uid?: number; starts?: EngineStart[]; decoder?: typeof StringDecoder;
} = {}) {
  const world = new EngineWorld();
  world.starts.push(...(system.starts ?? []));
  const files = new Map<string, string>();
  // What lies on the disk where engines make their sockets, by path. A directory on the way to them that is not named here is
  // a plain one, and a link leads to a whole path.
  const disk = new Map<string, DiskEntry>();
  /**
   * What `lstat` comes to by a path, as the system takes it: a run of slashes is one, a link on the way is followed, and so is a
   * link that the path ends with where a slash comes after it, which then has to lead to a directory.
   */
  const lstatOf = (file: string): DiskEntry | undefined => {
    const names = file.split('/').filter((name) => name !== '');
    const ended = file.endsWith('/') && names.length > 0;
    let at = '';
    let found: DiskEntry | undefined;
    for (const [index, name] of names.entries()) {
      at = `${at}/${name}`;
      found = disk.get(at);
      if (found !== undefined && 'kind' in found && found.kind === 'link' && found.to !== undefined && (ended || index < names.length - 1)) {
        at = found.to;
        found = disk.get(at);
      }
    }
    return ended && found !== undefined && 'kind' in found && found.kind !== 'directory' ? { error: 'ENOTDIR' } : found;
  };
  const uid = system.uid ?? 1000;
  const logs: { file: string; options: unknown; stream: EventEmitter & { end: ReturnType<typeof vi.fn>; write: ReturnType<typeof vi.fn> } }[] = [];
  const fs = {
    lstatSync: vi.fn((file: string) => {
      const found = lstatOf(file);
      if (found === undefined || 'error' in found) {
        const code = found === undefined ? 'ENOENT' : found.error;
        throw Object.assign(new Error(`${code}: ${file}`), { code });
      }
      const { kind } = found;
      return {
        uid: found.uid, mode: found.mode,
        isDirectory: () => kind === 'directory', isSocket: () => kind === 'socket',
        isFile: () => kind === 'file', isSymbolicLink: () => kind === 'link',
      };
    }),
    createWriteStream: vi.fn((file: string, options: unknown) => {
      const stream = Object.assign(new EventEmitter(), { end: vi.fn(), write: vi.fn() });
      logs.push({ file, options, stream });
      return stream;
    }),
    mkdirSync: vi.fn(),
    readFileSync: (file: string) => {
      const text = files.get(path.resolve(file));
      if (text === undefined) throw Object.assign(new Error(`ENOENT: ${file}`), { code: 'ENOENT' });
      return text;
    },
    // The realpath of Node, and that of the system, which gives a name as the disk keeps it: here as it was asked for, unless
    // a test says otherwise.
    realpathSync: Object.assign((folder: string) => path.resolve(folder), { native: vi.fn((folder: string) => path.resolve(folder)) }),
  };
  const spawn = vi.fn((program: string, args: string[], options: unknown) => world.spawn(program, args, options));
  const kill = vi.fn((child: { pid: number }) => world.kill(child.pid));
  // The processes that are there, by their ids.
  const running = new Set<number>();
  const processKill = (pid: number, _signal: number) => {
    if (!running.has(pid)) throw Object.assign(new Error(`ESRCH: ${pid}`), { code: 'ESRCH' });
  };
  const module = loadEngine(
    {
      'node:child_process': { spawn }, 'node:net': world.net, 'node:fs': fs, 'node:path': path,
      'node:string_decoder': { StringDecoder: system.decoder ?? StringDecoder },
    },
    { process: { platform: system.platform ?? 'win32', getuid: () => uid, kill: processKill }, setTimeout, clearTimeout, Date },
  );
  const events: any[] = [];
  const env = system.env ?? { PATH: 'C:\\Windows' };
  const open = () => module.openEngine({ program: PROGRAM, project: PROJECT, env, logFile: LOG, kill, version: '0.2.0', onEvent: (event: unknown) => events.push(event) });
  const lock = (address: unknown) => files.set(path.join(PROJECT, 'engine.lock'), JSON.stringify({ pid: 9, address, started: '2026-10-27T00:00:00Z' }));
  /** The connections that reached an engine, the main one first. */
  const reached = () => world.sockets.filter(socket => socket.server !== null);
  /** Make a socket of this user at an address, in a directory of this user's that no other user may open, as an engine makes them. */
  const socketAt = (address: string) => {
    disk.set(path.posix.dirname(address), entry('directory', uid, 0o700));
    disk.set(address, entry('socket', uid, 0o755));
  };
  return { world, files, disk, logs, fs, spawn, kill, module, events, env, open, lock, reached, running, socketAt };
}

afterEach(() => { vi.useRealTimers(); });

describe('starting the engine of a project', () => {
  it('keeps a recovery that makes progress past twenty seconds, and stops waiting when its count stops growing', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const engine = engineHarness({ starts: ['silent'] });
    const opening = engine.open();
    const refused = expect(opening).rejects.toThrow('made no startup progress');
    await settle();
    const child = engine.world.children[0];
    const reading = (progress: number) => Buffer.from(`{"event":"project_recovery","phase":"reading","progress":${progress}}\n`);
    for (let at = 1; at <= 6; at += 1) {
      await vi.advanceTimersByTimeAsync(5_000);
      child.stderr.emit('data', reading(at * 1000));
    }
    expect(engine.kill).not.toHaveBeenCalled();
    // A read that hangs: the engine is alive and says so, but its count does not grow.
    for (let at = 0; at < 3; at += 1) {
      await vi.advanceTimersByTimeAsync(5_000);
      child.stderr.emit('data', reading(6000));
      child.stderr.emit('data', Buffer.from('{"event":"project_recovery","phase":"reading"}\n'));
    }
    expect(engine.kill).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(5_001);
    await refused;
    expect(engine.kill).toHaveBeenCalledOnce();
  });

  it('waits for a recovery that keeps making progress ten minutes at most', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const engine = engineHarness({ starts: ['silent'] });
    const opening = engine.open();
    const refused = expect(opening).rejects.toThrow('did not say where it listens within 600 seconds');
    await settle();
    const child = engine.world.children[0];
    for (let at = 1; at < 120; at += 1) {
      await vi.advanceTimersByTimeAsync(5_000);
      child.stderr.emit('data', Buffer.from(`{"event":"project_recovery","phase":"reading","progress":${at}}\n`));
    }
    expect(engine.kill).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(5_000);
    await refused;
    expect(engine.kill).toHaveBeenCalledOnce();
  });
  it('starts it for the project, with a window, and reaches it where its first line says it listens', async () => {
    const engine = engineHarness();
    const session = await engine.open();
    const [child] = engine.world.children;
    expect(engine.spawn).toHaveBeenCalledOnce();
    expect(child.program).toBe(PROGRAM);
    // Without --headless: the engine is the application's, and ends when its stdin is closed.
    expect(child.args).toEqual(['--project', PROJECT]);
    expect(child.options).toEqual({
      cwd: path.dirname(PROGRAM), env: engine.env, windowsHide: true, detached: false, stdio: ['pipe', 'pipe', 'pipe'],
    });
    expect(child.stdin.end).not.toHaveBeenCalled();
    expect(session.owned).toBe(true);
    expect(session.pid).toBe(child.pid);
    expect(session.address).toBe(PIPE_A);
    expect(session.hello).toMatchObject({ protocol: 2, revision: 0, project: PROJECT });
    expect(engine.world.net.connect.mock.calls).toEqual([[PIPE_A], [PIPE_A]]);
    for (const socket of engine.reached()) expect(socket.written).toEqual([{ jsonrpc: '2.0', id: 1, method: 'hello', params: { client: 'desktop', protocol: 2 } }]);
  });

  it('appends what the engine logs to its log as it comes, and never leaves it unread', async () => {
    const engine = engineHarness();
    await engine.open();
    expect(engine.fs.mkdirSync).toHaveBeenCalledWith(path.dirname(LOG), { recursive: true });
    expect(engine.logs).toHaveLength(1);
    expect(engine.logs[0]).toMatchObject({ file: LOG, options: { flags: 'a' } });
    const [child] = engine.world.children;
    const [{ stream }] = engine.logs;
    expect(stream.write).toHaveBeenCalledWith(Buffer.from('{"event": "proxy_ffmpeg", "path": null}\n', 'utf8'));
    // A log that fails is let go of, and what the engine writes is still read.
    stream.emit('error', new Error('ENOSPC'));
    child.stderr.emit('data', Buffer.from('{"event": "view_ready"}\n', 'utf8'));
    expect(stream.write).toHaveBeenCalledOnce();
    expect(child.stderr.listenerCount('data')).toBe(1);
    // What it writes on stdout after its first line, which is nothing, would not hold it up either.
    expect(child.stdout.listenerCount('data')).toBe(1);
  });

  it('refuses a first line that is not of this protocol, or names no address of an engine, and ends that engine', async () => {
    for (const first of [
      'not json', '{"listening": "\\\\\\\\.\\\\pipe\\\\clavilux-engine-0123456789abcdef", "pid": 5, "protocol": 1}',
      '{"listening": "\\\\\\\\.\\\\pipe\\\\somebody-else", "pid": 5, "protocol": 2}',
      '{"listening": "\\\\\\\\server\\\\pipe\\\\clavilux-engine-0123456789abcdef", "pid": 5, "protocol": 2}',
    ]) {
      const engine = engineHarness({ starts: [{ first }] });
      await expect(engine.open()).rejects.toThrow('did not say where it listens in protocol 2');
      expect(engine.kill).toHaveBeenCalledWith(engine.world.children[0]);
      expect(engine.world.net.connect).not.toHaveBeenCalled();
    }
  });

  it('gives an engine 20 seconds to say where it listens', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const engine = engineHarness({ starts: ['silent'] });
    const opening = engine.open();
    const failed = expect(opening).rejects.toThrow('did not say where it listens within 20 seconds');
    await vi.advanceTimersByTimeAsync(19_999);
    expect(engine.kill).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    await failed;
    expect(engine.kill).toHaveBeenCalledWith(engine.world.children[0]);
  });

  it('says what the engine said where it could not start, and does not try again', async () => {
    const engine = engineHarness({ starts: [{ error: 'the address is held by another program' }] });
    await expect(engine.open()).rejects.toThrow('the address is held by another program');
    expect(engine.spawn).toHaveBeenCalledOnce();
  });

  it('says how an engine ended that ended before it listened, and names the libraries that it misses', async () => {
    const ended = engineHarness({ starts: [{ exit: 1, stderr: '{"event": "kicked"}' }] });
    await expect(ended.open()).rejects.toThrow(`The engine program ${PROGRAM} ended with exit code 1 before it listened.`);
    const missing = engineHarness({ starts: [{ exit: 0xC0000135 }] });
    await expect(missing.open()).rejects.toThrow(/exit code 0xC0000135 .*avcodec, avformat, avutil, swscale/);
  });

  it('says by what signal an engine was ended before it listened, and names the library that the loader of macOS could not load', async () => {
    // What dyld writes before it ends a program that misses a library: the program has no exit code then.
    const stderr = [
      'dyld[612]: Library not loaded: @loader_path/libavcodec.63.dylib',
      '  Referenced from: <0D1A2B3C-4D5E-6F70-8192-A3B4C5D6E7F8> /Applications/Clavilux.app/Contents/Resources/engine/clavilux-engine',
      "  Reason: tried: '/Applications/Clavilux.app/Contents/Resources/engine/libavcodec.63.dylib' (no such file)",
    ].join('\n');
    const missing = engineHarness({ platform: 'darwin', env: {}, starts: [{ exit: null, signal: 'SIGABRT', stderr }] });
    await expect(missing.open()).rejects.toThrow(
      `The engine program ${PROGRAM} was ended by the signal SIGABRT before it listened: the library @loader_path/libavcodec.63.dylib that it was linked with could not be loaded.`,
    );
    // A build for development names the libraries of its FFmpeg by their whole paths, which may hold blanks.
    const built = '/Users/me/My Projects/agent-harness/.deps/ffmpeg-9.0-lgpl/lib/libavcodec.62.dylib';
    const developed = engineHarness({ platform: 'darwin', env: {}, starts: [{ exit: null, signal: 'SIGABRT', stderr: [
      `dyld[613]: Library not loaded: ${built}`,
      '  Referenced from: <0D1A2B3C-4D5E-6F70-8192-A3B4C5D6E7F8> /Users/me/My Projects/agent-harness/engine/target/debug/clavilux-engine',
      `  Reason: tried: '${built}' (no such file)`,
    ].join('\n') }] });
    await expect(developed.open()).rejects.toThrow(
      `The engine program ${PROGRAM} was ended by the signal SIGABRT before it listened: the library ${built} that it was linked with could not be loaded.`,
    );
    const killed = engineHarness({ platform: 'darwin', env: {}, starts: [{ exit: null, signal: 'SIGKILL', stderr: '{"event": "kicked"}' }] });
    await expect(killed.open()).rejects.toThrow(`The engine program ${PROGRAM} was ended by the signal SIGKILL before it listened.`);
    expect(killed.spawn).toHaveBeenCalledOnce();
  });

  it('reaches the engine that has the project open where it said it listens', async () => {
    const engine = engineHarness({ starts: [{ held: PIPE_B }] });
    const agents = engine.world.serve(PIPE_B, PROJECT, 31);
    const session = await engine.open();
    expect(session.owned).toBe(false);
    expect(session.pid).toBe(31);
    expect(engine.world.net.connect.mock.calls).toEqual([[PIPE_B], [PIPE_B]]);
    expect(agents.clients.size).toBe(2);
    // Closing it lets go of the connections, and of nothing else: that engine is its agent's.
    await session.close();
    await settle();
    expect(agents.sockets.every(socket => socket.destroyed)).toBe(true);
    expect(engine.events).toEqual([{ kind: 'exited', expected: true, code: null, signal: null }]);
  });

  it('never opens an address that is not an engine\'s, and looks in engine.lock instead', async () => {
    for (const address of ['\\\\server\\pipe\\clavilux-engine-0123456789abcdef', '\\\\.\\pipe\\clavilux-engine-0123456789ABCDEF', 'C:\\x', 7, null]) {
      const engine = engineHarness({ starts: [{ held: address }] });
      engine.world.serve(PIPE_B, PROJECT, 31);
      engine.lock(PIPE_B);
      await expect(engine.open()).resolves.toMatchObject({ owned: false, address: PIPE_B });
      expect(engine.world.net.connect.mock.calls).toEqual([[PIPE_B], [PIPE_B]]);
    }
  });

  it('reads engine.lock again a moment later where the engine that held the project does not answer', async () => {
    const engine = engineHarness({ starts: [{ held: PIPE_A }] });
    // The engine at PIPE_A has just ended; the one that took the project after it listens at PIPE_B.
    engine.world.serve(PIPE_B, PROJECT, 32);
    engine.lock(PIPE_B);
    const began = Date.now();
    await expect(engine.open()).resolves.toMatchObject({ owned: false, pid: 32 });
    expect(Date.now() - began).toBeGreaterThanOrEqual(45);
    expect(engine.world.net.connect.mock.calls.map(([address]) => address)).toEqual([PIPE_A, PIPE_B, PIPE_B]);
  });

  it('starts it again where neither answers, for 10 seconds', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const engine = engineHarness({ starts: [{ contended: true }, ...Array.from({ length: 400 }, () => ({ held: PIPE_B }))] });
    engine.lock('\\\\other\\pipe\\clavilux-engine-0123456789abcdef');
    const opening = engine.open();
    const failed = expect(opening).rejects.toThrow(`No engine for the project ${PROJECT} could be reached: the engine that has it open did not answer.`);
    await vi.advanceTimersByTimeAsync(9_000);
    const started = engine.spawn.mock.calls.length;
    expect(started).toBeGreaterThan(40);
    await vi.advanceTimersByTimeAsync(1_300);
    await failed;
    expect(engine.spawn.mock.calls.length).toBeLessThan(started + 15);
    vi.useRealTimers();
    // An engine that was still starting is found once it has.
    const later = engineHarness({ starts: [{ contended: true }] });
    later.world.serve(PIPE_A, PROJECT);
    later.lock(PIPE_A);
    await expect(later.open()).resolves.toMatchObject({ owned: false });
  });

  it('refuses an engine that has another project open', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const engine = engineHarness({ starts: Array.from({ length: 400 }, () => ({ held: PIPE_B })) });
    engine.world.serve(PIPE_B, path.resolve('/another/.clavilux/studio'));
    const failed = expect(engine.open()).rejects.toThrow('has another project open');
    await vi.advanceTimersByTimeAsync(10_500);
    await failed;
  });

  it('refuses an engine that it started that is older than the application, with both versions, and ends it', async () => {
    for (const features of [undefined, 0, '1']) {
      const engine = engineHarness();
      // One built before 0.2.0 tells no features at all.
      engine.world.version = '0.1.0';
      engine.world.features = features;
      const told = features === undefined ? 'features 0' : `features ${JSON.stringify(features)}`;
      await expect(engine.open()).rejects.toThrow(
        `The engine 0.1.0 is older than this application 0.2.0 (it tells ${told}, and the application needs ${engine.module.FEATURES}). `
        + 'Update the engine with the application, or build engine/ of the repository again.',
      );
      expect(engine.world.children[0].stdin.end).toHaveBeenCalledOnce();
      expect(engine.spawn).toHaveBeenCalledOnce();
    }
    // A newer one than it needs is used.
    const newer = engineHarness();
    newer.world.features = 2;
    await expect(newer.open()).resolves.toMatchObject({ owned: true });
  });

  it('refuses at once an older engine that holds the project, and has an older headless one yield it all the same', async () => {
    const engine = engineHarness({ starts: [{ held: PIPE_B }] });
    engine.world.serve(PIPE_B, PROJECT, 31).features = undefined;
    const began = Date.now();
    await expect(engine.open()).rejects.toThrow('is older than this application 0.2.0 (it tells features 0');
    // Not tried again for ten seconds: an older program does not become newer.
    expect(Date.now() - began).toBeLessThan(1_000);
    expect(engine.spawn).toHaveBeenCalledOnce();
    const agents = engineHarness({ starts: [{ held: PIPE_B }] });
    const old = agents.world.headless(PIPE_B, PROJECT, 31, agents.running);
    old.features = undefined;
    const session = await agents.open();
    expect(old.sockets[0].methods()).toEqual(['hello', 'engine.yield']);
    expect(session.owned).toBe(true);
  });

  it('on macOS takes the project that an engine names as the disk keeps it for the one that it was asked for in other letters', async () => {
    const SOCKET = '/tmp/clavilux-1000/0123456789abcdef.sock';
    // The folder is Café on the disk, its é one letter; it was asked for as café, an e with an accent after it.
    const DISK = path.resolve('/Films/Caf\u00e9/.clavilux/studio');
    const ASKED = path.resolve('/films/cafe\u0301/.clavilux/studio');
    const engine = engineHarness({ platform: 'darwin', env: {}, starts: [{ held: SOCKET }] });
    engine.fs.realpathSync.native.mockImplementation((folder: string) => (path.resolve(folder) === ASKED ? DISK : path.resolve(folder)));
    engine.socketAt(SOCKET);
    engine.world.serve(SOCKET, DISK, 31);
    const session = await engine.module.openEngine({ program: PROGRAM, project: ASKED, env: {}, logFile: LOG, kill: engine.kill, onEvent: () => {} });
    expect(session).toMatchObject({ owned: false, address: SOCKET, pid: 31 });
    await session.close();
    // And an engine that has another project open is refused there as well.
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const other = engineHarness({ platform: 'darwin', env: {}, starts: Array.from({ length: 400 }, () => ({ held: SOCKET })) });
    other.socketAt(SOCKET);
    other.world.serve(SOCKET, path.resolve('/another/.clavilux/studio'));
    const failed = expect(other.open()).rejects.toThrow('has another project open');
    await vi.advanceTimersByTimeAsync(10_500);
    await failed;
  });

  it('reaches on macOS an engine that makes its sockets elsewhere than the one that it starts would, as one that cron started does', async () => {
    // The engine that the desktop starts is given the TMPDIR of the session of macOS; one that cron or `env -i` started has
    // none, and makes its sockets in /tmp.
    const AGENTS = '/tmp/clavilux-501/fedcba9876543210.sock';
    const env = { TMPDIR: '/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T/' };
    const engine = engineHarness({ platform: 'darwin', uid: 501, env, starts: [{ held: AGENTS }] });
    engine.socketAt(AGENTS);
    engine.world.serve(AGENTS, PROJECT, 31);
    await expect(engine.open()).resolves.toMatchObject({ owned: false, address: AGENTS, pid: 31 });
    expect(engine.world.net.connect.mock.calls).toEqual([[AGENTS], [AGENTS]]);
    expect(engine.spawn).toHaveBeenCalledOnce();
    expect(engine.spawn.mock.calls[0][2]).toMatchObject({ env });
  });

  it('has a headless engine that holds the project yield it, waits until it has ended, and starts its own', async () => {
    const engine = engineHarness({ starts: [{ held: PIPE_B }] });
    const agents = engine.world.headless(PIPE_B, PROJECT, 31, engine.running);
    const session = await engine.open();
    expect(agents.sockets[0].methods()).toEqual(['hello', 'engine.yield']);
    expect(engine.events[0]).toEqual({ kind: 'taking-over', pid: 31 });
    // Its own, with a window, started once that one was gone.
    expect(session.owned).toBe(true);
    expect(session.address).toBe(PIPE_A);
    expect(engine.spawn).toHaveBeenCalledTimes(2);
    expect(engine.running.has(31)).toBe(false);
  });

  it('waits ten seconds at most for a headless engine to end, and asks once', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const engine = engineHarness({ starts: [{ held: PIPE_B }, { held: PIPE_B }] });
    const agents = engine.world.headless(PIPE_B, PROJECT, 31, engine.running);
    // It answers, and does not end.
    agents.answers.set('engine.yield', () => ({ result: {} }));
    const opening = engine.open();
    await vi.advanceTimersByTimeAsync(9_900);
    expect(engine.spawn).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(300);
    const session = await opening;
    // Then it is reached as it is, without a view.
    expect(session.owned).toBe(false);
    expect(engine.spawn).toHaveBeenCalledTimes(2);
    expect(agents.sockets.flatMap(socket => socket.methods()).filter(method => method === 'engine.yield')).toHaveLength(1);
  });

  it('reaches an engine that does not yield as it is', async () => {
    const engine = engineHarness({ starts: [{ held: PIPE_B }] });
    const agents = engine.world.headless(PIPE_B, PROJECT, 31, engine.running);
    agents.answers.set('engine.yield', () => ({ error: { code: -32601, message: 'no such method' } }));
    const session = await engine.open();
    expect(session.owned).toBe(false);
    expect(session.hello.headless).toBe(true);
    expect(engine.spawn).toHaveBeenCalledOnce();
  });

  it('takes on Unix a socket of the engine\'s name in any directory that an engine of this user makes them in, and no other', () => {
    const { module, disk } = engineHarness({ uid: 501 });
    const at = (address: unknown) => module.engineAt(address, { platform: 'linux', uid: 501 });
    // Where engines that were started with other environments make their sockets: without TMPDIR, with one, and with
    // XDG_RUNTIME_DIR. Each of those directories is this user's, and no other user may open it.
    const made = ['/tmp/clavilux-501', '/var/folders/x/T/clavilux-501', '/run/user/501/clavilux'];
    for (const directory of made) disk.set(directory, entry('directory', 501, 0o700));
    for (const directory of made) {
      const address = `${directory}/0123456789abcdef.sock`;
      disk.set(address, entry('socket', 501, 0o755));
      expect(at(address), address).toBe(true);
    }
    // Directories of other names are not looked at, nor are sockets of other names, or addresses that are not whole.
    for (const directory of ['/tmp/clavilux-502', '/tmp/sockets', '/tmp/clavilux-501/sub']) disk.set(directory, entry('directory', 501, 0o700));
    for (const address of [
      '/tmp/clavilux-502/0123456789abcdef.sock', '/tmp/sockets/0123456789abcdef.sock', '/tmp/clavilux-501/sub/0123456789abcdef.sock',
      '/tmp/clavilux-501/0123456789ABCDEF.sock', '/tmp/clavilux-501/0123456789abcdef', 'tmp/clavilux-501/0123456789abcdef.sock',
      'clavilux-501/0123456789abcdef.sock', PIPE_A, 7, null,
    ]) {
      expect(at(address), String(address)).toBe(false);
    }
    // And on Windows a pipe of this machine of the engine's name, and nothing else.
    expect(module.engineAt(PIPE_A, { platform: 'win32', uid: 0 })).toBe(true);
    expect(module.engineAt('/tmp/clavilux-501/0123456789abcdef.sock', { platform: 'win32', uid: 0 })).toBe(false);
  });

  it('takes the addresses of an engine of Columbina, which named its pipe and its sockets by the old name', () => {
    const { module, disk } = engineHarness({ uid: 501 });
    const at = (address: unknown) => module.engineAt(address, { platform: 'linux', uid: 501 });
    for (const directory of ['/tmp/columbina-501', '/run/user/501/columbina', '/tmp/columbina-502']) {
      disk.set(directory, entry('directory', 501, 0o700));
      disk.set(`${directory}/0123456789abcdef.sock`, entry('socket', 501, 0o755));
    }
    expect(at('/tmp/columbina-501/0123456789abcdef.sock')).toBe(true);
    expect(at('/run/user/501/columbina/0123456789abcdef.sock')).toBe(true);
    // That of another user is not this user's, under the old name as under the new.
    expect(at('/tmp/columbina-502/0123456789abcdef.sock')).toBe(false);
    expect(module.engineAt('\\\\.\\pipe\\columbina-engine-0123456789abcdef', { platform: 'win32', uid: 0 })).toBe(true);
    expect(module.engineAt('\\\\server\\pipe\\columbina-engine-0123456789abcdef', { platform: 'win32', uid: 0 })).toBe(false);
    expect(module.engineAt('\\\\.\\pipe\\other-engine-0123456789abcdef', { platform: 'win32', uid: 0 })).toBe(false);
  });

  it('refuses on Unix a directory of sockets that is a link, that the group or others may open, or that is another user\'s', () => {
    const { module, disk } = engineHarness({ uid: 501 });
    const SOCKET = '/tmp/clavilux-501/0123456789abcdef.sock';
    const at = () => module.engineAt(SOCKET, { platform: 'darwin', uid: 501 });
    disk.set(SOCKET, entry('socket', 501, 0o755));
    disk.set('/tmp/clavilux-501', entry('directory', 501, 0o700));
    expect(at()).toBe(true);
    // Another user may make a directory of that name in /tmp, or a link of it to a directory of theirs, before this user's
    // engine makes its own: a link is not followed, whoever made it and however it may be opened.
    for (const found of [
      entry('link', 501, 0o700), entry('link', 502, 0o755), entry('directory', 501, 0o755), entry('directory', 501, 0o750),
      entry('directory', 501, 0o701), entry('directory', 502, 0o700), entry('directory', 0, 0o700), entry('file', 501, 0o600),
      { error: 'EACCES' }, { error: 'ELOOP' },
    ]) {
      disk.set('/tmp/clavilux-501', found);
      expect(at(), JSON.stringify(found)).toBe(false);
    }
    disk.delete('/tmp/clavilux-501');
    expect(at()).toBe(false);
    // Nor is a link followed where a slash comes after the name of the directory twice or more: `dirname` then gives a path that
    // ends with a slash, which names what a link there leads to. Here that is a directory of this user's that no other user may
    // open, with a socket of this user's in it.
    disk.set('/Users/me/sockets', entry('directory', 501, 0o700));
    disk.set('/Users/me/sockets/0123456789abcdef.sock', entry('socket', 501, 0o755));
    disk.set('/tmp/clavilux-501', link(502, '/Users/me/sockets'));
    for (const address of ['/tmp/clavilux-501//0123456789abcdef.sock', '/tmp/clavilux-501///0123456789abcdef.sock']) {
      expect(module.engineAt(address, { platform: 'darwin', uid: 501 }), address).toBe(false);
    }
    // Where the directory is no link, such an address leads where the plain one does, and is taken as it is.
    disk.set('/tmp/clavilux-501', entry('directory', 501, 0o700));
    expect(module.engineAt('/tmp/clavilux-501//0123456789abcdef.sock', { platform: 'darwin', uid: 501 })).toBe(true);
  });

  it('takes on Unix an address where there is a socket of this user\'s or nothing yet, and refuses one where anything else is', () => {
    const { module, disk } = engineHarness({ uid: 501 });
    const SOCKET = '/tmp/clavilux-501/0123456789abcdef.sock';
    const at = () => module.engineAt(SOCKET, { platform: 'darwin', uid: 501 });
    disk.set('/tmp/clavilux-501', entry('directory', 501, 0o700));
    // engine.lock may name an address at which nobody listens yet.
    expect(at()).toBe(true);
    disk.set(SOCKET, entry('socket', 501, 0o755));
    expect(at()).toBe(true);
    for (const found of [
      entry('link', 501, 0o700), entry('file', 501, 0o600), entry('directory', 501, 0o700), entry('socket', 502, 0o777),
      entry('socket', 0, 0o755), { error: 'EACCES' }, { error: 'ENOTDIR' },
    ]) {
      disk.set(SOCKET, found);
      expect(at(), JSON.stringify(found)).toBe(false);
    }
    // Nor is a link taken where the address ends with a slash, which names what the link leads to: here nothing yet.
    disk.set(SOCKET, link(502, '/tmp/elsewhere.sock'));
    expect(module.engineAt(`${SOCKET}/`, { platform: 'darwin', uid: 501 })).toBe(false);
  });
});

describe('a session with the engine', () => {
  it('asks on the main connection, and on one of its own for the view', async () => {
    const engine = engineHarness();
    const session = await engine.open();
    const [main, view] = engine.reached();
    const server = engine.world.servers.get(PIPE_A)!;
    server.answers.set('project.get', () => ({ result: { revision: 0, next_id: 1, project: { schema: 6, groups: [], bins: [], next_id: 1, media: [], timelines: [] } } }));
    server.answers.set('view.attach', () => 'hold');
    const attaching = session.view('view.attach', { monitor: 'source', parent: '1', x: 0, y: 0, width: 1, height: 1 });
    // The main connection answers while the view is being made.
    await expect(session.call('project.get')).resolves.toMatchObject({ revision: 0 });
    expect(main.methods()).toEqual(['hello', 'project.get']);
    expect(view.methods()).toEqual(['hello', 'view.attach']);
    // A method that takes nothing is sent without params.
    expect(main.written.at(-1)).toEqual({ jsonrpc: '2.0', id: 2, method: 'project.get' });
    server.answerHeld('view.attach', { result: { adapter: 'A', backend: 'Dx12' } });
    await expect(attaching).resolves.toEqual({ adapter: 'A', backend: 'Dx12' });
  });

  it('gives an error of the engine with its code and data, and the connection goes on', async () => {
    const engine = engineHarness();
    const session = await engine.open();
    engine.world.servers.get(PIPE_A)!.answers.set('transport.play', () => ({ error: { code: -32004, message: 'no media is loaded', data: { reason: 'not_loaded' } } }));
    await expect(session.call('transport.play', { speed: 1 })).rejects.toMatchObject({ message: 'no media is loaded', code: -32004, data: { reason: 'not_loaded' } });
    await expect(session.call('transport.state')).resolves.toEqual({});
  });

  it('matches each answer to its request, an answer with no id to the first that waits, and lines that come in pieces', async () => {
    const engine = engineHarness();
    const session = await engine.open();
    const [main] = engine.reached();
    const server = engine.world.servers.get(PIPE_A)!;
    server.answers.set('transport.seek', () => 'hold');
    server.answers.set('transport.step', () => 'hold');
    const seeking = session.call('transport.seek', { frame: 1 });
    const stepping = session.call('transport.step', { frames: 1 });
    main.emit('data', Buffer.from('{"jsonrpc":"2.0","id":3,"result":{"st', 'utf8'));
    main.emit('data', Buffer.from('epped":true}}\r\n\n{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"request line exceeds 16 MiB"}}\n', 'utf8'));
    await expect(stepping).resolves.toEqual({ stepped: true });
    await expect(seeking).rejects.toMatchObject({ code: -32600 });
  });

  it('refuses a request longer than the engine takes before it is sent', async () => {
    const engine = engineHarness();
    const session = await engine.open();
    const [main] = engine.reached();
    await expect(session.call('transaction.apply', { ops: [{ op: 'add_media', name: 'x'.repeat(16 * 1024 * 1024) }] }))
      .rejects.toMatchObject({ code: -32600 });
    expect(main.methods()).toEqual(['hello']);
  });

  it('hands on what the engine tells, in the order it came, once though both connections hear it', async () => {
    const engine = engineHarness();
    const session = await engine.open();
    const server = engine.world.servers.get(PIPE_A)!;
    server.answers.set('transaction.apply', () => {
      // A client is told of its own change before it is answered.
      server.notify('project.changed', { revision: 1, by: 'desktop', made_by: 'desktop', done: [], next_id: 2 });
      return { result: { revision: 1, done: [], next_id: 2, names: {} } };
    });
    server.notify('transport.state', { media: null, frame: null });
    const applying = session.call('transaction.apply', { ops: [] });
    server.notify('media.proxy', { media: 'm1', state: 'queued' });
    await applying;
    expect(engine.events).toEqual([
      { kind: 'notification', method: 'transport.state', params: { media: null, frame: null } },
      { kind: 'notification', method: 'project.changed', params: { revision: 1, by: 'desktop', made_by: 'desktop', done: [], next_id: 2 } },
      { kind: 'notification', method: 'media.proxy', params: { media: 'm1', state: 'queued' } },
    ]);
  });

  it('is gone when its engine ends, and says how, once; whatever waits is refused', async () => {
    const engine = engineHarness();
    const session = await engine.open();
    engine.world.servers.get(PIPE_A)!.answers.set('project.get', () => 'hold');
    const asking = session.call('project.get');
    engine.world.children[0].end(1);
    await expect(asking).rejects.toThrow('The connection to the engine was closed.');
    await settle();
    expect(engine.events).toEqual([{ kind: 'exited', expected: false, code: 1, signal: null }]);
    expect(session.alive).toBe(false);
    await expect(session.call('project.get')).rejects.toThrow('closed');
  });

  it('ends the engine that it started when a connection to it is lost', async () => {
    const engine = engineHarness();
    await engine.open();
    // The engine closes a connection that does not read; the session ends rather than be left half.
    engine.reached()[1].destroy();
    await settle();
    expect(engine.world.children[0].stdin.end).toHaveBeenCalledOnce();
    expect(engine.events).toEqual([{ kind: 'exited', expected: false, code: 0, signal: null }]);
  });

  it('closes the connections and the stdin of its engine, and kills it where it has not ended 5 seconds later', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const engine = engineHarness();
    const opening = engine.open();
    await vi.advanceTimersByTimeAsync(1);
    const session = await opening;
    const [child] = engine.world.children;
    child.stubborn = true;
    const closing = session.close();
    await vi.advanceTimersByTimeAsync(1);
    expect(engine.reached().every(socket => socket.destroyed)).toBe(true);
    expect(child.stdin.end).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(4_998);
    expect(engine.kill).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(2);
    expect(engine.kill).toHaveBeenCalledWith(child);
    await closing;
    expect(engine.events).toEqual([{ kind: 'exited', expected: true, code: 1, signal: null }]);
    // Closed twice is closed once.
    await session.close();
    expect(engine.events).toHaveLength(1);
  });

  it('ends the session where a line from the engine cannot be held as a string', async () => {
    // A decoder that fails as V8 does with a string longer than it holds.
    class Overlong extends StringDecoder {
      write(chunk: Buffer) {
        if (chunk.toString('utf8') === 'TOO LONG') throw new RangeError('Invalid string length');
        return super.write(chunk);
      }
    }
    const engine = engineHarness({ decoder: Overlong as unknown as typeof StringDecoder });
    const session = await engine.open();
    engine.world.servers.get(PIPE_A)!.answers.set('project.get', () => 'hold');
    const asking = session.call('project.get');
    engine.reached()[0].emit('data', Buffer.from('TOO LONG', 'utf8'));
    await expect(asking).rejects.toThrow('A line from the engine could not be read: Invalid string length');
    await settle();
    expect(engine.events.at(-1)).toMatchObject({ kind: 'exited', expected: false });
    expect(engine.world.children[0].stdin.end).toHaveBeenCalled();
  });

  it('lets go of everything at once where the application ends', async () => {
    const engine = engineHarness();
    const session = await engine.open();
    session.abandon();
    expect(engine.world.children[0].stdin.end).toHaveBeenCalled();
    expect(engine.reached().every(socket => socket.destroyed)).toBe(true);
  });
});
