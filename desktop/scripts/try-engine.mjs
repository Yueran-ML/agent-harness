// Try the engine of the studio in the package that electron/package.mjs made on Windows or on macOS,
// as on a system with nothing else installed: with the system alone on PATH, and no FFMPEG_DIR,
// COLUMBINA_ENGINE or COLUMBINA_PROXY_FFMPEG.
//   - resources/engine (Columbina.app/Contents/Resources/engine on macOS) holds exactly the engine,
//     the libraries of FFmpeg, its ffmpeg and ffprobe, on Windows Microsoft's DXC (dxcompiler.dll and dxil.dll of
//     one version, 1.8.2502 or later, unless the package was made with COLUMBINA_DXC=none, which is
//     then set here too) and onnxruntime/ where the package brings ONNX Runtime, and the notices;
//   - the notices hold the license files of FFmpeg and of each library linked into it (and on
//     Windows the NOTICES.txt, BUILD.txt and changes.diff of its build), of the DXC, of OpenColorIO and the libraries linked
//     with it, of LibRaw, of ONNX Runtime and of the database of Lensfun where the package brings
//     them, and of each crate, which THIRD_PARTY_ENGINE.md lists;
//   - on Windows, the engine needs no C runtime beside it (it is linked with it statically); on
//     macOS, `otool -L` lists nothing but the files of the folder, by @loader_path, and macOS itself,
//     every file is for Apple silicon and macOS 12, keeps no search path and is signed, and so is
//     the ONNX Runtime of onnxruntime/ where the package brings it (placeMacOrt);
//   - each library says that it is of the LGPL, and ffmpeg and ffprobe start and are LGPL builds;
//   - a headless engine starts with the libraries beside it, says on Windows that it will compile
//     its shaders with the DXC beside it (FXC without one), says where it listens, and ends by
//     itself once it has been idle;
//   - an engine of the desktop's kind takes in a film of 4K HEVC of 10 bits, finds the ffmpeg
//     beside it, and makes the film's proxy with it once that is asked for (media.make_proxy).
// The film is made by an ffmpeg with libx265: COLUMBINA_TEST_FFMPEG by its whole path, else the
// first on PATH (on CI the GPL build of .github/scripts/ffmpeg.sh on Windows, and the ffmpeg of
// Homebrew on macOS, named by COLUMBINA_TEST_FFMPEG; it is not in the package). Nothing is
// written into the package but what the engine writes in a project of its own.
//
//   node scripts/try-engine.mjs
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, realpathSync } from 'node:fs';
import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import {
  checkMacFolder, cleanEnvironment, DXC_FILES, dxcIn, LOADER_PATH, lgplConfiguration, libraryLicense, machO, ORT_DLL, ORT_LICENCES, ORT_MAC_LIBRARY,
  runtimeImports, strangers,
} from '../electron/engine-bundle.mjs';
import {
  FFMPEG_OWN_LICENSES, FFMPEG_SHA256, FFMPEG_WINDOWS_NAME, FFMPEG_WINDOWS_RECORDS, FFMPEG_WINDOWS_RUNTIME, ffmpegLibraries, LENSFUN_LICENCE_FILE, LIBRAW_FILES, LIBRAW_VERSION, OCIO_PARTS, OCIO_VERSION } from './engine-notices.mjs';

