// Try the package that electron/package.mjs made on this system, as someone who downloads it would
// have it: the pages and the icon are in it, and its Python runs Clavilux on its own.
// The Python is given a home of its own, a keyring that keeps nothing and a scripted model, so no key
// and no service of a model is needed. It answers a task, and it greets and leaves as the window has
// it do. Nothing of this is written into the package. Before that, its licences and notices are
// looked at, and the whole of it is looked through for what a package must not bring
// (scripts/package-hygiene.mjs).
import { spawn, spawnSync } from 'node:child_process';
import { mkdir, mkdtemp, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import { homedir, tmpdir } from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { checkPackageAssets } from './check-package-assets.mjs';
import { ICON_FILE, ICON_SIZES, iconFileOf } from './draw-icon.mjs';
import { NOTICES_FILE } from './npm-notices.mjs';
import { hygieneProblems } from './package-hygiene.mjs';
import { CREDITS_FILE, LICENCES_FOLDER } from './package-licences.mjs';

/** The files of the folder of the licences that every package has. */
const LICENCE_FILES = [
  'README.txt', 'Clavilux-LICENSE.txt', 'Electron-LICENSE.txt', 'Chromium-LICENSES.html', 'npm-THIRD-PARTY-NOTICES.txt',
  'Python-LICENSE.txt', 'Python-THIRD-PARTY-NOTICES.txt', 'ASSET-NOTICES.txt', CREDITS_FILE,
];

const systems = {
  win32: { arch: 'x64', python: ['python.exe'] },
  darwin: { arch: 'arm64', python: ['bin', 'python3'] },
};
const system = systems[process.platform];
if (!system || process.arch !== system.arch) throw new Error(`There is no package for ${process.platform} ${process.arch}.`);
const desktop = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const folder = path.join(desktop, 'release', `Clavilux-${process.platform}-${system.arch}`);
const application = process.platform === 'darwin' ? path.join(folder, 'Clavilux.app') : folder;
const resources = process.platform === 'darwin' ? path.join(application, 'Contents', 'Resources') : path.join(folder, 'resources');
const python = path.join(resources, 'python', ...system.python);
// What the shell starts the service with, before the command.
const flags = ['-I', '-B', '-m', 'clavilux'];

/** Say what failed, and stop. */
function fail(why) {
  throw new Error(`The package is not as it should be: ${why}`);
}

/** Every file under a folder, with its size and the time it was last written. */
async function listing(root) {
  const files = new Map();
  async function visit(directory) {
    for (const entry of await readdir(directory, { withFileTypes: true })) {
      const location = path.join(directory, entry.name);
      if (entry.isDirectory()) await visit(location);
      else {
        const details = await stat(location).catch(() => null);
        files.set(path.relative(root, location), details ? `${details.size} ${details.mtimeMs}` : 'a link to nothing');
      }
    }
  }
  await visit(root);
  return files;
}

/** What the Python of the package writes for a command of Clavilux, once it has ended well. */
function said(args, options) {
  const result = spawnSync(python, [...flags, ...args], { encoding: 'utf8', timeout: 120_000, ...options });
  if (result.error) throw result.error;
  if (result.status !== 0) fail(`clavilux ${args[0]} ended with ${result.status ?? result.signal}:\n${result.stderr}`);
  return result.stdout.trim();
}

/** Greet the service and leave, as the window does, and return what it answered to the greeting. */
function greetAndLeave(options) {
  return new Promise((resolve, reject) => {
    const service = spawn(python, [...flags, 'serve'], { ...options, stdio: ['pipe', 'pipe', 'pipe'] });
    const answers = [];
    let errors = '';
    const timer = setTimeout(() => { service.kill(); reject(new Error('The service did not answer and leave within a minute.')); }, 60_000);
    service.stderr.on('data', (chunk) => { errors += chunk; });
    createInterface({ input: service.stdout }).on('line', (line) => {
      answers.push(JSON.parse(line));
      if (answers.length === 1) service.stdin.end(`${JSON.stringify({ jsonrpc: '2.0', id: 2, method: 'shutdown' })}\n`);
    });
    service.on('error', reject);
    service.on('close', (code) => {
      clearTimeout(timer);
      if (code !== 0) reject(new Error(`The service ended with ${code}:\n${errors}`));
      else resolve(answers);
    });
    const greeting = { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocol: 1, client: { name: 'try-package', version: '0' } } };
    service.stdin.write(`${JSON.stringify(greeting)}\n`);
  });
}

