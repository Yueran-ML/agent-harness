import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, expect, it } from 'vitest';
import { checkWindowsBuild, ffmpegLicenseFiles, LAYOUT } from '../electron/engine-bundle.mjs';
import {
  FFMPEG_FORBIDDEN, FFMPEG_LIBRARIES, FFMPEG_OWN_LICENSES, FFMPEG_PINS, FFMPEG_SHA256, FFMPEG_SOURCE, FFMPEG_VERSION, FFMPEG_WINDOWS_BUILD,
  FFMPEG_WINDOWS_NAME, FFMPEG_WINDOWS_RECORDS, FFMPEG_WINDOWS_RELEASE, FFMPEG_WINDOWS_RUNTIME, FFMPEG_WINDOWS_SCRIPT, FFMPEG_WINDOWS_SOURCE, ffmpegBuildNotice,
  ffmpegLibOptions, ffmpegLibraries,
} from '../scripts/engine-notices.mjs';

const desktop = fileURLToPath(new URL('..', import.meta.url));
const repository = path.resolve(desktop, '..');

const directories: string[] = [];
async function folder() {
  const directory = await mkdtemp(path.join(tmpdir(), 'clavilux-windows-'));
  directories.push(directory);
  return directory;
}
afterEach(async () => {
  await Promise.all(directories.splice(0).map(directory => rm(directory, { recursive: true, force: true })));
});

/** The lines `<name>=<value>` of ffmpeg-pins.sh, each $<name> in a value replaced by what was said of it before. */
async function pins() {
  const said = new Map<string, string>();
  for (const line of (await readFile(path.join(repository, FFMPEG_PINS), 'utf8')).split(/\r?\n/)) {
    const pin = /^([a-z0-9_]+)="?([^"]*)"?$/.exec(line);
    if (pin) said.set(pin[1], pin[2].replace(/\$([a-z0-9_]+)/g, (_, name: string) => said.get(name) ?? ''));
  }
  return said;
}

it('holds the FFmpeg and the libraries of the notices to the pins that both builds take', async () => {
  const pinned = await pins();
  expect(pinned.get('ffmpeg_version')).toBe(FFMPEG_VERSION);
  expect(pinned.get('ffmpeg_sha256')).toBe(FFMPEG_SHA256);
  expect(pinned.get('ffmpeg_url')).toBe(FFMPEG_SOURCE);
  expect(pinned.get('ffmpeg_licenses')?.split(' ')).toEqual(FFMPEG_OWN_LICENSES);
  expect(Number(pinned.get('ffmpeg_build'))).toBe(FFMPEG_WINDOWS_BUILD);
  expect(FFMPEG_WINDOWS_NAME).toBe(`columbina-ffmpeg-${FFMPEG_VERSION}-${FFMPEG_WINDOWS_BUILD}`);
  expect(FFMPEG_WINDOWS_RELEASE).toBe(`ffmpeg-build-${FFMPEG_WINDOWS_BUILD}`);
  expect(FFMPEG_WINDOWS_SOURCE).toBe(`${FFMPEG_WINDOWS_NAME}-source.tar.xz`);
  for (const one of FFMPEG_LIBRARIES) {
    expect(pinned.get(`${one.key}_name`)).toBe(one.name);
    expect(pinned.get(`${one.key}_version`)).toBe(one.version);
    expect(pinned.get(`${one.key}_sha256`)).toMatch(/^[0-9a-f]{64}$/);
    expect(pinned.get(`${one.key}_sha256`)).toBe(one.sha256);
    expect(pinned.get(`${one.key}_url`)).toBe(one.source);
    expect(pinned.get(`${one.key}_licenses`)?.split(' ')).toEqual(one.files);
  }
  expect(pinned.get('ffmpeg_libraries_windows')?.split(' ')).toEqual(ffmpegLibraries('win32').map(one => one.key));
  expect(pinned.get('ffmpeg_libraries_macos')?.split(' ')).toEqual(ffmpegLibraries('darwin').map(one => one.key));
  expect(pinned.get('ffmpeg_lib_options_windows')?.split(' ').sort()).toEqual(ffmpegLibOptions('win32'));
  expect(pinned.get('ffmpeg_lib_options_macos')?.split(' ').sort()).toEqual(ffmpegLibOptions('darwin'));
});

