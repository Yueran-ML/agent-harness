// Package the application for the system that this runs on, and zip it for a release: Windows on
// x64, or macOS on Apple silicon. The package brings the Python of build/python, which runs on the
// system that it was put together on, so each package is made on its own system.
//
// Before this: `npm run build`, and `node scripts/prepare-python.mjs`. `npm run package` does all three.
// The engine of the studio comes along too, with the LGPL FFmpeg that it is built with (see
// engine-bundle.mjs): its build is engine/target/release, or --engine-build=<dir>, and the
// FFmpeg is --ffmpeg=<dir>, else CLAVILUX_FFMPEG_LGPL, else FFMPEG_DIR, as in
// `npm run package -- --ffmpeg=F:\toolchain\columbina-ffmpeg-9.0.3-1`: on Windows the unpacked zip of
// Clavilux's own build (.github/scripts/ffmpeg-lgpl-windows.sh), on macOS the one that
// .github/scripts/ffmpeg-lgpl-macos.sh makes. On Windows, beside it go
// dxcompiler.dll and dxil.dll of Microsoft's DXC, of the Windows SDK installed, else of --dxc=<dir>
// or CLAVILUX_DXC (--dxc=none for none: the engine then compiles its shaders with FXC). The
// OpenColorIO that the engine is linked with is named by OCIO_DIR, as for its build, or
// --ocio=<dir>: its notices go with it; so does the licence of LibRaw, from the source that
// LIBRAW_DIR names, as for its build, or --libraw=<dir>. The database of Lensfun goes into
// resources/lensfun from the checkout of Lensfun that --lensfun=<dir> or CLAVILUX_LENSFUN_DB
// names, and ONNX Runtime 1.32.0 for the processor into resources/engine/onnxruntime from the
// folder that --ort=<dir> or CLAVILUX_ORT names (--lensfun=none and --ort=none package without
// them), as in `npm run package -- --lensfun=<checkout> --ort=none`; each argument of this program
// is passed on to engine-bundle.mjs as it is. On macOS that ONNX Runtime is the library of the tgz
// of its release for Apple silicon, or of its NuGet package, which runs the graphics card too; the package of macOS brings
// besides the host of the studio's view (build/view-host, which scripts/build-view-host.mjs builds
// here), and the files of code of its engine, of its ONNX Runtime and of that host are signed with
// the application. The licences and notices of all of it are gathered in resources/licenses
// (scripts/package-licences.mjs); on Windows the LICENSE.txt at the top of the package is Clavilux's.
import { packager } from '@electron/packager';
import { spawnSync } from 'node:child_process';
import { cp, mkdir, readdir, readFile, realpath, rm, stat, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { checkPackageAssets } from '../scripts/check-package-assets.mjs';
import { gatherLicences } from '../scripts/package-licences.mjs';
import { bundleEngine, locateEngine } from './engine-bundle.mjs';

const systems = {
  win32: { arch: 'x64', named: 'windows-x64', icon: 'icon.ico', python: ['python.exe'] },
  darwin: { arch: 'arm64', named: 'macos-arm64', icon: 'icon.icns', python: ['bin', 'python3'] },
};
const system = systems[process.platform];
if (!system || process.arch !== system.arch) {
  throw new Error(`Packages are made on Windows x64 and on macOS on Apple silicon, and this is ${process.platform} ${process.arch}.`);
}
// From macOS 15 the system asks the user before the application, or a program that it starts such as its Python, reaches a
// computer on the local network, and shows there why it does. In English this is in Info.plist; in Japanese and in Chinese it is
// in the folders of those languages that Electron brings, ja.lproj and zh_CN.lproj, which macOS takes for them.
const localNetworkUse = {
  en: 'Clavilux uses the local network to reach the services that you set up there, '
    + 'such as a model service or a proxy on another computer.',
  ja: 'ローカルネットワーク上に設定したサービス（別のコンピューターで動くモデルのサービスやプロキシなど）に接続するために使います。',
  zh_CN: '用于连接你在局域网里设置的服务，例如另一台电脑上的模型服务或代理。',
};

const desktop = await realpath(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..'));
const output = path.join(desktop, 'release');
const folder = path.join(output, `Clavilux-${process.platform}-${system.arch}`);
// Packager may replace a previous build. Reject a symlink or junction that would
// redirect that replacement outside the explicitly named release directory.
for (const directory of [output, folder]) {
  try {
    if ((await realpath(directory)).toLowerCase() !== directory.toLowerCase()) throw new Error(`The release path must not be redirected: ${directory}`);
  } catch (error) { if (error.code !== 'ENOENT') throw error; }
}
await stat(path.join(desktop, 'dist', 'index.html'));
await checkPackageAssets(path.join(desktop, 'dist'));
const python = path.join(desktop, 'build', 'python');
try {
  await stat(path.join(python, ...system.python));
} catch {
  throw new Error('There is no Python to bring along in build/python. Run node scripts/prepare-python.mjs first.');
}
// The engine and its FFmpeg are looked for before anything is packaged.
const engine = locateEngine({ desktop });

/** Run a program to its end, and stop here if it does not end well. */
function run(program, args, options = {}) {
  const result = spawnSync(program, args, { stdio: 'inherit', ...options });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${program} ended with ${result.status ?? result.signal}.`);
}

// On macOS the window shows the engine's view through a module of its own: it is built for this package.
if (process.platform === 'darwin') run(process.execPath, [path.join(desktop, 'scripts', 'build-view-host.mjs')]);

// The icon of the system, made from the dove.
if (process.platform === 'win32') {
  run('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(desktop, 'electron', 'create-icon.ps1')]);
} else {
  run('bash', [path.join(desktop, 'electron', 'create-icon.sh')]);
}

const manifest = JSON.parse(await readFile(path.join(desktop, 'package.json'), 'utf8'));
const electron = JSON.parse(await readFile(path.join(desktop, 'node_modules/electron/package.json'), 'utf8'));
const runtimeFiles = new Set([
  '/package.json', '/electron', '/electron/main.cjs', '/electron/preload.cjs', '/electron/key-preload.cjs', '/electron/feishu-preload.cjs',
  '/electron/wecom-preload.cjs', '/electron/qq-preload.cjs', '/electron/pet-preload.cjs', '/electron/scopes-preload.cjs', '/electron/pets.cjs', '/electron/engine.cjs',
  '/electron/themes.cjs', '/electron/models.cjs', '/electron/oldnames.cjs', '/electron/voice.cjs',
  // The terms of the DirectX Shader Compiler, which the application shows before the engine may use it.
  '/THIRD_PARTY_DXC.md',
  '/electron/mock-service.mjs', '/electron/icon.ico', '/src',
  '/src/replay.shared.js', '/src/mock-fixture.js',
  // The host of the view on macOS, and nothing else of build (the Python goes in below).
  ...(process.platform === 'darwin' ? ['/build', '/build/view-host', '/build/view-host/view_host.node'] : []),
]);
console.log(`Packaging the application in ${folder}`);
await packager({
  dir: desktop, out: output, name: 'Clavilux', executableName: 'Clavilux',
  platform: process.platform, arch: system.arch, electronVersion: electron.version,
  appCopyright: 'Copyright (c) 2026 Yueran Ma',
  appVersion: manifest.version, buildVersion: manifest.version,
  icon: path.join(desktop, 'electron', system.icon),
  appBundleId: 'dev.clavilux.desktop', appCategoryType: 'public.app-category.developer-tools',
  // Merged into the Info.plist of the application, and not into those of its helpers.
  ...(process.platform === 'darwin' ? { extendInfo: { NSLocalNetworkUsageDescription: localNetworkUse.en } } : {}),
  win32metadata: { CompanyName: 'Clavilux', FileDescription: 'Clavilux agent workspace', ProductName: 'Clavilux' },
  asar: false, prune: false, overwrite: true,
  ignore: (entry) => entry !== '' && entry !== '/dist' && !entry.startsWith('/dist/') && !runtimeFiles.has(entry),
});

// The Python goes in after the packager, which would make every link in it an absolute one that
// points into this checkout. Here the links stay as they are.
const application = process.platform === 'darwin' ? path.join(folder, 'Clavilux.app') : folder;
const resources = process.platform === 'darwin' ? path.join(application, 'Contents', 'Resources') : path.join(folder, 'resources');
await cp(python, path.join(resources, 'python'), { recursive: true, verbatimSymlinks: true });
// The engine of the studio, its libraries and their notices, in resources/engine.
const bundled = await bundleEngine({ resources, desktop, located: engine });
// The licences and notices, gathered in resources/licenses, which the settings open (scripts/package-licences.mjs).
await gatherLicences({ desktop, folder, resources, bundled, version: manifest.version });
// Why the application reaches the local network, in Japanese and in Chinese, as a strings file of UTF-8 in each folder of the
// language (JSON writes a quote and a backslash in a string as such a file does).
if (process.platform === 'darwin') {
  for (const language of ['ja', 'zh_CN']) {
    const localized = path.join(resources, `${language}.lproj`);
    await mkdir(localized, { recursive: true });
    await writeFile(path.join(localized, 'InfoPlist.strings'), `NSLocalNetworkUsageDescription = ${JSON.stringify(localNetworkUse[language])};\n`, 'utf8');
  }
}

const zipped = path.join(output, `Clavilux-${manifest.version}-${system.named}.zip`);
await rm(zipped, { force: true });
if (process.platform === 'darwin') {
  // The packager changed what Electron had signed. A signature of its own, made without a
  // certificate, lets Apple silicon start it; the seal covers the Python as well. The files of
  // code of the engine are signed first, with the same signature: --deep signs the code of
  // Contents/Frameworks and Contents/MacOS, and not what lies in Contents/Resources; nor is the
  // host of the view, which lies there too.
  for (const file of bundled.code ?? []) run('codesign', ['--force', '--sign', '-', path.join(bundled.folder, file)]);
  run('codesign', ['--force', '--sign', '-', path.join(resources, 'app', 'build', 'view-host', 'view_host.node')]);
  run('codesign', ['--force', '--deep', '--sign', '-', application]);
  run('codesign', ['--verify', '--deep', '--strict', '--verbose=2', application]);
  // ditto keeps the links of the frameworks, and what macOS keeps beside a file.
  run('ditto', ['-c', '-k', '--sequesterRsrc', '--keepParent', application, zipped]);
} else {
  // The tar of Windows writes a zip. What the folder holds lies at the top of it, so that the folder
  // that Windows unpacks it into is named after the zip, as the folder of the application.
  const tar = path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'tar.exe');
  run(tar, ['-a', '-c', '-f', zipped, ...(await readdir(folder)).sort()], { cwd: folder });
}
console.log(`Ready to open: ${process.platform === 'darwin' ? application : path.join(folder, 'Clavilux.exe')}`);
console.log(`Ready to publish: ${zipped}`);
