// The folder of the licences of a package (resources/licenses, Clavilux.app/Contents/Resources/licenses
// on macOS), which the About of the settings opens. electron/package.mjs fills it once the packager,
// the Python and the engine are in place, and before the application is signed on macOS:
//
// - README.txt, which says what is where, the notices of the engine included (../engine);
// - Clavilux-LICENSE.txt, the MIT licence of Clavilux (the LICENSE of the repository);
// - Electron-LICENSE.txt and Chromium-LICENSES.html, which Electron brings at the top of its folder:
//   on Windows they are moved here from the top of the package, where a LICENSE would be taken for
//   Clavilux's, and Clavilux's goes there as LICENSE.txt; on macOS they lie beside Clavilux.app and
//   would not be in its zip;
// - npm-THIRD-PARTY-NOTICES.txt, the packages of npm bundled into the page (scripts/npm-notices.mjs);
// - Python-LICENSE.txt and Python-THIRD-PARTY-NOTICES.txt (scripts/python-notices.mjs);
// - ASSET-NOTICES.txt, what is said of the icon, the opening and the fonts of the page;
// - credits.json, what the package brings, which the Credits of the settings list
//   (`{ ffmpeg, dxc, lensfun, onnxruntime }`: the licence of its FFmpeg, as its configuration says,
//   and whether DXC, the database of Lensfun and ONNX Runtime are in it).
import { copyFile, mkdir, readdir, rename, rm, stat, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { FFMPEG_WINDOWS_SOURCE as FFMPEG_SOURCE } from './engine-notices.mjs';
import { LAYOUT, lgplConfiguration } from '../electron/engine-bundle.mjs';

/** The folder of the licences, in the resources of the application. */
export const LICENCES_FOLDER = 'licenses';
/** What the package brings, for the Credits of the settings. */
export const CREDITS_FILE = 'credits.json';
/** The archive of the complete source of the FFmpeg of the package, on the page of each release (.github/workflows/desktop.yml). */
export { FFMPEG_SOURCE };
/** Where the releases of Clavilux are. */
export const RELEASES_PAGE = 'https://github.com/Yueran-ML/agent-harness/releases';

/** The licence of an FFmpeg of the LGPL by the options of its configuration: of version 3 with --enable-version3. */
export function ffmpegLicenceOf(options) {
  return options.includes('--enable-version3') ? 'LGPL-3.0-or-later' : 'LGPL-2.1-or-later';
}

/** The file of the licence of the Python of a package: at its top on Windows, beside its standard library elsewhere. */
export async function pythonLicenceIn(python) {
  const found = [path.join(python, 'LICENSE.txt')];
  const lib = path.join(python, 'lib');
  for (const name of await readdir(lib).catch(() => [])) {
    if (/^python3\.\d+$/.test(name)) found.push(path.join(lib, name, 'LICENSE.txt'));
  }
  for (const file of found) {
    if (await stat(file).then((one) => one.isFile(), () => false)) return file;
  }
  throw new Error(`The Python of the package has no LICENSE.txt (looked for ${found.join(', ')}).`);
}

/** The text of README.txt of the folder of the licences. */
export function readmeText({ version, platform, credits }) {
  const windows = platform === 'win32';
  const lines = [
    `The licences and notices of Clavilux ${version}`,
    'DaVinci Resolve, Fusion and Fairlight are trademarks of their respective owners.',
    'Clavilux is independent and has no affiliation with or endorsement from those owners.',
    '',
    'Clavilux is under the MIT licence, its icon and its opening included: Clavilux-LICENSE.txt. Both are',
    'drawn by its own code. ASSET-NOTICES.txt says so, and what the fonts of the page are under.',
    '',
    'Clavilux brings the software of others, each under its own licence:',
    '',
    '- Electron-LICENSE.txt: Electron, which runs the application.',
    `- Chromium-LICENSES.html: Chromium, which Electron is built on, and what it brings${windows ? ' (ffmpeg.dll beside Clavilux.exe among them)' : ''}.`,
    '- npm-THIRD-PARTY-NOTICES.txt: the packages of npm that the page is built with.',
    '- Python-LICENSE.txt and Python-THIRD-PARTY-NOTICES.txt: the Python that runs the agent, the',
    '  libraries that it is built with, and the packages installed in it.',
    '- ../engine/THIRD_PARTY_ENGINE.md and ../engine/licenses/: the engine of the studio and what it brings:',
    `  FFmpeg (${credits.ffmpeg}), OpenColorIO, LibRaw, Signalsmith Stretch and Linear${credits.dxc ? ', the DirectX Shader Compiler' : ''}${credits.onnxruntime ? ', ONNX Runtime' : ''}${credits.lensfun ? ', the database of Lensfun (../lensfun)' : ''}, and the crates of Rust.`,
    '',
    `The complete source of the FFmpeg of the engine, and of the libraries that it is built with, is ${FFMPEG_SOURCE},`,
    `published with each release of Clavilux: ${RELEASES_PAGE}`,
    '',
  ];
  return lines.join('\n');
}

/** Whether a file is there. */
const isFile = (file) => stat(file).then((one) => one.isFile(), () => false);

/**
 * Fill the folder of the licences of a package. `folder` is what the packager made (the top of the
 * zip on Windows; the folder of Clavilux.app on macOS), `resources` the resources of the application,
 * `bundled` what bundleEngine answered. Answers what credits.json says.
 */
export async function gatherLicences({ desktop, folder, resources, platform = process.platform, bundled, version }) {
  const out = path.join(resources, LICENCES_FOLDER);
  await rm(out, { recursive: true, force: true });
  await mkdir(out, { recursive: true });
  const checkout = path.resolve(desktop, '..');
  const windows = platform === 'win32';

  await copyFile(path.join(checkout, 'LICENSE'), path.join(out, 'Clavilux-LICENSE.txt'));
  // What Electron brings at the top of its folder: moved here on Windows, copied on macOS.
  for (const [given, named] of [['LICENSE', 'Electron-LICENSE.txt'], ['LICENSES.chromium.html', 'Chromium-LICENSES.html']]) {
    const file = path.join(folder, given);
    if (!(await isFile(file))) throw new Error(`The package has no ${given} of Electron in ${folder}.`);
    if (windows) await rename(file, path.join(out, named));
    else await copyFile(file, path.join(out, named));
  }
  if (windows) await copyFile(path.join(checkout, 'LICENSE'), path.join(folder, 'LICENSE.txt'));

  const page = path.join(resources, 'app', 'dist');
  for (const [given, named] of [['THIRD-PARTY-NOTICES.txt', 'npm-THIRD-PARTY-NOTICES.txt'], ['ASSET-NOTICES.txt', 'ASSET-NOTICES.txt']]) {
    if (!(await isFile(path.join(page, given)))) throw new Error(`The page of the package has no ${given}: build it with npm run build.`);
    await copyFile(path.join(page, given), path.join(out, named));
  }
  const python = path.join(resources, 'python');
  await copyFile(await pythonLicenceIn(python), path.join(out, 'Python-LICENSE.txt'));
  if (!(await isFile(path.join(python, 'THIRD-PARTY-NOTICES.txt')))) {
    throw new Error('The Python of the package has no THIRD-PARTY-NOTICES.txt: put it together with node scripts/prepare-python.mjs.');
  }
  await copyFile(path.join(python, 'THIRD-PARTY-NOTICES.txt'), path.join(out, 'Python-THIRD-PARTY-NOTICES.txt'));

  // The licence of the FFmpeg of the engine, as its configuration says; the engine was checked to be of the LGPL already.
  const ffmpeg = path.join(bundled.folder, LAYOUT[platform].ffmpeg);
  const credits = {
    ffmpeg: ffmpegLicenceOf(lgplConfiguration(ffmpeg)),
    dxc: Boolean(bundled.dxc), lensfun: (bundled.lensfun ?? 0) > 0, onnxruntime: Boolean(bundled.ort),
  };
  await writeFile(path.join(out, CREDITS_FILE), `${JSON.stringify(credits, null, 2)}\n`);
  await writeFile(path.join(out, 'README.txt'), readmeText({ version, platform, credits }));
  console.log(`The licences and notices are in ${out}: FFmpeg ${credits.ffmpeg}${credits.dxc ? ', DXC' : ''}${credits.lensfun ? ', Lensfun' : ''}${credits.onnxruntime ? ', ONNX Runtime' : ''}.`);
  return credits;
}