it('builds the FFmpeg of Windows from the pins, from nothing up, as an LGPL build of version 2.1 or later with ffmpeg and ffprobe', async () => {
  const script = await readFile(path.join(repository, FFMPEG_WINDOWS_SCRIPT), 'utf8');
  expect(script).toContain('. "$here/ffmpeg-pins.sh"');
  const configure = script.slice(script.indexOf('configure_ffmpeg() {'), script.indexOf('\n  )\n', script.indexOf('configure_ffmpeg() {')));
  for (const option of [
    '--disable-everything', '--disable-autodetect', '--disable-programs', '--enable-ffmpeg', '--enable-ffprobe', '--disable-avdevice',
    '--disable-network', '--enable-shared', '--disable-static', '--enable-w32threads', '$ffmpeg_lib_options_windows', '--pkg-config-flags=--static',
    '-static-libgcc',
  ]) {
    expect(configure).toContain(option);
  }
  expect(configure).not.toMatch(/--enable-(gpl|nonfree|version3|cuda-nvcc|libnpp)\b/);
  // Each that the packaging refuses is refused by the build too, after it is configured.
  for (const option of ['--enable-gpl', '--enable-nonfree', ...FFMPEG_FORBIDDEN]) expect(script).toMatch(new RegExp(`for forbidden in [^\\n]*${option}\\b`));
  // The first line of its BUILD.txt is what the packaging recognises it by.
  expect(script).toContain('echo "Columbina\'s build of FFmpeg $ffmpeg_version for Windows on x64: $name (win64, LGPL, shared)"');
  expect(script).toContain('name="columbina-ffmpeg-$ffmpeg_version-$ffmpeg_build"');
  // The license files of what the toolchain links in come from the packages of MSYS2 that the notices name.
  for (const one of FFMPEG_WINDOWS_RUNTIME) {
    for (const file of one.files) expect(script).toMatch(new RegExp(`cp "\\$MINGW_PREFIX/share/licenses/[a-z]+/${file.replaceAll('.', '\\.')}" "\\$folder/share/licenses/${one.name}/"`));
    expect(script).toContain(`pacman -Q "\${MINGW_PACKAGE_PREFIX}-${one.package.replace('mingw-w64-ucrt-x86_64-', '')}"`);
  }
  // CI fetches that build from the release of the repository, by the SHA-256 of its zip.
  const fetch = await readFile(path.join(repository, '.github', 'scripts', 'ffmpeg.sh'), 'utf8');
  expect(fetch).toContain('own="columbina-ffmpeg-$ffmpeg_version-$ffmpeg_build"');
  expect(fetch).toContain('/releases/download/ffmpeg-build-$ffmpeg_build}');
  expect(fetch).toContain('"$own-win64-lgpl-shared.zip"');
  expect(fetch).toContain('sha256sum --quiet -c MANIFEST.sha256');
});

it('brings ffmpeg and ffprobe beside the engine on each system', () => {
  expect(LAYOUT.win32).toMatchObject({ engine: 'clavilux-engine.exe', ffmpeg: 'ffmpeg.exe', ffprobe: 'ffprobe.exe' });
  expect(LAYOUT.darwin).toMatchObject({ ffprobe: 'ffprobe' });
});