// What the window shows.
const appRoot = path.join(resources, 'app');
const { main } = JSON.parse(await readFile(path.join(appRoot, 'package.json'), 'utf8'));
const shellFiles = new Set([path.resolve(appRoot, main)]);
for (const panel of ['', 'key-', 'feishu-', 'wecom-', 'qq-', 'pet-', 'scopes-']) {
  shellFiles.add(path.join(appRoot, 'electron', panel + 'preload.cjs'));
}
// Follow relative imports in the packaged files, including modules that load other modules.
for (const file of shellFiles) {
  if (!file.startsWith(appRoot + path.sep)) fail('Shell dependency outside the package: ' + file);
  const source = await readFile(file, 'utf8');
  for (const [, relative] of source.matchAll(/\brequire\(\s*['"](\.{1,2}\/[^'"]+)['"]\s*\)/g)) {
    shellFiles.add(path.resolve(path.dirname(file), relative));
  }
  for (const [, companion] of source.matchAll(/path\.(?:join|resolve)\(__dirname,\s*['"]([^'"/]+\.(?:cjs|mjs|ico))['"]\)/g)) {
    if (!(await stat(path.join(path.dirname(file), companion))).isFile()) fail('Missing ' + companion);
  }
}
const page = path.join(appRoot, 'dist');
for (const name of ['index.html', 'key.html', 'feishu.html', 'wecom.html', ICON_FILE, ...ICON_SIZES.map(iconFileOf), 'ASSET-NOTICES.txt']) {
  await stat(path.join(page, name)).catch(() => fail(`it has no ${name}`));
}
await checkPackageAssets(page);

// The licences and notices: gathered in resources/licenses (scripts/package-licences.mjs), with those of
// the engine and what credits.json says it brings beside them; on Windows the LICENSE.txt at the top of
// the package is Clavilux's, and Electron's LICENSE is no longer there.
const licences = path.join(resources, LICENCES_FOLDER);
for (const name of LICENCE_FILES) await stat(path.join(licences, name)).catch(() => fail(`it has no ${LICENCES_FOLDER}/${name}`));
await stat(path.join(page, NOTICES_FILE)).catch(() => fail(`its page has no ${NOTICES_FILE}`));
const claviluxLicence = await readFile(path.join(desktop, '..', 'LICENSE'), 'utf8');
if (await readFile(path.join(licences, 'Clavilux-LICENSE.txt'), 'utf8') !== claviluxLicence) fail('its Clavilux-LICENSE.txt is not the LICENSE of the repository');
if (process.platform === 'win32') {
  if (await readFile(path.join(folder, 'LICENSE.txt'), 'utf8').catch(() => null) !== claviluxLicence) fail('the LICENSE.txt at its top is not that of Clavilux');
  if (await stat(path.join(folder, 'LICENSE')).then(() => true, () => false)) fail('the LICENSE of Electron is still at its top, where it would be taken for that of Clavilux');
}
const credits = JSON.parse(await readFile(path.join(licences, CREDITS_FILE), 'utf8'));
const engineLicences = path.join(resources, 'engine', 'licenses');
for (const [brought, notices] of [[true, 'FFmpeg'], [credits.dxc, 'DirectXShaderCompiler'], [credits.lensfun, 'Lensfun'], [credits.onnxruntime, 'ONNXRuntime']]) {
  const there = await stat(path.join(engineLicences, notices)).then(() => true, () => false);
  if (brought && !there) fail(`credits.json says that it brings what engine/licenses/${notices} would hold the notices of, and there is none`);
  if (!brought && there) fail(`it has engine/licenses/${notices}, and credits.json says that it does not bring that`);
}
if (credits.lensfun !== (await readdir(path.join(resources, 'lensfun')).catch(() => [])).length > 0) fail('credits.json and the folder lensfun do not agree on whether it brings the database of Lensfun');

// Nothing that names the computer it was made on, no symbols, no tests of CPython, no key
// (scripts/package-hygiene.mjs). An engine built without --remap-path-prefix names the crates of Cargo:
// CLAVILUX_PACKAGE_HYGIENE=warn says so and goes on, for a package tried on the computer that made it.
const cargoHome = process.env.CARGO_HOME || path.join(homedir(), '.cargo');
const problems = await hygieneProblems({
  root: application,
  checkout: path.resolve(desktop, '..'),
  cargo: [path.join(cargoHome, 'registry'), path.join(cargoHome, 'git')],
  engine: path.relative(application, path.join(resources, 'engine')).split(path.sep).join('/'),
});
if (problems.length > 0) {
  const said = `${problems.length} files are not clean:\n${problems.slice(0, 40).join('\n')}${problems.length > 40 ? '\n…' : ''}`;
  if (process.env.CLAVILUX_PACKAGE_HYGIENE === 'warn') console.warn(`The package is not clean, and this is allowed by CLAVILUX_PACKAGE_HYGIENE=warn: ${said}`);
  else fail(said);
}

