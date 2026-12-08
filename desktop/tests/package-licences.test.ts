/**
 * The folder of the licences of a package (scripts/package-licences.mjs) and the check of what a
 * package must not bring (scripts/package-hygiene.mjs). The packages are made up in folders of their
 * own, and no ffmpeg is run: what it says of its configuration is made up too.
 */
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { hygieneProblems, isOwnText, needles, SECRET, spellings } from '../scripts/package-hygiene.mjs';
import {
  CREDITS_FILE, FFMPEG_SOURCE, ffmpegLicenceOf, gatherLicences, LICENCES_FOLDER, pythonLicenceIn, readmeText,
} from '../scripts/package-licences.mjs';

const configured = vi.hoisted(() => ({ options: ['--enable-shared'] as string[], asked: [] as string[] }));
vi.mock('../electron/engine-bundle.mjs', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../electron/engine-bundle.mjs')>()),
  lgplConfiguration: vi.fn((ffmpeg: string) => {
    configured.asked.push(ffmpeg);
    return configured.options;
  }),
}));

const folders: string[] = [];
beforeEach(() => {
  vi.spyOn(console, 'log').mockImplementation(() => {});
  configured.options = ['--enable-shared'];
  configured.asked.length = 0;
});
afterEach(() => {
  vi.restoreAllMocks();
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
});

/** A new folder with these files, by their paths with /. */
function tree(files: Record<string, string | Buffer>) {
  const root = mkdtempSync(path.join(tmpdir(), 'clavilux-licences-'));
  folders.push(root);
  for (const [name, content] of Object.entries(files)) {
    const file = path.join(root, ...name.split('/'));
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, content);
  }
  return root;
}

describe('the licence of the FFmpeg of a package', () => {
  it('is of version 3 only where it is configured so', () => {
    expect(ffmpegLicenceOf(['--enable-shared', '--disable-programs'])).toBe('LGPL-2.1-or-later');
    expect(ffmpegLicenceOf(['--enable-version3'])).toBe('LGPL-3.0-or-later');
  });
});