/** A folder as ffmpeg-lgpl-windows.sh writes it: its files, its records, and the MANIFEST.sha256 of all of them. */
async function windowsBuild(first = `Columbina's build of FFmpeg ${FFMPEG_VERSION} for Windows on x64: ${FFMPEG_WINDOWS_NAME} (win64, LGPL, shared)`) {
  const root = await folder();
  const files: Record<string, string> = {
    'bin/ffmpeg.exe': 'MZ ffmpeg',
    'bin/ffprobe.exe': 'MZ ffprobe',
    'bin/avcodec-63.dll': 'MZ avcodec',
    'lib/avcodec.lib': 'import library',
    'include/libavcodec/avcodec.h': '/* header */',
    'LICENSE.txt': 'GNU LESSER GENERAL PUBLIC LICENSE Version 2.1',
    'BUILD.txt': `${first}\nPins:     ${FFMPEG_PINS} (SHA-256 ${createHash('sha256').update(await readFile(path.join(repository, FFMPEG_PINS))).digest('hex')})\n--disable-everything\n`,
    'NOTICES.txt': 'notices',
    'changes.diff': '',
    ...Object.fromEntries(FFMPEG_OWN_LICENSES.map(file => [`share/licenses/FFmpeg/${file}`, `FFmpeg ${file}`])),
    ...Object.fromEntries([...ffmpegLibraries('win32'), ...FFMPEG_WINDOWS_RUNTIME]
      .flatMap(one => one.files.map(file => [`share/licenses/${one.name}/${file}`, `${one.name} ${file}`]))),
  };
  const lines: string[] = [];
  for (const [name, text] of Object.entries(files)) {
    await mkdir(path.dirname(path.join(root, name)), { recursive: true });
    await writeFile(path.join(root, name), text);
    lines.push(`${createHash('sha256').update(text).digest('hex')}  ${name}`);
  }
  await writeFile(path.join(root, 'MANIFEST.sha256'), `${lines.sort().join('\n')}\n`);
  return root;
}