/** The folder of the engine in the package of each system, its programs, and the libraries of FFmpeg beside them. */
const systems = {
  win32: {
    resources: ['resources'], engine: 'columbina-engine.exe', ffmpeg: 'ffmpeg.exe', ffprobe: 'ffprobe.exe',
    // No avdevice: Columbina's build of Windows is configured with --disable-avdevice.
    libraries: ['avcodec-63.dll', 'avfilter-12.dll', 'avformat-63.dll', 'avutil-61.dll', 'swresample-7.dll', 'swscale-10.dll'],
  },
  darwin: {
    resources: ['Columbina.app', 'Contents', 'Resources'], engine: 'columbina-engine', ffmpeg: 'ffmpeg', ffprobe: 'ffprobe',
    libraries: ['libavcodec.63.dylib', 'libavdevice.63.dylib', 'libavfilter.12.dylib', 'libavformat.63.dylib', 'libavutil.61.dylib', 'libswresample.7.dylib', 'libswscale.10.dylib'],
  },
};
const system = systems[process.platform];
if (!system) {
  console.log('Packages bring an engine only on Windows and macOS, for now: there is nothing to try here.');
  process.exit(0);
}
const windows = process.platform === 'win32';
const desktop = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const folder = path.join(desktop, 'release', `Columbina-${process.platform}-${process.arch}`, ...system.resources, 'engine');
const engine = path.join(folder, system.engine);

/** Say what failed, and stop. */
function fail(why) {
  throw new Error(`The engine of the package is not as it should be: ${why}`);
}

// What the folder holds: no more, no less. DXC is brought on Windows only.
const withDxc = windows && process.env.COLUMBINA_DXC?.toLowerCase() !== 'none';
// ONNX Runtime and the database of Lensfun are brought where the packaging was given them.
const withOrt = existsSync(path.join(folder, 'onnxruntime'));
const ortLibrary = windows ? ORT_DLL : ORT_MAC_LIBRARY;
const withLensfun = existsSync(path.join(folder, '..', 'lensfun'));
const expected = [
  'THIRD_PARTY_ENGINE.md', system.engine, system.ffmpeg, system.ffprobe, 'licenses', ...system.libraries, ...(withDxc ? DXC_FILES : []),
  ...(withOrt ? ['onnxruntime'] : []),
].sort();
const found = (await readdir(folder).catch(() => fail(`there is no ${folder}`))).sort();
if (JSON.stringify(found) !== JSON.stringify(expected)) fail(`it holds ${found.join(', ')}, and not ${expected.join(', ')}`);
if (withOrt) {
  const ort = (await readdir(path.join(folder, 'onnxruntime'))).sort();
  if (JSON.stringify(ort) !== JSON.stringify([ortLibrary])) fail(`its onnxruntime/ holds ${ort.join(', ')}, and not ${ortLibrary} alone`);
}
const notices = [
  'licenses/FFmpeg/LICENSE.txt', ...FFMPEG_OWN_LICENSES.map((file) => `licenses/FFmpeg/FFmpeg/${file}`),
  ...ffmpegLibraries(process.platform).flatMap((one) => one.files.map((file) => `licenses/FFmpeg/${one.name}/${file}`)),
  ...(windows ? FFMPEG_WINDOWS_RUNTIME.flatMap((one) => one.files.map((file) => `licenses/FFmpeg/${one.name}/${file}`)) : []),
  ...(windows ? FFMPEG_WINDOWS_RECORDS.filter((name) => name !== 'MANIFEST.sha256').map((name) => `licenses/FFmpeg/${name}`) : []),
  ...(withDxc ? ['licenses/DirectXShaderCompiler/THIRD-PARTY-NOTICES.txt'] : []),
  ...(withOrt ? ORT_LICENCES.map((file) => `licenses/ONNXRuntime/${file}`) : []),
  ...(withLensfun ? [`licenses/Lensfun/${LENSFUN_LICENCE_FILE}`] : []),
];
for (const notice of notices) {
  if (!existsSync(path.join(folder, notice))) fail(`it has no ${notice}`);
}
const dxc = withDxc ? dxcIn(folder) : undefined;
if (dxc?.why) fail(`its DXC will not do: ${dxc.why}`);
if (dxc && !(await readFile(path.join(folder, 'THIRD_PARTY_ENGINE.md'), 'utf8')).includes(`are of version ${dxc.version}`)) {
  fail('THIRD_PARTY_ENGINE.md does not give the terms and the version of the DXC beside the engine');
}
// OpenColorIO, linked into the engine: the license files of it and of each library linked with it.
for (const part of OCIO_PARTS) {
  for (const file of part.files) {
    if (!existsSync(path.join(folder, 'licenses', part.name, file))) fail(`it has no licenses/${part.name}/${file}, of the ${part.name} linked into the engine`);
  }
}
const told = await readFile(path.join(folder, 'THIRD_PARTY_ENGINE.md'), 'utf8');
if (!told.includes(`linked statically with OpenColorIO ${OCIO_VERSION}`)) fail(`THIRD_PARTY_ENGINE.md does not list OpenColorIO ${OCIO_VERSION} and the libraries linked with it`);
// LibRaw, compiled into the engine: its licence (the CDDL, under which it is used) and its COPYRIGHT.
for (const file of LIBRAW_FILES) {
  if (!existsSync(path.join(folder, 'licenses', 'LibRaw', file))) fail(`it has no licenses/LibRaw/${file}, of the LibRaw compiled into the engine`);
}
if (!told.includes(`linked statically with LibRaw ${LIBRAW_VERSION}`)) fail(`THIRD_PARTY_ENGINE.md does not list LibRaw ${LIBRAW_VERSION} and where its source is`);
// The FFmpeg, built from the tarball of its release: the notices name it, and its SHA-256; on Windows the build too.
if (!told.includes(FFMPEG_SHA256)) fail('THIRD_PARTY_ENGINE.md does not name the source of the FFmpeg and its SHA-256');
if (windows && !told.includes(FFMPEG_WINDOWS_NAME)) fail(`THIRD_PARTY_ENGINE.md does not name the build of FFmpeg, ${FFMPEG_WINDOWS_NAME}`);
// Nothing is shipped that is meant for another system, or for those who keep the repository.
if (/<!--|-->/.test(told) || (windows ? /\.dylib\b|@loader_path|BtbN/ : /\.dll\b|BtbN/).test(told)) fail('THIRD_PARTY_ENGINE.md holds passages that are not for this system');
// The crates, as many rows of the list of crates as folders of their licenses.
const crates = await readdir(path.join(folder, 'licenses', 'crates'));
const listed = told.slice(told.indexOf('## Rust crates in the engine')).match(/^\| \S+ \| \d\S* \|/gm) ?? [];
if (crates.length === 0 || listed.length !== crates.length) fail(`THIRD_PARTY_ENGINE.md lists ${listed.length} crates, and licenses/crates holds ${crates.length}`);

