import { createHash } from 'node:crypto';
import { EventEmitter } from 'node:events';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { Readable, Writable } from 'node:stream';
import { StringDecoder } from 'node:string_decoder';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { runInContext, runInNewContext } from 'node:vm';
import { describe, expect, it, vi } from 'vitest';
import { languages } from '../src/app/locale';
import { expectRendererRequest } from './rendererRequests';
import { languageFor } from '../src/i18n';
import { themes } from '../src/themes';
import { blockOf, themeColour } from './stylesheet';
// The parts of the pets that only look at what they are given are the shell's own here.
import realPets from '../electron/pets.cjs';
// The voice is the shell's own part too: it is handed the spawn of the tests, and reads nothing itself.
import realVoice from '../electron/voice.cjs';
import { EngineWorld, loadEngine } from './engineFakes';

const mainPath = fileURLToPath(new URL('../electron/main.cjs', import.meta.url));
const source = readFileSync(mainPath, 'utf8');
// The themes of the user's own are the shell's own part here, over files that the tests hold.
const themesPath = fileURLToPath(new URL('../electron/themes.cjs', import.meta.url));
const themesSource = readFileSync(themesPath, 'utf8');
const themesFolder = path.resolve('/clavilux-test/userData/themes');
// The downloads of the AI models are the shell's own part too, over a disk and a network that the tests hold.
const modelsPath = fileURLToPath(new URL('../electron/models.cjs', import.meta.url));
const modelsSource = readFileSync(modelsPath, 'utf8');

const preferencesFile = path.resolve('/clavilux-test/userData/preferences.json');
const logFile = path.resolve('/clavilux-test/logs/clavilux-service.log');

const keyPage = pathToFileURL(path.resolve(path.dirname(mainPath), '../dist/key.html')).href;
const python = path.resolve('/tools/python.exe');

/** What a made-up run of `clavilux setup` writes to its standard output, and how it ends. */
interface SetupRun {
  out: string;
  code: number;
}

/** The system that the shell runs on, and whether it runs as a package or from the checkout. */
interface System {
  platform?: 'win32' | 'darwin' | 'linux';
  packaged?: boolean;
  /** The version of the application, 0.1.2 unless it is named. */
  version?: string;
  /** What the login shell of the user writes when it is asked for its PATH. Null is a shell that never ends. */
  loginShell?: string | null;
  /** Whether no other application of Clavilux runs, which it does not unless that is said. */
  alone?: boolean;
  /** The language of the system, English unless it is named. */
  locale?: string;
  /** What the application was started with besides its program. */
  argv?: string[];
  /** On macOS, what the system says of the login item once it is on: enabled, unless it waits for the user to allow it. */
  loginStatus?: 'enabled' | 'requires-approval';
  /** On macOS, whether the system opened the application at login. */
  openedAtLogin?: boolean;
  /**
   * What happens to the application after its script ran and before it is ready, such as a second start. It is given the
   * application, and a way to run code in the scope of the shell, where a test can change what the script holds.
   */
  beforeReady?: (app: EventEmitter, inShell: (code: string) => unknown) => void;
  /** The files in the folder of the themes when the shell starts, by their names, and what they hold. */
  themes?: Record<string, string>;
  /** Modules beside those of the shell, by the names that it requires them by, such as the host of the view on macOS. */
  modules?: Record<string, unknown>;
  /** The folders of the system by their names (`appData`, `userData`, `home`, ...), where a test names them. */
  paths?: Record<string, string>;
  /** The paths that are not there when the shell starts, such as the folders of the new name that Columbina left none of. */
  gone?: string[];
  /** The folders that cannot be renamed, as one that Windows holds open. */
  stuck?: string[];
  /** Where the links lead that a folder of Chromium holds, by their paths, such as `SingletonLock`. */
  links?: Record<string, string>;
  /** On Windows, the items that start with the system beside that of Clavilux, as the system lists them. */
  launchItems?: { name: string; path: string; args: string[]; enabled: boolean }[];
}

/** The made-up program of the scripts that oldnames.cjs is, over the disk of a test. */
const oldNamesPath = fileURLToPath(new URL('../electron/oldnames.cjs', import.meta.url));
const oldNamesSource = readFileSync(oldNamesPath, 'utf8');

/** What a login shell writes by itself, before it says its PATH. */
const SAID_PATH = 'Last login: Thu Oct 15 on ttys000\n_CLAVILUX_PATH_/opt/homebrew/bin:/usr/bin:/bin_CLAVILUX_PATH_';

/** Where a package keeps what it brings beside the application, such as its Python. */
const resources = path.resolve('/clavilux-test/resources');

/** Let what the shell has to do next come about. */
const settled = () => new Promise(resolve => setTimeout(resolve, 0));
/** End a run of the setup program that waits, with this document as its answer. */
function answer(run: { child: any }, document: unknown) {
  run.child.stdout.emit('data', Buffer.from(`${JSON.stringify(document)}\n`, 'utf8'));
  run.child.exitCode = 0;
  run.child.emit('close', 0, null);
}

/**
 * The shell, with everything around it made up.
 *
 * Args:
 *   kept: What the file of preferences holds when the shell starts, as text. Without it there is no such file.
 *   env: The environment of the shell. Without the variable that names the service, the shell replays
 *     in development and runs the Python of the package in a package.
 *   system: The system, Windows unless it is named, and whether the shell is a package, which it is not
 *     unless that is said.
 */
/**
 * The page of the main window loaded again, as Electron tells it: the navigation starts, and
 * another page is loaded (`did-navigate`, which is not told of a navigation that was stopped).
 */
function loadedAgain(shell: { window: { webContents: { emit(event: string, ...args: unknown[]): unknown } } }): void {
  shell.window.webContents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false });
  shell.window.webContents.emit('did-navigate', {}, 'file:///index.html', -1, '');
}

async function shellHarness(kept?: string, env: Record<string, string> = {}, system: System = {}) {
  const platform = system.platform ?? 'win32';
  const handlers = new Map<string, (...args: any[]) => any>();
  // The files that the shell reads and writes whole, by their paths.
  const files = new Map<string, string>();
  if (kept !== undefined) files.set(preferencesFile, kept);
  // The folders that are not there any more.
  const gone = new Set<string>((system.gone ?? []).map(each => path.resolve(each)));
  const missing = (file: string) => Object.assign(new Error(`ENOENT: ${file}`), { code: 'ENOENT' });
  // The files that are not there, beside the folders that are gone. Every other file is.
  const absent = new Set<string>();
  // The files that lie where a folder is looked for. By every other path that is not gone, a folder is there.
  const plainFiles = new Set<string>();
  // Where the links lead, by their paths. No other path is one.
  const leads = new Map<string, string>();
  // What a folder lists, by its path, where a test says; any other lists nothing.
  const listed = new Map<string, string[]>();
  // Whether the application starts with the system, as the system keeps it.
  const loginItem = { openAtLogin: false };
  const placed = new Map<string, string>();
  const others = [...(system.launchItems ?? [])];
  const app = Object.assign(new EventEmitter(), {
    requestSingleInstanceLock: vi.fn(() => system.alone ?? true),
    getLocale: vi.fn(() => system.locale ?? 'en-US'),
    // An item of another name is that of another program, which is only ever taken off.
    setLoginItemSettings: vi.fn((settings: { openAtLogin: boolean; name?: string }) => {
      if (settings.name === undefined) loginItem.openAtLogin = settings.openAtLogin;
      else if (!settings.openAtLogin) others.splice(0, others.length, ...others.filter(item => item.name !== settings.name));
    }),
    // As macOS 13 says it: an item that waits for approval does not open at login yet.
    getLoginItemSettings: vi.fn((_asked?: unknown) => {
      const status = loginItem.openAtLogin ? system.loginStatus ?? 'enabled' : 'not-registered';
      return { openAtLogin: status === 'enabled', status, wasOpenedAtLogin: system.openedAtLogin === true, launchItems: [...others] };
    }),
    // The name of the application, that of Electron until the shell gives it its own (`app.setName`).
    name: 'Electron',
    setName: vi.fn((name: string) => { app.name = name; }), setAppUserModelId: vi.fn(), isPackaged: system.packaged ?? false,
    getVersion: () => system.version ?? '0.1.2',
    dock: { setIcon: vi.fn() },
    whenReady: () => { system.beforeReady?.(app, inShell); return Promise.resolve(); }, quit: vi.fn(),
    getPath: vi.fn((name: string) => {
      if (name === 'documents') throw new Error('Documents must never be used as a project.');
      return path.resolve(placed.get(name) ?? system.paths?.[name] ?? `/clavilux-test/${name}`);
    }),
    // A folder of the system that the shell names itself, as the user data that it keeps where it was.
    setPath: vi.fn((name: string, value: string) => { placed.set(name, value); }),
  });
  const dialog = {
    showOpenDialog: vi.fn().mockResolvedValue({ canceled: true, filePaths: [] }),
    showSaveDialog: vi.fn().mockResolvedValue({ canceled: true }),
    showMessageBox: vi.fn().mockResolvedValue({ response: 1 }),
  };
  const sent: [string, unknown][] = [];
  // Every window that the shell opened, the main one first.
  const windows: any[] = [];
  let window: any;
  class TestWindow extends EventEmitter {
    webContents = Object.assign(new EventEmitter(), {
      mainFrame: { url: pathToFileURL(path.resolve(path.dirname(mainPath), '../dist/index.html')).href },
      isDestroyed: () => false,
      send: (channel: string, value: unknown) => sent.push([channel, value]),
      session: { webRequest: { onBeforeRequest: vi.fn(), onHeadersReceived: vi.fn() } },
      setWindowOpenHandler: vi.fn(),
      setAudioMuted: vi.fn(),
      zoom: 1,
      setZoomFactor: vi.fn((factor: number) => { this.webContents.zoom = factor; }),
      getZoomFactor: () => this.webContents.zoom,
      reload: vi.fn(),
      toggleDevTools: vi.fn(),
    });
    options: any;
    // The client area of the window, in pixels of the screen.
    contentBounds = { x: 0, y: 0, width: 1380, height: 920 };
    getContentBounds() { return this.contentBounds; }
    constructor(options: unknown) { super(); this.options = options; windows.push(this); window ??= this; }
    loadFile = vi.fn((file: string) => { this.webContents.mainFrame.url = pathToFileURL(path.resolve(file)).href; });
    close = vi.fn(() => { this.emit('closed'); });
    focused = true;
    minimized = false;
    isFocused = () => this.focused;
    isMinimized = () => this.minimized;
    flashFrame = vi.fn();
    show = vi.fn();
    hide = vi.fn();
    focus = vi.fn();
    restore = vi.fn();
    isDestroyed = () => false;
    setMenuBarVisibility = vi.fn();
    destroy = vi.fn();
    setBackgroundColor = vi.fn();
    setTitleBarOverlay = vi.fn();
    setSheetOffset = vi.fn();
    showInactive = vi.fn();
    position: [number, number] = [0, 0];
    getPosition = () => this.position;
    getBounds = () => ({ x: this.position[0], y: this.position[1], width: 1380, height: 920 });
    setPosition = vi.fn((x: number, y: number) => { this.position = [x, y]; });
    removeMenu = vi.fn();
    setVisibleOnAllWorkspaces = vi.fn();
    excludedFromShownWindowsMenu = false;
    fullScreen = false;
    isFullScreen = () => this.fullScreen;
    setFullScreen = vi.fn((full: boolean) => { this.fullScreen = full; });
    /** The handle of the window, as Electron gives it: 8 bytes, of a number larger than JavaScript counts exactly. */
    handle = (() => { const bytes = Buffer.alloc(8); bytes.writeBigUInt64LE(0xFFFF_FFFF_0000_1234n); return bytes; })();
    getNativeWindowHandle = vi.fn(() => this.handle);
  }
  // The engines of the studio that the shell starts and reaches.
  const engines = new EngineWorld();
  let live = 0;
  let peakLive = 0;
  const children: any[] = [];
  // The runs of `clavilux setup`: what each was started with and given, and what it answers.
  const setups: { args: string[]; cwd: string; input: string | null; child: any }[] = [];
  // The runs of `clavilux login github`, which write their lines through a reader of lines.
  const signIns: any[] = [];
  // The runs of an assistant, `clavilux feishu --json` or `clavilux wecom --json`, which write their
  // lines through a reader of lines too, and end when the test says so.
  const bots: any[] = [];
  // The runs of `clavilux video migrate` and `video import-photos`, which end when the test says so.
  const migrations: any[] = [];
  const setup = {
    answer: ((): SetupRun => ({ out: '{"use": null, "services": []}\n', code: 0 })) as (args: string[], input: string) => SetupRun | null,
  };
  // The runs of the login shell, asked for its PATH, and what it writes. Null is a shell that says nothing and does not end.
  const logins: any[] = [];
  const says = system.loginShell === undefined ? SAID_PATH : system.loginShell;
  // The runs of git that repair the worktrees of a project whose folder of the program was renamed.
  const gits: { args: string[]; cwd: string }[] = [];
  const spawn = vi.fn((_executable, args: string[], options) => {
    if (path.basename(_executable) === 'git.exe' || path.basename(_executable) === 'git') {
      gits.push({ args, cwd: options.cwd });
      const child = new EventEmitter();
      queueMicrotask(() => child.emit('close', 0, null));
      return child;
    }
    if (args[0] === '-ilc') {
      const child = Object.assign(new EventEmitter(), { stdout: new EventEmitter(), kill: vi.fn() });
      logins.push(child);
      if (says !== null) {
        queueMicrotask(() => {
          if (says) child.stdout.emit('data', Buffer.from(says, 'utf8'));
          child.emit('close', 0, null);
        });
      }
      return child;
    }
    if (args.includes('login') && !args.includes('--status')) {
      // A sign-in to GitHub: it writes lines while it waits, and ends when the test says so.
      const child = Object.assign(new EventEmitter(), {
        pid: 700 + signIns.length, exitCode: null as number | null, signalCode: null, args, options,
        stdout: new EventEmitter(), stderr: new EventEmitter(),
        stdin: Object.assign(new EventEmitter(), { end: vi.fn() }),
      });
      signIns.push(child);
      queueMicrotask(() => child.emit('spawn'));
      return child;
    }
    // A run of an assistant, which the shell starts with `--json` first and maybe a language after.
    const assistant = ['feishu', 'wecom', 'qq'].find(kind => args.includes(kind));
    if (assistant && args[args.indexOf(assistant) + 1] === '--json') {
      const child = Object.assign(new EventEmitter(), {
        pid: 900 + bots.length, exitCode: null as number | null, signalCode: null, args, options,
        stdout: new EventEmitter(), stderr: Object.assign(new EventEmitter(), { pipe: vi.fn() }),
        stdin: Object.assign(new EventEmitter(), { end: vi.fn() }),
      });
      bots.push(child);
      queueMicrotask(() => child.emit('spawn'));
      return child;
    }
    if (args.includes('setup') || args.includes('--status') || args.includes('logout') || args.includes('balance') || args.includes('reasoning-language') || args.includes('schedules') || args.includes('worktrees') || assistant) {
      const child = Object.assign(new EventEmitter(), {
        pid: 500 + setups.length, exitCode: null as number | null, signalCode: null,
        stdout: new EventEmitter(), stderr: new EventEmitter(),
        stdin: Object.assign(new EventEmitter(), { end: vi.fn() }),
      });
      const run: { args: string[]; cwd: string; input: string | null; child: any } = { args, cwd: options.cwd, input: null, child };
      setups.push(run);
      // The program reads its input to the end, and answers then.
      child.stdin.end.mockImplementation((input?: string) => {
        run.input = input ?? '';
        const answer = setup.answer(args, run.input);
        if (answer === null) return;
        queueMicrotask(() => {
          if (answer.out) child.stdout.emit('data', Buffer.from(answer.out, 'utf8'));
          child.exitCode = answer.code;
          child.emit('close', answer.code, null);
        });
      });
      return child;
    }
    if (args.includes('video') && (args.includes('migrate') || args.includes('migration-duck') || args.includes('import-photos'))) {
      const child = Object.assign(new EventEmitter(), {
        pid: 800 + migrations.length, exitCode: null as number | null, signalCode: null, executable: _executable, args, options,
        stdout: new EventEmitter(), stderr: new EventEmitter(), stdin: Object.assign(new EventEmitter(), { end: vi.fn() }), killed: false,
      });
      migrations.push(child);
      return child;
    }
    if (args.includes('/pid')) {
      const pid = Number(args[args.indexOf('/pid') + 1]);
      const migration = migrations.find(each => each.pid === pid);
      if (migration) {
        migration.killed = true;
        queueMicrotask(() => migration.emit('close', 1, null));
      }
      engines.kill(pid);
      return Object.assign(new EventEmitter(), { killed: args });
    }
    // The engine of the studio, which is started for a project and never headless.
    if (args[0] === '--project') return engines.spawn(_executable, args, options);
    live += 1;
    peakLive = Math.max(peakLive, live);
    const child = Object.assign(new EventEmitter(), {
      pid: 100 + children.length, cwd: options.cwd, exitCode: null as number | null, signalCode: null,
      stdout: new EventEmitter(), stderr: Object.assign(new EventEmitter(), { pipe: vi.fn() }),
      stdin: Object.assign(new EventEmitter(), { writable: true, write: vi.fn(), end: vi.fn() }),
    });
    child.stdin.end.mockImplementation(() => queueMicrotask(() => {
      if (child.exitCode !== null) return;
      child.exitCode = 0;
      child.stdin.writable = false;
      live -= 1;
      child.emit('close', 0, null);
    }));
    children.push(child);
    queueMicrotask(() => child.emit('spawn'));
    return child;
  });
  // The realpath of Node, and that of the system, which gives a name as the disk keeps it: here as it was asked for, unless
  // a test says otherwise.
  const realpathSync = Object.assign(vi.fn((value: string) => path.resolve(value)), {
    native: vi.fn((value: string) => path.resolve(value)),
  });
  // What the system tells of a path without following it where it is a link: a socket where an engine listens, a link where a
  // test says where one leads, a file where a test says one lies, and a folder by every other path that is not gone. What is
  // there is the user's, whom the shell knows as 0, as it is given no `getuid`; a folder only the user may open.
  const lstatSync = vi.fn((value: string) => {
    if (gone.has(path.resolve(value))) throw missing(value);
    const kind = engines.servers.has(value) ? 'socket'
      : leads.has(path.resolve(value)) ? 'link' : plainFiles.has(path.resolve(value)) ? 'file' : 'folder';
    return {
      uid: 0, mode: { socket: 0o140755, link: 0o120755, file: 0o100644, folder: 0o040700 }[kind],
      isDirectory: () => kind === 'folder', isFile: () => kind === 'file', isSymbolicLink: () => kind === 'link', isSocket: () => kind === 'socket',
    };
  });
  const mkdirSync = vi.fn();
  const readMusic = vi.fn().mockResolvedValue(Buffer.from([1, 2, 3]));
  const file = {
    stat: vi.fn().mockResolvedValue({ isFile: () => true, size: 3 }),
    readFile: readMusic, close: vi.fn().mockResolvedValue(undefined),
  };
  // The files that can go with a message, and what is copied for them: by their paths, a file of a
  // size or a folder. Every other path is not there.
  const drive = new Map<string, { size: number } | 'folder'>();
  const there = (error: string) => Object.assign(new Error(`EEXIST: ${error}`), { code: 'EEXIST' });
  const disk = {
    realpath: vi.fn(async (value: string) => path.resolve(value)),
    readFile: vi.fn(async (fileName: string, encoding: string) => {
      const value = files.get(fileName);
      if (value === undefined || encoding !== 'utf8') throw missing(fileName);
      return value;
    }),
    open: vi.fn().mockResolvedValue(file),
    stat: vi.fn(async (value: string) => {
      const found = drive.get(path.resolve(value));
      if (found === undefined) throw missing(value);
      return found === 'folder' ? { isFile: () => false, size: 0 } : { isFile: () => true, size: found.size };
    }),
    copyFile: vi.fn(async (from: string, to: string, _mode?: number) => {
      const source = drive.get(path.resolve(from));
      if (source === undefined || source === 'folder') throw missing(from);
      if (drive.has(path.resolve(to))) throw there(to);
      drive.set(path.resolve(to), { ...source });
    }),
    mkdir: vi.fn(async (_folder: string, _options?: unknown) => undefined),
    readdir: vi.fn(async (folder: string, options?: { withFileTypes?: boolean }) => {
      const names = [...(listed.get(path.resolve(folder)) ?? [])];
      return options?.withFileTypes
        ? names.map(name => ({ name, isFile: () => drive.get(path.join(folder, name)) !== 'folder' }))
        : names;
    }),
    writeFile: vi.fn(async (to: string, text: string, options?: { flag?: string }) => {
      if (options?.flag === 'wx' && drive.has(path.resolve(to))) throw there(to);
      drive.set(path.resolve(to), { size: String(text).length });
      files.set(path.resolve(to), String(text));
    }),
    // A file put in the place of another, which it replaces, and a file removed.
    rename: vi.fn(async (from: string, to: string) => {
      const text = files.get(path.resolve(from));
      const found = drive.get(path.resolve(from));
      if (text === undefined || found === undefined) throw missing(from);
      files.delete(path.resolve(from));
      drive.delete(path.resolve(from));
      files.set(path.resolve(to), text);
      drive.set(path.resolve(to), found);
    }),
    rm: vi.fn(async (file: string, _options?: { force?: boolean }) => {
      files.delete(path.resolve(file));
      drive.delete(path.resolve(file));
    }),
  };
  const notifications: any[] = [];
  class TestNotification extends EventEmitter {
    static supported = true;
    static isSupported = () => TestNotification.supported;
    show = vi.fn();
    constructor(public options: unknown) { super(); notifications.push(this); }
  }
  // The files that a theme is read from and written to, by their paths: the folder of the themes, and wherever the user chose.
  const themeDisk = new Map<string, string>(Object.entries(system.themes ?? {}).map(([name, text]) => [path.join(themesFolder, name), text]));
  const world = {
    openExternal: vi.fn(), showItemInFolder: vi.fn(), openPath: vi.fn(async (_folder: string) => ''),
    trashItem: vi.fn(async (file: string) => { themeDisk.delete(path.resolve(file)); }),
  };
  // The icons that the shell put in the tray, and the pictures that it made for them.
  const trays: any[] = [];
  class TestTray extends EventEmitter {
    setToolTip = vi.fn();
    setContextMenu = vi.fn();
    constructor(public image: unknown) { super(); trays.push(this); }
  }
  // A picture, as the shell resizes it and gives it more sizes for other displays.
  const pictures = { createFromPath: vi.fn((file: string) => ({ file, resize: vi.fn((size: unknown) => {
    const representations: unknown[] = [];
    return { file, size, representations, addRepresentation: (one: unknown) => { representations.push(one); }, toPNG: () => Buffer.from(JSON.stringify({ file, size })) };
  }) })) };
  // The network, which answers nothing unless a test says what, and the sessions of their own that
  // the shell asks it through, by the names of their partitions.
  const net = { fetch: vi.fn(async (_address: string, _init?: any): Promise<any> => { throw new Error('No network in the tests.'); }) };
  const partitions: string[] = [];
  const session = { fromPartition: vi.fn((name: string) => { partitions.push(name); return { fetch: net.fetch }; }) };
  const writeFileSync = vi.fn((file: string, text: string) => { files.set(path.resolve(file), String(text)); });
  const menu = { buildFromTemplate: vi.fn((template: unknown[]) => ({ template, popup: vi.fn() })), setApplicationMenu: vi.fn() };
  // The pets that the shell finds, by the folders it looks in, and what it writes for other programs.
  const petsFound: any[] = [];
  const pets = {
    listPets: vi.fn((_places: unknown) => petsFound),
    sheetOf: vi.fn((pet: { key: string }) => `data:image/png;base64,${pet.key}`),
    stateOf: realPets.stateOf,
  };
  // The processes that are there, by their ids: the shell, and whatever a test adds.
  const running = new Set([4242]);
  const kill = (pid: number, _signal: number) => {
    // The first process of the system is there, and somebody else's.
    if (pid === 1) throw Object.assign(new Error('EPERM: 1'), { code: 'EPERM' });
    if (!running.has(pid)) throw Object.assign(new Error(`ESRCH: ${pid}`), { code: 'ESRCH' });
  };
  // What the shell does again and again, until it stops: each by its number, and how often.
  const repeated = new Map<number, { act: () => void; ms: number }>();
  let ticket = 0;
  const clock = {
    setInterval: (act: () => void, ms: number) => { ticket += 1; repeated.set(ticket, { act, ms }); return ticket; },
    clearInterval: (id: number | null) => { if (id !== null) repeated.delete(id); },
  };
  // Where the pointer is on the screen.
  const pointer = { x: 0, y: 0 };
  // The work area of the screen that a window is on: the screen less its task bar.
  const workArea = { x: 0, y: 0, width: 1920, height: 1040 };
  const screen = {
    getCursorScreenPoint: vi.fn(() => ({ ...pointer })),
    workArea,
    getDisplayMatching: vi.fn((_bounds: { x: number; y: number; width: number; height: number }) => ({ workArea: { ...workArea } })),
  };
  // What the windows say without waiting for an answer, by the channel.
  const listeners = new Map<string, (...args: any[]) => any>();
  const modules: Record<string, unknown> = {
    electron: {
      app, BrowserWindow: TestWindow, Menu: menu, dialog, shell: world, Notification: TestNotification, session,
      Tray: TestTray, nativeImage: pictures, screen,
      ipcMain: {
        handle: (name: string, callback: (...args: any[]) => any) => handlers.set(name, callback),
        on: (name: string, callback: (...args: any[]) => any) => listeners.set(name, callback),
      },
    },
    'node:child_process': { spawn },
    'node:fs': {
      constants: { COPYFILE_EXCL: 1 },
      existsSync: (file: string) => !absent.has(path.resolve(file)), mkdirSync, realpathSync,
      readdirSync: (folder: string) => [...(listed.get(path.resolve(folder)) ?? [])],
      // The `fs` of Electron takes an archive, which is a file, for a folder.
      statSync: (value: string) => {
        if (gone.has(path.resolve(value))) throw missing(value);
        return { isDirectory: () => value.endsWith('.asar') || !plainFiles.has(path.resolve(value)), isFile: () => plainFiles.has(path.resolve(value)) };
      },
      lstatSync,
      readFileSync: (file: string) => {
        const text = files.get(path.resolve(file));
        if (text === undefined) throw missing(file);
        return text;
      },
      writeFileSync,
      appendFileSync: vi.fn((file: string, text: string) => { files.set(path.resolve(file), (files.get(path.resolve(file)) ?? '') + String(text)); }),
      // COPYFILE_EXCL (1) never writes over a file that is there.
      copyFileSync: vi.fn((from: string, to: string, mode?: number) => {
        const text = files.get(path.resolve(from));
        if (text === undefined) throw missing(from);
        if (mode === 1 && files.has(path.resolve(to))) throw Object.assign(new Error(`EEXIST: ${to}`), { code: 'EEXIST' });
        files.set(path.resolve(to), text);
      }),
      renameSync: (from: string, to: string) => {
        const text = files.get(path.resolve(from));
        if (text === undefined) throw missing(from);
        files.delete(path.resolve(from));
        files.set(path.resolve(to), text);
      },
      createWriteStream: () => Object.assign(new EventEmitter(), { end: vi.fn(), write: vi.fn() }),
    },
    // The disk itself, where an archive is a file.
    'original-fs': {
      realpathSync: (value: string) => leads.get(path.resolve(value)) ?? path.resolve(value),
      statSync: (value: string) => {
        if (gone.has(path.resolve(value))) throw missing(value);
        return { isDirectory: () => !plainFiles.has(path.resolve(value)) };
      },
    },
    'node:fs/promises': disk,
    'node:path': path,
    'node:url': { pathToFileURL, fileURLToPath },
    'node:string_decoder': { StringDecoder },
    './pets.cjs': pets,
    './voice.cjs': realVoice,
    ...system.modules,
  };
  const shellProcess = { platform, env, execPath: 'Clavilux.exe', resourcesPath: resources, argv: ['Clavilux.exe', ...(system.argv ?? [])], pid: 4242, kill };
  // The folders of the old name, as oldnames.cjs moves them over the disk of the test: what is gone is not there, a folder
  // is wherever else, and a folder that the test holds stuck cannot be renamed.
  const moves: [string, string][] = [];
  const stuck = new Set((system.stuck ?? []).map(each => path.resolve(each)));
  const oldNamesModule = { exports: {} as Record<string, any> };
  const oldNamesFs = {
    existsSync: (at: string) => !gone.has(path.resolve(at)),
    lstatSync: (at: string) => { if (gone.has(path.resolve(at))) throw missing(at); return { isDirectory: () => true }; },
    statSync: (at: string) => { if (gone.has(path.resolve(at))) throw missing(at); return { isDirectory: () => !plainFiles.has(path.resolve(at)) }; },
    readlinkSync: (at: string) => { const to = system.links?.[path.resolve(at)]; if (to === undefined) throw missing(at); return to; },
    renameSync: (from: string, to: string) => {
      if (stuck.has(path.resolve(from))) throw Object.assign(new Error(`EBUSY: ${from}`), { code: 'EBUSY' });
      if (gone.has(path.resolve(from))) throw missing(from);
      moves.push([path.resolve(from), path.resolve(to)]);
      gone.add(path.resolve(from));
      gone.delete(path.resolve(to));
    },
  };
  runInNewContext(oldNamesSource, {
    require: (name: string) => ({ 'node:fs': oldNamesFs, 'node:os': { hostname: () => 'here' }, 'node:path': path } as Record<string, unknown>)[name],
    module: oldNamesModule, exports: oldNamesModule.exports,
  }, { filename: oldNamesPath });
  modules['./oldnames.cjs'] = oldNamesModule.exports;
  modules['node:net'] = engines.net;
  modules['./engine.cjs'] = loadEngine(modules, { process: shellProcess, setTimeout, clearTimeout });
  // The folder of the themes, and the watches over it, each with what it calls.
  const themeWatches: (EventEmitter & { folder: string; changed: () => void; close: any })[] = [];
  const themeFs = {
    lstatSync: (file: string) => {
      const text = themeDisk.get(path.resolve(file));
      if (text === undefined) throw missing(file);
      return { isFile: () => true, size: Buffer.byteLength(text) };
    },
    readFileSync: (file: string) => {
      const text = themeDisk.get(path.resolve(file));
      if (text === undefined) throw missing(file);
      return text;
    },
    readdirSync: (folder: string) => [...themeDisk.keys()].filter(file => path.dirname(file) === path.resolve(folder)).map(file => path.basename(file)),
    writeFileSync: vi.fn((file: string, text: string) => { themeDisk.set(path.resolve(file), String(text)); }),
    renameSync: vi.fn((from: string, to: string) => {
      const text = themeDisk.get(path.resolve(from));
      if (text === undefined) throw missing(from);
      themeDisk.delete(path.resolve(from));
      themeDisk.set(path.resolve(to), text);
    }),
    mkdirSync: vi.fn(),
    watch: vi.fn((folder: string, changed: () => void) => {
      const watching = Object.assign(new EventEmitter(), { folder, changed, close: vi.fn() });
      themeWatches.push(watching);
      return watching;
    }),
  };
  const themesModule = { exports: {} as Record<string, unknown> };
  runInNewContext(themesSource, {
    require: (name: string) => {
      if (name === 'node:fs') return themeFs;
      if (name === 'node:path') return path;
      throw new Error(`Unexpected module: ${name}`);
    },
    module: themesModule, exports: themesModule.exports, setTimeout, clearTimeout,
  }, { filename: themesPath });
  modules['./themes.cjs'] = themesModule.exports;
  // The downloads of the AI models: what each file of the folder of AI holds, by its path, and the filter that the session of the
  // downloads was given for its requests, once it is made. A part is written as it comes, and what came is on the disk at once.
  type RequestFilter = (details: { url: string }, callback: (answer: { cancel: boolean }) => void) => void;
  const modelDisk = new Map<string, Buffer>();
  const modelRequests: { filter: RequestFilter | null } = { filter: null };
  // The room that the system says is free on the volume of the folder of AI (`statfs`), in bytes: a terabyte unless a test says.
  const modelRoom = { free: 1024 ** 4 };
  // On macOS, what osascript writes when it is asked how much room the volume has for what the user sets out to keep, and
  // whether it fails, as it does unless a test says otherwise.
  const modelOsascript = { out: '', failed: true };
  const modelProcesses = {
    execFile: vi.fn((_program: string, _args: string[], _options: { timeout?: number }, done: (error: Error | null, out: string, err: string) => void) => {
      const { out, failed } = modelOsascript;
      queueMicrotask(() => done(failed ? Object.assign(new Error('Command failed: osascript'), { code: 1 }) : null, out, ''));
    }),
  };
  const modelSession = {
    fromPartition: vi.fn((name: string) => {
      partitions.push(name);
      return { fetch: net.fetch, webRequest: { onBeforeRequest: vi.fn((filter: RequestFilter) => { modelRequests.filter = filter; }) } };
    }),
  };
  const modelStreams = {
    // A part written anew starts empty, and one written after what it holds (`flags: 'a'`) starts with that.
    createWriteStream: vi.fn((file: string, options?: { flags?: string }) => {
      const at = path.resolve(file);
      modelDisk.set(at, options?.flags === 'a' ? (modelDisk.get(at) ?? Buffer.alloc(0)) : Buffer.alloc(0));
      return new Writable({
        write(chunk: Buffer, _encoding, done) { modelDisk.set(at, Buffer.concat([modelDisk.get(at) ?? Buffer.alloc(0), Buffer.from(chunk)])); done(); },
      });
    }),
    createReadStream: vi.fn((file: string, _options?: unknown) => {
      const bytes = modelDisk.get(path.resolve(file));
      return bytes === undefined ? new Readable({ read() { this.destroy(missing(file)); } }) : Readable.from([bytes]);
    }),
  };
  const modelFiles = {
    mkdir: vi.fn(async (_folder: string, _options?: unknown) => undefined),
    rename: vi.fn(async (from: string, to: string) => {
      const bytes = modelDisk.get(path.resolve(from));
      if (bytes === undefined) throw missing(from);
      modelDisk.delete(path.resolve(from));
      modelDisk.set(path.resolve(to), bytes);
    }),
    rm: vi.fn(async (file: string, _options?: unknown) => { modelDisk.delete(path.resolve(file)); }),
    stat: vi.fn(async (file: string) => {
      const bytes = modelDisk.get(path.resolve(file));
      if (bytes === undefined) throw missing(file);
      return { size: bytes.length, isFile: () => true };
    }),
    statfs: vi.fn(async (_folder: string) => ({
      type: 0, bsize: 1, blocks: modelRoom.free, bfree: modelRoom.free, bavail: modelRoom.free, files: 0, ffree: 0,
    })),
  };
  const modelModules: Record<string, unknown> = {
    electron: { session: modelSession }, 'node:child_process': modelProcesses, 'node:crypto': { createHash }, 'node:fs': modelStreams,
    'node:fs/promises': modelFiles, 'node:path': path,
  };
  const modelsModule = { exports: {} as Record<string, unknown> };
  runInNewContext(modelsSource, {
    require: (name: string) => { if (!(name in modelModules)) throw new Error(`Unexpected module: ${name}`); return modelModules[name]; },
    module: modelsModule, exports: modelsModule.exports, URL, AbortController, Date, setTimeout, clearTimeout, process: shellProcess,
  }, { filename: modelsPath });
  modules['./models.cjs'] = modelsModule.exports;
  const shellScope = {
    require: (name: string) => { if (!(name in modules)) throw new Error(`Unexpected module: ${name}`); return modules[name]; },
    __dirname: path.dirname(mainPath),
    process: shellProcess,
    // The clock of the tests, so that a test that sets it sets it for the shell too.
    URL, setTimeout, clearTimeout, Date, AbortSignal, AbortController, ...clock,
  };
  // Run code in the scope of the shell, where it reads what the script of the shell holds, such as its words, or changes it.
  const inShell = (code: string): unknown => runInContext(code, shellScope);
  runInNewContext(source, shellScope, { filename: mainPath });
  await Promise.resolve();
  // A second application of Clavilux makes no window, and nothing calls it.
  const event = window ? { sender: window.webContents, senderFrame: window.webContents.mainFrame } : { sender: null, senderFrame: null };
  const invoke = (name: string, ...args: unknown[]) => handlers.get(`clavilux:${name}`)!(event, ...args);
  const select = async (folder: string) => {
    dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [folder] });
    return invoke('select-folder') as Promise<string>;
  };
  const unrelated = window ? { sender: window.webContents, senderFrame: { url: window.webContents.mainFrame.url } } : { sender: null, senderFrame: null };
  const preferences = () => JSON.parse(files.get(preferencesFile) ?? 'null');
  // The window for the key, once the shell has opened it, and a call as that window makes it.
  const keyWindow = () => windows[1];
  const asKeyWindow = (name: string, ...args: unknown[]) => handlers.get(`clavilux-key:${name}`)!(
    { sender: keyWindow().webContents, senderFrame: keyWindow().webContents.mainFrame }, ...args);
  // The window for the app of Feishu, once the shell has opened it, and a call as that window makes it.
  const feishuWindow = () => windows.filter(each => String(each.options?.webPreferences?.preload).endsWith('feishu-preload.cjs')).at(-1);
  const asFeishuWindow = (name: string, ...args: unknown[]) => handlers.get(`clavilux-feishu:${name}`)!(
    { sender: feishuWindow().webContents, senderFrame: feishuWindow().webContents.mainFrame }, ...args);
  // The window for the bot of WeCom, likewise.
  const wecomWindow = () => windows.filter(each => String(each.options?.webPreferences?.preload).endsWith('wecom-preload.cjs')).at(-1);
  const asWecomWindow = (name: string, ...args: unknown[]) => handlers.get(`clavilux-wecom:${name}`)!(
    { sender: wecomWindow().webContents, senderFrame: wecomWindow().webContents.mainFrame }, ...args);
  // The window of the pet, once the shell has opened it, and a call as that window makes it.
  const petWindow = () => windows.filter(each => String(each.options?.webPreferences?.preload).endsWith('pet-preload.cjs')).at(-1);
  const asPetWindow = (name: string, ...args: unknown[]) => handlers.get(`clavilux-pet:${name}`)!(
    { sender: petWindow().webContents, senderFrame: petWindow().webContents.mainFrame }, ...args);
  // What the main window says without waiting, as it says it.
  const say = (channel: string, ...args: unknown[]) => listeners.get(channel)!(event, ...args);
  return {
    petsFound, pets, pointer, screen, petWindow, asPetWindow, say, listeners, running, repeated,
    // Do once what the shell does again and again every so many milliseconds.
    again: (ms: number) => { for (const one of [...repeated.values()]) if (one.ms === ms) one.act(); },
    handlers, invoke, select, app, window, windows, event, unrelated, children, spawn, realpathSync, mkdirSync, disk, drive, file, sent,
    dialog, files, gone, absent, plainFiles, leads, listed, preferences, writeFileSync, notifications, Notification: TestNotification, system: world, net,
    partitions, trays, pictures,
    setups, setup, keyWindow, asKeyWindow, feishuWindow, asFeishuWindow, wecomWindow, asWecomWindow, menu, logins, signIns, bots,
    engines, migrations, themeDisk, themeFs, themeWatches, moves, gits, env, stuck, launchItems: others,
    modelDisk, modelStreams, modelFiles, modelRequests, modelRoom, modelOsascript, modelProcesses, models: modelsModule.exports,
    live: () => live, peakLive: () => peakLive, inShell,
  };
}

describe('Electron project and process boundary', () => {
  it('does not start a service on launch or use Documents as a fallback', async () => {
    const shell = await shellHarness();
    expect(shell.spawn).not.toHaveBeenCalled();
    await expect(shell.invoke('start')).rejects.toThrow('Choose a project folder');
    await expect(shell.invoke('start', { cwd: '' })).rejects.toThrow('Choose a project folder');
    await expect(shell.invoke('start', { cwd: path.resolve('/unselected') })).rejects.toThrow('native folder dialog');
    expect(await shell.invoke('select-folder')).toBeNull();
    expect(shell.spawn).not.toHaveBeenCalled();
    expect(shell.app.getPath).not.toHaveBeenCalledWith('documents');
  });

  it('titles the dialog for a folder in the language of the interface', async () => {
    const shell = await shellHarness();
    const titled = async (...asked: unknown[]) => {
      await shell.invoke('select-folder', ...asked);
      const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
      expect(over).toBe(shell.window);
      expect(options.properties).toEqual(['openDirectory', 'createDirectory']);
      // Windows shows the title in the bar of the dialog, and nothing else.
      expect(options).not.toHaveProperty('message');
      return options.title as string;
    };
    expect(await titled({ language: 'en' })).toBe('Choose a project folder');
    expect(await titled({ language: 'zh-CN' })).toBe('选择项目文件夹');
    expect(await titled({ language: 'ja' })).toBe('プロジェクトフォルダーを選択');
    // The shell has words of its own for every language that the main window can show.
    const shown = languages.map(offered => languageFor(offered.id));
    const titles = new Set<string>();
    for (const language of shown) titles.add(await titled({ language }));
    expect(titles.size).toBe(shown.length);
    // In English where no language is named, or one that the shell does not speak.
    const unknown = [
      undefined, null, 'ja', {}, { language: 'de' }, { language: 'zh' }, { language: ['ja'] }, { language: 'constructor' },
      { language: { toString: () => 'ja' } },
    ];
    for (const asked of unknown) expect(await titled(asked)).toBe('Choose a project folder');
    expect(await titled()).toBe('Choose a project folder');
  });

  it('asks on macOS for a folder, where a new one can be made, and for files in sheets that say in their message what they ask for', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    await shell.invoke('select-folder', { language: 'ja' });
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    // A sheet comes down from the bar of the window, and has no bar of its own to show the title in.
    expect(options).toEqual({ title: 'プロジェクトフォルダーを選択', message: 'プロジェクトフォルダーを選択', properties: ['openDirectory', 'createDirectory'] });
    await shell.invoke('choose-attachments', { language: 'en' });
    expect(shell.dialog.showOpenDialog.mock.calls.at(-1)).toEqual([
      shell.window, { title: 'Choose files to attach', message: 'Choose files to attach', properties: ['openFile', 'multiSelections'] },
    ]);
    // A folder that was chosen there is started as on Windows.
    const cwd = await shell.select('/selected-project');
    await expect(shell.invoke('start', { cwd })).resolves.toEqual({ mode: 'mock', cwd });
  });

  it('starts only a directory approved by the native dialog and keeps that service for invalid requests', async () => {
    const shell = await shellHarness();
    const cwd = await shell.select('/selected-project');
    await expect(shell.invoke('start', { cwd })).resolves.toEqual({ mode: 'mock', cwd });
    await expect(shell.invoke('start', { cwd: path.resolve('/another-project') })).rejects.toThrow('native folder dialog');
    expect(shell.live()).toBe(1);
    expect(shell.children[0].cwd).toBe(cwd);
    await shell.invoke('stop');
    expect(shell.live()).toBe(0);
  });

  it('rechecks a selected directory if its real path changes before starting', async () => {
    const shell = await shellHarness();
    const cwd = await shell.select('/selected-project');
    shell.realpathSync.mockImplementation((value: string) => value === cwd ? path.resolve('/outside-project') : path.resolve(value));
    await expect(shell.invoke('start', { cwd })).rejects.toThrow('native folder dialog');
    expect(shell.spawn).not.toHaveBeenCalled();
  });

  it('takes on macOS a folder for the one that was chosen whatever the case of its letters and the form of its accents', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    // The volume takes either name for the folder, and the realpath of the system gives each name as the disk keeps it.
    const onDisk = ['/Projects', '/Projects/Caf\u00e9'].map(kept => path.resolve(kept));
    const loosely = (value: string) => path.resolve(value).normalize('NFC').toLowerCase();
    shell.realpathSync.native.mockImplementation((value: string) => onDisk.find(kept => loosely(kept) === loosely(value)) ?? path.resolve(value));
    // Chosen as the disk keeps it, its é one letter; named again as a task at set times was typed, an e with an accent after it.
    const chosen = await shell.select('/Projects/Caf\u00e9');
    const typed = path.resolve('/projects/cafe\u0301');
    await expect(shell.invoke('start', { cwd: typed })).resolves.toEqual({ mode: 'mock', cwd: typed });
    // It is one project among the recent ones, which is opened again, chosen again and taken off the list by either name.
    expect(shell.invoke('open-recent', typed)).toBe(chosen);
    await shell.select(typed);
    expect(shell.invoke('recent-projects')).toEqual([{ path: typed, name: 'cafe\u0301' }]);
    shell.invoke('forget-recent', chosen);
    expect(shell.invoke('recent-projects')).toEqual([]);
    await shell.invoke('stop');
    // Windows takes the case of the letters alone for one folder, as its volumes do.
    const windows = await shellHarness();
    await windows.select('/Projects/Caf\u00e9');
    await expect(windows.invoke('start', { cwd: path.resolve('/projects/caf\u00e9') })).resolves.toMatchObject({ mode: 'mock' });
    await expect(windows.invoke('start', { cwd: path.resolve('/Projects/Cafe\u0301') })).rejects.toThrow('native folder dialog');
    await windows.invoke('stop');
  });

  it('takes on macOS two folders whose names differ in the case of their letters for two where their volume tells the cases apart', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    // Both are there, on a volume that was formatted to tell the cases apart: the realpath of the system gives each name as it is.
    const chosen = await shell.select('/Vol/Proj');
    const other = path.resolve('/Vol/proj');
    await expect(shell.invoke('start', { cwd: other })).rejects.toThrow('native folder dialog');
    expect(() => shell.invoke('open-recent', other)).toThrow('That folder is not among the recent projects.');
    await expect(shell.invoke('start', { cwd: chosen })).resolves.toEqual({ mode: 'mock', cwd: chosen });
    // Each is a project of its own among the recent ones, and taking one off the list leaves the other there.
    await shell.select(other);
    expect(shell.invoke('recent-projects')).toEqual([{ path: other, name: 'proj' }, { path: chosen, name: 'Proj' }]);
    shell.invoke('forget-recent', other);
    expect(shell.invoke('recent-projects')).toEqual([{ path: chosen, name: 'Proj' }]);
    await shell.invoke('stop');
  });

  it('asks the disk on macOS how it spells each recent project once, and not again for every other that it is compared with', async () => {
    const recent = Array.from({ length: 8 }, (_unused, at) => path.resolve(`/Projects/p${at}`));
    const shell = await shellHarness(JSON.stringify({ recent }), {}, { platform: 'darwin' });
    // The realpath of the system is asked once for each folder that is spelled as the disk keeps it.
    const spelled = () => shell.realpathSync.native.mock.calls.length;
    // The eight recent projects are read at the start, and each is spelled once.
    expect(spelled()).toBe(8);
    expect(shell.invoke('recent-projects')).toEqual(recent.map(folder => ({ path: folder, name: path.basename(folder) })));
    // A folder that is taken off the list is spelled once, and so is each of the eight.
    shell.realpathSync.native.mockClear();
    shell.invoke('forget-recent', recent[7]);
    expect(spelled()).toBe(1 + 8);
    // The last of the seven that are left is opened again: it is spelled, each of the seven that it is looked for among, the
    // folder that it leads to, and each of the seven again as it is put first.
    shell.realpathSync.native.mockClear();
    expect(shell.invoke('open-recent', recent[6])).toBe(recent[6]);
    expect(spelled()).toBe(1 + 7 + 1 + 7);
    // A folder that is chosen in the dialog is spelled once, and each of the seven once as it is put first.
    shell.realpathSync.native.mockClear();
    const chosen = await shell.select('/Projects/new');
    expect(spelled()).toBe(1 + 7);
    expect(shell.invoke('recent-projects').map((each: { path: string }) => each.path)).toEqual([chosen, recent[6], ...recent.slice(0, 6)]);
  });

  it('tells the page whether two paths name one folder as the disk of a Mac spells them, and refuses what is not two strings', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    // On a volume that tells the cases of the letters apart, the realpath of the system gives each name as it is: two folders.
    expect(shell.invoke('same-folder', path.resolve('/Vol/Proj'), path.resolve('/Vol/proj'))).toBe(false);
    expect(shell.invoke('same-folder', path.resolve('/Vol/Proj'), `${path.resolve('/Vol/Proj')}${path.sep}`)).toBe(true);
    // On one that takes them for one, it gives each name as the disk keeps it, whatever the case and the form of its accents.
    const onDisk = ['/Projects', '/Projects/Café'].map(kept => path.resolve(kept));
    const loosely = (value: string) => path.resolve(value).normalize('NFC').toLowerCase();
    shell.realpathSync.native.mockImplementation((value: string) => onDisk.find(kept => loosely(kept) === loosely(value)) ?? path.resolve(value));
    expect(shell.invoke('same-folder', path.resolve('/Projects/Café'), path.resolve('/projects/café'))).toBe(true);
    expect(shell.invoke('same-folder', path.resolve('/Projects/Café'), path.resolve('/Projects/Cafe'))).toBe(false);
    for (const given of [[path.resolve('/Vol/Proj')], [path.resolve('/Vol/Proj'), 7], [null, path.resolve('/Vol/Proj')], [{ path: '/Vol/Proj' }, '/Vol/Proj']]) {
      expect(() => shell.invoke('same-folder', ...given), JSON.stringify(given)).toThrow('Those are no two folders to compare.');
    }
    expect(() => shell.handlers.get('clavilux:same-folder')!(shell.unrelated, '/Vol/Proj', '/Vol/Proj')).toThrow('IPC sender');
    // Windows takes the case of the letters alone for one folder, as its volumes do.
    const windows = await shellHarness();
    expect(windows.invoke('same-folder', path.resolve('/Work/Film'), path.resolve('/work/film'))).toBe(true);
    expect(windows.invoke('same-folder', path.resolve('/Work/Film'), path.resolve('/Work/Films'))).toBe(false);
    // Elsewhere than on macOS the paths are compared as they are written: a separator at the end or another slash makes
    // another path, as the case of a letter does on Linux. The page asks `sameFolder` of `work.ts` there, and not the shell.
    expect(windows.invoke('same-folder', 'C:\\Work\\Film', 'C:\\Work\\Film\\')).toBe(false);
    expect(windows.invoke('same-folder', 'C:\\Work\\Film', 'C:/Work/Film')).toBe(false);
    const linux = await shellHarness(undefined, {}, { platform: 'linux' });
    expect(linux.invoke('same-folder', '/work/film', '/work/film')).toBe(true);
    expect(linux.invoke('same-folder', '/work/film', '/Work/Film')).toBe(false);
    expect(linux.invoke('same-folder', '/work/film', '/work/film/')).toBe(false);
  });

  it('serializes overlapping starts and stops so every child is accounted for', async () => {
    const shell = await shellHarness();
    const first = await shell.select('/first-project');
    const second = await shell.select('/second-project');
    const startingFirst = shell.invoke('start', { cwd: first });
    const startingSecond = shell.invoke('start', { cwd: second });
    const stopping = shell.invoke('stop');
    await Promise.all([startingFirst, startingSecond, stopping]);
    expect(shell.spawn).toHaveBeenCalledTimes(2);
    expect(shell.peakLive()).toBe(1);
    expect(shell.live()).toBe(0);
    expect(shell.children.every(child => child.stdin.end.mock.calls.length === 1)).toBe(true);
  });

  it('rejects another frame before showing a dialog, starting a service, or reading music', async () => {
    const shell = await shellHarness();
    const unrelatedFrame = { sender: shell.event.sender, senderFrame: { url: shell.event.senderFrame.url } };
    for (const method of ['select-folder', 'start', 'start-chat', 'local-music']) {
      await expect(shell.handlers.get(`clavilux:${method}`)!(unrelatedFrame, { cwd: '/selected-project' })).rejects.toThrow('IPC sender');
    }
    expect(shell.spawn).not.toHaveBeenCalled();
    expect(shell.disk.open).not.toHaveBeenCalled();
  });

  it('starts a chat in a folder of its own beside the home of the program, with the profile for it', async () => {
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python });
    const chat = path.join(path.resolve('/clavilux-test/home'), 'Clavilux', 'chat');
    await expect(shell.invoke('start-chat')).resolves.toEqual({ mode: 'service', cwd: chat });
    expect(shell.mkdirSync).toHaveBeenCalledWith(chat, { recursive: true });
    const [executable, args, options] = shell.spawn.mock.calls.at(-1)!;
    expect([executable, args, options.cwd]).toEqual([python, ['-m', 'clavilux', 'serve', '--profile', 'chat'], chat]);
    // It is no project: it is not among the recent ones, and it cannot be started as one.
    expect(await shell.invoke('recent-projects')).toEqual([]);
    await expect(shell.invoke('start', { cwd: chat })).rejects.toThrow('native folder dialog');
    // Where the home of the program is elsewhere, the folder of a chat is beside it there.
    const elsewhere = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python, CLAVILUX_HOME: path.resolve('/data/.clavilux') });
    expect((await elsewhere.invoke('start-chat')).cwd).toBe(path.join(path.resolve('/data'), 'Clavilux', 'chat'));
  });

  it('starts a chat after the project that runs has stopped, and a replay for it as for a project', async () => {
    const shell = await shellHarness();
    const project = await shell.select('/selected-project');
    await shell.invoke('start', { cwd: project });
    const started = await shell.invoke('start-chat');
    expect(started.mode).toBe('mock');
    expect(shell.children[0].stdin.end).toHaveBeenCalledOnce();
    expect(shell.peakLive()).toBe(1);
    // A replay takes no profile.
    expect(shell.spawn.mock.calls.at(-1)![1]).toEqual(shell.spawn.mock.calls[0][1]);
    expect(shell.children[1].cwd).toBe(started.cwd);
  });

  it('starts a chat with what the service is given, and no profile where the command does not serve', async () => {
    const serves = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python, CLAVILUX_SERVICE_ARGS: JSON.stringify(['-m', 'clavilux', 'serve', '--verbose']) });
    await serves.invoke('start-chat');
    expect(serves.spawn.mock.calls.at(-1)![1]).toEqual(['-m', 'clavilux', 'serve', '--verbose', '--profile', 'chat']);
    const other = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python, CLAVILUX_SERVICE_ARGS: JSON.stringify(['replay.py']) });
    await other.invoke('start-chat');
    expect(other.spawn.mock.calls.at(-1)![1]).toEqual(['replay.py']);
  });

  it('gives the agent of a project the tools of video where the user let it, from the next start, and never a chat', async () => {
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python });
    const env = () => shell.spawn.mock.calls.at(-1)![2].env;
    const project = await shell.select('/selected-project');
    expect(shell.invoke('video-tools')).toEqual({ on: false, now: null });
    await shell.invoke('start', { cwd: project });
    expect(env().CLAVILUX_VIDEO).toBeUndefined();
    expect(shell.invoke('video-tools')).toEqual({ on: false, now: false });
    // Turned on, it is kept, and the service that runs is still the one without them.
    expect(shell.invoke('set-video-tools', true)).toEqual({ on: true, now: false });
    expect(shell.preferences().videoTools).toBe(true);
    await shell.invoke('start', { cwd: project });
    expect(env().CLAVILUX_VIDEO).toBe('1');
    expect(shell.invoke('video-tools')).toEqual({ on: true, now: true });
    // A chat has no tools of video, whatever was chosen.
    await shell.invoke('start-chat');
    expect(env().CLAVILUX_VIDEO).toBeUndefined();
    expect(shell.invoke('video-tools')).toEqual({ on: true, now: null });
    // Only a yes is a yes.
    expect(shell.invoke('set-video-tools', 'yes')).toEqual({ on: false, now: null });
    expect(shell.preferences().videoTools).toBe(false);
    expect(() => shell.handlers.get('clavilux:set-video-tools')!(shell.unrelated, true)).toThrow('IPC sender');
    expect(shell.preferences().videoTools).toBe(false);
    // What was kept holds at the next start of the application, as far as it is a yes.
    expect((await shellHarness(JSON.stringify({ videoTools: true }))).invoke('video-tools')).toEqual({ on: true, now: null });
    expect((await shellHarness(JSON.stringify({ videoTools: 'true' }))).invoke('video-tools')).toEqual({ on: false, now: null });
  });

  it('keeps Unicode line and paragraph separators inside JSON even across UTF-8 chunks', async () => {
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python });
    const cwd = await shell.select('/work/project');
    await shell.invoke('start', { cwd });
    const doc = JSON.stringify({ text: 'a\u2028b\u2029c' });
    const data = Buffer.from(doc + '\r\n{}\n');
    for (const byte of data) shell.children[0].stdout.emit('data', Buffer.from([byte]));
    expect(shell.sent.filter(([channel]) => channel === 'clavilux:line')).toEqual([
      ['clavilux:line', doc], ['clavilux:line', '{}'],
    ]);
  });

  it('finishes closing as soon as the renderer stops the service', async () => {
    const shell = await shellHarness();
    await shell.invoke('start', { cwd: await shell.select('/selected-project') });
    const preventDefault = vi.fn();
    shell.window.emit('close', { preventDefault });
    expect(preventDefault).toHaveBeenCalled();
    expect(shell.sent.at(-1)?.[0]).toBe('clavilux:shutdown');
    await shell.invoke('stop');
    expect(shell.window.destroy).toHaveBeenCalledOnce();
    expect(shell.live()).toBe(0);
  });

  it('finishes quitting on macOS as soon as the renderer stops the service, where the system logs out or shuts down as where ⌘Q is pressed', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    await shell.invoke('start', { cwd: await shell.select('/selected-project') });
    // macOS asks the application to quit before it logs out or shuts down: Electron says so first, as for ⌘Q.
    const leaving = { preventDefault: vi.fn() };
    shell.app.emit('before-quit', leaving);
    expect(leaving.preventDefault).toHaveBeenCalledOnce();
    expect(shell.sent.at(-1)?.[0]).toBe('clavilux:shutdown');
    await shell.invoke('stop');
    expect(shell.window.destroy).toHaveBeenCalledOnce();
    expect(shell.live()).toBe(0);
    expect(shell.app.quit).toHaveBeenCalledOnce();
  });
});

describe('Electron window and the world', () => {
  it('opens no other window, goes to no other page and holds no page inside its own', async () => {
    const shell = await shellHarness();
    const page = shell.window.webContents;
    expect(page.setWindowOpenHandler).toHaveBeenCalledOnce();
    expect(page.setWindowOpenHandler.mock.calls[0][0]({ url: 'https://example.com' })).toEqual({ action: 'deny' });
    for (const happening of ['will-navigate', 'will-attach-webview']) {
      const event = { preventDefault: vi.fn() };
      page.emit(happening, event);
      expect(event.preventDefault).toHaveBeenCalledOnce();
    }
  });
});

describe('Electron fixed local music reader', () => {
  it('reads only the fixed music asset, ignoring renderer path arguments', async () => {
    const shell = await shellHarness();
    const music = await shell.invoke('local-music', '/unrelated-secret');
    expect(shell.disk.open).toHaveBeenCalledWith(path.resolve('/clavilux-test/userData/music/somnias-a-luna.m4a'), 'r');
    expect(music.name).toBe('Somnias a Luna');
    expect(music.mimeType).toBe('audio/mp4');
    expect(Array.from(new Uint8Array(music.bytes))).toEqual([1, 2, 3]);
    expect(shell.file.close).toHaveBeenCalledOnce();
  });

  it('returns null for an absent asset and rejects redirected or oversized files', async () => {
    const shell = await shellHarness();
    shell.disk.realpath.mockRejectedValueOnce(Object.assign(new Error('missing'), { code: 'ENOENT' }));
    await expect(shell.invoke('local-music')).resolves.toBeNull();
    shell.disk.realpath.mockResolvedValueOnce(path.resolve('/outside-music.m4a'));
    await expect(shell.invoke('local-music')).rejects.toThrow('application music folder');
    expect(shell.disk.open).not.toHaveBeenCalled();
    shell.file.stat.mockResolvedValueOnce({ isFile: () => true, size: 65 * 1024 * 1024 });
    await expect(shell.invoke('local-music')).rejects.toThrow('too large');
    expect(shell.file.readFile).not.toHaveBeenCalled();
    expect(shell.file.close).toHaveBeenCalledOnce();
  });
});

describe('Electron window themes', () => {
  // The bar of the window is drawn by the shell, in the furthest surface of the page and its text.
  const bar = (theme: string) => ({
    color: themeColour(theme, 'ink-0'), symbolColor: themeColour(theme, 'moon-0'), height: 40,
  });

  it('opens in the theme that the page begins with, so that nothing flashes before the page is drawn', async () => {
    const shell = await shellHarness();
    expect(shell.window.options.backgroundColor).toBe(themeColour(themes[0], 'ink-0'));
    expect(shell.window.options.titleBarOverlay).toEqual(bar(themes[0]));
  });

  it('draws the bar of the window in the colours of each theme of the page', async () => {
    const shell = await shellHarness();
    for (const theme of themes) {
      shell.invoke('set-theme', theme);
      expect(shell.window.setTitleBarOverlay).toHaveBeenLastCalledWith(bar(theme));
      expect(shell.window.setBackgroundColor).toHaveBeenLastCalledWith(bar(theme).color);
    }
    expect(shell.window.setTitleBarOverlay).toHaveBeenCalledTimes(themes.length);
  });

  it('refuses a theme that it does not know, and leaves the window as it is', async () => {
    const shell = await shellHarness();
    for (const theme of ['frostlight', 'silvermoon', '', 'MOONVEIL', '__proto__', 'constructor', 'toString', undefined, null, 7]) {
      expect(() => shell.invoke('set-theme', theme)).toThrow('Unknown application theme.');
    }
    expect(shell.window.setTitleBarOverlay).not.toHaveBeenCalled();
    expect(shell.window.setBackgroundColor).not.toHaveBeenCalled();
  });

  it('takes a theme only from its own window', async () => {
    const shell = await shellHarness();
    const unrelatedFrame = { sender: shell.event.sender, senderFrame: { url: shell.event.senderFrame.url } };
    expect(() => shell.handlers.get('clavilux:set-theme')!(unrelatedFrame, themes[0])).toThrow('IPC sender');
    expect(shell.window.setTitleBarOverlay).not.toHaveBeenCalled();
  });
});

describe('the themes of the user\'s own', () => {
  /** The text of the file of a theme, with whatever is given over what makes it one. */
  const themeText = (given: Record<string, unknown> = {}) => JSON.stringify({
    'clavilux-theme': 1, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' }, ...given,
  });
  const inFolder = (name: string) => path.join(themesFolder, name);
  const bar = (theme: string) => ({ color: themeColour(theme, 'ink-0'), symbolColor: themeColour(theme, 'moon-0'), height: 40 });
  const sakura = { 'sakura.json': themeText({ colors: { 'ink-0': '#FBF5F6', 'moon-0': '#2a1b20cc', accent: '#d0567f' } }) };

  it('are listed from their folder as they are read, and the folder is watched from then on', async () => {
    const shell = await shellHarness(undefined, {}, {
      themes: {
        ...sakura, 'broken.json': '{', 'odd.json': themeText({ colors: { glow: '#ffffff', accent: 'red', ok: '#0A0' } }),
        'Upper.json': themeText(), 'notes.txt': 'not a theme',
      },
    });
    expect(shell.themeFs.watch).not.toHaveBeenCalled();
    expect(await shell.invoke('themes')).toEqual({
      folder: themesFolder,
      themes: [
        { id: 'broken', usable: false, why: 'json' },
        { id: 'odd', usable: true, name: 'Sakura', base: 'moonwhite', colors: { ok: '#00aa00' }, problems: [{ key: 'glow', why: 'unknown' }, { key: 'accent', why: 'value' }] },
        { id: 'sakura', usable: true, name: 'Sakura', base: 'moonwhite', colors: { 'ink-0': '#fbf5f6', 'moon-0': '#2a1b20cc', accent: '#d0567f' }, problems: [] },
        { id: 'Upper.json', usable: false, why: 'filename' },
      ],
    });
    expect(shell.themeFs.mkdirSync).toHaveBeenCalledWith(themesFolder, { recursive: true });
    expect(shell.themeWatches.map(watching => watching.folder)).toEqual([themesFolder]);
    // Listed again, the folder is watched by the one watch.
    await shell.invoke('themes');
    expect(shell.themeWatches).toHaveLength(1);
    // A watch that failed is made again at the next listing.
    shell.themeWatches[0].emit('error', new Error('The folder went away.'));
    expect(shell.themeWatches[0].close).toHaveBeenCalled();
    await shell.invoke('themes');
    expect(shell.themeWatches).toHaveLength(2);
  });

  it('tell the page once a change in their folder has settled', async () => {
    vi.useFakeTimers();
    try {
      const shell = await shellHarness();
      await shell.invoke('themes');
      const told = () => shell.sent.filter(([channel]) => channel === 'clavilux:themes').length;
      for (let at = 0; at < 3; at += 1) shell.themeWatches[0].changed();
      await vi.advanceTimersByTimeAsync(199);
      expect(told()).toBe(0);
      await vi.advanceTimersByTimeAsync(1);
      expect(told()).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('are kept as the application writes a theme, beside their place first, each new one in a file of its own', async () => {
    const shell = await shellHarness();
    const kept = await shell.invoke('theme-save', { id: null, name: ' Sakura Night ', base: 'moonwhite', colors: { accent: '#D0567F', ok: '#0a0' } });
    expect(kept).toEqual({ id: 'sakura-night', usable: true, name: 'Sakura Night', base: 'moonwhite', colors: { accent: '#d0567f', ok: '#00aa00' }, problems: [] });
    const text = `${JSON.stringify({ 'clavilux-theme': 1, name: 'Sakura Night', base: 'moonwhite', colors: { accent: '#d0567f', ok: '#00aa00' } }, null, 2)}\n`;
    expect(shell.themeDisk.get(inFolder('sakura-night.json'))).toBe(text);
    expect(shell.themeFs.writeFileSync).toHaveBeenCalledWith(inFolder('sakura-night.json.tmp'), text, 'utf8');
    expect(shell.themeFs.renameSync).toHaveBeenCalledWith(inFolder('sakura-night.json.tmp'), inFolder('sakura-night.json'));
    expect(shell.themeDisk.has(inFolder('sakura-night.json.tmp'))).toBe(false);
    // Another new one of the same name has a file of its own; one that was edited keeps its file.
    expect((await shell.invoke('theme-save', { id: null, name: 'Sakura night', base: 'moonveil', colors: {} })).id).toBe('sakura-night-2');
    expect((await shell.invoke('theme-save', { id: 'sakura-night', name: 'Renamed', base: 'moonveil', colors: {} })).id).toBe('sakura-night');
    expect(JSON.parse(shell.themeDisk.get(inFolder('sakura-night.json'))!).name).toBe('Renamed');
    // A name of no ASCII letters gives a file named `theme`.
    expect((await shell.invoke('theme-save', { id: null, name: '樱花', base: 'moonveil', colors: {} })).id).toBe('theme');
  });

  it('are refused whole where anything that the page hands over to be kept is wrong, and nothing is written', async () => {
    const shell = await shellHarness();
    const good = { id: null, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' } };
    for (const asked of [
      undefined, null, 'sakura', { ...good, name: '' }, { ...good, name: 'n'.repeat(61) }, { ...good, base: 'frostlight' },
      { ...good, colors: { accent: 'red' } }, { ...good, colors: { accent: 'url(x)' } }, { ...good, colors: { accent: '#fff;}' } },
      { ...good, colors: { glow: '#ffffff' } }, { ...good, colors: JSON.parse('{"__proto__": "#ffffff"}') }, { ...good, colors: { constructor: '#fff' } },
      { ...good, id: '../sakura' }, { ...good, id: 'Sakura' }, { ...good, id: 'a/b' }, { ...good, id: 7 },
    ]) {
      expect(() => shell.invoke('theme-save', asked), JSON.stringify(asked)).toThrow();
    }
    expect(shell.themeFs.writeFileSync).not.toHaveBeenCalled();
    expect(shell.themeDisk.size).toBe(0);
  });

  it('go to the trash of the system when they are deleted, and nothing outside their folder does', async () => {
    const shell = await shellHarness(undefined, {}, { themes: sakura });
    await shell.invoke('theme-delete', 'sakura');
    expect(shell.system.trashItem).toHaveBeenCalledExactlyOnceWith(inFolder('sakura.json'));
    expect(shell.themeDisk.has(inFolder('sakura.json'))).toBe(false);
    for (const id of ['../sakura', 'a/b', '..\\preferences', '', 'Sakura', 'sakura.json', null, 7, { id: 'sakura' }]) {
      await expect((async () => shell.invoke('theme-delete', id))(), String(id)).rejects.toThrow('A theme is named by its file.');
    }
    expect(shell.system.trashItem).toHaveBeenCalledOnce();
  });

  it('are imported from a file that the user chose, and kept as the application writes a theme', async () => {
    const shell = await shellHarness(undefined, {}, { themes: { 'sakura.json': themeText() } });
    const chosen = path.resolve('/downloads/Sakura.json');
    shell.themeDisk.set(chosen, `﻿${themeText({ colors: { ACCENT: '#fff', accent: '#ABC' }, comment: 'by a friend' })}`);
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [chosen] });
    expect(await shell.invoke('theme-import', { language: 'zh-CN' }))
      .toEqual({ imported: true, id: 'sakura-2', name: 'Sakura', problems: [{ key: 'ACCENT', why: 'unknown' }] });
    expect(shell.themeDisk.get(inFolder('sakura-2.json')))
      .toBe(`${JSON.stringify({ 'clavilux-theme': 1, name: 'Sakura', base: 'moonwhite', colors: { accent: '#aabbcc' } }, null, 2)}\n`);
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options).toEqual({
      title: '导入主题', properties: ['openFile'],
      filters: [{ name: '主题', extensions: ['json'] }, { name: '所有文件', extensions: ['*'] }],
    });
    // Nothing chosen, nothing kept.
    expect(await shell.invoke('theme-import', { language: 'en' })).toBeNull();
    // A file that is no theme is said to be none, and is not kept.
    shell.themeDisk.set(chosen, themeText({ base: 'frostlight' }));
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [chosen] });
    expect(await shell.invoke('theme-import', { language: 'en' })).toEqual({ imported: false, why: 'base' });
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [path.resolve('/downloads/gone.json')] });
    expect(await shell.invoke('theme-import', { language: 'en' })).toEqual({ imported: false, why: 'unreadable' });
    expect([...shell.themeDisk.keys()].filter(file => path.dirname(file) === themesFolder).sort())
      .toEqual([inFolder('sakura-2.json'), inFolder('sakura.json')]);
  });

  it('are exported where Save As says, as the application writes a theme', async () => {
    const shell = await shellHarness(undefined, {}, { themes: { 'sakura.json': `﻿${themeText({ colors: { accent: '#ABC', glow: '#fff' } })}`, 'broken.json': '{' } });
    const to = path.resolve('/shared/sakura.json');
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: to });
    expect(await shell.invoke('theme-export', { id: 'sakura', language: 'ja' })).toBe(true);
    expect(shell.themeDisk.get(to)).toBe(`${JSON.stringify({ 'clavilux-theme': 1, name: 'Sakura', base: 'moonwhite', colors: { accent: '#aabbcc' } }, null, 2)}\n`);
    const [over, options] = shell.dialog.showSaveDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options).toEqual({
      title: 'テーマを書き出す', defaultPath: 'sakura.json', filters: [{ name: 'テーマ', extensions: ['json'] }], properties: ['showOverwriteConfirmation'],
    });
    expect(await shell.invoke('theme-export', { id: 'sakura', language: 'en' })).toBe(false);
    for (const id of ['broken', 'gone']) {
      await expect((async () => shell.invoke('theme-export', { id, language: 'en' }))()).rejects.toThrow('cannot be used');
    }
    await expect((async () => shell.invoke('theme-export', { id: '../preferences', language: 'en' }))()).rejects.toThrow('A theme is named by its file.');
    expect(shell.dialog.showSaveDialog).toHaveBeenCalledTimes(2);
  });

  it('have their folder opened, made where it is not there', async () => {
    const shell = await shellHarness();
    await shell.invoke('theme-folder');
    expect(shell.themeFs.mkdirSync).toHaveBeenCalledWith(themesFolder, { recursive: true });
    expect(shell.system.openPath).toHaveBeenCalledWith(themesFolder);
    shell.system.openPath.mockResolvedValueOnce('No application opens it.');
    await expect((async () => shell.invoke('theme-folder'))()).rejects.toThrow('No application opens it.');
  });

  it('draw the bar of the window in the surface and the text that they name, and are kept for the next start', async () => {
    const shell = await shellHarness(undefined, {}, { themes: { ...sakura, 'accent.json': themeText({ base: 'moonveil' }) } });
    shell.invoke('set-theme', 'custom:sakura');
    // What lets something through is drawn as if it did not.
    const drawn = { color: '#fbf5f6', symbolColor: '#2a1b20', height: 40 };
    expect(shell.window.setTitleBarOverlay).toHaveBeenLastCalledWith(drawn);
    expect(shell.window.setBackgroundColor).toHaveBeenLastCalledWith('#fbf5f6');
    expect(shell.preferences().theme).toBe('custom:sakura');
    // One that names neither is drawn in its base.
    shell.invoke('set-theme', 'custom:accent');
    expect(shell.window.setTitleBarOverlay).toHaveBeenLastCalledWith(bar('moonveil'));
    // The windows that open later wear it.
    shell.invoke('set-theme', 'custom:sakura');
    expect(await shell.invoke('engine-scopes-window', { open: true, loaded: false, language: 'en' })).toEqual({ open: true });
    const scopes = shell.windows.at(-1);
    expect(scopes.options.backgroundColor).toBe('#fbf5f6');
    expect(shell.handlers.get('clavilux-scopes:context')!({ sender: scopes.webContents, senderFrame: scopes.webContents.mainFrame })).toMatchObject({
      theme: { base: 'moonwhite', colors: { 'ink-0': '#fbf5f6', 'moon-0': '#2a1b20cc', accent: '#d0567f' } },
    });
  });

  it('are refused where their file is gone or cannot be used, and the window stays as it is', async () => {
    const shell = await shellHarness(undefined, {}, { themes: { 'broken.json': '{', 'old.json': themeText({ 'clavilux-theme': 2 }) } });
    for (const theme of ['custom:broken', 'custom:old', 'custom:gone', 'custom:', 'custom:../x', 'custom:Sakura', 'custom:constructor/..']) {
      expect(() => shell.invoke('set-theme', theme), theme).toThrow('Unknown application theme.');
    }
    expect(shell.window.setTitleBarOverlay).not.toHaveBeenCalled();
    expect(shell.preferences()).toBeNull();
  });

  it('draw the bar while one is being made in two colours in hex, and in nothing else', async () => {
    const shell = await shellHarness();
    shell.invoke('theme-preview', { color: '#FBF5F6', symbolColor: '#2a1b20cc', more: 'url(x)' });
    expect(shell.window.setTitleBarOverlay).toHaveBeenLastCalledWith({ color: '#fbf5f6', symbolColor: '#2a1b20', height: 40 });
    expect(shell.window.setBackgroundColor).toHaveBeenLastCalledWith('#fbf5f6');
    for (const asked of [
      undefined, null, {}, { color: '#fbf5f6' }, { color: 'red', symbolColor: '#000000' }, { color: '#fbf5f6', symbolColor: 'url(x)' },
      { color: '#fff;} body{', symbolColor: '#000000' }, { color: 'rgb(1 2 3)', symbolColor: '#000' }, { color: 0xfbf5f6, symbolColor: '#000' },
    ]) {
      expect(() => shell.invoke('theme-preview', asked), JSON.stringify(asked)).toThrow('The bar of the window takes colours in hex.');
    }
    expect(shell.window.setTitleBarOverlay).toHaveBeenCalledOnce();
    // Nothing of it is kept.
    expect(shell.preferences()).toBeNull();
  });

  it('are reached from their own window only', async () => {
    const shell = await shellHarness(undefined, {}, { themes: sakura });
    const calls: [string, unknown][] = [
      ['themes', undefined], ['theme-save', { id: null, name: 'x', base: 'moonveil', colors: {} }], ['theme-delete', 'sakura'],
      ['theme-import', { language: 'en' }], ['theme-export', { id: 'sakura', language: 'en' }], ['theme-folder', undefined],
      ['theme-preview', { color: '#000000', symbolColor: '#ffffff' }], ['set-theme', 'custom:sakura'],
    ];
    for (const [name, asked] of calls) {
      await expect((async () => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated, asked))(), name).rejects.toThrow('IPC sender');
    }
    expect(shell.system.trashItem).not.toHaveBeenCalled();
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    expect(shell.themeFs.writeFileSync).not.toHaveBeenCalled();
    expect(shell.window.setTitleBarOverlay).not.toHaveBeenCalled();
  });

  it('open the window in the one that was chosen last, and the other windows too', async () => {
    const shell = await shellHarness(JSON.stringify({ theme: 'custom:sakura' }), { CLAVILUX_SERVICE_EXECUTABLE: python }, { themes: sakura });
    expect(shell.window.options.backgroundColor).toBe('#fbf5f6');
    expect(shell.window.options.titleBarOverlay).toEqual({ color: '#fbf5f6', symbolColor: '#2a1b20', height: 40 });
    // Nothing is written while it can be used.
    expect(shell.writeFileSync).not.toHaveBeenCalled();
    shell.setup.answer = () => ({ out: '{"use": null, "services": []}\n', code: 0 });
    void shell.invoke('set-up-service', { language: 'en' });
    await Promise.resolve();
    expect(shell.keyWindow().options.backgroundColor).toBe('#fbf5f6');
    expect((await shell.asKeyWindow('context')).theme).toEqual({ base: 'moonwhite', colors: { 'ink-0': '#fbf5f6', 'moon-0': '#2a1b20cc', accent: '#d0567f' } });
  });

  it.each([
    ['whose file is gone', {}, 'moonveil'],
    ['whose file cannot be used', { 'sakura.json': themeText({ 'clavilux-theme': 2 }) }, 'moonwhite'],
    ['whose file is no JSON', { 'sakura.json': '{"base": "moonwhite"' }, 'moonveil'],
  ])('open in the base of one %s, and keep that', async (_what, files, base) => {
    const shell = await shellHarness(JSON.stringify({ theme: 'custom:sakura', recent: [] }), {}, { themes: files });
    expect(shell.window.options.titleBarOverlay).toEqual(bar(base));
    expect(shell.preferences().theme).toBe(base);
  });
});

describe('the window on each system', () => {
  it('leaves the buttons of Windows over the right end of the bar, and the menu as it is', async () => {
    const shell = await shellHarness();
    expect(shell.window.options.titleBarStyle).toBe('hidden');
    expect(shell.window.options.titleBarOverlay).toEqual(expect.objectContaining({ height: 40 }));
    expect(shell.window.options).not.toHaveProperty('trafficLightPosition');
    expect(shell.menu.setApplicationMenu).not.toHaveBeenCalled();
    expect(shell.window.setSheetOffset).not.toHaveBeenCalled();
    expect(shell.app.dock.setIcon).not.toHaveBeenCalled();
  });

  it('stands the buttons of macOS at the left end of the bar, in the middle of its height', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    expect(shell.window.options.titleBarStyle).toBe('hidden');
    expect(shell.window.options).not.toHaveProperty('titleBarOverlay');
    expect(shell.window.options.trafficLightPosition).toEqual({ x: 16, y: 13 });
    // A sheet, such as the dialog for a folder, comes down from under the bar that the page draws.
    expect(shell.window.setSheetOffset).toHaveBeenCalledWith(40);
    // The page draws the whole bar there: a theme changes what lies behind it, and no overlay.
    shell.invoke('set-theme', 'moonwhite');
    expect(shell.window.setBackgroundColor).toHaveBeenLastCalledWith(themeColour('moonwhite', 'ink-0'));
    expect(shell.window.setTitleBarOverlay).not.toHaveBeenCalled();
  });

  it('has the page leave room in its bar where the buttons of each system stand', () => {
    // The page names the system in the frame of the window, and says when it is in full screen.
    const bar = readFileSync(new URL('../src/ui/shell.css', import.meta.url), 'utf8');
    expect(blockOf(bar, '.window[data-native] .titlebar')).toContain('padding-right: 148px;');
    const mac = blockOf(bar, ".window[data-native='darwin'] .titlebar");
    expect(mac).toContain('padding-left: 84px;');
    expect(mac).toContain('padding-right: var(--s4);');
    expect(blockOf(bar, ".window[data-native='darwin'][data-full-screen] .titlebar")).toContain('padding-left: var(--s4);');
  });

  /**
   * The menus that Electron 41 makes on macOS for the roles appMenu, fileMenu, editMenu and windowMenu, as
   * `lib/browser/api/menu-item-roles.ts` in the framework of `node_modules/electron` has them. An item with a role takes its
   * key from the role there: ⌘H hides the application, ⌥⌘H the others and ⌘Q quits it, ⌘W closes the window, ⌘Z undoes,
   * ⇧⌘Z redoes, ⌘X, ⌘C, ⌘V and ⌥⇧⌘V cut, copy and paste, ⌘A selects all and ⌘M minimizes.
   */
  const editAction = (accelerator: string) => ({ accelerator, registerAccelerator: false, click: expect.any(Function) });
  const ELECTRON_MENUS: Record<string, unknown[]> = {
    appMenu: [
      { role: 'about' }, { type: 'separator' }, { accelerator: 'Command+,', click: expect.any(Function) }, { type: 'separator' }, { role: 'services' }, { type: 'separator' },
      { role: 'hide' }, { role: 'hideOthers' }, { role: 'unhide' }, { type: 'separator' }, { role: 'quit' },
    ],
    fileMenu: [{ role: 'close' }],
    editMenu: [
      editAction('Command+Z'), editAction('Command+Shift+Z'), { type: 'separator' }, editAction('Command+X'), editAction('Command+C'), editAction('Command+V'),
      { role: 'pasteAndMatchStyle' }, editAction('Backspace'), editAction('Command+A'), { type: 'separator' },
      {
        label: 'Substitutions',
        submenu: [
          { role: 'showSubstitutions' }, { type: 'separator' }, { role: 'toggleSmartQuotes' }, { role: 'toggleSmartDashes' },
          { role: 'toggleTextReplacement' },
        ],
      },
      { label: 'Speech', submenu: [{ role: 'startSpeaking' }, { role: 'stopSpeaking' }] },
    ],
    windowMenu: [{ role: 'minimize' }, { role: 'zoom' }, { type: 'separator' }, { role: 'front' }],
  };
  /**
   * The labels of the menu of macOS in each language that the interface speaks, menu by menu, with a dash for a separator.
   * The English ones are those that Electron gives the roles itself, and the others are the words of macOS in that language,
   * the switch of the full screen as AVKit words it. Only the switch of the tools of the page is put together from them.
   */
  const MENU_LABELS: Record<string, unknown[]> = {
    en: [
      ['Clavilux', ['About Clavilux', '-', 'Settings…', '-', 'Services', '-', 'Hide Clavilux', 'Hide Others', 'Show All', '-', 'Quit Clavilux']],
      ['File', ['Close Window']],
      ['Edit', [
        'Undo', 'Redo', '-', 'Cut', 'Copy', 'Paste', 'Paste and Match Style', 'Delete', 'Select All', '-',
        ['Substitutions', ['Show Substitutions', '-', 'Smart Quotes', 'Smart Dashes', 'Text Replacement']],
        ['Speech', ['Start Speaking', 'Stop Speaking']],
      ]],
      ['View', ['Actual Size', 'Zoom In', 'Zoom In', 'Zoom Out', '-', 'Toggle Full Screen', '-', 'Toggle Developer Tools']],
      ['Window', ['Minimize', 'Zoom', '-', 'Bring All to Front']],
    ],
    'zh-CN': [
      ['Clavilux', ['关于 Clavilux', '-', '设置…', '-', '服务', '-', '隐藏 Clavilux', '隐藏其他', '全部显示', '-', '退出 Clavilux']],
      ['文件', ['关闭窗口']],
      ['编辑', [
        '撤销', '重做', '-', '剪切', '拷贝', '粘贴', '粘贴并匹配样式', '删除', '全选', '-',
        ['替换', ['显示替换', '-', '智能引号', '智能破折号', '文本替换']],
        ['语音', ['开始朗读', '停止朗读']],
      ]],
      ['显示', ['实际大小', '放大', '放大', '缩小', '-', '切换全屏幕', '-', '切换开发者工具']],
      ['窗口', ['最小化', '缩放', '-', '前置全部窗口']],
    ],
    ja: [
      ['Clavilux', ['Clavilux について', '-', '設定…', '-', 'サービス', '-', 'Clavilux を非表示', 'ほかを非表示', 'すべてを表示', '-', 'Clavilux を終了']],
      ['ファイル', ['ウインドウを閉じる']],
      ['編集', [
        '取り消す', 'やり直す', '-', 'カット', 'コピー', 'ペースト', 'ペーストしてスタイルを合わせる', '削除', 'すべてを選択', '-',
        ['自動置換', ['自動置換を表示', '-', 'スマート引用符', 'スマートダッシュ記号', 'テキストの置換']],
        ['スピーチ', ['読み上げを開始', '読み上げを停止']],
      ]],
      ['表示', ['実際のサイズ', '拡大', '拡大', '縮小', '-', 'フルスクリーンを切り替える', '-', 'デベロッパツールを切り替える']],
      ['ウインドウ', ['しまう', '拡大/縮小', '-', 'すべてを手前に移動']],
    ],
  };
  /** The labels of the items of a menu, as `MENU_LABELS` writes them. */
  const labelsOf = (items: any[]): unknown[] =>
    items.map(item => (item.type === 'separator' ? '-' : item.submenu ? [item.label, labelsOf(item.submenu)] : item.label));
  /** The menu of the application that the shell gave macOS last, as it was made. */
  const applicationMenuOf = (made: Awaited<ReturnType<typeof shellHarness>>) =>
    made.menu.setApplicationMenu.mock.calls.at(-1)![0].template as any[];

  it('gives macOS a menu that copies and pastes, closes and leaves, zooms the page, and has nothing that reloads it', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    expect(shell.menu.buildFromTemplate).toHaveBeenCalledOnce();
    const template = shell.menu.buildFromTemplate.mock.calls[0][0] as any[];
    // Each menu has a label in the language of the system, English here, and those that Electron makes keep their roles.
    expect(template.map(menu => menu.label)).toEqual(['Clavilux', 'File', 'Edit', 'View', 'Window']);
    expect(template.map(menu => menu.role)).toEqual(['appMenu', 'fileMenu', 'editMenu', undefined, 'windowMenu']);
    expect(shell.menu.setApplicationMenu).toHaveBeenCalledWith(shell.menu.buildFromTemplate.mock.results[0].value);
    // The menu View does what the keys of the menu that the window has no more do on Windows.
    const view = (made: typeof shell) => (made.menu.buildFromTemplate.mock.calls[0][0] as any[])[3].submenu as any[];
    const keys = (made: typeof shell) => view(made).map(item => item.accelerator ?? item.role ?? item.type);
    expect(keys(shell)).toEqual([
      'CommandOrControl+0', 'CommandOrControl+Plus', 'CommandOrControl+=', 'CommandOrControl+-', 'separator', 'togglefullscreen',
      'separator', 'Alt+CommandOrControl+I',
    ]);
    // Electron hands a click the item and the window in front, if there is one.
    const clickIn = (focused: unknown, accelerator: string) => {
      const item = view(shell).find(each => each.accelerator === accelerator);
      item.click(item, focused);
    };
    const click = (accelerator: string) => clickIn(shell.window, accelerator);
    const page = shell.window.webContents;
    // As on Windows, where the keys came to the main window alone, another window in front zooms nothing.
    clickIn(undefined, 'CommandOrControl+Plus');
    clickIn({ id: 2 }, 'CommandOrControl+Plus');
    expect(page.setZoomFactor).not.toHaveBeenCalled();
    click('CommandOrControl+Plus');
    // ⌘= zooms in as well, as Ctrl with = does on Windows, and is not shown beside ⌘+.
    expect(view(shell)[2]).toMatchObject({ visible: false, acceleratorWorksWhenHidden: true });
    click('CommandOrControl+=');
    expect(page.setZoomFactor.mock.calls).toEqual([[1.1], [1.25]]);
    // The page measures the viewer again: the pixels of the screen that it covers changed.
    const measured = () => shell.sent.filter(([channel]) => channel === 'clavilux:engine-event').map(([, value]) => value);
    expect(measured()).toEqual([{ kind: 'measure', session: null }, { kind: 'measure', session: null }]);
    click('CommandOrControl+-');
    click('CommandOrControl+0');
    expect(page.setZoomFactor.mock.calls.slice(2)).toEqual([[1.1], [1]]);
    expect(measured()).toHaveLength(4);
    click('Alt+CommandOrControl+I');
    expect(page.toggleDevTools).toHaveBeenCalledOnce();
    // Nothing in it loads the page again, and a package does not show the tools of its page either.
    expect(JSON.stringify(template)).not.toMatch(/reload/i);
    expect(page.reload).not.toHaveBeenCalled();
    const packaged = await shellHarness(undefined, {}, { platform: 'darwin', packaged: true });
    expect(keys(packaged)).toEqual(keys(shell).slice(0, 6));
  });

  it('keeps in the menu of macOS every item, separator and key of the menus that Electron makes, each with a label of its own', async () => {
    // An item without its label, as Electron makes the menus.
    const unlabelled = (items: any[]): unknown[] =>
      items.map(({ label: _label, ...item }) => (item.submenu ? { ...item, submenu: unlabelled(item.submenu) } : item));
    // Whether every item but a separator, and every menu, has a label: none is left to Electron, which speaks English alone.
    const labelled = (items: any[]): boolean => items.every(item => item.type === 'separator'
      || (typeof item.label === 'string' && item.label !== '' && (item.submenu === undefined || labelled(item.submenu))));
    for (const locale of ['en-US', 'zh-CN', 'ja-JP']) {
      const shell = await shellHarness(undefined, {}, { platform: 'darwin', locale });
      const template = applicationMenuOf(shell);
      expect(template.filter(menu => menu.role !== undefined).map(menu => menu.role)).toEqual(Object.keys(ELECTRON_MENUS));
      // Each item keeps its role and names no key of its own, so that it has the key that Electron gives its role.
      for (const menu of template.filter(each => each.role !== undefined)) {
        expect(unlabelled(menu.submenu), `${menu.role} in ${locale}`).toEqual(unlabelled(ELECTRON_MENUS[menu.role]));
      }
      expect(labelled(template), locale).toBe(true);
    }
    // In English each item has the label that Electron gives its role, so that nothing changes for an English menu.
    expect(labelsOf(applicationMenuOf(await shellHarness(undefined, {}, { platform: 'darwin' })))).toEqual(MENU_LABELS.en);
  });

  it('speaks in the menu of macOS the language that the page said last, or that of the system, and speaks another at once', async () => {
    // What the page said last holds at the start, whatever the system speaks.
    const kept = await shellHarness(JSON.stringify({ language: 'zh-CN' }), {}, { platform: 'darwin', locale: 'ja-JP' });
    expect(labelsOf(applicationMenuOf(kept))).toEqual(MENU_LABELS['zh-CN']);
    // Before the page has said one, the menu speaks the language of the system.
    const japanese = await shellHarness(undefined, {}, { platform: 'darwin', locale: 'ja-JP' });
    expect(labelsOf(applicationMenuOf(japanese))).toEqual(MENU_LABELS.ja);
    // The page says another, and the menu is made again in it, as the menu of the tray is.
    await kept.invoke('set-language', 'ja');
    expect(kept.menu.setApplicationMenu).toHaveBeenCalledTimes(2);
    expect(labelsOf(applicationMenuOf(kept))).toEqual(MENU_LABELS.ja);
    await kept.invoke('set-language', 'en');
    expect(labelsOf(applicationMenuOf(kept))).toEqual(MENU_LABELS.en);
    // The menu View made again zooms the window in front as the first did.
    const zoomIn = applicationMenuOf(kept)[3].submenu.find((item: any) => item.accelerator === 'CommandOrControl+Plus');
    zoomIn.click(zoomIn, kept.window);
    expect(kept.window.webContents.setZoomFactor).toHaveBeenCalledWith(1.1);
    // A language that the shell does not speak changes nothing.
    await expect((async () => kept.invoke('set-language', 'fr'))()).rejects.toThrow('Unknown language of the page');
    expect(kept.menu.setApplicationMenu).toHaveBeenCalledTimes(3);
    // Windows and Linux have no menu of the application, whatever the page says.
    for (const platform of ['win32', 'linux'] as const) {
      const elsewhere = await shellHarness(undefined, {}, { platform, locale: 'zh-CN' });
      await elsewhere.invoke('set-language', 'ja');
      expect(elsewhere.menu.setApplicationMenu, platform).not.toHaveBeenCalled();
    }
  });

  it('has words for the menu of macOS in every language that the tray speaks, with the same items as in English', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    // The words of the tray and those of the menu, as the script of the shell holds them, by language.
    const tray = shell.inShell('WORDS') as Record<string, unknown>;
    const menu = shell.inShell('MENU_WORDS') as Record<string, Record<string, unknown>>;
    expect(Object.keys(menu).sort()).toEqual(Object.keys(tray).sort());
    // Each item of the menu has its words in each language, as text, or as a function of the name of the application.
    const items = (language: string) => Object.fromEntries(Object.entries(menu[language]).map(([item, words]) => [item, typeof words]));
    for (const language of Object.keys(tray)) expect(items(language), language).toEqual(items('en'));
  });

  it('makes the menu of macOS in English where it has no words for the language of the tray, and opens the window', async () => {
    // As where the words of a language were given to the tray alone: the menu has none for Japanese, which the system speaks.
    const forgotten = (_app: EventEmitter, inShell: (code: string) => unknown) => { inShell('delete MENU_WORDS.ja'); };
    const shell = await shellHarness(undefined, {}, { platform: 'darwin', locale: 'ja-JP', beforeReady: forgotten });
    expect(shell.window).toBeDefined();
    expect(labelsOf(applicationMenuOf(shell))).toEqual(MENU_LABELS.en);
    // The page says that language, and the menu is made again in English, while the tray speaks the language still.
    await shell.invoke('set-language', 'ja');
    expect(shell.menu.setApplicationMenu).toHaveBeenCalledTimes(2);
    expect(labelsOf(applicationMenuOf(shell))).toEqual(MENU_LABELS.en);
    expect(shell.inShell('trayWords().quit')).toBe('Clavilux を終了');
  });

  it('gives the Dock the dove in development, where a package has its own icon', async () => {
    const development = await shellHarness(undefined, {}, { platform: 'darwin' });
    expect(development.app.dock.setIcon).toHaveBeenCalledWith(path.resolve(path.dirname(mainPath), '../dist/clavilux-icon.png'));
    const packaged = await shellHarness(undefined, {}, { platform: 'darwin', packaged: true });
    expect(packaged.app.dock.setIcon).not.toHaveBeenCalled();
  });

  it('tells the page on macOS when the window goes into full screen and out of it', async () => {
    const mac = await shellHarness(undefined, {}, { platform: 'darwin' });
    mac.window.emit('enter-full-screen');
    mac.window.emit('leave-full-screen');
    expect(mac.sent).toEqual([['clavilux:full-screen', true], ['clavilux:full-screen', false]]);
    const windows = await shellHarness();
    windows.window.emit('enter-full-screen');
    expect(windows.sent).toEqual([]);
  });
});

describe('the service of a package', () => {
  const windowsPython = path.join(resources, 'python', 'python.exe');
  const macPython = path.join(resources, 'python', 'bin', 'python3');
  // The PATH of an application that is opened from the Finder, and what is added to it where the login shell says nothing.
  const finder = '/usr/bin:/bin:/usr/sbin:/sbin';
  const added = `${finder}:/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/local/sbin`;
  // The service is told where to write what its task does, for the pet.
  const pet = { CLAVILUX_PET_STATE: path.resolve('/clavilux-test/userData/pet-state.json') };
  // And the engine of the studio that the package brings, which its agent reaches the studio through, with the ffmpeg beside it;
  // on Windows, where the terms of the DirectX Shader Compiler beside it were not accepted, compiling with FXC.
  const windowsEngine = {
    CLAVILUX_ENGINE: path.join(resources, 'engine', 'clavilux-engine.exe'), CLAVILUX_FFMPEG_DIR: path.join(resources, 'engine'),
    CLAVILUX_DX12_COMPILER: 'fxc',
  };
  const macEngine = { CLAVILUX_ENGINE: path.join(resources, 'engine', 'clavilux-engine'), CLAVILUX_FFMPEG_DIR: path.join(resources, 'engine') };

  it('runs the Python that the package brings, and adds nothing for that Python to the environment', async () => {
    const env = { PATH: 'C:\\Windows', PYTHONPATH: 'C:\\elsewhere', USERPROFILE: 'C:\\Users\\a' };
    const shell = await shellHarness(undefined, env, { packaged: true });
    const cwd = await shell.select('/selected-project');
    await expect(shell.invoke('start', { cwd })).resolves.toEqual({ mode: 'service', cwd });
    const [executable, args, options] = shell.spawn.mock.calls[0];
    expect(executable).toBe(windowsPython);
    expect(args).toEqual(['-I', '-B', '-m', 'clavilux', 'serve']);
    // The commands of the agent inherit this environment. What keeps that Python to itself are its flags.
    expect(options.env).toEqual({ ...env, ...pet, ...windowsEngine });
    expect(shell.logins).toEqual([]);
  });

  it('sets services up with the same Python', async () => {
    const shell = await shellHarness(undefined, {}, { packaged: true });
    await shell.invoke('services');
    expect(shell.spawn.mock.calls[0][0]).toBe(windowsPython);
    expect(shell.spawn.mock.calls[0][1]).toEqual(['-I', '-B', '-m', 'clavilux', 'setup', '--list']);
  });

  it('never replays a recorded session, and says so where its Python is missing', async () => {
    const shell = await shellHarness(undefined, {}, { packaged: true });
    shell.absent.add(windowsPython);
    const cwd = await shell.select('/selected-project');
    await expect(shell.invoke('start', { cwd })).rejects.toThrow('This package has no service of its own.');
    await expect(shell.invoke('services')).rejects.toThrow('This package has no service of its own.');
    expect(shell.spawn).not.toHaveBeenCalled();
  });

  it('runs the program that is named instead, where one is', async () => {
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python }, { packaged: true });
    const cwd = await shell.select('/selected-project');
    await expect(shell.invoke('start', { cwd })).resolves.toEqual({ mode: 'service', cwd });
    expect(shell.spawn.mock.calls[0][0]).toBe(python);
    expect(shell.spawn.mock.calls[0][1]).toEqual(['-m', 'clavilux', 'serve']);
  });

  it('on macOS runs bin/python3, with the PATH that the login shell of the user says', async () => {
    const env = { SHELL: '/bin/bash', PATH: finder };
    const shell = await shellHarness(undefined, env, { platform: 'darwin', packaged: true });
    // The shell is asked once, as a terminal starts it, while the window opens.
    expect(shell.logins).toHaveLength(1);
    const [program, asked, options] = shell.spawn.mock.calls[0];
    expect(program).toBe('/bin/bash');
    const said = (name: string) => `printf '_CLAVILUX_${name}_%s_CLAVILUX_${name}_' "$${name}"`;
    expect(asked).toEqual(['-ilc', [
      'PATH', 'HTTPS_PROXY', 'https_proxy', 'HTTP_PROXY', 'http_proxy', 'ALL_PROXY', 'all_proxy', 'NO_PROXY', 'no_proxy',
    ].map(said).join('; ')]);
    expect(options.env).toEqual({ ...env, DISABLE_AUTO_UPDATE: 'true' });
    expect(options.stdio).toEqual(['ignore', 'pipe', 'ignore']);
    const cwd = await shell.select('/selected-project');
    await expect(shell.invoke('start', { cwd })).resolves.toEqual({ mode: 'service', cwd });
    const [executable, args, served] = shell.spawn.mock.calls[1];
    expect(executable).toBe(macPython);
    expect(args).toEqual(['-I', '-B', '-m', 'clavilux', 'serve']);
    expect(served.env).toEqual({ ...env, PATH: '/opt/homebrew/bin:/usr/bin:/bin', ...pet, ...macEngine });
    await shell.invoke('services');
    expect(shell.spawn.mock.calls[2][2].env.PATH).toBe('/opt/homebrew/bin:/usr/bin:/bin');
    expect(shell.logins).toHaveLength(1);
  });

  it('on macOS takes the proxy that the login shell sets, as a terminal has it', async () => {
    const written = 'Last login: Thu Oct 15 on ttys000\n_CLAVILUX_PATH_/opt/homebrew/bin:/usr/bin_CLAVILUX_PATH_'
      + '_CLAVILUX_HTTPS_PROXY__CLAVILUX_HTTPS_PROXY_'
      + '_CLAVILUX_https_proxy_http://127.0.0.1:7890_CLAVILUX_https_proxy_'
      + '_CLAVILUX_ALL_PROXY_socks5://127.0.0.1:7891_CLAVILUX_ALL_PROXY_'
      + '_CLAVILUX_NO_PROXY_ localhost,127.0.0.1 _CLAVILUX_NO_PROXY_'
      + '_CLAVILUX_no_proxy_   _CLAVILUX_no_proxy_';
    const env = { PATH: finder };
    const shell = await shellHarness(undefined, env, { platform: 'darwin', packaged: true, loginShell: written });
    const cwd = await shell.select('/selected-project');
    await shell.invoke('start', { cwd });
    // What is empty, or no more than blanks, is as good as not said.
    expect(shell.spawn.mock.calls.at(-1)![2].env).toEqual({
      PATH: '/opt/homebrew/bin:/usr/bin',
      https_proxy: 'http://127.0.0.1:7890',
      ALL_PROXY: 'socks5://127.0.0.1:7891',
      NO_PROXY: 'localhost,127.0.0.1',
      ...pet, ...macEngine,
    });
    await shell.invoke('services');
    expect(shell.spawn.mock.calls.at(-1)![2].env.https_proxy).toBe('http://127.0.0.1:7890');
  });

  it('on macOS keeps a proxy that the application was given, in whichever case it is written', async () => {
    const written = '_CLAVILUX_PATH_/usr/bin_CLAVILUX_PATH_'
      + '_CLAVILUX_HTTPS_PROXY_http://shell:1_CLAVILUX_HTTPS_PROXY__CLAVILUX_https_proxy_http://shell:2_CLAVILUX_https_proxy_'
      + '_CLAVILUX_http_proxy_http://shell:3_CLAVILUX_http_proxy_';
    const env = { PATH: finder, https_proxy: 'http://given:1', HTTP_PROXY: '' };
    const shell = await shellHarness(undefined, env, { platform: 'darwin', packaged: true, loginShell: written });
    const cwd = await shell.select('/selected-project');
    await shell.invoke('start', { cwd });
    // A variable that the application has empty is none: the shell fills it.
    expect(shell.spawn.mock.calls.at(-1)![2].env).toEqual({
      PATH: '/usr/bin', https_proxy: 'http://given:1', HTTP_PROXY: '', http_proxy: 'http://shell:3', ...pet, ...macEngine,
    });
  });

  it('on macOS takes a proxy from the login shell also where it says no PATH', async () => {
    const shell = await shellHarness(undefined, { PATH: finder }, {
      platform: 'darwin', packaged: true, loginShell: '_CLAVILUX_https_proxy_http://127.0.0.1:7890_CLAVILUX_https_proxy_',
    });
    const cwd = await shell.select('/selected-project');
    await shell.invoke('start', { cwd });
    expect(shell.spawn.mock.calls.at(-1)![2].env).toEqual({ PATH: added, https_proxy: 'http://127.0.0.1:7890', ...pet, ...macEngine });
  });

  it('on macOS asks zsh where no shell of the user is named by its path', async () => {
    for (const env of [{}, { SHELL: 'zsh' }, { SHELL: '' }] as Record<string, string>[]) {
      const shell = await shellHarness(undefined, env, { platform: 'darwin', packaged: true });
      expect(shell.spawn.mock.calls[0][0]).toBe('/bin/zsh');
    }
  });

  it.each([
    ['nothing', ''],
    ['no mark', '/opt/homebrew/bin:/usr/bin'],
    ['one mark only', '_CLAVILUX_PATH_/opt/homebrew/bin'],
    ['an empty PATH', '_CLAVILUX_PATH_ _CLAVILUX_PATH_'],
  ])('on macOS adds the usual places to the PATH where the login shell writes %s', async (_what, written) => {
    const shell = await shellHarness(undefined, { PATH: finder }, { platform: 'darwin', packaged: true, loginShell: written });
    const cwd = await shell.select('/selected-project');
    await shell.invoke('start', { cwd });
    expect(shell.spawn.mock.calls.at(-1)![2].env.PATH).toBe(added);
  });

  it('on macOS adds a usual place only where it is not in the PATH already', async () => {
    const env = { PATH: '/usr/local/bin:/usr/bin:/bin' };
    const shell = await shellHarness(undefined, env, { platform: 'darwin', packaged: true, loginShell: '' });
    const cwd = await shell.select('/selected-project');
    await shell.invoke('start', { cwd });
    expect(shell.spawn.mock.calls.at(-1)![2].env.PATH)
      .toBe('/usr/local/bin:/usr/bin:/bin:/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/sbin');
  });

  it('on macOS waits five seconds at most for a login shell that does not answer', async () => {
    vi.useFakeTimers();
    try {
      const shell = await shellHarness(undefined, { PATH: finder }, { platform: 'darwin', packaged: true, loginShell: null });
      const cwd = await shell.select('/selected-project');
      const started = shell.invoke('start', { cwd });
      const listed = shell.invoke('services');
      const signing = shell.invoke('github-sign-in');
      await vi.advanceTimersByTimeAsync(4_900);
      // Only the login shell has been started.
      expect(shell.spawn).toHaveBeenCalledOnce();
      await vi.advanceTimersByTimeAsync(200);
      await expect(started).resolves.toEqual({ mode: 'service', cwd });
      await expect(listed).resolves.toEqual({ use: null, services: [] });
      await expect(signing).resolves.toBeUndefined();
      expect(shell.logins[0].kill).toHaveBeenCalledOnce();
      const [served, setUp, signedIn] = ['serve', 'setup', 'github'].map(word => shell.spawn.mock.calls.find(([, args]) => args.includes(word))!);
      expect(served[2].env.PATH).toBe(added);
      expect(setUp[2].env.PATH).toBe(added);
      expect(signedIn[2].env.PATH).toBe(added);
      // Away from Windows, the sign-in and what it starts are a group of their own, ended as one.
      expect(signedIn[2].detached).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it('asks no login shell on Windows, nor in development', async () => {
    const windows = await shellHarness(undefined, {}, { packaged: true });
    expect(windows.logins).toEqual([]);
    const development = await shellHarness(undefined, { PATH: finder }, { platform: 'darwin' });
    expect(development.logins).toEqual([]);
    const cwd = await development.select('/selected-project');
    await expect(development.invoke('start', { cwd })).resolves.toEqual({ mode: 'mock', cwd });
  });
});

describe('what the service said last', () => {
  const started = async () => {
    const shell = await shellHarness();
    await shell.invoke('start', { cwd: await shell.select('/selected-project') });
    return shell;
  };
  const says = (shell: Awaited<ReturnType<typeof shellHarness>>, text: string, child = shell.children.at(-1)) =>
    child.stderr.emit('data', Buffer.from(text, 'utf8'));

  it('is kept line by line, however it came in pieces', async () => {
    const shell = await started();
    says(shell, 'one\ntwo\nthr');
    says(shell, 'ee\r\nfour');
    expect(shell.invoke('service-tail')).toEqual(['one', 'two', 'three', 'four']);
    // A line that is still being written is told of as far as it has come, and grows.
    says(shell, 'teen\n');
    expect(shell.invoke('service-tail')).toEqual(['one', 'two', 'three', 'fourteen']);
  });

  it('is the last thirty lines, and of a long line the beginning', async () => {
    const shell = await started();
    says(shell, Array.from({ length: 100 }, (_, index) => `line ${index + 1}`).join('\n') + '\n');
    const tail = shell.invoke('service-tail') as string[];
    expect(tail).toHaveLength(30);
    expect(tail[0]).toBe('line 71');
    expect(tail.at(-1)).toBe('line 100');
    says(shell, `${'x'.repeat(2000)}\n`);
    const long = (shell.invoke('service-tail') as string[]).at(-1)!;
    expect(long).toBe(`${'x'.repeat(400)}…`);
    // A line that is just as long as a line may be is whole, and not marked as cut.
    says(shell, `${'y'.repeat(400)}\n`);
    expect((shell.invoke('service-tail') as string[]).at(-1)).toBe('y'.repeat(400));
  });

  it('is thirty lines at most also while a line is being written', async () => {
    const shell = await started();
    says(shell, `${Array.from({ length: 40 }, (_, index) => `line ${index + 1}`).join('\n')}\nand a beginning`);
    const tail = shell.invoke('service-tail') as string[];
    expect(tail).toHaveLength(30);
    expect(tail[0]).toBe('line 12');
    expect(tail.at(-1)).toBe('and a beginning');
  });

  it('tells only the beginning of a long line that has no end yet', async () => {
    const shell = await started();
    says(shell, 'z'.repeat(3000));
    expect(shell.invoke('service-tail')).toEqual([`${'z'.repeat(400)}…`]);
    // However much of it comes, what is held of it stays small, and the line still ends where it ends.
    says(shell, 'z'.repeat(3000));
    says(shell, '\nnext\n');
    expect(shell.invoke('service-tail')).toEqual([`${'z'.repeat(400)}…`, 'next']);
  });

  it('has nothing in it that steers a terminal, and no line that is empty', async () => {
    const shell = await started();
    says(shell, '\u001b[31mred\u001b[0m and \u001b[1;4mbold\u001b[m\n\n   \nbell\u0007 and tab\there\n');
    expect(shell.invoke('service-tail')).toEqual(['red and bold', 'bell and tab here']);
  });

  it('keeps characters that take several bytes whole when they come in two pieces', async () => {
    const shell = await started();
    const bytes = Buffer.from('月光\n', 'utf8');
    shell.children[0].stderr.emit('data', bytes.subarray(0, 4));
    shell.children[0].stderr.emit('data', bytes.subarray(4));
    expect(shell.invoke('service-tail')).toEqual(['月光']);
  });

  it('begins anew with every service', async () => {
    const shell = await started();
    says(shell, 'of the first\n');
    await shell.invoke('start', { cwd: await shell.select('/other-project') });
    expect(shell.invoke('service-tail')).toEqual([]);
    // What the first one still says is not taken for the words of the second.
    says(shell, 'late words of the first\n', shell.children[0]);
    says(shell, 'of the second\n');
    expect(shell.invoke('service-tail')).toEqual(['of the second']);
  });

  it('is still there after the service has ended, which is when it is asked for', async () => {
    const shell = await started();
    says(shell, 'error: the profile names a plugin that is not there\n');
    const child = shell.children[0];
    child.exitCode = 2;
    child.emit('close', 2, null);
    expect(shell.sent.at(-1)).toEqual(['clavilux:closed', 'The service process exited (2).']);
    expect(shell.invoke('service-tail')).toEqual(['error: the profile names a plugin that is not there']);
  });

  it('is nothing before any service was started', async () => {
    const shell = await shellHarness();
    expect(shell.invoke('service-tail')).toEqual([]);
  });

  it('shows its own log in the folder of the logs, whatever it is handed', async () => {
    const shell = await shellHarness();
    shell.invoke('show-log', '/etc/passwd');
    shell.invoke('show-log');
    expect(shell.system.showItemInFolder.mock.calls).toEqual([[logFile], [logFile]]);
  });

  it('answers only its own window', async () => {
    const shell = await started();
    for (const method of ['service-tail', 'show-log']) {
      expect(() => shell.handlers.get(`clavilux:${method}`)!(shell.unrelated)).toThrow('IPC sender');
    }
    expect(shell.system.showItemInFolder).not.toHaveBeenCalled();
  });
});

describe('telling the user while the window is in the background', () => {
  const inBackground = async () => {
    const shell = await shellHarness();
    shell.window.focused = false;
    return shell;
  };

  it('says nothing to someone who is looking at the window', async () => {
    const shell = await shellHarness();
    expect(shell.invoke('notify', { title: 'Clavilux needs your consent', body: 'git push' })).toBe(false);
    expect(shell.notifications).toEqual([]);
    expect(shell.window.flashFrame).not.toHaveBeenCalled();
  });

  it('flashes the window in the taskbar and shows a notification', async () => {
    const shell = await inBackground();
    expect(shell.invoke('notify', { title: 'Clavilux needs your consent', body: 'git push' })).toBe(true);
    expect(shell.window.flashFrame).toHaveBeenCalledWith(true);
    expect(shell.notifications).toHaveLength(1);
    expect(shell.notifications[0].options).toEqual({ title: 'Clavilux needs your consent', body: 'git push' });
    expect(shell.notifications[0].show).toHaveBeenCalledOnce();
  });

  it('stops flashing once the window is looked at', async () => {
    const shell = await inBackground();
    shell.invoke('notify', { title: 'Done', body: '' });
    shell.invoke('notify', { title: 'Done again', body: '' });
    shell.window.emit('focus');
    expect(shell.window.flashFrame.mock.calls).toEqual([[true], [true], [false]]);
    // A later look at the window, with nothing new to tell, changes nothing.
    shell.window.emit('focus');
    expect(shell.window.flashFrame).toHaveBeenCalledTimes(3);
  });

  it('flashes anew for what comes after the window was looked at, and stops again', async () => {
    const shell = await inBackground();
    shell.invoke('notify', { title: 'First', body: '' });
    shell.window.emit('focus');
    shell.invoke('notify', { title: 'Second', body: '' });
    shell.window.emit('focus');
    expect(shell.window.flashFrame.mock.calls).toEqual([[true], [false], [true], [false]]);
  });

  it('brings the window forward when the notification is clicked', async () => {
    const shell = await inBackground();
    shell.invoke('notify', { title: 'Done', body: '' });
    shell.notifications[0].emit('click');
    expect(shell.window.restore).not.toHaveBeenCalled();
    expect(shell.window.show).toHaveBeenCalledOnce();
    expect(shell.window.focus).toHaveBeenCalledOnce();
    shell.window.minimized = true;
    shell.notifications[0].emit('click');
    expect(shell.window.restore).toHaveBeenCalledOnce();
  });

  it('makes one short line of each thing that it is given', async () => {
    const shell = await inBackground();
    shell.invoke('notify', { title: `  A\ttitle\nover\u0000two lines  ${'t'.repeat(200)}`, body: `rm -rf\r\n${'b'.repeat(500)}` });
    const { title, body } = shell.notifications[0].options;
    expect(title).toBe(`A title over two lines ${'t'.repeat(57)}…`);
    expect(title).toHaveLength(81);
    // A title that is just as long as a title may be is whole, and so is such a body.
    shell.invoke('notify', { title: 'T'.repeat(80), body: 'B'.repeat(240) });
    expect(shell.notifications[1].options).toEqual({ title: 'T'.repeat(80), body: 'B'.repeat(240) });
    expect(body).toBe(`rm -rf ${'b'.repeat(233)}…`);
    expect(body).toHaveLength(241);
  });

  it('takes a body that is no text for none', async () => {
    const shell = await inBackground();
    for (const body of [undefined, null, 7, { toString: () => 'x' }, ['a']]) shell.invoke('notify', { title: 'Done', body });
    expect(shell.notifications.map(notification => notification.options.body)).toEqual(['', '', '', '', '']);
  });

  it('needs a title', async () => {
    const shell = await inBackground();
    for (const message of [undefined, null, {}, { title: '' }, { title: ' \n ' }, { title: 7 }, 'Done']) {
      expect(() => shell.invoke('notify', message)).toThrow('A notification needs a title.');
    }
    expect(shell.notifications).toEqual([]);
    expect(shell.window.flashFrame).not.toHaveBeenCalled();
  });

  it('still flashes on a system that shows no notifications', async () => {
    const shell = await inBackground();
    shell.Notification.supported = false;
    expect(shell.invoke('notify', { title: 'Done', body: '' })).toBe(true);
    expect(shell.window.flashFrame).toHaveBeenCalledWith(true);
    expect(shell.notifications).toEqual([]);
  });

  it('tells for its own window only', async () => {
    const shell = await inBackground();
    expect(() => shell.handlers.get('clavilux:notify')!(shell.unrelated, { title: 'Done' })).toThrow('IPC sender');
    expect(shell.notifications).toEqual([]);
  });
});

describe('what the shell keeps from one start to the next', () => {
  const light = { color: themeColour('moonwhite', 'ink-0'), symbolColor: themeColour('moonwhite', 'moon-0'), height: 40 };
  const dark = { color: themeColour('moonveil', 'ink-0'), symbolColor: themeColour('moonveil', 'moon-0'), height: 40 };
  const folder = (name: string) => path.resolve(`/projects/${name}`);

  it('opens in the theme that was chosen last', async () => {
    const shell = await shellHarness(JSON.stringify({ theme: 'moonwhite' }));
    expect(shell.window.options.backgroundColor).toBe(light.color);
    expect(shell.window.options.titleBarOverlay).toEqual(light);
  });

  it.each([
    ['there is no such file', undefined],
    ['the file is no JSON', '{"theme": "moonwh'],
    ['the file is empty', ''],
    ['the file holds no object', '["moonwhite"]'],
    ['the file holds null', 'null'],
    ['the theme is one that is gone', JSON.stringify({ theme: 'frostlight' })],
    ['the theme is a name that every object has', JSON.stringify({ theme: 'constructor' })],
    ['the theme is no text', JSON.stringify({ theme: { color: '#ffffff' } })],
  ])('opens in the dark theme where %s', async (_what, kept) => {
    const shell = await shellHarness(kept);
    expect(shell.window.options.backgroundColor).toBe(dark.color);
    expect(shell.window.options.titleBarOverlay).toEqual(dark);
  });

  it('keeps the theme when it is set, and nothing of a theme that it refuses', async () => {
    const shell = await shellHarness();
    shell.invoke('set-theme', 'moonwhite');
    expect(shell.preferences()).toEqual({
      mainBounds: {}, scopeBounds: {}, maximized: false, theme: 'moonwhite', recent: [], githubSkipped: false, feishuOn: false, feishuLanguage: null,
      wecomOn: false, wecomLanguage: null, qqOn: false, qqLanguage: null, language: null,
      petOn: false, pet: 'builtin/moon', petAt: null, videoTools: false, dxc: null, zoom: 1, version: '0.1.2',
    });
    expect(() => shell.invoke('set-theme', 'frostlight')).toThrow('Unknown application theme.');
    expect(shell.preferences().theme).toBe('moonwhite');
  });

  it('does not write the theme again while it stays the same', async () => {
    const shell = await shellHarness(JSON.stringify({ theme: 'moonwhite' }));
    shell.invoke('set-theme', 'moonwhite');
    expect(shell.writeFileSync).not.toHaveBeenCalled();
    shell.invoke('set-theme', 'moonveil');
    expect(shell.writeFileSync).toHaveBeenCalledOnce();
  });

  it('writes the file whole or not at all', async () => {
    const shell = await shellHarness();
    shell.invoke('set-theme', 'moonwhite');
    // It is written beside its place and then moved there, so that a start never finds half of it.
    expect(shell.writeFileSync.mock.calls[0][0]).toBe(`${preferencesFile}.tmp`);
    expect([...shell.files.keys()]).toEqual([preferencesFile]);
  });

  it('goes on where nothing can be written', async () => {
    const shell = await shellHarness();
    shell.writeFileSync.mockImplementation(() => { throw new Error('the disk is full'); });
    expect(() => shell.invoke('set-theme', 'moonwhite')).not.toThrow();
    expect(shell.window.setBackgroundColor).toHaveBeenLastCalledWith(light.color);
    await expect(shell.select(folder('a'))).resolves.toBe(folder('a'));
  });

  it('keeps the folders that were chosen: the last one first, each once, eight at most', async () => {
    const shell = await shellHarness();
    await shell.select(folder('a'));
    await shell.select(folder('b'));
    await shell.select(folder('a'));
    expect(shell.preferences().recent).toEqual([folder('a'), folder('b')]);
    for (const name of ['c', 'd', 'e', 'f', 'g', 'h', 'i']) await shell.select(folder(name));
    expect(shell.preferences().recent).toEqual(['i', 'h', 'g', 'f', 'e', 'd', 'c', 'a'].map(folder));
  });

  it('takes two spellings of a folder for one where the system does', async () => {
    const shell = await shellHarness();
    await shell.select(folder('Work'));
    await shell.select(folder('WORK'));
    // On Windows the capitals of a path do not tell two folders apart. The last spelling is kept.
    expect(shell.preferences().recent).toEqual([folder('WORK')]);
  });

  it('keeps nothing where no folder was chosen', async () => {
    const shell = await shellHarness();
    await expect(shell.invoke('select-folder')).resolves.toBeNull();
    expect(shell.preferences()).toBeNull();
  });

  it('tells of the kept folders that are still there, with their names', async () => {
    const shell = await shellHarness(JSON.stringify({ recent: [folder('a'), folder('gone'), folder('b')] }));
    shell.gone.add(folder('gone'));
    expect(shell.invoke('recent-projects')).toEqual([
      { path: folder('a'), name: 'a' },
      { path: folder('b'), name: 'b' },
    ]);
  });

  it('takes of what was kept only absolute paths that are text, each once', async () => {
    const shell = await shellHarness(JSON.stringify({
      recent: [3, null, 'relative/folder', '', folder('a'), { path: folder('x') }, folder('a'), [folder('y')], folder('b')],
    }));
    expect(shell.invoke('recent-projects')).toEqual([
      { path: folder('a'), name: 'a' },
      { path: folder('b'), name: 'b' },
    ]);
  });

  it('takes what was kept for no folders where it is no list', async () => {
    for (const recent of ['"/projects/a"', '{"0": "/projects/a"}', 'null', '7']) {
      const shell = await shellHarness(`{"recent": ${recent}}`);
      expect(shell.invoke('recent-projects')).toEqual([]);
    }
  });

  it('takes no more than eight of what was kept', async () => {
    const many = Array.from({ length: 20 }, (_, index) => folder(`p${index}`));
    const shell = await shellHarness(JSON.stringify({ recent: many }));
    expect(shell.invoke('recent-projects')).toHaveLength(8);
  });

  it('starts a kept folder without the dialog, and puts it first', async () => {
    const shell = await shellHarness(JSON.stringify({ recent: [folder('a'), folder('b')] }));
    expect(shell.invoke('open-recent', folder('b'))).toBe(folder('b'));
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    await expect(shell.invoke('start', { cwd: folder('b') })).resolves.toEqual({ mode: 'mock', cwd: folder('b') });
    expect(shell.preferences().recent).toEqual([folder('b'), folder('a')]);
  });

  it('refuses a folder that it did not keep', async () => {
    const shell = await shellHarness(JSON.stringify({ recent: [folder('a')] }));
    for (const asked of [folder('elsewhere'), path.resolve('/projects'), `${folder('a')}${path.sep}inner`, '', undefined, null, 7, ['/projects/a']]) {
      expect(() => shell.invoke('open-recent', asked)).toThrow('That folder is not among the recent projects.');
    }
    await expect(shell.invoke('start', { cwd: folder('elsewhere') })).rejects.toThrow('native folder dialog');
    expect(shell.spawn).not.toHaveBeenCalled();
  });

  it('refuses a kept folder that leads somewhere else now', async () => {
    const shell = await shellHarness(JSON.stringify({ recent: [folder('a')] }));
    shell.realpathSync.mockImplementation((value: string) => (path.resolve(value) === folder('a') ? folder('moved') : path.resolve(value)));
    expect(() => shell.invoke('open-recent', folder('a'))).toThrow('That folder leads somewhere else than when it was chosen.');
    await expect(shell.invoke('start', { cwd: folder('a') })).rejects.toThrow('native folder dialog');
  });

  it('refuses on macOS a kept folder that a link has taken the place of, though the disk spells the names on its way', async () => {
    const shell = await shellHarness(JSON.stringify({ recent: [folder('a')] }), {}, { platform: 'darwin' });
    // The folder that was chosen is now a link to another, which the realpath of Node and that of the system both follow.
    shell.leads.set(folder('a'), folder('moved'));
    const followed = (value: string) => shell.leads.get(path.resolve(value)) ?? path.resolve(value);
    shell.realpathSync.mockImplementation(followed);
    shell.realpathSync.native.mockImplementation(followed);
    expect(() => shell.invoke('open-recent', folder('a'))).toThrow('That folder leads somewhere else than when it was chosen.');
    await expect(shell.invoke('start', { cwd: folder('a') })).rejects.toThrow('native folder dialog');
    expect(shell.spawn).not.toHaveBeenCalled();
    // Where the link is gone and the folder is there again, it is opened.
    shell.leads.delete(folder('a'));
    expect(shell.invoke('open-recent', folder('a'))).toBe(folder('a'));
  });

  it('refuses a kept folder that is gone', async () => {
    const shell = await shellHarness(JSON.stringify({ recent: [folder('a')] }));
    shell.gone.add(folder('a'));
    expect(() => shell.invoke('open-recent', folder('a'))).toThrow();
    await expect(shell.invoke('start', { cwd: folder('a') })).rejects.toThrow('native folder dialog');
  });

  it('takes a folder off the list, and nothing of the folder itself', async () => {
    const shell = await shellHarness(JSON.stringify({ recent: [folder('a'), folder('b')] }));
    shell.invoke('forget-recent', folder('a'));
    expect(shell.preferences().recent).toEqual([folder('b')]);
    expect(shell.invoke('recent-projects')).toEqual([{ path: folder('b'), name: 'b' }]);
    expect(() => shell.invoke('open-recent', folder('a'))).toThrow('That folder is not among the recent projects.');
    // What is not on the list, or is no folder, changes nothing.
    for (const asked of [folder('elsewhere'), '', undefined, 7]) shell.invoke('forget-recent', asked);
    expect(shell.preferences().recent).toEqual([folder('b')]);
    expect(shell.spawn).not.toHaveBeenCalled();
  });

  it('keeps and tells for its own window only', async () => {
    const shell = await shellHarness(JSON.stringify({ recent: [folder('a')] }));
    for (const method of ['recent-projects', 'open-recent', 'forget-recent']) {
      expect(() => shell.handlers.get(`clavilux:${method}`)!(shell.unrelated, folder('a'))).toThrow('IPC sender');
    }
    await expect(shell.invoke('start', { cwd: folder('a') })).rejects.toThrow('native folder dialog');
  });
});

describe('asking the program of the service what is set up', () => {
  const real = { CLAVILUX_SERVICE_EXECUTABLE: python };
  const list = { use: 'openai', services: [{ name: 'openai', title: 'OpenAI', base_url: 'https://api.openai.com/v1', own: false, model: 'gpt-test', context_window: 400000, key_env: 'OPENAI_API_KEY', key: 'stored' }] };

  it('cannot be done while the shell replays a recorded session', async () => {
    const shell = await shellHarness();
    await expect(shell.invoke('services')).resolves.toBeNull();
    await expect(shell.invoke('set-up-service', {})).rejects.toThrow('No service program is set up');
    expect(shell.spawn).not.toHaveBeenCalled();
    expect(shell.windows).toHaveLength(1);
  });

  it('starts the program of the service with the words for it, and gives back its document', async () => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => ({ out: `${JSON.stringify(list)}\n`, code: 0 });
    await expect(shell.invoke('services')).resolves.toEqual(list);
    expect(shell.spawn).toHaveBeenCalledOnce();
    expect(shell.spawn.mock.calls[0][0]).toBe(python);
    expect(shell.spawn.mock.calls[0][1]).toEqual(['-m', 'clavilux', 'setup', '--list']);
    // Nothing is written to it, and its input is closed, so that it waits for nothing.
    expect(shell.setups[0].input).toBe('');
    // It runs in the home of the user and in no project.
    expect(shell.setups[0].cwd).toBe(path.resolve('/clavilux-test/home'));
  });

  it('makes the command from the command of the service, without what was meant for serving', async () => {
    const shell = await shellHarness(undefined, {
      ...real, CLAVILUX_SERVICE_ARGS: JSON.stringify(['-X', 'utf8', '-m', 'clavilux', 'serve', '--profile', 'F:\\x\\serve.yml']),
    });
    await shell.invoke('services');
    expect(shell.spawn.mock.calls[0][1]).toEqual(['-X', 'utf8', '-m', 'clavilux', 'setup', '--list']);
  });

  it('cannot be done where the command of the service does not serve', async () => {
    const shell = await shellHarness(undefined, { ...real, CLAVILUX_SERVICE_ARGS: JSON.stringify(['run-it.py']) });
    await expect(shell.invoke('services')).resolves.toBeNull();
    await expect(shell.invoke('set-up-service', {})).rejects.toThrow('No service program is set up');
    expect(shell.spawn).not.toHaveBeenCalled();
  });

  it('gives what the program says is wrong as it says it', async () => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => ({ out: '{"error": "the file provider.yml is not YAML"}\n', code: 2 });
    await expect(shell.invoke('services')).rejects.toThrow('the file provider.yml is not YAML');
  });

  it.each([
    ['nothing', ''],
    ['a trace and no document', 'Traceback (most recent call last):\n  File "x.py", line 1\n'],
    ['a document that is cut off', '{"use": "openai", "services": [{"name"'],
    ['a list', '["openai"]\n'],
    ['a text', '"openai"\n'],
    ['null', 'null\n'],
  ])('says that the program did not answer where it wrote %s', async (_what, out) => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => ({ out, code: 1 });
    await expect(shell.invoke('services')).rejects.toThrow('did not answer with a document');
  });

  it('reads the document from the last line that the program wrote', async () => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => ({ out: `a line that a plugin printed\r\n${JSON.stringify(list)}\r\n\r\n`, code: 0 });
    await expect(shell.invoke('services')).resolves.toEqual(list);
  });

  it('puts a document together that came in pieces, also in the middle of a character', async () => {
    const shell = await shellHarness(undefined, real);
    const bytes = Buffer.from(`${JSON.stringify({ use: null, services: [{ name: 'mine', title: '我的服务' }] })}\n`, 'utf8');
    const cut = bytes.indexOf(Buffer.from('的', 'utf8')) + 1;
    shell.setup.answer = () => null;
    const asked = shell.invoke('services');
    await Promise.resolve();
    const child = shell.setups[0].child;
    child.stdout.emit('data', bytes.subarray(0, cut));
    child.stdout.emit('data', bytes.subarray(cut));
    child.emit('close', 0, null);
    await expect(asked).resolves.toEqual({ use: null, services: [{ name: 'mine', title: '我的服务' }] });
  });

  it('does not read without end what a program writes', async () => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => ({ out: `${JSON.stringify({ use: null, services: [], padding: 'x'.repeat(600_000) })}\n`, code: 0 });
    await expect(shell.invoke('services')).rejects.toThrow('wrote more than is read');
  });

  it('says so where the program cannot be started', async () => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => null;
    const asked = shell.invoke('services');
    await Promise.resolve();
    shell.setups[0].child.emit('error', new Error('spawn ENOENT'));
    await expect(asked).rejects.toThrow('could not be started: spawn ENOENT');
  });

  it('does not wait for ever for a program that does not end', async () => {
    vi.useFakeTimers();
    try {
      const shell = await shellHarness(undefined, real);
      shell.setup.answer = () => null;
      const asked = shell.invoke('services');
      const failed = expect(asked).rejects.toThrow('did not end in time');
      await vi.advanceTimersByTimeAsync(44_000);
      expect(shell.spawn).toHaveBeenCalledOnce();
      await vi.advanceTimersByTimeAsync(2_000);
      await failed;
      // It is ended, with whatever it started.
      expect(shell.spawn.mock.calls.at(-1)![0]).toBe('taskkill.exe');
      expect(shell.spawn.mock.calls.at(-1)![1]).toEqual(['/pid', '500', '/T', '/F']);
    } finally {
      vi.useRealTimers();
    }
  });

  it('answers only its own window', async () => {
    const shell = await shellHarness(undefined, real);
    for (const method of ['services', 'set-up-service']) {
      await expect((async () => shell.handlers.get(`clavilux:${method}`)!(shell.unrelated, {}))()).rejects.toThrow('IPC sender');
    }
    expect(shell.spawn).not.toHaveBeenCalled();
    expect(shell.windows).toHaveLength(1);
  });
});

describe('the window for the key', () => {
  const real = { CLAVILUX_SERVICE_EXECUTABLE: python };
  const list = { use: 'deepseek', services: [{ name: 'deepseek', title: 'DeepSeek', key: 'none' }] };
  const stored = { stored: { name: 'deepseek', base_url: 'https://api.deepseek.com', model: 'deepseek-flash', context_window: 1048576 }, key_in: 'keyring' };
  const KEY = 'sk-made-up-for-a-test-0123456789';
  const opened = async (asked: unknown = {}, kept?: string) => {
    const shell = await shellHarness(kept, real);
    shell.setup.answer = (args) => (args.includes('--list')
      ? { out: `${JSON.stringify(list)}\n`, code: 0 } : { out: `${JSON.stringify(stored)}\n`, code: 0 });
    const closed = shell.invoke('set-up-service', asked) as Promise<unknown>;
    await Promise.resolve();
    return { shell, closed };
  };

  it('is a window of its own under the main one, as closed to the world as the main one', async () => {
    const { shell } = await opened();
    expect(shell.windows).toHaveLength(2);
    const options = shell.keyWindow().options;
    expect(options.parent).toBe(shell.window);
    expect(options.modal).toBe(true);
    expect(options.webPreferences).toEqual({
      preload: path.join(path.dirname(mainPath), 'key-preload.cjs'),
      contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true,
    });
    expect(shell.keyWindow().loadFile).toHaveBeenCalledWith(path.resolve(path.dirname(mainPath), '../dist/key.html'));
    expect(shell.keyWindow().webContents.mainFrame.url).toBe(keyPage);
    // It opens no window and goes nowhere.
    expect(shell.keyWindow().webContents.setWindowOpenHandler).toHaveBeenCalledOnce();
    expect(shell.keyWindow().webContents.setWindowOpenHandler.mock.calls[0][0]()).toEqual({ action: 'deny' });
    for (const happening of ['will-navigate', 'will-attach-webview']) {
      const event = { preventDefault: vi.fn() };
      shell.keyWindow().webContents.emit(happening, event);
      expect(event.preventDefault).toHaveBeenCalledOnce();
    }
  });

  it('opens in the theme of the main window', async () => {
    const { shell } = await opened({}, JSON.stringify({ theme: 'moonwhite' }));
    expect(shell.keyWindow().options.backgroundColor).toBe(themeColour('moonwhite', 'ink-0'));
  });

  it('is told what is set up, and what it was opened for', async () => {
    const { shell } = await opened({ service: 'deepseek', language: 'zh-CN' }, JSON.stringify({ theme: 'moonwhite' }));
    await expect(shell.asKeyWindow('context')).resolves.toEqual({
      service: 'deepseek', language: 'zh-CN', theme: { base: 'moonwhite', colors: {} }, list,
    });
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'setup', '--list']);
  });

  it('is told of every language that the main window can show', async () => {
    // The shell has a list of its own. A language that is missing there opens this window in English.
    const shown = languages.map(offered => languageFor(offered.id));
    expect(shown).toEqual(['zh-CN', 'en', 'ja']);
    for (const language of shown) {
      const { shell } = await opened({ service: null, language });
      await expect(shell.asKeyWindow('context')).resolves.toMatchObject({ language });
    }
  });

  it('is told of no service and of English where what it was opened for is not what it may be', async () => {
    for (const asked of [undefined, null, 'deepseek', {}, { service: 7, language: 'de' }, { service: ['deepseek'], language: { toString: () => 'zh-CN' } }, { service: '', language: 'constructor' }]) {
      const { shell } = await opened(asked);
      await expect(shell.asKeyWindow('context')).resolves.toMatchObject({ service: null, language: 'en' });
    }
  });

  it('hands what it is given to the program on its standard input, and nowhere else', async () => {
    const { shell } = await opened();
    const document = { service: 'deepseek', model: 'deepseek-flash', context_window: 1048576, api_key: KEY };
    await expect(shell.asKeyWindow('store', document)).resolves.toEqual(stored);
    const run = shell.setups.at(-1)!;
    expect(run.args).toEqual(['-m', 'clavilux', 'setup', '--from-stdin']);
    expect(JSON.parse(run.input!)).toEqual(document);
    // Not on the command line, not in the environment, and not in a file.
    expect(JSON.stringify(shell.spawn.mock.calls.map(call => [call[0], call[1], call[2].env]))).not.toContain(KEY);
    expect([...shell.files.values()].join('')).not.toContain(KEY);
  });

  it('hands on only the five things that the program reads, each of its kind', async () => {
    const { shell } = await opened();
    await shell.asKeyWindow('store', {
      service: 'mine', base_url: 'http://10.0.0.5:8000/v1', model: 'tiny', context_window: 32768, api_key: KEY,
      extra: 'x', __proto__: { polluted: true }, toString: 'x',
    });
    expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({
      service: 'mine', base_url: 'http://10.0.0.5:8000/v1', model: 'tiny', context_window: 32768, api_key: KEY,
    });
    await shell.asKeyWindow('store', { service: 7, model: ['tiny'], base_url: null, context_window: '32768', api_key: { key: KEY } });
    expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({});
    await shell.asKeyWindow('store', { service: 'mine', model: 'tiny', context_window: 1.5 });
    expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({ service: 'mine', model: 'tiny' });
    for (const given of [undefined, null, 'x', 7, []]) {
      await shell.asKeyWindow('store', given);
      expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({});
    }
  });

  it('gives back what the program says is wrong, for the window to show', async () => {
    const { shell } = await opened();
    shell.setup.answer = () => ({ out: '{"error": "the document names no model"}\n', code: 2 });
    await expect(shell.asKeyWindow('store', { service: 'deepseek' })).resolves.toEqual({ error: 'the document names no model' });
  });

  it('takes the key from that window and from no other', async () => {
    const { shell } = await opened();
    const before = shell.setups.length;
    for (const method of ['context', 'store', 'check', 'forget', 'open-page', 'close']) {
      // The main window shows what a model wrote. It has no way to this.
      await expect((async () => shell.handlers.get(`clavilux-key:${method}`)!(shell.event, { api_key: KEY }))()).rejects.toThrow('IPC sender');
      await expect((async () => shell.handlers.get(`clavilux-key:${method}`)!(shell.unrelated, { api_key: KEY }))()).rejects.toThrow('IPC sender');
      // Nor a frame inside the window for the key, or a page that it does not start with.
      const frame = { sender: shell.keyWindow().webContents, senderFrame: { url: keyPage } };
      await expect((async () => shell.handlers.get(`clavilux-key:${method}`)!(frame, { api_key: KEY }))()).rejects.toThrow('IPC sender');
    }
    shell.keyWindow().webContents.mainFrame.url = pathToFileURL(path.resolve(path.dirname(mainPath), '../dist/index.html')).href;
    await expect((async () => shell.asKeyWindow('store', { api_key: KEY }))()).rejects.toThrow('IPC sender');
    expect(shell.setups).toHaveLength(before);
  });

  it('answers nothing before it is open, and nothing after it is closed', async () => {
    const shell = await shellHarness(undefined, real);
    const nobody = { sender: {}, senderFrame: { url: keyPage } };
    await expect((async () => shell.handlers.get('clavilux-key:store')!(nobody, {}))()).rejects.toThrow('IPC sender');
    const closed = shell.invoke('set-up-service', {});
    await Promise.resolve();
    const was = { sender: shell.keyWindow().webContents, senderFrame: shell.keyWindow().webContents.mainFrame };
    shell.keyWindow().close();
    await closed;
    await expect((async () => shell.handlers.get('clavilux-key:store')!(was, {}))()).rejects.toThrow('IPC sender');
  });

  it('tells the main window only whether something was stored, when it is closed', async () => {
    const { shell, closed } = await opened();
    await shell.asKeyWindow('store', { service: 'deepseek', model: 'deepseek-flash', api_key: KEY });
    await shell.asKeyWindow('close');
    await expect(closed).resolves.toEqual({ changed: true });
    expect(JSON.stringify(shell.sent)).not.toContain(KEY);
  });

  it('says that nothing was stored where nothing was, or where the program refused', async () => {
    const first = await opened();
    first.shell.keyWindow().close();
    await expect(first.closed).resolves.toEqual({ changed: false });

    const second = await opened();
    second.shell.setup.answer = () => ({ out: '{"error": "what the document says under \'api_key\' cannot be a key"}\n', code: 2 });
    await second.shell.asKeyWindow('store', { service: 'deepseek', model: 'deepseek-flash', api_key: 'a b' });
    second.shell.keyWindow().close();
    await expect(second.closed).resolves.toEqual({ changed: false });
  });

  it('is one window, however often it is asked for, and everyone who asked is told how it ended', async () => {
    const { shell, closed } = await opened();
    const again = shell.invoke('set-up-service', {}) as Promise<unknown>;
    await Promise.resolve();
    expect(shell.windows).toHaveLength(2);
    expect(shell.keyWindow().focus).toHaveBeenCalledOnce();
    await shell.asKeyWindow('store', { service: 'deepseek', model: 'deepseek-flash' });
    shell.keyWindow().close();
    await expect(closed).resolves.toEqual({ changed: true });
    await expect(again).resolves.toEqual({ changed: true });
  });

  it('can be opened again after it was closed, and begins anew', async () => {
    const { shell, closed } = await opened();
    await shell.asKeyWindow('store', { service: 'deepseek', model: 'deepseek-flash' });
    shell.keyWindow().close();
    await expect(closed).resolves.toEqual({ changed: true });
    const second = shell.invoke('set-up-service', {}) as Promise<unknown>;
    await Promise.resolve();
    expect(shell.windows).toHaveLength(3);
    shell.windows[2].close();
    await expect(second).resolves.toEqual({ changed: false });
  });

  // What `setup --list` says of two services: one with a page for its key, one whose page is no https page.
  const linked = {
    use: 'deepseek',
    services: [
      { name: 'deepseek', title: 'DeepSeek', key: 'stored', key_page: 'https://platform.deepseek.com/api_keys' },
      { name: 'odd', title: 'Odd', key: 'none', key_page: 'http://odd.example/keys' },
      { name: 'ollama', title: 'Ollama', key: 'none', key_page: null },
    ],
  };
  const told = async () => {
    const { shell, closed } = await opened();
    shell.setup.answer = (args) => (args.includes('--list') ? { out: `${JSON.stringify(linked)}\n`, code: 0 } : null);
    await shell.asKeyWindow('context');
    return { shell, closed };
  };

  it('checks a service with the key on the standard input of the program, and hands on only what a check reads', async () => {
    const { shell } = await opened();
    shell.setup.answer = () => ({ out: '{"models": ["deepseek-flash", "deepseek-pro"]}\n', code: 0 });
    const given = { service: 'deepseek', base_url: 'https://api.deepseek.com', api_key: KEY, model: 'm', context_window: 5, extra: 'x' };
    await expect(shell.asKeyWindow('check', given)).resolves.toEqual({ models: ['deepseek-flash', 'deepseek-pro'] });
    const run = shell.setups.at(-1)!;
    expect(run.args).toEqual(['-m', 'clavilux', 'setup', '--check']);
    expect(JSON.parse(run.input!)).toEqual({ service: 'deepseek', base_url: 'https://api.deepseek.com', api_key: KEY });
    expect(JSON.stringify(shell.spawn.mock.calls.map(call => [call[0], call[1], call[2].env]))).not.toContain(KEY);
    for (const odd of [undefined, null, 'x', { service: 7, api_key: { key: KEY } }]) {
      await shell.asKeyWindow('check', odd);
      expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({});
    }
  });

  it('gives back what kind of failure a check was, for the window to say', async () => {
    const { shell } = await opened();
    shell.setup.answer = () => ({ out: '{"error": "the service does not take the key", "kind": "key"}\n', code: 2 });
    await expect(shell.asKeyWindow('check', { service: 'deepseek', api_key: KEY }))
      .resolves.toEqual({ error: 'the service does not take the key', kind: 'key' });
  });

  it('deletes what is stored for a service that it was told of, and tells the main window that something changed', async () => {
    const { shell, closed } = await told();
    const forgotten = { forgotten: { name: 'deepseek', key: true, chosen: false } };
    shell.setup.answer = () => ({ out: `${JSON.stringify(forgotten)}\n`, code: 0 });
    await expect(shell.asKeyWindow('forget', 'deepseek')).resolves.toEqual(forgotten);
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'setup', '--forget', 'deepseek', '--key-only', '--json']);
    shell.keyWindow().close();
    await expect(closed).resolves.toEqual({ changed: true });
  });

  it('stores and deletes one thing at a time, in the order in which it was asked', async () => {
    const { shell } = await told();
    const before = shell.setups.length;
    const asked = () => shell.setups.slice(before).map(run => run.args.slice(3));
    const storing = shell.asKeyWindow('store', { service: 'deepseek', model: 'deepseek-flash', api_key: KEY });
    const forgetting = shell.asKeyWindow('forget', 'deepseek');
    await settled();
    expect(asked()).toEqual([['--from-stdin']]);
    const stored = { stored: { name: 'deepseek', model: 'deepseek-flash' }, key_in: 'keyring' };
    answer(shell.setups.at(-1)!, stored);
    await expect(storing).resolves.toEqual(stored);
    await settled();
    expect(asked()).toEqual([['--from-stdin'], ['--forget', 'deepseek', '--key-only', '--json']]);
    const forgotten = { forgotten: { name: 'deepseek', key: true, chosen: false } };
    answer(shell.setups.at(-1)!, forgotten);
    await expect(forgetting).resolves.toEqual(forgotten);
  });

  it('stays open while something is stored or deleted, so that the main window hears of it', async () => {
    const { shell, closed } = await told();
    const closing = () => {
      const event = { preventDefault: vi.fn() };
      shell.keyWindow().emit('close', event);
      return event.preventDefault;
    };
    const storing = shell.asKeyWindow('store', { service: 'deepseek', model: 'deepseek-flash', api_key: KEY });
    await settled();
    expect(closing()).toHaveBeenCalledOnce();
    answer(shell.setups.at(-1)!, { stored: { name: 'deepseek', model: 'deepseek-flash' }, key_in: 'keyring' });
    await storing;
    expect(closing()).not.toHaveBeenCalled();
    const forgetting = shell.asKeyWindow('forget', 'deepseek');
    await settled();
    expect(closing()).toHaveBeenCalledOnce();
    answer(shell.setups.at(-1)!, { forgotten: null });
    await forgetting;
    expect(closing()).not.toHaveBeenCalled();
    shell.keyWindow().close();
    await expect(closed).resolves.toEqual({ changed: true });
  });

  it('is no taller than the work area of the screen that the main window is on', async () => {
    const tall = await opened();
    expect(tall.shell.keyWindow().options.height).toBe(680);
    const low = await shellHarness(undefined, real);
    low.screen.workArea.height = 600;
    void low.invoke('set-up-service', {});
    await Promise.resolve();
    expect(low.keyWindow().options.height).toBe(600);
    expect(low.screen.getDisplayMatching).toHaveBeenLastCalledWith(low.window.getBounds());
  });

  it('deletes nothing for a service that it was not told of, or before it was told of any', async () => {
    const first = await opened();
    await expect((async () => first.shell.asKeyWindow('forget', 'deepseek'))()).rejects.toThrow('not among');
    const { shell, closed } = await told();
    const before = shell.setups.length;
    for (const name of ['nowhere', '--list', '', 7, null, ['deepseek']]) {
      await expect((async () => shell.asKeyWindow('forget', name))()).rejects.toThrow('not among');
    }
    expect(shell.setups).toHaveLength(before);
    shell.keyWindow().close();
    await expect(closed).resolves.toEqual({ changed: false });
    // A window that is opened anew has been told of nothing yet.
    void shell.invoke('set-up-service', {});
    await Promise.resolve();
    const again = { sender: shell.windows[2].webContents, senderFrame: shell.windows[2].webContents.mainFrame };
    await expect((async () => shell.handlers.get('clavilux-key:forget')!(again, 'deepseek'))()).rejects.toThrow('not among');
  });

  it('changes nothing where the program refuses to delete', async () => {
    const { shell, closed } = await told();
    shell.setup.answer = () => ({ out: '{"error": "the keyring did not answer"}\n', code: 2 });
    await expect(shell.asKeyWindow('forget', 'deepseek')).resolves.toEqual({ error: 'the keyring did not answer' });
    shell.keyWindow().close();
    await expect(closed).resolves.toEqual({ changed: false });
  });

  it('opens the page on which a key is made where a service links to it over https, and no other page', async () => {
    const { shell } = await told();
    await shell.asKeyWindow('open-page', 'https://platform.deepseek.com/api_keys');
    expect(shell.system.openExternal).toHaveBeenCalledExactlyOnceWith('https://platform.deepseek.com/api_keys');
    await expect((async () => shell.asKeyWindow('open-page', 'http://odd.example/keys'))()).rejects.toThrow('https');
    for (const address of ['https://evil.example/', 'file:///C:/Windows/System32/calc.exe', null, 7]) {
      await expect((async () => shell.asKeyWindow('open-page', address))()).rejects.toThrow('none that a service links to');
    }
    expect(shell.system.openExternal).toHaveBeenCalledOnce();
  });
});

describe('the models of a service, for the main window', () => {
  const real = { CLAVILUX_SERVICE_EXECUTABLE: python };
  const list = { use: 'deepseek', services: [{ name: 'deepseek' }, { name: 'ollama' }, { name: 7 }, null] };
  /** A shell that has told the main window of the services, as the window asks for them when it opens. */
  const told = async () => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = (args: string[]) => (args.includes('--list') ? { out: `${JSON.stringify(list)}\n`, code: 0 } : null);
    await shell.invoke('services');
    return shell;
  };

  it('lists the models of a service that the window was told of, asked with the key that a session would send', async () => {
    const shell = await told();
    shell.setup.answer = () => ({ out: '{"models": ["deepseek-flash", "deepseek-pro"]}\n', code: 0 });
    await expect(shell.invoke('models', 'deepseek')).resolves.toEqual({ models: ['deepseek-flash', 'deepseek-pro'] });
    const run = shell.setups.at(-1)!;
    expect(run.args).toEqual(['-m', 'clavilux', 'setup', '--check']);
    // No key goes this way: the document names the service alone.
    expect(JSON.parse(run.input!)).toEqual({ service: 'deepseek' });
    // What the program says of a failure is answered as it is.
    shell.setup.answer = () => ({ out: '{"error": "The key was refused.", "kind": "key"}\n', code: 0 });
    await expect(shell.invoke('models', 'ollama')).resolves.toEqual({ error: 'The key was refused.', kind: 'key' });
  });

  it('asks the program for the balance of a service that the window was told of, and of no other', async () => {
    const shell = await told();
    const said = { service: 'deepseek', title: 'DeepSeek', supported: true, available: true, balances: [] };
    shell.setup.answer = () => ({ out: `${JSON.stringify(said)}\n`, code: 0 });
    await expect(shell.invoke('balance', 'deepseek')).resolves.toEqual(said);
    const run = shell.setups.at(-1)!;
    expect(run.args).toEqual(['-m', 'clavilux', 'balance', '--json', '--service', 'deepseek']);
    // No key goes this way, and nothing else either.
    expect(run.input).toBe('');
    const runs = shell.setups.length;
    for (const name of ['openai', 7, undefined, ['deepseek']]) {
      await expect((async () => shell.invoke('balance', name))(), String(name)).rejects.toThrow('not among those that are set up');
    }
    expect(shell.setups).toHaveLength(runs);
    await expect((async () => shell.handlers.get('clavilux:balance')!(shell.unrelated, 'deepseek'))()).rejects.toThrow('IPC sender');
  });

  it('has the program keep the language of reasoning, and says why where it could not', async () => {
    const shell = await told();
    shell.setup.answer = () => ({ out: '{"language": "zh"}\n', code: 0 });
    await expect(shell.invoke('reasoning-language', 'zh')).resolves.toEqual({ language: 'zh' });
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'reasoning-language', 'zh', '--json']);
    shell.setup.answer = () => ({ out: '{"error": "the language of reasoning cannot be kept in x"}\n', code: 2 });
    await expect(shell.invoke('reasoning-language', 'none')).rejects.toThrow('cannot be kept in x');
    const runs = shell.setups.length;
    for (const language of ['fr', 7, undefined, ['zh']]) {
      await expect((async () => shell.invoke('reasoning-language', language))(), String(language))
        .rejects.toThrow('Unknown language of reasoning.');
    }
    expect(shell.setups).toHaveLength(runs);
    await expect((async () => shell.handlers.get('clavilux:reasoning-language')!(shell.unrelated, 'zh'))())
      .rejects.toThrow('IPC sender');
  });

  it('skips the language of reasoning quietly where there is no program to tell', async () => {
    const replay = await shellHarness();
    await expect(replay.invoke('reasoning-language', 'zh')).resolves.toEqual({ skipped: true });
    expect(replay.setups).toEqual([]);
    // A language it does not know is refused all the same.
    await expect((async () => replay.invoke('reasoning-language', 'fr'))()).rejects.toThrow('Unknown language of reasoning.');
  });

  it('lists nothing for a service that the window was not told of', async () => {
    const before = await shellHarness(undefined, real);
    await expect((async () => before.invoke('models', 'deepseek'))()).rejects.toThrow('not among those that are set up');
    const shell = await told();
    const runs = shell.setups.length;
    for (const name of ['openai', 7, undefined, '7', ['deepseek']]) {
      await expect((async () => shell.invoke('models', name))(), String(name)).rejects.toThrow('not among those that are set up');
    }
    expect(shell.setups).toHaveLength(runs);
  });

  it('keeps a model for a service that the window was told of, and with it nothing else and no key', async () => {
    const shell = await told();
    const stored = { stored: { name: 'deepseek', model: 'deepseek-pro' }, key_in: null };
    shell.setup.answer = () => ({ out: `${JSON.stringify(stored)}\n`, code: 0 });
    const asked = { service: 'deepseek', model: 'deepseek-pro', api_key: 'sk-never', base_url: 'https://elsewhere' };
    await expect(shell.invoke('choose-model', asked)).resolves.toEqual(stored);
    const run = shell.setups.at(-1)!;
    expect(run.args).toEqual(['-m', 'clavilux', 'setup', '--from-stdin']);
    expect(JSON.parse(run.input!)).toEqual({ service: 'deepseek', model: 'deepseek-pro' });
    // A name of a model as services write them.
    for (const model of ['anthropic/claude-sonnet-4:beta', 'qwen2.5:7b', `model-${'x'.repeat(194)}`]) {
      await shell.invoke('choose-model', { service: 'ollama', model });
      expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({ service: 'ollama', model });
    }
  });

  it('keeps no model for a service that the window was not told of, and nothing that is no name of a model', async () => {
    const shell = await told();
    const runs = shell.setups.length;
    await expect((async () => shell.invoke('choose-model', { service: 'openai', model: 'gpt' }))()).rejects.toThrow('not among those that are set up');
    for (const model of [
      '', ' ', 'two words', 'tab\there', 'line\nbreak', 'bell\u0007', 7, undefined,
      // One character too long, and like no key: the length alone refuses it.
      `model-${'x'.repeat(195)}`,
      'sk-0123456789abcdef', 'SK-abc', 'A'.repeat(40), 'a_b'.repeat(14),
    ]) {
      await expect((async () => shell.invoke('choose-model', { service: 'deepseek', model }))(), JSON.stringify(model))
        .rejects.toThrow('no name of a model');
    }
    await expect((async () => shell.invoke('choose-model', undefined))()).rejects.toThrow('not among those that are set up');
    expect(shell.setups).toHaveLength(runs);
  });

  it('keeps a level of thinking for a service that the window was told of, and with it nothing else', async () => {
    const shell = await told();
    const stored = { effort: { name: 'deepseek', effort: 'max' } };
    shell.setup.answer = () => ({ out: `${JSON.stringify(stored)}\n`, code: 0 });
    const asked = { service: 'deepseek', effort: 'max', model: 'deepseek-pro', api_key: 'sk-never' };
    await expect(shell.invoke('choose-effort', asked)).resolves.toEqual(stored);
    const run = shell.setups.at(-1)!;
    expect(run.args).toEqual(['-m', 'clavilux', 'setup', '--from-stdin']);
    expect(JSON.parse(run.input!)).toEqual({ service: 'deepseek', effort: 'max' });
    for (const effort of ['default', 'off', 'low', 'high']) {
      await shell.invoke('choose-effort', { service: 'ollama', effort });
      expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({ service: 'ollama', effort });
    }
  });

  it('keeps no level for a service that the window was not told of, nor ultra, nor anything that is no level', async () => {
    const shell = await told();
    const runs = shell.setups.length;
    await expect((async () => shell.invoke('choose-effort', { service: 'openai', effort: 'max' }))()).rejects.toThrow('not among those that are set up');
    for (const effort of ['ultra', 'MAX', ' max', 'loud', '', 3, undefined, ['max']]) {
      await expect((async () => shell.invoke('choose-effort', { service: 'deepseek', effort }))(), JSON.stringify(effort))
        .rejects.toThrow('no level of thinking that is kept');
    }
    await expect((async () => shell.invoke('choose-effort', undefined))()).rejects.toThrow('not among those that are set up');
    expect(shell.setups).toHaveLength(runs);
  });

  it('writes what is chosen one thing at a time, in the order in which it was chosen', async () => {
    const shell = await told();
    const before = shell.setups.length;
    const written = () => shell.setups.slice(before).map(run => JSON.parse(run.input!));
    const low = shell.invoke('choose-effort', { service: 'deepseek', effort: 'low' });
    const model = shell.invoke('choose-model', { service: 'deepseek', model: 'deepseek-pro' });
    const max = shell.invoke('choose-effort', { service: 'deepseek', effort: 'max' });
    await settled();
    // Each write reads all that is stored and writes it back: the others wait for the first.
    expect(written()).toEqual([{ service: 'deepseek', effort: 'low' }]);
    answer(shell.setups.at(-1)!, { effort: { name: 'deepseek', effort: 'low' } });
    await expect(low).resolves.toEqual({ effort: { name: 'deepseek', effort: 'low' } });
    await settled();
    expect(written()).toEqual([{ service: 'deepseek', effort: 'low' }, { service: 'deepseek', model: 'deepseek-pro' }]);
    answer(shell.setups.at(-1)!, { stored: { name: 'deepseek', model: 'deepseek-pro' }, key_in: null });
    await model;
    await settled();
    expect(written().at(-1)).toEqual({ service: 'deepseek', effort: 'max' });
    answer(shell.setups.at(-1)!, { effort: { name: 'deepseek', effort: 'max' } });
    await expect(max).resolves.toEqual({ effort: { name: 'deepseek', effort: 'max' } });
  });

  it('writes what is chosen next where what was chosen before could not be written', async () => {
    const shell = await told();
    const before = shell.setups.length;
    const failed = shell.invoke('choose-effort', { service: 'deepseek', effort: 'low' });
    const next = shell.invoke('choose-effort', { service: 'deepseek', effort: 'max' });
    await settled();
    shell.setups.at(-1)!.child.emit('error', new Error('spawn ENOENT'));
    await expect(failed).rejects.toThrow('could not be started: spawn ENOENT');
    await settled();
    expect(shell.setups).toHaveLength(before + 2);
    answer(shell.setups.at(-1)!, { effort: { name: 'deepseek', effort: 'max' } });
    await expect(next).resolves.toEqual({ effort: { name: 'deepseek', effort: 'max' } });
  });

  it('answers none of this to anything but the page of the application', async () => {
    const shell = await told();
    const runs = shell.setups.length;
    await expect((async () => shell.handlers.get('clavilux:models')!(shell.unrelated, 'deepseek'))()).rejects.toThrow('IPC sender');
    await expect((async () => shell.handlers.get('clavilux:choose-model')!(shell.unrelated, { service: 'deepseek', model: 'deepseek-pro' }))())
      .rejects.toThrow('IPC sender');
    await expect((async () => shell.handlers.get('clavilux:choose-effort')!(shell.unrelated, { service: 'deepseek', effort: 'max' }))())
      .rejects.toThrow('IPC sender');
    expect(shell.setups).toHaveLength(runs);
  });
});

describe('files that go with a message', () => {
  const MOST = 25 * 1024 * 1024;
  /** The shell, with the service at work in a project, unless a test says that it replays. */
  const working = async (env: Record<string, string> = { CLAVILUX_SERVICE_EXECUTABLE: python }) => {
    const shell = await shellHarness(undefined, env);
    const cwd = await shell.select('/work/project');
    await shell.invoke('start', { cwd });
    return { shell, cwd };
  };
  type Shell = Awaited<ReturnType<typeof shellHarness>>;
  type Told = { attached: { id: string; name: string; size: number }[]; refused: { name: string; why: string }[] };
  /** A file of the user, outside the project. */
  const at = (...names: string[]) => path.resolve('/home/me', ...names);
  const put = (shell: Shell, name: string, size = 100) => {
    shell.drive.set(at(name), { size });
    return at(name);
  };
  /** Choose files in the dialog of the system. */
  const choose = async (shell: Shell, ...chosen: string[]) => {
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: chosen });
    return await shell.invoke('choose-attachments', { language: 'ja' }) as Told;
  };
  const kept = (cwd: string, ...names: string[]) => path.join(cwd, '.clavilux', 'attachments', ...names);

  it('are chosen in the dialog of the system, titled in the language of the window, and told of by name and size', async () => {
    const { shell } = await working();
    const told = await choose(shell, put(shell, 'notes.md', 1200), put(shell, 'photo.png', 3_000_000));
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options).toEqual({ title: '添付するファイルを選択', properties: ['openFile', 'multiSelections'] });
    expect(told).toEqual({
      attached: [{ id: expect.any(String), name: 'notes.md', size: 1200 }, { id: expect.any(String), name: 'photo.png', size: 3_000_000 }],
      refused: [],
    });
    expect(new Set(told.attached.map(each => each.id)).size).toBe(2);
    // Where the files lie stays with the shell.
    expect(JSON.stringify(told)).not.toContain('home');
    const titled = async (asked: unknown) => {
      shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: true, filePaths: [] });
      expect(await shell.invoke('choose-attachments', asked)).toBeNull();
      return shell.dialog.showOpenDialog.mock.calls.at(-1)![1].title;
    };
    expect(await titled({ language: 'en' })).toBe('Choose files to attach');
    expect(await titled({ language: 'zh-CN' })).toBe('选择要附上的文件');
    expect(await titled({ language: 'de' })).toBe('Choose files to attach');
    expect(await titled(undefined)).toBe('Choose files to attach');
  });

  it('take a file up to 25 MB, and say of every other one why it is not taken', async () => {
    const { shell } = await working();
    shell.drive.set(at('photos'), 'folder');
    const told = await choose(shell, at('photos'), put(shell, 'film.mp4', MOST + 1), at('gone.txt'), put(shell, 'exactly.bin', MOST));
    expect(told.attached.map(each => [each.name, each.size])).toEqual([['exactly.bin', MOST]]);
    expect(told.refused).toEqual([
      { name: 'photos', why: 'notAFile' }, { name: 'film.mp4', why: 'tooBig' }, { name: 'gone.txt', why: 'gone' },
    ]);
  });

  it('take on a Mac a file up to 25 MB as the Finder counts them, of a million bytes each', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    const told = await choose(shell, put(shell, 'film.mp4', 25_000_001), put(shell, 'windows.bin', MOST), put(shell, 'exactly.bin', 25_000_000));
    expect(told.attached.map(each => [each.name, each.size])).toEqual([['exactly.bin', 25_000_000]]);
    expect(told.refused).toEqual([{ name: 'film.mp4', why: 'tooBig' }, { name: 'windows.bin', why: 'tooBig' }]);
    // A picture that is pasted is held to the same size.
    await expect((async () => shell.invoke('attach-pasted', [{ type: 'image/png', bytes: new ArrayBuffer(25_000_001) }]))())
      .rejects.toThrow('of no size that is');
  });

  it('take the files that were dropped, as the preload names them, and nothing that names none', async () => {
    const { shell } = await working();
    const notes = put(shell, 'notes.md');
    expect(await shell.invoke('attach-paths', [notes])).toEqual({ attached: [{ id: expect.any(String), name: 'notes.md', size: 100 }], refused: [] });
    for (const given of [undefined, notes, [7], ['notes.md'], Array<string>(201).fill(notes)]) {
      await expect((async () => shell.invoke('attach-paths', given))(), String(given).slice(0, 40)).rejects.toThrow('no files that were dropped');
    }
  });

  it('hold two hundred files at most, for all the messages that are being written', async () => {
    const { shell } = await working();
    const notes = put(shell, 'notes.md');
    const first = await shell.invoke('attach-paths', Array<string>(200).fill(notes)) as Told;
    expect(first.attached).toHaveLength(200);
    expect(await shell.invoke('attach-paths', [notes])).toEqual({ attached: [], refused: [{ name: 'notes.md', why: 'tooMany' }] });
    // One that is let go of makes room for one more.
    await shell.invoke('forget-attachments', [first.attached[0].id]);
    expect((await shell.invoke('attach-paths', [notes]) as Told).attached).toHaveLength(1);
  });

  it('are copied into the project when the message goes, beside a file that keeps them out of the history', async () => {
    vi.useFakeTimers({ now: new Date(2026, 9, 16, 15, 30, 12), toFake: ['Date'] });
    try {
      const { shell, cwd } = await working();
      const told = await choose(shell, put(shell, 'notes.md'), put(shell, 'data.csv', 2048));
      const ids = told.attached.map(each => each.id);
      expect(await shell.invoke('keep-attachments', ids)).toEqual({
        kept: ['.clavilux/attachments/20261016-153012/notes.md', '.clavilux/attachments/20261016-153012/data.csv'],
      });
      expect(shell.drive.get(kept(cwd, '20261016-153012', 'data.csv'))).toEqual({ size: 2048 });
      expect(shell.disk.mkdir).toHaveBeenCalledWith(kept(cwd, '20261016-153012'), { recursive: true });
      expect(shell.files.get(kept(cwd, '.gitignore'))).toBe('*\n');
      // A copy is made only where nothing is there yet.
      expect(shell.disk.copyFile.mock.calls.map(called => called[2])).toEqual([1, 1]);
      // The files are held until the page lets go of them, so that a message that did not go
      // can be sent again with them.
      expect(await shell.invoke('keep-attachments', ids)).toEqual({
        kept: ['.clavilux/attachments/20261016-153012/notes (2).md', '.clavilux/attachments/20261016-153012/data (2).csv'],
      });
      await shell.invoke('forget-attachments', ids);
      await expect((async () => shell.invoke('keep-attachments', ids))()).rejects.toThrow('was not chosen');
    } finally {
      vi.useRealTimers();
    }
  });

  it('leave a file that keeps them out of the history as it is, and give a name that is there a number', async () => {
    vi.useFakeTimers({ now: new Date(2026, 0, 2, 3, 4, 5), toFake: ['Date'] });
    try {
      const { shell, cwd } = await working();
      shell.drive.set(kept(cwd, '.gitignore'), { size: 8 });
      shell.files.set(kept(cwd, '.gitignore'), 'written\n');
      shell.drive.set(at('other', 'notes.md'), { size: 1 });
      shell.drive.set(at('other', 'Makefile'), { size: 1 });
      shell.drive.set(at('other', '.env'), { size: 1 });
      const told = await choose(
        shell, put(shell, 'notes.md'), at('other', 'notes.md'), put(shell, 'Makefile'), at('other', 'Makefile'),
        put(shell, '.env'), at('other', '.env'), put(shell, 'odd`name\u0007.txt'),
      );
      const answer = await shell.invoke('keep-attachments', told.attached.map(each => each.id)) as { kept: string[] };
      // A name that begins with a dot has no ending: the number comes at its end.
      expect(answer.kept.map(each => each.split('/').slice(2).join('/'))).toEqual([
        '20260102-030405/notes.md', '20260102-030405/notes (2).md', '20260102-030405/Makefile', '20260102-030405/Makefile (2)',
        '20260102-030405/.env', '20260102-030405/.env (2)', '20260102-030405/odd`name_.txt',
      ]);
      expect(shell.files.get(kept(cwd, '.gitignore'))).toBe('written\n');
    } finally {
      vi.useRealTimers();
    }
  });

  it('copy nothing where a file is gone or no longer fits, or where no project is there to keep them', async () => {
    const { shell } = await working();
    const ids = async (name: string, size = 100) => (await choose(shell, put(shell, name, size))).attached.map(each => each.id);
    const refused = async (given: unknown, said: string) => {
      await expect((async () => shell.invoke('keep-attachments', given))(), JSON.stringify(given)).rejects.toThrow(said);
    };
    const notes = await ids('notes.md');
    const gone = await ids('gone.md');
    shell.drive.delete(at('gone.md'));
    await refused([...notes, ...gone], 'gone.md is not there any more');
    const grown = await ids('grown.md');
    shell.drive.set(at('grown.md'), { size: MOST + 1 });
    await refused(grown, 'grown.md is no longer a file');
    const folder = await ids('folder.md');
    shell.drive.set(at('folder.md'), 'folder');
    await refused(folder, 'folder.md is no longer a file');
    for (const given of [undefined, 'attachment-1', [], [7], ['attachment-999']]) await refused(given, given === undefined || typeof given === 'string' || (Array.isArray(given) && given.length === 0) ? 'no set of files' : 'was not chosen');
    await refused(Array<string>(11).fill(notes[0]), 'no set of files');
    expect(shell.disk.copyFile).not.toHaveBeenCalled();
    // What was refused is still held, and goes once the project is there for it.
    expect(await shell.invoke('keep-attachments', notes)).toMatchObject({ kept: [expect.stringMatching(/notes\.md$/)] });
    const later = await ids('later.md');
    await shell.invoke('stop');
    await refused(later, 'No project is open');
  });

  it('are kept nowhere in a replay, which has no project of its own', async () => {
    const { shell } = await working({});
    const told = await choose(shell, put(shell, 'notes.md'));
    await expect((async () => shell.invoke('keep-attachments', told.attached.map(each => each.id)))()).rejects.toThrow('No project is open');
    expect(shell.disk.copyFile).not.toHaveBeenCalled();
  });

  it('let go of files that are not to go with a message after all', async () => {
    const { shell } = await working();
    const told = await choose(shell, put(shell, 'one.md'), put(shell, 'two.md'));
    const [one, two] = told.attached.map(each => each.id);
    await shell.invoke('forget-attachments', [one, 7, 'attachment-999']);
    await shell.invoke('forget-attachments', 'nothing that is a list');
    await expect((async () => shell.invoke('keep-attachments', [one]))()).rejects.toThrow('was not chosen');
    expect(await shell.invoke('keep-attachments', [two])).toMatchObject({ kept: [expect.stringMatching(/two\.md$/)] });
  });

  it('show the page a picture as an address of its own data, the one held by its id and the one kept by where its message names it', async () => {
    const { shell, cwd } = await working();
    const told = await choose(shell, put(shell, 'shot.png'), put(shell, 'notes.md'), put(shell, 'scan.tiff'));
    const [shot, notes, scan] = told.attached.map(each => each.id);
    expect(await shell.invoke('attachment-picture', shot)).toBe('data:image/png;base64,AQID');
    expect(shell.disk.open).toHaveBeenLastCalledWith(at('shot.png'), 'r');
    const opened = shell.disk.open.mock.calls.length;
    // What is no picture, or of a kind that the page cannot show, or not held, is not read.
    for (const given of [notes, scan, 'attachment-999', 7, undefined]) expect(await shell.invoke('attachment-picture', given)).toBeNull();
    expect(shell.disk.open).toHaveBeenCalledTimes(opened);
    const where = '.clavilux/attachments/20261016-153012/shot (2).JPG';
    expect(await shell.invoke('kept-picture', where)).toBe('data:image/jpeg;base64,AQID');
    expect(shell.disk.open).toHaveBeenLastCalledWith(kept(cwd, '20261016-153012', 'shot (2).JPG'), 'r');
    for (const given of [
      '.clavilux/attachments/../secret.png', '.clavilux/attachments/20261016-153012/../../x.png', '.clavilux/other/1/x.png',
      '.clavilux/attachments/x.png', '.clavilux/attachments/1/2/x.png', 'C:/x/.clavilux/attachments/1/x.png',
      '.clavilux/attachments/1/notes.md', 7, undefined,
    ]) expect(await shell.invoke('kept-picture', given), String(given)).toBeNull();
    expect(shell.disk.open).toHaveBeenCalledTimes(opened + 1);
    // A link there that leads out of the folder is not followed.
    shell.disk.realpath.mockImplementation(async (value: string) => (value.endsWith('.png') ? path.resolve('/elsewhere/x.png') : path.resolve(value)));
    expect(await shell.invoke('kept-picture', '.clavilux/attachments/1/x.png')).toBeNull();
    shell.disk.realpath.mockImplementation(async (value: string) => path.resolve(value));
    // A picture that is too large, or not there, is not shown.
    shell.file.stat.mockResolvedValueOnce({ isFile: () => true, size: 8 * 1024 * 1024 + 1 });
    expect(await shell.invoke('kept-picture', where)).toBeNull();
    shell.disk.open.mockRejectedValueOnce(Object.assign(new Error('missing'), { code: 'ENOENT' }));
    expect(await shell.invoke('attachment-picture', shot)).toBeNull();
    // Without a project of the service, nothing of a project is read.
    await shell.invoke('stop');
    expect(await shell.invoke('kept-picture', where)).toBeNull();
  });

  it('answer none of this to anything but the page of the application', async () => {
    const { shell } = await working();
    const notes = put(shell, 'notes.md');
    const told = await choose(shell, notes);
    const from = (name: string, ...given: unknown[]) => (async () => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated, ...given))();
    await expect(from('choose-attachments', { language: 'en' })).rejects.toThrow('IPC sender');
    await expect(from('attach-paths', [notes])).rejects.toThrow('IPC sender');
    await expect(from('forget-attachments', [told.attached[0].id])).rejects.toThrow('IPC sender');
    await expect(from('keep-attachments', [told.attached[0].id])).rejects.toThrow('IPC sender');
    await expect(from('attachment-picture', told.attached[0].id)).rejects.toThrow('IPC sender');
    await expect(from('kept-picture', '.clavilux/attachments/1/x.png')).rejects.toThrow('IPC sender');
    expect(shell.dialog.showOpenDialog).toHaveBeenCalledTimes(2);
    expect(shell.disk.copyFile).not.toHaveBeenCalled();
    // The file is still held: nothing that was asked from elsewhere let go of it.
    expect(await shell.invoke('keep-attachments', [told.attached[0].id])).toMatchObject({ kept: [expect.any(String)] });
  });
});

describe('tasks at set times, worktrees, the groups of QQ and pasted pictures', () => {
  const real = { CLAVILUX_SERVICE_EXECUTABLE: python };
  const answering = async (out: unknown = {}) => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => ({ out: `${JSON.stringify(out)}\n`, code: 0 });
    return shell;
  };
  const program = (shell: Awaited<ReturnType<typeof shellHarness>>) => shell.setups.at(-1)!.args.slice(2);

  it('has the program list, add and change the tasks, with every value in one word with its option', async () => {
    const shell = await answering({ schedules: [] });
    await expect(shell.invoke('schedules', { what: 'list' })).resolves.toEqual({ schedules: [] });
    expect(program(shell)).toEqual(['schedules', 'list', '--json']);
    const cwd = await shell.select('/work/project');
    const task = {
      name: '--every=x', cwd, prompt: '-p Sum up.', every: 'week', weekday: 'fri', at: '17:00', missed: 'skip', minutes: 30,
    };
    await shell.invoke('schedules', { what: 'add', task });
    expect(program(shell)).toEqual([
      'schedules', 'add', '--name=--every=x', `--cwd=${cwd}`, '--prompt=-p Sum up.', '--every=week', '--minutes=30',
      '--at=17:00', '--weekday=fri', '--missed=skip', '--json',
    ]);
    await shell.invoke('schedules', { what: 'add', task: { name: 'n', cwd, prompt: 'p', every: 'day', at: 'noon', weekday: 'xyz' } });
    expect(program(shell)).toEqual(['schedules', 'add', '--name=n', `--cwd=${cwd}`, '--prompt=p', '--every=day', '--json']);
    await shell.invoke('schedules', { what: 'disable', id: 'a1b2' });
    expect(program(shell)).toEqual(['schedules', 'disable', 'a1b2', '--json']);
    // A task is edited by its id, with every value of the form again.
    await shell.invoke('schedules', { what: 'edit', id: 'a1b2', task: { name: 'n', cwd, prompt: 'p', every: 'hour', at: ':05', missed: 'run' } });
    expect(program(shell)).toEqual([
      'schedules', 'edit', 'a1b2', '--name=n', `--cwd=${cwd}`, '--prompt=p', '--every=hour', '--at=:05', '--missed=run', '--json',
    ]);
  });

  it('lets the folder of a task that is listed be opened as a project, and its task be changed there', async () => {
    const shell = await answering();
    const folder = path.resolve('/work/scheduled');
    await expect(shell.invoke('start', { cwd: folder })).rejects.toThrow('native folder dialog');
    shell.setup.answer = () => ({
      out: `${JSON.stringify({ schedules: [{ id: 't1', cwd: folder }, { id: 't2', cwd: 'relative' }, { id: 't3' }, 'nothing'] })}\n`, code: 0,
    });
    await shell.invoke('schedules', { what: 'list' });
    shell.setup.answer = () => ({ out: '{}\n', code: 0 });
    await shell.invoke('schedules', { what: 'edit', id: 't1', task: { name: 'n', cwd: folder, prompt: 'p', every: 'day', at: '09:00' } });
    expect(program(shell)).toEqual(['schedules', 'edit', 't1', '--name=n', `--cwd=${folder}`, '--prompt=p', '--every=day', '--at=09:00', '--json']);
    await expect(shell.invoke('start', { cwd: folder })).resolves.toMatchObject({ cwd: folder });
  });

  it('asks the disk on macOS how it spells the folder of several tasks once, however many of them run there', async () => {
    const shell = await shellHarness(undefined, real, { platform: 'darwin' });
    const folder = path.resolve('/work/scheduled');
    const other = path.resolve('/work/other');
    const schedules = [{ id: 't1', cwd: folder }, { id: 't2', cwd: other }, { id: 't3', cwd: folder }, { id: 't4', cwd: folder }];
    shell.setup.answer = () => ({ out: `${JSON.stringify({ schedules })}\n`, code: 0 });
    await shell.invoke('schedules', { what: 'list' });
    expect(shell.realpathSync.native.mock.calls.map(([asked]) => asked)).toEqual([folder, other]);
    // Both may be opened as projects all the same.
    await expect(shell.invoke('start', { cwd: other })).resolves.toMatchObject({ cwd: other });
    await expect(shell.invoke('start', { cwd: folder })).resolves.toMatchObject({ cwd: folder });
  });

  it('adds no task in a folder that was not chosen, or that is no task at all', async () => {
    const shell = await answering();
    const cwd = await shell.select('/work/project');
    const runs = shell.setups.length;
    for (const asked of [
      { what: 'add', task: { name: 'n', cwd: path.resolve('/elsewhere'), prompt: 'p', every: 'day' } },
      { what: 'add', task: { name: ' ', cwd, prompt: 'p', every: 'day' } },
      { what: 'add', task: { name: 'n', cwd, prompt: 'a\u0007b', every: 'day' } },
      { what: 'add', task: { name: 'n', cwd, prompt: 'p', every: 'fortnight' } },
      { what: 'remove', id: '--all' },
      { what: 'edit', id: '--all', task: { name: 'n', cwd, prompt: 'p', every: 'day' } },
      { what: 'edit', task: { name: 'n', cwd, prompt: 'p', every: 'day' } },
      { what: 'run', id: 'a1' },
      undefined,
    ]) {
      await expect((async () => shell.invoke('schedules', asked))(), JSON.stringify(asked)).rejects.toThrow();
    }
    expect(shell.setups).toHaveLength(runs);
    shell.setup.answer = () => ({ out: '{"error": "there is no task a1"}\n', code: 2 });
    await expect(shell.invoke('schedules', { what: 'remove', id: 'a1' })).rejects.toThrow('there is no task a1');
    await expect((async () => shell.handlers.get('clavilux:schedules')!(shell.unrelated, { what: 'list' }))()).rejects.toThrow('IPC sender');
  });

  it('has the program make, list and end worktrees in a project that was chosen, and opens what it made', async () => {
    const shell = await answering();
    const cwd = await shell.select('/work/project');
    const made = path.join(cwd, '.clavilux', 'worktrees', 'fix');
    shell.setup.answer = () => ({ out: `${JSON.stringify({ name: 'fix', path: made, branch: 'clavilux/fix', done: 'add' })}\n`, code: 0 });
    await shell.invoke('worktrees', { what: 'add', cwd, name: ' -fix ' });
    expect(program(shell)).toEqual(['worktrees', 'add', `--cwd=${cwd}`, '--json', '--', '-fix']);
    // The worktree that was made may be started in, as a folder that was chosen is.
    await expect(shell.invoke('start', { cwd: made })).resolves.toMatchObject({ cwd: made });
    const listed = path.join(cwd, '.clavilux', 'worktrees', 'other');
    shell.setup.answer = () => ({ out: `${JSON.stringify({ worktrees: [{ name: 'other', path: listed }, 'nothing'] })}\n`, code: 0 });
    await shell.invoke('worktrees', { what: 'list', cwd });
    expect(program(shell)).toEqual(['worktrees', 'list', `--cwd=${cwd}`, '--json']);
    await expect(shell.invoke('start', { cwd: listed })).resolves.toMatchObject({ cwd: listed });
    shell.setup.answer = () => ({ out: '{"name": "fix", "done": "remove"}\n', code: 0 });
    await shell.invoke('worktrees', { what: 'remove', cwd, name: 'fix', force: true });
    expect(program(shell)).toEqual(['worktrees', 'remove', `--cwd=${cwd}`, '--json', '--force', '--', 'fix']);
    await shell.invoke('worktrees', { what: 'merge', cwd, name: 'fix', force: true });
    expect(program(shell)).toEqual(['worktrees', 'merge', `--cwd=${cwd}`, '--json', '--', 'fix']);
  });

  it('ends no worktree outside a project that was chosen, nor one without a name, and says what the program said', async () => {
    const shell = await answering();
    const cwd = await shell.select('/work/project');
    const runs = shell.setups.length;
    for (const asked of [
      { what: 'list', cwd: path.resolve('/elsewhere') },
      { what: 'prune', cwd },
      { what: 'add', cwd, name: ' ' },
      { what: 'add', cwd, name: 'a\nb' },
      { what: 'add', cwd, name: 'x'.repeat(101) },
    ]) {
      await expect((async () => shell.invoke('worktrees', asked))(), JSON.stringify(asked)).rejects.toThrow();
    }
    expect(shell.setups).toHaveLength(runs);
    shell.setup.answer = () => ({ out: '{"error": "there is no worktree x"}\n', code: 2 });
    await expect(shell.invoke('worktrees', { what: 'merge', cwd, name: 'x' })).rejects.toThrow('there is no worktree x');
    // A path that the program names and that is gone is passed over.
    shell.setup.answer = () => ({ out: `${JSON.stringify({ name: 'gone', path: path.resolve('/gone') })}\n`, code: 0 });
    shell.realpathSync.mockImplementation((value: string) => {
      if (path.resolve(value) === path.resolve('/gone')) throw new Error('ENOENT');
      return path.resolve(value);
    });
    await expect(shell.invoke('worktrees', { what: 'add', cwd, name: 'gone' })).resolves.toMatchObject({ name: 'gone' });
  });

  it('has the program list, name, show and forget the groups of QQ', async () => {
    const shell = await answering({ groups: [] });
    await shell.invoke('qq-groups', { what: 'list' });
    expect(program(shell)).toEqual(['qq', '--groups', '--json']);
    await shell.invoke('qq-groups', { what: 'name', id: 'G1', name: ' 家人群 ' });
    expect(program(shell)).toEqual(['qq', '--name-group', 'G1', '家人群', '--json']);
    await shell.invoke('qq-groups', { what: 'name', id: 'G1', name: '' });
    expect(program(shell)).toEqual(['qq', '--name-group', 'G1', ' ', '--json']);
    await shell.invoke('qq-groups', { what: 'memory', id: 'G1' });
    expect(program(shell)).toEqual(['qq', '--memory=G1', '--json']);
    await shell.invoke('qq-groups', { what: 'forget', id: 'G1' });
    expect(program(shell)).toEqual(['qq', '--forget-memory=G1', '--json']);
    const runs = shell.setups.length;
    for (const asked of [
      { what: 'name', id: '--all', name: 'x' },
      { what: 'name', id: 'G1', name: '-x' },
      { what: 'name', id: 'G1', name: 'x'.repeat(65) },
      { what: 'name', id: 'G1', name: 7 },
      { what: 'forget' },
      { what: 'rename', id: 'G1' },
    ]) {
      await expect((async () => shell.invoke('qq-groups', asked))(), JSON.stringify(asked)).rejects.toThrow();
    }
    expect(shell.setups).toHaveLength(runs);
    shell.setup.answer = () => ({ out: '{"error": "no bot of QQ is set up"}\n', code: 2 });
    await expect(shell.invoke('qq-groups', { what: 'list' })).rejects.toThrow('no bot of QQ is set up');
  });

  it('writes pasted pictures into files of its own, and holds them as chosen files', async () => {
    const shell = await shellHarness(undefined, real);
    const bytes = new Uint8Array([137, 80, 78, 71]).buffer;
    const told = await shell.invoke('attach-pasted', [{ type: 'image/png', bytes }, { type: 'image/jpeg', bytes }]) as {
      attached: { name: string; size: number }[];
    };
    expect(told.attached.map(each => each.name)).toEqual([
      expect.stringMatching(/^pasted-\d{8}-\d{6}-1\.png$/), expect.stringMatching(/^pasted-\d{8}-\d{6}-2\.jpg$/),
    ]);
    expect(shell.disk.mkdir).toHaveBeenCalledWith(path.resolve('/clavilux-test/temp/clavilux-pasted'), { recursive: true });
    for (const given of [
      undefined, [], [{ type: 'image/svg+xml', bytes }], [{ type: 'image/png', bytes: new ArrayBuffer(0) }],
      [{ type: 'image/png', bytes: 'not bytes' }], Array(11).fill({ type: 'image/png', bytes }),
    ]) {
      await expect((async () => shell.invoke('attach-pasted', given))(), String(given)).rejects.toThrow();
    }
  });

  it('clears the pasted pictures at the start, and removes each once the page lets go of it and it is not being copied', async () => {
    const shell = await shellHarness(undefined, real);
    const folder = path.resolve('/clavilux-test/temp/clavilux-pasted');
    // No message holds what was pasted before the application started.
    expect(shell.disk.rm).toHaveBeenCalledWith(folder, { recursive: true, force: true });
    const cwd = await shell.select('/work/project');
    await shell.invoke('start', { cwd });
    const bytes = new Uint8Array([137, 80, 78, 71]).buffer;
    const told = await shell.invoke('attach-pasted', [{ type: 'image/png', bytes }, { type: 'image/png', bytes }]) as { attached: { id: string; name: string }[] };
    const [one, two] = told.attached;
    const written = (name: string) => path.join(folder, name);
    expect(shell.drive.has(written(one.name))).toBe(true);
    // A file of the user's that was dropped is never removed.
    const notes = path.resolve('/home/me/notes.md');
    shell.drive.set(notes, { size: 100 });
    const dropped = (await shell.invoke('attach-paths', [notes]) as { attached: { id: string }[] }).attached[0];
    shell.disk.rm.mockClear();
    await shell.invoke('forget-attachments', [one.id, dropped.id]);
    expect(shell.disk.rm.mock.calls).toEqual([[written(one.name), { force: true }]]);
    expect(shell.drive.has(written(one.name))).toBe(false);
    expect(shell.drive.has(notes)).toBe(true);
    // Let go of while it is copied into the project, a picture stays until the copy is done.
    let copied!: () => void;
    const copying = new Promise<void>((resolve) => { copied = resolve; });
    const copy = shell.disk.copyFile.getMockImplementation()!;
    shell.disk.copyFile.mockImplementationOnce(async (from: string, to: string, mode?: number) => { await copying; return copy(from, to, mode); });
    const keeping = shell.invoke('keep-attachments', [two.id]) as Promise<{ kept: string[] }>;
    await vi.waitFor(() => expect(shell.disk.copyFile).toHaveBeenCalled());
    await shell.invoke('forget-attachments', [two.id]);
    expect(shell.drive.has(written(two.name))).toBe(true);
    copied();
    expect((await keeping).kept).toEqual([expect.stringContaining(two.name)]);
    expect(shell.drive.has(written(two.name))).toBe(false);
  });
});

describe('signing in to GitHub', () => {
  const real = { CLAVILUX_SERVICE_EXECUTABLE: python };
  const status = {
    signed_in: { login: 'octocat', name: 'The Octocat', avatar: null },
    install_url: 'https://github.com/apps/clavilux/installations/new',
    repositories: ['octocat/hello'],
  };
  const toldOfGitHub = (shell: Awaited<ReturnType<typeof shellHarness>>) => shell.sent
    .filter(([channel]) => channel === 'clavilux:github').map(([, value]) => value);
  const readerOf = (_shell: Awaited<ReturnType<typeof shellHarness>>, child: any) => ({
    emit: (_: 'line', text: string) => child.stdout.emit('data', Buffer.from(text + '\n')),
  });

  it('asks who is signed in, with room for a picture, and says whether GitHub was to wait', async () => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => ({ out: `${JSON.stringify(status)}\n`, code: 0 });
    await expect(shell.invoke('github-status')).resolves.toEqual({ ...status, skipped: false });
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'login', '--status', '--json']);
    // A picture as an address of data is longer than the answer of setup may be.
    const picture = `data:image/png;base64,${'A'.repeat(1_400_000)}`;
    const pictured = { ...status, signed_in: { ...status.signed_in, avatar: picture } };
    shell.setup.answer = () => ({ out: `${JSON.stringify(pictured)}\n`, code: 0 });
    await expect(shell.invoke('github-status')).resolves.toEqual({ ...pictured, skipped: false });
  });

  it('has nothing to say of GitHub in a replay', async () => {
    const shell = await shellHarness();
    await expect(shell.invoke('github-status')).resolves.toBeNull();
    expect(shell.setups).toEqual([]);
    await expect((async () => shell.invoke('github-sign-in'))()).rejects.toThrow('No service program');
    await expect((async () => shell.invoke('github-sign-out'))()).rejects.toThrow('No service program');
    expect(shell.signIns).toEqual([]);
  });

  it('keeps whether GitHub is to wait, from one start to the next', async () => {
    const shell = await shellHarness(undefined, real);
    shell.setup.answer = () => ({ out: '{"signed_in": null, "install_url": "https://github.com/apps/x/installations/new"}\n', code: 0 });
    await shell.invoke('skip-github', true);
    expect(shell.preferences().githubSkipped).toBe(true);
    await expect(shell.invoke('github-status')).resolves.toMatchObject({ skipped: true });
    // Only a yes is a yes.
    await shell.invoke('skip-github', 'yes');
    expect(shell.preferences().githubSkipped).toBe(false);

    const again = await shellHarness(JSON.stringify({ theme: 'moonveil', recent: [], githubSkipped: true }), real);
    again.setup.answer = shell.setup.answer;
    await expect(again.invoke('github-status')).resolves.toMatchObject({ skipped: true });
    const odd = await shellHarness(JSON.stringify({ githubSkipped: 'true' }), real);
    odd.setup.answer = shell.setup.answer;
    await expect(odd.invoke('github-status')).resolves.toMatchObject({ skipped: false });
  });

  it('tells the page each document that a sign-in writes as it comes, and then that it ended', async () => {
    const shell = await shellHarness(undefined, real);
    await expect(shell.invoke('github-sign-in')).resolves.toBeUndefined();
    const [child] = shell.signIns;
    expect(child.args).toEqual(['-m', 'clavilux', 'login', 'github', '--json']);
    expect(child.options.cwd).toBe(path.resolve('/clavilux-test/home'));
    // On Windows a tree of processes is ended by its first one. Elsewhere it is a group of its own.
    expect(child.options).toMatchObject({ detached: false, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    const reader = readerOf(shell, child);
    reader.emit('line', '{"code": "WDJB-MJHT", "url": "https://github.com/login/device", "expires_in": 899}');
    // What is no document of JSON is told of to nobody.
    for (const odd of ['not JSON', '[1, 2]', 'null', '7', `{"long": "${'x'.repeat(2 * 1024 * 1024)}"}`]) reader.emit('line', odd);
    reader.emit('line', '{"signed_in": {"login": "octocat", "name": null, "avatar": null}}');
    child.emit('close', 0, null);
    expect(toldOfGitHub(shell)).toEqual([
      { code: 'WDJB-MJHT', url: 'https://github.com/login/device', expires_in: 899 },
      { signed_in: { login: 'octocat', name: null, avatar: null } },
      { ended: true },
    ]);
    expect(child.stdout.listenerCount('data')).toBe(0);
  });

  it('runs one sign-in at a time: one that is begun takes the place of the one that runs', async () => {
    const shell = await shellHarness(undefined, real);
    await shell.invoke('github-sign-in');
    await shell.invoke('github-sign-in');
    expect(shell.signIns).toHaveLength(2);
    const [first, second] = shell.signIns;
    expect(first.stdin.end).toHaveBeenCalledOnce();
    expect(second.stdin.end).not.toHaveBeenCalled();
    // What the first one writes from then on, and its end, are told of to nobody.
    readerOf(shell, first).emit('line', '{"error": "stopped", "code": "STOPPED"}');
    first.emit('close', 130, null);
    readerOf(shell, second).emit('line', '{"code": "WDJB-MJHT", "url": "https://github.com/login/device", "expires_in": 899}');
    second.emit('close', 0, null);
    expect(toldOfGitHub(shell)).toEqual([
      { code: 'WDJB-MJHT', url: 'https://github.com/login/device', expires_in: 899 },
      { ended: true },
    ]);
    // Another begins once that one has ended.
    await shell.invoke('github-sign-in');
    expect(shell.signIns).toHaveLength(3);
    expect(second.stdin.end).not.toHaveBeenCalled();
  });

  it('stops a sign-in by closing its input, and ends it where it has not ended a few seconds later', async () => {
    vi.useFakeTimers();
    try {
      const shell = await shellHarness(undefined, real);
      await shell.invoke('github-sign-in');
      const [child] = shell.signIns;
      await shell.invoke('github-cancel');
      expect(child.stdin.end).toHaveBeenCalledOnce();
      // It is heard no more: the page that stopped it knows.
      readerOf(shell, child).emit('line', '{"error": "stopped", "code": "STOPPED"}');
      await vi.advanceTimersByTimeAsync(2_900);
      expect(shell.spawn.mock.calls.some(call => call[0] === 'taskkill.exe')).toBe(false);
      await vi.advanceTimersByTimeAsync(200);
      expect(shell.spawn.mock.calls.at(-1)!.slice(0, 2)).toEqual(['taskkill.exe', ['/pid', String(child.pid), '/T', '/F']]);
      child.emit('close', null, 'SIGKILL');
      expect(toldOfGitHub(shell)).toEqual([]);
      // A stop where none runs stops nothing.
      await shell.invoke('github-cancel');
      expect(child.stdin.end).toHaveBeenCalledOnce();
    } finally {
      vi.useRealTimers();
    }
  });

  it('ends a sign-in that it put in the place of another, where that one has not ended a few seconds later', async () => {
    vi.useFakeTimers();
    try {
      const shell = await shellHarness(undefined, real);
      await shell.invoke('github-sign-in');
      await shell.invoke('github-sign-in');
      const [first, second] = shell.signIns;
      await vi.advanceTimersByTimeAsync(3_100);
      const killed = shell.spawn.mock.calls.filter(call => call[0] === 'taskkill.exe').map(call => call[1][1]);
      expect(killed).toEqual([String(first.pid)]);
      expect(second.stdin.end).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('ends nothing where the sign-in ended once its input was closed, and stops none where none runs', async () => {
    vi.useFakeTimers();
    try {
      const shell = await shellHarness(undefined, real);
      await shell.invoke('github-cancel');
      await shell.invoke('github-sign-in');
      const [child] = shell.signIns;
      await shell.invoke('github-cancel');
      child.emit('close', 0, null);
      await vi.advanceTimersByTimeAsync(5_000);
      expect(shell.spawn.mock.calls.some(call => call[0] === 'taskkill.exe')).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('stops a sign-in when the page is gone, and when the windows are closed', async () => {
    const shell = await shellHarness(undefined, real);
    await shell.invoke('github-sign-in');
    shell.window.webContents.emit('render-process-gone');
    expect(shell.signIns[0].stdin.end).toHaveBeenCalledOnce();
    shell.signIns[0].emit('close', 0, null);
    await shell.invoke('github-sign-in');
    shell.app.emit('window-all-closed');
    expect(shell.signIns[1].stdin.end).toHaveBeenCalledOnce();
  });

  it('says why a sign-in could not be started, and lets another begin', async () => {
    const shell = await shellHarness(undefined, real);
    const failed = Object.assign(new EventEmitter(), {
      pid: 0, exitCode: null as number | null, signalCode: null,
      stdout: new EventEmitter(), stderr: new EventEmitter(), stdin: Object.assign(new EventEmitter(), { end: vi.fn() }),
    });
    shell.spawn.mockImplementationOnce(() => {
      queueMicrotask(() => failed.emit('error', new Error('spawn ENOENT')));
      return failed;
    });
    await expect((async () => shell.invoke('github-sign-in'))()).rejects.toThrow('The sign-in could not be started: spawn ENOENT');
    // It is no sign-in that runs: its end is told of to nobody, and there is nothing of it to stop.
    failed.emit('close', -2, null);
    await shell.invoke('github-cancel');
    expect(toldOfGitHub(shell)).toEqual([]);
    expect(failed.stdin.end).not.toHaveBeenCalled();
    await expect(shell.invoke('github-sign-in')).resolves.toBeUndefined();
    // An error of a program that started, such as one of a stop, leaves it to end by itself.
    const [child] = shell.signIns;
    child.emit('error', new Error('kill EPERM'));
    child.emit('error', new Error('kill EPERM'));
    readerOf(shell, child).emit('line', '{"code": "WDJB-MJHT", "url": "https://github.com/login/device", "expires_in": 899}');
    child.emit('close', 0, null);
    expect(toldOfGitHub(shell)).toEqual([
      { code: 'WDJB-MJHT', url: 'https://github.com/login/device', expires_in: 899 },
      { ended: true },
    ]);
  });

  it('signs out with the program, and answers what it says', async () => {
    const shell = await shellHarness(undefined, real);
    const said = { signed_out: true, revoke: 'https://github.com/settings/apps/authorizations' };
    shell.setup.answer = () => ({ out: `${JSON.stringify(said)}\n`, code: 0 });
    await expect(shell.invoke('github-sign-out')).resolves.toEqual(said);
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'logout', 'github', '--json']);
  });

  it('answers none of this to anything but the page of the application', async () => {
    const shell = await shellHarness(undefined, real);
    for (const name of ['github-status', 'github-sign-in', 'github-cancel', 'github-sign-out', 'skip-github']) {
      await expect((async () => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated, true))()).rejects.toThrow('IPC sender');
    }
    expect(shell.signIns).toEqual([]);
    expect(shell.setups).toEqual([]);
  });
});

describe('newer versions of the application', () => {
  const RELEASES = 'https://api.github.com/repos/Yueran-ML/agent-harness/releases?per_page=30';
  const pageOf = (version: string) => `https://github.com/Yueran-ML/agent-harness/releases/tag/desktop-v${version}`;
  /** A release as GitHub lists it: published, and not one that is tried before it is released. */
  const release = (tag: string, given: Record<string, unknown> = {}) => ({ tag_name: tag, draft: false, prerelease: false, ...given });
  /** What GitHub answers, with a status, and a body as it is sent. */
  const answered = (body: unknown, status = 200) => ({
    status, ok: status >= 200 && status < 300, text: async () => (typeof body === 'string' ? body : JSON.stringify(body)),
  });
  const none = { newer: null, page: null, failure: null };
  /** A package whose GitHub lists these releases. */
  const packageWith = async (releases: unknown[], system: System = {}) => {
    const shell = await shellHarness(undefined, {}, { packaged: true, ...system });
    shell.net.fetch.mockResolvedValue(answered(releases));
    return shell;
  };

  it('says the version that runs, and looks for newer ones only in a package', async () => {
    const source = await shellHarness();
    expect(source.invoke('about')).toEqual({ version: '0.1.2', checks: false, licences: null, bundled: null });
    await expect(source.invoke('updates', { now: true })).rejects.toThrow('does not look for newer versions');
    expect(source.net.fetch).not.toHaveBeenCalled();
    const packaged = await packageWith([], { version: '0.3.1' });
    expect(packaged.invoke('about')).toEqual({ version: '0.3.1', checks: true, licences: path.join(resources, 'licenses'), bundled: null });
  });

  it('says what the package brings, as the credits.json of its licences says, and opens the folder of its licences', async () => {
    const licences = path.join(resources, 'licenses');
    const packaged = await packageWith([]);
    packaged.files.set(path.join(licences, 'credits.json'), JSON.stringify({ ffmpeg: 'LGPL-2.1-or-later', dxc: true, lensfun: false, onnxruntime: true }));
    expect(packaged.invoke('about').bundled).toEqual({ ffmpeg: 'LGPL-2.1-or-later', dxc: true, lensfun: false, onnxruntime: true });
    // What cannot be read says nothing.
    for (const said of ['{', JSON.stringify({ dxc: true }), JSON.stringify({ ffmpeg: 'LGPL 2.1; and more' })]) {
      packaged.files.set(path.join(licences, 'credits.json'), said);
      expect(packaged.invoke('about').bundled).toBeNull();
    }
    await packaged.invoke('open-licences');
    expect(packaged.system.openPath).toHaveBeenCalledWith(licences);
    packaged.system.openPath.mockResolvedValueOnce('No application opens it.');
    await expect((async () => packaged.invoke('open-licences'))()).rejects.toThrow('No application opens it.');
    // From the checkout there is no folder of licences to open.
    const source = await shellHarness();
    await expect((async () => source.invoke('open-licences'))()).rejects.toThrow('has no folder of licences');
    expect(source.system.openPath).not.toHaveBeenCalled();
    await expect((async () => packaged.handlers.get('clavilux:open-licences')!(packaged.unrelated))()).rejects.toThrow('IPC sender');
  });

  it('asks where the environment names from source, which the walks through the window use, and only there', async () => {
    const feed = 'http://127.0.0.1:8123/releases';
    const named = await shellHarness(undefined, { CLAVILUX_UPDATE_FEED: feed });
    named.net.fetch.mockResolvedValue(answered([release('desktop-v0.1.3')]));
    expect(named.invoke('about')).toEqual({ version: '0.1.2', checks: true, licences: null, bundled: null });
    await expect(named.invoke('updates', { now: false })).resolves.toEqual({ newer: '0.1.3', page: pageOf('0.1.3'), failure: null });
    expect(named.net.fetch.mock.calls[0][0]).toBe(feed);
    for (const other of ['', 'file:///C:/releases.json', 'ftp://127.0.0.1/releases', 'http://', 'http://127.0.0.1/a b', 'releases']) {
      const shell = await shellHarness(undefined, { CLAVILUX_UPDATE_FEED: other });
      expect(shell.invoke('about')).toEqual({ version: '0.1.2', checks: false, licences: null, bundled: null });
    }
    // A package asks GitHub, whatever the environment names.
    const packaged = await shellHarness(undefined, { CLAVILUX_UPDATE_FEED: feed }, { packaged: true });
    packaged.net.fetch.mockResolvedValue(answered([]));
    await packaged.invoke('updates', { now: false });
    expect(packaged.net.fetch.mock.calls[0][0]).toBe(RELEASES);
  });

  it('asks GitHub for its releases, and tells of the newest release of the application that comes after the one that runs', async () => {
    const timeout = vi.spyOn(AbortSignal, 'timeout');
    const shell = await packageWith([
      release('v0.9.5'), release('desktop-v0.1.3'), release('desktop-v0.2.0', { draft: true }),
      release('desktop-v0.3.5', { prerelease: true }), release('desktop-v0.1.4-beta'), release('desktop-v0.1.10'),
      null, 'desktop-v9.9.9', release('desktop-v0.1.11', { draft: null }), { tag_name: 'desktop-v3.0.0' },
      { tag_name: 5, draft: false, prerelease: false }, release('desktop-v1234567.0.0'), release('Desktop-v0.3.0'),
      release(' desktop-v0.4.0'), release('desktop-v0.5'), release('desktop-0.6.0'),
    ]);
    await expect(shell.invoke('updates', { now: false })).resolves.toEqual({ newer: '0.1.10', page: pageOf('0.1.10'), failure: null });
    expect(shell.net.fetch).toHaveBeenCalledTimes(1);
    const [address, init] = shell.net.fetch.mock.calls[0];
    expect(address).toBe(RELEASES);
    expect(init.headers).toEqual({ Accept: 'application/vnd.github+json', 'User-Agent': 'Clavilux/0.1.2' });
    expect(init.signal).toBeInstanceOf(AbortSignal);
    expect(timeout.mock.calls).toEqual([[15_000]]);
    // Through a session of its own, kept in memory only: that of the window lets nothing out.
    // It is made once.
    await shell.invoke('updates', { now: true });
    expect(shell.partitions).toEqual(['clavilux-releases']);
  });

  it('goes by the numbers of a version, the first of them first', async () => {
    const newestOf = async (tags: string[], version = '0.1.2') => {
      const shell = await packageWith(tags.map(tag => release(tag)), { version });
      return ((await shell.invoke('updates', { now: false })) as { newer: string | null }).newer;
    };
    expect(await newestOf(['desktop-v0.9.9', 'desktop-v1.0.0', 'desktop-v0.10.0'])).toBe('1.0.0');
    expect(await newestOf(['desktop-v0.2.0', 'desktop-v0.10.0', 'desktop-v0.9.0'])).toBe('0.10.0');
    expect(await newestOf(['desktop-v0.1.3', 'desktop-v0.1.20', 'desktop-v0.1.4'])).toBe('0.1.20');
    expect(await newestOf(['desktop-v0.2.0'])).toBe('0.2.0');
    expect(await newestOf(['desktop-v1.0.0'])).toBe('1.0.0');
    // A release that is the one that runs, or comes before it, is none to tell of.
    expect(await newestOf(['desktop-v0.1.2'])).toBeNull();
    expect(await newestOf(['desktop-v0.1.1', 'desktop-v0.0.9'])).toBeNull();
    expect(await newestOf(['desktop-v0.9.9', 'desktop-v0.10.0'], '1.0.0')).toBeNull();
    expect(await newestOf(['desktop-v1.0.0'], '1.0.1')).toBeNull();
    expect(await newestOf([])).toBeNull();
    // A version that runs and is no release, as one from source can be, has none after it.
    expect(await newestOf(['desktop-v0.1.3'], '0.1.2-dev')).toBeNull();
  });

  it('says why it is not known: GitHub was not reached, turned the question away, or gave no list', async () => {
    const said = async (answer: () => Promise<unknown>) => {
      const shell = await packageWith([]);
      shell.net.fetch.mockImplementation(answer);
      return ((await shell.invoke('updates', { now: false })) as { failure: string | null }).failure;
    };
    expect(await said(async () => { throw new Error('getaddrinfo ENOTFOUND api.github.com'); })).toBe('network');
    expect(await said(async () => ({ status: 200, ok: true, text: async () => { throw new Error('The connection was reset.'); } }))).toBe('network');
    expect(await said(async () => answered({ message: 'API rate limit exceeded' }, 403))).toBe('busy');
    expect(await said(async () => answered({ message: 'Too many requests' }, 429))).toBe('busy');
    expect(await said(async () => answered({ message: 'Not Found' }, 404))).toBe('unreadable');
    expect(await said(async () => answered('', 500))).toBe('unreadable');
    // What comes with a status of failure is not read, though it were a list.
    expect(await said(async () => answered([release('desktop-v0.1.3')], 500))).toBe('unreadable');
    expect(await said(async () => answered('<html>Unicorn!</html>'))).toBe('unreadable');
    expect(await said(async () => answered({ message: 'Moved' }))).toBe('unreadable');
    expect(await said(async () => answered('null'))).toBe('unreadable');
    // A list beyond what is read is none. One of that length is read.
    const most = 4 * 1024 * 1024;
    expect(await said(async () => answered(`[${' '.repeat(most - 1)}]`))).toBe('unreadable');
    expect(await said(async () => answered(`[${' '.repeat(most - 2)}]`))).toBeNull();
  });

  it('takes an answer of the last hour as it is, unless it is asked now, and asks again after a failure', async () => {
    vi.useFakeTimers({ now: 1_000_000, toFake: ['Date'] });
    try {
      const shell = await packageWith([release('desktop-v0.1.3')]);
      const found = { newer: '0.1.3', page: pageOf('0.1.3'), failure: null };
      await expect(shell.invoke('updates', { now: false })).resolves.toEqual(found);
      shell.net.fetch.mockResolvedValue(answered([release('desktop-v0.1.4')]));
      vi.setSystemTime(1_000_000 + 60 * 60_000 - 1);
      await expect(shell.invoke('updates', { now: false })).resolves.toEqual(found);
      await expect(shell.invoke('updates', {})).resolves.toEqual(found);
      expect(shell.net.fetch).toHaveBeenCalledTimes(1);
      // Asked now, GitHub is asked now, and its answer is the one that is kept from then on.
      await expect(shell.invoke('updates', { now: true })).resolves.toEqual({ newer: '0.1.4', page: pageOf('0.1.4'), failure: null });
      expect(shell.net.fetch).toHaveBeenCalledTimes(2);
      vi.setSystemTime(1_000_000 + 2 * 60 * 60_000 - 2);
      await shell.invoke('updates', { now: false });
      expect(shell.net.fetch).toHaveBeenCalledTimes(2);
      vi.setSystemTime(1_000_000 + 2 * 60 * 60_000);
      shell.net.fetch.mockResolvedValue(answered([]));
      await expect(shell.invoke('updates', { now: false })).resolves.toEqual(none);
      expect(shell.net.fetch).toHaveBeenCalledTimes(3);
      // What failed is not kept: the next question asks GitHub again.
      shell.net.fetch.mockRejectedValue(new Error('offline'));
      await expect(shell.invoke('updates', { now: true })).resolves.toEqual({ ...none, failure: 'network' });
      shell.net.fetch.mockResolvedValue(answered([release('desktop-v0.1.5')]));
      await expect(shell.invoke('updates', { now: false })).resolves.toEqual({ newer: '0.1.5', page: pageOf('0.1.5'), failure: null });
      expect(shell.net.fetch).toHaveBeenCalledTimes(5);
    } finally {
      vi.useRealTimers();
    }
  });

  it('asks one question at a time', async () => {
    const shell = await packageWith([]);
    let answer!: (value: unknown) => void;
    shell.net.fetch.mockReturnValueOnce(new Promise(resolve => { answer = resolve; }));
    const first = shell.invoke('updates', { now: false });
    const second = shell.invoke('updates', { now: true });
    expect(shell.net.fetch).toHaveBeenCalledTimes(1);
    answer(answered([release('desktop-v0.1.3')]));
    const found = { newer: '0.1.3', page: pageOf('0.1.3'), failure: null };
    await expect(first).resolves.toEqual(found);
    await expect(second).resolves.toEqual(found);
    // Once it is answered, the next question that is asked now asks GitHub again.
    await shell.invoke('updates', { now: true });
    expect(shell.net.fetch).toHaveBeenCalledTimes(2);
  });

  it('answers only the page of the application', async () => {
    const shell = await packageWith([release('desktop-v0.1.3')]);
    expect(() => shell.handlers.get('clavilux:about')!(shell.unrelated)).toThrow('IPC sender');
    await expect((async () => shell.handlers.get('clavilux:updates')!(shell.unrelated, { now: true }))()).rejects.toThrow('IPC sender');
    expect(shell.net.fetch).not.toHaveBeenCalled();
  });
});

describe('the assistant in Feishu', () => {
  const real = { CLAVILUX_SERVICE_EXECUTABLE: python };
  const app = {
    set_up: true, domain: 'feishu', app_id: 'cli_a1b2c3d4', console: 'https://open.feishu.cn/app', paired: false,
    running: false, state: null, code: null, error: null,
  };
  const feishuPage = pathToFileURL(path.resolve(path.dirname(mainPath), '../dist/feishu.html')).href;
  const logOfFeishu = path.resolve('/clavilux-test/logs/clavilux-feishu.log');
  const toldOfFeishu = (shell: Awaited<ReturnType<typeof shellHarness>>) => shell.sent
    .filter(([channel]) => channel === 'clavilux:feishu').map(([, value]) => value);
  const readerOf = (_shell: Awaited<ReturnType<typeof shellHarness>>, child: any) => ({
    emit: (_: 'line', text: string) => child.stdout.emit('data', Buffer.from(text + '\n')),
  });
  /** The shell with an app set up, which the program says of whenever it is asked. */
  const withApp = async (kept?: string) => {
    const shell = await shellHarness(kept, real);
    shell.setup.answer = (args) => (args.includes('--status')
      ? { out: `${JSON.stringify(app)}\n`, code: 0 }
      : args.includes('--forget') ? { out: '{"forgotten": true}\n', code: 0 }
        : { out: '{"stored": {"domain": "feishu", "app_id": "cli_a1b2c3d4"}, "secret_in": "keyring"}\n', code: 0 });
    return shell;
  };
  /** End an assistant that runs, as it ends once its input was closed. */
  const ended = (child: any, code = 0) => {
    child.exitCode = code;
    child.emit('close', code, null);
  };

  it('has nothing to say of it in a replay', async () => {
    const shell = await shellHarness();
    await expect(shell.invoke('feishu-status')).resolves.toBeNull();
    await expect((async () => shell.invoke('feishu-start'))()).rejects.toThrow('No service program');
    await expect((async () => shell.invoke('set-up-feishu', { language: 'en' }))()).rejects.toThrow('No service program');
    expect(shell.bots).toEqual([]);
    expect(shell.setups).toEqual([]);
  });

  it('asks the program how the assistant is doing, and adds what the shell knows of it', async () => {
    const shell = await withApp();
    await expect(shell.invoke('feishu-status')).resolves.toEqual({ ...app, own: false, on: false, ended: null });
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'feishu', '--status', '--json']);
    expect(shell.setups.at(-1)!.input).toBe('');
  });

  it('starts the assistant, tells the page what it says of itself, and that it ended', async () => {
    const shell = await withApp();
    await expect(shell.invoke('feishu-start')).resolves.toBeUndefined();
    const [child] = shell.bots;
    expect(child.args).toEqual(['-m', 'clavilux', 'feishu', '--json']);
    expect(child.options.cwd).toBe(path.resolve('/clavilux-test/home'));
    expect(child.options).toMatchObject({ detached: false, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    expect(child.stderr.pipe).toHaveBeenCalledOnce();
    // It runs again at the next start of the application, until the user stops it.
    expect(shell.preferences().feishuOn).toBe(true);
    await expect(shell.invoke('feishu-status')).resolves.toMatchObject({ own: true, on: true });

    const reader = readerOf(shell, child);
    reader.emit('line', '{"state": "connecting", "paired": false, "code": "123456", "error": null}');
    // What is no document of JSON, or no object, or longer than such a line is, is passed over.
    for (const line of ['not json', '[1, 2]', 'null', `{"state": "${'x'.repeat(70_000)}"}`]) reader.emit('line', line);
    reader.emit('line', '{"state": "connected", "paired": false, "code": "123456", "error": null}');
    child.stderr.emit('data', Buffer.from('clavilux: connected to Feishu\nclavilux: the session of the assistant cannot be opened: it is open elsewhere\n'));
    ended(child, 1);
    expect(toldOfFeishu(shell)).toEqual([
      { state: 'connecting', paired: false, code: '123456', error: null },
      { state: 'connected', paired: false, code: '123456', error: null },
      { ended: true, code: 1, said: 'the session of the assistant cannot be opened: it is open elsewhere' },
    ]);
    // A page that asks later is told how it ended, until another one starts.
    await expect(shell.invoke('feishu-status')).resolves.toMatchObject({
      own: false, ended: { code: 1, said: 'the session of the assistant cannot be opened: it is open elsewhere' },
    });
    await shell.invoke('feishu-start');
    await expect(shell.invoke('feishu-status')).resolves.toMatchObject({ own: true, ended: null });
  });

  it('tells nothing that an assistant writes once it has ended', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start');
    const [child] = shell.bots;
    const reader = readerOf(shell, child);
    ended(child);
    reader.emit('line', '{"state": "connected", "paired": true, "code": null, "error": null}');
    expect(toldOfFeishu(shell)).toEqual([{ ended: true, code: 0, said: '' }]);
  });

  it('runs one assistant at most, and tells nothing of one that ended well', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start');
    await shell.invoke('feishu-start');
    expect(shell.bots).toHaveLength(1);
    // A line that it wrote last and did not end is told as far as it came.
    shell.bots[0].stderr.emit('data', Buffer.from('clavilux: stopped'));
    ended(shell.bots[0]);
    expect(toldOfFeishu(shell)).toEqual([{ ended: true, code: 0, said: 'stopped' }]);
    await expect(shell.invoke('feishu-status')).resolves.toMatchObject({ ended: null });
  });

  it('stops the assistant by closing its input, and ends it where it has not ended a few seconds later', async () => {
    vi.useFakeTimers();
    try {
      const shell = await withApp();
      await shell.invoke('feishu-start');
      const [child] = shell.bots;
      const stopped = shell.invoke('feishu-stop') as Promise<void>;
      expect(child.stdin.end).toHaveBeenCalledOnce();
      // It is not started with the application any more.
      expect(shell.preferences().feishuOn).toBe(false);
      await vi.advanceTimersByTimeAsync(5_900);
      expect(shell.spawn.mock.calls.some(call => call[0] === 'taskkill.exe')).toBe(false);
      await vi.advanceTimersByTimeAsync(200);
      expect(shell.spawn.mock.calls.at(-1)!.slice(0, 2)).toEqual(['taskkill.exe', ['/pid', String(child.pid), '/T', '/F']]);
      // It has stopped once it has ended, and not before.
      let done = false;
      void stopped.then(() => { done = true; });
      await vi.advanceTimersByTimeAsync(1_000);
      expect(done).toBe(false);
      child.emit('close', null, 'SIGKILL');
      await expect(stopped).resolves.toBeUndefined();
      // A stop where none runs stops nothing.
      await shell.invoke('feishu-stop');
      expect(child.stdin.end).toHaveBeenCalledOnce();
    } finally {
      vi.useRealTimers();
    }
  });

  it('says that the assistant did not stop where it is still there after it was ended', async () => {
    vi.useFakeTimers();
    try {
      const shell = await withApp();
      await shell.invoke('feishu-start');
      const [child] = shell.bots;
      const stopped = shell.invoke('feishu-stop') as Promise<void>;
      const refused = expect(stopped).rejects.toThrow('The assistant in Feishu did not end.');
      await vi.advanceTimersByTimeAsync(6_000 + 5_000);
      await refused;
      // It runs still, as far as the shell knows: no other is started beside it.
      await expect(shell.invoke('feishu-status')).resolves.toMatchObject({ own: true });
      await shell.invoke('feishu-start');
      expect(shell.bots).toHaveLength(1);
      // Nor is an app stored or deleted while it may run.
      const forgetting = expect((async () => shell.invoke('feishu-forget'))()).rejects.toThrow('did not end');
      await vi.advanceTimersByTimeAsync(6_000 + 5_000);
      await forgetting;
      expect(shell.setups.filter(run => run.args.includes('--forget'))).toEqual([]);
      ended(child);
    } finally {
      vi.useRealTimers();
    }
  });

  it('starts nothing once the application is closing', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start');
    const [child] = shell.bots;
    const stopping = shell.invoke('feishu-stop') as Promise<void>;
    // A start that waits for the stop to end, while the windows are closed meanwhile.
    const starting = shell.invoke('feishu-start') as Promise<void>;
    shell.app.emit('window-all-closed');
    ended(child);
    await stopping;
    await starting;
    await settled();
    expect(shell.bots).toHaveLength(1);
    expect(shell.app.quit).toHaveBeenCalled();
  });

  it('keeps the window for the app open while an app is stored from it', async () => {
    const shell = await withApp();
    shell.setup.answer = () => null;
    void shell.invoke('set-up-feishu', { language: 'en' });
    await Promise.resolve();
    const storing = shell.asFeishuWindow('store', { domain: 'feishu', app_id: 'cli_a1b2c3d4', app_secret: 'made up' }) as Promise<unknown>;
    await settled();
    const closing = { preventDefault: vi.fn() };
    shell.feishuWindow().emit('close', closing);
    expect(closing.preventDefault).toHaveBeenCalledOnce();
    answer(shell.setups.at(-1)!, { stored: { domain: 'feishu', app_id: 'cli_a1b2c3d4' }, secret_in: 'keyring' });
    await storing;
    const later = { preventDefault: vi.fn() };
    shell.feishuWindow().emit('close', later);
    expect(later.preventDefault).not.toHaveBeenCalled();
  });

  it('ends nothing where the assistant ended once its input was closed', async () => {
    vi.useFakeTimers();
    try {
      const shell = await withApp();
      await shell.invoke('feishu-start');
      const [child] = shell.bots;
      const stopped = shell.invoke('feishu-stop') as Promise<void>;
      // Two stops at once wait for the same end.
      const again = shell.invoke('feishu-stop') as Promise<void>;
      ended(child);
      await expect(Promise.all([stopped, again])).resolves.toEqual([undefined, undefined]);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(shell.spawn.mock.calls.some(call => call[0] === 'taskkill.exe')).toBe(false);
      expect(child.stdin.end).toHaveBeenCalledOnce();
    } finally {
      vi.useRealTimers();
    }
  });

  it('deletes the app once the assistant has stopped', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start');
    const [child] = shell.bots;
    const forgetting = shell.invoke('feishu-forget') as Promise<unknown>;
    await settled();
    expect(child.stdin.end).toHaveBeenCalledOnce();
    expect(shell.setups.filter(run => run.args.includes('--forget'))).toEqual([]);
    ended(child);
    await expect(forgetting).resolves.toEqual({ forgotten: true });
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'feishu', '--forget', '--json']);
    expect(shell.preferences().feishuOn).toBe(false);
  });

  it('says why the assistant could not be started, and lets another start', async () => {
    const shell = await withApp();
    const failed = Object.assign(new EventEmitter(), {
      pid: 0, exitCode: null as number | null, signalCode: null,
      stdout: new EventEmitter(), stderr: Object.assign(new EventEmitter(), { pipe: vi.fn() }),
      stdin: Object.assign(new EventEmitter(), { end: vi.fn() }),
    });
    shell.spawn.mockImplementationOnce(() => {
      queueMicrotask(() => failed.emit('error', new Error('spawn ENOENT')));
      return failed;
    });
    await expect((async () => shell.invoke('feishu-start'))()).rejects.toThrow('The assistant in Feishu could not be started: spawn ENOENT');
    failed.emit('close', -2, null);
    expect(toldOfFeishu(shell)).toEqual([]);
    expect(shell.preferences()).toBeNull();
    await expect(shell.invoke('feishu-status')).resolves.toMatchObject({ own: false, ended: { code: null, said: 'spawn ENOENT' } });
    await shell.invoke('feishu-stop');
    expect(failed.stdin.end).not.toHaveBeenCalled();
    await expect(shell.invoke('feishu-start')).resolves.toBeUndefined();
    // An error of an assistant that started leaves it to end by itself.
    shell.bots[0].emit('error', new Error('kill EPERM'));
    ended(shell.bots[0]);
    expect(toldOfFeishu(shell)).toEqual([{ ended: true, code: 0, said: '' }]);
  });

  it('has the assistant say things by itself in the language of the page that starts it', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start', { language: 'zh-CN' });
    expect(shell.bots[0].args).toEqual(['-m', 'clavilux', 'feishu', '--json', '--language', 'zh']);
    // It is kept for the next start of the application.
    expect(shell.preferences().feishuLanguage).toBe('zh');
    ended(shell.bots[0]);
    await shell.invoke('feishu-start', { language: 'en' });
    expect(shell.bots[1].args).toEqual(['-m', 'clavilux', 'feishu', '--json', '--language', 'en']);
    // A page in a language that the assistant does not speak leaves it to the platform of the app.
    for (const language of ['ja', 'zh', undefined]) {
      ended(shell.bots.at(-1));
      await shell.invoke('feishu-start', { language });
      expect(shell.bots.at(-1).args).toEqual(['-m', 'clavilux', 'feishu', '--json']);
      expect(shell.preferences().feishuLanguage).toBeNull();
    }
    ended(shell.bots.at(-1));
    await shell.invoke('feishu-start');
    expect(shell.bots.at(-1).args).toEqual(['-m', 'clavilux', 'feishu', '--json']);
  });

  it('starts the assistant with the application where it ran when the application was left', async () => {
    const shell = await shellHarness(JSON.stringify({ feishuOn: true }), real);
    await settled();
    expect(shell.bots).toHaveLength(1);
    expect(shell.bots[0].args).toEqual(['-m', 'clavilux', 'feishu', '--json']);
    // In the language that it spoke when it was started, as far as the assistant speaks it.
    const speaking = await shellHarness(JSON.stringify({ feishuOn: true, feishuLanguage: 'zh' }), real);
    const unknown = await shellHarness(JSON.stringify({ feishuOn: true, feishuLanguage: 'fr' }), real);
    await settled();
    expect(speaking.bots[0].args).toEqual(['-m', 'clavilux', 'feishu', '--json', '--language', 'zh']);
    expect(unknown.bots[0].args).toEqual(['-m', 'clavilux', 'feishu', '--json']);
    // And not where it did not, nor in a replay.
    const off = await shellHarness(JSON.stringify({ feishuOn: false }), real);
    const replay = await shellHarness(JSON.stringify({ feishuOn: true }));
    await settled();
    expect([...off.bots, ...replay.bots]).toEqual([]);
  });

  it('lets the assistant stop before the application leaves from the tray', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start');
    const [child] = shell.bots;
    // Closed, the window is put away in the tray, and the assistant goes on.
    const putAway = vi.fn();
    shell.window.emit('close', { preventDefault: putAway });
    expect(putAway).toHaveBeenCalledOnce();
    expect(shell.window.hide).toHaveBeenCalledOnce();
    expect(child.stdin.end).not.toHaveBeenCalled();
    // Quitting from there closes it as where nothing keeps it: the page is asked to end first.
    const [, , quit] = shell.menu.buildFromTemplate.mock.calls.at(-1)![0] as { click?: () => void }[];
    quit.click!();
    expect(shell.window.close).toHaveBeenCalledOnce();
    const preventDefault = vi.fn();
    shell.window.emit('close', { preventDefault });
    expect(preventDefault).toHaveBeenCalledOnce();
    expect(shell.sent.at(-1)?.[0]).toBe('clavilux:shutdown');
    await shell.invoke('stop');
    expect(shell.window.destroy).toHaveBeenCalledOnce();
    expect(child.stdin.end).toHaveBeenCalledOnce();
    expect(shell.app.quit).not.toHaveBeenCalled();
    ended(child);
    await settled();
    expect(shell.app.quit).toHaveBeenCalled();
  });

  it('lets the assistant stop when the windows are all closed', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start');
    const [child] = shell.bots;
    shell.app.emit('window-all-closed');
    await settled();
    expect(child.stdin.end).toHaveBeenCalledOnce();
    expect(shell.app.quit).not.toHaveBeenCalled();
    ended(child);
    await settled();
    expect(shell.app.quit).toHaveBeenCalledOnce();
  });

  it('shows the log of the assistant in its folder', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-log');
    expect(shell.system.showItemInFolder).toHaveBeenCalledWith(logOfFeishu);
  });

  it('answers the calls of the assistant to the main window alone', async () => {
    const shell = await withApp();
    for (const name of ['feishu-status', 'feishu-start', 'feishu-stop', 'feishu-forget', 'feishu-log', 'set-up-feishu']) {
      await expect((async () => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated))()).rejects.toThrow('IPC sender');
    }
    expect(shell.bots).toEqual([]);
    expect(shell.setups).toEqual([]);
  });

  describe('and the window for its app', () => {
    const opened = async (kept?: string) => {
      const shell = await withApp(kept);
      const closed = shell.invoke('set-up-feishu', { language: 'zh-CN', then: 'more' }) as Promise<unknown>;
      await Promise.resolve();
      return { shell, closed };
    };

    it('is a window of its own under the main one, as closed to the world as the main one', async () => {
      const { shell } = await opened();
      const window = shell.feishuWindow();
      expect(shell.windows).toHaveLength(2);
      expect(window.options).toMatchObject({ parent: shell.window, modal: true, resizable: false, height: 720 });
      expect(window.options.webPreferences).toEqual({
        preload: path.join(path.dirname(mainPath), 'feishu-preload.cjs'),
        contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true,
      });
      expect(window.loadFile).toHaveBeenCalledWith(path.resolve(path.dirname(mainPath), '../dist/feishu.html'));
      expect(window.webContents.mainFrame.url).toBe(feishuPage);
      expect(window.webContents.setWindowOpenHandler.mock.calls[0][0]()).toEqual({ action: 'deny' });
      for (const happening of ['will-navigate', 'will-attach-webview']) {
        const event = { preventDefault: vi.fn() };
        window.webContents.emit(happening, event);
        expect(event.preventDefault).toHaveBeenCalledOnce();
      }
      window.emit('ready-to-show');
      expect(window.show).toHaveBeenCalledOnce();
    });

    it('opens once, and says when it has closed whether an app was stored there', async () => {
      const { shell, closed } = await opened();
      const again = shell.invoke('set-up-feishu', { language: 'en' }) as Promise<unknown>;
      expect(shell.windows).toHaveLength(2);
      expect(shell.feishuWindow().focus).toHaveBeenCalledOnce();
      await shell.asFeishuWindow('close');
      await expect(closed).resolves.toEqual({ changed: false });
      await expect(again).resolves.toEqual({ changed: false });
      // Another one opens once that one has closed.
      const next = shell.invoke('set-up-feishu', { language: 'en' }) as Promise<unknown>;
      await Promise.resolve();
      expect(shell.windows).toHaveLength(3);
      await shell.asFeishuWindow('store', { domain: 'feishu', app_id: 'cli_a1b2c3d4', app_secret: 'made up' });
      await shell.asFeishuWindow('close');
      await expect(next).resolves.toEqual({ changed: true });
    });

    it('tells its page the language, the theme and what is set up', async () => {
      const { shell } = await opened(JSON.stringify({ theme: 'moonwhite' }));
      await expect(shell.asFeishuWindow('context')).resolves.toEqual({ language: 'zh-CN', theme: { base: 'moonwhite', colors: {} }, status: app });
      expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'feishu', '--status', '--json']);
      // A language that the shell does not speak is English.
      await shell.asFeishuWindow('close');
      void shell.invoke('set-up-feishu', { language: 'xx' });
      await Promise.resolve();
      await expect(shell.asFeishuWindow('context')).resolves.toMatchObject({ language: 'en' });
    });

    it('hands the program the app on its standard input, and nothing else that came with it', async () => {
      const { shell } = await opened();
      const answer = await shell.asFeishuWindow('store', {
        domain: 'lark', app_id: 'cli_a1b2c3d4', app_secret: 'made up', then: 'more', owner: 'ou_somebody', number: 3,
      });
      expect(answer).toEqual({ stored: { domain: 'feishu', app_id: 'cli_a1b2c3d4' }, secret_in: 'keyring' });
      const run = shell.setups.at(-1)!;
      expect(run.args).toEqual(['-m', 'clavilux', 'feishu', '--from-stdin']);
      expect(JSON.parse(run.input!)).toEqual({ domain: 'lark', app_id: 'cli_a1b2c3d4', app_secret: 'made up' });
      // What is not a text is left out, and the program says what is missing.
      await shell.asFeishuWindow('store', { domain: 3, app_id: null, app_secret: { secret: true } });
      expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({});
      // No secret goes onto a command line.
      expect(shell.setups.flatMap(each => each.args).join(' ')).not.toContain('made up');
    });

    it('is no taller than the work area of the screen that the main window is on', async () => {
      const shell = await withApp();
      shell.screen.workArea.height = 640;
      void shell.invoke('set-up-feishu', { language: 'en' });
      await Promise.resolve();
      expect(shell.feishuWindow().options.height).toBe(640);
    });

    it('stops the assistant that runs while the app is stored, and starts it again then', async () => {
      const { shell } = await opened();
      await shell.invoke('feishu-start');
      const [first] = shell.bots;
      const storing = shell.asFeishuWindow('store', { domain: 'feishu', app_id: 'cli_a1b2c3d4', app_secret: 'made up' }) as Promise<unknown>;
      await settled();
      expect(first.stdin.end).toHaveBeenCalledOnce();
      expect(shell.setups.filter(run => run.args.includes('--from-stdin'))).toEqual([]);
      ended(first);
      await expect(storing).resolves.toMatchObject({ secret_in: 'keyring' });
      await settled();
      expect(shell.bots).toHaveLength(2);
      // One that does not run is not started by a store.
      const stopping = shell.invoke('feishu-stop') as Promise<void>;
      ended(shell.bots[1]);
      await stopping;
      await shell.asFeishuWindow('store', { domain: 'feishu', app_id: 'cli_a1b2c3d4', app_secret: 'made up' });
      await settled();
      expect(shell.bots).toHaveLength(2);
    });

    it('opens the consoles of the two platforms, and no other page', async () => {
      const { shell } = await opened();
      await shell.asFeishuWindow('open-page', 'https://open.feishu.cn/app');
      await shell.asFeishuWindow('open-page', 'https://open.larksuite.com/app');
      expect(shell.system.openExternal.mock.calls).toEqual([['https://open.feishu.cn/app'], ['https://open.larksuite.com/app']]);
      for (const address of ['https://open.feishu.cn/app/cli_a1b2c3d4', 'http://open.feishu.cn/app', 'file:///C:/', 7]) {
        await expect((async () => shell.asFeishuWindow('open-page', address))()).rejects.toThrow('not the console');
      }
      expect(shell.system.openExternal).toHaveBeenCalledTimes(2);
    });

    it('answers its calls to it alone', async () => {
      const { shell } = await opened();
      const main = { sender: shell.window.webContents, senderFrame: shell.window.webContents.mainFrame };
      for (const name of ['context', 'store', 'open-page', 'close']) {
        await expect((async () => shell.handlers.get(`clavilux-feishu:${name}`)!(main, {}))()).rejects.toThrow('the window for the app of Feishu');
      }
      // And none of the main window, nor of the window for the key.
      const asIt = { sender: shell.feishuWindow().webContents, senderFrame: shell.feishuWindow().webContents.mainFrame };
      await expect((async () => shell.handlers.get('clavilux:feishu-start')!(asIt))()).rejects.toThrow('IPC sender');
      await expect((async () => shell.handlers.get('clavilux-key:context')!(asIt))()).rejects.toThrow('IPC sender');
      // Nor once it has closed.
      await shell.asFeishuWindow('close');
      const gone = shell.windows[1];
      await expect((async () => shell.handlers.get('clavilux-feishu:context')!(
        { sender: gone.webContents, senderFrame: gone.webContents.mainFrame }))()).rejects.toThrow('the window for the app of Feishu');
    });
  });
});


describe('the assistant in WeCom', () => {
  const real = { CLAVILUX_SERVICE_EXECUTABLE: python };
  const bot = {
    set_up: true, bot_id: 'aibTestBot0123', paired: false, folder: path.resolve('/home/clavilux-test/Clavilux/wecom'),
    writable: false, running: false, state: null, code: null, error: null,
  };
  const feishuApp = {
    set_up: true, domain: 'feishu', app_id: 'cli_a1b2c3d4', paired: false, running: false, state: null, code: null, error: null,
  };
  const wecomPage = pathToFileURL(path.resolve(path.dirname(mainPath), '../dist/wecom.html')).href;
  const told = (shell: Awaited<ReturnType<typeof shellHarness>>, kind: string) => shell.sent
    .filter(([channel]) => channel === `clavilux:${kind}`).map(([, value]) => value);
  const readerOf = (_shell: Awaited<ReturnType<typeof shellHarness>>, child: any) => ({
    emit: (_: 'line', text: string) => child.stdout.emit('data', Buffer.from(text + '\n')),
  });
  /** The shell with a bot set up, and an app of Feishu, which the program says of whenever it is asked. */
  const withBot = async (kept?: string) => {
    const shell = await shellHarness(kept, real);
    shell.setup.answer = (args) => (args.includes('--status')
      ? { out: `${JSON.stringify(args.includes('wecom') ? bot : feishuApp)}\n`, code: 0 }
      : args.includes('--forget') ? { out: '{"forgotten": true}\n', code: 0 }
        : { out: '{"stored": {"bot_id": "aibTestBot0123"}, "secret_in": "keyring"}\n', code: 0 });
    return shell;
  };
  const ended = (child: any, code = 0) => {
    child.exitCode = code;
    child.emit('close', code, null);
  };

  it('has nothing to say of it in a replay', async () => {
    const shell = await shellHarness();
    await expect(shell.invoke('wecom-status')).resolves.toBeNull();
    await expect((async () => shell.invoke('wecom-start'))()).rejects.toThrow('No service program');
    await expect((async () => shell.invoke('set-up-wecom', { language: 'en' }))()).rejects.toThrow('No service program');
    expect(shell.bots).toEqual([]);
  });

  it('asks the program how the assistant is doing, and adds what the shell knows of it', async () => {
    const shell = await withBot();
    await expect(shell.invoke('wecom-status')).resolves.toEqual({ ...bot, own: false, on: false, ended: null });
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'wecom', '--status', '--json']);
  });

  it('starts the assistant, tells the page what it says of itself on a channel of its own, and that it ended', async () => {
    const shell = await withBot();
    await shell.invoke('wecom-start', { language: 'zh-CN' });
    const [child] = shell.bots;
    expect(child.args).toEqual(['-m', 'clavilux', 'wecom', '--json', '--language', 'zh']);
    expect(child.options.cwd).toBe(path.resolve('/clavilux-test/home'));
    expect(shell.preferences()).toMatchObject({ wecomOn: true, wecomLanguage: 'zh', feishuOn: false, feishuLanguage: null });
    await expect(shell.invoke('wecom-status')).resolves.toMatchObject({ own: true, on: true });
    await expect(shell.invoke('feishu-status')).resolves.toMatchObject({ own: false, on: false });

    readerOf(shell, child).emit('line', '{"state": "connected", "paired": false, "code": "123456", "error": null, "bot_id": "aibTestBot0123"}');
    child.stderr.emit('data', Buffer.from('clavilux: WeCom refused the bot\n'));
    ended(child, 1);
    expect(told(shell, 'wecom')).toEqual([
      { state: 'connected', paired: false, code: '123456', error: null, bot_id: 'aibTestBot0123' },
      { ended: true, code: 1, said: 'WeCom refused the bot' },
    ]);
    expect(told(shell, 'feishu')).toEqual([]);
    await expect(shell.invoke('wecom-status')).resolves.toMatchObject({ own: false, ended: { code: 1, said: 'WeCom refused the bot' } });
    // The assistant in Feishu has nothing to say of it.
    await expect(shell.invoke('feishu-status')).resolves.toMatchObject({ ended: null });
  });

  it('runs beside the assistant in Feishu, and each is stopped alone', async () => {
    const shell = await withBot();
    await shell.invoke('feishu-start');
    await shell.invoke('wecom-start');
    expect(shell.bots.map(child => child.args[2])).toEqual(['feishu', 'wecom']);
    await shell.invoke('wecom-start');
    expect(shell.bots).toHaveLength(2);
    const [feishu, wecom] = shell.bots;
    const stopping = shell.invoke('wecom-stop') as Promise<void>;
    expect(wecom.stdin.end).toHaveBeenCalledOnce();
    expect(feishu.stdin.end).not.toHaveBeenCalled();
    ended(wecom);
    await stopping;
    expect(shell.preferences()).toMatchObject({ wecomOn: false, feishuOn: true });
  });

  it('says that the assistant did not stop where it is still there after it was ended', async () => {
    vi.useFakeTimers();
    try {
      const shell = await withBot();
      await shell.invoke('wecom-start');
      const stopping = (shell.invoke('wecom-stop') as Promise<void>).catch((problem: Error) => problem);
      await vi.advanceTimersByTimeAsync(11_000);
      await expect(stopping).resolves.toEqual(new Error('The assistant in WeCom did not end.'));
    } finally {
      vi.useRealTimers();
    }
  });

  it('says why the assistant could not be started', async () => {
    const shell = await withBot();
    const failed = Object.assign(new EventEmitter(), {
      pid: 0, exitCode: null as number | null, signalCode: null,
      stdout: new EventEmitter(), stderr: Object.assign(new EventEmitter(), { pipe: vi.fn() }),
      stdin: Object.assign(new EventEmitter(), { end: vi.fn() }),
    });
    shell.spawn.mockImplementationOnce(() => {
      queueMicrotask(() => failed.emit('error', new Error('spawn ENOENT')));
      return failed;
    });
    await expect((async () => shell.invoke('wecom-start'))()).rejects.toThrow('The assistant in WeCom could not be started: spawn ENOENT');
    await expect(shell.invoke('wecom-status')).resolves.toMatchObject({ own: false, ended: { code: null, said: 'spawn ENOENT' } });
  });

  it('deletes the bot once the assistant has stopped, and changes what its agent may do with the program', async () => {
    const shell = await withBot();
    await shell.invoke('wecom-start');
    const forgetting = shell.invoke('wecom-forget') as Promise<unknown>;
    await settled();
    ended(shell.bots[0]);
    await expect(forgetting).resolves.toEqual({ forgotten: true });
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'wecom', '--forget', '--json']);
    expect(shell.preferences().wecomOn).toBe(false);
    await shell.invoke('wecom-writable', true);
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'wecom', '--from-stdin']);
    expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({ writable: true });
    await expect((async () => shell.invoke('wecom-writable', 'yes'))()).rejects.toThrow('true or false');
  });

  it('changes the model of the assistant and how hard it thinks with the program', async () => {
    const shell = await withBot();
    await shell.invoke('wecom-thinking', { model: ' deepseek-v4-pro ', effort: 'high', more: 'never' });
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'wecom', '--from-stdin']);
    expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({ model: 'deepseek-v4-pro', effort: 'high' });
    await shell.invoke('wecom-thinking', {});
    expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({ model: null, effort: null });
    const runs = shell.setups.length;
    for (const asked of [{ model: '  ' }, { model: 7 }, { model: 'x'.repeat(201) }, { effort: 'ultra' }]) {
      await expect((async () => shell.invoke('wecom-thinking', asked))(), JSON.stringify(asked)).rejects.toThrow(/model|thinks/);
    }
    expect(shell.setups).toHaveLength(runs);
    await expect((async () => shell.handlers.get('clavilux:wecom-thinking')!(shell.unrelated, {}))()).rejects.toThrow('IPC sender');
  });

  it('shows the log and the folder of the assistant', async () => {
    const shell = await withBot();
    await shell.invoke('wecom-log');
    expect(shell.system.showItemInFolder).toHaveBeenCalledWith(path.resolve('/clavilux-test/logs/clavilux-wecom.log'));
    await shell.invoke('wecom-folder');
    expect(shell.system.openPath).toHaveBeenCalledWith(bot.folder);
  });

  it('starts the assistant with the application where it ran when the application was left, beside the one in Feishu', async () => {
    const shell = await shellHarness(JSON.stringify({ wecomOn: true, wecomLanguage: 'en' }), real);
    await settled();
    expect(shell.bots.map(child => child.args)).toEqual([['-m', 'clavilux', 'wecom', '--json', '--language', 'en']]);
    const both = await shellHarness(JSON.stringify({ feishuOn: true, wecomOn: true, wecomLanguage: 'fr' }), real);
    await settled();
    expect(both.bots.map(child => child.args)).toEqual([['-m', 'clavilux', 'feishu', '--json'], ['-m', 'clavilux', 'wecom', '--json']]);
    // And so does the one in QQ.
    const qq = await shellHarness(JSON.stringify({ qqOn: true, qqLanguage: 'zh' }), real);
    await settled();
    expect(qq.bots.map(child => child.args)).toEqual([['-m', 'clavilux', 'qq', '--json', '--language', 'zh']]);
  });

  it('answers no question of whether the agents of the assistant in QQ may change files', async () => {
    const shell = await shellHarness();
    expect(shell.handlers.has('clavilux:qq-writable')).toBe(false);
    expect(shell.handlers.has('clavilux:wecom-writable')).toBe(true);
  });

  it('keeps the window in the tray while it runs, and lets it stop before the application leaves', async () => {
    const shell = await withBot();
    await shell.invoke('wecom-start');
    const [child] = shell.bots;
    const putAway = vi.fn();
    shell.window.emit('close', { preventDefault: putAway });
    expect(putAway).toHaveBeenCalledOnce();
    expect(shell.window.hide).toHaveBeenCalledOnce();
    const [, , quit] = shell.menu.buildFromTemplate.mock.calls.at(-1)![0] as { click?: () => void }[];
    quit.click!();
    shell.window.emit('close', { preventDefault: vi.fn() });
    await shell.invoke('stop');
    expect(child.stdin.end).toHaveBeenCalledOnce();
    expect(shell.app.quit).not.toHaveBeenCalled();
    ended(child);
    await settled();
    expect(shell.app.quit).toHaveBeenCalled();
  });

  it('waits for every assistant before the application quits', async () => {
    const shell = await withBot();
    await shell.invoke('feishu-start');
    await shell.invoke('wecom-start');
    const [feishu, wecom] = shell.bots;
    const leaving = { preventDefault: vi.fn() };
    shell.app.emit('before-quit', leaving);
    expect(leaving.preventDefault).toHaveBeenCalledOnce();
    shell.app.emit('window-all-closed');
    await settled();
    expect(feishu.stdin.end).toHaveBeenCalledOnce();
    expect(wecom.stdin.end).toHaveBeenCalledOnce();
    ended(feishu);
    await settled();
    expect(shell.app.quit).not.toHaveBeenCalled();
    ended(wecom);
    await settled();
    expect(shell.app.quit).toHaveBeenCalledOnce();
  });

  it('answers the calls of the assistant to the main window alone', async () => {
    const shell = await withBot();
    for (const name of ['wecom-status', 'wecom-start', 'wecom-stop', 'wecom-forget', 'wecom-log', 'wecom-writable', 'wecom-folder', 'set-up-wecom']) {
      await expect((async () => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated))()).rejects.toThrow('IPC sender');
    }
    expect(shell.bots).toEqual([]);
  });

  describe('and the window for its bot', () => {
    const opened = async (kept?: string) => {
      const shell = await withBot(kept);
      const closed = shell.invoke('set-up-wecom', { language: 'ja' }) as Promise<unknown>;
      await Promise.resolve();
      return { shell, closed };
    };

    it('is a window of its own under the main one, with a page and a bridge of its own', async () => {
      const { shell } = await opened();
      const window = shell.wecomWindow();
      expect(window.options).toMatchObject({ parent: shell.window, modal: true, resizable: false });
      expect(window.options.webPreferences).toEqual({
        preload: path.join(path.dirname(mainPath), 'wecom-preload.cjs'),
        contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true,
      });
      expect(window.loadFile).toHaveBeenCalledWith(path.resolve(path.dirname(mainPath), '../dist/wecom.html'));
      expect(window.webContents.mainFrame.url).toBe(wecomPage);
      expect(shell.feishuWindow()).toBeUndefined();
    });

    it('tells its page the language, the theme and the bot, and says when it has closed whether a bot was stored there', async () => {
      const { shell, closed } = await opened(JSON.stringify({ theme: 'moonwhite' }));
      await expect(shell.asWecomWindow('context')).resolves.toEqual({ language: 'ja', theme: { base: 'moonwhite', colors: {} }, status: bot });
      expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'wecom', '--status', '--json']);
      await shell.asWecomWindow('store', { bot_id: 'aibTestBot0123', secret: 'made up' });
      await shell.asWecomWindow('close');
      await expect(closed).resolves.toEqual({ changed: true });
    });

    it('hands the program the bot on its standard input, and nothing else that came with it', async () => {
      const { shell } = await opened();
      const answer = await shell.asWecomWindow('store', {
        bot_id: 'aibTestBot0123', secret: 'made up', domain: 'lark', app_id: 'cli_a1b2c3d4', app_secret: 'other', writable: true,
      });
      expect(answer).toEqual({ stored: { bot_id: 'aibTestBot0123' }, secret_in: 'keyring' });
      const run = shell.setups.at(-1)!;
      expect(run.args).toEqual(['-m', 'clavilux', 'wecom', '--from-stdin']);
      expect(JSON.parse(run.input!)).toEqual({ bot_id: 'aibTestBot0123', secret: 'made up' });
      expect(shell.setups.flatMap(each => each.args).join(' ')).not.toContain('made up');
    });

    it('stops the assistant that runs while the bot is stored, and starts it again then', async () => {
      const { shell } = await opened();
      await shell.invoke('wecom-start');
      const storing = shell.asWecomWindow('store', { bot_id: 'aibTestBot0123', secret: 'made up' }) as Promise<unknown>;
      await settled();
      expect(shell.bots[0].stdin.end).toHaveBeenCalledOnce();
      ended(shell.bots[0]);
      await storing;
      await settled();
      expect(shell.bots.map(child => child.args[2])).toEqual(['wecom', 'wecom']);
    });

    it('opens the admin console of WeCom, and no other page', async () => {
      const { shell } = await opened();
      await shell.asWecomWindow('open-page', 'https://work.weixin.qq.com/wework_admin/frame');
      expect(shell.system.openExternal.mock.calls).toEqual([['https://work.weixin.qq.com/wework_admin/frame']]);
      for (const address of ['https://open.feishu.cn/app', 'https://work.weixin.qq.com/', 'http://work.weixin.qq.com/wework_admin/frame', 7]) {
        await expect((async () => shell.asWecomWindow('open-page', address))()).rejects.toThrow('not the admin console of WeCom');
      }
    });

    it('answers its calls to it alone, and the window for the app of Feishu answers none of them', async () => {
      const { shell } = await opened();
      const main = { sender: shell.window.webContents, senderFrame: shell.window.webContents.mainFrame };
      for (const name of ['context', 'store', 'open-page', 'close']) {
        await expect((async () => shell.handlers.get(`clavilux-wecom:${name}`)!(main, {}))()).rejects.toThrow('the window for the bot of WeCom');
      }
      const asIt = { sender: shell.wecomWindow().webContents, senderFrame: shell.wecomWindow().webContents.mainFrame };
      for (const name of ['clavilux-feishu:context', 'clavilux-feishu:store', 'clavilux:wecom-start']) {
        await expect((async () => shell.handlers.get(name)!(asIt, {}))()).rejects.toThrow(/IPC sender/);
      }
      await shell.asWecomWindow('close');
      // Once it has closed, the window for the app of Feishu opens beside nothing.
      void shell.invoke('set-up-feishu', { language: 'en' });
      await Promise.resolve();
      const feishu = { sender: shell.feishuWindow().webContents, senderFrame: shell.feishuWindow().webContents.mainFrame };
      await expect((async () => shell.handlers.get('clavilux-wecom:context')!(feishu))()).rejects.toThrow('the window for the bot of WeCom');
    });
  });
});

describe('the tray, the start with the system, and one application at a time', () => {
  const real = { CLAVILUX_SERVICE_EXECUTABLE: python };
  const app = {
    set_up: true, domain: 'feishu', app_id: 'cli_a1b2c3d4', console: 'https://open.feishu.cn/app', paired: true,
    running: false, state: null, code: null, error: null, folder: path.resolve('/home/clavilux-test/Clavilux/feishu'), writable: false,
  };
  /** The shell with an app set up, which the program says of whenever it is asked. */
  const withApp = async (system: System = {}, said: Record<string, unknown> = app) => {
    const shell = await shellHarness(undefined, real, system);
    shell.setup.answer = (args) => (args.includes('--status')
      ? { out: `${JSON.stringify(said)}\n`, code: 0 }
      : { out: `${JSON.stringify({ writable: true })}\n`, code: 0 });
    return shell;
  };
  /** The words of the menu of the tray that the shell made last. */
  const menuOf = (shell: Awaited<ReturnType<typeof shellHarness>>) =>
    (shell.menu.buildFromTemplate.mock.calls.at(-1)![0] as { label?: string; type?: string }[]).map(item => item.label ?? item.type);

  it('puts the window away in the tray while the assistant runs, and brings it back from there', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start');
    const putAway = vi.fn();
    shell.window.emit('close', { preventDefault: putAway });
    expect(putAway).toHaveBeenCalledOnce();
    expect(shell.window.hide).toHaveBeenCalledOnce();
    // What plays in the page is not heard from the tray.
    expect(shell.window.webContents.setAudioMuted).toHaveBeenLastCalledWith(true);
    const [tray] = shell.trays;
    expect(tray.image).toBe(path.join(path.dirname(mainPath), 'icon.ico'));
    expect(tray.setToolTip).toHaveBeenCalledWith('Clavilux');
    expect(menuOf(shell)).toEqual(['Open Clavilux', 'separator', 'Quit Clavilux']);
    // A click on the icon, or on what the menu opens with, brings the window back.
    shell.window.minimized = true;
    tray.emit('click');
    expect(shell.window.restore).toHaveBeenCalledOnce();
    expect(shell.window.show).toHaveBeenCalledOnce();
    expect(shell.window.focus).toHaveBeenCalled();
    expect(shell.window.webContents.setAudioMuted).toHaveBeenLastCalledWith(false);
    const [open] = shell.menu.buildFromTemplate.mock.calls.at(-1)![0] as { click?: () => void }[];
    open.click!();
    expect(shell.window.show).toHaveBeenCalledTimes(2);
    // Put away again, it has the same icon.
    shell.window.emit('close', { preventDefault: vi.fn() });
    expect(shell.trays).toHaveLength(1);
    expect(shell.window.hide).toHaveBeenCalledTimes(2);
  });

  it('closes as it did where the assistant does not run', async () => {
    const shell = await withApp();
    const preventDefault = vi.fn();
    shell.window.emit('close', { preventDefault });
    expect(preventDefault).not.toHaveBeenCalled();
    expect(shell.trays).toEqual([]);
    // Nor once the application is closing.
    await shell.invoke('feishu-start');
    shell.app.emit('before-quit', { preventDefault: vi.fn() });
    const later = vi.fn();
    shell.window.emit('close', { preventDefault: later });
    expect(later).not.toHaveBeenCalled();
    expect(shell.trays).toEqual([]);
  });

  it('draws the icon of the tray from the picture of the application on macOS', async () => {
    const shell = await withApp({ platform: 'darwin' });
    await shell.invoke('feishu-start');
    shell.window.emit('close', { preventDefault: vi.fn() });
    expect(shell.window.hide).toHaveBeenCalled();
    expect(shell.trays).toHaveLength(0);
    shell.inShell('toTray()');
    expect(shell.pictures.createFromPath).toHaveBeenCalledWith(path.resolve(path.dirname(mainPath), '../dist/clavilux-icon.png'));
    // 16 points, at 1× and at 2× for a display of Retina.
    const file = path.resolve(path.dirname(mainPath), '../dist/clavilux-icon.png');
    expect(shell.trays[0].image).toMatchObject({ file, size: { width: 16, height: 16, quality: 'best' } });
    expect(shell.trays[0].image.representations).toEqual([
      { scaleFactor: 2, width: 32, height: 32, buffer: Buffer.from(JSON.stringify({ file, size: { width: 32, height: 32, quality: 'best' } })) },
    ]);
    // A click on its icon in the Dock brings the window back.
    shell.app.emit('activate');
    expect(shell.window.show).toHaveBeenCalledOnce();
  });

  it('speaks in the language of the page in the tray, and of the system before the page has said it', async () => {
    const chinese = await withApp({ locale: 'zh-CN' });
    await chinese.invoke('feishu-start');
    chinese.window.emit('close', { preventDefault: vi.fn() });
    expect(menuOf(chinese)).toEqual(['打开 Clavilux', 'separator', '退出 Clavilux']);
    await chinese.invoke('set-language', 'ja');
    expect(menuOf(chinese)).toEqual(['Clavilux を開く', 'separator', 'Clavilux を終了']);
    expect(chinese.preferences().language).toBe('ja');
    await expect((async () => chinese.invoke('set-language', 'fr'))()).rejects.toThrow('Unknown language of the page');
    // What the page said last holds at the next start too, whatever the system speaks.
    const kept = await shellHarness(JSON.stringify({ language: 'zh-CN' }), real, { locale: 'ja-JP' });
    kept.setup.answer = () => ({ out: `${JSON.stringify(app)}\n`, code: 0 });
    await kept.invoke('feishu-start');
    kept.window.emit('close', { preventDefault: vi.fn() });
    expect(menuOf(kept)).toEqual(['打开 Clavilux', 'separator', '退出 Clavilux']);
    // A language that the shell does not speak is not kept, and the page has not changed it before the tray.
    const odd = await shellHarness(JSON.stringify({ language: 'fr' }), real, { locale: 'ja-JP' });
    odd.setup.answer = () => ({ out: `${JSON.stringify(app)}\n`, code: 0 });
    await odd.invoke('feishu-start');
    odd.window.emit('close', { preventDefault: vi.fn() });
    expect(menuOf(odd)).toEqual(['Clavilux を開く', 'separator', 'Clavilux を終了']);
    const writes = () => odd.writeFileSync.mock.calls.filter(([file]) => String(file).startsWith(preferencesFile)).length;
    const before = writes();
    await odd.invoke('set-language', 'en');
    expect(odd.preferences().language).toBe('en');
    // The same language again is not written down again.
    await odd.invoke('set-language', 'en');
    expect(writes()).toBe(before + 1);
  });

  it('starts at login in the tray, with its window put away', async () => {
    const shell = await withApp({ argv: ['--hidden'] });
    expect(shell.window.options.show).toBe(false);
    expect(shell.trays).toHaveLength(1);
    expect(shell.window.webContents.setAudioMuted).toHaveBeenLastCalledWith(true);
    // Started otherwise, it shows its window.
    const shown = await withApp();
    expect(shown.window.options.show).toBe(true);
    expect(shown.trays).toEqual([]);
  });

  it('shows its window where it was started again while it started at login', async () => {
    const shell = await withApp({ argv: ['--hidden'], beforeReady: (started) => started.emit('second-instance') });
    expect(shell.window.options.show).toBe(false);
    expect(shell.window.show).toHaveBeenCalledOnce();
    expect(shell.window.webContents.setAudioMuted).toHaveBeenLastCalledWith(false);
    expect(shell.trays).toEqual([]);
  });

  it('shows the window of the application that runs where it is started again, and the second ends', async () => {
    const first = await withApp();
    first.app.emit('second-instance');
    expect(first.window.show).toHaveBeenCalledOnce();
    expect(first.app.quit).not.toHaveBeenCalled();
    const second = await shellHarness(undefined, real, { alone: false });
    await settled();
    expect(second.app.quit).toHaveBeenCalledOnce();
    expect(second.windows).toEqual([]);
  });

  it('stops what runs where Windows ends the session', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-start');
    const [child] = shell.bots;
    shell.window.emit('session-end');
    await settled();
    expect(child.stdin.end).toHaveBeenCalledOnce();
    child.exitCode = 0;
    child.emit('close', 0, null);
    await settled();
    expect(shell.app.quit).toHaveBeenCalled();
  });

  it('starts with the system in the tray where it is a package on Windows', async () => {
    const shell = await withApp({ packaged: true });
    expect(shell.invoke('login-item')).toEqual({ offered: true, on: false, approval: false });
    expect(shell.invoke('set-login-item', true)).toEqual({ offered: true, on: true, approval: false });
    expect(shell.app.setLoginItemSettings).toHaveBeenLastCalledWith({ openAtLogin: true, path: 'Clavilux.exe', args: ['--hidden'] });
    expect(shell.app.getLoginItemSettings).toHaveBeenLastCalledWith({ path: 'Clavilux.exe', args: ['--hidden'] });
    expect(shell.invoke('set-login-item', false)).toEqual({ offered: true, on: false, approval: false });
    await expect((async () => shell.invoke('set-login-item', 'yes'))()).rejects.toThrow('on or off');
    // Not from the checkout, nor on another system.
    for (const system of [{}, { platform: 'darwin' as const }, { packaged: true, platform: 'linux' as const }]) {
      const other = await withApp(system);
      expect(other.invoke('login-item')).toEqual({ offered: false, on: false, approval: false });
      await expect((async () => other.invoke('set-login-item', true))()).rejects.toThrow('does not start with the system');
      expect(other.app.setLoginItemSettings).not.toHaveBeenCalled();
    }
  });

  it('starts with the system in the menu bar where it is a package on macOS, as the application itself', async () => {
    const shell = await withApp({ packaged: true, platform: 'darwin' });
    expect(shell.invoke('login-item')).toEqual({ offered: true, on: false, approval: false });
    expect(shell.invoke('set-login-item', true)).toEqual({ offered: true, on: true, approval: false });
    // The item is the application, opened with no arguments: no program, and nothing to tell it by.
    expect(shell.app.setLoginItemSettings).toHaveBeenLastCalledWith({ openAtLogin: true });
    expect(shell.app.getLoginItemSettings).toHaveBeenLastCalledWith({});
    expect(shell.invoke('set-login-item', false)).toEqual({ offered: true, on: false, approval: false });
  });

  it('says on macOS that the item is on and waits for the user to allow it', async () => {
    const shell = await withApp({ packaged: true, platform: 'darwin', loginStatus: 'requires-approval' });
    expect(shell.invoke('set-login-item', true)).toEqual({ offered: true, on: true, approval: true });
    expect(shell.invoke('login-item')).toEqual({ offered: true, on: true, approval: true });
    // Turned off, it waits for nothing.
    expect(shell.invoke('set-login-item', false)).toEqual({ offered: true, on: false, approval: false });
  });

  it('waits in the menu bar where macOS opened it at login, and shows its window where it was opened otherwise', async () => {
    const shell = await withApp({ packaged: true, platform: 'darwin', openedAtLogin: true });
    expect(shell.window.options.show).toBe(false);
    expect(shell.trays).toHaveLength(1);
    expect(shell.window.webContents.setAudioMuted).toHaveBeenLastCalledWith(true);
    // Opened by the user; or from the checkout, which is no login item, whatever the system says.
    for (const system of [{ packaged: true, platform: 'darwin' as const }, { platform: 'darwin' as const, openedAtLogin: true }]) {
      const shown = await withApp(system);
      expect(shown.window.options.show).toBe(true);
      expect(shown.trays).toEqual([]);
    }
  });

  it('says whether the assistant may change its files, stopping it first and starting it again', async () => {
    const shell = await withApp();
    await expect(shell.invoke('feishu-writable', true)).resolves.toEqual({ writable: true });
    const asked = shell.setups.at(-1)!;
    expect(asked.args).toEqual(['-m', 'clavilux', 'feishu', '--from-stdin']);
    expect(JSON.parse(asked.input!)).toEqual({ writable: true });
    expect(shell.bots).toEqual([]);
    // One that runs is stopped first, and started again after.
    await shell.invoke('feishu-start');
    const [running] = shell.bots;
    const changing = shell.invoke('feishu-writable', false);
    await settled();
    expect(running.stdin.end).toHaveBeenCalledOnce();
    running.exitCode = 0;
    running.emit('close', 0, null);
    await expect(changing).resolves.toEqual({ writable: true });
    expect(JSON.parse(shell.setups.at(-1)!.input!)).toEqual({ writable: false });
    expect(shell.bots).toHaveLength(2);
    await expect((async () => shell.invoke('feishu-writable', 'yes'))()).rejects.toThrow('true or false');
  });

  it('starts the assistant again even where what was asked did not go through', async () => {
    const shell = await withApp();
    shell.setup.answer = (args) => (args.includes('--from-stdin') ? { out: '', code: 1 } : { out: `${JSON.stringify(app)}\n`, code: 0 });
    await shell.invoke('feishu-start');
    const [running] = shell.bots;
    const changing = shell.invoke('feishu-writable', true);
    await settled();
    running.exitCode = 0;
    running.emit('close', 0, null);
    await expect(changing).rejects.toThrow();
    expect(shell.bots).toHaveLength(2);
  });

  it('opens the folder of the assistant that the program names, and no other', async () => {
    const shell = await withApp();
    await shell.invoke('feishu-folder');
    expect(shell.system.openPath).toHaveBeenCalledWith(app.folder);
    expect(shell.setups.at(-1)!.args).toEqual(['-m', 'clavilux', 'feishu', '--status', '--json']);
    shell.system.openPath.mockResolvedValueOnce('No application opens it.');
    await expect((async () => shell.invoke('feishu-folder'))()).rejects.toThrow('No application opens it.');
    for (const folder of [undefined, 'relative/folder']) {
      const odd = await withApp({}, { ...app, folder });
      await expect((async () => odd.invoke('feishu-folder'))()).rejects.toThrow('named no folder');
      expect(odd.system.openPath).not.toHaveBeenCalled();
    }
    const replay = await shellHarness();
    await expect((async () => replay.invoke('feishu-folder'))()).rejects.toThrow('No service program');
  });

  it('answers these calls to the main window alone', async () => {
    const shell = await withApp({ packaged: true });
    for (const [name, given] of [['set-language', 'en'], ['login-item'], ['set-login-item', true], ['feishu-writable', true], ['feishu-folder']] as [string, unknown?][]) {
      await expect((async () => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated, given))()).rejects.toThrow('IPC sender');
    }
    expect(shell.app.setLoginItemSettings).not.toHaveBeenCalled();
    expect(shell.setups).toEqual([]);
  });
});


describe('the pet', () => {
  const userData = path.resolve('/clavilux-test/userData');
  const stateFile = path.join(userData, 'pet-state.json');
  const builtIn = path.resolve(path.dirname(mainPath), '../dist/pets');
  const petPage = path.resolve(path.dirname(mainPath), '../dist/pet.html');
  const found = (key: string, origin = 'builtin') => ({
    key, id: key.split('/')[1], name: `The ${key}`, description: 'A pet.', origin, sheet: `/sheets/${key}.png`, animations: null,
  });
  const told = (state: string, label = '', pid = 4242) => JSON.stringify({ version: 1, state, label, at: 1, pid });

  it('shows where it showed at the last start, where it stood then, over the other windows', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true, petAt: { x: 5, y: 6 } }));
    const pet = shell.petWindow();
    expect(pet.options).toMatchObject({
      width: 220, height: 240, x: 5, y: 6, transparent: true, frame: false, alwaysOnTop: true, skipTaskbar: true, show: false,
      webPreferences: { preload: path.join(path.dirname(mainPath), 'pet-preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: true },
    });
    expect(pet.loadFile).toHaveBeenCalledWith(petPage);
    pet.emit('ready-to-show');
    expect(pet.showInactive).toHaveBeenCalledTimes(1);
    // It is never focused by showing, and it opens no other page.
    expect(pet.show).not.toHaveBeenCalled();
    expect(pet.webContents.setWindowOpenHandler).toHaveBeenCalled();
    expect((await shellHarness()).petWindow()).toBeUndefined();
  });

  it('stands on macOS on every desktop, over the main window in full screen too, and is not listed in the menu Window', async () => {
    const mac = await shellHarness(JSON.stringify({ petOn: true }), {}, { platform: 'darwin' });
    const pet = mac.petWindow();
    // And the Dock stays, which Electron would hide for it.
    expect(pet.setVisibleOnAllWorkspaces.mock.calls).toEqual([[true, { visibleOnFullScreen: true, skipTransformProcessType: true }]]);
    expect(pet.excludedFromShownWindowsMenu).toBe(true);
    expect(mac.window.setVisibleOnAllWorkspaces).not.toHaveBeenCalled();
    expect(mac.window.excludedFromShownWindowsMenu).toBe(false);
    // Windows keeps it over the windows of its desktop, as it did.
    const windows = (await shellHarness(JSON.stringify({ petOn: true }))).petWindow();
    expect(windows.setVisibleOnAllWorkspaces).not.toHaveBeenCalled();
    expect(windows.excludedFromShownWindowsMenu).toBe(false);
  });

  it('keeps what was chosen of it as far as it can be, and nothing else', async () => {
    const kept = await shellHarness(JSON.stringify({ petOn: true, pet: 'user/mine', petAt: { x: -40, y: 7 } }));
    kept.invoke('set-theme', 'moonwhite');
    expect(kept.preferences()).toMatchObject({ petOn: true, pet: 'user/mine', petAt: { x: -40, y: 7 } });
    const refused = await shellHarness(JSON.stringify({ petOn: 'yes', pet: 'builtin/../../secret', petAt: { x: 1.5, y: 2 } }));
    refused.invoke('set-theme', 'moonwhite');
    expect(refused.preferences()).toMatchObject({ petOn: false, pet: 'builtin/moon', petAt: null });
    for (const pet of ['elsewhere/moon', 'user/', 'builtin/a\\b', 7]) {
      const shell = await shellHarness(JSON.stringify({ pet }));
      shell.invoke('set-theme', 'moonwhite');
      expect(shell.preferences().pet, String(pet)).toBe('builtin/moon');
    }
  });

  it('tells the main window the pets that can be chosen, from the application and the user, and which one is', async () => {
    const shell = await shellHarness(JSON.stringify({ pet: 'user/mochi' }));
    shell.petsFound.push(found('builtin/moon'), found('user/mochi', 'user'));
    expect(await shell.invoke('pets')).toEqual({
      rejected: [], on: false, chosen: 'user/mochi',
      pets: [
        { key: 'builtin/moon', name: 'The builtin/moon', description: 'A pet.', origin: 'builtin' },
        { key: 'user/mochi', name: 'The user/mochi', description: 'A pet.', origin: 'user' },
      ],
      folder: path.join(userData, 'pets'), stateFile,
    });
    expect(shell.pets.listPets).toHaveBeenLastCalledWith([{ folder: builtIn, origin: 'builtin' }, { folder: path.join(userData, 'pets'), origin: 'user' }], []);
    // The one that was chosen is gone: the first one stands in for it, and none where there is none.
    shell.petsFound.splice(1);
    expect((await shell.invoke('pets')).chosen).toBe('builtin/moon');
    shell.petsFound.splice(0);
    expect((await shell.invoke('pets')).chosen).toBeNull();
  });

  it('shows and hides as it is asked, one at a time, and keeps that for the next start', async () => {
    const shell = await shellHarness();
    shell.petsFound.push(found('builtin/moon'), found('builtin/cat'));
    await shell.invoke('set-pet', { on: true });
    await shell.invoke('set-pet', { on: true });
    expect(shell.windows.filter(each => String(each.options?.webPreferences?.preload).endsWith('pet-preload.cjs'))).toHaveLength(1);
    expect(shell.preferences().petOn).toBe(true);
    const pet = shell.petWindow();
    await shell.invoke('set-pet', { chosen: 'builtin/cat' });
    expect(shell.preferences().pet).toBe('builtin/cat');
    expect(shell.sent.at(-1)).toEqual(['clavilux-pet:sheet', { sheet: 'data:image/png;base64,builtin/cat', animations: null, name: 'The builtin/cat' }]);
    // A pet that is not there is not chosen.
    await shell.invoke('set-pet', { chosen: 'builtin/dog' });
    expect(shell.preferences().pet).toBe('builtin/cat');
    await shell.invoke('set-pet', { on: false });
    expect(pet.destroy).toHaveBeenCalledTimes(1);
    expect(shell.preferences().petOn).toBe(false);
    await shell.invoke('set-pet', {});
    expect(pet.destroy).toHaveBeenCalledTimes(1);
  });

  it('has the service process write what its task does to the file that the pet reads', async () => {
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python });
    const work = path.resolve('/work');
    await shell.select(work);
    await shell.invoke('start', { cwd: work });
    expect(shell.children[0]).toBeDefined();
    const started = shell.spawn.mock.calls.find(([, args]) => (args as string[]).includes('serve'))!;
    expect(started[2].env.CLAVILUX_PET_STATE).toBe(stateFile);
  });

  it('looks at the task while it shows, and tells its window what changed, in the words of the page', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true, language: 'zh-CN' }));
    const shown = () => shell.sent.filter(([channel]) => channel === 'clavilux-pet:shown').map(([, value]) => value);
    // Nothing was told yet: the task rests, as the pet does already.
    expect(shown()).toEqual([]);
    shell.files.set(stateFile, told('thinking'));
    shell.again(1000);
    shell.again(1000);
    expect(shown()).toEqual([{ state: 'thinking', label: '', bubble: '' }]);
    shell.files.set(stateFile, told('waiting', 'powershell'));
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'waiting', label: 'powershell', bubble: '等你点头：powershell。' });
    shell.files.set(stateFile, told('waiting'));
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'waiting', label: '', bubble: '等你点头。' });
    shell.files.set(stateFile, told('failed', 'AUTH'));
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'failed', label: 'AUTH', bubble: '遇到点难题。' });
    // Done is said where the window is not looked at.
    shell.files.set(stateFile, told('done'));
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'done', label: '', bubble: '' });
    shell.window.focused = false;
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'done', label: '', bubble: '做完了。' });
    // A file that is half written changes nothing, and one of a process that is gone is at rest.
    const before = shown().length;
    shell.files.set(stateFile, '{"version": 1, "sta');
    shell.again(1000);
    expect(shown()).toHaveLength(before);
    shell.files.set(stateFile, told('review', 'read', 99));
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'idle', label: '', bubble: '' });
    shell.running.add(99);
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'review', label: 'read', bubble: '' });
    // Another tool, and the same bubble: the pet is told.
    shell.files.set(stateFile, told('review', 'grep', 99));
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'review', label: 'grep', bubble: '' });
    // A process of somebody else is there, as the system says of it.
    shell.files.set(stateFile, told('thinking', '', 1));
    shell.again(1000);
    expect(shown().at(-1)).toEqual({ state: 'thinking', label: '', bubble: '' });
    // Its window is given what was told last when it is ready.
    expect(await shell.asPetWindow('ready')).toMatchObject({ shown: { state: 'thinking', label: '', bubble: '' } });
  });

  it('says what the task does in English and in Japanese too', async () => {
    for (const [language, bubble] of [['en', 'Waiting for your approval of running a command.'], ['ja', 'コマンドの実行の承認を待っています。']] as const) {
      const shell = await shellHarness(JSON.stringify({ petOn: true, language }));
      shell.files.set(stateFile, told('waiting', 'shell'));
      shell.again(1000);
      expect(shell.sent.at(-1), language).toEqual(['clavilux-pet:shown', { state: 'waiting', label: 'shell', bubble }]);
    }
    const words = { en: ['Waiting for your approval.', 'Something went wrong.', 'Done.'], ja: ['承認を待っています。', 'うまくいきませんでした。', '終わりました。'] };
    for (const [language, [waiting, failed, done]] of Object.entries(words)) {
      const shell = await shellHarness(JSON.stringify({ petOn: true, language }));
      shell.window.focused = false;
      for (const [state, bubble] of [['waiting', waiting], ['failed', failed], ['done', done]]) {
        shell.files.set(stateFile, told(state));
        shell.again(1000);
        expect(shell.sent.at(-1), `${language} ${state}`).toEqual(['clavilux-pet:shown', { state, label: '', bubble }]);
      }
    }
  });

  it('looks at the task at once when it shows', async () => {
    const shell = await shellHarness();
    shell.files.set(stateFile, told('thinking'));
    await shell.invoke('set-pet', { on: true });
    expect(shell.sent.at(-1)).toEqual(['clavilux-pet:shown', { state: 'thinking', label: '', bubble: '' }]);
  });

  it('stops looking at the task when it is hidden, and begins again when it shows', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true }));
    expect([...shell.repeated.values()].map(one => one.ms)).toEqual([1000]);
    await shell.invoke('set-pet', { on: false });
    expect(shell.repeated.size).toBe(0);
    await shell.invoke('set-pet', { on: true });
    expect(shell.repeated.size).toBe(1);
    shell.petWindow().emit('closed');
    expect(shell.repeated.size).toBe(0);
  });

  it('gives its window the picture of the pet that is chosen, and nothing where it cannot', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true }));
    expect(await shell.asPetWindow('ready')).toEqual({ pet: null, shown: { state: 'idle', label: '', bubble: '' } });
    shell.petsFound.push(found('builtin/moon'));
    expect((await shell.asPetWindow('ready')).pet).toEqual({ sheet: 'data:image/png;base64,builtin/moon', animations: null, name: 'The builtin/moon' });
    shell.pets.sheetOf.mockImplementationOnce(() => { throw new Error('the sheet is too large'); });
    expect((await shell.asPetWindow('ready')).pet).toBeNull();
  });

  it('answers its own window only, and the main window only what is the main window', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true }));
    for (const name of ['ready', 'click', 'drag', 'menu']) {
      expect(() => shell.handlers.get(`clavilux-pet:${name}`)!(shell.event), name).toThrow('IPC sender is not the window of the pet.');
    }
    const pet = shell.petWindow();
    const asPet = { sender: pet.webContents, senderFrame: pet.webContents.mainFrame };
    for (const name of ['pets', 'set-pet', 'open-pets-folder']) {
      await expect(Promise.resolve().then(() => shell.handlers.get(`clavilux:${name}`)!(asPet)), name).rejects.toThrow('IPC sender is not the application window.');
    }
    // A frame of the window that went to another page is not the pet.
    pet.webContents.mainFrame.url = 'file:///elsewhere/pet.html';
    expect(() => shell.handlers.get('clavilux-pet:ready')!(asPet)).toThrow('IPC sender is not the window of the pet.');
    pet.webContents.mainFrame.url = pathToFileURL(petPage).href;
    expect(shell.handlers.get('clavilux-pet:ready')!(asPet)).toMatchObject({ pet: null });
    // Once it is gone, nothing answers as its window.
    await shell.invoke('set-pet', { on: false });
    expect(() => shell.handlers.get('clavilux-pet:ready')!(asPet)).toThrow('IPC sender is not the window of the pet.');
  });

  it('shows the main window at a click', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true }));
    shell.window.minimized = true;
    await shell.asPetWindow('click');
    expect(shell.window.restore).toHaveBeenCalled();
    expect(shell.window.show).toHaveBeenCalled();
    expect(shell.window.focus).toHaveBeenCalled();
  });

  it('is moved with the pointer, and keeps where it was put', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true }));
    const pet = shell.petWindow();
    pet.position = [300, 400];
    // A drag that has not begun moves nothing.
    await shell.asPetWindow('drag', 'move');
    expect(pet.setPosition).not.toHaveBeenCalled();
    Object.assign(shell.pointer, { x: 1000, y: 500 });
    await shell.asPetWindow('drag', 'start');
    Object.assign(shell.pointer, { x: 1010, y: 480 });
    await shell.asPetWindow('drag', 'move');
    expect(pet.setPosition).toHaveBeenLastCalledWith(310, 380);
    expect(shell.preferences()?.petAt ?? null).toBeNull();
    await shell.asPetWindow('drag', 'sideways');
    expect(pet.setPosition).toHaveBeenCalledTimes(1);
    Object.assign(shell.pointer, { x: 900, y: 520 });
    await shell.asPetWindow('drag', 'end');
    expect(pet.setPosition).toHaveBeenLastCalledWith(200, 420);
    expect(shell.preferences().petAt).toEqual({ x: 200, y: 420 });
    // The drag is over.
    await shell.asPetWindow('drag', 'move');
    expect(pet.setPosition).toHaveBeenCalledTimes(2);
  });

  it('opens a menu that shows Clavilux or hides the pet, in the language of the page', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true, language: 'zh-CN' }));
    const pet = shell.petWindow();
    await shell.asPetWindow('menu');
    const built = shell.menu.buildFromTemplate.mock.results.at(-1)!.value;
    expect(built.template.map((item: { label: string }) => item.label)).toEqual(['打开 Clavilux', '收起桌宠']);
    expect(built.popup).toHaveBeenCalledWith({ window: pet });
    built.template[0].click();
    expect(shell.window.show).toHaveBeenCalled();
    built.template[1].click();
    expect(pet.destroy).toHaveBeenCalledTimes(1);
    expect(shell.preferences().petOn).toBe(false);
    expect(shell.sent.at(-1)).toEqual(['clavilux:pet', { on: false }]);
    for (const [language, words] of [['en', ['Open Clavilux', 'Hide the pet']], ['ja', ['Clavilux を開く', 'ペットをしまう']]] as const) {
      const other = await shellHarness(JSON.stringify({ petOn: true, language }));
      await other.asPetWindow('menu');
      expect(other.menu.buildFromTemplate.mock.results.at(-1)!.value.template.map((item: { label: string }) => item.label)).toEqual(words);
    }
  });

  it('goes with the main window', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true }));
    const pet = shell.petWindow();
    shell.window.emit('closed');
    expect(pet.destroy).toHaveBeenCalledTimes(1);
    expect(shell.repeated.size).toBe(0);
  });

  it('keeps the window that it opened last, where one that was put away says late that it closed', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true }));
    const first = shell.petWindow();
    await shell.invoke('set-pet', { on: false });
    await shell.invoke('set-pet', { on: true });
    first.emit('closed');
    expect(await shell.asPetWindow('ready')).toMatchObject({ shown: { state: 'idle' } });
    expect(shell.repeated.size).toBe(1);
  });

  it('forgets its window where the window closed by itself, and makes another when it is asked', async () => {
    const shell = await shellHarness(JSON.stringify({ petOn: true }));
    const pet = shell.petWindow();
    pet.emit('closed');
    await shell.invoke('set-pet', { on: true });
    expect(shell.windows.filter(each => String(each.options?.webPreferences?.preload).endsWith('pet-preload.cjs'))).toHaveLength(2);
    const again = shell.petWindow();
    // An old window that closes late takes nothing of the new one.
    pet.emit('closed');
    again.isDestroyed = () => true;
    shell.window.emit('closed');
    expect(again.destroy).not.toHaveBeenCalled();
    expect(pet.destroy).not.toHaveBeenCalled();
  });

  it('opens the folder for pets of the user, made where it is not there', async () => {
    const shell = await shellHarness();
    await shell.invoke('open-pets-folder');
    expect(shell.mkdirSync).toHaveBeenCalledWith(path.join(userData, 'pets'), { recursive: true });
    expect(shell.system.openPath).toHaveBeenCalledWith(path.join(userData, 'pets'));
    shell.system.openPath.mockResolvedValueOnce('No application opens folders.');
    await expect(shell.invoke('open-pets-folder')).rejects.toThrow('No application opens folders.');
  });
});

describe('the engine of the studio', () => {
  /** The project of the studio in a folder, and the engine that development finds in the repository. */
  const studioOf = (cwd: string) => path.join(cwd, '.clavilux', 'studio');
  const builtEngine = (name = 'clavilux-engine.exe') => path.resolve(path.dirname(mainPath), '../../engine/target/release', name);
  /** What the page was told of the engine, in order. */
  const told = (shell: { sent: [string, unknown][] }) => shell.sent.filter(([channel]) => channel === 'clavilux:engine-event').map(([, value]) => value as any);
  // Turns of the loop, not of the clock: a timer of Windows waits some 15 ms.
  const settledAll = async () => { for (let at = 0; at < 20; at += 1) await new Promise(resolve => setImmediate(resolve)); };
  type Shell = Awaited<ReturnType<typeof shellHarness>>;
  /** Choose a folder in the dialog and open it in the studio. */
  async function openIn(shell: Shell, folder = '/film') {
    const cwd = await shell.select(folder);
    const answer = await shell.invoke('engine-open', { cwd });
    await settledAll();
    return { cwd, answer, studio: studioOf(cwd) };
  }
  /** The connections that reached an engine: the main one, then the one of the view, of each engine in turn. */
  const connections = (shell: Shell) => shell.engines.sockets.filter(socket => socket.server !== null);

  it('renders only to the file chosen in Save As, and never takes a path or overwrite permission from the page', async () => {
    const shell = await shellHarness();
    const options = { timeline: 't1', codec: 'hevc', quality: 'high', subtitle_tracks: ['S2', 'S1', 'S2'], range: { from: 10, to: 50 }, language: 'zh-CN' };
    expect(await shell.invoke('engine-render', options)).toMatchObject({ ok: false });
    expect(shell.dialog.showSaveDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    shell.engines.servers.get(main.address)!.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const chosen = path.resolve('/exports/chosen.mp4');
    // Nothing is there yet: there is nothing to replace.
    shell.absent.add(chosen);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    expect(await shell.invoke('engine-render', { ...options, path: '/unselected/precious.mp4', replace: true }))
      .toEqual({ ok: true, result: { job: 'render-1' } });
    expect(main.written.at(-1)).toMatchObject({ method: 'render.start', params: {
      timeline: 't1', path: chosen, codec: 'hevc', quality: 'high', subtitle_tracks: ['S2', 'S1'], range: { from: 10, to: 50 }, replace: false,
    } });
    // The SRT of each subtitle track named once, and no `subtitles` of earlier drafts, which the engine refuses.
    expect(Object.keys(main.written.at(-1)!.params).sort()).toEqual(['codec', 'path', 'quality', 'range', 'replace', 'subtitle_tracks', 'timeline']);
    expectRendererRequest('render.start', main.written.at(-1)!.params);
    expect(shell.dialog.showSaveDialog.mock.calls.at(-1)).toEqual([shell.window, expect.objectContaining({
      title: '导出时间线', filters: [{ name: 'MP4 / MOV', extensions: ['mp4', 'mov'] }],
    })]);
    const count = main.written.length;
    expect(await shell.invoke('engine-render', options)).toEqual({ ok: true, result: { cancelled: true } });
    expect(main.written.length).toBe(count);
    await expect(shell.invoke('engine-call', { method: 'render.start', params: { path: chosen } })).rejects.toThrow('no method');
    let choose!: (value: unknown) => void;
    shell.dialog.showSaveDialog.mockReturnValueOnce(new Promise(resolve => { choose = resolve; }));
    const pending = shell.invoke('engine-render', options);
    await openIn(shell, '/another-film');
    choose({ canceled: false, filePath: chosen });
    expect(await pending).toMatchObject({ ok: false, error: { message: 'The project of the studio was closed meanwhile.' } });
    expect(connections(shell)[2].methods()).not.toContain('render.start');
  });

  it('attaches and keeps both native monitors independently, including after a page reload', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    const [, view] = connections(shell);
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 10, y: 20, width: 640, height: 360 });
    await shell.invoke('engine-view-rect', { monitor: 'timeline', x: 650, y: 20, width: 640, height: 360 });
    await settledAll();
    expect(view.written.filter(request => request.method === 'view.attach').map(request => request.params.monitor))
      .toEqual(['source', 'timeline']);
    await shell.invoke('engine-view-show', { monitor: 'source', shown: false });
    expect(view.written.at(-1)).toMatchObject({ method: 'view.show', params: { monitor: 'source', shown: false } });
    await shell.invoke('engine-view-rect', { monitor: 'timeline', x: 670, y: 30, width: 640, height: 360 });
    expect(view.written.at(-1)).toMatchObject({ method: 'view.place', params: { monitor: 'timeline', x: 670 } });
    await shell.invoke('engine-view-show', { monitor: 'source', shown: true });
    loadedAgain(shell);
    expect(view.written.slice(-2).map(request => request.params)).toEqual([
      { monitor: 'source', shown: false }, { monitor: 'timeline', shown: false },
    ]);
    await shell.invoke('engine-open', { cwd });
    expect(told(shell).slice(-2).map(event => [event.kind, event.monitor])).toEqual([['attached', 'source'], ['attached', 'timeline']]);
    const count = view.written.length;
    for (const monitor of [undefined, null, 'program', '__proto__']) {
      expect(() => shell.invoke('engine-view-rect', { monitor, x: 0, y: 0, width: 1, height: 1 })).toThrow('monitor');
      await expect(shell.invoke('engine-call', { method: 'transport.seek', params: { monitor, frame: 1 } })).rejects.toThrow('monitor');
    }
    expect(view.written.length).toBe(count);
  });

  it('validates export settings before the dialog and keeps a refusal from the engine intact', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const options = { timeline: 't1', codec: 'prores', quality: 'medium', subtitle_tracks: [] };
    for (const patch of [{ timeline: '' }, { codec: 'gif' }, { quality: 'lossless' }, { subtitle_tracks: true }, { subtitle_tracks: 'S1' },
      { subtitle_tracks: ['S1', 2] }, { subtitle_tracks: [''] }, { subtitle_tracks: Array.from({ length: 65 }, (_, at) => `S${at}`) },
      { range: null }, { range: { from: -1, to: 10 } }, { range: { from: 1, to: 1 } }, { range: { from: 0.5, to: 10 } },
      // The picture is left out or null, and the sound alone has no codec or quality of picture.
      { video: false }, { video: {} }, { video: 'none' }, { video: null }, { video: null, codec: undefined }, { video: null, quality: undefined },
      // The sound: an object of the fields that render.start takes, each of its kind and within its bounds.
      { audio: null }, { audio: 'aac' }, { audio: [] }, { audio: { path: 'C:/secret.wav' } }, { audio: { bus: '' } }, { audio: { bus: 7 } },
      { audio: { bus: 'b'.repeat(257) } }, { audio: { rate: 7349 } }, { audio: { rate: 192001 } }, { audio: { rate: 44100.5 } }, { audio: { rate: '48000' } },
      { audio: { codec: 'vorbis' } }, { audio: { bitrate: 64000 } }, { audio: { bitrate: '192000' } }, { audio: { normalize: null } },
      { audio: { normalize: 'ebu-r128' } }, { audio: { normalize: { standard: 'ebu-r128' } } }, { audio: { normalize: { standard: '', mode: 'normalize' } } },
      { audio: { normalize: { standard: 'ebu-r128', mode: 'loud' } } }, { audio: { normalize: { standard: 'ebu-r128', mode: 'normalize', target: 1 } } },
      { audio: { normalize: { standard: 'ebu-r128', mode: 'normalize', target: -61 } } }, { audio: { normalize: { standard: 'ebu-r128', mode: 'normalize', target: NaN } } },
      { audio: { normalize: { standard: 'ebu-r128', mode: 'normalize', gain: 3 } } },
      // Its buses: 1 to 16 ids, each once, and not beside its bus; a track for each channel is true or false.
      { audio: { buses: [] } }, { audio: { buses: 'B1' } }, { audio: { buses: ['B1', 'B1'] } }, { audio: { buses: ['B1', 7] } }, { audio: { buses: [''] } },
      { audio: { bus: 'B1', buses: ['B2'] } }, { audio: { buses: Array.from({ length: 17 }, (_, at) => `B${at}`) } }, { audio: { split_channels: 'yes' } },
      // The sound alone is one track; and a picture with a sound that no file holds both of.
      { video: null, codec: undefined, quality: undefined, audio: { split_channels: true } },
      { video: null, codec: undefined, quality: undefined, audio: { buses: ['B1', 'B2'] } },
      { audio: { codec: 'flac' } }, { audio: { codec: 'opus' } }, { codec: 'av1', audio: { codec: 'pcm_s24le' } }, { codec: 'dnxhr', audio: { codec: 'flac' } }]) {
      await expect(shell.invoke('engine-render', { ...options, ...patch })).rejects.toThrow();
    }
    expect(shell.dialog.showSaveDialog).not.toHaveBeenCalled();
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: 'relative.mov' });
    await expect(shell.invoke('engine-render', options)).rejects.toThrow('whole output path');
    const [main] = connections(shell);
    expect(main.methods()).not.toContain('render.start');
    const chosen = path.resolve('/exports/existing.mov');
    const error = { code: -32001, message: 'An output already exists.', data: { reason: 'exists', path: chosen } };
    shell.engines.servers.get(main.address)!.answers.set('render.start', () => ({ error }));
    // The file is there, and Save As asked to replace it: but a partial file beside it was not asked
    // of. The export is refused naming that file, not the film just confirmed, and the engine is not asked.
    shell.listed.set(path.resolve('/exports'), ['existing.mov', 'Existing.mov.part']);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    const part = path.join(path.resolve('/exports'), 'Existing.mov.part');
    expect(await shell.invoke('engine-render', options)).toEqual({ ok: false, error: { code: -32001, message: `${part} is there already.`, data: { reason: 'part_exists', path: part } } });
    expect(shell.dialog.showSaveDialog.mock.calls.at(-1)![1].filters).toEqual([{ name: 'MOV', extensions: ['mov'] }]);
    expect(main.methods()).not.toContain('render.start');
    // The engine's own refusal is handed on as it is.
    shell.listed.set(path.resolve('/exports'), ['existing.mov']);
    shell.absent.add(chosen);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    expect(await shell.invoke('engine-render', options)).toEqual({ ok: false, error });
    expect(main.written.at(-1)!.params).toEqual({ timeline: 't1', codec: 'prores', quality: 'medium', subtitle_tracks: [], path: chosen, replace: false });
  });

  it('hands the engine the sound of an export and the sound alone as the page asks for them, into a file that holds them', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    const [main] = connections(shell);
    shell.engines.servers.get(main.address)!.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const exports = path.resolve('/exports');
    // What render.start is asked, and what Save As offered, of an export chosen as `leaf`, a file that is not there yet (or is).
    const render = async (asked: Record<string, unknown>, leaf: string, there = false) => {
      const chosen = path.join(exports, leaf);
      if (there) shell.absent.delete(chosen); else shell.absent.add(chosen);
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
      expect(await shell.invoke('engine-render', asked)).toEqual({ ok: true, result: { job: 'render-1' } });
      const { defaultPath, filters } = shell.dialog.showSaveDialog.mock.calls.at(-1)![1];
      return { params: main.written.at(-1)!.params, named: path.relative(cwd, defaultPath), filters };
    };
    const film = { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], name: 'Cut' };
    // A film without `audio` is asked for as it always was: no `audio` and no `video`.
    expect((await render(film, 'cut.mp4')).params).toEqual({ timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], path: path.join(exports, 'cut.mp4'), replace: false });
    // The sound of a film: every field handed on, and what is undefined left out.
    const normalize = { standard: 'ebu-r128', mode: 'optimize', target: -23 };
    const full = await render({ ...film, audio: { bus: 'B2', rate: 44100, codec: 'aac', bitrate: 256000, normalize } }, 'cut.mp4');
    expect(full.params).toEqual({ timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], path: path.join(exports, 'cut.mp4'), replace: false,
      audio: { bus: 'B2', rate: 44100, codec: 'aac', bitrate: 256000, normalize } });
    expect([full.named, full.filters]).toEqual(['Cut.mp4', [{ name: 'MP4 / MOV', extensions: ['mp4', 'mov'] }]]);
    const some = await render({ ...film, audio: { bus: undefined, rate: 48000, normalize: { standard: 'spotify', mode: 'normalize', target: undefined } } }, 'cut.mp4');
    expect(some.params.audio).toEqual({ rate: 48000, normalize: { standard: 'spotify', mode: 'normalize' } });
    expect(Object.keys(some.params.audio)).toEqual(['rate', 'normalize']);
    expect(Object.keys(some.params.audio.normalize)).toEqual(['standard', 'mode']);
    expect((await render({ ...film, audio: {} }, 'cut.mp4')).params.audio).toEqual({});
    // PCM is not held by MP4: the film is a .mov.
    const pcm = await render({ ...film, audio: { codec: 'pcm_f32le' } }, 'cut.mov');
    expect([pcm.named, pcm.filters]).toEqual(['Cut.mov', [{ name: 'MOV', extensions: ['mov'] }]]);
    // AV1 is held by MP4 alone; a codec that the engine has not is refused before Save As opens.
    const av1 = await render({ ...film, codec: 'av1' }, 'cut.mp4');
    expect(av1.params).toMatchObject({ codec: 'av1', quality: 'high' });
    expect([av1.named, av1.filters]).toEqual(['Cut.mp4', [{ name: 'MP4', extensions: ['mp4'] }]]);
    await expect(shell.invoke('engine-render', { ...film, codec: 'vp9' })).rejects.toThrow('Name a timeline, codec and quality for export.');
    // DNxHR is held by QuickTime and by MXF, whose sound is PCM of 24 bits alone.
    const dnxhr = await render({ ...film, codec: 'dnxhr' }, 'cut.mxf');
    expect(dnxhr.params).toMatchObject({ codec: 'dnxhr', path: path.join(exports, 'cut.mxf') });
    expect([dnxhr.named, dnxhr.filters]).toEqual(['Cut.mov', [{ name: 'MOV / MXF', extensions: ['mov', 'mxf'] }]]);
    expect((await render({ ...film, codec: 'dnxhr', audio: { codec: 'pcm_s24le' } }, 'cut.mxf')).filters).toEqual([{ name: 'MOV / MXF', extensions: ['mov', 'mxf'] }]);
    expect((await render({ ...film, codec: 'dnxhr', audio: { codec: 'aac' } }, 'cut.mov')).filters).toEqual([{ name: 'MOV', extensions: ['mov'] }]);
    // The sound alone: `video: null`, no codec or quality of picture, into a .wav or an .m4a as its codec says.
    const alone = { timeline: 't1', video: null, subtitle_tracks: [], name: 'Cut', range: { from: 5, to: 30 } };
    const wav = await render(alone, 'cut.wav');
    expect(wav.params).toEqual({ timeline: 't1', video: null, subtitle_tracks: [], range: { from: 5, to: 30 }, path: path.join(exports, 'cut.wav'), replace: false });
    expect('video' in wav.params && !('codec' in wav.params) && !('quality' in wav.params)).toBe(true);
    expect([wav.named, wav.filters]).toEqual(['Cut.wav', [{ name: 'WAV / M4A / FLAC / MP3 / OPUS', extensions: ['wav', 'm4a', 'flac', 'mp3', 'opus'] }]]);
    const m4a = await render({ ...alone, audio: { codec: 'aac', bitrate: 320000 } }, 'cut.m4a');
    expect(m4a.params).toMatchObject({ video: null, audio: { codec: 'aac', bitrate: 320000 } });
    expect([m4a.named, m4a.filters]).toEqual(['Cut.m4a', [{ name: 'M4A', extensions: ['m4a'] }]]);
    const s24 = await render({ ...alone, audio: { codec: 'pcm_s24le', normalize: { standard: 'apple-podcasts', mode: 'normalize' } } }, 'cut.wav');
    expect(s24.params.audio).toEqual({ codec: 'pcm_s24le', normalize: { standard: 'apple-podcasts', mode: 'normalize' } });
    expect([s24.named, s24.filters]).toEqual(['Cut.wav', [{ name: 'WAV', extensions: ['wav'] }]]);
    // FLAC, MP3 and Opus: each alone in its own file, and beside a picture in the films that hold it.
    for (const codec of ['flac', 'mp3', 'opus']) {
      const one = await render({ ...alone, audio: { codec } }, `cut.${codec}`);
      expect(one.params.audio).toEqual({ codec });
      expect([one.named, one.filters]).toEqual([`Cut.${codec}`, [{ name: codec.toUpperCase(), extensions: [codec] }]]);
    }
    const flac = await render({ ...film, audio: { codec: 'flac' } }, 'cut.mp4');
    expect([flac.named, flac.filters]).toEqual(['Cut.mp4', [{ name: 'MP4', extensions: ['mp4'] }]]);
    const mp3 = await render({ ...film, audio: { codec: 'mp3', bitrate: 320000 } }, 'cut.mp4');
    expect(mp3.params.audio).toEqual({ codec: 'mp3', bitrate: 320000 });
    expect(mp3.filters).toEqual([{ name: 'MP4 / MOV', extensions: ['mp4', 'mov'] }]);
    expect((await render({ ...film, audio: { codec: 'opus' } }, 'cut.mp4')).filters).toEqual([{ name: 'MP4', extensions: ['mp4'] }]);
    // Several buses, each a track of the film, and a track for each channel: handed on as they are asked, the list its own.
    const buses = ['B1', 'B2'];
    const tracks = await render({ ...film, audio: { buses, split_channels: true, codec: 'pcm_s24le' } }, 'cut.mov');
    expect(tracks.params.audio).toEqual({ buses: ['B1', 'B2'], split_channels: true, codec: 'pcm_s24le' });
    expect(tracks.params.audio.buses).not.toBe(buses);
    expect((await render({ ...alone, audio: { buses: ['B1'], split_channels: false } }, 'cut.wav')).params.audio).toEqual({ buses: ['B1'], split_channels: false });
    // A file of the sound alone that is there is replaced as Save As confirmed it, and a partial one beside it is in the way.
    shell.listed.set(exports, ['cut.wav']);
    expect((await render(alone, 'cut.wav', true)).params.replace).toBe(true);
    shell.listed.set(exports, ['cut.wav', 'cut.wav.part']);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: path.join(exports, 'cut.wav') });
    expect(await shell.invoke('engine-render', alone)).toMatchObject({ ok: false, error: { data: { reason: 'part_exists', path: path.join(exports, 'cut.wav.part') } } });
  });

  it('offers first the extension that the page prefers, where a file of it holds the export, and hands the engine nothing of it', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    const [main] = connections(shell);
    shell.engines.servers.get(main.address)!.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const exports = path.resolve('/exports');
    // What Save As offered and what render.start is asked, of an export chosen as `leaf`, a file that is not there yet.
    const offered = async (asked: Record<string, unknown>, leaf: string) => {
      const chosen = path.join(exports, leaf);
      shell.absent.add(chosen);
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
      expect(await shell.invoke('engine-render', asked)).toEqual({ ok: true, result: { job: 'render-1' } });
      const { defaultPath, filters } = shell.dialog.showSaveDialog.mock.calls.at(-1)![1];
      return { params: main.written.at(-1)!.params, named: path.relative(cwd, defaultPath), filters };
    };
    const film = { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], name: 'Cut' };
    // A preset of Quick Export that is a master of H.264 writes a QuickTime file: .mov is offered first, and names the file.
    const master = await offered({ ...film, extension: 'mov' }, 'cut.mov');
    expect([master.named, master.filters]).toEqual(['Cut.mov', [{ name: 'MOV / MP4', extensions: ['mov', 'mp4'] }]]);
    expect(master.params).toEqual({ timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], path: path.join(exports, 'cut.mov'), replace: false });
    // An extension that holds no such export, or that is none, changes nothing of what is offered.
    for (const extension of ['wav', 'MOV', 7, null]) {
      const plain = await offered({ ...film, extension }, 'cut.mp4');
      expect([plain.named, plain.filters]).toEqual(['Cut.mp4', [{ name: 'MP4 / MOV', extensions: ['mp4', 'mov'] }]]);
      expect(plain.params).not.toHaveProperty('extension');
    }
  });

  it('opens Save As in the project folder named after the timeline, and replaces only what Save As confirmed', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    const [main] = connections(shell);
    let jobs = 0;
    shell.engines.servers.get(main.address)!.answers.set('render.start', () => ({ result: { job: `render-${++jobs}` } }));
    const options = { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: ['S1'], name: 'Cut: "final"?' };
    const exports = path.resolve('/exports');
    const chosen = path.join(exports, 'film.mp4');
    // Whether the export replaces what is there; or the file beside it that it is refused for, the engine not asked.
    const render = async (listing: string[], patch = {}) => {
      shell.listed.set(exports, listing);
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
      const asked = main.written.length;
      const answer = await shell.invoke('engine-render', { ...options, ...patch });
      if (!answer.ok) {
        expect(main.written.slice(asked).map(each => each.method)).not.toContain('render.start');
        expect(answer.error.code).toBe(-32001);
        return `${answer.error.data.reason} ${path.basename(answer.error.data.path)}`;
      }
      if (answer.result?.cancelled) {
        expect(main.written.slice(asked).map(each => each.method)).not.toContain('render.start');
        const prompt = shell.dialog.showMessageBox.mock.calls.at(-1)![1];
        expect(prompt.defaultId).toBe(1);
        return `cancelled ${prompt.detail}`;
      }
      return main.written.at(-1)!.params.replace;
    };
    // The file chosen is there: Windows asked whether to replace it, and the user said so.
    expect(await render(['film.mp4', 'notes.txt', 'other.srt'])).toBe(true);
    expect(shell.dialog.showSaveDialog.mock.calls.at(-1)![1].defaultPath).toBe(path.join(cwd, 'Cut_ _final__.mp4'));
    // An SRT, the .mov of a ProRes fallback or a partial file beside it was not asked of.
    expect(await render(['film.mp4', 'FILM.srt'])).toBe('exists FILM.srt');
    expect(await render(['film.mp4', 'film.en.srt'])).toBe('exists film.en.srt');
    expect(await render(['film.mp4', 'film.mov'])).toBe('exists film.mov');
    expect(await render(['film.mp4', 'film.mp4.part'])).toBe('part_exists film.mp4.part');
    // Without subtitle tracks an SRT is not written, and ProRes has no fallback.
    expect(await render(['film.mp4', 'film.srt'], { subtitle_tracks: [] })).toBe(true);
    expect(await render(['film.mp4', 'film.mov'], { codec: 'prores' })).toBe(true);
    // Where the engine tells the timeline, the SRT files are named as it names them: one track is
    // `<stem>.srt`, more are `<stem>.<language, else name>.srt`; another SRT beside it is not in the way.
    const subtitle = (id: string, language: string, name = id) => ({ id, kind: 'subtitle', name, language, enabled: id === 'S1', locked: false, cues: [] });
    shell.engines.servers.get(main.address)!.answers.set('project.get', () => ({ result: { revision: 3, project: { timelines: [
      { id: 't1', tracks: [{ id: 'v1', kind: 'video' }, subtitle('S1', 'en'), subtitle('S2', 'fr'), subtitle('S3', '', 'Notes: draft'), subtitle('S4', 'EN')] },
    ] } } }));
    expect(await render(['film.mp4', 'film.fr.srt', 'film.srt'], { subtitle_tracks: ['S3', 'S1'] })).toBe(true);
    expect(await render(['film.mp4', 'film.en.srt'], { subtitle_tracks: ['S3', 'S1'] })).toBe('cancelled film.en.srt');
    expect(await render(['film.mp4', 'FILM.Notes_ draft.srt.part'], { subtitle_tracks: ['S3', 'S1'] })).toBe('part_exists FILM.Notes_ draft.srt.part');
    expect(await render(['film.mp4', 'film.EN-2.srt'], { subtitle_tracks: ['S1', 'S4'] })).toBe('cancelled film.EN-2.srt');
    expect(await render(['film.mp4', 'film.fr.srt'], { subtitle_tracks: ['S2'] })).toBe(true);
    expect(await render(['film.mp4', 'film.srt'], { subtitle_tracks: ['S2'] })).toBe('cancelled film.srt');
    // render.start is held to the revision that the names were worked out at.
    shell.dialog.showMessageBox.mockResolvedValueOnce({ response: 0 });
    expect(await render(['film.mp4', 'film.en.srt'], { subtitle_tracks: ['S3', 'S1'] })).toBe(true);
    expect(shell.dialog.showMessageBox.mock.calls.at(-1)![1].detail).toBe('film.en.srt');
    expect(main.written.at(-1)!.params.revision).toBe(3);
    // Another client changed the language of S1 meanwhile: the engine refuses the export as stale,
    // and it is prepared again by the project as it is now, whose SRT is in the way.
    const server = shell.engines.servers.get(main.address)!;
    let revision = 3;
    const timelines = (language: string) => [{ id: 't1', tracks: [subtitle('S1', language), subtitle('S3', '', 'Notes: draft')] }];
    server.answers.set('project.get', () => ({ result: { revision, project: { timelines: timelines(revision === 3 ? 'en' : 'fr') } } }));
    server.answers.set('render.start', (params: { revision?: number }) => {
      if (params.revision !== 4) { revision = 4; return { error: { code: -32001, message: 'stale', data: { reason: 'stale_revision', expected: params.revision, actual: 4 } } }; }
      return { result: { job: `render-${++jobs}` } };
    });
    shell.listed.set(exports, ['film.mp4', 'film.fr.srt']);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    const prompts = shell.dialog.showMessageBox.mock.calls.length;
    expect(await shell.invoke('engine-render', { ...options, subtitle_tracks: ['S3', 'S1'] }))
      .toEqual({ ok: true, result: { cancelled: true } });
    expect(shell.dialog.showMessageBox.mock.calls).toHaveLength(prompts + 1);
    expect(shell.dialog.showMessageBox.mock.calls.at(-1)![1].detail).toBe('film.fr.srt');
    // Asked once, at revision 3, which the engine refused.
    expect(main.written.filter(each => each.method === 'render.start').at(-1)!.params).toMatchObject({ revision: 3, replace: true });
    // Where nothing is in the way of the names at the new revision, it is started at that one.
    revision = 3;
    expect(await render(['film.mp4'], { subtitle_tracks: ['S3', 'S1'] })).toBe(true);
    expect(main.written.filter(each => each.method === 'render.start').slice(-2).map(each => each.params.revision)).toEqual([3, 4]);
    // An engine that stays stale is not asked without end: its refusal is handed on.
    server.answers.set('render.start', (params: { revision?: number }) => ({ error: { code: -32001, message: 'stale', data: { reason: 'stale_revision', expected: params.revision, actual: 9 } } }));
    const asked = main.written.filter(each => each.method === 'render.start').length;
    shell.listed.set(exports, ['film.mp4']);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    expect(await shell.invoke('engine-render', { ...options, subtitle_tracks: ['S3', 'S1'] })).toMatchObject({ ok: false, error: { data: { reason: 'stale_revision' } } });
    expect(main.written.filter(each => each.method === 'render.start').length - asked).toBe(3);
    server.answers.set('render.start', () => ({ result: { job: `render-${++jobs}` } }));
    // A file that is not there replaces nothing.
    shell.absent.add(chosen);
    expect(await render([])).toBe(false);
    // A name that is no name of a file is not suggested.
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: true });
    await shell.invoke('engine-render', { ...options, name: 'CON' });
    expect(shell.dialog.showSaveDialog.mock.calls.at(-1)![1].defaultPath).toBe(path.join(cwd, '_CON.mp4'));
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: true });
    await shell.invoke('engine-render', { ...options, name: undefined, codec: 'prores' });
    expect(shell.dialog.showSaveDialog.mock.calls.at(-1)![1].defaultPath).toBe(path.join(cwd, 'export.mov'));
    // The page cancels the exports that it started, and no other (such as an agent's).
    shell.engines.servers.get(main.address)!.answers.set('render.cancel', () => ({ result: {} }));
    expect(await shell.invoke('engine-call', { method: 'render.cancel', params: { job: 'render-2' } })).toEqual({ ok: true, result: {} });
    for (const job of ['render-99', undefined, 7]) {
      await expect(shell.invoke('engine-call', { method: 'render.cancel', params: { job } })).rejects.toThrow('This export is not active.');
    }
    expect(main.written.filter(request => request.method === 'render.cancel')).toHaveLength(1);
  });

  it('on macOS takes two names for one file as its volumes do, whatever their case and the form of their letters, before an export replaces anything', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    shell.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const exports = path.resolve('/exports');
    const film = { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: ['S1'] };
    // Whether the export replaces what is there; or the file beside it that it is refused for.
    const render = async (leaf: string, listing: string[], options: Record<string, unknown> = film) => {
      shell.listed.set(exports, listing);
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: path.join(exports, leaf) });
      const answer = await shell.invoke('engine-render', options);
      return answer.ok ? main.written.at(-1)!.params.replace : `${answer.error.data.reason} ${path.basename(answer.error.data.path)}`;
    };
    expect(await render('Film.mp4', ['Film.mp4', 'other.srt'])).toBe(true);
    expect(await render('Film.mp4', ['Film.mp4', 'FILM.srt'])).toBe('exists FILM.srt');
    expect(await render('Film.mp4', ['Film.mp4', 'film.mp4.PART'])).toBe('part_exists film.mp4.PART');
    // \u304c composed, as the dialog gives it, and decomposed, as a file may keep it: one name on macOS.
    expect(await render('\u304c.mp4', ['\u304c.mp4', '\u304b\u3099.srt'])).toBe('exists \u304b\u3099.srt');
    // A film of each clip that is there under another case is asked of, as on Windows.
    const films = ['Cut_001.mov', 'Cut_002.mov'].map(leaf => path.join(exports, leaf));
    server.answers.set('render.files', () => ({ result: { files: films, revision: 1 } }));
    const clips = { ...film, codec: 'prores', subtitle_tracks: [], mode: 'clips', clips: { tracks: ['V1'], handles: 0, name: '{clip}_{index}' } };
    shell.listed.set(exports, ['cut_002.MOV']);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: path.join(exports, 'Cut.mov') });
    shell.dialog.showMessageBox.mockResolvedValueOnce({ response: 1 });
    expect(await shell.invoke('engine-render', clips)).toEqual({ ok: true, result: { cancelled: true } });
    expect(shell.dialog.showMessageBox.mock.calls.at(-1)![1].detail).toBe('Cut_002.mov');
  });

  it('hands the engine the picture, the subtitles and what is burned in of an export as the page asks for them, each checked', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    shell.engines.servers.get(main.address)!.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const exports = path.resolve('/exports');
    // What render.start is asked of an export chosen as `leaf`, a file that is not there yet.
    const params = async (asked: Record<string, unknown>, leaf = 'cut.mov') => {
      const chosen = path.join(exports, leaf);
      shell.absent.add(chosen);
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
      expect(await shell.invoke('engine-render', asked)).toEqual({ ok: true, result: { job: 'render-1' } });
      return main.written.at(-1)!.params;
    };
    const film = { timeline: 't1', codec: 'hevc', quality: 'high', subtitle_tracks: ['S1'] };
    // Nothing of it asked: nothing of it handed on, as it always was.
    expect(Object.keys(await params(film)).sort()).toEqual(['codec', 'path', 'quality', 'replace', 'subtitle_tracks', 'timeline']);
    // All of it: every field handed on as it is asked, and nothing else that came with it.
    const deliver = {
      profile: 'main10', alpha: false, size: { width: 1920, height: 1080, scaling: 'fill' }, bitrate: { average: 8000000, max: 12000000 },
      keyframe_interval: 48, b_frames: 2, encoder: 'hevc_nvenc', start_timecode: '01:00:00;02', rate: { num: 30000, den: 1001 }, rate_conversion: 'flow',
      subtitle_formats: ['burned', 'vtt'],
      burn_in: {
        watermark: { text: 'DRAFT', anchor: 'top_right', x: -0.1, y: 0.05, size: 0.08, opacity: 0.5 },
        data: { timecode: true, source_timecode: false, clip_name: true, frame: true, text: 'Reel 1', background: false, anchor: 'bottom_left', size: 0.03 },
      },
    };
    expect(await params({ ...film, ...deliver, path: 'C:/secret.mov', replace: true, revision: 9 }))
      .toEqual({ ...film, ...deliver, path: path.join(exports, 'cut.mov'), replace: false });
    // What is undefined is left out, of the settings and within them.
    const some = await params({ ...film, profile: undefined, size: { width: 1280, height: 720, scaling: undefined }, bitrate: { average: 5000000, max: undefined },
      burn_in: { watermark: undefined, data: { frame: true, text: undefined } } });
    expect(some.size).toEqual({ width: 1280, height: 720 });
    expect(some.bitrate).toEqual({ average: 5000000 });
    expect(some.burn_in).toEqual({ data: { frame: true } });
    expect(Object.keys(some).sort()).toEqual(['bitrate', 'burn_in', 'codec', 'path', 'quality', 'replace', 'size', 'subtitle_tracks', 'timeline']);
    expect((await params({ ...film, burn_in: {}, mode: 'single' })).burn_in).toEqual({});
    // The sound alone has its subtitles beside it, as SRT or WebVTT.
    const alone = { timeline: 't1', video: null, subtitle_tracks: ['S1'] };
    expect((await params({ ...alone, subtitle_formats: ['vtt', 'srt'] }, 'cut.wav')).subtitle_formats).toEqual(['vtt', 'srt']);
    // What is none of it is refused before Save As opens.
    const dialogs = shell.dialog.showSaveDialog.mock.calls.length;
    const asked = main.written.length;
    for (const patch of [{ profile: 'best' }, { profile: 7 }, { alpha: 'yes' },
      { size: null }, { size: [1920, 1080] }, { size: { width: 1921, height: 1080 } }, { size: { width: 1920, height: 0 } }, { size: { width: 16386, height: 2 } },
      { size: { width: 1920, height: 1080, scaling: 'crop' } }, { size: { width: 1920, height: 1080, path: 'C:/secret' } }, { size: { width: '1920', height: 1080 } },
      { bitrate: 8000000 }, { bitrate: { average: 99999 } }, { bitrate: { average: 8000000.5 } }, { bitrate: { average: 8000000, max: 7999999 } },
      { bitrate: { average: 8000000, max: 1600000001 } }, { bitrate: { average: 8000000, min: 1 } },
      { keyframe_interval: 0 }, { keyframe_interval: 6001 }, { keyframe_interval: '48' }, { b_frames: -1 }, { b_frames: 8 }, { b_frames: 1.5 },
      { encoder: 'libx264' }, { encoder: 'C:/evil.dll' }, { encoder: 7 },
      { start_timecode: '1:00:00:00' }, { start_timecode: '01:00:00.00' }, { start_timecode: 3600 }, { start_timecode: '01:00:00:00 ' },
      { rate: 30 }, { rate: { num: 30000 } }, { rate: { num: 1, den: 2 } }, { rate: { num: 241, den: 1 } }, { rate: { num: 30, den: 0 } }, { rate: { num: 29.97, den: 1 } },
      { rate: { num: 30, den: 1, drop: true } }, { rate_conversion: 'flow' }, { rate: { num: 30, den: 1 }, rate_conversion: 'best' },
      { subtitle_formats: [] }, { subtitle_formats: 'srt' }, { subtitle_formats: ['srt', 'srt'] }, { subtitle_formats: ['ass'] },
      { burn_in: null }, { burn_in: 'DRAFT' }, { burn_in: { logo: {} } }, { burn_in: { watermark: {} } }, { burn_in: { watermark: { text: 'A', image: 'watermark-1' } } },
      { burn_in: { watermark: { image: 'C:/secret.png' } } }, { burn_in: { watermark: { image: 7 } } }, { burn_in: { watermark: { text: '' } } },
      { burn_in: { watermark: { text: 'two\nlines' } } }, { burn_in: { watermark: { text: 'x'.repeat(257) } } }, { burn_in: { watermark: { text: 'A', anchor: 'middle' } } },
      { burn_in: { watermark: { text: 'A', x: 1.5 } } }, { burn_in: { watermark: { text: 'A', y: '0' } } }, { burn_in: { watermark: { text: 'A', size: 0.6 } } },
      { burn_in: { watermark: { text: 'A', opacity: 0 } } }, { burn_in: { watermark: { text: 'A', opacity: 1.1 } } }, { burn_in: { watermark: { text: 'A', path: 'C:/secret' } } },
      { burn_in: { data: {} } }, { burn_in: { data: { timecode: 'yes' } } }, { burn_in: { data: { timecode: false } } }, { burn_in: { data: { frame: true, size: 0.001 } } },
      { burn_in: { data: { frame: true, font: 'Arial' } } }, { burn_in: { data: { frame: true, background: 'black' } } }, { burn_in: { data: { text: 'a\tb' } } },
      // Each clip as a file of its own: with its mode alone, without subtitles, its tracks each once, its handles and a name that names no folder.
      { mode: 'each' }, { clips: {} }, { mode: 'single', clips: {} }, { mode: 'clips' }, { mode: 'clips', subtitle_tracks: [], clips: null },
      { mode: 'clips', subtitle_tracks: [], clips: { tracks: [] } }, { mode: 'clips', subtitle_tracks: [], clips: { tracks: ['V1', 'V1'] } },
      { mode: 'clips', subtitle_tracks: [], clips: { tracks: 'V1' } }, { mode: 'clips', subtitle_tracks: [], clips: { handles: -1 } },
      { mode: 'clips', subtitle_tracks: [], clips: { handles: 1001 } }, { mode: 'clips', subtitle_tracks: [], clips: { name: '' } },
      { mode: 'clips', subtitle_tracks: [], clips: { name: 'reels/{clip}' } }, { mode: 'clips', subtitle_tracks: [], clips: { name: '..\\{clip}' } },
      { mode: 'clips', subtitle_tracks: [], clips: { folder: 'C:/secret' } },
      // The sound alone takes nothing of a picture, and neither holds subtitles nor shows them.
      { ...alone, codec: undefined, quality: undefined, size: { width: 1920, height: 1080 } }, { ...alone, codec: undefined, quality: undefined, start_timecode: '01:00:00:00' },
      { ...alone, codec: undefined, quality: undefined, burn_in: {} }, { ...alone, codec: undefined, quality: undefined, mode: 'single' },
      { ...alone, codec: undefined, quality: undefined, subtitle_formats: ['embedded'] }, { ...alone, codec: undefined, quality: undefined, subtitle_formats: ['srt', 'burned'] }]) {
      await expect(shell.invoke('engine-render', { ...film, ...patch }), JSON.stringify(patch)).rejects.toThrow();
    }
    expect(shell.dialog.showSaveDialog.mock.calls.length).toBe(dialogs);
    expect(main.written.length).toBe(asked);
  });

  it('takes the picture of a watermark only as the file that the user chose in the dialog, named by the shell', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-watermark', { language: 'en' })).toMatchObject({ ok: false });
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    shell.engines.servers.get(main.address)!.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const logo = path.resolve('/brand/Logo.png');
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: ['relative.png', logo] });
    // Whatever path the page names is no part of it; the page is given a name of the shell's, and the name of the file.
    const chosen = await shell.invoke('engine-watermark', { language: 'zh-CN', path: 'C:\\secret.png' });
    expect(chosen).toEqual({ ok: true, result: { image: expect.stringMatching(/^watermark-\d+$/), name: 'Logo.png' } });
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options).toMatchObject({ title: '选择用作水印的图片', properties: ['openFile'] });
    expect(options.filters[0].extensions).toEqual(['png', 'tif', 'tiff', 'exr']);
    expect(await shell.invoke('engine-watermark', { language: 'en' })).toEqual({ ok: true, result: null });
    // An export names the picture by that name, and the engine is given the file.
    const film = { timeline: 't1', codec: 'prores', quality: 'high', subtitle_tracks: [] };
    const out = path.resolve('/exports/cut.mov');
    shell.absent.add(out);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: out });
    const mark = { image: chosen.result.image, anchor: 'bottom_right', size: 0.2, opacity: 0.8 };
    expect(await shell.invoke('engine-render', { ...film, burn_in: { watermark: mark } })).toEqual({ ok: true, result: { job: 'render-1' } });
    expect(main.written.at(-1)!.params.burn_in).toEqual({ watermark: { ...mark, image: logo } });
    // A name that the shell never gave, a path, or the name of a picture of another project: refused before Save As opens.
    const dialogs = shell.dialog.showSaveDialog.mock.calls.length;
    for (const image of ['watermark-999999', logo, 'Logo.png']) {
      await expect(shell.invoke('engine-render', { ...film, burn_in: { watermark: { image } } })).rejects.toThrow();
    }
    await openIn(shell, '/another-film');
    await expect(shell.invoke('engine-render', { ...film, burn_in: { watermark: mark } })).rejects.toThrow('Choose the picture of the watermark in the dialog.');
    expect(shell.dialog.showSaveDialog.mock.calls.length).toBe(dialogs);
  });

  it('counts the WebVTT beside a film as it counts the SRT, and nothing for subtitles that the film holds or shows', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const options = { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: ['S1'] };
    const exports = path.resolve('/exports');
    const chosen = path.join(exports, 'film.mp4');
    // Whether the export replaces what is there; or the file beside it that it is refused for, the engine not asked.
    const render = async (listing: string[], patch = {}) => {
      shell.listed.set(exports, listing);
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
      const asked = main.written.length;
      const answer = await shell.invoke('engine-render', { ...options, ...patch });
      if (!answer.ok) {
        expect(main.written.slice(asked).map(each => each.method)).not.toContain('render.start');
        return `${answer.error.data.reason} ${path.basename(answer.error.data.path)}`;
      }
      if (answer.result?.cancelled) {
        expect(main.written.slice(asked).map(each => each.method)).not.toContain('render.start');
        const prompt = shell.dialog.showMessageBox.mock.calls.at(-1)![1];
        expect(prompt.defaultId).toBe(1);
        return `cancelled ${prompt.detail}`;
      }
      return main.written.at(-1)!.params.replace;
    };
    // The names are not known (the engine tells no timeline): any file of the film's name with an ending that is written counts.
    expect(await render(['film.mp4', 'film.vtt'])).toBe(true);
    expect(await render(['film.mp4', 'film.vtt'], { subtitle_formats: ['vtt'] })).toBe('exists film.vtt');
    expect(await render(['film.mp4', 'film.srt'], { subtitle_formats: ['vtt'] })).toBe(true);
    expect(await render(['film.mp4', 'film.srt'], { subtitle_formats: ['vtt', 'srt'] })).toBe('exists film.srt');
    expect(await render(['film.mp4', 'Film.en.vtt.part'], { subtitle_formats: ['srt', 'vtt'] })).toBe('part_exists Film.en.vtt.part');
    // Subtitles that the film holds itself or that are burned into it write nothing beside it.
    expect(await render(['film.mp4', 'film.srt', 'film.vtt'], { subtitle_formats: ['embedded', 'burned'] })).toBe(true);
    expect(main.written.at(-1)!.params.subtitle_formats).toEqual(['embedded', 'burned']);
    // Where the engine tells the timeline, the WebVTT is named as the SRT is, but `.vtt`.
    const subtitle = (id: string, language: string) => ({ id, kind: 'subtitle', name: id, language, enabled: true, locked: false, cues: [] });
    server.answers.set('project.get', () => ({ result: { revision: 3, project: { timelines: [
      { id: 't1', tracks: [{ id: 'v1', kind: 'video' }, subtitle('S1', 'en'), subtitle('S2', 'fr')] },
    ] } } }));
    const both = { subtitle_tracks: ['S1', 'S2'], subtitle_formats: ['srt', 'vtt'] };
    expect(await render(['film.mp4', 'film.fr.vtt'], both)).toBe('cancelled film.fr.vtt');
    expect(await render(['film.mp4', 'film.en.srt'], both)).toBe('cancelled film.en.srt');
    expect(await render(['film.mp4', 'film.vtt', 'film.srt', 'film.de.vtt'], both)).toBe(true);
    expect(main.written.at(-1)!.params).toMatchObject({ revision: 3, replace: true, subtitle_formats: ['srt', 'vtt'] });
    expect(await render(['film.mp4', 'film.vtt'], { subtitle_formats: ['vtt'] })).toBe('cancelled film.vtt');
    expect(await render(['film.mp4', 'film.srt', 'film.en.vtt'], { subtitle_formats: ['vtt'] })).toBe(true);
    // Nothing is written beside the film: its names are not asked for, and the export is held to no revision.
    const asked = main.written.length;
    expect(await render(['film.mp4', 'film.en.srt'], { ...both, subtitle_formats: ['burned'] })).toBe(true);
    expect(main.written.slice(asked).map(each => each.method)).not.toContain('project.get');
    expect('revision' in main.written.at(-1)!.params).toBe(false);
  });

  it('exports each clip as a file of its own, and replaces the films that are there only on a yes that was told how many', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    const exports = path.resolve('/exports');
    const chosen = path.join(exports, 'Cut.mov');
    const films = ['Cut_001.mov', 'Cut_002.mov', 'Cut_003.mov'].map(leaf => path.join(exports, leaf));
    let revision = 5;
    let jobs = 0;
    server.answers.set('render.files', () => ({ result: { files: films, revision } }));
    server.answers.set('render.start', () => ({ result: { job: `render-${++jobs}` } }));
    const clips = { tracks: ['V1', 'V2'], handles: 12, name: '{clip}_{index}' };
    const options = { timeline: 't1', codec: 'prores', quality: 'high', subtitle_tracks: [], mode: 'clips', clips, language: 'zh-CN' };
    const asked = { timeline: 't1', codec: 'prores', quality: 'high', subtitle_tracks: [], mode: 'clips', clips, path: chosen };
    // What the engine was asked of an export into a folder that holds `listing`, the question answered `yes` where it is put.
    const render = async (listing: string[], yes?: boolean) => {
      shell.listed.set(exports, listing);
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
      if (yes !== undefined) shell.dialog.showMessageBox.mockResolvedValueOnce({ response: yes ? 0 : 1 });
      const before = main.written.length;
      const answer = await shell.invoke('engine-render', options);
      const calls = main.written.slice(before).filter(each => each.method === 'render.files' || each.method === 'render.start');
      return { answer, methods: calls.map(each => each.method), calls };
    };
    // None of the films is there: the engine says the files, and is asked to write them, replacing nothing, at the revision of the files.
    const fresh = await render(['notes.txt', 'Cut.mov']);
    expect(fresh.answer).toEqual({ ok: true, result: { job: 'render-1' } });
    expect(fresh.methods).toEqual(['render.files', 'render.start']);
    expectRendererRequest('render.files', fresh.calls[0].params);
    expect(fresh.calls[0].params).toEqual(asked);
    expect(fresh.calls[1].params).toEqual({ ...asked, replace: false, revision: 5 });
    expect(shell.dialog.showMessageBox).not.toHaveBeenCalled();
    // The file that is shown for the export is its first film, until the engine says which it is writing.
    expect(await shell.invoke('engine-reveal', { job: 'render-1' })).toBe(true);
    expect(shell.system.showItemInFolder).toHaveBeenLastCalledWith(films[0]);
    server.notify('render.progress', { job: 'render-1', state: 'running', frame: 3, frames: 40, fps: 30, path: films[1], clips: { index: 2, count: 3, clip: 'c2', frame: 43, frames: 120 }, written: [films[0]] });
    await settledAll();
    expect(await shell.invoke('engine-reveal', { job: 'render-1' })).toBe(true);
    expect(shell.system.showItemInFolder).toHaveBeenLastCalledWith(films[1]);
    // Two of the three are there, one of them as a partial file: the user is asked, told how many of how many, in the language of the page.
    const there = ['cut_001.MOV', 'Cut_003.mov.part', 'Cut.mov', 'Cut_004.mov'];
    const kept = await render(there, false);
    expect(kept.answer).toEqual({ ok: true, result: { cancelled: true } });
    expect(kept.methods).toEqual(['render.files']);
    const [over, box] = shell.dialog.showMessageBox.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(box).toMatchObject({ type: 'warning', buttons: ['替换', '取消'], defaultId: 1, cancelId: 1,
      message: '这次导出的 3 个文件里已有 2 个。要替换它们吗？', detail: 'Cut_001.mov\nCut_003.mov' });
    // Without an answer the question is not a yes.
    expect((await render(there)).answer).toEqual({ ok: true, result: { cancelled: true } });
    // On a yes they are replaced.
    const replaced = await render(there, true);
    expect(replaced.answer).toEqual({ ok: true, result: { job: 'render-2' } });
    expect(replaced.calls[1].params).toEqual({ ...asked, replace: true, revision: 5 });
    // What the engine refuses of the files is handed on as it is, and nothing is started.
    const refusal = { code: -32602, message: 'clips: the range reaches 0 clips', data: { reason: 'clips' } };
    server.answers.set('render.files', () => ({ error: refusal }));
    const refused = await render(there);
    expect(refused.answer).toEqual({ ok: false, error: refusal });
    expect(refused.methods).toEqual(['render.files']);
    // The project changed between the files and the export: the files are asked for again, and the question with them.
    server.answers.set('render.files', () => ({ result: { files: films, revision } }));
    server.answers.set('render.start', (params: { revision?: number }) => {
      if (params.revision !== 6) { revision = 6; return { error: { code: -32001, message: 'stale', data: { reason: 'stale_revision', expected: params.revision, actual: 6 } } }; }
      return { result: { job: `render-${++jobs}` } };
    });
    shell.dialog.showMessageBox.mockResolvedValueOnce({ response: 0 });
    const again = await render(there, true);
    expect(again.answer).toEqual({ ok: true, result: { job: 'render-3' } });
    expect(again.methods).toEqual(['render.files', 'render.start', 'render.files', 'render.start']);
    expect(again.calls.map(each => each.params.revision)).toEqual([undefined, 5, undefined, 6]);
  });

  describe('and its imports of photos', () => {
    const service = { CLAVILUX_SERVICE_EXECUTABLE: python };
    const library = path.resolve('/photos/Mine.photoslibrary');
    const folder = path.resolve('/photos/From iPhone');
    /** Write lines as the import writes them, in pieces as a pipe may give them. */
    const written = (run: any, ...pieces: string[]) => { for (const piece of pieces) run.stdout.emit('data', Buffer.from(piece, 'utf8')); };
    const line = (value: unknown) => `${JSON.stringify(value)}\n`;
    const closed = async (run: any, code = 0) => {
      run.exitCode = code;
      run.emit('close', code, null);
      await settledAll();
    };
    const progressOf = (shell: Shell) => told(shell).filter(event => event.kind === 'photo-import');
    /** Ask for an import with a folder chosen in the dialog, and return the answer to come and the run. */
    async function started(shell: Shell, name: string, asked: unknown, chosen: string) {
      shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [chosen] });
      const answer = shell.invoke(name, asked);
      await settledAll();
      return { answer, run: shell.migrations.at(-1) };
    }

    it('import a library chosen in the dialog by the program of the service, telling the page how far they have come', async () => {
      const shell = await shellHarness(undefined, service);
      const { cwd } = await openIn(shell);
      const { answer, run } = await started(shell, 'engine-import-apple-library', { language: 'zh-CN', hidden: true, people: false }, library);
      expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1]).toEqual({ title: '选择要导入的 Apple 照片图库', properties: ['openDirectory'] });
      expect(run.executable).toBe(python);
      expect(run.args).toEqual(['-m', 'clavilux', 'video', 'import-photos', '--workspace', cwd, '--library', library, '--hidden', '--language', 'zh-CN', '--json']);
      // In the folder, with the engine of the window, which it reaches through the lock of the project.
      expect(run.options.cwd).toBe(cwd);
      expect(run.options.env.CLAVILUX_ENGINE).toBe(builtEngine());
      expect(run.options.windowsHide).toBe(true);
      // One at a time.
      await expect(shell.invoke('engine-import-photo-folder', { language: 'en', albums: true })).rejects.toThrow('being imported into this project already');
      written(run, line({ progress: { phase: 'albums', done: 1, total: 1 } }), '{"progress": {"phase": "photos", "do', 'ne": 50, "total": 120}}\nwarming');
      written(run, ' up\n', line({ progress: { phase: 'secret', done: 1, total: 1 } }), line({ progress: { phase: 'photos', done: 9, total: 3 } }));
      await settledAll();
      expect(progressOf(shell)).toEqual([
        { kind: 'photo-import', session: 1, phase: 'scan', done: 0, total: 0 },
        { kind: 'photo-import', session: 1, phase: 'albums', done: 1, total: 1 },
        { kind: 'photo-import', session: 1, phase: 'photos', done: 50, total: 120 },
      ]);
      written(run, JSON.stringify({ imported: {
        photos: 120, already: 2, videos: 3, albums: 4, steps: 6, secret: 'x',
        left_out: [{ name: 'IMG_9.HEIC', reason: 'the original is in iCloud only', kind: 'icloud' }, { name: 'x', reason: 'y', kind: 'secret' }, 'junk'],
        left_out_count: 3, notes: ['IMG_7.JPG: the RAW is left out', 7], notes_count: 2,
      } }));
      await closed(run);
      expect(await answer).toEqual({ ok: true, result: {
        photos: 120, already: 2, videos: 3, albums: 4, steps: 6,
        left_out: [{ name: 'IMG_9.HEIC', reason: 'the original is in iCloud only', kind: 'icloud' }], left_out_count: 3,
        notes: ['IMG_7.JPG: the RAW is left out'], notes_count: 2,
      } });
      // Another may run now.
      const next = await started(shell, 'engine-import-apple-library', { language: 'en', hidden: false, people: true }, library);
      expect(next.run.args).toEqual(['-m', 'clavilux', 'video', 'import-photos', '--workspace', cwd, '--library', library, '--people', '--language', 'en', '--json']);
    });

    it('import a folder, without albums where asked, and say why they could not', async () => {
      const shell = await shellHarness(undefined, service);
      const { cwd } = await openIn(shell);
      const first = await started(shell, 'engine-import-photo-folder', { language: 'ja', albums: false }, folder);
      expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1]).toEqual({ title: '読み込む写真のフォルダーを選択', properties: ['openDirectory'] });
      expect(first.run.args).toEqual(['-m', 'clavilux', 'video', 'import-photos', '--workspace', cwd, '--folder', folder, '--no-albums', '--language', 'ja', '--json']);
      written(first.run, line({ error: `${folder} is not a folder` }));
      await closed(first.run, 2);
      expect(await first.answer).toEqual({ ok: false, error: { code: null, message: `${folder} is not a folder`, data: null } });
      // One that says nothing that is read is told of by the last line it wrote of itself.
      const second = await started(shell, 'engine-import-photo-folder', { language: 'en', albums: true }, folder);
      expect(second.run.args).toEqual(['-m', 'clavilux', 'video', 'import-photos', '--workspace', cwd, '--folder', folder, '--language', 'en', '--json']);
      second.run.stderr.emit('data', Buffer.from('Traceback (most recent call last):\nModuleNotFoundError: No module named clavilux\n', 'utf8'));
      await closed(second.run, 1);
      expect(await second.answer).toMatchObject({ ok: false, error: { message: 'ModuleNotFoundError: No module named clavilux' } });
      // One that could not be started is told of.
      const third = await started(shell, 'engine-import-photo-folder', { language: 'en' }, folder);
      third.run.emit('error', new Error('spawn ENOENT'));
      expect(await third.answer).toMatchObject({ ok: false, error: { message: 'The photos could not be imported: spawn ENOENT' } });
      // A dialog that was cancelled starts nothing.
      const runs = shell.migrations.length;
      shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: true, filePaths: [] });
      expect(await shell.invoke('engine-import-photo-folder', { language: 'en' })).toEqual({ ok: true, result: null });
      expect(shell.migrations).toHaveLength(runs);
    });

    it('are stopped by the page or with the studio, and what they did stays', async () => {
      const shell = await shellHarness(undefined, service);
      await openIn(shell);
      expect(await shell.invoke('engine-cancel-photo-import')).toBe(false);
      const first = await started(shell, 'engine-import-apple-library', { language: 'en' }, library);
      written(first.run, line({ progress: { phase: 'photos', done: 50, total: 120 } }));
      expect(await shell.invoke('engine-cancel-photo-import')).toBe(true);
      await settledAll();
      expect(first.run.killed).toBe(true);
      expect(shell.spawn.mock.calls.some(([program, args]) => program === 'taskkill.exe' && args.includes(String(first.run.pid)))).toBe(true);
      expect(await first.answer).toEqual({ ok: true, result: { cancelled: true } });
      expect(await shell.invoke('engine-cancel-photo-import')).toBe(false);
      // Closing the studio stops the one that runs, and nothing more is told of it.
      const second = await started(shell, 'engine-import-photo-folder', { language: 'en' }, folder);
      await shell.invoke('engine-close');
      await settledAll();
      expect(second.run.killed).toBe(true);
      expect(await second.answer).toEqual({ ok: true, result: { cancelled: true } });
      const before = progressOf(shell).length;
      written(second.run, line({ progress: { phase: 'photos', done: 1, total: 2 } }));
      expect(progressOf(shell)).toHaveLength(before);
    });

    it('take only the switches that they know, with a studio open and a service to run them with', async () => {
      const shell = await shellHarness(undefined, service);
      expect(await shell.invoke('engine-import-apple-library', { language: 'en' })).toMatchObject({ ok: false, error: { message: 'No project is open in the studio.' } });
      expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
      await openIn(shell);
      const dialogs = shell.dialog.showOpenDialog.mock.calls.length;
      await expect(shell.invoke('engine-import-apple-library', { language: 'en', library: 'C:\\secret' })).rejects.toThrow('takes only');
      await expect(shell.invoke('engine-import-apple-library', { hidden: 'yes' })).rejects.toThrow('takes only');
      await expect(shell.invoke('engine-import-photo-folder', { hidden: true })).rejects.toThrow('takes only');
      await expect(shell.invoke('engine-import-photo-folder', null)).rejects.toThrow('with an object');
      expect(shell.dialog.showOpenDialog.mock.calls).toHaveLength(dialogs);
      // A folder that is no whole path is not taken.
      shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: ['relative/folder'] });
      expect(await shell.invoke('engine-import-photo-folder', { language: 'en' })).toEqual({ ok: true, result: null });
      // In development without a service, the shell replays: there is no program to import with.
      const replay = await shellHarness();
      await openIn(replay);
      replay.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [library] });
      expect(await replay.invoke('engine-import-apple-library', { language: 'en' }))
        .toMatchObject({ ok: false, error: { message: 'There is no program of the service here to import photos with.' } });
      expect(replay.migrations).toEqual([]);
    });

    it('on macOS choose a library as a file of its kind, the package that it is there, and a folder as a folder', async () => {
      const shell = await shellHarness(undefined, service, { platform: 'darwin' });
      shell.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
      const { cwd } = await openIn(shell);
      const { answer, run } = await started(shell, 'engine-import-apple-library', { language: 'en' }, library);
      // The dialog of macOS lets no package be chosen as a folder: Photos keeps its own library in the Pictures folder.
      expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1]).toEqual({
        title: 'Choose an Apple Photos library to import', message: 'Choose an Apple Photos library to import',
        defaultPath: path.resolve('/clavilux-test/pictures'), properties: ['openFile'],
        filters: [{ name: 'Apple Photos libraries', extensions: ['photoslibrary'] }],
      });
      expect(run.args).toEqual(['-m', 'clavilux', 'video', 'import-photos', '--workspace', cwd, '--library', library, '--language', 'en', '--json']);
      const imported = { photos: 1, already: 0, videos: 0, albums: 0, steps: 1, left_out: [], left_out_count: 0, notes: [], notes_count: 0 };
      written(run, JSON.stringify({ imported }));
      await closed(run);
      expect(await answer).toEqual({ ok: true, result: imported });
      const other = await started(shell, 'engine-import-photo-folder', { language: 'zh-CN' }, folder);
      expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1]).toEqual({ title: '选择要导入的照片文件夹', message: '选择要导入的照片文件夹', properties: ['openDirectory'] });
      written(other.run, JSON.stringify({ imported }));
      await closed(other.run);
      expect(await other.answer).toEqual({ ok: true, result: imported });
    });
  });

  describe('and the old projects of its folder', () => {
    const service = { CLAVILUX_SERVICE_EXECUTABLE: python };
    /** End a run of `video migrate`, with what it writes, and how it ends. */
    const ended = async (run: any, out: unknown, code = 0, stderr = '') => {
      if (stderr) run.stderr.emit('data', Buffer.from(stderr, 'utf8'));
      if (out !== undefined) run.stdout.emit('data', Buffer.from(`warming up\n${typeof out === 'string' ? out : JSON.stringify(out)}\n`, 'utf8'));
      run.exitCode = code;
      run.emit('close', code, null);
      await settledAll();
    };
    const migratedOf = (shell: Shell) => told(shell).filter(event => event.kind === 'migrated');
    const film = path.resolve('/film/old-film');

    it('answers migration duck only for the open session without accepting a renderer path', async () => {
      const shell = await shellHarness(undefined, service); const {cwd} = await openIn(shell);
      await ended(shell.migrations[0], {migrations: [{source:film,timeline:'t3',dropped:['duck: omitted'],duck_pending:true,existing:true}]});
      expect(migratedOf(shell).at(-1).migrations[0]).toMatchObject({duck_pending:true,existing:true});
      await expect(shell.invoke('migration-duck',{session:0,timeline:'t3',accept:true})).rejects.toThrow('no longer open');
      await expect(shell.invoke('migration-duck',{session:1,timeline:'t3',accept:true,workspace:'/elsewhere'})).rejects.toThrow('only session');
      await expect(shell.invoke('migration-duck',{session:1,timeline:'../t3',accept:true})).rejects.toThrow('only session');
      const answer=shell.invoke('migration-duck',{session:1,timeline:'t3',accept:true});await settledAll();
      const run=shell.migrations[1];expect(run.args).toEqual(['-m','clavilux','video','migration-duck','--workspace',cwd,'--timeline','t3','--answer','yes','--json']);
      expect(run.options.cwd).toBe(cwd);expect(run.options.env.CLAVILUX_ENGINE).toBe(builtEngine());expect(run.options.windowsHide).toBe(true);
      await expect(shell.invoke('migration-duck',{session:1,timeline:'t3',accept:false})).rejects.toThrow('pending answer');
      await ended(run,{timeline:'t3',duck_prompted:true,status:'applied'});expect(await answer).toMatchObject({ok:true,result:{duck_prompted:true}});
      const retry=shell.invoke('migration-duck',{session:1,timeline:'t3',accept:false});await settledAll();await ended(shell.migrations[2],{error:'stale project'},2);
      expect(await retry).toMatchObject({ok:false,error:{message:'stale project'}});
      const late=shell.invoke('migration-duck',{session:1,timeline:'t3',accept:true});await settledAll();const running=shell.migrations[3];
      await shell.invoke('engine-close');expect(running.killed).toBe(true);expect(await late).toMatchObject({ok:false});
    });

    it('are migrated once the engine is open, by the program of the service, beside the studio, and the page is told', async () => {
      const shell = await shellHarness(undefined, service);
      const { cwd, answer } = await openIn(shell);
      // The studio was opened without waiting for the migration.
      expect(answer).toMatchObject({ session: 1, owned: true });
      expect(shell.migrations).toHaveLength(1);
      const [run] = shell.migrations;
      expect(run.executable).toBe(python);
      expect(run.args).toEqual(['-m', 'clavilux', 'video', 'migrate', '--workspace', cwd, '--json']);
      // In the folder, with the engine of the window, which it reaches through the lock of the project.
      expect(run.options.cwd).toBe(cwd);
      expect(run.options.env.CLAVILUX_ENGINE).toBe(builtEngine());
      expect(run.options.windowsHide).toBe(true);
      expect(migratedOf(shell)).toEqual([]);
      await ended(run, { migrations: [{ source: film, timeline: 't3', at: '2026-10-30T00:00:00Z', media: { a1: 'm4' }, dropped: ['duck: speech ducking comes in phase 3'] }] });
      expect(migratedOf(shell)).toEqual([{
        kind: 'migrated', session: 1, error: null,
        migrations: [{ source: film, timeline: 't3', dropped: ['duck: speech ducking comes in phase 3'], warnings: [] }],
      }]);
      // Nothing is left to do in that folder: it is not looked at again while the application runs.
      await shell.invoke('engine-close');
      await shell.invoke('engine-open', { cwd });
      await settledAll();
      expect(shell.engines.children).toHaveLength(2);
      expect(shell.migrations).toHaveLength(1);
      // A page that is loaded again finds the engine as it was, and nothing is migrated anew.
      await shell.invoke('engine-open', { cwd });
      expect(shell.migrations).toHaveLength(1);
    });

    it('tell of each project that could not be migrated, with why, and are tried again the next time', async () => {
      const shell = await shellHarness(undefined, service);
      const { cwd } = await openIn(shell);
      const talk = path.resolve('/film/talk');
      await ended(shell.migrations[0], {
        migrations: [
          { source: film, timeline: 't3', dropped: [], warnings: ['migration committed as t3; marker: denied'] },
          { source: talk, error: `cannot migrate ${talk}: legacy source a1 changed since import` },
        ],
      }, 1);
      expect(migratedOf(shell).at(-1)).toEqual({
        kind: 'migrated', session: 1, error: null, migrations: [
          { source: film, timeline: 't3', dropped: [], warnings: ['migration committed as t3; marker: denied'] },
          { source: talk, error: `cannot migrate ${talk}: legacy source a1 changed since import` },
        ],
      });
      await shell.invoke('engine-close');
      await openIn(shell, cwd);
      expect(shell.migrations).toHaveLength(2);
      // Where nothing was left to do, nothing is told.
      await ended(shell.migrations[1], { migrations: [] });
      expect(migratedOf(shell)).toHaveLength(1);
      await shell.invoke('engine-close');
      await openIn(shell, cwd);
      expect(shell.migrations).toHaveLength(2);
    });

    it('say why they could not be looked at, and never hold up the studio', async () => {
      const shell = await shellHarness(undefined, service);
      const { cwd } = await openIn(shell);
      await ended(shell.migrations[0], { error: 'another client is migrating this Studio project; try again later' }, 2);
      expect(migratedOf(shell).at(-1)).toEqual({ kind: 'migrated', session: 1, migrations: [], error: 'another client is migrating this Studio project; try again later' });
      expect(await shell.invoke('engine-call', { method: 'project.get' })).toMatchObject({ ok: true });
      // A run that says nothing that is read is told of by the last line it wrote of itself.
      await shell.invoke('engine-close');
      await openIn(shell, cwd);
      await ended(shell.migrations[1], undefined, 1, 'Traceback (most recent call last):\nModuleNotFoundError: No module named clavilux\n');
      expect(migratedOf(shell).at(-1)).toEqual({ kind: 'migrated', session: 2, migrations: [], error: 'ModuleNotFoundError: No module named clavilux' });
      // One that could not be started is told of too, and the studio is open all the same.
      await shell.invoke('engine-close');
      await openIn(shell, cwd);
      shell.migrations[2].emit('error', new Error('spawn ENOENT'));
      await settledAll();
      expect(migratedOf(shell).at(-1)).toMatchObject({ session: 3, error: 'The old projects could not be looked at: spawn ENOENT' });
      // What does not say what it is is passed over: a report is a document of known fields.
      await shell.invoke('engine-close');
      await openIn(shell, cwd);
      await ended(shell.migrations[3], { migrations: [{ source: film, timeline: 7, dropped: 'all', error: null, secret: 'x' }, 'junk'] });
      expect(migratedOf(shell).at(-1)!.migrations).toEqual([{ source: film, dropped: [], warnings: [] }, { source: '', dropped: [], warnings: [] }]);
    });

    it('are stopped with the studio, and told of no more', async () => {
      const shell = await shellHarness(undefined, service);
      await openIn(shell);
      const [run] = shell.migrations;
      await openIn(shell, '/another-film');
      await settledAll();
      expect(run.killed).toBe(true);
      expect(shell.spawn.mock.calls.some(([program, args]) => program === 'taskkill.exe' && args.includes(String(run.pid)))).toBe(true);
      expect(migratedOf(shell)).toEqual([]);
      // The other folder is migrated in its turn, and the first is tried again when it is opened again.
      expect(shell.migrations).toHaveLength(2);
      await ended(shell.migrations[1], { migrations: [] });
      await openIn(shell, '/film');
      expect(shell.migrations).toHaveLength(3);
    });

    it('are not looked at without a service to look with, nor where the studio does not run', async () => {
      // In development without a service, the shell replays: there is no program to migrate with.
      const replay = await shellHarness();
      await openIn(replay);
      expect(replay.migrations).toEqual([]);
      // A package that lost its Python has none either; the studio opens all the same.
      const lost = await shellHarness(undefined, {}, { packaged: true });
      lost.absent.add(path.join(resources, 'python', 'python.exe'));
      await expect(openIn(lost)).resolves.toMatchObject({ answer: { session: 1 } });
      expect(lost.migrations).toEqual([]);
      // On macOS they are looked at as on Windows.
      const mac = await shellHarness(undefined, service, { platform: 'darwin' });
      mac.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
      await openIn(mac);
      expect(mac.migrations).toHaveLength(1);
      expect(mac.migrations[0].args).toContain('migrate');
      const elsewhere = await shellHarness(undefined, service, { platform: 'linux' });
      const cwd = await elsewhere.select('/film');
      await expect(elsewhere.invoke('engine-open', { cwd })).rejects.toThrow('only on Windows and macOS');
      await settledAll();
      expect(elsewhere.migrations).toEqual([]);
    });
  });

  it('shows in its folder only the file of an export that the window started, where the engine said it wrote it', async () => {
    const shell = await shellHarness();
    await expect(shell.invoke('engine-reveal', { job: 'render-1' })).resolves.toBe(false);
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const chosen = path.resolve('/exports/film.mp4');
    shell.absent.add(chosen);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    await shell.invoke('engine-render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [] });
    shell.absent.delete(chosen);
    expect(await shell.invoke('engine-reveal', { job: 'render-1' })).toBe(true);
    expect(shell.system.showItemInFolder).toHaveBeenLastCalledWith(chosen);
    // Where the computer had no encoder for H.264, the engine wrote ProRes into a .mov, and says so.
    const fallback = path.resolve('/exports/film.mov');
    server.notify('render.progress', { job: 'render-1', state: 'done', frame: 10, frames: 10, fps: 30, path: fallback, encoder: 'prores_ks' });
    await settledAll();
    expect(await shell.invoke('engine-reveal', { job: 'render-1' })).toBe(true);
    expect(shell.system.showItemInFolder).toHaveBeenLastCalledWith(fallback);
    // A job of another (an agent's), a path that the page names, or a file that is gone: nothing is shown.
    const count = shell.system.showItemInFolder.mock.calls.length;
    server.notify('render.progress', { job: 'render-2', state: 'done', frame: 1, frames: 1, fps: 1, path: path.resolve('/agent/out.mp4') });
    await settledAll();
    for (const asked of [{ job: 'render-2' }, { job: fallback }, { path: fallback }, {}, null]) expect(await shell.invoke('engine-reveal', asked)).toBe(false);
    shell.absent.add(fallback);
    expect(await shell.invoke('engine-reveal', { job: 'render-1' })).toBe(false);
    expect(shell.system.showItemInFolder.mock.calls.length).toBe(count);
  });

  it('opens in the file manager only a folder that the engine lists as a root of LUTs', async () => {
    const shell = await shellHarness();
    const project = path.resolve('/film/.clavilux/studio');
    const library = path.resolve('/home/me/.clavilux/luts');
    expect(await shell.invoke('engine-open-lut-folder', { path: library })).toBe(false);
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('luts.list', () => ({ result: { roots: [
      { place: 'project', path: project, exists: true }, { place: 'library', path: library, exists: true },
    ], luts: [], truncated: false } }));
    expect(await shell.invoke('engine-open-lut-folder', { path: library })).toBe(true);
    expect(shell.system.openPath).toHaveBeenLastCalledWith(library);
    expect(main.written.at(-1)).toMatchObject({ method: 'luts.list' });
    expect(await shell.invoke('engine-open-lut-folder', { path: project })).toBe(true);
    expect(shell.system.openPath).toHaveBeenLastCalledWith(project);
    // Any other path, one below a root or above it, a relative one or none, is not opened.
    const count = shell.system.openPath.mock.calls.length;
    for (const asked of [
      { path: path.join(library, 'Film') }, { path: path.dirname(library) }, { path: path.resolve('/Windows/System32') },
      { path: 'luts' }, { path: `${library}${path.sep}..` }, { root: 1 }, {}, null,
    ]) expect(await shell.invoke('engine-open-lut-folder', asked)).toBe(false);
    // A root that is not there, or an engine that lists none, opens nothing either.
    shell.gone.add(library);
    expect(await shell.invoke('engine-open-lut-folder', { path: library })).toBe(false);
    shell.gone.delete(library);
    server.answers.set('luts.list', () => ({ error: { code: -32601, message: 'no such method' } }));
    expect(await shell.invoke('engine-open-lut-folder', { path: library })).toBe(false);
    expect(shell.system.openPath.mock.calls.length).toBe(count);
    // What the file manager says it could not do is told.
    server.answers.set('luts.list', () => ({ result: { roots: [{ place: 'library', path: library, exists: true }], luts: [], truncated: false } }));
    shell.system.openPath.mockResolvedValueOnce('No application opens folders.');
    await expect(shell.invoke('engine-open-lut-folder', { path: library })).rejects.toThrow('No application opens folders.');
  });

  it('on macOS opens no root of LUTs that is a package, which the Finder would open as a file, nor one that leads to one', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    shell.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
    await openIn(shell);
    const [main] = connections(shell);
    const project = path.resolve('/film/.clavilux/studio');
    const library = path.resolve('/Users/me/.clavilux/luts');
    const bundle = path.resolve('/Users/me/LUTs');
    // The root of the project is a link that the project holds, to an application; the last root holds what a bundle holds.
    shell.leads.set(project, path.resolve('/film/Grade.app'));
    shell.gone.add(path.join(library, 'Contents', 'Info.plist'));
    shell.engines.servers.get(main.address)!.answers.set('luts.list', () => ({ result: { roots: [
      { place: 'project', path: project, exists: true }, { place: 'library', path: library, exists: true },
      { place: 'library', path: bundle, exists: true },
    ], luts: [], truncated: false } }));
    expect(await shell.invoke('engine-open-lut-folder', { path: project })).toBe(false);
    expect(await shell.invoke('engine-open-lut-folder', { path: bundle })).toBe(false);
    expect(shell.system.openPath).not.toHaveBeenCalled();
    expect(await shell.invoke('engine-open-lut-folder', { path: library })).toBe(true);
    expect(shell.system.openPath.mock.calls).toEqual([[library]]);
  });

  it('refuses a transaction of the page that says whether media is a still picture, or sets the size, turn or mirror of its picture', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const count = main.written.length;
    for (const still of [true, false, null]) {
      await expect(shell.invoke('engine-call', { method: 'transaction.apply', params: { ops: [{ op: 'set_media', id: 'm1', still }] } }))
        .rejects.toThrow('still picture');
    }
    // Nor its size, turn or mirror, which the engine reads again from the file (media.refresh).
    for (const fields of [{ width: 4032 }, { height: 3024 }, { rotation: 90 }, { mirror: true }, { mirror: null }]) {
      await expect(shell.invoke('engine-call', { method: 'transaction.apply', params: { ops: [{ op: 'set_media', id: 'm1', name: 'Shot', ...fields }] } }))
        .rejects.toThrow('turn or mirror');
    }
    expect(main.written.length).toBe(count);
  });

  it('opens only a folder that was chosen, in a project of its own there, with an engine that it starts', async () => {
    const shell = await shellHarness();
    await expect(shell.invoke('engine-open', { cwd: path.resolve('/unchosen') })).rejects.toThrow('native folder dialog');
    await expect(shell.invoke('engine-open', {})).rejects.toThrow('Choose a project folder before opening it in the studio.');
    expect(shell.engines.children).toEqual([]);
    const { answer, studio } = await openIn(shell);
    expect(shell.mkdirSync).toHaveBeenCalledWith(studio, { recursive: true });
    // What the engine makes of its own there is kept out of the history of the folder, and the
    // project is not; a file that is there already is the user's, and stays.
    expect(shell.writeFileSync).toHaveBeenCalledWith(path.join(studio, '.gitignore'), 'cache/\nengine.lock\n', { flag: 'wx' });
    const [child] = shell.engines.children;
    // Not headless: the engine is the application's, and ends when its stdin is closed.
    expect(child.program).toBe(builtEngine());
    expect(child.args).toEqual(['--project', studio]);
    expect(child.options).toMatchObject({ cwd: path.dirname(builtEngine()), windowsHide: true, detached: false, stdio: ['pipe', 'pipe', 'pipe'] });
    expect(answer).toEqual({ session: 1, project: studio, owned: true, pid: child.pid, revision: 0 });
    expect(told(shell)).toEqual([{ kind: 'opened', session: 1, project: studio, owned: true, pid: child.pid, revision: 0 }]);
    // What it logs is read as it comes, into a log of its own.
    expect(child.stderr.listenerCount('data')).toBe(1);
    // Two connections, each of which said hello as the desktop.
    const [main, view] = connections(shell);
    for (const socket of [main, view]) expect(socket.written[0]).toMatchObject({ method: 'hello', params: { client: 'desktop', protocol: 2 } });
  });

  it('keeps the engine of a folder that is open, and closes it before it opens another', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    await expect(shell.invoke('engine-open', { cwd })).resolves.toMatchObject({ session: 1 });
    expect(shell.engines.children).toHaveLength(1);
    // A page that was loaded again is told again, and fetches the project anew.
    expect(told(shell).map(event => [event.kind, event.session])).toEqual([['opened', 1], ['opened', 1]]);
    await openIn(shell, '/another-film');
    const [first, second] = shell.engines.children;
    expect(first.stdin.end).toHaveBeenCalledOnce();
    expect(first.exitCode).toBe(0);
    expect(second.args).toEqual(['--project', studioOf(path.resolve('/another-film'))]);
    expect(told(shell).slice(2).map(event => [event.kind, event.session, event.expected])).toEqual([
      ['exited', 1, true], ['opened', 2, undefined],
    ]);
  });

  it('lets go the scopes of a page that is loaded again or gone, and keeps those of the page that is there', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    let made = 0;
    shell.engines.servers.get(main.address)!.answers.set('scopes.subscribe', () => ({ result: { scope_id: `scope-${++made}` } }));
    for (let at = 0; at < 3; at++) await shell.invoke('engine-call', { method: 'scopes.subscribe', params: { view: 'timeline', settings: { kind: 'waveform' } } });
    await shell.invoke('engine-call', { method: 'scopes.unsubscribe', params: { scope_id: 'scope-2' } });
    const unsubscribed = () => main.written.filter(request => request.method === 'scopes.unsubscribe').map(request => request.params.scope_id);
    // Navigations that load no other page let none go.
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: false, isSameDocument: false });
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: true });
    await settledAll();
    expect(unsubscribed()).toEqual(['scope-2']);
    loadedAgain(shell);
    await settledAll();
    expect(unsubscribed()).toEqual(['scope-2', 'scope-1', 'scope-3']);
    // Let go once: the new page's scopes are its own.
    await shell.invoke('engine-call', { method: 'scopes.subscribe', params: { view: 'timeline', settings: { kind: 'parade' } } });
    shell.window.webContents.emit('render-process-gone');
    shell.window.webContents.emit('render-process-gone');
    await settledAll();
    expect(unsubscribed()).toEqual(['scope-2', 'scope-1', 'scope-3', 'scope-4']);
  });

  it('ends a Live Preview that a page left on as it is loaded again or gone', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const ended = () => main.written.filter(request => request.method === 'viewer.preview' && request.params?.on === false).length;
    const preview = { method: 'viewer.preview', params: { grade: { level: 'clip', timeline: 't1', clip: 'c1' }, node: 'n1', lut: 'Film/Look.cube' } };
    // A page that previewed nothing leaves nothing to end.
    loadedAgain(shell);
    await settledAll();
    expect(ended()).toBe(0);
    await shell.invoke('engine-call', preview);
    // Navigations that load no other page end none.
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: false, isSameDocument: false });
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: true });
    await settledAll();
    expect(ended()).toBe(0);
    loadedAgain(shell);
    await settledAll();
    expect(ended()).toBe(1);
    // Ended once: the new page's previews are its own.
    loadedAgain(shell);
    await settledAll();
    expect(ended()).toBe(1);
    // A page that crashed is the same.
    await shell.invoke('engine-call', preview);
    shell.window.webContents.emit('render-process-gone', {}, { reason: 'crashed' });
    shell.window.webContents.emit('render-process-gone', {}, { reason: 'crashed' });
    await settledAll();
    expect(ended()).toBe(2);
  });

  it('turns off a Fusion view that a page left on as it is loaded again or gone', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const ended = () => main.written.filter(request => request.method === 'viewer.fusion' && request.params?.clip === null).length;
    const view = { method: 'viewer.fusion', params: { clip: 'c1', node: 'n4' } };
    // A page that looked at no node leaves nothing to turn off.
    loadedAgain(shell);
    await settledAll();
    expect(ended()).toBe(0);
    await shell.invoke('engine-call', view);
    // Navigations that load no other page turn nothing off.
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: false, isSameDocument: false });
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: true });
    await settledAll();
    expect(ended()).toBe(0);
    loadedAgain(shell);
    await settledAll();
    expect(ended()).toBe(1);
    // Turned off once; and a view that the page turned off itself is not turned off again.
    loadedAgain(shell);
    await settledAll();
    expect(ended()).toBe(1);
    await shell.invoke('engine-call', view);
    await shell.invoke('engine-call', { method: 'viewer.fusion', params: { clip: null } });
    expect(ended()).toBe(2);
    loadedAgain(shell);
    await settledAll();
    expect(ended()).toBe(2);
    // A page that crashed with the view on is the same as one loaded again.
    await shell.invoke('engine-call', view);
    shell.window.webContents.emit('render-process-gone', {}, { reason: 'crashed' });
    shell.window.webContents.emit('render-process-gone', {}, { reason: 'crashed' });
    await settledAll();
    expect(ended()).toBe(3);
  });

  it('closes the window of the scopes as the main window is put away in the tray', async () => {
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python });
    const set = { set_up: true, domain: 'feishu', app_id: 'cli_a1b2c3d4', console: 'https://open.feishu.cn/app', paired: true, running: false, state: null, code: null, error: null };
    shell.setup.answer = (args) => (args.includes('--status')
      ? { out: `${JSON.stringify(set)}\n`, code: 0 }
      : { out: `${JSON.stringify({ writable: true })}\n`, code: 0 });
    await openIn(shell);
    const [main] = connections(shell);
    shell.engines.servers.get(main.address)!.answers.set('scopes.subscribe', () => ({ result: { scope_id: 'scope-1' } }));
    await shell.invoke('engine-scopes-window', { open: true, loaded: true });
    const scopes = shell.windows.at(-1);
    await shell.handlers.get('clavilux-scopes:call')!({ sender: scopes.webContents, senderFrame: scopes.webContents.mainFrame },
      { method: 'scopes.subscribe', params: { view: 'timeline', settings: { kind: 'waveform' } } });
    await shell.invoke('feishu-start');
    shell.window.emit('close', { preventDefault: vi.fn() });
    expect(shell.window.hide).toHaveBeenCalledOnce();
    // Over nothing, it would measure for no one.
    expect(scopes.close).toHaveBeenCalledOnce();
    await settledAll();
    expect(main.written.filter(request => request.method === 'scopes.unsubscribe').map(request => request.params.scope_id)).toEqual(['scope-1']);
    expect(told(shell).filter(event => event.kind === 'scopes-window')).toEqual([{ kind: 'scopes-window', open: false, session: 1 }]);
  });

  it('lets go a scope that the window of the scopes subscribed as it was closed or loaded again', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('scopes.subscribe', () => 'hold');
    const unsubscribed = () => main.written.filter(request => request.method === 'scopes.unsubscribe').map(request => request.params.scope_id);
    const asker = (window: any) => (name: string, ...args: unknown[]) => shell.handlers.get(`clavilux-scopes:${name}`)!(
      { sender: window.webContents, senderFrame: window.webContents.mainFrame }, ...args);
    const subscribe = { method: 'scopes.subscribe', params: { view: 'timeline', settings: { kind: 'waveform' } } };
    // Closed while it subscribes: the scope it gets is let go at once, and is not one of the next window.
    await shell.invoke('engine-scopes-window', { open: true, loaded: true });
    const first = shell.windows.at(-1);
    const asked = asker(first)('call', subscribe);
    await settledAll();
    await asker(first)('close');
    server.answerHeld('scopes.subscribe', { result: { scope_id: 'scope-1' } });
    await asked;
    await settledAll();
    expect(unsubscribed()).toEqual(['scope-1']);
    await shell.invoke('engine-scopes-window', { open: true, loaded: true });
    const second = shell.windows.at(-1);
    expect(await asker(second)('call', { method: 'scopes.set', params: { scope_id: 'scope-1', settings: {} } })).toMatchObject({ ok: false });
    // Loaded again while it subscribes: the same.
    const again = asker(second)('call', subscribe);
    await settledAll();
    second.webContents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false });
    server.answerHeld('scopes.subscribe', { result: { scope_id: 'scope-2' } });
    await again;
    await settledAll();
    expect(unsubscribed()).toEqual(['scope-1', 'scope-2']);
    // The scope of the window that is there, asked and answered, is its own.
    const kept = asker(second)('call', subscribe);
    await settledAll();
    server.answerHeld('scopes.subscribe', { result: { scope_id: 'scope-3' } });
    expect(await kept).toEqual({ ok: true, result: { scope_id: 'scope-3' } });
    await settledAll();
    expect(unsubscribed()).toEqual(['scope-1', 'scope-2']);
    await asker(second)('close');
    await settledAll();
    expect(unsubscribed()).toEqual(['scope-1', 'scope-2', 'scope-3']);
  });

  it('opens the floating scopes in a window of their own, which reaches the engine for its own scopes alone and gets their pictures alone', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    let made = 0;
    server.answers.set('scopes.subscribe', () => ({ result: { scope_id: `scope-${++made}` } }));
    // The page's own scope, docked.
    await shell.invoke('engine-call', { method: 'scopes.subscribe', params: { view: 'timeline', settings: { kind: 'parade' } } });
    const before = shell.windows.length;
    expect(await shell.invoke('engine-scopes-window', { open: true, loaded: true, language: 'ja', bounds: { x: 10, y: 20, width: 700, height: 400 } }))
      .toEqual({ open: true });
    const scopes = shell.windows[before];
    expect(shell.windows).toHaveLength(before + 1);
    expect(scopes.options).toMatchObject({
      parent: shell.window, x: 10, y: 20, width: 700, height: 400, minWidth: 240, minHeight: 180, show: false,
      webPreferences: { preload: path.resolve(path.dirname(mainPath), 'scopes-preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true },
    });
    expect(scopes.loadFile).toHaveBeenCalledWith(path.resolve(path.dirname(mainPath), '../dist/scopes.html'));
    expect(scopes.webContents.setWindowOpenHandler).toHaveBeenCalled();
    // Asked again, it is told what it measures, and no other is made.
    await shell.invoke('engine-scopes-window', { open: true, loaded: false, language: 'zh-CN' });
    expect(shell.windows).toHaveLength(before + 1);
    expect(shell.sent.filter(([channel]) => channel === 'clavilux-scopes:context').at(-1)![1])
      .toEqual({ session: 1, loaded: false, language: 'zh-CN', theme: { base: 'moonveil', colors: {} } });
    const as = (name: string, ...args: unknown[]) => shell.handlers.get(`clavilux-scopes:${name}`)!(
      { sender: scopes.webContents, senderFrame: scopes.webContents.mainFrame }, ...args);
    expect(await as('context')).toEqual({ session: 1, loaded: false, language: 'zh-CN', theme: { base: 'moonveil', colors: {} } });
    // The main window, or a frame of another page, is not the window of the scopes.
    expect(() => shell.handlers.get('clavilux-scopes:context')!(shell.event)).toThrow('not the window of the scopes');
    expect(() => shell.handlers.get('clavilux-scopes:context')!({ sender: scopes.webContents, senderFrame: { url: 'file:///elsewhere/scopes.html' } }))
      .toThrow('not the window of the scopes');
    // Its own scopes: subscribed, set and let go; nothing else of the engine, and none of the page's.
    expect(await as('call', { method: 'scopes.subscribe', params: { view: 'timeline', settings: { kind: 'waveform' } } }))
      .toEqual({ ok: true, result: { scope_id: 'scope-2' } });
    expect(main.written.at(-1)).toMatchObject({ method: 'scopes.subscribe', params: { view: 'timeline', settings: { kind: 'waveform' } } });
    for (const method of ['transaction.apply', 'view.sample', 'project.get', 'scopes.statistics', 7]) {
      await expect(as('call', { method, params: {} })).rejects.toThrow('may call');
    }
    await expect(as('call', { method: 'scopes.set', params: [1] })).rejects.toThrow('is an object');
    expect(await as('call', { method: 'scopes.unsubscribe', params: { scope_id: 'scope-1' } })).toMatchObject({ ok: false });
    expect(await as('call', { method: 'scopes.set', params: { scope_id: 'scope-1', settings: {} } })).toMatchObject({ ok: false });
    // The pictures of its scope go to it alone; those of the page's to the page.
    shell.sent.length = 0;
    server.notify('scopes.frame', { scope_id: 'scope-2', width: 2, height: 2, picture: 'AAAA' });
    server.notify('scopes.frame', { scope_id: 'scope-1', width: 2, height: 2, picture: 'BBBB' });
    await settledAll();
    expect(shell.sent.filter(([channel]) => channel === 'clavilux-scopes:event').map(([, value]) => (value as any).params.scope_id)).toEqual(['scope-2']);
    expect(told(shell).filter(event => event.method === 'scopes.frame').map(event => event.params.scope_id)).toEqual(['scope-1']);
    // Closed by itself: its scopes let go, the page's kept, and the page told.
    await as('close');
    await settledAll();
    const unsubscribed = () => main.written.filter(request => request.method === 'scopes.unsubscribe').map(request => request.params.scope_id);
    expect(unsubscribed()).toEqual(['scope-2']);
    expect(told(shell).filter(event => event.kind === 'scopes-window')).toEqual([{ kind: 'scopes-window', open: false, session: 1 }]);
    // Opened again and closed by the page; and closed as the page is loaded again.
    await shell.invoke('engine-scopes-window', { open: true, loaded: true, language: 'en', bounds: { x: 1, y: 1, width: 10, height: 10 } });
    const again = shell.windows.at(-1);
    expect(again.options).not.toHaveProperty('x');
    expect(again.options).toMatchObject({ width: 640, height: 420 });
    expect(await shell.invoke('engine-scopes-window', { open: false })).toEqual({ open: false });
    expect(again.close).toHaveBeenCalledOnce();
    await shell.invoke('engine-scopes-window', { open: true });
    const third = shell.windows.at(-1);
    loadedAgain(shell);
    expect(third.close).toHaveBeenCalledOnce();
  });

  it('lets the page call the methods that it may, and no other', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-call', { method: 'project.get' })).toMatchObject({ ok: false, error: { code: null } });
    await openIn(shell);
    const [main, view] = connections(shell);
    const allowed = [
      'project.get', 'transaction.apply', 'history.undo', 'history.redo', 'media.make_proxy', 'luts.list', 'view.display', 'view.viewport', 'transport.load', 'transport.play',
      'transport.pause', 'transport.seek', 'transport.step', 'transport.state', 'transport.proxies',
      'timeline.duration', 'media.thumbnail', 'media.waveform', 'scopes.statistics', 'scopes.subscribe', 'scopes.set', 'scopes.unsubscribe',
      'view.sample', 'view.pointer', 'window.bind', 'window.input', 'window.unbind',
      // What the pointer does over the viewer, which the page tells the view on macOS.
      'view.input',
      // The motion path that the Edit page draws in the timeline viewer (phase 4, T6).
      'view.overlay',
      // The Gallery and the comparisons of the viewer (T26, T27).
      'viewer.wipe', 'viewer.split', 'still.grab', 'still.get', 'still.apply', 'still.label', 'still.delete', 'still.move',
      'gallery.list', 'gallery.thumbnail', 'gallery.album.create', 'gallery.album.rename', 'gallery.album.delete', 'grade.append_node',
      // Highlight, Bypass Color and the graded thumbnails of the Color page (T21, T13d).
      'viewer.highlight', 'viewer.bypass', 'timeline.thumbnail',
      // Window presets (T23).
      'window_presets.list', 'window_presets.save', 'window_presets.update', 'window_presets.delete', 'window_presets.apply',
      // The LUT browser's previews and the Color Viewer LUT of the Color page (wave E).
      'luts.preview', 'viewer.preview', 'viewer.lut',
      // The node of a composition that the Fusion page looks at in the timeline viewer (phase 4, T12).
      'viewer.fusion',
      // The Tracker palette and the keys of the Color › Tracker menu (T24).
      'track.start', 'track.stop', 'track.edit',
      // The Stabilize button of the Inspector of the Edit and Cut pages (phase 4, T18b).
      'track.stabilize',
      // The meters and the analyses of sound (phase 3, T9b).
      'audio.standards', 'audio.meters', 'audio.loudness', 'audio.analyze', 'audio.normalize', 'audio.level_match', 'audio.level_profile', 'audio.cancel',
      'audio.eq_response', 'audio.dynamics_curve', 'audio.fx_meters', 'audio.soft_clip_curve', 'audio.noise_learn',
      'audio_presets.list', 'audio_presets.save', 'audio_presets.update', 'audio_presets.delete',
      // The recording of automation (T16), and the rest of it (T16b).
      'automation.record', 'automation.touch', 'automation.punch', 'automation.punch_out',
      'automation.all_read', 'automation.join', 'automation.fill', 'automation.copy', 'clips.copy',
      // Refresh Media Info of the media pool, which reads again the files that the project names.
      'media.refresh',
      // What the EXIF of the file of a still says, for the File tab of the Photo page.
      'media.metadata',
      // The photo that the timeline monitor shows, and the thumbnails of photos, for the Photo page.
      'viewer.photo', 'photo.thumbnail',
      // The presets of the Photo page, named by their ids, and thumbnails of a photo with them (P7).
      'photo_presets.list', 'photo_presets.save', 'photo_presets.duplicate', 'photo_presets.rename', 'photo_presets.delete',
      'photo_presets.apply', 'photo.preset_thumbnails',
      // The preview of HDR Vivid, for its panel of the Deliver page: a timeline and a frame, and no file.
      'render.hdr.preview',
    ];
    for (const method of allowed) {
      const params = method === 'transaction.apply' ? { ops: [{ op: 'remove_clip', timeline: 't1', id: 'c1' }] }
        // The preview of HDR Vivid takes only what the method takes: a timeline and a frame, and no monitor.
        : method === 'render.hdr.preview' ? { timeline: 't1', frame: 3 } : { frame: 3, monitor: 'source' };
      expect(await shell.invoke('engine-call', { method, params })).toEqual({ ok: true, result: {} });
      const io = ['transport.load', 'media.thumbnail', 'media.waveform', 'media.refresh', 'timeline.thumbnail',
        'photo.thumbnail', 'luts.preview', 'render.hdr.preview', 'render.hdr.preview.cancel', 'ai.verify'].includes(method);
      const wire = io ? connections(shell)[2] : method === 'scopes.statistics' || method === 'view.input' ? view : main;
      expect(wire.written.at(-1)).toMatchObject({ method, params });
      if (io) expect(main.methods()).not.toContain(method);
    }
    const sent = connections(shell).map(wire => wire.written.length);
    for (const method of ['render.start', 'render.files', 'view.attach', 'view.detach', 'media.import', 'still.import', 'still.export', 'grade.export_lut',
      'photo_presets.import', 'photo_presets.export', 'hello', 'project.changed', 'transport', '', 7, undefined, 'constructor']) {
      await expect(shell.invoke('engine-call', { method, params: {} })).rejects.toThrow('no method of the engine');
    }
    for (const params of [[1], 'ops', 3]) {
      await expect(shell.invoke('engine-call', { method: 'transaction.apply', params })).rejects.toThrow('is an object');
    }
    expect(connections(shell).map(wire => wire.written.length)).toEqual(sent);
    // What the engine refuses comes to the page whole, with its code and data.
    shell.engines.servers.get(main.address)!.answers.set('transaction.apply', () => ({
      error: { code: -32001, message: 'the clip covers frames that clip c1 covers', data: { reason: 'overlap', with: 'c1', index: 0 } },
    }));
    expect(await shell.invoke('engine-call', { method: 'transaction.apply', params: { ops: [] } })).toEqual({
      ok: false, error: { code: -32001, message: 'the clip covers frames that clip c1 covers', data: { reason: 'overlap', with: 'c1', index: 0 } },
    });
  });

  it('measures through the view connection while gesture transactions use the main connection', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main, view] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('scopes.statistics', () => 'hold');
    const measuring = shell.invoke('engine-call', { method: 'scopes.statistics', params: { timeline: 't1', frame: 0, bins: 1024 } });
    await settledAll();
    expect(view.written.at(-1)).toMatchObject({ method: 'scopes.statistics' });
    expect(main.methods()).not.toContain('scopes.statistics');
    const params = { revision: 0, gesture: { id: 'match-1' }, ops: [{ op: 'set_node', grade: { level: 'clip', timeline: 't1', clip: 'c1' }, id: 'n1', label: '' }] };
    expect(await shell.invoke('engine-call', { method: 'transaction.apply', params })).toEqual({ ok: true, result: {} });
    expect(main.written.at(-1)).toMatchObject({ method: 'transaction.apply', params });
    expect(server.held).toHaveLength(1);
    server.answerHeld('scopes.statistics', { result: { frame: 0 } });
    expect(await measuring).toEqual({ ok: true, result: { frame: 0 } });
    // A pending measurement belongs to this engine, and is rejected when a new project opens.
    const interrupted = shell.invoke('engine-call', { method: 'scopes.statistics', params: { timeline: 't1', frame: 1 } });
    await settledAll();
    await openIn(shell, '/next-film');
    expect(await interrupted).toMatchObject({ ok: false });
    expect(view.destroyed).toBe(true);
    const [, freshView] = connections(shell).slice(-2);
    expect(await shell.invoke('engine-call', { method: 'scopes.statistics', params: { timeline: 't1', frame: 2 } })).toEqual({ ok: true, result: {} });
    expect(freshView.written.at(-1)).toMatchObject({ method: 'scopes.statistics', params: { timeline: 't1', frame: 2 } });
  });

  it('refuses a late old-session edit or measurement before touching either new-engine connection', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const old = told(shell).filter(each => each.kind === 'opened').at(-1)!.session;
    await openIn(shell, '/next-film');
    const fresh = told(shell).filter(each => each.kind === 'opened').at(-1)!.session;
    const [main, view] = connections(shell).slice(-2);
    for (const [method, params, connection] of [
      ['transaction.apply', { revision: 0, ops: [{ op: 'set_node', grade: { level: 'clip', timeline: 't1', clip: 'c1' }, id: 'n1', label: '' }] }, main],
      ['scopes.statistics', { view: 'timeline' }, view],
      ['window.bind', { monitor: 'timeline', revision: 0, timeline: 't1', target: { level: 'clip', timeline: 't1', clip: 'c1' }, clip: 'c1', node: 'n1', selected: 'w1', visible: true, outline: true, tool: 'window' }, main],
      ['window.input', { binding: 1, kind: 'down', event: 2 }, main],
      ['window.unbind', { binding: 1 }, main],
      ['view.pointer', { monitor: 'timeline', on: false }, main],
    ] as const) {
      const before = main.written.length + view.written.length;
      expect(await shell.invoke('engine-call', { method, params, expectedSession: old })).toMatchObject({ ok: false });
      expect(main.written.length + view.written.length).toBe(before);
      expect(await shell.invoke('engine-call', { method, params, expectedSession: fresh })).toMatchObject({ ok: true });
      expect(connection.written.at(-1)).toMatchObject({ method, params });
      expect(connection.written.at(-1)!.params).not.toHaveProperty('expectedSession');
    }
  });

  it('lets a comparison of the viewer name a still by its id, never a file', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const named = { on: true, reference: { kind: 'still', still: 's3' } };
    expect(await shell.invoke('engine-call', { method: 'viewer.wipe', params: named })).toEqual({ ok: true, result: {} });
    expect(main.written.at(-1)).toMatchObject({ method: 'viewer.wipe', params: named });
    const split = { items: [{ kind: 'current' }, { kind: 'still', still: 'ps1' }, { kind: 'clip', clip: 'c2' }] };
    expect(await shell.invoke('engine-call', { method: 'viewer.split', params: split })).toEqual({ ok: true, result: {} });
    const sent = main.written.length;
    for (const [method, params] of [
      ['viewer.wipe', { reference: { kind: 'still', path: 'C:\\secret.png' } }],
      ['viewer.wipe', { reference: { kind: 'still', still: 's1', path: 'C:\\secret.png' } }],
      ['viewer.split', { items: [{ kind: 'current' }, { kind: 'still', path: 'C:\\secret.exr' }] }],
    ] as const) {
      await expect(shell.invoke('engine-call', { method, params })).rejects.toThrow('by its id, not a file');
    }
    expect(main.written.length).toBe(sent);
  });

  it('imports stills only from pictures chosen in the dialog, and exports them where Save As says, by the name typed there', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-still-import', { language: 'en' })).toMatchObject({ ok: false });
    expect(await shell.invoke('engine-still-export', { language: 'en', stills: ['s1'] })).toMatchObject({ ok: false });
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('still.import', params => ({ result: { added: params.paths.map((_: string, at: number) => ({ id: `s${at + 1}` })) } }));
    server.answers.set('still.export', () => ({ result: { written: [] } }));
    const chosen = [path.resolve('/looks/day.png'), path.resolve('/looks/night.exr')];
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [...chosen, 'relative.png'] });
    // Whatever paths the page names are no part of it.
    expect(await shell.invoke('engine-still-import', { language: 'zh-CN', album: 'a2', paths: ['C:\\secret.png'] }))
      .toEqual({ ok: true, result: { added: [{ id: 's1' }, { id: 's2' }] } });
    expect(connections(shell)[2].written.at(-1)).toMatchObject({ method: 'still.import', params: { paths: chosen, album: 'a2' } });
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options.title).toBe('导入静帧');
    expect(options.properties).toEqual(['openFile', 'multiSelections']);
    expect(options.filters[0].extensions).toEqual(['png', 'tif', 'tiff', 'exr']);
    // Nothing chosen is nothing imported; an album is named by its id.
    const asked = connections(shell)[2].written.length;
    expect(await shell.invoke('engine-still-import', { language: 'en' })).toEqual({ ok: true, result: null });
    expect(connections(shell)[2].written.length).toBe(asked);
    for (const album of ['', 3, {}]) await expect(shell.invoke('engine-still-import', { album })).rejects.toThrow('Name an album by its id.');
    // Export: the folder and the name that Save As gave, the name the prefix of each file; nothing there is replaced.
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: path.resolve('/out/Show.png') });
    expect(await shell.invoke('engine-still-export', { language: 'ja', stills: ['s1', 'ps2'], dir: 'C:\\elsewhere' })).toEqual({ ok: true, result: { written: [] } });
    expect(connections(shell)[2].written.at(-1)).toMatchObject({ method: 'still.export', params: { stills: ['s1', 'ps2'], dir: path.resolve('/out'), prefix: 'Show' } });
    expect(connections(shell)[2].written.at(-1)!.params.replace).toBeUndefined();
    expect(shell.dialog.showSaveDialog.mock.calls.at(-1)![1].title).toBe('スチルを書き出す');
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: true, filePath: '' });
    const before = connections(shell)[2].written.length;
    expect(await shell.invoke('engine-still-export', { language: 'en', stills: ['s1'] })).toEqual({ ok: true, result: null });
    expect(connections(shell)[2].written.length).toBe(before);
    for (const stills of [undefined, [], [''], [3], 's1']) {
      await expect(shell.invoke('engine-still-export', { stills })).rejects.toThrow('Name the stills to export by their ids.');
    }
  });

  it('imports presets of the Photo page only from a file chosen in the dialog, and exports them where Save As says', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-photo-presets-import', { language: 'en' })).toMatchObject({ ok: false });
    expect(await shell.invoke('engine-photo-presets-export', { language: 'en', presets: ['pp1'] })).toMatchObject({ ok: false });
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('photo_presets.import', () => ({ result: { imported: [{ id: 'pp2', name: 'Warm', builtin: false, category: 'user', look: {} }] } }));
    server.answers.set('photo_presets.export', params => ({ result: { path: params.path, presets: params.presets.length } }));
    const chosen = path.resolve('/looks/presets.json');
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: ['relative.json', chosen] });
    // Whatever path the page names is no part of it.
    expect(await shell.invoke('engine-photo-presets-import', { language: 'zh-CN', path: 'C:\\secret.json' }))
      .toMatchObject({ ok: true, result: { imported: [{ id: 'pp2' }] } });
    expect(main.written.at(-1)).toMatchObject({ method: 'photo_presets.import', params: { path: chosen } });
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options.title).toBe('导入预设');
    expect(options.properties).toEqual(['openFile']);
    expect(options.filters[0].extensions).toEqual(['json']);
    const asked = main.written.length;
    expect(await shell.invoke('engine-photo-presets-import', { language: 'en' })).toEqual({ ok: true, result: null });
    expect(main.written.length).toBe(asked);
    // Export: where Save As says, which asked before a file is replaced.
    const file = path.resolve('/out/Mine.json');
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: file });
    expect(await shell.invoke('engine-photo-presets-export', { language: 'ja', presets: ['pp1', 'builtin:film_warm'], name: 'My/Looks', path: 'C:\\x.json' }))
      .toEqual({ ok: true, result: { path: file, presets: 2 } });
    expect(main.written.at(-1)).toMatchObject({ method: 'photo_presets.export', params: { presets: ['pp1', 'builtin:film_warm'], path: file, overwrite: true } });
    const [, saving] = shell.dialog.showSaveDialog.mock.calls.at(-1)!;
    expect(saving.title).toBe('プリセットを書き出す');
    expect(path.basename(saving.defaultPath)).toBe('My_Looks.json');
    expect(saving.properties).toEqual(['showOverwriteConfirmation']);
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: true, filePath: '' });
    const before = main.written.length;
    expect(await shell.invoke('engine-photo-presets-export', { language: 'en', presets: ['pp1'] })).toEqual({ ok: true, result: null });
    expect(main.written.length).toBe(before);
    for (const presets of [undefined, [], [''], [3], 'pp1', Array.from({ length: 201 }, (_, k) => `pp${k}`)]) {
      await expect(shell.invoke('engine-photo-presets-export', { presets })).rejects.toThrow('Name the presets to export by their ids.');
    }
  });

  // --- The Deliver page (plan of phase 5, T11). ---
  it('adds jobs to the render queue only into a folder chosen in the dialog, each what an export may ask and no more', async () => {
    const shell = await shellHarness();
    const job = { options: { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [] }, file: '{timeline}_{resolution}', extension: 'mp4' };
    expect(await shell.invoke('engine-queue-add', { language: 'en', jobs: [job] })).toMatchObject({ ok: false });
    expect(await shell.invoke('engine-deliver-folder', { language: 'en' })).toMatchObject({ ok: false });
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('render.queue.add', params => ({ result: { jobs: params.jobs.map((each: { settings: object }, at: number) => ({ id: `job-${at + 1}`, settings: each.settings })) } }));
    const folder = path.resolve('/exports');
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: ['relative', folder] });
    // Whatever path the page names is no part of it: the folder is the one chosen, and each file is named in it.
    const added = await shell.invoke('engine-queue-add', { language: 'zh-CN', utc_offset: 480, path: 'C:\\secret', jobs: [
      { ...job, replace: true, name: 'Cut', preset: 'YouTube 1080p' },
      { options: { timeline: 't1', video: null, subtitle_tracks: [], path: 'C:\\secret.wav', replace: true, revision: 4 }, file: 'mix', extension: 'wav' },
    ] });
    expect(added).toMatchObject({ ok: true, result: { jobs: [{ id: 'job-1' }, { id: 'job-2' }], folder: { folder: expect.stringMatching(/^folder-\d+$/), path: folder } } });
    expect(main.written.at(-1)).toMatchObject({ method: 'render.queue.add', params: { utc_offset: 480, jobs: [
      { settings: { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], path: path.join(folder, '{timeline}_{resolution}.mp4'), replace: true }, name: 'Cut', preset: 'YouTube 1080p' },
      { settings: { timeline: 't1', video: null, subtitle_tracks: [], path: path.join(folder, 'mix.wav') } },
    ] } });
    // A job replaces a file only where it says so itself, and takes no revision.
    expect(Object.keys(main.written.at(-1)!.params.jobs[1].settings).sort()).toEqual(['path', 'subtitle_tracks', 'timeline', 'video']);
    expect(Object.keys(main.written.at(-1)!.params.jobs[1]).sort()).toEqual(['settings']);
    expectRendererRequest('render.queue.add', main.written.at(-1)!.params);
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options).toMatchObject({ title: '选择渲染到的文件夹', properties: ['openDirectory', 'createDirectory'] });
    // The folder named as the shell named it is asked for no more.
    const dialogs = shell.dialog.showOpenDialog.mock.calls.length;
    expect(await shell.invoke('engine-queue-add', { language: 'en', folder: added.result.folder.folder, jobs: [job] })).toMatchObject({ ok: true, result: { folder: added.result.folder } });
    expect(shell.dialog.showOpenDialog.mock.calls.length).toBe(dialogs);
    expect(main.written.at(-1)!.params).toEqual({ jobs: [{ settings: { ...job.options, path: path.join(folder, '{timeline}_{resolution}.mp4') } }] });
    // A dialog that is cancelled adds nothing; a name that the shell did not give names nothing, and the dialog asks.
    const before = main.written.length;
    expect(await shell.invoke('engine-queue-add', { language: 'en', jobs: [job] })).toEqual({ ok: true, result: null });
    expect(await shell.invoke('engine-queue-add', { language: 'en', folder: 'C:\\secret', jobs: [job] })).toEqual({ ok: true, result: null });
    expect(shell.dialog.showOpenDialog.mock.calls.length).toBe(dialogs + 2);
    expect(main.written.length).toBe(before);
    // What is no job is refused before the dialog opens, and before the engine is asked.
    const long = Array.from({ length: 65 }, () => job);
    for (const wrong of [
      { jobs: [] }, { jobs: 'all' }, { jobs: long }, { jobs: [null] },
      { jobs: [{ ...job, file: 'a/b' }] }, { jobs: [{ ...job, file: '..\\x' }] }, { jobs: [{ ...job, file: '..' }] }, { jobs: [{ ...job, file: ' ' }] },
      { jobs: [{ ...job, file: 'x'.repeat(201) }] }, { jobs: [{ ...job, file: 3 }] },
      { jobs: [{ ...job, extension: 'wav' }] }, { jobs: [{ ...job, extension: 'exe' }] }, { jobs: [{ ...job, extension: undefined }] },
      { jobs: [{ ...job, replace: 'yes' }] }, { jobs: [{ ...job, name: '' }] }, { jobs: [{ ...job, preset: 'p'.repeat(201) }] },
      { jobs: [{ ...job, path: 'C:\\x.mp4' }] }, { jobs: [{ ...job, settings: { path: 'C:\\x.mp4' } }] },
      { jobs: [{ ...job, options: { ...job.options, codec: 'vp9' } }] },
      { jobs: [{ ...job, options: { ...job.options, burn_in: { watermark: { image: 'C:\\secret.png' } } } }] },
      { jobs: [{ ...job, options: { ...job.options, hdr: { light: { max_cll: 0, max_fall: 1 } } } }] },
      { jobs: [job], utc_offset: 900 }, { jobs: [job], utc_offset: 1.5 },
    ]) {
      await expect(shell.invoke('engine-queue-add', { language: 'en', ...wrong }), JSON.stringify(wrong).slice(0, 120)).rejects.toThrow();
    }
    expect(shell.dialog.showOpenDialog.mock.calls.length).toBe(dialogs + 2);
    expect(main.written.length).toBe(before);
    // What the engine refuses is told as it says it.
    const error = { code: -32001, message: 'exists', data: { reason: 'exists', index: 0, path: path.join(folder, 'x.mp4') } };
    server.answers.set('render.queue.add', () => ({ error }));
    expect(await shell.invoke('engine-queue-add', { language: 'en', folder: added.result.folder.folder, jobs: [job] })).toEqual({ ok: false, error });
    // The page asks the engine for none of it by itself.
    for (const method of ['render.queue.add', 'render.queue.change', 'render.presets.import', 'render.presets.export', 'render.files']) {
      await expect(shell.invoke('engine-call', { method, params: {} }), method).rejects.toThrow('no method');
    }
  });

  it('names the folder of the Deliver page to the page, and changes a job of the queue in its own folder or in one so named', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    const folder = path.resolve('/exports');
    const other = path.resolve('/masters');
    server.answers.set('render.queue.list', () => ({ result: { running: false, serial: 4, jobs: [
      { id: 'job-3', kind: 'timeline', name: 'Cut', status: 'queued', settings: { timeline: 't1', codec: 'h264', quality: 'high', path: path.join(folder, 'old.mp4') } },
    ] } }));
    server.answers.set('render.queue.change', params => ({ result: { id: params.job, status: 'queued', ...params } }));
    const change = { options: { timeline: 't1', codec: 'prores', quality: 'high', subtitle_tracks: [], profile: 'hq' }, file: 'master', extension: 'mov', replace: true, preset: 'ProRes Master' };
    // Its name alone: the queue is not read for it.
    expect(await shell.invoke('engine-queue-change', { job: 'job-3', name: 'Final', settings: { path: 'C:\\secret.mp4' }, path: 'C:\\secret.mp4' })).toMatchObject({ ok: true, result: { id: 'job-3', name: 'Final' } });
    expect(main.written.at(-1)).toMatchObject({ method: 'render.queue.change' });
    expect(main.written.at(-1)!.params).toEqual({ job: 'job-3', name: 'Final' });
    // Its settings whole, in the folder that the job has in the queue of the engine.
    const asked = main.written.length;
    expect(await shell.invoke('engine-queue-change', { job: 'job-3', change })).toMatchObject({ ok: true });
    expect(main.written.slice(asked).map(each => each.method)).toEqual(['render.queue.list', 'render.queue.change']);
    expectRendererRequest('render.queue.change', main.written.at(-1)!.params);
    expect(main.written.at(-1)!.params).toEqual({ job: 'job-3', preset: 'ProRes Master', settings: {
      timeline: 't1', codec: 'prores', quality: 'high', subtitle_tracks: [], profile: 'hq', replace: true, path: path.join(folder, 'master.mov'),
    } });
    // In a folder chosen in the dialog, named as the shell named it.
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [other] });
    const chosen = await shell.invoke('engine-deliver-folder', { language: 'ja', path: 'C:\\secret' });
    expect(chosen).toEqual({ ok: true, result: { folder: expect.stringMatching(/^folder-\d+$/), path: other } });
    expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1]).toMatchObject({ title: 'レンダリング先のフォルダーを選択', properties: ['openDirectory', 'createDirectory'] });
    // The same folder chosen again has the same name; a dialog that is cancelled names none.
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [other] });
    expect(await shell.invoke('engine-deliver-folder', { language: 'en' })).toEqual(chosen);
    expect(await shell.invoke('engine-deliver-folder', { language: 'en' })).toEqual({ ok: true, result: null });
    const listed = main.written.filter(each => each.method === 'render.queue.list').length;
    await shell.invoke('engine-queue-change', { job: 'job-3', folder: chosen.result.folder, change });
    expect(main.written.filter(each => each.method === 'render.queue.list').length).toBe(listed);
    expect(main.written.at(-1)!.params.settings.path).toBe(path.join(other, 'master.mov'));
    // A folder that the shell did not name is not taken: the job stays where it is.
    await shell.invoke('engine-queue-change', { job: 'job-3', folder: 'C:\\secret', change });
    expect(main.written.at(-1)!.params.settings.path).toBe(path.join(folder, 'master.mov'));
    // A job that the queue does not hold, and what names none.
    expect(await shell.invoke('engine-queue-change', { job: 'job-9', change })).toMatchObject({ ok: false, error: { code: -32602, data: { reason: 'missing', job: 'job-9' } } });
    for (const job of ['', 'job-', 'render-1', 3, undefined]) await expect(shell.invoke('engine-queue-change', { job, name: 'x' }), String(job)).rejects.toThrow('Name the job');
    await expect(shell.invoke('engine-queue-change', { job: 'job-3', name: '' })).rejects.toThrow();
    await expect(shell.invoke('engine-queue-change', { job: 'job-3', change: { ...change, file: 'a\\b' } })).rejects.toThrow();
  });

  it('shows the file of a job of the queue in its folder, by the id of the job alone', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-queue-reveal', { job: 'job-1' })).toBe(false);
    await openIn(shell);
    const [main] = connections(shell);
    const film = path.resolve('/exports/Cut_1920x1080.mp4');
    const waits = path.resolve('/exports/{timeline}.mp4');
    const photos = path.resolve('/exports/photos');
    shell.absent.add(waits);
    shell.engines.servers.get(main.address)!.answers.set('render.queue.list', () => ({ result: { running: false, serial: 2, jobs: [
      { id: 'job-1', kind: 'timeline', status: 'done', output: film, result: { path: film } },
      { id: 'job-2', kind: 'timeline', status: 'queued', output: waits },
      { id: 'job-3', kind: 'photos', status: 'done', output: photos },
      { id: 'job-4', kind: 'timeline', status: 'failed', output: 'relative.mp4' },
    ] } }));
    expect(await shell.invoke('engine-queue-reveal', { job: 'job-1', path: 'C:\\secret' })).toBe(true);
    expect(shell.system.showItemInFolder).toHaveBeenLastCalledWith(film);
    // The folder of an export of photos is opened.
    expect(await shell.invoke('engine-queue-reveal', { job: 'job-3' })).toBe(true);
    expect(shell.system.openPath).toHaveBeenLastCalledWith(photos);
    // A job of clips writes a film of each clip into a folder, which is its output: the folder is opened, and no film is picked out.
    const rushes = path.resolve('/exports/rushes');
    const gone = path.resolve('/exports/gone');
    const kept = path.resolve('/exports/kept/Cut_c1_001.mov');
    shell.absent.add(gone);
    shell.engines.servers.get(main.address)!.answers.set('render.queue.list', () => ({ result: { running: false, serial: 3, jobs: [
      { id: 'job-5', kind: 'timeline', status: 'done', settings: { mode: 'clips' }, output: rushes, result: { written: [path.join(rushes, 'Cut_c1_001.mov')] } },
      // Where the folder that it says is not there, the folder of a film that it wrote.
      { id: 'job-6', kind: 'timeline', status: 'cancelled', settings: { mode: 'clips' }, output: gone, result: { written: [kept] } },
      { id: 'job-7', kind: 'timeline', status: 'queued', settings: { mode: 'clips' }, output: gone },
      { id: 'job-1', kind: 'timeline', status: 'done', output: film, result: { path: film } },
      { id: 'job-2', kind: 'timeline', status: 'queued', output: waits },
      { id: 'job-4', kind: 'timeline', status: 'failed', output: 'relative.mp4' },
    ] } }));
    const picked = shell.system.showItemInFolder.mock.calls.length;
    expect(await shell.invoke('engine-queue-reveal', { job: 'job-5' })).toBe(true);
    expect(shell.system.openPath).toHaveBeenLastCalledWith(rushes);
    expect(await shell.invoke('engine-queue-reveal', { job: 'job-6' })).toBe(true);
    expect(shell.system.openPath).toHaveBeenLastCalledWith(path.dirname(kept));
    expect(await shell.invoke('engine-queue-reveal', { job: 'job-7' })).toBe(false);
    expect(shell.system.showItemInFolder.mock.calls.length).toBe(picked);
    // A file that is not there, a path that is not whole, a job that the queue does not hold, and what names none.
    const shown = shell.system.showItemInFolder.mock.calls.length;
    for (const asked of [{ job: 'job-2' }, { job: 'job-4' }, { job: 'job-9' }, { job: film }, { path: film }, {}, null]) expect(await shell.invoke('engine-queue-reveal', asked)).toBe(false);
    expect(shell.system.showItemInFolder.mock.calls.length).toBe(shown);
  });

  it('opens for a job of the queue only a folder, and never a file that the queue names in its place, which the system would run', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    // By the first two paths a file is there, and no folder, though the `fs` of Electron takes the second, an archive, for one. By
    // the next three Node finds a folder, and Windows something else: it leaves out the dots and blanks at the end of a name. The
    // last two are links, to the archive and to a folder of such a name.
    const script = path.resolve('/exports/Holiday.cmd');
    const archive = path.resolve('/exports/Holiday.asar');
    const links = [path.resolve('/exports/first'), path.resolve('/exports/second')];
    shell.plainFiles.add(script).add(archive);
    shell.leads.set(links[0], archive).set(links[1], `${script}.`);
    const outputs = [script, archive, `${script}.`, `${script} `, path.join(path.resolve('/exports/trip.'), 'Holiday.cmd'), ...links];
    shell.engines.servers.get(main.address)!.answers.set('render.queue.list', () => ({ result: { running: false, serial: 1, jobs: outputs.flatMap((output, at) => [
      { id: `clips-${at}`, kind: 'timeline', status: 'cancelled', settings: { mode: 'clips' }, output, result: { written: [path.join(output, 'Cut_c1_001.mov')] } },
      { id: `photos-${at}`, kind: 'photos', status: 'cancelled', settings: {}, output },
      { id: `done-${at}`, kind: 'photos', status: 'done', settings: {}, output, result: { path: output } },
    ]) } }));
    for (const [at, output] of outputs.entries()) {
      shell.system.showItemInFolder.mockClear();
      // Of clips nothing is shown; of photos what is there is shown where it lies.
      expect(await shell.invoke('engine-queue-reveal', { job: `clips-${at}` }), output).toBe(false);
      expect(shell.system.showItemInFolder, output).not.toHaveBeenCalled();
      expect(await shell.invoke('engine-queue-reveal', { job: `photos-${at}` }), output).toBe(true);
      expect(await shell.invoke('engine-queue-reveal', { job: `done-${at}` }), output).toBe(true);
      expect(shell.system.showItemInFolder.mock.calls, output).toEqual([[output], [output]]);
    }
    expect(shell.system.openPath).not.toHaveBeenCalled();
  });

  it('opens for a job of the queue the folder that a link leads to, and never the link, which may be a file to the system', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const link = path.resolve('/exports/Holiday.py');
    const folder = path.resolve('/films/Holiday');
    shell.leads.set(link, folder);
    shell.engines.servers.get(main.address)!.answers.set('render.queue.list', () => ({ result: { running: false, serial: 1, jobs: [
      { id: 'job-1', kind: 'timeline', status: 'done', settings: { mode: 'clips' }, output: link },
      { id: 'job-2', kind: 'timeline', status: 'cancelled', settings: { mode: 'clips' }, result: { written: [path.join(link, 'Cut_c1_001.mov')] } },
      { id: 'job-3', kind: 'photos', status: 'cancelled', settings: {}, output: link },
      { id: 'job-4', kind: 'photos', status: 'done', settings: {}, output: link, result: { path: link } },
    ] } }));
    for (const job of ['job-1', 'job-2', 'job-3', 'job-4']) expect(await shell.invoke('engine-queue-reveal', { job }), job).toBe(true);
    expect(shell.system.openPath.mock.calls).toEqual([[folder], [folder], [folder], [folder]]);
    expect(shell.system.showItemInFolder).not.toHaveBeenCalled();
  });

  it('on macOS opens for a job of the queue no package, which the Finder opens as a file, and shows one where it lies', async () => {
    const shell = await shellHarness(undefined, {}, { platform: 'darwin' });
    shell.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
    await openIn(shell);
    const [main] = connections(shell);
    // Applications by their extension, of either case, and one by what it holds, which has none; a library of Photos; and a
    // link that leads to an application. Each of them is a folder on the disk.
    const packages = ['Holiday.app', 'Holiday.APP', 'Holiday', 'Mine.photoslibrary', 'Renders'].map(name => path.resolve('/exports', name));
    shell.leads.set(packages[4], path.resolve('/Applications/Calculator.app'));
    // A folder whose name has a dot and that holds no bundle is no package: it is opened, as on Windows.
    const dated = path.resolve('/exports/Holiday 2026.12.06');
    shell.gone.add(path.join(dated, 'Contents', 'Info.plist'));
    shell.engines.servers.get(main.address)!.answers.set('render.queue.list', () => ({ result: { running: false, serial: 1, jobs: [...packages, dated].flatMap((output, at) => [
      { id: `clips-${at}`, kind: 'timeline', status: 'done', settings: { mode: 'clips' }, output },
      { id: `photos-${at}`, kind: 'photos', status: 'done', settings: {}, output, result: { path: output } },
    ]) } }));
    for (const [at, output] of packages.entries()) {
      shell.system.showItemInFolder.mockClear();
      // Of clips nothing is shown, as where a file stands in their place; of photos the package is shown where it lies.
      expect(await shell.invoke('engine-queue-reveal', { job: `clips-${at}` }), output).toBe(false);
      expect(await shell.invoke('engine-queue-reveal', { job: `photos-${at}` }), output).toBe(true);
      expect(shell.system.showItemInFolder.mock.calls, output).toEqual([[output]]);
    }
    expect(shell.system.openPath).not.toHaveBeenCalled();
    for (const job of [`clips-${packages.length}`, `photos-${packages.length}`]) expect(await shell.invoke('engine-queue-reveal', { job }), job).toBe(true);
    expect(shell.system.openPath.mock.calls).toEqual([[dated], [dated]]);
  });

  it('imports render presets only from a file chosen in the dialog, and exports them where Save As says', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-render-presets-import', { language: 'en' })).toMatchObject({ ok: false });
    expect(await shell.invoke('engine-render-presets-export', { language: 'en', presets: ['Mine'] })).toMatchObject({ ok: false });
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('render.presets.import', () => ({ result: { imported: [{ id: 'Mine (2)', name: 'Mine (2)' }] } }));
    server.answers.set('render.presets.export', params => ({ result: { path: params.path, presets: params.presets.length } }));
    const chosen = path.resolve('/presets/mine.json');
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: ['relative.json', chosen] });
    expect(await shell.invoke('engine-render-presets-import', { language: 'zh-CN', path: 'C:\\secret.json' })).toMatchObject({ ok: true, result: { imported: [{ id: 'Mine (2)' }] } });
    expect(main.written.at(-1)).toMatchObject({ method: 'render.presets.import', params: { path: chosen } });
    expectRendererRequest('render.presets.import', main.written.at(-1)!.params);
    expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1]).toMatchObject({ title: '导入预设', properties: ['openFile'] });
    const asked = main.written.length;
    expect(await shell.invoke('engine-render-presets-import', { language: 'en' })).toEqual({ ok: true, result: null });
    expect(main.written.length).toBe(asked);
    const file = path.resolve('/out/Mine.json');
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: file });
    expect(await shell.invoke('engine-render-presets-export', { language: 'ja', presets: ['builtin:youtube_1080p', 'Mine'], name: 'My/Presets', path: 'C:\\x.json' }))
      .toEqual({ ok: true, result: { path: file, presets: 2 } });
    expect(main.written.at(-1)).toMatchObject({ method: 'render.presets.export', params: { presets: ['builtin:youtube_1080p', 'Mine'], path: file, overwrite: true } });
    expectRendererRequest('render.presets.export', main.written.at(-1)!.params);
    const [, saving] = shell.dialog.showSaveDialog.mock.calls.at(-1)!;
    expect(saving.title).toBe('プリセットを書き出す');
    expect(path.basename(saving.defaultPath)).toBe('My_Presets.json');
    expect(saving.properties).toEqual(['showOverwriteConfirmation']);
    const before = main.written.length;
    expect(await shell.invoke('engine-render-presets-export', { language: 'en', presets: ['Mine'] })).toEqual({ ok: true, result: null });
    expect(main.written.length).toBe(before);
    for (const presets of [undefined, [], [''], [3], 'Mine', ['Mine', 'Mine'], Array.from({ length: 201 }, (_, k) => `p${k}`)]) {
      await expect(shell.invoke('engine-render-presets-export', { presets })).rejects.toThrow('Name the presets to export by their ids');
    }
  });

  it('lets the page ask the queue and the presets what names no file, and save no preset that names one', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    for (const method of ['render.queue.list', 'render.queue.remove', 'render.queue.reorder', 'render.queue.clear', 'render.queue.start', 'render.queue.stop', 'render.queue.retry',
      'render.presets.list', 'render.presets.get', 'render.presets.save', 'render.presets.rename', 'render.presets.remove', 'render.presets.apply']) {
      expect(await shell.invoke('engine-call', { method, params: {} }), method).toMatchObject({ ok: true });
      expect(main.written.at(-1)!.method).toBe(method);
    }
    const settings = { codec: 'h264', quality: 'high' };
    // A preset keeps what is burned in but for a picture: a line of data and a watermark of text go to the engine as they are,
    // with the HDR, the frame rate and each clip as a file of its own.
    const kept = {
      ...settings, rate: { num: 30000, den: 1001 }, rate_conversion: 'blend', subtitle_formats: ['vtt'], mode: 'clips', clips: { handles: 8, name: '{clip}_{index}' },
      burn_in: { watermark: { text: 'Draft', anchor: 'top_right', size: 0.05 }, data: { timecode: true, anchor: 'bottom' } },
      hdr: { light: 'measure', vivid: { enabled: true, curve: 'base', targets: [600] } },
    };
    for (const one of [kept, { ...settings, burn_in: { data: { frame: true } } }, { ...settings, burn_in: {} }]) {
      expect(await shell.invoke('engine-call', { method: 'render.presets.save', params: { name: 'x', extension: 'mp4', settings: one } })).toMatchObject({ ok: true });
      expect(main.written.at(-1)).toMatchObject({ method: 'render.presets.save', params: { name: 'x', extension: 'mp4', settings: one } });
    }
    const asked = main.written.length;
    // No path, and no picture of a watermark: neither a file, nor the word by which the shell named one to the page for an export.
    for (const wrong of [
      { ...settings, burn_in: { watermark: { image: 'C:\\secret.png' } } }, { ...settings, burn_in: { watermark: { image: 'watermark-1', size: 0.2 } } },
      { ...settings, burn_in: { watermark: { text: 'Draft', image: undefined } } }, { ...settings, burn_in: { watermark: 'watermark-1' } }, { ...settings, burn_in: { watermark: null } },
      { ...settings, burn_in: 'watermark-1' }, { ...settings, burn_in: null }, { ...settings, burn_in: ['watermark-1'] },
      { ...settings, path: 'C:\\secret.mp4' }, 'all', null,
    ]) {
      await expect(shell.invoke('engine-call', { method: 'render.presets.save', params: { name: 'x', extension: 'mp4', settings: wrong } }), JSON.stringify(wrong)).rejects.toThrow('holds no path and no picture of a watermark');
    }
    expect(main.written.length).toBe(asked);
  });

  it('lets the page ask for the preview of HDR Vivid with a timeline, a frame, numbers and choices, and nothing that could name a file', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const set = { target: 3079, base: { m_p: 8000, m_m: 24, m_a: 512, m_b: 0, m_n: 10, k1: 1, k2: 1, k3: 1, delta_mode: 0, delta: 0 }, splines: [{ mode: 0, mb: 12, th: 1024, delta1: 100, delta2: 200, strength: 128 }] };
    for (const params of [
      { timeline: 't1', frame: 0 },
      { timeline: 't1', frame: 10, targets: [500], scene: false, hdr: { vivid: { enabled: true } } },
      { timeline: 't1', frame: 10, height: 270, points: 65, targets: [500, 300], scene: true, hdr: { light: 'measure', vivid: { enabled: true, statistics: 'scene', curve: 'base', targets: [500, 300], saturation: [128] } } },
      { timeline: 't1', frame: 10, targets: [1000], hdr: { vivid: { enabled: true, curve: 'given', sets: [set, { target: 2080 }] } } },
      // A number that its field does not hold is the engine's to say wrong at its field: it is not refused here.
      { timeline: 't1', frame: 10, hdr: { vivid: { enabled: true, curve: 'given', sets: [{ target: 99999, base: { ...set.base, m_p: -1 } }] } } },
      { timeline: 't1', frame: 10, hdr: { light: { max_cll: 1000, max_fall: 400 }, vivid: { enabled: false, statistics: undefined } } },
    ]) {
      expect(await shell.invoke('engine-call', { method: 'render.hdr.preview', params }), JSON.stringify(params)).toEqual({ ok: true, result: {} });
      expect(connections(shell)[2].written.at(-1)).toMatchObject({ method: 'render.hdr.preview', params: JSON.parse(JSON.stringify(params)) });
    }
    const asked = connections(shell)[2].written.length;
    for (const params of [
      null, {}, { frame: 3 }, { timeline: 't1' }, { timeline: '', frame: 0 }, { timeline: 7, frame: 0 }, { timeline: 't1', frame: -1 }, { timeline: 't1', frame: 1.5 }, { timeline: 't1', frame: '3' },
      // What the method does not take: a path, a monitor.
      { timeline: 't1', frame: 0, path: 'C:\\secret.mp4' }, { timeline: 't1', frame: 0, monitor: 'source' },
      { timeline: 't1', frame: 0, height: 8 }, { timeline: 't1', frame: 0, height: 4000 }, { timeline: 't1', frame: 0, points: 1 }, { timeline: 't1', frame: 0, points: 300 },
      { timeline: 't1', frame: 0, scene: 'yes' }, { timeline: 't1', frame: 0, targets: 500 }, { timeline: 't1', frame: 0, targets: [1, 2, 3, 4, 5] }, { timeline: 't1', frame: 0, targets: ['500'] },
      { timeline: 't1', frame: 0, hdr: 'on' }, { timeline: 't1', frame: 0, hdr: { more: 1 } }, { timeline: 't1', frame: 0, hdr: { vivid: null } },
      // Within `hdr`, no word but those of its choices: nothing that could be a path, wherever it lies.
      { timeline: 't1', frame: 0, hdr: { vivid: { enabled: true, image: 'C:\\secret.png' } } }, { timeline: 't1', frame: 0, hdr: { light: 'C:\\secret.mp4' } },
      { timeline: 't1', frame: 0, hdr: { vivid: { enabled: true, curve: 'given', sets: [{ target: 3079, base: { path: 'C:\\secret' } }] } } },
      { timeline: 't1', frame: 0, hdr: { vivid: { enabled: true, sets: [{ target: Number.NaN }] } } },
      // Nor more than a panel could say, or deeper.
      { timeline: 't1', frame: 0, hdr: { vivid: { enabled: true, saturation: Array.from({ length: 500 }, () => 128) } } },
      { timeline: 't1', frame: 0, hdr: { vivid: { a: { b: { c: { d: { e: { f: { g: 1 } } } } } } } } },
    ]) {
      await expect(shell.invoke('engine-call', { method: 'render.hdr.preview', params }), JSON.stringify(params)).rejects.toThrow(/The preview of HDR Vivid takes|is an object/);
    }
    expect(connections(shell)[2].written.length).toBe(asked);
  });

  it('works out the name of a job beforehand in the folder that the shell names, and tells the page no path', async () => {
    const shell = await shellHarness();
    const job = { options: { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [] }, file: '{timeline}_{resolution}', extension: 'mp4', preset: 'YouTube 1080p', name: 'Final' };
    expect(await shell.invoke('engine-queue-name', { folder: null, job })).toMatchObject({ ok: false });
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    const folder = path.resolve('/exports');
    const leaves = (file: string) => path.join(path.dirname(file), path.basename(file).replace('{timeline}', 'Cut').replace('{resolution}', '1920x1080'));
    // The engine answers whole paths, of whatever folder it is asked of.
    server.answers.set('render.queue.name', params => {
      const file = leaves(params.settings.path);
      return { result: { name: path.basename(file), path: file, output: file, files: [file, file.replace(/\.mp4$/, '.srt')], variables: ['timeline', 'resolution'], exists: [file], duplicate: 'job-4' } };
    });
    // With no folder chosen yet, the name alone: worked out as of the folder of the project, with nothing said of what is in its way, and no dialog opened.
    const dialogs = shell.dialog.showOpenDialog.mock.calls.length;
    const unplaced = await shell.invoke('engine-queue-name', { folder: null, utc_offset: 480, job, path: 'C:\\secret' });
    expect(unplaced).toEqual({ ok: true, result: { name: 'Cut_1920x1080.mp4', files: ['Cut_1920x1080.mp4', 'Cut_1920x1080.srt'], exists: [], duplicate: null, variables: ['timeline', 'resolution'], placed: false } });
    expect(shell.dialog.showOpenDialog.mock.calls.length).toBe(dialogs);
    // The settings are those that `engine-queue-add` would hand on, the preset to fill `{preset}` by, the clock; and the name of the job is no part of it.
    const first = main.written.at(-1)!;
    const method = 'render.queue.name';
    expect(first.method).toBe(method);
    expectRendererRequest(method, first.params);
    expect(first.params).toEqual({ settings: { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], path: expect.any(String) }, preset: 'YouTube 1080p', utc_offset: 480 });
    expect(path.basename(first.params.settings.path)).toBe('{timeline}_{resolution}.mp4');
    expect(path.isAbsolute(first.params.settings.path)).toBe(true);
    // A folder that the page names as the shell named it: the file is put into it, and what is in its way is told by the names of the files alone.
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [folder] });
    const chosen = await shell.invoke('engine-deliver-folder', { language: 'en' });
    const placed = await shell.invoke('engine-queue-name', { folder: chosen.result.folder, job: { ...job, replace: true } });
    expect(placed).toEqual({ ok: true, result: { name: 'Cut_1920x1080.mp4', files: ['Cut_1920x1080.mp4', 'Cut_1920x1080.srt'], exists: ['Cut_1920x1080.mp4'], duplicate: 'job-4', variables: ['timeline', 'resolution'], placed: true } });
    expect(main.written.at(-1)!.params).toEqual({ settings: { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], replace: true, path: path.join(folder, '{timeline}_{resolution}.mp4') }, preset: 'YouTube 1080p' });
    expect(JSON.stringify(placed)).not.toContain('exports');
    // A name of a folder that the shell does not know names none; nor does a path.
    expect(await shell.invoke('engine-queue-name', { folder: 'C:\\secret', job })).toMatchObject({ ok: true, result: { placed: false, exists: [] } });
    expect(main.written.at(-1)!.params.settings.path).not.toContain('secret');
    // A job that is being changed is named, and without a folder named it stays in its own.
    const other = path.resolve('/masters');
    server.answers.set('render.queue.list', () => ({ result: { running: false, serial: 4, jobs: [{ id: 'job-3', kind: 'timeline', status: 'queued', settings: { timeline: 't1', path: path.join(other, 'old.mp4') } }] } }));
    expect(await shell.invoke('engine-queue-name', { folder: null, editing: 'job-3', job })).toMatchObject({ ok: true, result: { placed: true, exists: ['Cut_1920x1080.mp4'], duplicate: 'job-4' } });
    expect(main.written.at(-1)!.params).toMatchObject({ job: 'job-3', settings: { path: path.join(other, '{timeline}_{resolution}.mp4') } });
    expect(await shell.invoke('engine-queue-name', { folder: chosen.result.folder, editing: 'job-3', job })).toMatchObject({ ok: true, result: { placed: true } });
    expect(main.written.at(-1)!.params).toMatchObject({ job: 'job-3', settings: { path: path.join(folder, '{timeline}_{resolution}.mp4') } });
    // A job that the queue no longer holds has no folder of its own.
    expect(await shell.invoke('engine-queue-name', { folder: null, editing: 'job-9', job })).toMatchObject({ ok: true, result: { placed: false } });
    // Of a job of clips: the pattern of its films, as the engine hands it on.
    server.answers.set('render.queue.name', params => ({ result: {
      name: 'rushes.mov', path: params.settings.path, output: path.dirname(params.settings.path), files: ['Cut_c1_001.mov', 'Cut_c2_002.mov'].map(film => path.join(path.dirname(params.settings.path), film)),
      variables: ['timeline', 'clip', 'index'], exists: [], duplicate: null, clips_name: 'Cut_{clip}_{index}',
    } }));
    const clips = { options: { timeline: 't1', codec: 'prores', quality: 'high', subtitle_tracks: [], mode: 'clips', clips: { handles: 4 } }, file: '{timeline}_{clip}_{index}', extension: 'mov' };
    expect(await shell.invoke('engine-queue-name', { folder: chosen.result.folder, job: clips })).toEqual({ ok: true, result: {
      name: 'rushes.mov', files: ['Cut_c1_001.mov', 'Cut_c2_002.mov'], exists: [], duplicate: null, variables: ['timeline', 'clip', 'index'], clips_name: 'Cut_{clip}_{index}', placed: true,
    } });
    expect(main.written.at(-1)!.params.settings).toMatchObject({ mode: 'clips', clips: { handles: 4 }, path: path.join(folder, '{timeline}_{clip}_{index}.mov') });
    // What the engine refuses of the name comes to the page as the engine said it.
    const error = { code: -32602, message: 'the name holds a variable that is none: shot', data: { reason: 'variable', variable: 'shot' } };
    server.answers.set('render.queue.name', () => ({ error }));
    expect(await shell.invoke('engine-queue-name', { folder: chosen.result.folder, job })).toEqual({ ok: false, error });
    // What is no job of the page is asked of no engine: every job is looked through as one that is added is.
    const asked = main.written.length;
    for (const wrong of [
      { folder: null }, { folder: null, job: { ...job, file: 'a/b' } }, { folder: null, job: { ...job, file: '..' } }, { folder: null, job: { ...job, extension: 'exe' } },
      { folder: null, job: { ...job, path: 'C:\\secret.mp4' } }, { folder: null, job: { ...job, options: { ...job.options, codec: 'vp9' } } },
      { folder: null, job, utc_offset: 9000 }, { folder: null, job, editing: 'render-1' }, { folder: null, job, editing: 3 },
    ]) {
      await expect(shell.invoke('engine-queue-name', wrong), JSON.stringify(wrong).slice(0, 120)).rejects.toThrow();
    }
    expect(main.written.length).toBe(asked);
    // A path among the options of an export is no part of what is handed on, as it is none of an export that is added.
    await shell.invoke('engine-queue-name', { folder: chosen.result.folder, job: { ...job, options: { ...job.options, path: 'C:\\secret.mp4', replace: true, revision: 4 } } });
    expect(main.written.at(-1)!.params.settings).toEqual({ timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], path: path.join(folder, '{timeline}_{resolution}.mp4') });
  });

  it('hands on the HDR of an export field by field, and refuses what the engine would not read', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    shell.engines.servers.get(main.address)!.answers.set('render.start', () => ({ result: { job: 'render-1' } }));
    const film = { timeline: 't1', codec: 'hevc', quality: 'high', subtitle_tracks: [] };
    const out = path.resolve('/exports/hdr.mp4');
    shell.absent.add(out);
    const started = async (hdr: unknown) => {
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: out });
      expect(await shell.invoke('engine-render', { ...film, hdr })).toEqual({ ok: true, result: { job: 'render-1' } });
      return main.written.at(-1)!.params.hdr;
    };
    expect(await started({ light: 'measure' })).toEqual({ light: 'measure' });
    expect(await started({ light: { max_cll: 1000, max_fall: 400 } })).toEqual({ light: { max_cll: 1000, max_fall: 400 } });
    expect(await started({ vivid: { enabled: false } })).toEqual({ vivid: { enabled: false } });
    expect(await started({ light: 'measure', vivid: { enabled: true, statistics: 'scene', curve: 'base', targets: [600, 1000], saturation: [128, 140] } }))
      .toEqual({ light: 'measure', vivid: { enabled: true, statistics: 'scene', curve: 'base', targets: [600, 1000], saturation: [128, 140] } });
    const set = { target: 2081, base: { m_p: 8000, m_m: 24, m_a: 512, m_b: 0, m_n: 10, k1: 1, k2: 1, k3: 1, delta_mode: 0, delta: 0 },
      splines: [{ mode: 0, mb: 12, th: 1024, delta1: 100, delta2: 200, strength: 128 }, { mode: 1, th: 3000, delta1: 0, delta2: 0, strength: 0 }] };
    expect(await started({ vivid: { enabled: true, curve: 'given', sets: [set, { target: 3000 }] } })).toEqual({ vivid: { enabled: true, curve: 'given', sets: [set, { target: 3000 }] } });
    expect(await started({})).toEqual({});
    const dialogs = shell.dialog.showSaveDialog.mock.calls.length;
    const asked = main.written.length;
    for (const hdr of [
      'on', null, { more: 1 }, { light: 'guess' }, { light: { max_cll: 1000 } }, { light: { max_cll: 1000, max_fall: 2000 } }, { light: { max_cll: 10001, max_fall: 1 } },
      { light: { max_cll: 1000, max_fall: 400, more: 1 } },
      { vivid: {} }, { vivid: { enabled: 'yes' } }, { vivid: { enabled: true, statistics: 'shot' } }, { vivid: { enabled: true, curve: 'auto' } }, { vivid: { enabled: true, more: 1 } },
      // The displays go with a base curve, and the sets with one that is given.
      { vivid: { enabled: true, curve: 'base' } }, { vivid: { enabled: true, targets: [1000] } }, { vivid: { enabled: true, curve: 'given', targets: [1000] } },
      { vivid: { enabled: true, curve: 'base', targets: [] } }, { vivid: { enabled: true, curve: 'base', targets: [100] } }, { vivid: { enabled: true, curve: 'base', targets: [10001] } },
      { vivid: { enabled: true, curve: 'base', targets: [500, 500] } }, { vivid: { enabled: true, curve: 'base', targets: [500, 600, 700] } },
      { vivid: { enabled: true, curve: 'given' } }, { vivid: { enabled: true, curve: 'given', sets: [] } }, { vivid: { enabled: true, curve: 'given', sets: [{ target: 4096 }] } },
      { vivid: { enabled: true, curve: 'given', sets: [{ target: 2080 }, { target: 2081 }, { target: 2082 }] } },
      { vivid: { enabled: true, curve: 'given', sets: [{ target: 2080, base: { ...set.base, m_p: 16384 } }] } },
      { vivid: { enabled: true, curve: 'given', sets: [{ target: 2080, base: { ...set.base, k3: 0 } }] } },
      { vivid: { enabled: true, curve: 'given', sets: [{ target: 2080, base: { m_p: 1 } }] } },
      // `mb` is of the modes 0 and 2, and of no other.
      { vivid: { enabled: true, curve: 'given', sets: [{ target: 2080, splines: [{ mode: 1, mb: 3, th: 0, delta1: 0, delta2: 0, strength: 0 }] }] } },
      { vivid: { enabled: true, curve: 'given', sets: [{ target: 2080, splines: [set.splines[0], set.splines[1], set.splines[1]] }] } },
      { vivid: { enabled: true, saturation: [256] } }, { vivid: { enabled: true, saturation: [1, 2, 3, 4, 5, 6, 7, 8] } },
    ]) {
      await expect(shell.invoke('engine-render', { ...film, hdr }), JSON.stringify(hdr)).rejects.toThrow();
    }
    // The sound alone has no picture, and so no light.
    await expect(shell.invoke('engine-render', { timeline: 't1', video: null, subtitle_tracks: [], hdr: { light: 'measure' } })).rejects.toThrow('The sound alone takes nothing of a picture.');
    expect(shell.dialog.showSaveDialog.mock.calls.length).toBe(dialogs);
    expect(main.written.length).toBe(asked);
  });
  // --- The end of the Deliver page. ---

  it('exports photos into a folder chosen in the dialog, which the page names not, and lets the page cancel and show that export', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-photo-export', { language: 'en', photos: ['p1'], format: 'jpeg' })).toMatchObject({ ok: false });
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    const { cwd } = await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('photo.export', () => ({ result: { job: 'render-5' } }));
    server.answers.set('render.cancel', () => ({ result: {} }));
    const chosen = path.resolve('/exports/trip');
    const opened = shell.dialog.showOpenDialog.mock.calls.length;
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: ['relative', chosen] });
    // A folder that the page names, and a field that photo.export does not take, are no part of it.
    expect(await shell.invoke('engine-photo-export', {
      language: 'zh-CN', photos: ['p1', 'p2'], format: 'jpeg', quality: 80, size: { mode: 'long_edge', pixels: 2048, more: 1 },
      strip_gps: true, folder: 'C:\\secret', revision: 3, path: 'C:\\secret.jpg',
    })).toEqual({ ok: true, result: { job: 'render-5' } });
    const request = main.written.at(-1)!;
    expect(request.method).toBe('photo.export');
    expectRendererRequest('photo.export', request.params);
    expect(request.params).toEqual({
      photos: ['p1', 'p2'], format: 'jpeg', quality: 80, size: { mode: 'long_edge', pixels: 2048 }, strip_gps: true, folder: chosen,
    });
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options.title).toBe('选择导出照片的文件夹');
    expect(options.properties).toEqual(['openDirectory', 'createDirectory']);
    expect(options.defaultPath).toBe(cwd);
    // The page cancels it and shows its folder, as an export that it started.
    expect(await shell.invoke('engine-call', { method: 'render.cancel', params: { job: 'render-5' } })).toEqual({ ok: true, result: {} });
    expect(await shell.invoke('engine-reveal', { job: 'render-5' })).toBe(true);
    expect(shell.system.openPath).toHaveBeenLastCalledWith(chosen);
    expect(shell.system.showItemInFolder).not.toHaveBeenCalled();
    // Where a file has taken the place of the folder, it is shown where it lies, and never opened, which would run it.
    const folders = shell.system.openPath.mock.calls.length;
    shell.plainFiles.add(chosen);
    expect(await shell.invoke('engine-reveal', { job: 'render-5' })).toBe(true);
    expect(shell.system.showItemInFolder.mock.calls).toEqual([[chosen]]);
    expect(shell.system.openPath.mock.calls.length).toBe(folders);
    shell.plainFiles.delete(chosen);
    // Where a link has, the folder that it leads to is opened.
    const led = path.resolve('/films/trip');
    shell.leads.set(chosen, led);
    expect(await shell.invoke('engine-reveal', { job: 'render-5' })).toBe(true);
    expect(shell.system.openPath).toHaveBeenLastCalledWith(led);
    shell.leads.delete(chosen);
    // The next opens where this one went; where no folder is chosen, the engine is asked nothing.
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: true, filePaths: [] });
    const asked = main.written.length;
    expect(await shell.invoke('engine-photo-export', { language: 'ja', photos: ['p1'], format: 'png' })).toEqual({ ok: true, result: null });
    expect(main.written.length).toBe(asked);
    const [, again] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(again.defaultPath).toBe(chosen);
    expect(again.title).toBe('写真を書き出すフォルダーを選択');
    for (const given of [{ format: 'jpeg' }, { photos: [], format: 'jpeg' }, { photos: [3], format: 'jpeg' }, { photos: 'p1', format: 'jpeg' }]) {
      await expect(shell.invoke('engine-photo-export', given)).rejects.toThrow('Name the photos to export by their ids.');
    }
    await expect(shell.invoke('engine-photo-export', { photos: ['p1'] })).rejects.toThrow('Name the format of the photos to export.');
    await expect(shell.invoke('engine-photo-export', { photos: ['p1'], format: 'jpeg', quality: '90' })).rejects.toThrow('The quality of an export of photos is a number.');
    await expect(shell.invoke('engine-photo-export', { photos: ['p1'], format: 'jpeg', size: { pixels: 3 } })).rejects.toThrow('has a mode');
    await expect(shell.invoke('engine-photo-export', { photos: ['p1'], format: 'jpeg', size: { mode: 'fit', width: '3' } })).rejects.toThrow('in numbers');
    expect(shell.dialog.showOpenDialog.mock.calls.length - opened).toBe(2);
  });

  it('generates a LUT of the grade the page names where Save As says, opening in the library of LUTs', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-export-lut', { language: 'en', grade: { level: 'clip', timeline: 't1', clip: 'c1' }, size: 33 })).toMatchObject({ ok: false });
    expect(shell.dialog.showSaveDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    const library = path.resolve('/home/.clavilux/luts');
    server.answers.set('luts.list', () => ({ result: { roots: [{ place: 'project', path: path.resolve('/film/.clavilux/studio'), exists: true },
      { place: 'library', path: library, exists: true }], luts: [], truncated: false } }));
    server.answers.set('grade.export_lut', params => ({ result: { path: params.path, name: 'Day.cube', size: params.size, nodes: ['n1'], ignored: [] } }));
    const chosen = path.resolve('/home/.clavilux/luts/Day.cube');
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    // Whatever path the page names is no part of it; Save As asked before a file is replaced.
    expect(await shell.invoke('engine-export-lut', { language: 'zh-CN', grade: { level: 'clip', timeline: 't1', clip: 'c1' }, size: 33, node: 'n2',
      frame: 12, name: 'Day', path: 'C:/secret.cube', replace: false })).toMatchObject({ ok: true, result: { path: chosen } });
    expect(main.written.at(-1)).toMatchObject({ method: 'grade.export_lut', params: {
      grade: { level: 'clip', timeline: 't1', clip: 'c1' }, size: 33, path: chosen, replace: true, node: 'n2', frame: 12 } });
    const [over, options] = shell.dialog.showSaveDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options.title).toBe('生成 LUT');
    expect(options.defaultPath).toBe(path.join(library, 'Day.cube'));
    expect(options.filters[0].extensions).toEqual(['cube']);
    // Linux asks before a file is replaced only where it is told to (replace: true rests on it).
    expect(options.properties).toEqual(['showOverwriteConfirmation']);
    // Nothing chosen is nothing written.
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: true, filePath: '' });
    const before = main.written.filter(each => each.method === 'grade.export_lut').length;
    expect(await shell.invoke('engine-export-lut', { language: 'en', grade: { level: 'timeline', timeline: 't1' }, size: 65 })).toEqual({ ok: true, result: null });
    expect(main.written.filter(each => each.method === 'grade.export_lut')).toHaveLength(before);
    // A grade named by what is not its target, a size of no cube, a node or a frame that is not one.
    for (const asked of [
      { grade: 't1', size: 33 }, { grade: { level: 'clip', path: 'C:/x' }, size: 33 }, { grade: { timeline: 't1' }, size: 33 },
    ]) await expect(shell.invoke('engine-export-lut', asked)).rejects.toThrow('Name the grade');
    await expect(shell.invoke('engine-export-lut', { grade: { level: 'timeline', timeline: 't1' }, size: 32 })).rejects.toThrow('17, 33 or 65');
    await expect(shell.invoke('engine-export-lut', { grade: { level: 'timeline', timeline: 't1' }, size: 17, node: 3 })).rejects.toThrow('Name a node');
    await expect(shell.invoke('engine-export-lut', { grade: { level: 'timeline', timeline: 't1' }, size: 17, frame: 1.5 })).rejects.toThrow('whole number');
  });

  it('imports a timeline only from the file that the user chose in the dialog, which the page knows by a word and never by where it is', async () => {
    const shell = await shellHarness();
    for (const name of ['engine-choose-timeline', 'engine-import-timeline', 'engine-export-timeline']) {
      await expect(Promise.resolve().then(() => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated, {}))).rejects.toThrow('IPC sender');
    }
    expect(await shell.invoke('engine-choose-timeline', { language: 'en' })).toMatchObject({ ok: false });
    expect(await shell.invoke('engine-import-timeline', { file: 'timeline-file-1' })).toMatchObject({ ok: false });
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    const imported = {
      revision: 4, done: [], next_id: 9, names: { $timeline: 't3' }, clamped: [], timeline: 't3',
      notes: [{ kind: 'transition', place: { track: 'V1', item: 'x1' }, reason: 'a wipe is put as a dissolve' }],
      beside: { offline: [], left_out: [] }, cdls: [], cdl_references: [],
    };
    server.answers.set('timeline.import', () => ({ result: imported }));
    // Nothing is imported before a file is chosen, whatever the page names.
    await expect(shell.invoke('engine-import-timeline', { file: 'timeline-file-1', path: 'C:/secret.edl' })).rejects.toThrow('Choose the file of a timeline');
    const chosen = path.resolve('/cuts/Reel 2.EDL');
    const before = main.written.length;
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: ['relative.edl', chosen] });
    expect(await shell.invoke('engine-choose-timeline', { language: 'ja', path: 'C:/secret.edl' }))
      .toEqual({ ok: true, result: { file: 'timeline-file-1', name: 'Reel 2', format: 'edl' } });
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options.title).toBe('タイムラインを読み込む');
    expect(options.properties).toEqual(['openFile']);
    expect(options.filters[0].extensions).toEqual(['otio', 'otioz', 'edl', 'fcpxml', 'fcpxmld', 'xml']);
    expect(options.filters[1].extensions).toEqual(['*']);
    // Choosing asks the engine nothing.
    expect(main.written.length).toBe(before);
    // The file that was chosen is read as the page asks: the name of its timeline, and what an EDL does not say. Whatever
    // else the page names, a path, a format or a revision, is no part of it.
    expect(await shell.invoke('engine-import-timeline', {
      file: 'timeline-file-1', name: '  Reel two ', rate: { num: 30000, den: 1001, path: 'x' }, start: 107892, cdl: true,
      path: 'C:/secret.edl', format: 'otio', revision: 1,
    })).toEqual({ ok: true, result: imported });
    const mediaWire = connections(shell)[2];
    expect(main.methods()).not.toContain('timeline.import');
    expect(mediaWire.written.at(-1)!.method).toBe('timeline.import');
    expectRendererRequest('timeline.import', mediaWire.written.at(-1)!.params);
    expect(mediaWire.written.at(-1)!.params).toEqual({ path: chosen, name: 'Reel two', rate: { num: 30000, den: 1001 }, start: 107892, cdl: 'apply', approved_offline: [] });
    // What the engine refuses is passed back, and the same file may be asked for again: without what is left out.
    const refused = { code: -32002, message: 'Reel 2.EDL cannot be read as a timeline', data: { reason: 'not_a_timeline' } };
    server.answers.set('timeline.import', () => ({ error: refused }));
    expect(await shell.invoke('engine-import-timeline', { file: 'timeline-file-1' })).toEqual({ ok: false, error: refused });
    expect(mediaWire.written.at(-1)!.params).toEqual({ path: chosen, approved_offline: [] });
    const offline = [{ id: 'm1', path: 'missing.mov' }];
    const warning = { code: -32002, message: 'offline', data: { reason: 'offline_media', revision: 7, offline } };
    server.answers.set('timeline.import', () => ({ error: warning }));
    shell.dialog.showMessageBox.mockResolvedValueOnce({ response: 0 });
    const beforeCancel = mediaWire.written.length;
    expect(await shell.invoke('engine-import-timeline', { file: 'timeline-file-1' })).toMatchObject({ ok: false });
    expect(mediaWire.written.length).toBe(beforeCancel + 1);
    shell.dialog.showMessageBox.mockResolvedValueOnce({ response: 1 });
    server.answers.set('timeline.import', () => {
      server.answers.set('timeline.import', () => ({ result: imported }));
      return { error: warning };
    });
    expect(await shell.invoke('engine-import-timeline', { file: 'timeline-file-1' })).toEqual({ ok: true, result: imported });
    expect(mediaWire.written.at(-1)!.params).toEqual({ path: chosen, revision: 7, approved_offline: offline });
    // An .xml is said to be FCPXML, which the engine does not read from its name; and another file takes the place of the first.
    const xml = path.resolve('/cuts/Cut.xml');
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [xml] });
    expect(await shell.invoke('engine-choose-timeline', { language: 'en' })).toEqual({ ok: true, result: { file: 'timeline-file-2', name: 'Cut', format: 'fcpxml' } });
    expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1].title).toBe('Import Timeline');
    await expect(shell.invoke('engine-import-timeline', { file: 'timeline-file-1' })).rejects.toThrow('Choose the file of a timeline');
    server.answers.set('timeline.import', () => ({ result: imported }));
    expect(await shell.invoke('engine-import-timeline', { file: 'timeline-file-2', cdl: false })).toMatchObject({ ok: true });
    expect(mediaWire.written.at(-1)!.params).toEqual({ path: xml, format: 'fcpxml', approved_offline: [] });
    // A file whose name does not say what it is is told so, and left to the engine to refuse.
    const odd = path.resolve('/cuts/cut.txt');
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [odd] });
    expect(await shell.invoke('engine-choose-timeline', { language: 'zh-CN' })).toEqual({ ok: true, result: { file: 'timeline-file-3', name: 'cut', format: null } });
    expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1].title).toBe('导入时间线');
    // Nothing chosen is nothing to import, and the file that was chosen before stays.
    expect(await shell.invoke('engine-choose-timeline', { language: 'en' })).toEqual({ ok: true, result: null });
    expect(await shell.invoke('engine-import-timeline', { file: 'timeline-file-3' })).toMatchObject({ ok: true });
    expect(mediaWire.written.at(-1)!.params).toEqual({ path: odd, approved_offline: [] });
    // What the page gives is checked before the engine is asked anything.
    const asked = mediaWire.written.length;
    for (const name of ['', '   ', 3, null, 'n'.repeat(201)]) {
      await expect(shell.invoke('engine-import-timeline', { file: 'timeline-file-3', name })).rejects.toThrow('The name of a timeline');
    }
    for (const rate of [25, null, { num: 25 }, { num: 0, den: 1 }, { num: 25, den: 1.5 }, { num: '25', den: 1 }]) {
      await expect(shell.invoke('engine-import-timeline', { file: 'timeline-file-3', rate })).rejects.toThrow('A frame rate');
    }
    for (const start of [-1, 1.5, '90000', null]) {
      await expect(shell.invoke('engine-import-timeline', { file: 'timeline-file-3', start })).rejects.toThrow('whole number of frames');
    }
    for (const cdl of ['apply', 1, null]) {
      await expect(shell.invoke('engine-import-timeline', { file: 'timeline-file-3', cdl })).rejects.toThrow('yes or no');
    }
    for (const file of [undefined, 3, 'timeline-file-9', odd]) {
      await expect(shell.invoke('engine-import-timeline', { file })).rejects.toThrow('Choose the file of a timeline');
    }
    expect(mediaWire.written.length).toBe(asked);
  });

  it('exports a timeline only where Save As says, with the ending of its format, and the LUTs of its clips into a folder chosen after it', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-export-timeline', { language: 'en', timeline: 't1', format: 'otio' })).toMatchObject({ ok: false });
    expect(shell.dialog.showSaveDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('timeline.export', params => ({ result: { path: params.path, notes: [], beyond: [], ...(params.luts ? { luts: [] } : {}) } }));
    const project = path.resolve('/film');
    const chosen = path.resolve('/cuts/Cut.edl');
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    // Whatever path the page names is no part of it; Save As asked before a file is replaced.
    expect(await shell.invoke('engine-export-timeline', {
      language: 'zh-CN', timeline: 't1', format: 'edl', track: 'V2', cdl: 'comments', name: 'Cut: 2', path: 'C:/secret.edl', replace: false,
    })).toEqual({ ok: true, result: { path: chosen, notes: [], beyond: [] } });
    expect(main.written.at(-1)!.method).toBe('timeline.export');
    expectRendererRequest('timeline.export', main.written.at(-1)!.params);
    expect(main.written.at(-1)!.params).toEqual({ timeline: 't1', format: 'edl', path: chosen, replace: true, track: 'V2', cdl: 'comments' });
    const [over, options] = shell.dialog.showSaveDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options.title).toBe('导出时间线');
    expect(options.defaultPath).toBe(path.join(project, 'Cut_ 2.edl'));
    expect(options.filters).toEqual([{ name: 'CMX 3600 EDL', extensions: ['edl'] }]);
    // Linux asks before a file is replaced only where it is told to (replace: true rests on it).
    expect(options.properties).toEqual(['showOverwriteConfirmation']);
    // With the LUTs of the clips, a folder is asked for after the file, and opens beside it.
    const otio = path.resolve('/cuts/Cut.otio');
    const luts = path.resolve('/cuts/luts');
    const folders = shell.dialog.showOpenDialog.mock.calls.length;
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: otio });
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [luts] });
    expect(await shell.invoke('engine-export-timeline', { language: 'ja', timeline: 't1', format: 'otio', luts: true, folder: 'C:/secret' }))
      .toEqual({ ok: true, result: { path: otio, notes: [], beyond: [], luts: [] } });
    expect(main.written.at(-1)!.params).toEqual({ timeline: 't1', format: 'otio', path: otio, replace: true, luts: { folder: luts } });
    const [, into] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(into.title).toBe('クリップの LUT を書き出すフォルダーを選択');
    expect(into.defaultPath).toBe(path.dirname(otio));
    expect(into.properties).toEqual(['openDirectory', 'createDirectory']);
    const [, saving] = shell.dialog.showSaveDialog.mock.calls.at(-1)!;
    expect(saving.title).toBe('タイムラインを書き出す');
    expect(saving.defaultPath).toBe(path.join(project, 'export.otio'));
    expect(saving.filters).toEqual([{ name: 'OpenTimelineIO', extensions: ['otio'] }]);
    // No folder chosen, or no file, is nothing exported at all.
    const before = main.written.filter(each => each.method === 'timeline.export').length;
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: otio });
    expect(await shell.invoke('engine-export-timeline', { language: 'en', timeline: 't1', format: 'otio', luts: true })).toEqual({ ok: true, result: null });
    expect(await shell.invoke('engine-export-timeline', { language: 'en', timeline: 't1', format: 'fcpxml', luts: false })).toEqual({ ok: true, result: null });
    expect(main.written.filter(each => each.method === 'timeline.export')).toHaveLength(before);
    expect(shell.dialog.showOpenDialog.mock.calls.length).toBe(folders + 2);
    // Every format has its ending and its name in Save As, and the lists of markers a title of their own.
    for (const [format, ending, title, named] of [
      ['marker_csv', 'csv', 'Export Markers', 'CSV'], ['marker_edl', 'edl', 'Export Markers', 'Marker list (EDL)'],
      ['cdl', 'cdl', 'Export Timeline', 'ASC CDL'], ['ccc', 'ccc', 'Export Timeline', 'ASC CDL'], ['fcpxml', 'fcpxml', 'Export Timeline', 'FCPXML 1.10'],
    ] as const) {
      const file = path.resolve(`/cuts/list.${ending}`);
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: file });
      expect(await shell.invoke('engine-export-timeline', { language: 'en', timeline: 't2', format, name: 'Main' })).toMatchObject({ ok: true, result: { path: file } });
      expect(main.written.at(-1)!.params).toEqual({ timeline: 't2', format, path: file, replace: true });
      const [, shown] = shell.dialog.showSaveDialog.mock.calls.at(-1)!;
      expect([shown.title, shown.filters, shown.defaultPath]).toEqual([title, [{ name: named, extensions: [ending] }], path.join(project, `Main.${ending}`)]);
    }
    // What the engine refuses is passed back.
    const refused = { code: -32602, message: 'the timeline t9 is not there', data: { reason: 'timeline', timeline: 't9' } };
    server.answers.set('timeline.export', () => ({ error: refused }));
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: chosen });
    expect(await shell.invoke('engine-export-timeline', { timeline: 't9', format: 'edl' })).toEqual({ ok: false, error: refused });
    // What the page gives is checked before anything is asked of the user or of the engine.
    const sent = main.written.length;
    const asked = shell.dialog.showSaveDialog.mock.calls.length;
    for (const timeline of [undefined, '', 3]) {
      await expect(shell.invoke('engine-export-timeline', { timeline, format: 'otio' })).rejects.toThrow('Name the timeline to export by its id.');
    }
    await expect(shell.invoke('engine-export-timeline', undefined)).rejects.toThrow('Name the timeline to export by its id.');
    for (const format of [undefined, 'aaf', 'otioz', 'toString', 3]) {
      await expect(shell.invoke('engine-export-timeline', { timeline: 't1', format })).rejects.toThrow('A timeline is exported as');
    }
    for (const track of ['', 3, null]) {
      await expect(shell.invoke('engine-export-timeline', { timeline: 't1', format: 'edl', track })).rejects.toThrow('Name a track by its id.');
    }
    for (const given of [{ format: 'edl', cdl: 'apply' }, { format: 'edl', cdl: true }, { format: 'otio', cdl: 'comments' }, { format: 'ccc', cdl: 'reference' }]) {
      await expect(shell.invoke('engine-export-timeline', { timeline: 't1', ...given })).rejects.toThrow('as comments or by reference');
    }
    for (const given of ['yes', 1, null]) {
      await expect(shell.invoke('engine-export-timeline', { timeline: 't1', format: 'otio', luts: given })).rejects.toThrow('yes or no');
    }
    expect(shell.dialog.showSaveDialog.mock.calls.length).toBe(asked);
    // A path that Save As gives in part is none.
    shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: 'Cut.otio' });
    await expect(shell.invoke('engine-export-timeline', { timeline: 't1', format: 'otio' })).rejects.toThrow('Choose a whole path in Save As.');
    expect(main.written.length).toBe(sent);
  });

  it('asks once, naming them, before the LUTs of an export that are there are replaced, and replaces none without a yes', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    const otio = path.resolve('/cuts/Cut.otio');
    const luts = path.resolve('/cuts/luts');
    const cubes = ['剪辑.c1.cube', 'Cut.c2.cube'].map(leaf => path.join(luts, leaf));
    // The engine refuses, writing nothing, while a LUT is there and `luts.replace` is not asked for.
    server.answers.set('timeline.export', (params: { luts?: { replace?: boolean } }) => (params.luts?.replace === true
      ? { result: { path: otio, notes: [], beyond: [], luts: [] } }
      : { error: { code: -32001, message: '2 of the 3 LUTs of this export are there already', data: { reason: 'luts_exist', files: cubes, of: 3 } } }));
    const exported = async (yes?: boolean) => {
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: otio });
      shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [luts] });
      if (yes !== undefined) shell.dialog.showMessageBox.mockResolvedValueOnce({ response: yes ? 0 : 1 });
      const before = main.written.length;
      const answer = await shell.invoke('engine-export-timeline', { language: 'zh-CN', timeline: 't1', format: 'otio', luts: true });
      const calls = main.written.slice(before).filter(each => each.method === 'timeline.export');
      return { answer, calls: calls.map(each => each.params) };
    };
    // On a no, nothing is exported, and the question named the LUTs that are there, how many of how many, in the language of the page.
    const asked = shell.dialog.showMessageBox.mock.calls.length;
    const kept = await exported(false);
    expect(kept.answer).toEqual({ ok: true, result: null });
    expect(kept.calls).toEqual([{ timeline: 't1', format: 'otio', path: otio, replace: true, luts: { folder: luts } }]);
    expect(shell.dialog.showMessageBox.mock.calls.length).toBe(asked + 1);
    const [over, box] = shell.dialog.showMessageBox.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(box).toMatchObject({ type: 'warning', buttons: ['替换', '取消'], defaultId: 1, cancelId: 1,
      message: '这次导出的 3 个 LUT 里已有 2 个。要替换它们吗？', detail: '剪辑.c1.cube\nCut.c2.cube' });
    // Without an answer the question is not a yes.
    expect((await exported()).answer).toEqual({ ok: true, result: null });
    // On a yes the export is asked again, once, with `luts.replace`.
    const replaced = await exported(true);
    expect(replaced.answer).toEqual({ ok: true, result: { path: otio, notes: [], beyond: [], luts: [] } });
    expect(replaced.calls).toEqual([
      { timeline: 't1', format: 'otio', path: otio, replace: true, luts: { folder: luts } },
      { timeline: 't1', format: 'otio', path: otio, replace: true, luts: { folder: luts, replace: true } },
    ]);
    expect(shell.dialog.showMessageBox.mock.calls.length).toBe(asked + 3);
    // Any other refusal is handed on as it is, and nothing is asked.
    const refused = { code: -32001, message: 'the file is there', data: { reason: 'exists', path: otio } };
    server.answers.set('timeline.export', () => ({ error: refused }));
    const other = await exported();
    expect(other.answer).toEqual({ ok: false, error: refused });
    expect(other.calls).toHaveLength(1);
    expect(shell.dialog.showMessageBox.mock.calls.length).toBe(asked + 3);
  });

  it('writes a text file beside its place and then puts it there, so that a file that Save As replaces stays as it was where that fails', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const target = path.resolve('/cuts/Interview.srt');
    shell.files.set(target, 'what was there');
    shell.drive.set(target, { size: 14 });
    const save = async () => {
      shell.dialog.showSaveDialog.mockResolvedValueOnce({ canceled: false, filePath: target });
      return shell.invoke('engine-save-text-file', { language: 'en', kind: 'subtitles', name: 'Interview.srt', text: 'the new subtitles' });
    };
    const beside = () => [...shell.files.keys()].filter(file => path.dirname(file) === path.dirname(target));
    // The disk fills up while the file of its own is written: the file is as it was, and nothing is left beside it.
    shell.disk.writeFile.mockRejectedValueOnce(Object.assign(new Error('ENOSPC: no space left on device'), { code: 'ENOSPC' }));
    expect(await save()).toMatchObject({ ok: false, error: { message: 'ENOSPC: no space left on device' } });
    expect(shell.files.get(target)).toBe('what was there');
    expect(shell.disk.rename).not.toHaveBeenCalled();
    const [first] = shell.disk.writeFile.mock.calls.at(-1)!;
    expect(path.dirname(first)).toBe(path.dirname(target));
    expect(first).not.toBe(target);
    expect(shell.disk.rm).toHaveBeenLastCalledWith(first, { force: true });
    expect(beside()).toEqual([target]);
    // It is written, but cannot be put in the place of the file: the file is as it was, and what was written beside it is removed.
    shell.disk.rename.mockRejectedValueOnce(Object.assign(new Error('EPERM: operation not permitted'), { code: 'EPERM' }));
    expect(await save()).toMatchObject({ ok: false, error: { message: 'EPERM: operation not permitted' } });
    expect(shell.files.get(target)).toBe('what was there');
    const [second, written, options] = shell.disk.writeFile.mock.calls.at(-1)!;
    expect([written, options]).toEqual(['the new subtitles', { encoding: 'utf8', flag: 'wx', flush: true }]);
    expect(second).not.toBe(first);
    expect(shell.disk.rename).toHaveBeenLastCalledWith(second, target);
    expect(beside()).toEqual([target]);
    // Written whole, it replaces the file, and nothing is left beside it.
    expect(await save()).toEqual({ ok: true, result: { path: target } });
    expect(shell.files.get(target)).toBe('the new subtitles');
    const [third] = shell.disk.writeFile.mock.calls.at(-1)!;
    expect(shell.disk.rename).toHaveBeenLastCalledWith(third, target);
    expect(beside()).toEqual([target]);
  });

  it('lets a transaction of the page name no file: no media that it adds, and no proxy that it sets', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const sent = main.written.length;
    const media = { id: '', path: '\\\\127.0.0.1\\share\\x.mp4', identity: { size: 1, modified_us: 0, digest: '0'.repeat(64) }, facts: { duration: { ticks: 1, scale: 1 } } };
    const proxy = { path: 'C:\\Users\\me\\precious.mp4', width: 1, height: 1, codec: 'hevc', digest_of_source: '0'.repeat(64) };
    for (const ops of [
      [{ op: 'add_media', media }],
      [{ op: 'remove_clip', timeline: 't1', id: 'c1' }, { op: 'add_media', media, index: 0 }],
      [{ op: 'set_proxy', media: 'm1', proxy }],
    ]) {
      await expect(shell.invoke('engine-call', { method: 'transaction.apply', params: { ops } })).rejects.toThrow(/adds no media|sets no proxy/);
    }
    for (const params of [{}, { ops: 'all' }, { ops: [null] }, { ops: [[]] }, null]) {
      await expect(shell.invoke('engine-call', { method: 'transaction.apply', params })).rejects.toThrow(/list of operations|is an object/);
    }
    expect(main.written.length).toBe(sent);
    // A proxy may be taken away: the engine makes it again at its next start.
    for (const op of [{ op: 'set_proxy', media: 'm1', proxy: null }, { op: 'set_proxy', media: 'm1' }]) {
      expect(await shell.invoke('engine-call', { method: 'transaction.apply', params: { ops: [op] } })).toMatchObject({ ok: true });
      expect(main.written.at(-1)).toMatchObject({ method: 'transaction.apply', params: { ops: [op] } });
    }
  });

  it('hands the page what the engine tells, in order, once', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const server = shell.engines.servers.values().next().value!;
    server.notify('project.changed', { revision: 1, by: 'agent', made_by: 'agent', done: [], next_id: 2 });
    server.notify('transport.state', { media: null });
    server.notify('media.proxy', { media: 'm1', state: 'queued' });
    server.notify('project.changed', { revision: 2, by: 'desktop', made_by: 'desktop', done: [], next_id: 3 });
    await settledAll();
    // Both connections hear every change; the page hears each once.
    expect(told(shell).filter(event => event.kind === 'notification')).toEqual([
      { kind: 'notification', session: 1, method: 'project.changed', params: { revision: 1, by: 'agent', made_by: 'agent', done: [], next_id: 2 } },
      { kind: 'notification', session: 1, method: 'transport.state', params: { media: null } },
      { kind: 'notification', session: 1, method: 'media.proxy', params: { media: 'm1', state: 'queued' } },
      { kind: 'notification', session: 1, method: 'project.changed', params: { revision: 2, by: 'desktop', made_by: 'desktop', done: [], next_id: 3 } },
    ]);
  });

  it('relinks only the file from the dialog and rejects a mismatched identity without an edit', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const session = told(shell).find(each => each.kind === 'opened')!.session;
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    const original = { id: 'm1', identity: { size: 123, digest: 'original' }, facts: {}, path: path.resolve('/old/interview.mov') };
    const renamed = { ...original, path: path.resolve('/new/camera-A.mov') };
    const op = { op: 'relink_media', id: 'm1', media: renamed };
    server.answers.set('project.get', () => ({ result: { revision: 9, project: { media: [original] } } }));
    server.answers.set('media.inspect', () => ({ result: { media: [renamed] } }));
    await expect(shell.invoke('engine-call', { method: 'transaction.apply', params: { ops: [op] } })).rejects.toThrow('file dialog');
    const asked = { session, ids: ['m1'], language: 'en', path: 'C:/secret.mov' };
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [renamed.path] });
    expect(await shell.invoke('engine-relink-media', asked)).toEqual({ ok: true, result: { linked: ['m1'], failed: [] } });
    expect(connections(shell)[2].written.at(-1)).toMatchObject({ method: 'media.inspect', params: { paths: [renamed.path] } });
    expect(main.written.at(-1)).toMatchObject({ method: 'transaction.apply', params: { revision: 9, ops: [op] } });
    server.answers.set('media.inspect', () => ({ result: { media: [{ ...renamed, identity: { size: 123, digest: 'other' } }] } }));
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [renamed.path] });
    expect(await shell.invoke('engine-relink-media', asked)).toEqual({ ok: true, result: { linked: [], failed: ['m1'] } });
    expect(main.methods().filter(method => method === 'transaction.apply')).toHaveLength(1);
  });

  it('relinks only the missing originals in a folder, leaving online clips and unrelated files alone', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const session = told(shell).find(each => each.kind === 'opened')!.session;
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    const folder = path.resolve('/new');
    const originals = ['still.jpg', 'sound.wav', 'gone.mov', 'online.mov'].map((name, index) => ({
      id: 'm' + index, identity: { size: 123, digest: name },
      facts: index === 0 ? { video: { still: true } } : {}, path: path.resolve('/old', name),
    }));
    shell.drive.set(originals[3].path, { size: 123 });
    shell.listed.set(folder, ['still.jpg', 'sound.wav', 'online.mov', 'unrelated.mov']);
    const found = originals.slice(0, 2).map(item => ({ ...item, path: path.join(folder, path.basename(item.path)) }));
    server.answers.set('project.get', () => ({ result: { revision: 5, project: { media: originals } } }));
    server.answers.set('media.inspect', ({ paths }) => ({ result: { media: found.filter(item => paths.includes(item.path)) } }));
    expect((await shell.invoke('engine-missing-media', session)).sort()).toEqual(['m0', 'm1', 'm2']);
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [folder] });
    expect(await shell.invoke('engine-relink-media', { session, ids: [], folder: true, language: 'en' }))
      .toEqual({ ok: true, result: { linked: ['m0', 'm1'], failed: ['m2'] } });
    const reads = connections(shell)[2].written.filter(request => request.method === 'media.inspect');
    expect(reads.map(request => request.params)).toEqual([{ paths: [found[0].path], stills: true }, { paths: [found[1].path] }]);
    const changes = main.written.filter(request => request.method === 'transaction.apply');
    expect(changes.map(request => request.params)).toEqual([{ revision: 5, ops: found.map(media => ({ op: 'relink_media', id: media.id, media })) }]);
  });

  it('suppresses duplicate import requests while the picker is active and releases the lock on cancel', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    shell.dialog.showOpenDialog.mockClear();
    let choose!: (value: unknown) => void;
    shell.dialog.showOpenDialog.mockReturnValueOnce(new Promise(resolve => { choose = resolve; }));
    const pending = shell.invoke('engine-import', { language: 'en' });
    expect(await shell.invoke('engine-import', { language: 'en' })).toEqual({ ok: true, result: null });
    expect(shell.dialog.showOpenDialog).toHaveBeenCalledTimes(1);
    choose({ canceled: true, filePaths: [] });
    expect(await pending).toEqual({ ok: true, result: null });
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: true, filePaths: [] });
    expect(await shell.invoke('engine-import', { language: 'en' })).toEqual({ ok: true, result: null });
    expect(shell.dialog.showOpenDialog).toHaveBeenCalledTimes(2);
  });

  it('imports only files that the user chose in the dialog of the system', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('engine-import', { language: 'en' })).toMatchObject({ ok: false });
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    await openIn(shell);
    const [main] = connections(shell);
    shell.engines.servers.get(main.address)!.answers.set('media.import', params => ({
      result: { revision: 1, added: params.paths.map((_: string, at: number) => `m${at + 1}`), next_id: 3 },
    }));
    const chosen = [path.resolve('/media/a.mp4'), path.resolve('/media/b.wav')];
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [...chosen, 'relative.mp4'] });
    // Whatever paths the page names are no part of it.
    expect(await shell.invoke('engine-import', { language: 'ja', paths: ['C:\\secret.mp4'] }))
      .toEqual({ ok: true, result: { revision: 1, added: ['m1', 'm2'], next_id: 3 } });
    const mediaWire = connections(shell)[2];
    expect(main.methods()).not.toContain('media.import');
    expect(mediaWire.written.at(-1)).toMatchObject({ method: 'media.import', params: { paths: chosen } });
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options.title).toBe('読み込むメディアを選択');
    expect(options.properties).toEqual(['openFile', 'multiSelections']);
    expect(options.filters[0].extensions).toEqual(expect.arrayContaining(['mp4', 'mov', 'mkv', 'wav', 'mp3', 'png', 'jpg']));
    expect(options.filters[1].extensions).toEqual(['*']);
    // Nothing chosen is nothing imported.
    const asked = mediaWire.written.length;
    expect(await shell.invoke('engine-import', { language: 'en' })).toEqual({ ok: true, result: null });
    expect(shell.dialog.showOpenDialog.mock.calls.at(-1)![1].title).toBe('Choose media to import');
    expect(mediaWire.written.length).toBe(asked);
  });

  it('opens on macOS the packages of AVCHD and BDMV as folders in the dialogs that import media and stills, and not where a timeline is chosen', async () => {
    const mac = await shellHarness(undefined, {}, { platform: 'darwin' });
    mac.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
    await openIn(mac);
    const [main] = connections(mac);
    const server = mac.engines.servers.get(main.address)!;
    server.answers.set('media.import', params => ({ result: { revision: 1, added: params.paths.map((_: string, at: number) => `m${at + 1}`), next_id: 2 } }));
    server.answers.set('still.import', params => ({ result: { added: params.paths.map((_: string, at: number) => ({ id: `s${at + 1}` })) } }));
    // macOS takes the folder of AVCHD on a card for a package, which its dialog shows as one file unless it is told to open it.
    const clip = path.resolve('/Volumes/CARD/PRIVATE/AVCHD/BDMV/STREAM/00000.MTS');
    mac.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [clip] });
    expect(await mac.invoke('engine-import', { language: 'en' })).toEqual({ ok: true, result: { revision: 1, added: ['m1'], next_id: 2 } });
    expect(connections(mac)[2].written.at(-1)).toMatchObject({ method: 'media.import', params: { paths: [clip] } });
    expect(mac.dialog.showOpenDialog.mock.calls.at(-1)![1]).toEqual({
      title: 'Choose media to import', message: 'Choose media to import', properties: ['openFile', 'multiSelections', 'treatPackageAsDirectory'],
      filters: [{ name: 'Video, audio and pictures', extensions: expect.arrayContaining(['mts', 'm2ts']) }, { name: 'All files', extensions: ['*'] }],
    });
    // A still is chosen in a package as a clip is, such as a library of Final Cut Pro.
    const still = path.resolve('/Movies/Holiday.fcpbundle/Day 1/Original Media/Frame.tif');
    mac.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [still] });
    expect(await mac.invoke('engine-still-import', { language: 'en' })).toEqual({ ok: true, result: { added: [{ id: 's1' }] } });
    expect(connections(mac)[2].written.at(-1)).toMatchObject({ method: 'still.import', params: { paths: [still] } });
    expect(mac.dialog.showOpenDialog.mock.calls.at(-1)![1].properties).toEqual(['openFile', 'multiSelections', 'treatPackageAsDirectory']);
    // A timeline of FCPXML in a package (`.fcpxmld`) is chosen whole, as a file is.
    expect(await mac.invoke('engine-choose-timeline', { language: 'en' })).toEqual({ ok: true, result: null });
    expect(mac.dialog.showOpenDialog.mock.calls.at(-1)![1].properties).toEqual(['openFile']);
    // Windows has no packages, and its dialogs are as they were; Linux opens no studio, and no dialog for it.
    const windows = await shellHarness();
    await openIn(windows);
    for (const name of ['engine-import', 'engine-still-import']) {
      expect(await windows.invoke(name, { language: 'en' })).toEqual({ ok: true, result: null });
      expect(windows.dialog.showOpenDialog.mock.calls.at(-1)![1].properties, name).toEqual(['openFile', 'multiSelections']);
    }
    const linux = await shellHarness(undefined, {}, { platform: 'linux' });
    for (const name of ['engine-import', 'engine-still-import']) {
      await expect(Promise.resolve().then(() => linux.invoke(name, { language: 'en' })), name).rejects.toThrow('only on Windows and macOS');
    }
    expect(linux.dialog.showOpenDialog).not.toHaveBeenCalled();
  });

  it('imports the chosen files into a bin and passes an engine refusal back without retrying in Master', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const chosen = [path.resolve('/media/selected.mov')];
    const refused = { code: -32001, message: 'bin b3 no longer exists', data: { reason: 'not_found' } };
    shell.engines.servers.get(main.address)!.answers.set('media.import', () => ({ error: refused }));
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: chosen });
    expect(await shell.invoke('engine-import', { language: 'en', bin: 'b3', paths: ['secret.mp4'] }))
      .toEqual({ ok: false, error: refused });
    const mediaWire = connections(shell)[2];
    expect(main.methods()).not.toContain('media.import');
    expect(mediaWire.written.filter(message => message.method === 'media.import')).toEqual([
      expect.objectContaining({ method: 'media.import', params: { paths: chosen, bin: 'b3' } }),
    ]);
    const asked = shell.dialog.showOpenDialog.mock.calls.length;
    for (const bin of ['', null, 3, {}, []]) {
      await expect(shell.invoke('engine-import', { bin })).rejects.toThrow('Name a bin by its id.');
    }
    expect(shell.dialog.showOpenDialog).toHaveBeenCalledTimes(asked);
  });

  it('asks the rate of a clip of CinemaDNG that says none and imports the same files again with it', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [main] = connections(shell);
    const chosen = [path.resolve('/media/A001/clip_000001.dng')];
    const needs = { code: -32002, message: 'a file cannot be read', data: { path: chosen[0], reason: 'needs_rate', message: 'its frames say no rate' } };
    shell.engines.servers.get(main.address)!.answers.set('media.import', params => (params.rate === undefined
      ? { error: needs }
      : { result: { revision: 4, added: ['m9'], next_id: 10 } }));
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: chosen });
    // The third rate offered is 25; the timeline shown is of 25, which is offered first.
    shell.dialog.showMessageBox.mockResolvedValueOnce({ response: 2 });
    expect(await shell.invoke('engine-import', { language: 'zh-CN', rate: { num: 25, den: 1 } }))
      .toEqual({ ok: true, result: { revision: 4, added: ['m9'], next_id: 10 } });
    const [over, box] = shell.dialog.showMessageBox.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(box.title).toBe('帧率');
    expect(box.detail).toBe(chosen[0]);
    expect(box.buttons).toEqual(['23.976', '24', '25', '29.97', '30', '48', '50', '59.94', '60', '取消']);
    expect(box.defaultId).toBe(2);
    expect(box.cancelId).toBe(9);
    const mediaWire = connections(shell)[2];
    expect(main.methods()).not.toContain('media.import');
    expect(mediaWire.written.filter(message => message.method === 'media.import').map(message => message.params)).toEqual([
      { paths: chosen },
      { paths: chosen, rate: { num: 25, den: 1 } },
    ]);
    // Cancelled, nothing is imported; and the Photo page takes raw files in as stills.
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: chosen });
    shell.dialog.showMessageBox.mockResolvedValueOnce({ response: 9 });
    expect(await shell.invoke('engine-import', { language: 'en' })).toEqual({ ok: true, result: null });
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: chosen });
    shell.engines.servers.get(main.address)!.answers.set('media.import', () => ({ result: { revision: 5, added: ['m10'], next_id: 11 } }));
    await shell.invoke('engine-import', { language: 'en', stills: true });
    expect(mediaWire.written.at(-1)).toMatchObject({ method: 'media.import', params: { paths: chosen, stills: true } });
  });

  it('makes the view where the page keeps the viewer, in the window, on a connection of its own', async () => {
    const shell = await shellHarness();
    // Before an engine is open, the viewer is only remembered.
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 10, y: 20, width: 640, height: 360 });
    await openIn(shell);
    const [main, view] = connections(shell);
    // The handle as the engine reads it: the 8 bytes of the window, in decimal, whole.
    expect(shell.window.getNativeWindowHandle).toHaveBeenCalled();
    expect(view.written.at(-1)).toMatchObject({ method: 'view.attach', params: { parent: '18446744069414588980', x: 10, y: 20, width: 640, height: 360 } });
    expect(told(shell).at(-1)).toEqual({ kind: 'attached', session: 1, monitor: 'source', adapter: null, backend: null });
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 0, y: 0, width: 800, height: 450 });
    expect(view.written.at(-1)).toMatchObject({ method: 'view.place', params: { monitor: 'source', x: 0, y: 0, width: 800, height: 450 } });
    await shell.invoke('engine-view-show', { monitor: 'source', shown: false });
    expect(view.written.at(-1)).toMatchObject({ method: 'view.show', params: { shown: false } });
    const sent = view.written.length;
    await shell.invoke('engine-view-show', { monitor: 'source', shown: false });
    expect(view.written.length).toBe(sent);
    // The page may move the view with a call too, which the shell remembers as well.
    expect(await shell.invoke('engine-call', { method: 'view.place', params: { monitor: 'source', x: 1, y: 2, width: 3, height: 4 } })).toEqual({ ok: true, result: {} });
    expect(view.written.at(-1)).toMatchObject({ method: 'view.place', params: { monitor: 'source', x: 1, y: 2, width: 3, height: 4 } });
    // Nothing of the view goes on the main connection.
    expect(main.methods().filter(method => method?.startsWith('view.'))).toEqual([]);
    // Whole pixels of the screen, at or after the corner, and no larger than the engine draws.
    for (const rect of [
      { x: -1, y: 0, width: 1, height: 1 }, { x: 0.5, y: 0, width: 1, height: 1 }, { x: 0, y: 0, width: 16_385, height: 1 },
      { x: 0, y: 0, width: 1, height: '1' }, { x: 0, y: 0, width: 1 }, null, 'rect', { x: 40_000, y: 0, width: 1, height: 1 },
    ]) {
      expect(() => shell.invoke('engine-view-rect', rect)).toThrow('whole pixels');
    }
    for (const asked of [{ shown: 'no' }, {}, null]) expect(() => shell.invoke('engine-view-show', asked)).toThrow('shown or not');
    expect(view.written.length).toBe(sent + 1);
  });

  it('makes the view where the viewer is once it is made, and hides it there if it was hidden meanwhile', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [, view] = connections(shell);
    const server = shell.engines.servers.get(view.address)!;
    server.answers.set('view.attach', () => 'hold');
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 1, y: 1, width: 100, height: 100 });
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 2, y: 2, width: 200, height: 200 });
    await shell.invoke('engine-view-show', { monitor: 'source', shown: false });
    expect(view.methods().filter(method => method === 'view.attach')).toHaveLength(1);
    server.answerHeld('view.attach', { result: { adapter: 'NVIDIA GeForce RTX 4080', backend: 'Dx12' } });
    await settledAll();
    expect(view.methods().slice(-3)).toEqual(['view.attach', 'view.show', 'view.place']);
    expect(view.written.at(-1)).toMatchObject({ params: { x: 2, y: 2, width: 200, height: 200 } });
    expect(told(shell).at(-1)).toEqual({ kind: 'attached', session: 1, monitor: 'source', adapter: 'NVIDIA GeForce RTX 4080', backend: 'Dx12' });
  });

  it('makes no view while the page keeps it hidden, and hides one made meanwhile before it says so', async () => {
    const shell = await shellHarness();
    await shell.invoke('engine-view-show', { monitor: 'source', shown: false });
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 0, y: 0, width: 320, height: 180 });
    await openIn(shell);
    const [, view] = connections(shell);
    await settledAll();
    // A view is made shown: none is made while something lies over the viewer.
    expect(view.methods().filter(method => method?.startsWith('view.'))).toEqual([]);
    const server = shell.engines.servers.get(view.address)!;
    server.answers.set('view.attach', () => 'hold');
    await shell.invoke('engine-view-show', { monitor: 'source', shown: true });
    expect(view.methods().filter(method => method === 'view.attach')).toHaveLength(1);
    // Something comes to lie over it while it is made: it is hidden before the page is told of it.
    await shell.invoke('engine-view-show', { monitor: 'source', shown: false });
    const toldBefore = told(shell).length;
    server.answerHeld('view.attach', { result: { adapter: null, backend: null } });
    await settledAll();
    expect(view.methods().slice(-2)).toEqual(['view.attach', 'view.show']);
    expect(view.written.at(-1)).toMatchObject({ params: { shown: false } });
    expect(told(shell).slice(toldBefore)).toEqual([{ kind: 'attached', session: 1, monitor: 'source', adapter: null, backend: null }]);
  });

  it('makes the view again for an engine that is opened anew, and where its window was let go', async () => {
    const shell = await shellHarness();
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 0, y: 0, width: 320, height: 180 });
    const { cwd } = await openIn(shell);
    await shell.invoke('engine-close');
    await shell.invoke('engine-open', { cwd });
    await settledAll();
    const views = connections(shell).filter((_, at) => at % 2 === 1);
    expect(views.map(socket => socket.methods().filter(method => method === 'view.attach').length)).toEqual([1, 1]);
    // A view whose window is gone is made again where the page keeps the viewer.
    const [, view] = connections(shell).slice(2);
    shell.engines.servers.get(view.address)!.answers.set('view.place', () => ({ error: { code: -32003, message: 'the view is gone', data: { reason: 'gone' } } }));
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 5, y: 5, width: 320, height: 180 });
    await settledAll();
    expect(view.methods().slice(-2)).toEqual(['view.place', 'view.attach']);
    expect(view.written.at(-1)).toMatchObject({ params: { x: 5, y: 5 } });
  });

  it('starts no engine outside Windows and macOS, refuses every request for one, and keeps the menu of macOS', async () => {
    const mac = await shellHarness(undefined, {}, { platform: 'darwin' });
    expect(mac.window.removeMenu).not.toHaveBeenCalled();
    {
      const elsewhere = await shellHarness(undefined, {}, { platform: 'linux' });
      elsewhere.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
      const cwd = await elsewhere.select('/film');
      await expect(elsewhere.invoke('engine-open', { cwd })).rejects.toThrow('The editing studio runs only on Windows and macOS.');
      for (const [name, asked] of [
        ['engine-call', { method: 'project.get' }],
        ['engine-import', {}],
        ['engine-still-import', {}],
        ['engine-import-apple-library', { language: 'en' }],
        ['engine-import-photo-folder', { language: 'en' }],
        ['engine-cancel-photo-import', {}],
        ['engine-still-export', { stills: ['s1'] }],
        ['engine-photo-export', { photos: ['p1'], format: 'jpeg' }],
        ['engine-render', { timeline: 't1', codec: 'hevc', quality: 'high', subtitle_tracks: [] }],
        ['engine-view-rect', { monitor: 'source', x: 0, y: 0, width: 400, height: 180 }],
        ['engine-view-show', { monitor: 'source', shown: true }],
      ] as const) {
        await expect(Promise.resolve().then(() => elsewhere.invoke(name, asked))).rejects.toThrow('only on Windows and macOS');
      }
      await settledAll();
      expect(elsewhere.engines.children).toEqual([]);
      expect(connections(elsewhere)).toEqual([]);
      expect(elsewhere.dialog.showOpenDialog).toHaveBeenCalledTimes(1);
      expect(elsewhere.dialog.showSaveDialog).not.toHaveBeenCalled();
      // Closing what is not open is nothing.
      await expect(elsewhere.invoke('engine-close')).resolves.toBeUndefined();
    }
    // On Windows the window has no menu, which would take the top of its client area, and the studio opens.
    const windows = await shellHarness();
    expect(windows.window.removeMenu).toHaveBeenCalledOnce();
    await expect(openIn(windows)).resolves.toMatchObject({ answer: { session: 1, owned: true } });
    expect(windows.engines.children).toHaveLength(1);
  });

  it('opens the studio on macOS, and shows its view there by the number of its context', async () => {
    // The host of native/view-host lays the engine's layer over the page.
    const host = { host: vi.fn(), unhost: vi.fn() };
    const hostPath = path.resolve(path.dirname(mainPath), '../build/view-host/view_host.node');
    const shell = await shellHarness(undefined, {}, { platform: 'darwin', modules: { [hostPath]: host } });
    shell.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
    await openIn(shell);
    const [, view] = connections(shell);
    shell.engines.servers.get(view.address)!.answers.set('view.attach', () => ({
      result: { adapter: 'Apple M4', backend: 'Metal', compiler: null, ca_context: 4242 },
    }));
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 10, y: 20, width: 640, height: 360 });
    await settledAll();
    // It is hosted in the window whose handle the engine was given.
    expect(host.host).toHaveBeenCalledOnce();
    const [handle, monitor, context] = host.host.mock.calls[0];
    const attach = view.written.find(request => request.method === 'view.attach');
    expect([(handle as Buffer).readBigUInt64LE(0).toString(), monitor, context]).toEqual([attach?.params.parent, 'source', 4242]);
    expect(told(shell).at(-1)).toEqual({ kind: 'attached', session: 1, monitor: 'source', adapter: 'Apple M4', backend: 'Metal' });
    // The views of an engine that is closed are gone with it: nothing is hosted any more.
    await shell.invoke('engine-close');
    expect(host.unhost.mock.calls.map(([, which]) => which)).toEqual(['source', 'timeline']);

    // Without the host the view cannot be seen: the page is told why, and how it comes back, in place of a missing module.
    for (const packaged of [false, true]) {
      const without = await shellHarness(undefined, {}, { platform: 'darwin', packaged, modules: { [hostPath]: host } });
      without.absent.add(hostPath);
      without.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
      await openIn(without);
      const [, seen] = connections(without);
      without.engines.servers.get(seen.address)!.answers.set('view.attach', () => ({
        result: { adapter: 'Apple M4', backend: 'Metal', compiler: null, ca_context: 4242 },
      }));
      await without.invoke('engine-view-rect', { monitor: 'source', x: 10, y: 20, width: 640, height: 360 });
      await settledAll();
      expect(told(without).at(-1)).toEqual({
        kind: 'error', session: 1, monitor: 'source', code: null, data: null,
        message: packaged
          ? 'The view could not be shown in the window: the host of the view is missing from this installation; install Clavilux again'
          : 'The view could not be shown in the window: the host of the view is not built; run `node scripts/build-view-host.mjs` in desktop',
      });
    }
    expect(host.host).toHaveBeenCalledOnce();
  });

  it('on macOS tells the engine what the screen of the window says of its extended dynamic range, as it changes', async () => {
    // What the screen says, as the host of the views reads it of the window (NSScreen).
    let said: { current: number; potential: number; reference: number } | null = { current: 1, potential: 16, reference: 0 };
    const host = { host: vi.fn(), unhost: vi.fn(), screen: vi.fn(() => said) };
    const hostPath = path.resolve(path.dirname(mainPath), '../build/view-host/view_host.node');
    const shell = await shellHarness(undefined, {}, { platform: 'darwin', modules: { [hostPath]: host } });
    shell.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
    await openIn(shell);
    const [, view] = connections(shell);
    shell.engines.servers.get(view.address)!.answers.set('view.attach', () => ({
      result: { adapter: 'Apple M4', backend: 'Metal', compiler: null, ca_context: 4242 },
    }));
    const screens = () => view.written.filter(request => request.method === 'view.screen').map(request => request.params);
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 10, y: 20, width: 640, height: 360 });
    await settledAll();
    // Read of the window that the view is hosted in, and told once the view is shown.
    const [handle] = host.screen.mock.calls[0] as unknown as [Buffer];
    expect(handle).toBe(host.host.mock.calls[0][0]);
    expect(view.methods().slice(-2)).toEqual(['view.attach', 'view.screen']);
    expect(screens()).toEqual([{ edr: { current: 1, potential: 16, reference: 0 } }]);
    // Looked at once a second: told again only as it changes, to a hundredth.
    shell.again(1000);
    await settledAll();
    expect(screens()).toHaveLength(1);
    said = { current: 3.2000000476837158, potential: 16, reference: 0 };
    shell.again(1000);
    await settledAll();
    expect(screens().at(-1)).toEqual({ edr: { current: 3.2, potential: 16, reference: 0 } });
    // A window on no screen, then on one of SDR.
    said = null;
    shell.again(1000);
    await settledAll();
    expect(screens().at(-1)).toEqual({ edr: null });
    said = { current: 1, potential: 1, reference: 0 };
    shell.again(1000);
    await settledAll();
    expect(screens()).toHaveLength(4);
    // A screen that cannot be read is told nothing of.
    host.screen.mockImplementationOnce(() => { throw new Error('The handle is not of a view of this process.'); });
    shell.again(1000);
    await settledAll();
    expect(screens()).toHaveLength(4);
    // Once the engine is closed, the screen is looked at no more.
    await shell.invoke('engine-close');
    shell.again(1000);
    const looked = host.screen.mock.calls.length;
    shell.again(1000);
    expect(host.screen.mock.calls.length).toBe(looked);
    expect([...shell.repeated.values()].some(one => one.ms === 1000)).toBe(false);

    // On Windows the engine reads the monitor itself: nothing is told of it.
    const windows = await shellHarness();
    await openIn(windows);
    const [, seen] = connections(windows);
    await windows.invoke('engine-view-rect', { monitor: 'source', x: 10, y: 20, width: 640, height: 360 });
    await settledAll();
    expect(seen.methods()).toContain('view.attach');
    expect(seen.methods()).not.toContain('view.screen');
  });

  it('in a package of macOS tells its service of the engine that it brings, and opens the studio with it', async () => {
    const brought = path.join(resources, 'engine', 'clavilux-engine');
    const mac = await shellHarness(undefined, { PATH: '/usr/bin:/bin:/usr/sbin:/sbin' }, { platform: 'darwin', packaged: true });
    const cwd = await mac.select('/film');
    await mac.invoke('start', { cwd });
    // The agent edits video with it: the service is told where it lies in the package.
    expect(mac.spawn.mock.calls.at(-1)![2].env.CLAVILUX_ENGINE).toBe(brought);
    mac.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
    await expect(mac.invoke('engine-open', { cwd })).resolves.toMatchObject({ session: 1, owned: true });
    await settledAll();
    expect(mac.engines.children).toHaveLength(1);
    expect(mac.engines.children[0].program).toBe(brought);
    // A package without it tells the service of none.
    const without = await shellHarness(undefined, { PATH: '/usr/bin:/bin:/usr/sbin:/sbin' }, { platform: 'darwin', packaged: true });
    without.absent.add(brought);
    await without.invoke('start', { cwd: await without.select('/film') });
    expect(without.spawn.mock.calls.at(-1)![2].env).not.toHaveProperty('CLAVILUX_ENGINE');
  });

  it('reaches the engine of an agent that has the project open, and says that it has no view', async () => {
    const shell = await shellHarness();
    const cwd = await shell.select('/film');
    const agents = shell.engines.serve('\\\\.\\pipe\\clavilux-engine-fedcba9876543210', studioOf(cwd), 31);
    agents.answers.set('view.attach', () => ({ error: { code: -32601, message: 'no such method' } }));
    shell.engines.starts.push({ held: agents.address });
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 0, y: 0, width: 320, height: 180 });
    await expect(shell.invoke('engine-open', { cwd })).resolves.toMatchObject({ owned: false, pid: 31 });
    await settledAll();
    expect(told(shell).at(-1)).toMatchObject({ kind: 'unsupported', reason: 'headless' });
    // Closing lets go of its connections, and leaves that engine to its agent.
    await shell.invoke('engine-close');
    await settledAll();
    expect(agents.sockets.every(socket => socket.destroyed)).toBe(true);
    expect(shell.engines.servers.has(agents.address)).toBe(true);
    expect(told(shell).at(-1)).toMatchObject({ kind: 'exited', expected: true });
  });

  it('tells the page why the engine could not start', async () => {
    const shell = await shellHarness();
    shell.engines.starts.push({ error: 'project.json cannot be read: expected value at line 1' });
    const cwd = await shell.select('/film');
    await expect(shell.invoke('engine-open', { cwd })).rejects.toThrow('project.json cannot be read');
    expect(told(shell)).toEqual([{ kind: 'error', session: 1, message: 'project.json cannot be read: expected value at line 1' }]);
    // A CLAVILUX_ENGINE that is no whole path is no engine.
    const relative = await shellHarness(undefined, { CLAVILUX_ENGINE: 'clavilux-engine.exe' });
    await expect(relative.invoke('engine-open', { cwd: await relative.select('/film') }))
      .rejects.toThrow('CLAVILUX_ENGINE names the engine program by a path that is not whole, which is not taken: clavilux-engine.exe');
    const none = await shellHarness();
    none.absent.add(builtEngine());
    none.absent.add(builtEngine().replace(`${path.sep}release${path.sep}`, `${path.sep}debug${path.sep}`));
    await expect(none.invoke('engine-open', { cwd: await none.select('/film') })).rejects.toThrow('There is no engine program');
    expect(relative.engines.children).toEqual([]);
  });

  it('tells the page what the pointer over the viewer does over the connection of the view, and a page loaded again which view takes it', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    const [main, view] = connections(shell);
    const server = shell.engines.servers.values().next().value!;
    // What the pointer did goes on the connection of the view: a drag follows the hand while the
    // main connection answers a long request.
    const input = { monitor: 'timeline', events: [{ kind: 'move', buttons: [], x: 1, y: 2, shift: false, ctrl: false, alt: false }] };
    expect(await shell.invoke('engine-call', { method: 'view.input', params: input, expectedSession: 1 })).toEqual({ ok: true, result: {} });
    expect(view.written.at(-1)).toMatchObject({ method: 'view.input', params: input });
    expect(main.methods()).not.toContain('view.input');
    // Not of a session that is no longer open.
    expect(await shell.invoke('engine-call', { method: 'view.input', params: input, expectedSession: 7 }))
      .toMatchObject({ ok: false, error: { data: { reason: 'stale_session' } } });
    const taken = (events: any[]) => events.filter(event => event.kind === 'notification' && event.method === 'view.pointer_taken');
    server.notify('view.pointer_taken', { monitor: 'timeline', on: true, cursor: 'crosshair' });
    server.notify('view.pointer_taken', { monitor: 'source', on: true, cursor: 'move' });
    server.notify('view.pointer_taken', { monitor: 'source', on: false, cursor: null });
    await settledAll();
    expect(taken(told(shell))).toHaveLength(3);
    // A page loaded again is told which view takes the pointer as it opens the project again.
    loadedAgain(shell);
    let before = told(shell).length;
    await shell.invoke('engine-open', { cwd });
    expect(taken(told(shell).slice(before))).toEqual([
      { kind: 'notification', session: 1, method: 'view.pointer_taken', params: { monitor: 'timeline', on: true, cursor: 'crosshair' } },
    ]);
    // Let go, it is told no more.
    server.notify('view.pointer_taken', { monitor: 'timeline', on: false, cursor: null });
    await settledAll();
    loadedAgain(shell);
    before = told(shell).length;
    await shell.invoke('engine-open', { cwd });
    expect(taken(told(shell).slice(before))).toEqual([]);
    // Nor of an engine that ended.
    server.notify('view.pointer_taken', { monitor: 'timeline', on: true, cursor: 'arrow' });
    await settledAll();
    shell.engines.children[0].end(1);
    await settledAll();
    before = told(shell).length;
    await shell.invoke('engine-open', { cwd });
    await settledAll();
    expect(taken(told(shell).slice(before))).toEqual([]);
  });

  it('tells the page that the engine ended, and opens it again when it is asked', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    shell.engines.children[0].end(1);
    await settledAll();
    expect(told(shell).at(-1)).toEqual({ kind: 'exited', session: 1, expected: false, code: 1, signal: null });
    expect(await shell.invoke('engine-call', { method: 'project.get' })).toMatchObject({ ok: false });
    await expect(shell.invoke('engine-open', { cwd })).resolves.toMatchObject({ session: 2, owned: true });
    expect(shell.engines.children).toHaveLength(2);
  });

  it('closes the engine with the window, and before the application quits', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [child] = shell.engines.children;
    shell.window.emit('closed');
    await settledAll();
    expect(child.stdin.end).toHaveBeenCalledOnce();
    expect(told(shell).at(-1)).toMatchObject({ kind: 'exited', expected: true });
    const quitting = await shellHarness();
    await openIn(quitting);
    quitting.app.emit('window-all-closed');
    expect(quitting.app.quit).not.toHaveBeenCalled();
    await settledAll();
    expect(quitting.engines.children[0].exitCode).toBe(0);
    expect(quitting.app.quit).toHaveBeenCalled();
    // However the application ends, the stdin of its engine is closed.
    const ending = await shellHarness();
    await openIn(ending);
    ending.app.emit('will-quit');
    expect(ending.engines.children[0].stdin.end).toHaveBeenCalled();
  });

  it('kills an engine that does not end when its stdin is closed', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      const shell = await shellHarness();
      const cwd = await shell.select('/film');
      const opening = shell.invoke('engine-open', { cwd });
      await vi.advanceTimersByTimeAsync(10);
      await opening;
      const [child] = shell.engines.children;
      child.stubborn = true;
      const closing = shell.invoke('engine-close');
      await vi.advanceTimersByTimeAsync(4_900);
      expect(child.exitCode).toBeNull();
      expect(shell.spawn.mock.calls.some(([, args]) => args.includes('/pid'))).toBe(false);
      await vi.advanceTimersByTimeAsync(200);
      // As the shell ends what it starts: taskkill, with what the engine started.
      expect(shell.spawn.mock.calls.find(([, args]) => args.includes('/pid')))
        .toEqual(['taskkill.exe', ['/pid', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' }]);
      await vi.advanceTimersByTimeAsync(10);
      await closing;
      expect(child.exitCode).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('gives the service the engine of the window, and the engine the libraries of FFmpeg', async () => {
    const ffmpeg = path.resolve('/ffmpeg');
    const named = path.resolve('/builds/clavilux-engine.exe');
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python, CLAVILUX_ENGINE: named, FFMPEG_DIR: ffmpeg, Path: 'C:\\Windows' });
    await shell.invoke('start', { cwd: await shell.select('/film') });
    expect(shell.spawn.mock.calls.at(-1)![2].env).toMatchObject({ CLAVILUX_ENGINE: named, FFMPEG_DIR: ffmpeg });
    await openIn(shell);
    const [child] = shell.engines.children;
    expect(child.program).toBe(named);
    // Windows writes it Path, and the libraries go first, before any other build of libav on it.
    expect(child.options.env.Path).toBe(`${path.join(ffmpeg, 'bin')}${path.delimiter}C:\\Windows`);
    expect(child.options.env).not.toHaveProperty('PATH');
    // In development the ffmpeg of that build makes the proxies (a release engine looks only beside itself)...
    // The shell of the harness is on Windows, whatever system runs the tests.
    const ffmpegProgram = 'ffmpeg.exe';
    expect(child.options.env.CLAVILUX_PROXY_FFMPEG).toBe(path.join(ffmpeg, 'bin', ffmpegProgram));
    // ...unless another is named.
    const other = path.resolve('/tools/ffmpeg.exe');
    const named2 = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python, CLAVILUX_ENGINE: named, FFMPEG_DIR: ffmpeg, CLAVILUX_PROXY_FFMPEG: other });
    await openIn(named2);
    expect(named2.engines.children[0].options.env.CLAVILUX_PROXY_FFMPEG).toBe(other);
    // Without a name, the newest build of the repository.
    const built = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python });
    await built.invoke('start', { cwd: await built.select('/film') });
    expect(built.spawn.mock.calls.at(-1)![2].env.CLAVILUX_ENGINE).toBe(builtEngine());
    // A package brings its engine, with its libraries beside it.
    const packaged = await shellHarness(undefined, { PATH: 'C:\\Windows' }, { packaged: true });
    await openIn(packaged);
    const brought = path.join(resources, 'engine', 'clavilux-engine.exe');
    expect(packaged.engines.children[0].program).toBe(brought);
    expect(packaged.engines.children[0].options.env.PATH).toBe(`${path.dirname(brought)}${path.delimiter}C:\\Windows`);
    // A package's engine finds the ffmpeg beside itself, and is told of none.
    expect(packaged.engines.children[0].options.env).not.toHaveProperty('CLAVILUX_PROXY_FFMPEG');
  });

  it('starts every engine with FXC until the terms of the DirectX Shader Compiler beside it are accepted, and asks for them once', async () => {
    const terms = path.resolve(path.dirname(mainPath), '..', 'THIRD_PARTY_DXC.md');
    const written = '<!--\nFor maintainers.\n-->\n\n## DirectX Shader Compiler\n\n- **Terms for you.** As Microsoft asks.\n';
    const shell = await shellHarness(undefined, { PATH: 'C:\\Windows' }, { packaged: true });
    shell.files.set(terms, written);
    // Nothing was chosen: the terms are shown without the note for maintainers and the heading, and engines compile with FXC.
    expect(shell.invoke('dxc')).toEqual({ brought: true, choice: null, terms: '- **Terms for you.** As Microsoft asks.' });
    await shell.invoke('start', { cwd: await shell.select('/film') });
    expect(shell.spawn.mock.calls.at(-1)![2].env.CLAVILUX_DX12_COMPILER).toBe('fxc');
    await openIn(shell);
    expect(shell.engines.children[0].options.env.CLAVILUX_DX12_COMPILER).toBe('fxc');
    // Accepted, it is kept, and the next start of the service hands its engines no word of FXC.
    expect(shell.invoke('set-dxc', 'accepted')).toEqual({ brought: true, choice: 'accepted', terms: '- **Terms for you.** As Microsoft asks.' });
    expect(shell.preferences().dxc).toBe('accepted');
    await shell.invoke('start', { cwd: await shell.select('/film') });
    expect(shell.spawn.mock.calls.at(-1)![2].env).not.toHaveProperty('CLAVILUX_DX12_COMPILER');
    // Declined, engines compile with FXC again.
    expect(shell.invoke('set-dxc', 'declined')).toMatchObject({ choice: 'declined' });
    await shell.invoke('start', { cwd: await shell.select('/film') });
    expect(shell.spawn.mock.calls.at(-1)![2].env.CLAVILUX_DX12_COMPILER).toBe('fxc');
    // Only the two answers are taken, and only from the page.
    expect(() => shell.invoke('set-dxc', 'yes')).toThrow('can only be accepted or declined');
    expect(() => shell.handlers.get('clavilux:set-dxc')!(shell.unrelated, 'accepted')).toThrow('IPC sender');
    expect(shell.preferences().dxc).toBe('declined');
    // What was kept holds at the next start; an engine of an accepted choice finds the compiler beside itself.
    const accepted = await shellHarness(JSON.stringify({ dxc: 'accepted' }), { PATH: 'C:\\Windows' }, { packaged: true });
    await openIn(accepted);
    expect(accepted.engines.children[0].options.env).not.toHaveProperty('CLAVILUX_DX12_COMPILER');
    expect((await shellHarness(JSON.stringify({ dxc: 'yes' }), {}, { packaged: true })).invoke('dxc')).toMatchObject({ choice: null });
    // Terms that cannot be read are none to show.
    expect(accepted.invoke('dxc')).toEqual({ brought: true, choice: 'accepted', terms: null });
    // Without both of its files beside the engine, or on a Mac, there is nothing to ask and nothing to tell an engine.
    const without = await shellHarness(undefined, { PATH: 'C:\\Windows' }, { packaged: true });
    without.absent.add(path.join(resources, 'engine', 'dxil.dll'));
    expect(without.invoke('dxc')).toEqual({ brought: false, choice: null, terms: null });
    await openIn(without);
    expect(without.engines.children[0].options.env).not.toHaveProperty('CLAVILUX_DX12_COMPILER');
    const mac = await shellHarness(undefined, {}, { platform: 'darwin', packaged: true });
    expect(mac.invoke('dxc')).toMatchObject({ brought: false });
  });

  it('gives the agent of a package the ffmpeg beside its engine, and in development only what the environment names', async () => {
    const packaged = await shellHarness(undefined, {}, { packaged: true });
    await packaged.invoke('start', { cwd: await packaged.select('/film') });
    expect(packaged.spawn.mock.calls.at(-1)![2].env.CLAVILUX_FFMPEG_DIR).toBe(path.join(resources, 'engine'));
    const development = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python });
    await development.invoke('start', { cwd: await development.select('/film') });
    expect(development.spawn.mock.calls.at(-1)![2].env).not.toHaveProperty('CLAVILUX_FFMPEG_DIR');
    const named = path.resolve('/tools/ffmpeg');
    const told = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python, CLAVILUX_FFMPEG_DIR: named });
    await told.invoke('start', { cwd: await told.select('/film') });
    expect(told.spawn.mock.calls.at(-1)![2].env.CLAVILUX_FFMPEG_DIR).toBe(named);
  });

  it('keeps once a copy of the preferences that a version before 0.2.0 wrote, and never writes over it', async () => {
    const older = path.resolve('/clavilux-test/userData/preferences.0.1.10.json');
    const kept = JSON.stringify({ theme: 'moonwhite', recent: [], petOn: true });
    const shell = await shellHarness(kept);
    expect(shell.files.get(older)).toBe(kept);
    // A version that wrote its own version into them is this one or newer: nothing is copied.
    shell.invoke('set-theme', 'moonveil');
    expect(shell.preferences().version).toBe('0.1.2');
    shell.files.delete(older);
    shell.inShell('backUpOlderPreferences()');
    expect(shell.files.has(older)).toBe(false);
    // A copy that is there already stays as it is.
    shell.files.set(preferencesFile, kept);
    shell.files.set(older, 'the first copy');
    shell.inShell('backUpOlderPreferences()');
    expect(shell.files.get(older)).toBe('the first copy');
    // Without preferences, as at the first start of all, there is nothing to copy.
    const first = await shellHarness();
    expect(first.files.has(older)).toBe(false);
  });

  it('tells a page that was loaded again how the view stands, and hides the view until it says where the viewer is', async () => {
    const shell = await shellHarness();
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 0, y: 0, width: 320, height: 180 });
    const { cwd } = await openIn(shell);
    const [, view] = connections(shell);
    await shell.invoke('engine-view-show', { monitor: 'source', shown: false });
    // The page is loaded again: the native view would stay over it.
    loadedAgain(shell);
    // Hidden already; nothing more is sent.
    expect(view.methods().filter(method => method === 'view.show')).toHaveLength(1);
    await shell.invoke('engine-view-show', { monitor: 'source', shown: true });
    loadedAgain(shell);
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: false, isSameDocument: false });
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: true });
    expect(view.methods().filter(method => method === 'view.show')).toHaveLength(1);
    // The new page opens its project again, and hears how the view stands.
    await shell.invoke('engine-open', { cwd });
    expect(told(shell).slice(-2)).toEqual([
      expect.objectContaining({ kind: 'opened', session: 1 }), { kind: 'attached', session: 1, monitor: 'source', adapter: null, backend: null },
    ]);
    // Shown again only once it says where the viewer is: made anew there, as for the first page.
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 0, y: 0, width: 330, height: 180 });
    await settledAll();
    expect(view.methods().filter(method => method === 'view.attach')).toHaveLength(2);
    expect(view.written.at(-1)).toMatchObject({ method: 'view.attach', params: { monitor: 'source', x: 0, y: 0, width: 330, height: 180 } });
    expect(told(shell).at(-1)).toEqual({ kind: 'attached', session: 1, monitor: 'source', adapter: null, backend: null });
    // A page that crashed is the same.
    shell.window.webContents.emit('render-process-gone', {}, { reason: 'crashed' });
    expect(view.written.at(-1)).toMatchObject({ method: 'view.show', params: { shown: false } });
  });

  it('makes the view anew for a page that was loaded again, where its viewer says it lies as it is mounted, and shows the old one no more', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    const [, view] = connections(shell);
    const rect = { x: 650, y: 20, width: 640, height: 360 };
    // What a viewer of the page says as it is mounted (`useViewerRect`): hidden until it is told,
    // where it lies at the next frame, and shown.
    const mount = async () => {
      await shell.invoke('engine-view-show', { monitor: 'timeline', shown: false });
      await shell.invoke('engine-view-rect', { monitor: 'timeline', ...rect });
      await shell.invoke('engine-view-show', { monitor: 'timeline', shown: true });
      await settledAll();
    };
    const attached = () => view.written.filter(request => request.method === 'view.attach' && request.params.monitor === 'timeline');
    await mount();
    expect(attached()).toHaveLength(1);
    // The page is loaded again: the view is hidden while it loads, and nothing more is asked of it.
    const before = view.written.length;
    loadedAgain(shell);
    expect(view.written.slice(before)).toEqual([expect.objectContaining({ method: 'view.show', params: { monitor: 'timeline', shown: false } })]);
    // The page that goes hides what it showed; the new one opens its project again, and its viewer
    // is mounted where the first one lay.
    await shell.invoke('engine-view-show', { monitor: 'timeline', shown: false });
    await shell.invoke('engine-open', { cwd });
    await mount();
    // Made anew there, as on the first page: the view kept hidden through the load is shown no more.
    expect(attached()).toHaveLength(2);
    expect(attached()[1].params).toMatchObject(rect);
    expect(view.written.slice(before).filter(request => request.method === 'view.show' && request.params.shown === true)).toEqual([]);
    expect(told(shell).at(-1)).toEqual({ kind: 'attached', session: 1, monitor: 'timeline', adapter: null, backend: null });
    // Hidden and moved as before once it is made.
    await shell.invoke('engine-view-show', { monitor: 'timeline', shown: false });
    await shell.invoke('engine-view-rect', { monitor: 'timeline', ...rect, x: 660 });
    await shell.invoke('engine-view-show', { monitor: 'timeline', shown: true });
    expect(view.methods().slice(-3)).toEqual(['view.show', 'view.place', 'view.show']);
    expect(attached()).toHaveLength(2);
    // A page that crashed and is loaded again is the same.
    shell.window.webContents.emit('render-process-gone', {}, { reason: 'crashed' });
    expect(view.written.at(-1)).toMatchObject({ method: 'view.show', params: { monitor: 'timeline', shown: false } });
    loadedAgain(shell);
    await mount();
    expect(attached()).toHaveLength(3);
  });

  it('keeps the view of a page whose navigation was stopped, shown where it was', async () => {
    const shell = await shellHarness();
    await openIn(shell);
    const [, view] = connections(shell);
    const rect = { x: 650, y: 20, width: 640, height: 360 };
    await shell.invoke('engine-view-show', { monitor: 'timeline', shown: false });
    await shell.invoke('engine-view-rect', { monitor: 'timeline', ...rect });
    await shell.invoke('engine-view-show', { monitor: 'timeline', shown: true });
    await settledAll();
    const before = view.written.length;
    // The page asks to be loaded again itself (`location.reload()`), or follows a link: the
    // navigation starts, and the window, which goes to no other page, stops it. Nothing is hidden.
    shell.window.webContents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false });
    await settledAll();
    expect(view.written.slice(before)).toEqual([]);
    // The page is there as it was: its viewer moves, and the view is moved, not made again.
    await shell.invoke('engine-view-rect', { monitor: 'timeline', ...rect, x: 660 });
    await settledAll();
    expect(view.methods().slice(before)).toEqual(['view.place']);
  });

  it('makes anew a view that was being made as the page was loaded again', async () => {
    const shell = await shellHarness();
    const { cwd } = await openIn(shell);
    const [, view] = connections(shell);
    const server = shell.engines.servers.get(view.address)!;
    const attaches = () => view.methods().filter(method => method === 'view.attach').length;
    server.answers.set('view.attach', () => 'hold');
    await shell.invoke('engine-view-rect', { monitor: 'timeline', x: 1, y: 1, width: 100, height: 100 });
    expect(attaches()).toBe(1);
    // The page is loaded again before the view is made: it is hidden as soon as it is.
    loadedAgain(shell);
    server.answerHeld('view.attach', { result: { adapter: null, backend: null } });
    await settledAll();
    expect(view.written.at(-1)).toMatchObject({ method: 'view.show', params: { monitor: 'timeline', shown: false } });
    // The new page has it made anew where its viewer lies.
    server.answers.delete('view.attach');
    await shell.invoke('engine-open', { cwd });
    await shell.invoke('engine-view-rect', { monitor: 'timeline', x: 2, y: 2, width: 100, height: 100 });
    await settledAll();
    expect(attaches()).toBe(2);
    expect(view.written.at(-1)).toMatchObject({ method: 'view.attach', params: { monitor: 'timeline', x: 2, y: 2 } });
  });

  it('takes no late word of a view that was made before for the one there is', async () => {
    const shell = await shellHarness();
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 0, y: 0, width: 320, height: 180 });
    await openIn(shell);
    const [, view] = connections(shell);
    const server = shell.engines.servers.get(view.address)!;
    // Two moves go out; the first is answered that the view is gone, which makes it again.
    server.answers.set('view.place', () => 'hold');
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 1, y: 0, width: 320, height: 180 });
    await shell.invoke('engine-view-rect', { monitor: 'source', x: 2, y: 0, width: 320, height: 180 });
    const gone = { error: { code: -32003, message: 'the view is gone', data: { reason: 'gone' } } };
    server.answerHeld('view.place', gone);
    await settledAll();
    expect(view.methods().filter(method => method === 'view.attach')).toHaveLength(2);
    // The second, about the view before, says so late: no third view is made for it.
    server.answerHeld('view.place', gone);
    await settledAll();
    expect(view.methods().filter(method => method === 'view.attach')).toHaveLength(2);
  });

  it('takes the project over from the headless engine of an agent, and tells the page', async () => {
    const shell = await shellHarness();
    const cwd = await shell.select('/film');
    const agents = shell.engines.headless('\\\\.\\pipe\\clavilux-engine-fedcba9876543210', studioOf(cwd), 31, shell.running);
    shell.engines.starts.push({ held: agents.address });
    await expect(shell.invoke('engine-open', { cwd })).resolves.toMatchObject({ session: 1, owned: true });
    expect(agents.sockets[0].methods()).toEqual(['hello', 'engine.yield']);
    // What that engine tells its clients as it yields comes too, before the project is opened.
    expect(told(shell).map(event => event.method ?? event.kind)).toEqual(['taking-over', 'engine.yielding', 'opened']);
    expect(told(shell)[0]).toEqual({ kind: 'taking-over', session: 1, pid: 31 });
  });

  it('gives back the keys that the menu gave: zoom and full screen, and from source the tools of the page', async () => {
    const press = (shell: Shell, input: Record<string, unknown>) => {
      const event = { preventDefault: vi.fn() };
      shell.window.webContents.emit('before-input-event', event, { type: 'keyDown', control: false, shift: false, alt: false, meta: false, ...input });
      return event.preventDefault.mock.calls.length === 1;
    };
    // The page did not take the key: it hands it back, as the shell describes keys.
    const left = (shell: Shell, input: Record<string, unknown>) => shell.invoke('left-key', { control: false, shift: false, alt: false, meta: false, code: '', ...input });
    const shell = await shellHarness();
    const page = shell.window.webContents;
    // The keys that the studio uses go to the page first: the shell does nothing with them as they come.
    for (const input of [{ control: true, key: '=' }, { control: true, shift: true, key: '+' }, { control: true, key: '-' }, { control: true, key: '0' },
      { control: true, code: 'Numpad0', key: 'Insert' }, { key: 'F11' }, { key: 'F12' }]) {
      expect(press(shell, input)).toBe(false);
    }
    expect(page.setZoomFactor).not.toHaveBeenCalled();
    expect(shell.window.setFullScreen).not.toHaveBeenCalled();
    expect(page.toggleDevTools).not.toHaveBeenCalled();
    // Where the page left them, the shell does what the menu did.
    expect(left(shell, { control: true, key: '=' })).toBe(true);
    expect(left(shell, { control: true, shift: true, key: '+' })).toBe(true);
    expect(page.setZoomFactor.mock.calls).toEqual([[1.1], [1.25]]);
    // The page measures the viewer again: the pixels of the screen that it covers changed.
    expect(told(shell).at(-1)).toEqual({ kind: 'measure', session: null });
    expect(left(shell, { control: true, key: '-' })).toBe(true);
    expect(left(shell, { control: true, code: 'Numpad0', key: 'Insert' })).toBe(true);
    expect(page.setZoomFactor.mock.calls.slice(2)).toEqual([[1.1], [1]]);
    expect(left(shell, { key: 'F11' })).toBe(true);
    expect(shell.window.setFullScreen).toHaveBeenCalledWith(true);
    expect(left(shell, { key: 'F12' })).toBe(true);
    expect(page.toggleDevTools).toHaveBeenCalledTimes(1);
    // Loading again and the tools by Ctrl+Shift+I are the shell's at once, also where the page does not answer.
    expect(press(shell, { control: true, key: 'r' })).toBe(true);
    expect(page.reload).toHaveBeenCalledOnce();
    expect(press(shell, { control: true, shift: true, key: 'I' })).toBe(true);
    expect(page.toggleDevTools).toHaveBeenCalledTimes(2);
    // A page cannot have those done by handing them back, nor anything that the menu did not do.
    for (const input of [{ control: true, key: 'r' }, { control: true, shift: true, key: 'I' }, { key: 'a', control: true }, { key: '=', control: true, alt: true }, { key: '0' }, { key: 'F10' }]) {
      expect(left(shell, input)).toBe(false);
    }
    expect(page.reload).toHaveBeenCalledOnce();
    expect(page.toggleDevTools).toHaveBeenCalledTimes(2);
    // Other keys are the page's, and so is a key let go.
    for (const input of [{ key: 'a', control: true }, { key: '=', control: true, alt: true }, { key: 'F11', type: 'keyUp' }, { key: '0' }, { key: 'F10' }]) {
      expect(press(shell, input)).toBe(false);
    }
    // Only the window of the application hands keys back.
    await expect(Promise.resolve().then(() => shell.handlers.get('clavilux:left-key')!(shell.unrelated, { key: 'F11' }))).rejects.toThrow('IPC sender');
    // A package does not load its page again, nor show its tools.
    const packaged = await shellHarness(undefined, {}, { packaged: true });
    expect(press(packaged, { control: true, key: 'r' })).toBe(false);
    expect(left(packaged, { key: 'F12' })).toBe(false);
    expect(packaged.window.webContents.toggleDevTools).not.toHaveBeenCalled();
    expect(left(packaged, { control: true, key: '=' })).toBe(true);
    // macOS keeps its menu, and the keys are its own.
    const mac = await shellHarness(undefined, {}, { platform: 'darwin' });
    expect(mac.window.webContents.listenerCount('before-input-event')).toBe(0);
    expect(left(mac, { key: 'F11' })).toBe(false);
  });

  it('zooms the window out where the studio has less room than its pages are laid out for, and back to the step chosen', async () => {
    const shell = await shellHarness();
    const page = shell.window.webContents;
    // A window of 2560 by 1440 pixels of the screen, whose studio leaves 414 by 82 pixels of the page to the rest: there is room
    // enough at 100 % and at 150 %.
    shell.window.contentBounds = { x: 0, y: 0, width: 2560, height: 1440 };
    shell.say('clavilux:studio-room', { width: 2560, height: 1440, studioWidth: 2146, studioHeight: 1358 });
    expect(page.setZoomFactor).not.toHaveBeenCalled();
    const zoomIn = () => shell.invoke('left-key', { key: '+', code: '', control: true, shift: true, alt: false, meta: false });
    zoomIn(); zoomIn(); zoomIn();
    expect(page.getZoomFactor()).toBe(1.5);
    // The window is made smaller, to 1380 by 922: the zoom goes to the one at which the studio has 960 pixels of the page beside
    // the 414 of the rest, whatever zoom the page measured at.
    shell.window.contentBounds = { x: 0, y: 0, width: 1380, height: 922 };
    shell.say('clavilux:studio-room', { width: 920, height: 615, studioWidth: 506, studioHeight: 533 });
    expect(page.getZoomFactor()).toBeCloseTo(1380 / (960 + 414), 3);
    // Measured again at the zoom that it was given, the same room changes nothing.
    page.setZoomFactor.mockClear();
    shell.say('clavilux:studio-room', { width: 1374, height: 918, studioWidth: 960, studioHeight: 836 });
    expect(page.setZoomFactor).not.toHaveBeenCalled();
    // A step further in does nothing while the window is so small.
    zoomIn();
    expect(page.getZoomFactor()).toBeCloseTo(1380 / (960 + 414), 3);
    // The step chosen is kept: once the studio is closed, the window has it again.
    expect(shell.preferences().zoom).toBe(1.5);
    shell.say('clavilux:studio-room', null);
    expect(page.getZoomFactor()).toBe(1.5);
    // Never below half, whatever room is asked for; and what is no size is not followed.
    shell.window.contentBounds = { x: 0, y: 0, width: 200, height: 150 };
    shell.say('clavilux:studio-room', { width: 200, height: 150, studioWidth: 10, studioHeight: 10 });
    expect(page.getZoomFactor()).toBe(0.5);
    shell.say('clavilux:studio-room', { width: 'wide', height: 300, studioWidth: 10, studioHeight: 10 });
    expect(page.getZoomFactor()).toBe(0.5);
  });

  it('answers only its own window', async () => {
    const shell = await shellHarness();
    for (const name of ['engine-open', 'engine-call', 'engine-import', 'engine-still-import', 'engine-import-apple-library', 'engine-import-photo-folder', 'engine-cancel-photo-import', 'engine-still-export', 'engine-photo-export', 'engine-export-lut', 'engine-render', 'engine-watermark', 'engine-reveal', 'engine-open-lut-folder', 'engine-view-rect', 'engine-view-show', 'engine-close']) {
      await expect(Promise.resolve().then(() => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated, { cwd: path.resolve('/film') })))
        .rejects.toThrow('IPC sender');
    }
    expect(shell.engines.children).toEqual([]);
  });

  // --- The AI models (spec of the photo tiers, §12.7): downloaded by the shell into the folder of AI alone. ---
  /** The local application data of the tests, and the folder of AI in it, as the shell and the engine find it. */
  const localData = path.resolve('/clavilux-test/local');
  const aiFolder = path.join(localData, 'Clavilux');
  const MIRROR = 'https://github.com/Yueran-ML/agent-harness/releases/download/ai-models-1/';
  const sha256Of = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');
  const weights = new TextEncoder().encode('the weights of a model');
  const licenceText = new TextEncoder().encode('Apache License 2.0');
  /** A file of an entry as `ai.models` answers it: its size and SHA-256 pinned, the mirror first, and its place in the folder of AI. */
  const fileOf = (folder: string, name: string, bytes: Uint8Array) => {
    const place = path.join(aiFolder, folder, name);
    return {
      name, size: bytes.length, sha256: sha256Of(bytes), state: 'missing', path: place, part: `${place}.part`,
      urls: [`${MIRROR}${path.basename(folder)}-${name}`, `https://huggingface.co/clavilux/${path.basename(folder)}/resolve/main/${name}`],
    };
  };
  const modelFile = (name: string, bytes: Uint8Array) => fileOf(path.join('models', 'modnet', '1'), name, bytes);
  /** What `ai.models` answers: the runtime of the processor, and one model (and runtime) of these files. */
  const listingOf = (files: object[], runtimes: object[] = []) => ({
    runtime: {
      available: true, device: 'cpu', wanted: 'cpu', loaded: null, cpu: { path: 'C:/engine/onnxruntime/onnxruntime.dll', version: '1.32.0' },
      gpu: { installed: false, version: null }, memory: { models: 0 },
    },
    runtimes: runtimes.length === 0 ? [] : [{ id: 'onnxruntime-directml', version: '1.24.4', title: 'ONNX Runtime with DirectML', licence: 'MIT', files: runtimes, state: 'missing' }],
    models: [{
      id: 'modnet', version: '1', title: 'MODNet', purpose: ['people'], licence: 'Apache-2.0', source: 'https://github.com/ZHKKKe/MODNet', memory: 1,
      files, state: 'missing', loaded: false,
    }],
  });
  /** A shell with the studio open, whose engine lists these files and says that what it checks is installed. */
  async function aiShell(files: object[], env: Record<string, string> = { LOCALAPPDATA: localData }) {
    const shell = await shellHarness(undefined, env);
    await openIn(shell);
    const [main] = connections(shell);
    const server = shell.engines.servers.get(main.address)!;
    server.answers.set('ai.models', () => ({ result: listingOf(files) }));
    server.answers.set('ai.verify', () => ({ result: { state: 'installed' } }));
    return { shell, main, server };
  }
  /** The network gives each address what the test says, and nothing (404) of any other. */
  const serving = (shell: Shell, bodies: Record<string, Uint8Array>) => shell.net.fetch.mockImplementation(async (address: string) => {
    const body = bodies[address];
    return body === undefined ? new Response(null, { status: 404 }) : new Response(new Uint8Array(body));
  });
  const fetched = (shell: Shell) => shell.net.fetch.mock.calls.map(([address]) => address);
  const downloads = (shell: Shell) => told(shell).filter(event => event.kind === 'model-download');

  it('downloads every file of a model, its licence among them, into the folder of AI, renamed into place once right, and has the engine check it', async () => {
    const model = modelFile('modnet.onnx', weights);
    const licence = { ...modelFile('LICENSE', licenceText), role: 'licence' };
    const { shell, main } = await aiShell([model, licence]);
    serving(shell, { [model.urls[0]]: weights, [licence.urls[0]]: licenceText });
    expect(await shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    // From the mirror, through a session of its own; Hugging Face was not needed.
    expect(fetched(shell)).toEqual([model.urls[0], licence.urls[0]]);
    expect(shell.partitions).toContain('clavilux-models');
    expect(shell.net.fetch.mock.calls[0][1].signal).toBeInstanceOf(AbortSignal);
    // Each file in its place, no part left, and the engine asked to check the model once.
    expect(shell.modelDisk.get(model.path)).toEqual(Buffer.from(weights));
    expect(shell.modelDisk.get(licence.path)).toEqual(Buffer.from(licenceText));
    expect([...shell.modelDisk.keys()].filter(file => file.endsWith('.part'))).toEqual([]);
    expect(shell.modelFiles.rename.mock.calls).toEqual([[model.part, model.path], [licence.part, licence.path]]);
    expect(connections(shell)[2].written.filter(said => said.method === 'ai.verify').map(said => said.params)).toEqual([{ model: 'modnet' }]);
    // The page heard how far each file came, and that it is done.
    const heard = downloads(shell);
    expect(heard.filter(event => event.state === 'running').map(event => event.file)).toContain('modnet.onnx');
    expect(heard.at(-1)).toMatchObject({ kind: 'model-download', model: 'modnet', state: 'done', file: 'LICENSE', session: 1 });
  });

  it('fetches only the files that are not in place, again where one is damaged, and the runtime of the graphics card by its id', async () => {
    const model = { ...modelFile('modnet.onnx', weights), state: 'corrupt' };
    const licence = { ...modelFile('LICENSE', licenceText), role: 'licence', state: 'installed' };
    const { shell, server } = await aiShell([model, licence]);
    serving(shell, { [model.urls[0]]: weights });
    expect(await shell.invoke('models-download', { model: 'modnet' })).toMatchObject({ ok: true });
    expect(fetched(shell)).toEqual([model.urls[0]]);
    const dll = fileOf(path.join('runtime', 'onnxruntime-directml', '1.24.4'), 'DirectML.dll', weights);
    server.answers.set('ai.models', () => ({ result: listingOf([model, licence], [dll]) }));
    serving(shell, { [dll.urls[0]]: weights });
    expect(await shell.invoke('models-download', { model: 'onnxruntime-directml' })).toMatchObject({ ok: true });
    expect(shell.modelDisk.get(dll.path)).toEqual(Buffer.from(weights));
  });

  it('deletes a part that is not of the SHA-256 or the size pinned, takes the next address, and fails where none gives the file right', async () => {
    const model = modelFile('modnet.onnx', weights);
    // Of the same size, and other bytes; and longer than pinned.
    const other = new TextEncoder().encode('THE WEIGHTS OF A MODEL');
    const longer = new TextEncoder().encode('the weights of a model, and more');
    const { shell } = await aiShell([model]);
    serving(shell, { [model.urls[0]]: other, [model.urls[1]]: weights });
    expect(await shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(fetched(shell)).toEqual(model.urls);
    expect(shell.modelFiles.rm).toHaveBeenCalledWith(model.part, { force: true });
    expect(shell.modelDisk.get(model.path)).toEqual(Buffer.from(weights));
    for (const [bodies, reason] of [[[other, other], 'sha256'], [[longer, longer], 'size'], [[weights.slice(0, 4), other], 'sha256']] as const) {
      const again = await aiShell([model]);
      serving(again.shell, { [model.urls[0]]: bodies[0], [model.urls[1]]: bodies[1] });
      expect(await again.shell.invoke('models-download', { model: 'modnet' }), reason)
        .toMatchObject({ ok: false, error: { code: null, data: { reason, file: 'modnet.onnx' } } });
      // Nothing is put in place, no part is left, the engine is not asked, and the page is told why.
      expect(again.shell.modelDisk.has(model.path)).toBe(false);
      expect(again.shell.modelDisk.has(model.part)).toBe(false);
      expect(again.main.methods()).not.toContain('ai.verify');
      expect(downloads(again.shell).at(-1)).toMatchObject({ model: 'modnet', state: 'failed', reason, file: 'modnet.onnx' });
    }
  });

  it('fetches nothing of an entry with a file of no SHA-256, an address of another host, or a place outside the folder of AI', async () => {
    const model = modelFile('modnet.onnx', weights);
    const outside = path.resolve('/clavilux-test/elsewhere/modnet.onnx');
    const refusal = async (files: object[], env?: Record<string, string>) => {
      const { shell } = await aiShell(files, env);
      const answer = await shell.invoke('models-download', { model: 'modnet' });
      expect(answer.ok).toBe(false);
      expect(shell.net.fetch).not.toHaveBeenCalled();
      expect(shell.modelStreams.createWriteStream).not.toHaveBeenCalled();
      expect(downloads(shell).at(-1)).toMatchObject({ model: 'modnet', state: 'failed', reason: answer.error.data.reason });
      return answer.error.data.reason as string;
    };
    expect(await refusal([{ ...model, size: null, sha256: null }])).toBe('unpinned');
    expect(await refusal([model, { ...modelFile('LICENSE', licenceText), role: 'licence', sha256: null }])).toBe('unpinned');
    expect(await refusal([{ ...model, urls: ['https://example.com/modnet.onnx'] }])).toBe('host');
    expect(await refusal([{ ...model, urls: [model.urls[0], 'http://huggingface.co/clavilux/modnet.onnx'] }])).toBe('host');
    expect(await refusal([{ ...model, urls: ['https://github.com:8443/modnet.onnx'] }])).toBe('host');
    expect(await refusal([{ ...model, urls: [] }])).toBe('host');
    expect(await refusal([{ ...model, path: outside, part: `${outside}.part` }])).toBe('path');
    expect(await refusal([{ ...model, part: path.join(aiFolder, '..', 'modnet.onnx.part') }])).toBe('path');
    expect(await refusal([{ ...model, path: 'models/modnet/1/modnet.onnx' }])).toBe('path');
    // Without a folder of AI, nothing is even asked of the engine.
    expect(await refusal([model], {})).toBe('folder');
  });

  it('cancels a download that runs, deletes its part, and refuses another download or an import of it meanwhile', async () => {
    const model = modelFile('modnet.onnx', weights);
    const { shell, main } = await aiShell([model]);
    // The mirror sends the first bytes, and then nothing until the download is let go.
    shell.net.fetch.mockImplementation(async () => new Response(new ReadableStream<Uint8Array>({
      start(controller) { controller.enqueue(weights.slice(0, 5)); },
    })));
    const downloading = shell.invoke('models-download', { model: 'modnet' });
    await settledAll();
    expect(downloads(shell).at(-1)).toMatchObject({ model: 'modnet', state: 'running', file: 'modnet.onnx', received: 5, total: weights.length });
    expect(await shell.invoke('models-download', { model: 'modnet' })).toMatchObject({ ok: false, error: { data: { reason: 'running' } } });
    expect(await shell.invoke('models-import', { model: 'modnet' })).toMatchObject({ ok: false, error: { data: { reason: 'running' } } });
    expect(shell.dialog.showOpenDialog).toHaveBeenCalledTimes(1);
    expect(await shell.invoke('models-cancel', { model: 'modnet' })).toBe(true);
    expect(await downloading).toMatchObject({ ok: false, error: { data: { reason: 'cancelled' } } });
    expect(shell.modelDisk.has(model.part)).toBe(false);
    expect(shell.modelDisk.has(model.path)).toBe(false);
    expect(shell.modelFiles.rm).toHaveBeenCalledWith(model.part, { force: true });
    expect(main.methods()).not.toContain('ai.verify');
    expect(downloads(shell).at(-1)).toMatchObject({ model: 'modnet', state: 'cancelled' });
    // Nothing runs now, so there is nothing to cancel.
    expect(await shell.invoke('models-cancel', { model: 'modnet' })).toBe(false);
  });

  it('lets the session of the downloads reach only the hosts of the mirror and of Hugging Face, a redirect among them', async () => {
    const model = modelFile('modnet.onnx', weights);
    const { shell } = await aiShell([model]);
    serving(shell, { [model.urls[0]]: weights });
    await shell.invoke('models-download', { model: 'modnet' });
    const filter = shell.modelRequests.filter!;
    const cancelled = (url: string) => {
      const answers: { cancel: boolean }[] = [];
      filter({ url }, answer => { answers.push(answer); });
      return answers[0].cancel;
    };
    for (const url of [
      'https://github.com/a', 'https://objects.githubusercontent.com/b', 'https://release-assets.githubusercontent.com/c', 'https://huggingface.co/d',
      'https://cdn-lfs.huggingface.co/e', 'https://cdn-lfs-us-1.hf.co/f', 'https://cas-bridge.xethub.hf.co/g',
    ]) expect(cancelled(url), url).toBe(false);
    for (const url of [
      'https://example.com/a', 'http://github.com/b', 'https://hf.co/c', 'https://github.com.example.com/d', 'https://evilhf.co/e',
      'https://github.com:444/f', 'https://user:secret@github.com/g', 'file:///C:/h', 'not an address',
    ]) expect(cancelled(url), url).toBe(true);
  });

  it('imports the files of a model chosen in the dialog through the engine, and opens its licence only where it lies in the folder of AI', async () => {
    const model = { ...modelFile('modnet.onnx', weights), state: 'installed' };
    const licence = { ...modelFile('LICENSE', licenceText), role: 'licence', state: 'installed' };
    const { shell, main, server } = await aiShell([model, licence]);
    server.answers.set('ai.import', () => ({ result: { state: 'imported' } }));
    const chosen = [path.resolve('/downloads/modnet.onnx'), path.resolve('/downloads/LICENSE')];
    // The dialog speaks the language that the page said last.
    await shell.invoke('set-language', 'zh-CN');
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: ['relative.onnx', ...chosen] });
    expect(await shell.invoke('models-import', { model: 'modnet', path: 'C:\\secret.onnx' })).toEqual({ ok: true, result: { state: 'imported' } });
    expect(connections(shell)[2].written.filter(said => said.method === 'ai.import').map(said => said.params)).toEqual(chosen.map(file => ({ model: 'modnet', path: file })));
    const [over, options] = shell.dialog.showOpenDialog.mock.calls.at(-1)!;
    expect(over).toBe(shell.window);
    expect(options).toMatchObject({ title: '选择要导入的模型文件', properties: ['openFile', 'multiSelections'] });
    expect(options.filters[0].extensions).toEqual(['onnx', 'dll']);
    // Nothing chosen is nothing imported; the first file that the engine refuses is answered, and the rest is not tried.
    const asked = connections(shell)[2].written.length;
    expect(await shell.invoke('models-import', { model: 'modnet' })).toEqual({ ok: true, result: null });
    expect(connections(shell)[2].written.length).toBe(asked);
    server.answers.set('ai.import', () => ({ error: { code: -32602, message: 'modnet.onnx of modnet is damaged', data: { reason: 'model' } } }));
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: chosen });
    expect(await shell.invoke('models-import', { model: 'modnet' })).toMatchObject({ ok: false, error: { code: -32602, data: { reason: 'model' } } });
    expect(connections(shell)[2].written.filter(said => said.method === 'ai.import')).toHaveLength(3);
    // Extensionless licence text is shown in the application on Windows.
    shell.drive.set(licence.path, { size: licenceText.length });
    shell.files.set(licence.path, new TextDecoder().decode(licenceText));
    expect(await shell.invoke('models-licence', { model: 'modnet' })).toBe(true);
    expect(shell.dialog.showMessageBox.mock.calls.at(-1)![1]).toMatchObject({ type: 'info', detail: 'Apache License 2.0' });
    expect(shell.system.openPath).not.toHaveBeenCalledWith(licence.path);
    // One that lies elsewhere, or is not in place, or of no such model, is not.
    const opened = shell.system.openPath.mock.calls.length;
    server.answers.set('ai.models', () => ({ result: listingOf([model, { ...licence, path: path.resolve('/clavilux-test/elsewhere/LICENSE') }]) }));
    expect(await shell.invoke('models-licence', { model: 'modnet' })).toBe(false);
    server.answers.set('ai.models', () => ({ result: listingOf([model, { ...licence, state: 'missing' }]) }));
    expect(await shell.invoke('models-licence', { model: 'modnet' })).toBe(false);
    expect(await shell.invoke('models-licence', { model: 'migan' })).toBe(false);
    expect(shell.system.openPath.mock.calls.length).toBe(opened);
  });

  it('on macOS downloads into the folder of AI that the engine finds there, ~/.clavilux/ai or that of CLAVILUX_HOME, and imports models alone', async () => {
    const home = path.resolve('/clavilux-test/home');
    /** A shell of macOS with the studio open, whose engine lists the files of MODNet in `folder`. */
    const macShell = async (env: Record<string, string>, folder: string) => {
      const shell = await shellHarness(undefined, env, { platform: 'darwin' });
      shell.engines.starts.push({ listen: '/tmp/clavilux-0/0123456789abcdef.sock' });
      await openIn(shell);
      const [main] = connections(shell);
      const server = shell.engines.servers.get(main.address)!;
      const place = path.join(folder, 'models', 'modnet', '1', 'modnet.onnx');
      const model = { ...modelFile('modnet.onnx', weights), path: place, part: `${place}.part` };
      server.answers.set('ai.models', () => ({ result: listingOf([model]) }));
      server.answers.set('ai.verify', () => ({ result: { state: 'installed' } }));
      serving(shell, { [model.urls[0]]: weights });
      return { shell, model };
    };
    // The local application data of Windows is no folder of macOS: the engine keeps its models in the home folder.
    const atHome = await macShell({ HOME: home, LOCALAPPDATA: localData }, path.join(home, '.clavilux', 'ai'));
    expect(await atHome.shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(atHome.shell.modelDisk.get(atHome.model.path)).toEqual(Buffer.from(weights));
    const named = path.resolve('/clavilux-test/elsewhere/clavilux');
    const elsewhere = await macShell({ HOME: home, CLAVILUX_HOME: named }, path.join(named, 'ai'));
    expect(await elsewhere.shell.invoke('models-download', { model: 'modnet' })).toMatchObject({ ok: true });
    // Files that the engine would keep in the folder of Windows lie outside that of macOS, and nothing is fetched of them.
    const windowsPlace = await macShell({ HOME: home }, aiFolder);
    expect(await windowsPlace.shell.invoke('models-download', { model: 'modnet' }))
      .toMatchObject({ ok: false, error: { data: { reason: 'path', file: 'modnet.onnx' } } });
    expect(windowsPlace.shell.net.fetch).not.toHaveBeenCalled();
    // With no home folder named there is no folder of AI, and nothing is asked of the engine.
    const homeless = await macShell({}, path.join(home, '.clavilux', 'ai'));
    expect(await homeless.shell.invoke('models-download', { model: 'modnet' })).toMatchObject({ ok: false, error: { data: { reason: 'folder' } } });
    // The dialog of an import offers the models: no runtime of the graphics card is imported on macOS.
    atHome.shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: true, filePaths: [] });
    expect(await atHome.shell.invoke('models-import', { model: 'modnet' })).toEqual({ ok: true, result: null });
    expect(atHome.shell.dialog.showOpenDialog.mock.calls.at(-1)![1].filters[0].extensions).toEqual(['onnx']);
  });

  it('finds the folder of AI as the engine does on each system, and only by whole paths', async () => {
    const shell = await shellHarness();
    const aiRoot = (env: Record<string, string>, platform: string) => (shell.models.aiRoot as (env: object, platform: string) => string | null)(env, platform);
    const whole = (...parts: string[]) => path.resolve('/', ...parts);
    expect(aiRoot({ CLAVILUX_AI_HOME: whole('ai'), LOCALAPPDATA: whole('local'), HOME: whole('home') }, 'darwin')).toBe(whole('ai'));
    expect(aiRoot({ LOCALAPPDATA: whole('local'), USERPROFILE: whole('user') }, 'win32')).toBe(path.join(whole('local'), 'Clavilux'));
    expect(aiRoot({ USERPROFILE: whole('user'), HOME: whole('home') }, 'win32')).toBe(path.join(whole('user'), '.clavilux', 'ai'));
    expect(aiRoot({ LOCALAPPDATA: whole('local'), HOME: whole('home') }, 'darwin')).toBe(path.join(whole('home'), '.clavilux', 'ai'));
    expect(aiRoot({ CLAVILUX_HOME: whole('clavilux'), HOME: whole('home') }, 'darwin')).toBe(path.join(whole('clavilux'), 'ai'));
    expect(aiRoot({ CLAVILUX_HOME: '', HOME: whole('home') }, 'linux')).toBe(path.join(whole('home'), '.clavilux', 'ai'));
    // A relative path would be the engine's own, as it runs in a folder that the shell does not know.
    expect(aiRoot({ CLAVILUX_AI_HOME: 'ai', HOME: 'home' }, 'darwin')).toBeNull();
    expect(aiRoot({ USERPROFILE: whole('user') }, 'darwin')).toBeNull();
    expect(aiRoot({}, 'win32')).toBeNull();
  });

  it('answers the calls of the AI models of its own window alone, of a model named by its id, and only on Windows and macOS', async () => {
    const shell = await shellHarness(undefined, { LOCALAPPDATA: localData });
    for (const name of ['models-download', 'models-cancel', 'models-import', 'models-licence']) {
      await expect(Promise.resolve().then(() => shell.handlers.get(`clavilux:${name}`)!(shell.unrelated, { model: 'modnet' }))).rejects.toThrow('IPC sender');
    }
    // Without a project open there is no engine to say what a model is.
    expect(await shell.invoke('models-download', { model: 'modnet' })).toMatchObject({ ok: false });
    expect(await shell.invoke('models-import', { model: 'modnet' })).toMatchObject({ ok: false });
    expect(await shell.invoke('models-licence', { model: 'modnet' })).toBe(false);
    expect(await shell.invoke('models-cancel', { model: 'modnet' })).toBe(false);
    for (const model of [undefined, '', 3, '../modnet', 'models/modnet', { id: 'modnet' }]) {
      await expect(Promise.resolve().then(() => shell.invoke('models-download', { model }))).rejects.toThrow('Name a model or a runtime by its id.');
    }
    expect(shell.net.fetch).not.toHaveBeenCalled();
    expect(shell.dialog.showOpenDialog).not.toHaveBeenCalled();
    // On macOS they are answered as on Windows: without a project open, there is no engine to say what a model is.
    const mac = await shellHarness(undefined, { LOCALAPPDATA: localData }, { platform: 'darwin' });
    expect(await mac.invoke('models-download', { model: 'modnet' })).toMatchObject({ ok: false });
    expect(await mac.invoke('models-cancel', { model: 'modnet' })).toBe(false);
    const linux = await shellHarness(undefined, { LOCALAPPDATA: localData }, { platform: 'linux' });
    for (const name of ['models-download', 'models-cancel', 'models-import', 'models-licence']) {
      await expect(Promise.resolve().then(() => linux.invoke(name, { model: 'modnet' }))).rejects.toThrow('only on Windows and macOS');
    }
  });

  // --- Downloads by device, gone on from where they broke off, and checked for room on the disk (spec of video AI, §8.5). ---
  /** The download of the module of the AI models, as the handler of the shell calls it with the device that the page asks for. */
  type Download = (model: string, options: {
    root: string | null; listed: () => Promise<unknown>; verify: () => Promise<unknown>; tell: (what: Record<string, unknown>) => void;
    device?: string | null;
  }) => Promise<unknown>;
  /** A download of the model of `listing` asked of the module itself for `device`, the engine saying that what it checks is installed. */
  const downloadOf = (shell: Shell, listing: object, device?: string | null) => (shell.models.downloadModel as Download)('modnet', {
    root: aiFolder, listed: async () => listing, verify: async () => ({ state: 'installed' }), tell: () => {}, device,
  });
  /** What `ai.models` answers, of a runtime that wants `device`. */
  const wanting = (device: string, listing: ReturnType<typeof listingOf>) => ({ ...listing, runtime: { ...listing.runtime, wanted: device } });
  const GIB = 1024 ** 3;
  /**
   * A graph of an encoder for the processor (int8), one for the graphics card (fp16), the external data of the latter (of the card, as
   * its graph), and the licence.
   */
  const int8 = new TextEncoder().encode('the int8 graph of the encoder');
  const fp16 = new TextEncoder().encode('the fp16 graph of the encoder');
  const fp16Data = new TextEncoder().encode('the external data of the fp16 graph');
  const cpuGraph = { ...modelFile('encoder_int8.onnx', int8), device: 'cpu', graph: 'encoder' };
  const gpuGraph = { ...modelFile('encoder_fp16.onnx', fp16), device: 'gpu', graph: 'encoder', with: ['encoder_fp16.onnx_data'] };
  const gpuData = { ...modelFile('encoder_fp16.onnx_data', fp16Data), device: 'gpu' };
  const encoderLicence = { ...modelFile('LICENSE', licenceText), role: 'licence' };
  const byDevice = (shell: Shell) => serving(shell, {
    [cpuGraph.urls[0]]: int8, [gpuGraph.urls[0]]: fp16, [gpuData.urls[0]]: fp16Data, [encoderLicence.urls[0]]: licenceText,
  });
  /** A body that gives these bytes, and then breaks off as a connection that is reset. */
  const broken = (bytes: Uint8Array) => {
    let pulled = 0;
    return new ReadableStream<Uint8Array>({
      pull(controller) {
        pulled += 1;
        if (pulled === 1) controller.enqueue(bytes);
        else controller.error(new Error('The connection was reset.'));
      },
    });
  };
  /** What a server that goes on from a byte answers: the rest, from where the `Range` asked begins (206), else the whole file (200). */
  const rangedResponse = (bytes: Uint8Array, init?: { headers?: Record<string, string> }) => {
    const asked = /^bytes=(\d+)-$/.exec(init?.headers?.Range ?? '');
    if (asked === null) return new Response(new Uint8Array(bytes));
    const from = Number(asked[1]);
    return new Response(new Uint8Array(bytes.slice(from)), {
      status: 206, headers: { 'Content-Range': `bytes ${from}-${bytes.length - 1}/${bytes.length}` },
    });
  };
  /** The `Range` that each request of the network asked for, in order (none where it asked for the whole file). */
  const rangesAsked = (shell: Shell) => shell.net.fetch.mock.calls.map(([address, init]) => [address, init?.headers]);

  it('fetches the files of the device asked and of none, a file that goes with another right after it, and none of the other device, whose missing pins refuse nothing', async () => {
    // The external data comes before the graph that names it in the registry: it is fetched with that graph.
    const files = [gpuData, cpuGraph, gpuGraph, encoderLicence];
    const card = await shellHarness(undefined, { LOCALAPPDATA: localData });
    byDevice(card);
    expect(await downloadOf(card, listingOf(files), 'gpu')).toEqual({ state: 'installed' });
    expect(fetched(card)).toEqual([gpuGraph.urls[0], gpuData.urls[0], encoderLicence.urls[0]]);
    expect(card.modelDisk.get(gpuData.path)).toEqual(Buffer.from(fp16Data));
    expect(card.modelDisk.has(cpuGraph.path)).toBe(false);
    // For the processor: its graph and the licence, and neither the card's graph nor its data, which is the card's too.
    const processor = await shellHarness(undefined, { LOCALAPPDATA: localData });
    byDevice(processor);
    const unpinned = [{ ...gpuData, size: null, sha256: null }, cpuGraph, { ...gpuGraph, size: null, sha256: null }, encoderLicence];
    expect(await downloadOf(processor, listingOf(unpinned), 'cpu')).toEqual({ state: 'installed' });
    expect(fetched(processor)).toEqual([cpuGraph.urls[0], encoderLicence.urls[0]]);
    expect(processor.modelDisk.get(cpuGraph.path)).toEqual(Buffer.from(int8));
    expect(processor.modelDisk.has(gpuGraph.path)).toBe(false);
    expect(processor.modelDisk.has(gpuData.path)).toBe(false);
    // The pins of the card's files are what a download for the card is refused by; and a file that goes with none of the entry's.
    await expect(downloadOf(processor, listingOf(unpinned), 'gpu')).rejects.toMatchObject({ reason: 'unpinned', file: 'encoder_fp16.onnx' });
    await expect(downloadOf(processor, listingOf([{ ...gpuGraph, with: ['encoder.onnx_data'] }, encoderLicence]), 'gpu'))
      .rejects.toMatchObject({ reason: 'registry', file: 'encoder_fp16.onnx' });
    expect(fetched(processor)).toHaveLength(2);
    // Data that goes with the card's graph and names no device is of both, as the engine judges the entry: fetched for the processor too.
    const either = await shellHarness(undefined, { LOCALAPPDATA: localData });
    byDevice(either);
    const ofBoth = modelFile('encoder_fp16.onnx_data', fp16Data);
    expect(await downloadOf(either, listingOf([cpuGraph, gpuGraph, ofBoth, encoderLicence]), 'cpu')).toEqual({ state: 'installed' });
    expect(fetched(either)).toEqual([cpuGraph.urls[0], ofBoth.urls[0], encoderLicence.urls[0]]);
  });

  it('downloads for the device that the runtime wants where the page asks for none, or for no device that there is', async () => {
    const files = [cpuGraph, gpuGraph, gpuData, encoderLicence];
    const { shell, server } = await aiShell(files);
    server.answers.set('ai.models', () => ({ result: wanting('gpu', listingOf(files)) }));
    byDevice(shell);
    expect(await shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(fetched(shell)).toEqual([gpuGraph.urls[0], gpuData.urls[0], encoderLicence.urls[0]]);
    const other = await shellHarness(undefined, { LOCALAPPDATA: localData });
    byDevice(other);
    expect(await downloadOf(other, wanting('cpu', listingOf(files)), 'tpu')).toEqual({ state: 'installed' });
    expect(fetched(other)).toEqual([cpuGraph.urls[0], encoderLicence.urls[0]]);
  });

  it('keeps what came of a file whose connection broke off, and the next download asks only for the rest, appends it and hashes the file whole', async () => {
    const named = modelFile('modnet.onnx', weights);
    const model = { ...named, urls: [named.urls[0]] };
    const { shell } = await aiShell([model]);
    shell.net.fetch.mockImplementation(async () => new Response(broken(weights.slice(0, 9))));
    expect(await shell.invoke('models-download', { model: 'modnet' }))
      .toMatchObject({ ok: false, error: { data: { reason: 'network', file: 'modnet.onnx' } } });
    expect(shell.modelDisk.get(model.part)).toEqual(Buffer.from(weights.slice(0, 9)));
    expect(shell.modelFiles.rm).not.toHaveBeenCalled();
    shell.net.fetch.mockImplementation(async (_address: string, init?: { headers?: Record<string, string> }) => rangedResponse(weights, init));
    expect(await shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(rangesAsked(shell)).toEqual([[model.urls[0], undefined], [model.urls[0], { Range: 'bytes=9-' }]]);
    // Appended to the part, not written anew, and the file whole in its place.
    expect(shell.modelStreams.createWriteStream.mock.calls.map(([, options]) => options)).toEqual([{ flags: 'w' }, { flags: 'a' }]);
    expect(shell.modelDisk.get(model.path)).toEqual(Buffer.from(weights));
    expect(shell.modelDisk.has(model.part)).toBe(false);
    expect(downloads(shell).at(-1)).toMatchObject({ model: 'modnet', state: 'done', received: weights.length });
  });

  it('hashes a part that it goes on from from its start, so that a part of other bytes fails as sha256, goes, and the next address gives the file whole', async () => {
    const model = modelFile('modnet.onnx', weights);
    const { shell } = await aiShell([model]);
    shell.modelDisk.set(model.part, Buffer.from('XXXXXXXXX'));
    shell.net.fetch.mockImplementation(async (_address: string, init?: { headers?: Record<string, string> }) => rangedResponse(weights, init));
    expect(await shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(rangesAsked(shell)).toEqual([[model.urls[0], { Range: 'bytes=9-' }], [model.urls[1], undefined]]);
    expect(shell.modelFiles.rm).toHaveBeenCalledWith(model.part, { force: true });
    expect(shell.modelDisk.get(model.path)).toEqual(Buffer.from(weights));
  });

  it('writes a part anew where its range is answered with the whole file, asks again for the whole where its range is refused, and puts a whole part in place unfetched', async () => {
    const model = modelFile('modnet.onnx', weights);
    // A server that sends the whole file (200): the part is written over, not gone on from.
    const anew = await aiShell([model]);
    anew.shell.modelDisk.set(model.part, Buffer.from('XXXXXXXXX'));
    serving(anew.shell, { [model.urls[0]]: weights });
    expect(await anew.shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(rangesAsked(anew.shell)).toEqual([[model.urls[0], { Range: 'bytes=9-' }]]);
    expect(anew.shell.modelStreams.createWriteStream.mock.calls.map(([, options]) => options)).toEqual([{ flags: 'w' }]);
    expect(anew.shell.modelDisk.get(model.path)).toEqual(Buffer.from(weights));
    // A range that the server cannot give (416): the part goes, and the same address is asked for the whole file.
    const refused = await aiShell([model]);
    refused.shell.modelDisk.set(model.part, Buffer.from(weights.slice(0, 9)));
    refused.shell.net.fetch.mockImplementation(async (_address: string, init?: { headers?: Record<string, string> }) => (
      init?.headers === undefined ? new Response(new Uint8Array(weights)) : new Response(null, { status: 416 })));
    expect(await refused.shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(rangesAsked(refused.shell)).toEqual([[model.urls[0], { Range: 'bytes=9-' }], [model.urls[0], undefined]]);
    expect(refused.shell.modelDisk.get(model.path)).toEqual(Buffer.from(weights));
    // A part of the whole size and of the SHA-256 pinned is the file: nothing is fetched.
    const whole = await aiShell([model]);
    whole.shell.modelDisk.set(model.part, Buffer.from(weights));
    expect(await whole.shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(whole.shell.net.fetch).not.toHaveBeenCalled();
    expect(whole.shell.modelDisk.get(model.path)).toEqual(Buffer.from(weights));
    expect(whole.shell.modelDisk.has(model.part)).toBe(false);
  });

  it('refuses a download as disk_space where what is left to fetch and 1 GiB do not fit on the volume of the folder of AI, a part and the other device not counted', async () => {
    const model = modelFile('modnet.onnx', weights);
    const { shell } = await aiShell([model]);
    serving(shell, { [model.urls[0]]: weights });
    shell.modelRoom.free = GIB + weights.length - 1;
    // The folder of AI is not there yet: the volume is asked of the folder above it.
    shell.modelFiles.statfs.mockImplementationOnce(async () => { throw Object.assign(new Error('ENOENT'), { code: 'ENOENT' }); });
    expect(await shell.invoke('models-download', { model: 'modnet' })).toMatchObject({ ok: false, error: { code: null, data: { reason: 'disk_space' } } });
    expect(shell.modelFiles.statfs.mock.calls.map(([folder]) => folder)).toEqual([aiFolder, localData]);
    expect(shell.net.fetch).not.toHaveBeenCalled();
    expect(shell.modelStreams.createWriteStream).not.toHaveBeenCalled();
    expect(downloads(shell).at(-1)).toMatchObject({ model: 'modnet', state: 'failed', reason: 'disk_space' });
    // Nine bytes of it are on the disk already, in its part: the rest fits.
    shell.modelDisk.set(model.part, Buffer.from(weights.slice(0, 9)));
    expect(await shell.invoke('models-download', { model: 'modnet' })).toEqual({ ok: true, result: { state: 'installed' } });
    expect(shell.modelDisk.get(model.path)).toEqual(Buffer.from(weights));
    // Of an entry whose files name devices, the files of the device asked and of none count, and not those of the other.
    const devices = await shellHarness(undefined, { LOCALAPPDATA: localData });
    byDevice(devices);
    devices.modelRoom.free = GIB + int8.length + licenceText.length;
    const large = [cpuGraph, { ...gpuGraph, size: 50 * GIB }, { ...gpuData, size: 50 * GIB }, encoderLicence];
    expect(await downloadOf(devices, listingOf(large), 'cpu')).toEqual({ state: 'installed' });
    await expect(downloadOf(devices, listingOf(large), 'gpu')).rejects.toMatchObject({ reason: 'disk_space' });
  });

  it('on macOS counts the room for what the user sets out to keep, as Finder does, where statfs leaves out what APFS can purge', async () => {
    // A model of 20 GiB, of which nothing is on the disk yet, and whose files the network does not have.
    const large = { ...modelFile('modnet.onnx', weights), size: 20 * GIB };
    const mac = await shellHarness(undefined, { LOCALAPPDATA: localData }, { platform: 'darwin' });
    serving(mac, {});
    mac.modelRoom.free = 10 * GIB;
    Object.assign(mac.modelOsascript, { out: `${30 * GIB}\n`, failed: false });
    // The folder of AI is not there yet: osascript is asked of the folder above it, as statfs is.
    mac.modelFiles.statfs.mockImplementationOnce(async () => { throw Object.assign(new Error('ENOENT'), { code: 'ENOENT' }); });
    // The 20 GiB and 1 GiB to spare fit in the 30 GiB that macOS has for them: the files are asked for, and none comes.
    await expect(downloadOf(mac, listingOf([large]))).rejects.toMatchObject({ reason: 'http' });
    expect(fetched(mac)).toEqual(large.urls);
    expect(mac.modelProcesses.execFile).toHaveBeenCalledTimes(1);
    const [program, args, options] = mac.modelProcesses.execFile.mock.calls[0];
    expect(program).toBe('/usr/bin/osascript');
    // The folder is given to the script as its argument, and is never written into it.
    expect(args).toEqual(['-l', 'JavaScript', '-e', expect.any(String), localData]);
    expect(args[3]).toContain('NSURLVolumeAvailableCapacityForImportantUsageKey');
    expect(args[3]).not.toContain(localData);
    expect(options.timeout).toBeGreaterThan(0);
    expect(options.timeout).toBeLessThanOrEqual(10_000);
    // A model that does not fit in that room either is refused, and the refusal says that room.
    await expect(downloadOf(mac, listingOf([{ ...large, size: 40 * GIB }]))).rejects.toMatchObject({
      reason: 'disk_space', message: `modnet needs ${40 * GIB} bytes on the disk and 1 GiB to spare, and ${30 * GIB} bytes are free.`,
    });
    // Where it fits in what statfs counts, nothing more is asked.
    mac.modelProcesses.execFile.mockClear();
    mac.modelRoom.free = 1024 ** 4;
    await expect(downloadOf(mac, listingOf([large]))).rejects.toMatchObject({ reason: 'http' });
    expect(mac.modelProcesses.execFile).not.toHaveBeenCalled();
  });

  it('counts the room of statfs alone where osascript says no whole number of bytes, and on Windows and Linux starts no program', async () => {
    const large = { ...modelFile('modnet.onnx', weights), size: 20 * GIB };
    const refusal = {
      reason: 'disk_space', message: `modnet needs ${20 * GIB} bytes on the disk and 1 GiB to spare, and ${10 * GIB} bytes are free.`,
    };
    const mac = await shellHarness(undefined, { LOCALAPPDATA: localData }, { platform: 'darwin' });
    mac.modelRoom.free = 10 * GIB;
    // osascript fails or is stopped when its time is up, whatever it wrote, or it writes nothing, or no whole number of bytes.
    const said = [
      { out: '', failed: true }, { out: `${30 * GIB}\n`, failed: true }, { out: '', failed: false }, { out: 'missing value\n', failed: false },
      { out: '-1\n', failed: false }, { out: '3.2e10\n', failed: false }, { out: `${2 ** 53}\n`, failed: false },
    ];
    for (const [at, each] of said.entries()) {
      Object.assign(mac.modelOsascript, each);
      await expect(downloadOf(mac, listingOf([large])), JSON.stringify(each)).rejects.toMatchObject(refusal);
      expect(mac.modelProcesses.execFile).toHaveBeenCalledTimes(at + 1);
    }
    expect(mac.net.fetch).not.toHaveBeenCalled();
    // On Windows and on Linux statfs counts alone, whatever osascript would say, and no program is started.
    for (const platform of ['win32', 'linux'] as const) {
      const other = await shellHarness(undefined, { LOCALAPPDATA: localData }, { platform });
      other.modelRoom.free = 10 * GIB;
      Object.assign(other.modelOsascript, { out: `${30 * GIB}\n`, failed: false });
      await expect(downloadOf(other, listingOf([large])), platform).rejects.toMatchObject(refusal);
      expect(other.modelProcesses.execFile).not.toHaveBeenCalled();
      expect(other.net.fetch).not.toHaveBeenCalled();
    }
  });
});

describe('the settings of workflows', () => {
  const home = path.join(path.resolve('/clavilux-test/home'), '.clavilux');
  const file = path.join(home, 'workflows.yml');
  const HEAD = '# The settings of workflows, as the settings of Clavilux wrote them. They count from the next start.';
  // What the shell wrote into the home of the program, beside the file or in its place.
  const writesAtHome = (shell: Awaited<ReturnType<typeof shellHarness>>) =>
    shell.disk.writeFile.mock.calls.filter(([to]) => path.dirname(String(to)) === home);
  const all = {
    enabled: false, keyword: false, heavy: ['make *', 'cargo test*'], quiet_hours: '23:00-08:00', caps: { USD: 5, CNY: 30.5 },
    task_caps: { USD: 2 }, fallback_tokens: 2000, allowed_services: ['deepseek', 'openai'], guideline: 4, concurrent: null,
  };

  it('are none where there is no file, in the home of the program as the service finds it', async () => {
    const shell = await shellHarness();
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'none', file, settings: {} });
    const elsewhere = await shellHarness(undefined, { CLAVILUX_HOME: path.resolve('/data/.clavilux') });
    expect((await elsewhere.invoke('workflow-settings')).file).toBe(path.join(path.resolve('/data/.clavilux'), 'workflows.yml'));
  });

  it('are written whole, as JSON after a line that says what wrote them, in the order of their names', async () => {
    const shell = await shellHarness();
    const given = { concurrent: 3, guideline: 4, heavy: ['  make *  '], enabled: true };
    expect(await shell.invoke('set-workflow-settings', given))
      .toEqual({ state: 'kept', file, settings: { enabled: true, heavy: ['make *'], guideline: 4, concurrent: 3 } });
    expect(shell.disk.mkdir).toHaveBeenCalledWith(home, { recursive: true });
    // Into a file of its own beside it, which is then put in its place.
    const [temporary, , options] = shell.disk.writeFile.mock.calls.at(-1)!;
    expect(path.dirname(temporary)).toBe(home);
    expect(options).toMatchObject({ flag: 'wx' });
    expect(shell.disk.rename).toHaveBeenLastCalledWith(temporary, file);
    expect(shell.files.get(file)).toBe(`${HEAD}\n{\n  "enabled": true,\n  "heavy": [\n    "make *"\n  ],\n  "guideline": 4,\n  "concurrent": 3\n}\n`);
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'kept', file, settings: { enabled: true, heavy: ['make *'], guideline: 4, concurrent: 3 } });
  });

  it('are those that the settings of Columbina wrote, under its line, and are written again under that of Clavilux', async () => {
    const shell = await shellHarness();
    shell.files.set(file, `${HEAD.replace('Clavilux', 'Columbina')}\n{"enabled": true, "guideline": 4}\n`);
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'kept', file, settings: { enabled: true, guideline: 4 } });
    await shell.invoke('set-workflow-settings', { enabled: false });
    expect(shell.files.get(file)).toBe(`${HEAD}\n{\n  "enabled": false\n}\n`);
  });

  it('take every setting that the service takes', async () => {
    const shell = await shellHarness();
    await shell.invoke('set-workflow-settings', all);
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'kept', file, settings: all });
    // Saving nothing is saving that every setting is the program's own.
    await shell.invoke('set-workflow-settings', {});
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'kept', file, settings: {} });
  });

  it.each([
    ['another key', { ...all, home: '/elsewhere' }],
    ['a key of the program', { approvals: 'never' }],
    ['no mapping', ['enabled']],
    ['nothing', null],
    ['a switch that is no switch', { enabled: 'yes' }],
    ['a keyword that is no switch', { keyword: 1 }],
    ['heavy commands that are no list', { heavy: 'make *' }],
    ['a heavy command that is empty', { heavy: ['  '] }],
    ['a heavy command that is too long', { heavy: ['x'.repeat(201)] }],
    ['a heavy command of two lines', { heavy: ['make\nrm -rf /'] }],
    ['a heavy command with a tab', { heavy: ['make\tall'] }],
    ['too many heavy commands', { heavy: Array.from({ length: 65 }, (_, index) => `job${index}`) }],
    ['quiet hours of another form', { quiet_hours: '9:00-17:00' }],
    ['quiet hours past midnight', { quiet_hours: '24:00-01:00' }],
    ['quiet hours with a line after them', { quiet_hours: '23:00-08:00\n' }],
    ['quiet hours that end where they begin', { quiet_hours: '08:00-08:00' }],
    ['a cap that is no mapping', { caps: [5] }],
    ['a cap of no currency', { caps: { '': 5 } }],
    ['a cap below nothing', { caps: { USD: -1 } }],
    ['a cap that is text', { task_caps: { USD: '5' } }],
    ['a cap that YAML would read as text', { caps: { USD: 1e-7 } }],
    ['a cap that is too high', { caps: { USD: 1e10 } }],
    ['a cap that is no number', { caps: { USD: Number.NaN } }],
    ['too many currencies', { caps: Object.fromEntries(Array.from({ length: 17 }, (_, index) => [`C${index}`, 1])) }],
    ['a ceiling of no tokens', { fallback_tokens: 0 }],
    ['a ceiling that is no whole number', { fallback_tokens: 1.5 }],
    ['a service by no name', { allowed_services: ['open ai'] }],
    ['a usual number of none', { guideline: 0 }],
    ['a usual number that is text', { guideline: '4' }],
    ['no agent at once', { concurrent: 0 }],
    ['agents at once that are no number', { concurrent: false }],
  ])('refuse %s, and write nothing', async (_, given) => {
    const shell = await shellHarness();
    await expect(shell.invoke('set-workflow-settings', given)).rejects.toThrow();
    expect(writesAtHome(shell)).toEqual([]);
    expect(shell.files.has(file)).toBe(false);
  });

  it('show a file of another kind as such, and never write over it', async () => {
    const shell = await shellHarness();
    shell.files.set(file, 'heavy: [make]\n');
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'other', file });
    await expect(shell.invoke('set-workflow-settings', { enabled: false })).rejects.toThrow('not written over');
    expect(shell.files.get(file)).toBe('heavy: [make]\n');
    expect(writesAtHome(shell)).toEqual([]);
    // JSON that holds what is not a setting is of another kind too, and so is a file larger than the service reads.
    shell.files.set(file, `${HEAD}\n{"enabled": true, "home": "/x"}`);
    expect((await shell.invoke('workflow-settings')).state).toBe('other');
    shell.files.set(file, `${HEAD}\n{"enabled": true}${' '.repeat(64 * 1024)}`);
    expect((await shell.invoke('workflow-settings')).state).toBe('other');
  });

  it.each([
    ['of notes of the user alone', '# my notes\n'],
    ['of notes of the user before settings', '# my notes\n{"enabled": true}\n'],
    ['of settings with no line that says what wrote them', '{"enabled": true}\n'],
    ['of notes of the user after the line that says what wrote them', `${HEAD}\n# my notes\n{"enabled": true}\n`],
  ])('show a file %s as one of another kind, and never write over it', async (_, text) => {
    const shell = await shellHarness();
    shell.files.set(file, text);
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'other', file });
    await expect(shell.invoke('set-workflow-settings', { enabled: false })).rejects.toThrow('not written over');
    expect(shell.files.get(file)).toBe(text);
    expect(writesAtHome(shell)).toEqual([]);
  });

  it('read a file that is empty, or whose line that says what wrote them ends as Windows ends lines, as written here', async () => {
    const shell = await shellHarness();
    for (const text of ['', ' \n\n']) {
      shell.files.set(file, text);
      expect(await shell.invoke('workflow-settings')).toEqual({ state: 'kept', file, settings: {} });
    }
    shell.files.set(file, `${HEAD}\r\n{"enabled": false}\r\n`);
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'kept', file, settings: { enabled: false } });
    await shell.invoke('set-workflow-settings', { enabled: true });
    expect(shell.files.get(file)).toBe(`${HEAD}\n{\n  "enabled": true\n}\n`);
  });

  it('read a file with no setting in it as the program\'s own', async () => {
    const shell = await shellHarness();
    shell.files.set(file, `${HEAD}\n\n`);
    expect(await shell.invoke('workflow-settings')).toEqual({ state: 'kept', file, settings: {} });
  });

  it('leave the file as it was where writing it fails', async () => {
    const shell = await shellHarness();
    await shell.invoke('set-workflow-settings', { enabled: false });
    const before = shell.files.get(file);
    shell.disk.writeFile.mockRejectedValueOnce(Object.assign(new Error('ENOSPC: no space left on device'), { code: 'ENOSPC' }));
    await expect(shell.invoke('set-workflow-settings', { enabled: true })).rejects.toThrow('ENOSPC');
    expect(shell.files.get(file)).toBe(before);
  });

  it('answer only the window of the application', async () => {
    const shell = await shellHarness();
    for (const channel of ['workflow-settings', 'set-workflow-settings']) {
      await expect(shell.handlers.get(`clavilux:${channel}`)!(shell.unrelated, { enabled: false })).rejects.toThrow('IPC sender');
    }
    expect(writesAtHome(shell)).toEqual([]);
  });
});

describe('what Columbina left behind', () => {
  const appData = path.resolve('/clavilux-test/appData');
  const userHome = path.resolve('/clavilux-test/home');
  const paths = { appData, userData: path.join(appData, 'Clavilux'), home: userHome };
  // The folders of the new name, which a user of Columbina has none of.
  const fresh = [path.join(appData, 'Clavilux'), path.join(userHome, '.clavilux'), path.join(userHome, 'Clavilux')];
  const log = path.resolve('/clavilux-test/logs/clavilux-service.log');

  it('takes every COLUMBINA_ variable for its CLAVILUX_ one where that is not set, before the service and the engine inherit them', async () => {
    const env: Record<string, string> = {
      COLUMBINA_SERVICE_EXECUTABLE: python, COLUMBINA_HOME: path.resolve('/old/home'), CLAVILUX_HOME: path.resolve('/new/home'),
      COLUMBINA_: 'no name', OTHER_COLUMBINA_X: 'not of the program',
    };
    const shell = await shellHarness(undefined, env);
    expect(env.CLAVILUX_SERVICE_EXECUTABLE).toBe(python);
    // What is set under the new name holds.
    expect(env.CLAVILUX_HOME).toBe(path.resolve('/new/home'));
    expect(Object.keys(env).filter(name => name.startsWith('CLAVILUX_')).sort()).toEqual(['CLAVILUX_HOME', 'CLAVILUX_SERVICE_EXECUTABLE']);
    await shell.invoke('start-chat');
    expect(shell.spawn.mock.calls.at(-1)![0]).toBe(python);
    expect(shell.spawn.mock.calls.at(-1)![2].env).toMatchObject({ CLAVILUX_SERVICE_EXECUTABLE: python, COLUMBINA_SERVICE_EXECUTABLE: python });
    expect(shell.files.get(log)).toContain('CLAVILUX_SERVICE_EXECUTABLE is taken from COLUMBINA_SERVICE_EXECUTABLE.');
    // On Windows a variable is the same in any case of its name.
    const windows: Record<string, string> = { Columbina_Video: '1' };
    await shellHarness(undefined, windows, { platform: 'win32' });
    expect(windows.CLAVILUX_VIDEO).toBe('1');
    const linux: Record<string, string> = { Columbina_Video: '1' };
    await shellHarness(undefined, linux, { platform: 'linux' });
    expect(linux).toEqual({ Columbina_Video: '1' });
  });

  it('moves the user data, the home of the program and the folder beside it to the new name at the first start, and never again', async () => {
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python }, { paths, gone: fresh });
    expect(shell.moves).toEqual([
      [path.join(appData, 'Columbina'), path.join(appData, 'Clavilux')],
      [path.join(userHome, '.columbina'), path.join(userHome, '.clavilux')],
      [path.join(userHome, 'Columbina'), path.join(userHome, 'Clavilux')],
    ]);
    // The user data was moved before the lock of one application at a time was asked for, which lies in it.
    expect(shell.app.setPath).not.toHaveBeenCalled();
    expect(shell.env.CLAVILUX_HOME).toBeUndefined();
    expect((await shell.invoke('start-chat')).cwd).toBe(path.join(userHome, 'Clavilux', 'chat'));
    const said = shell.files.get(log)!;
    expect(said).toContain(`The home of the program: ${path.join(userHome, '.columbina')} was moved to ${path.join(userHome, '.clavilux')}.`);
    expect(said).toContain(`The user data of the application: ${path.join(appData, 'Columbina')} was moved`);
    // Once the new folders are there, nothing is moved, whatever is left of the old.
    const again = await shellHarness(undefined, {}, { paths });
    expect(again.moves).toEqual([]);
  });

  it('uses the folders of the old name for this run where they cannot be moved, and tells the service and the engine so', async () => {
    const stuck = [path.join(appData, 'Columbina'), path.join(userHome, '.columbina'), path.join(userHome, 'Columbina')];
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python }, { paths, gone: fresh, stuck });
    expect(shell.moves).toEqual([]);
    expect(shell.app.setPath).toHaveBeenCalledWith('userData', path.join(appData, 'Columbina'));
    expect(shell.app.getPath('userData')).toBe(path.join(appData, 'Columbina'));
    expect(shell.env.CLAVILUX_HOME).toBe(path.join(userHome, '.columbina'));
    expect((await shell.invoke('start-chat')).cwd).toBe(path.join(userHome, 'Columbina', 'chat'));
    expect(shell.spawn.mock.calls.at(-1)![2].env.CLAVILUX_HOME).toBe(path.join(userHome, '.columbina'));
    expect((await shell.invoke('workflow-settings')).file).toBe(path.join(userHome, '.columbina', 'workflows.yml'));
    expect(shell.files.get(path.resolve('/clavilux-test/logs/clavilux-service.log')))
      .toContain(`The home of the program: ${path.join(userHome, '.columbina')} could not be moved (EBUSY`);
  });

  it('leaves a home that the user named where it is, and moves the folder beside it', async () => {
    const named = path.resolve('/data/.columbina-home');
    const shell = await shellHarness(undefined, { COLUMBINA_HOME: named }, { paths, gone: [...fresh, path.resolve('/data/Clavilux')] });
    expect(shell.env.CLAVILUX_HOME).toBe(named);
    expect(shell.moves).toEqual([
      [path.join(appData, 'Columbina'), path.join(appData, 'Clavilux')],
      [path.resolve('/data/Columbina'), path.resolve('/data/Clavilux')],
    ]);
  });

  it('leaves the user data of Columbina where it is while Columbina runs over it on macOS or Linux', async () => {
    const lock = path.join(appData, 'Columbina', 'SingletonLock');
    const held = await shellHarness(undefined, {}, { platform: 'darwin', paths, gone: fresh, links: { [lock]: 'here-4242' } });
    expect(held.moves.map(([from]) => from)).not.toContain(path.join(appData, 'Columbina'));
    expect(held.app.setPath).toHaveBeenCalledWith('userData', path.join(appData, 'Columbina'));
    // A lock that a process left that is gone, or that is of another computer whose disk this is, is no Columbina that runs here.
    const left = await shellHarness(undefined, {}, { platform: 'linux', paths, gone: fresh, links: { [lock]: 'here-31337' } });
    expect(left.moves[0]).toEqual([path.join(appData, 'Columbina'), path.join(appData, 'Clavilux')]);
    const other = await shellHarness(undefined, {}, { platform: 'linux', paths, gone: fresh, links: { [lock]: 'there-4242' } });
    expect(other.moves.map(([from]) => from)).not.toContain(path.join(appData, 'Columbina'));
    // User data that is named another way is the user's.
    const elsewhere = await shellHarness(undefined, {}, { paths: { ...paths, userData: path.resolve('/mine') }, gone: fresh });
    expect(elsewhere.moves.map(([from]) => from)).not.toContain(path.join(appData, 'Columbina'));
  });

  it('moves the folder of the AI models on Windows where no variable names it', async () => {
    const local = path.resolve('/local');
    const shell = await shellHarness(undefined, { LOCALAPPDATA: local }, { platform: 'win32', gone: [path.join(local, 'Clavilux')] });
    expect(shell.moves).toContainEqual([path.join(local, 'Columbina'), path.join(local, 'Clavilux')]);
    const stuck = await shellHarness(undefined, { LOCALAPPDATA: local }, { platform: 'win32', gone: [path.join(local, 'Clavilux')], stuck: [path.join(local, 'Columbina')] });
    expect(stuck.env.CLAVILUX_AI_HOME).toBe(path.join(local, 'Columbina'));
    const named = await shellHarness(undefined, { LOCALAPPDATA: local, COLUMBINA_AI_HOME: path.resolve('/models') }, { platform: 'win32', gone: [path.join(local, 'Clavilux')] });
    expect(named.moves).toEqual([]);
    const linux = await shellHarness(undefined, { LOCALAPPDATA: local }, { platform: 'linux', gone: [path.join(local, 'Clavilux')] });
    expect(linux.moves).toEqual([]);
  });

  it('moves .columbina of a project to .clavilux when the project is first needed, and repairs the worktrees in it', async () => {
    const safe = path.resolve('/tools/git');
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python, PATH: [path.resolve('/work/project'), safe].join(path.delimiter) });
    const cwd = await shell.select('/work/project');
    shell.plainFiles.add(path.join(cwd, 'git.exe'));
    shell.plainFiles.add(path.join(safe, 'git.exe'));
    shell.gone.add(path.join(cwd, '.clavilux'));
    shell.listed.set(path.join(cwd, '.clavilux', 'worktrees'), ['fix-1', 'notes.txt']);
    shell.plainFiles.add(path.join(cwd, '.clavilux', 'worktrees', 'notes.txt'));
    await shell.invoke('start', { cwd });
    await settled();
    expect(shell.moves).toEqual([[path.join(cwd, '.columbina'), path.join(cwd, '.clavilux')]]);
    expect(shell.spawn.mock.calls.find(([, args]) => args[0] === 'worktree')?.[0]).toBe(path.join(safe, 'git.exe'));
    expect(shell.gits).toEqual([{ args: ['worktree', 'repair', path.join(cwd, '.clavilux', 'worktrees', 'fix-1')], cwd }]);
    // Once moved, it is not moved again.
    await shell.invoke('start', { cwd });
    expect(shell.moves).toHaveLength(1);
    // A picture of a message of Columbina names the old folder, and is found in the new one.
    expect(await shell.invoke('kept-picture', '.columbina/attachments/20261016-153012/shot.png')).toBe('data:image/png;base64,AQID');
    expect(shell.disk.open).toHaveBeenLastCalledWith(path.join(cwd, '.clavilux', 'attachments', '20261016-153012', 'shot.png'), 'r');
  });

  it('keeps a project in .columbina for this run where that cannot be moved', async () => {
    const shell = await shellHarness(undefined, { CLAVILUX_SERVICE_EXECUTABLE: python });
    const cwd = await shell.select('/work/project');
    shell.gone.add(path.join(cwd, '.clavilux'));
    // The disk holds it open, as Windows does a folder that a program works in.
    shell.stuck.add(path.join(cwd, '.columbina'));
    await shell.invoke('start', { cwd });
    expect(shell.moves).toEqual([]);
    expect(shell.files.get(path.resolve('/clavilux-test/logs/clavilux-service.log')))
      .toContain(`The folder of the project: ${path.join(cwd, '.columbina')} could not be moved (EBUSY`);
    shell.drive.set(path.resolve('/home/me/shot.png'), { size: 10 });
    shell.dialog.showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths: [path.resolve('/home/me/shot.png')] });
    const told = await shell.invoke('choose-attachments', { language: 'en' }) as { attached: { id: string }[] };
    const { kept } = await shell.invoke('keep-attachments', told.attached.map(each => each.id)) as { kept: string[] };
    expect(kept[0]).toMatch(/^\.columbina\/attachments\/[^/]+\/shot\.png$/);
    expect(await shell.invoke('kept-picture', kept[0])).toBe('data:image/png;base64,AQID');
    expect(shell.disk.open).toHaveBeenLastCalledWith(path.join(cwd, '.columbina', 'attachments', ...kept[0].split('/').slice(2)), 'r');
  });

  it('starts with the system on Windows where Columbina did, and takes the item of Columbina off', async () => {
    const old = { name: 'dev.columbina.desktop', path: 'F:\Columbina\Columbina.exe', args: ['--hidden'], enabled: true };
    const shell = await shellHarness(undefined, {}, { packaged: true, launchItems: [old] });
    expect(shell.app.setLoginItemSettings).toHaveBeenCalledWith({ openAtLogin: true, path: 'Clavilux.exe', args: ['--hidden'] });
    expect(shell.app.setLoginItemSettings).toHaveBeenCalledWith({ openAtLogin: false, name: 'dev.columbina.desktop', path: old.path, args: ['--hidden'] });
    expect(shell.launchItems).toEqual([]);
    expect(await shell.invoke('login-item')).toEqual({ offered: true, on: true, approval: false });
    // One that the user turned off is taken off, and that of Clavilux stays off.
    const off = await shellHarness(undefined, {}, { packaged: true, launchItems: [{ ...old, enabled: false }] });
    expect(off.launchItems).toEqual([]);
    expect(await off.invoke('login-item')).toEqual({ offered: true, on: false, approval: false });
    // Other items are left alone, and in development nothing is looked at.
    const other = { name: 'Other', path: 'C:\other.exe', args: [], enabled: true };
    const left = await shellHarness(undefined, {}, { packaged: true, launchItems: [other] });
    expect(left.launchItems).toEqual([other]);
    expect(left.app.setLoginItemSettings).not.toHaveBeenCalled();
    const developing = await shellHarness(undefined, {}, { launchItems: [old] });
    expect(developing.launchItems).toEqual([old]);
  });
});