it('recognises Clavilux\'s build of Windows by its BUILD.txt and holds every file of it to its MANIFEST.sha256', async () => {
  const root = await windowsBuild();
  expect(checkWindowsBuild(root)).toMatch(new RegExp(`: ${FFMPEG_WINDOWS_NAME} \\(win64, LGPL, shared\\)$`));

  // A file changed, added or taken away since it was built.
  await writeFile(path.join(root, 'bin', 'avcodec-63.dll'), 'MZ another avcodec');
  await writeFile(path.join(root, 'bin', 'avdevice-63.dll'), 'MZ avdevice');
  await rm(path.join(root, 'lib', 'avcodec.lib'));
  expect(() => checkWindowsBuild(root)).toThrow(/is not as its MANIFEST\.sha256 says.*bin\/avcodec-63\.dll is not as it was built.*lib\/avcodec\.lib is missing.*bin\/avdevice-63\.dll is not of the build/s);

  // Another build, or one without its records.
  const other = await windowsBuild(`Columbina's build of FFmpeg ${FFMPEG_VERSION} for Windows on x64: columbina-ffmpeg-${FFMPEG_VERSION}-0 (win64, LGPL, shared)`);
  expect(() => checkWindowsBuild(other)).toThrow(new RegExp(`BUILD\\.txt .* says .*-0 .*the package brings ${FFMPEG_WINDOWS_NAME}`, 's'));
  for (const record of FFMPEG_WINDOWS_RECORDS) {
    const without = await windowsBuild();
    await rm(path.join(without, record));
    expect(() => checkWindowsBuild(without)).toThrow(new RegExp(`has no ${record.replace('.', '\\.')}`));
  }
  // One of BtbN, or any other folder of FFmpeg, has none of them.
  const elsewhere = await folder();
  expect(() => checkWindowsBuild(elsewhere)).toThrow(/has no MANIFEST\.sha256, BUILD\.txt, NOTICES\.txt, changes\.diff: it is to be Columbina's build/);
});

it('takes the license files of the FFmpeg of Windows and of every library linked into it, and refuses one configured otherwise', async () => {
  const root = await windowsBuild();
  const options = ['--disable-everything', '--enable-shared', ...ffmpegLibOptions('win32')];
  expect(ffmpegLicenseFiles(root, options, 'win32')).toEqual([
    ...FFMPEG_OWN_LICENSES.map(file => ['FFmpeg', path.join(root, 'share', 'licenses', 'FFmpeg', file)]),
    ...ffmpegLibraries('win32').flatMap(one => one.files.map(file => [one.name, path.join(root, 'share', 'licenses', one.name, file)])),
    ...FFMPEG_WINDOWS_RUNTIME.flatMap(one => one.files.map(file => [one.name, path.join(root, 'share', 'licenses', one.name, file)])),
  ]);
  // The headers of NVIDIA and AMD and zlib are named too, though not by an --enable-lib… option.
  expect(ffmpegLibraries('win32').map(one => one.name)).toEqual(expect.arrayContaining(['zlib', 'nv-codec-headers', 'AMF', 'libvpl']));
  expect(() => ffmpegLicenseFiles(root, [...options, '--enable-libx264'], 'win32')).toThrow(/--enable-libx264.*ffmpeg-lgpl-windows\.sh/s);
  expect(() => ffmpegLicenseFiles(root, options.filter(option => option !== '--enable-libvpl'), 'win32')).toThrow(/--enable-libvpl/);
  // The macOS list is not that of Windows.
  expect(() => ffmpegLicenseFiles(root, options, 'darwin')).toThrow(/ffmpeg-lgpl-macos\.sh/);
  // So is what the toolchain links in: the start-up code of MinGW-w64, and winpthreads for the C++ of libvpl.
  await rm(path.join(root, 'share', 'licenses', 'MinGW-w64', 'COPYING.MinGW-w64-runtime.txt'));
  expect(() => ffmpegLicenseFiles(root, options, 'win32')).toThrow(/has no share[\\/]licenses[\\/]MinGW-w64[\\/]COPYING\.MinGW-w64-runtime\.txt/);
  await rm(path.join(root, 'share', 'licenses', 'libvpl', 'third-party-programs.txt'));
  expect(() => ffmpegLicenseFiles(root, options, 'win32')).toThrow(/has no share[\\/]licenses[\\/]libvpl[\\/]third-party-programs\.txt/);
});

it('refuses besides --enable-gpl and --enable-nonfree the options that would make the build other than LGPL 2.1 or later', () => {
  expect(FFMPEG_FORBIDDEN).toEqual(['--enable-version3', '--enable-cuda-nvcc', '--enable-libnpp']);
});

it('tells in the notices of Windows which build it is, where its zip and its source are, and every library linked into it', () => {
  const notice = ffmpegBuildNotice('ffmpeg version 9.0.3 Copyright (c) 2000-2026 the FFmpeg developers\n', ['--disable-everything', '--enable-shared'], 'win32');
  expect(notice).toMatch(/^## This build of FFmpeg$/m);
  for (const said of [FFMPEG_SOURCE, FFMPEG_SHA256, FFMPEG_WINDOWS_SCRIPT, FFMPEG_WINDOWS_NAME, FFMPEG_WINDOWS_RELEASE, FFMPEG_WINDOWS_SOURCE, FFMPEG_PINS,
    'licenses/FFmpeg/BUILD.txt', 'licenses/FFmpeg/NOTICES.txt', '```\n--disable-everything\n--enable-shared\n```']) {
    expect(notice).toContain(said);
  }
  expect(notice).not.toContain('@loader_path');
  for (const one of FFMPEG_WINDOWS_RUNTIME) {
    for (const said of [one.name, one.package, one.license, ...one.files.map(file => `licenses/FFmpeg/${one.name}/${file}`)]) expect(notice).toContain(said);
  }
  expect(notice).toContain('GCC Runtime Library Exception');
  for (const one of ffmpegLibraries('win32')) {
    for (const said of [one.name, one.version, one.source, one.sha256, one.license, one.option, ...one.files.map(file => `licenses/FFmpeg/${one.name}/${file}`)]) {
      expect(notice).toContain(said);
    }
  }
});