if (windows) {
  const runtime = runtimeImports(engine);
  if (runtime.length > 0) fail(`the engine imports ${runtime.join(', ')}, and is to have the C runtime in itself`);
} else {
  // Each loads the others by @loader_path, and nothing else but macOS; each is signed.
  checkMacFolder(folder, [system.engine, system.ffmpeg, system.ffprobe, ...system.libraries]);
  if (withOrt) {
    // ONNX Runtime too: for Apple silicon, of the install name @loader_path/libonnxruntime.dylib,
    // loading nothing but macOS itself, with no search path, and signed.
    const library = path.join(folder, 'onnxruntime', ORT_MAC_LIBRARY);
    const said = machO(await readFile(library), library);
    const problems = strangers(spawnSync('otool', ['-L', library], { encoding: 'utf8' }).stdout ?? '', new Set([ORT_MAC_LIBRARY]));
    if (said.cpu !== 0x0100000c) problems.push(`it is made for the processor 0x${said.cpu.toString(16)}`);
    if (said.id !== `${LOADER_PATH}/${ORT_MAC_LIBRARY}`) problems.push(`its install name is ${said.id}`);
    if (said.rpaths.length > 0) problems.push(`it keeps the search paths ${said.rpaths.join(', ')}`);
    if (spawnSync('codesign', ['--verify', '--strict', library]).status !== 0) problems.push('its signature does not hold');
    if (problems.length > 0) fail(`its onnxruntime/${ORT_MAC_LIBRARY} is not as macOS is to load it: ${problems.join('; ')}`);
  }
}
// The libraries, and the ffmpeg of the package with nothing but the system on PATH, are of the LGPL.
for (const name of system.libraries) libraryLicense(path.join(folder, name));
lgplConfiguration(path.join(folder, system.ffmpeg));
lgplConfiguration(path.join(folder, system.ffprobe));
const env = cleanEnvironment();
for (const name of Object.keys(env)) if (/^(FFMPEG_DIR|COLUMBINA_)/i.test(name)) delete env[name];