describe('the folder of the licences of a package', () => {
  /** A checkout and what the packager, the Python and the engine put into a package of `platform`. */
  function made(platform: 'win32' | 'darwin') {
    const windows = platform === 'win32';
    const root = tree({
      'checkout/LICENSE': 'MIT License\n\nCopyright (c) Clavilux\n',
      'package/LICENSE': 'Electron licence',
      'package/LICENSES.chromium.html': '<html>Chromium</html>',
      'package/resources/app/dist/THIRD-PARTY-NOTICES.txt': 'npm notices',
      'package/resources/app/dist/ASSET-NOTICES.txt': 'asset notices',
      [windows ? 'package/resources/python/LICENSE.txt' : 'package/resources/python/lib/python3.12/LICENSE.txt']: 'PSF licence',
      'package/resources/python/THIRD-PARTY-NOTICES.txt': 'python notices',
      [`package/resources/engine/${windows ? 'ffmpeg.exe' : 'ffmpeg'}`]: '',
    });
    return {
      desktop: path.join(root, 'checkout', 'desktop'), folder: path.join(root, 'package'), resources: path.join(root, 'package', 'resources'),
    };
  }

  it('on Windows holds every licence and notice, with Electron\'s moved from the top and Clavilux\'s put there', async () => {
    const { desktop, folder, resources } = made('win32');
    const credits = await gatherLicences({
      desktop, folder, resources, platform: 'win32', version: '1.2.3',
      bundled: { folder: path.join(resources, 'engine'), dxc: true, lensfun: 1200, ort: true },
    });
    expect(credits).toEqual({ ffmpeg: 'LGPL-2.1-or-later', dxc: true, lensfun: true, onnxruntime: true });
    expect(configured.asked).toEqual([path.join(resources, 'engine', 'ffmpeg.exe')]);
    const out = path.join(resources, LICENCES_FOLDER);
    const read = (name: string) => readFileSync(path.join(out, name), 'utf8');
    expect(read('Clavilux-LICENSE.txt')).toContain('Copyright (c) Clavilux');
    expect(read('Electron-LICENSE.txt')).toBe('Electron licence');
    expect(read('Chromium-LICENSES.html')).toBe('<html>Chromium</html>');
    expect(read('npm-THIRD-PARTY-NOTICES.txt')).toBe('npm notices');
    expect(read('ASSET-NOTICES.txt')).toBe('asset notices');
    expect(read('Python-LICENSE.txt')).toBe('PSF licence');
    expect(read('Python-THIRD-PARTY-NOTICES.txt')).toBe('python notices');
    expect(JSON.parse(read(CREDITS_FILE))).toEqual(credits);
    expect(read('README.txt')).toContain(FFMPEG_SOURCE);
    // The top of the package names Clavilux's licence, and no other.
    expect(existsSync(path.join(folder, 'LICENSE'))).toBe(false);
    expect(existsSync(path.join(folder, 'LICENSES.chromium.html'))).toBe(false);
    expect(readFileSync(path.join(folder, 'LICENSE.txt'), 'utf8')).toContain('Copyright (c) Clavilux');
  });

  it('on macOS holds a copy of what Electron puts beside the application, and says what the package does not bring', async () => {
    const { desktop, folder, resources } = made('darwin');
    configured.options = ['--enable-version3'];
    const credits = await gatherLicences({
      desktop, folder, resources, platform: 'darwin', version: '1.2.3', bundled: { folder: path.join(resources, 'engine'), lensfun: 0 },
    });
    expect(credits).toEqual({ ffmpeg: 'LGPL-3.0-or-later', dxc: false, lensfun: false, onnxruntime: false });
    expect(existsSync(path.join(folder, 'LICENSE'))).toBe(true);
    expect(existsSync(path.join(folder, 'LICENSE.txt'))).toBe(false);
    expect(readFileSync(path.join(resources, LICENCES_FOLDER, 'Electron-LICENSE.txt'), 'utf8')).toBe('Electron licence');
    const readme = readFileSync(path.join(resources, LICENCES_FOLDER, 'README.txt'), 'utf8');
    expect(readme).toContain('FFmpeg (LGPL-3.0-or-later)');
    expect(readme).not.toContain('DirectX');
    expect(readme).not.toContain('ffmpeg.dll');
  });

  it('is not made without the notices of the page or of the Python', async () => {
    const { desktop, folder, resources } = made('win32');
    rmSync(path.join(resources, 'app', 'dist', 'THIRD-PARTY-NOTICES.txt'));
    await expect(gatherLicences({
      desktop, folder, resources, platform: 'win32', version: '1.2.3', bundled: { folder: path.join(resources, 'engine') },
    })).rejects.toThrow('npm run build');
    const other = made('win32');
    rmSync(path.join(other.resources, 'python', 'THIRD-PARTY-NOTICES.txt'));
    await expect(gatherLicences({
      ...other, platform: 'win32', version: '1.2.3', bundled: { folder: path.join(other.resources, 'engine') },
    })).rejects.toThrow('prepare-python.mjs');
  });

  it('finds the licence of the Python at its top, or beside its standard library', async () => {
    const windows = tree({ 'python/LICENSE.txt': '' });
    expect(await pythonLicenceIn(path.join(windows, 'python'))).toBe(path.join(windows, 'python', 'LICENSE.txt'));
    const mac = tree({ 'python/lib/python3.12/LICENSE.txt': '' });
    expect(await pythonLicenceIn(path.join(mac, 'python'))).toBe(path.join(mac, 'python', 'lib', 'python3.12', 'LICENSE.txt'));
    await expect(pythonLicenceIn(path.join(tree({}), 'python'))).rejects.toThrow('no LICENSE.txt');
  });

  it('says in its README where each notice is, and where the source of FFmpeg is published', () => {
    const text = readmeText({ version: '1.2.3', platform: 'win32', credits: { ffmpeg: 'LGPL-2.1-or-later', dxc: true, lensfun: true, onnxruntime: true } });
    expect(text).toContain('Clavilux 1.2.3');
    expect(text).toContain('FFmpeg (LGPL-2.1-or-later)');
    for (const name of ['Clavilux-LICENSE.txt', 'Electron-LICENSE.txt', 'Chromium-LICENSES.html', 'npm-THIRD-PARTY-NOTICES.txt', 'ASSET-NOTICES.txt',
      'Python-LICENSE.txt', 'Python-THIRD-PARTY-NOTICES.txt', 'THIRD_PARTY_ENGINE.md', FFMPEG_SOURCE, 'ONNX Runtime', 'Lensfun', 'DirectX Shader Compiler']) {
      expect(text).toContain(name);
    }
    expect(text).not.toMatch(/\b(licensed|authori[sz]ed|patent-free)\b/i);
    // The icon and the opening are drawn by Clavilux's own code, under its licence; there is no film.
    expect(text).toContain('MIT licence, its icon and its opening included');
    expect(text).not.toMatch(/\b(film|pictures)\b/);
  });
});