const before = await listing(path.join(resources, 'python'));
const work = await mkdtemp(path.join(tmpdir(), 'clavilux-try-'));
let version;
try {
  const project = path.join(work, 'project');
  await mkdir(project);
  const env = { ...process.env, CLAVILUX_HOME: path.join(work, 'home'), PYTHON_KEYRING_BACKEND: 'keyring.backends.null.Keyring' };
  for (const name of Object.keys(env)) if (/KEY|TOKEN|SECRET/.test(name) && name !== 'PYTHON_KEYRING_BACKEND') delete env[name];

  version = said(['--version'], { env });
  if (!/^clavilux \d+\.\d+\.\d+/.test(version)) fail(`it says its version is ${JSON.stringify(version)}`);

  // The assistant in Feishu: its command answers, and its Python has the package of its connection.
  const feishu = JSON.parse(said(['feishu', '--status', '--json'], { env }));
  if (feishu.set_up !== false || feishu.running !== false) fail(`the assistant in Feishu says ${JSON.stringify(feishu)}`);
  const connection = spawnSync(python, ['-I', '-B', '-c', 'import websockets'], { encoding: 'utf8', timeout: 120_000, env });
  if (connection.status !== 0) fail(`its Python has no websockets for the assistant in Feishu:\n${connection.stderr}`);

  // The assistant in WeCom: its command answers, and its Python decrypts the files that WeCom sends.
  const wecom = JSON.parse(said(['wecom', '--status', '--json'], { env }));
  if (wecom.set_up !== false || wecom.running !== false) fail(`the assistant in WeCom says ${JSON.stringify(wecom)}`);
  const decryption = spawnSync(python, ['-I', '-B', '-c', 'import websockets, cryptography'], { encoding: 'utf8', timeout: 120_000, env });
  if (decryption.status !== 0) fail(`its Python has no cryptography for the assistant in WeCom:\n${decryption.stderr}`);

  const patch = path.join(work, 'patch.yml');
  await writeFile(patch, [
    '- id: model',
    '  plugin: clavilux.llm.adapters.scripted',
    '  config:',
    '    provider: deepseek',
    '    replies:',
    '      - text: The package works.',
    '',
  ].join('\n'));
  const answer = said(['run', '--patch', patch, '--cwd', project, 'Say whether the package works.'], { env, cwd: project });
  if (answer !== 'The package works.') fail(`a task was answered with ${JSON.stringify(answer)}`);

  const [greeted, left, ...more] = await greetAndLeave({ env, cwd: project });
  // The folder is named as the service finds it, which may be another spelling of the same folder.
  const greetedIn = typeof greeted?.result?.cwd === 'string' ? path.basename(greeted.result.cwd) : null;
  if (greeted?.id !== 1 || greeted.result?.server?.name !== 'clavilux' || greetedIn !== 'project') {
    fail(`the service greeted with ${JSON.stringify(greeted)}`);
  }
  if (left?.id !== 2 || 'error' in left || more.length > 0) fail(`the service left with ${JSON.stringify([left, ...more])}`);
} finally {
  await rm(work, { recursive: true, force: true });
}

const after = await listing(path.join(resources, 'python'));
const changed = [...new Set([...before.keys(), ...after.keys()])].filter((file) => before.get(file) !== after.get(file));
if (changed.length > 0) fail(`its Python wrote into it: ${changed.slice(0, 10).join(', ')}`);
if (process.platform === 'darwin') {
  const sealed = spawnSync('codesign', ['--verify', '--deep', '--strict', application], { encoding: 'utf8' });
  if (sealed.status !== 0) fail(`its seal is broken:\n${sealed.stderr}`);
  // The host of the studio's view: there, signed, for this processor, and a module that Node loads.
  const host = path.join(resources, 'app', 'build', 'view-host', 'view_host.node');
  await stat(host).catch(() => fail('it has no host of the view (build/view-host/view_host.node)'));
  const signed = spawnSync('codesign', ['--verify', '--strict', host], { encoding: 'utf8' });
  if (signed.status !== 0) fail(`its host of the view is not signed:\n${signed.stderr}`);
  const archs = spawnSync('lipo', ['-archs', host], { encoding: 'utf8' });
  if (archs.status !== 0 || !archs.stdout.split(/\s+/).includes(process.arch)) fail(`its host of the view is not built for ${process.arch}: ${archs.stdout}${archs.stderr}`);
  const loaded = spawnSync(process.execPath, ['-e', `const host = require(${JSON.stringify(host)}); if (['host', 'unhost', 'screen'].some(name => typeof host[name] !== 'function')) process.exit(3);`], { encoding: 'utf8' });
  if (loaded.status !== 0) fail(`its host of the view does not load:\n${loaded.stderr}`);
}
console.log(`The package works: ${version}, ${before.size} files of Python, none written to.`);