/** The first line that a program writes on stdout, as JSON, within a time. */
async function firstLine(child, seconds) {
  const lines = createInterface({ input: child.stdout });
  const timer = setTimeout(() => child.kill(), seconds * 1000);
  try {
    const [line] = await Promise.race([
      once(lines, 'line'),
      once(child, 'exit').then(([code, signal]) => {
        const why = code >>> 0 === 0xc0000135 ? 'a library was not found' : signal === 'SIGABRT' ? 'dyld may not have found a library: see its stderr' : 'see its stderr';
        return fail(`the engine ended with ${code ?? signal} (${why}) before it listened`);
      }),
    ]);
    return JSON.parse(line);
  } finally {
    clearTimeout(timer);
  }
}

/** The stderr of the engine, one JSON object a line, kept. */
function logOf(child) {
  const events = [];
  createInterface({ input: child.stderr }).on('line', (line) => {
    try { events.push(JSON.parse(line)); } catch { events.push({ text: line }); }
  });
  return events;
}

const work = await mkdtemp(path.join(tmpdir(), 'columbina-try-engine-'));
try {
  // A headless engine: it listens, and ends with 0 once it has been idle for 2 s.
  const headless = spawn(engine, ['--project', path.join(work, 'headless'), '--headless', '--idle-seconds', '2'], { env, cwd: work, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  const headlessLog = logOf(headless);
  const said = await firstLine(headless, 30);
  if (typeof said.listening !== 'string' || said.protocol !== 2) fail(`the headless engine said ${JSON.stringify(said)}`);
  const ending = setTimeout(() => headless.kill(), 30_000);
  const [code] = await once(headless, 'exit');
  clearTimeout(ending);
  if (code !== 0) fail(`the headless engine ended with ${code} after it was idle:\n${JSON.stringify(headlessLog)}`);
  if (windows) {
    // Which compiler of shaders it chose, at its start (no card is made for it).
    const compiler = headlessLog.find((event) => event.event === 'shader_compiler');
    const wanted = withDxc
      ? { compiler: 'dxc', path: path.join(folder, 'dxcompiler.dll'), by: 'beside the executable' }
      : { compiler: 'fxc', path: null, by: 'default' };
    if (compiler?.compiler !== wanted.compiler || compiler.by !== wanted.by
      || (compiler.path ?? null)?.toLowerCase() !== wanted.path?.toLowerCase()) {
      fail(`the headless engine chose to compile its shaders as ${JSON.stringify(compiler)}, and not as ${JSON.stringify(wanted)}`);
    }
    console.log(`A headless engine listened at ${said.listening}, would compile its shaders with ${compiler.compiler}${dxc ? ` ${dxc.version}` : ''}, and ended by itself once idle.`);
  } else {
    console.log(`A headless engine listened at ${said.listening}, and ended by itself once idle.`);
  }

  // A film of 4K HEVC of 10 bits, in long groups of frames: one that is given a proxy.
  const maker = process.env.COLUMBINA_TEST_FFMPEG || 'ffmpeg';
  const film = path.join(work, 'film-4k-hevc10.mp4');
  const made = spawnSync(maker, [
    '-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=size=3840x2160:rate=30:duration=2',
    '-c:v', 'libx265', '-preset', 'ultrafast', '-pix_fmt', 'yuv420p10le', '-x265-params', 'log-level=error:keyint=30', '-tag:v', 'hvc1', film,
  ], { encoding: 'utf8', timeout: 300_000 });
  if (made.error || made.status !== 0) fail(`the film could not be made with ${maker} (an ffmpeg with libx265, named by COLUMBINA_TEST_FFMPEG):\n${made.error?.message ?? made.stderr}`);

  // The engine of the desktop: it ends when its stdin is closed, and makes proxies.
  const project = path.join(work, 'studio');
  const desktopEngine = spawn(engine, ['--project', project], { env, cwd: work, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
  const log = logOf(desktopEngine);
  try {
    const listening = await firstLine(desktopEngine, 30);
    const connection = net.connect(listening.listening);
    await once(connection, 'connect');
    const answers = new Map();
    const proxies = [];
    createInterface({ input: connection }).on('line', (line) => {
      const message = JSON.parse(line);
      if (message.id !== undefined) answers.set(message.id, message);
      else if (message.method === 'media.proxy') proxies.push(message.params);
    });
    let id = 0;
    const ask = async (method, params) => {
      id += 1;
      const asked = id;
      connection.write(`${JSON.stringify({ jsonrpc: '2.0', id: asked, method, params })}\n`);
      for (let waited = 0; !answers.has(asked); waited += 50) {
        if (waited > 60_000) fail(`${method} was not answered within a minute`);
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
      const answer = answers.get(asked);
      if (answer.error) fail(`${method} was answered with ${JSON.stringify(answer.error)}`);
      return answer.result;
    };
    const hello = await ask('hello', { client: 'cli', protocol: 2 });
    if (hello.headless !== false) fail(`the engine of the desktop said hello with ${JSON.stringify(hello)}`);
    if (!Number.isSafeInteger(hello.features) || hello.features < 1) fail(`the engine of the package tells no features of 0.2.0 in hello: ${JSON.stringify(hello)}`);
    const { added: [media] } = await ask('media.import', { paths: [film] });
    // No desktop tells this engine of its user, so it makes no proxy unasked (PROTOCOL.md, "Work done unasked"): this one is asked for.
    await ask('media.make_proxy', { media });
    const started = Date.now();
    let last;
    while (!last || !['done', 'failed'].includes(last.state)) {
      if (Date.now() - started > 300_000) fail(`the proxy was not made within 5 minutes: ${JSON.stringify(proxies)}`);
      await new Promise((resolve) => setTimeout(resolve, 200));
      last = proxies.filter((one) => one.media === media).at(-1);
    }
    const ffmpegFound = log.find((event) => event.event === 'proxy_ffmpeg');
    const beside = path.join(folder, system.ffmpeg);
    const isBeside = (found) => (windows
      ? path.resolve(found).toLowerCase() === beside.toLowerCase()
      : existsSync(found) && realpathSync(found) === realpathSync(beside));
    if (!ffmpegFound?.path || !isBeside(ffmpegFound.path)) {
      fail(`the engine took the ffmpeg of its proxies from ${JSON.stringify(ffmpegFound)}, not from beside it`);
    }
    if (last.state !== 'done') fail(`the proxy failed: ${last.message}\n${JSON.stringify(log.filter((event) => /^proxy_/.test(event.event ?? '')))}`);
    const proxyMade = log.find((event) => event.event === 'proxy_made');
    const files = await readdir(path.join(project, 'cache', 'proxies'));
    if (!files.some((name) => name.startsWith(`${media}-`) && name.endsWith('.mov'))) fail(`there is no proxy in cache/proxies: ${files.join(', ')}`);
    console.log(`The engine of the desktop made the proxy of 4K HEVC of 10 bits with ${ffmpegFound.path} (${JSON.stringify(proxyMade ?? {})}).`);
    connection.destroy();
  } finally {
    desktopEngine.stdin.end();
    const timer = setTimeout(() => desktopEngine.kill(), 30_000);
    const [ended] = desktopEngine.exitCode === null ? await once(desktopEngine, 'exit') : [desktopEngine.exitCode];
    clearTimeout(timer);
    if (ended !== 0) { console.error(`The engine of the desktop ended with ${ended} once its stdin was closed.`); process.exitCode = 1; }
  }
} finally {
  await rm(work, { recursive: true, force: true });
}
console.log('The engine of the package works on its own.');