describe('what a package must not bring', () => {
  it('is looked for by every spelling of a folder', () => {
    expect(spellings('F:\\agent harness\\repo\\')).toEqual(expect.arrayContaining([
      'F:/agent harness/repo', 'F:\\agent harness\\repo', 'f:/agent harness/repo', 'f:\\agent harness\\repo',
    ]));
    expect(spellings('F:\\agent harness\\repo').some(one => one.startsWith('file:///'))).toBe(true);
    // A path of a few letters only would be found by chance, and is looked for only as a file: address.
    expect(spellings('/a').filter(one => !one.startsWith('file:'))).toEqual([]);
    expect(needles(['abc']).map(one => one.toString('hex'))).toEqual(['616263', '610062006300']);
  });

  it('is a key only in Clavilux\'s own files', () => {
    expect(SECRET.test(`key = "sk-${'a'.repeat(32)}"`)).toBe(true);
    expect(SECRET.test('-----BEGIN RSA PRIVATE KEY-----')).toBe(true);
    expect(SECRET.test('task-scheduler')).toBe(false);
    expect(isOwnText('resources/app/dist/assets/index-abc.js')).toBe(true);
    expect(isOwnText('resources/app/dist/assets/font.woff2')).toBe(false);
    expect(isOwnText('resources/python/Lib/site-packages/clavilux/agent.py')).toBe(true);
    expect(isOwnText('resources/python/Lib/site-packages/openai/x.py')).toBe(false);
  });

  it('is a path of the checkout anywhere, a path of Cargo in the engine, symbols, a direct_url.json, a test of CPython or a key', async () => {
    const checkout = 'F:\\builds\\clavilux';
    const cargo = 'C:\\Users\\builder\\.cargo\\registry';
    const root = tree({
      'Clavilux.exe': 'clean',
      'resources/app/dist/index.js': 'clean',
      'resources/app/dist/leak.js': `const key = "sk-${'b'.repeat(40)}";`,
      'resources/python/Lib/x.pyc': Buffer.concat([Buffer.from('\0\0'), Buffer.from('F:\\builds\\clavilux\\x.py', 'utf16le')]),
      'resources/python/Lib/site-packages/thing.dist-info/direct_url.json': '{}',
      'resources/python/DLLs/_testcapi.pyd': '',
      'resources/python/Lib/site-packages/wheel.pyd': 'C:\\Users\\builder\\.cargo\\registry\\src\\x.rs',
      'resources/engine/clavilux-engine.exe': 'panicked at C:/Users/builder/.cargo/registry/src/y.rs',
      'resources/engine/clavilux-engine.pdb': '',
    });
    const problems = await hygieneProblems({ root, checkout, cargo: [cargo], engine: 'resources/engine' });
    expect(problems.sort()).toEqual([
      'resources/app/dist/leak.js holds what looks like a key',
      'resources/engine/clavilux-engine.exe names the folder that it was built in (the checkout or the crates of Cargo)',
      'resources/engine/clavilux-engine.pdb is a file of symbols',
      'resources/python/DLLs/_testcapi.pyd is a module of the tests of CPython',
      'resources/python/Lib/site-packages/thing.dist-info/direct_url.json says where a package of the Python was installed from',
      'resources/python/Lib/x.pyc names the folder that it was built in (the checkout)',
    ]);
  });
});
