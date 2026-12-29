import { spawnSync } from 'node:child_process';
import { copyFile, mkdir, mkdtemp, readFile, realpath, rename, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, expect, it } from 'vitest';
import {
  checkMacFolder, cleanEnvironment, LAYOUT, LOADER_PATH, locateEngine, locateMacOrt, MACOS_LEAST, machO, macCodecLicenses, macLibraries, macUnfit,
  ORT_LICENCES, ORT_MAC_LIBRARY, ORT_VERSION, ortMacIn, placeMacOrt, relink, relinking, strangers,
} from '../electron/engine-bundle.mjs';
import {
  FFMPEG_MACOS_LIBRARIES, FFMPEG_MACOS_SCRIPT, FFMPEG_MACOS_SHA256, FFMPEG_MACOS_SOURCE, FFMPEG_MACOS_VERSION, FFMPEG_OWN_LICENSES, FFMPEG_PINS,
  FFMPEG_WINDOWS_SCRIPT, ffmpegMacNotice, forSystem, shippedText, writeOrtNotices,
} from '../scripts/engine-notices.mjs';

const desktop = fileURLToPath(new URL('..', import.meta.url));
const repository = path.resolve(desktop, '..');

const directories: string[] = [];
async function folder() {
  const directory = await mkdtemp(path.join(tmpdir(), 'clavilux-macos-'));
  directories.push(directory);
  return directory;
}
afterEach(async () => {
  await Promise.all(directories.splice(0).map(directory => rm(directory, { recursive: true, force: true })));
});

const ARM64 = 0x0100000c;
const X86_64 = 0x01000007;

/** A load command that names something: its fields after cmd, cmdsize and the offset of the name, then the name, padded to 8 bytes. */
function named(command: number, offset: number, fields: number[], name: string) {
  const size = Math.ceil((offset + Buffer.byteLength(name) + 1) / 8) * 8;
  const buffer = Buffer.alloc(size);
  buffer.writeUInt32LE(command, 0);
  buffer.writeUInt32LE(size, 4);
  buffer.writeUInt32LE(offset, 8);
  fields.forEach((value, index) => buffer.writeUInt32LE(value, 12 + index * 4));
  buffer.write(name, offset, 'utf8');
  return buffer;
}

interface Made {
  cpu?: number;
  id?: string;
  loads?: string[];
  weak?: string[];
  rpaths?: string[];
  minos?: [number, number] | null;
  versionMin?: [number, number];
  // What follows the load commands, as the string of its license in a library of FFmpeg.
  tail?: string;
}

/** A 64-bit Mach-O file with these load commands, as the linker of Apple writes them. */
function machOFile({ cpu = ARM64, id, loads = [], weak = [], rpaths = [], minos = [12, 0], versionMin, tail = '' }: Made) {
  const commands: Buffer[] = [];
  if (id) commands.push(named(0xd, 24, [2, 0x10000, 0x10000], id));
  for (const load of loads) commands.push(named(0xc, 24, [2, 0x10000, 0x10000], load));
  for (const load of weak) commands.push(named(0x80000018, 24, [2, 0x10000, 0x10000], load));
  for (const rpath of rpaths) commands.push(named(0x8000001c, 12, [], rpath));
  if (minos) {
    const build = Buffer.alloc(24);
    build.writeUInt32LE(0x32, 0);
    build.writeUInt32LE(24, 4);
    build.writeUInt32LE(1, 8);
    build.writeUInt32LE(((minos[0] << 16) | (minos[1] << 8)) >>> 0, 12);
    build.writeUInt32LE(0x1a0000, 16);
    commands.push(build);
  }
  if (versionMin) {
    const old = Buffer.alloc(16);
    old.writeUInt32LE(0x24, 0);
    old.writeUInt32LE(16, 4);
    old.writeUInt32LE(((versionMin[0] << 16) | (versionMin[1] << 8)) >>> 0, 8);
    commands.push(old);
  }
  const header = Buffer.alloc(32);
  header.writeUInt32LE(0xfeedfacf, 0);
  header.writeUInt32LE(cpu, 4);
  header.writeUInt32LE(id ? 6 : 2, 12);
  header.writeUInt32LE(commands.length, 16);
  header.writeUInt32LE(commands.reduce((sum, one) => sum + one.length, 0), 20);
  return Buffer.concat([header, ...commands, Buffer.from(tail, 'latin1')]);
}

/** A universal file of these parts, each for its processor. */
function universal(parts: { cpu: number; body: Buffer }[]) {
  const offsets: number[] = [];
  let at = 4096;
  for (const part of parts) {
    offsets.push(at);
    at += Math.ceil(part.body.length / 4096) * 4096;
  }
  const buffer = Buffer.alloc(at);
  buffer.writeUInt32BE(0xcafebabe, 0);
  buffer.writeUInt32BE(parts.length, 4);
  parts.forEach((part, index) => {
    const entry = 8 + index * 20;
    buffer.writeUInt32BE(part.cpu, entry);
    buffer.writeUInt32BE(offsets[index], entry + 8);
    buffer.writeUInt32BE(part.body.length, entry + 12);
    buffer.writeUInt32BE(12, entry + 16);
    part.body.copy(buffer, offsets[index]);
  });
  return buffer;
}

it('reads what a Mach-O file says of itself: its processor, install name, loads, search paths and oldest macOS', () => {
  const said = machO(machOFile({
    id: '/build/lib/libavcodec.63.dylib',
    loads: ['/build/lib/libavutil.61.dylib', '/usr/lib/libSystem.B.dylib'],
    weak: ['/System/Library/Frameworks/VideoToolbox.framework/Versions/A/VideoToolbox'],
    rpaths: ['/build/lib'],
    minos: [12, 0],
  }));
  expect(said).toEqual({
    cpu: ARM64,
    id: '/build/lib/libavcodec.63.dylib',
    // The current version of its LC_ID_DYLIB, which machOFile writes as 1.0.0.
    idVersion: [1, 0, 0],
    loads: ['/build/lib/libavutil.61.dylib', '/usr/lib/libSystem.B.dylib', '/System/Library/Frameworks/VideoToolbox.framework/Versions/A/VideoToolbox'],
    rpaths: ['/build/lib'],
    minos: [12, 0, 0],
  });
  // A program has no install name; an older linker writes LC_VERSION_MIN_MACOSX.
  expect(machO(machOFile({ loads: ['/usr/lib/libSystem.B.dylib'], minos: null, versionMin: [11, 0] }))).toMatchObject({ id: undefined, minos: [11, 0, 0] });
  // Of a universal file, the part for Apple silicon.
  const both = universal([
    { cpu: X86_64, body: machOFile({ cpu: X86_64, loads: ['/usr/lib/libintel.dylib'] }) },
    { cpu: ARM64, body: machOFile({ loads: ['/usr/lib/libSystem.B.dylib'] }) },
  ]);
  expect(machO(both).loads).toEqual(['/usr/lib/libSystem.B.dylib']);
});

it('reads no file that is not a Mach-O file for Apple silicon, or whose load commands do not hold together', () => {
  expect(() => machO(Buffer.alloc(16), 'short')).toThrow(/short is not a Mach-O file.*too short/);
  expect(() => machO(Buffer.concat([Buffer.from('MZ'), Buffer.alloc(64)]), 'ffmpeg.exe')).toThrow(/ffmpeg\.exe is not a Mach-O file.*no header/);
  const intel = universal([{ cpu: X86_64, body: machOFile({ cpu: X86_64 }) }]);
  expect(() => machO(intel, 'intel')).toThrow(/no part for Apple silicon/);
  const cut = machOFile({ loads: ['/usr/lib/libSystem.B.dylib'] });
  expect(() => machO(cut.subarray(0, 40), 'cut')).toThrow(/cut is not a Mach-O file/);
});

it('takes only files for Apple silicon that run on the oldest macOS of the application', () => {
  expect(MACOS_LEAST).toEqual([12, 0]);
  expect(macUnfit(machO(machOFile({ minos: [12, 0] })), 'clavilux-engine')).toBeUndefined();
  expect(macUnfit(machO(machOFile({ minos: [11, 0] })), 'clavilux-engine')).toBeUndefined();
  expect(macUnfit(machO(machOFile({ minos: [27, 0] })), 'clavilux-engine')).toMatch(/clavilux-engine is built for macOS 27\.0\.0 and later.*MACOSX_DEPLOYMENT_TARGET=12\.0/);
  expect(macUnfit(machO(machOFile({ cpu: X86_64 })), 'ffmpeg')).toMatch(/ffmpeg is made for the processor 0x1000007.*Apple silicon/);
  expect(macUnfit(machO(machOFile({ minos: null })), 'ffmpeg')).toMatch(/does not say which macOS/);
});

/**
 * A build of FFmpeg as ffmpeg-lgpl-macos.sh installs it, with what its files load: lib/ (each library
 * by its major version, a link to the file of its whole version where links can be made), bin/ffmpeg,
 * and an engine built against it.
 */
async function build({ engineLoads = [] as string[], engineMinos = [12, 0] as [number, number], swscaleLicense = 'LGPL version 2.1 or later' } = {}) {
  const root = await folder();
  const lib = path.join(root, 'ffmpeg', 'lib');
  await mkdir(lib, { recursive: true });
  await mkdir(path.join(root, 'ffmpeg', 'bin'));
  const library = async (name: string, major: string, loads: string[], license = 'LGPL version 2.1 or later') => {
    const file = `lib${name}.${major}.dylib`;
    const body = machOFile({ id: path.posix.join(lib, file), loads: [...loads, '/usr/lib/libSystem.B.dylib'], tail: `\0lib${name} license: ${license}\0` });
    const whole = path.join(lib, `lib${name}.${major}.1.103.dylib`);
    await writeFile(whole, body);
    if (process.platform === 'win32') await writeFile(path.join(lib, file), body);
    else await symlink(path.basename(whole), path.join(lib, file));
    return path.posix.join(lib, file);
  };
  const avutil = await library('avutil', '61', ['/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation']);
  const swresample = await library('swresample', '7', [avutil]);
  const avcodec = await library('avcodec', '63', [swresample, avutil, '/System/Library/Frameworks/VideoToolbox.framework/Versions/A/VideoToolbox']);
  const avformat = await library('avformat', '63', [avcodec, swresample, avutil]);
  const swscale = await library('swscale', '10', [avutil], swscaleLicense);
  // Not loaded by the engine, nor by ffmpeg: not brought.
  await library('avdevice', '63', [avformat, avcodec, avutil]);
  const ffmpeg = path.join(root, 'ffmpeg', 'bin', 'ffmpeg');
  await writeFile(ffmpeg, machOFile({ loads: [avformat, avcodec, swscale, avutil, '/usr/lib/libiconv.2.dylib'] }));
  const engine = path.join(root, 'clavilux-engine');
  await writeFile(engine, machOFile({ loads: [avformat, avcodec, swscale, avutil, '/usr/lib/libSystem.B.dylib', ...engineLoads], minos: engineMinos }));
  return { lib, ffmpeg, engine, avcodec };
}

it('brings the libraries of FFmpeg that the engine and ffmpeg load, and what those load, and nothing else but macOS', async () => {
  const { lib, ffmpeg, engine } = await build();
  const { brought, ofSystem } = macLibraries([engine, ffmpeg], lib);
  expect([...brought.keys()].sort()).toEqual(['libavcodec.63.dylib', 'libavformat.63.dylib', 'libavutil.61.dylib', 'libswresample.7.dylib', 'libswscale.10.dylib']);
  for (const [name, file] of brought) expect(file).toBe(path.join(lib, name));
  expect([...ofSystem].sort()).toEqual([
    '/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation',
    '/System/Library/Frameworks/VideoToolbox.framework/Versions/A/VideoToolbox',
    '/usr/lib/libSystem.B.dylib',
    '/usr/lib/libiconv.2.dylib',
  ]);
});

it('brings no engine that loads a library of others, or of another FFmpeg, or that is made for a later macOS', async () => {
  const homebrew = await build({ engineLoads: ['/opt/homebrew/lib/libdav1d.7.dylib'] });
  expect(() => macLibraries([homebrew.engine, homebrew.ffmpeg], homebrew.lib))
    .toThrow(/clavilux-engine loads \/opt\/homebrew\/lib\/libdav1d\.7\.dylib, which is neither a library of the FFmpeg.*nor of macOS itself.*ffmpeg-lgpl-macos\.sh/s);
  const other = await build({ engineLoads: ['/usr/local/opt/ffmpeg/lib/libavfilter.12.dylib'] });
  expect(() => macLibraries([other.engine, other.ffmpeg], other.lib)).toThrow(/libavfilter\.12\.dylib, which is neither a library of the FFmpeg/);
  // A library of the same name, loaded by the install name of another build: the engine was built against that one.
  const elsewhere = await build({ engineLoads: ['/elsewhere/lib/libavcodec.63.dylib'] });
  expect(() => macLibraries([elsewhere.engine, elsewhere.ffmpeg], elsewhere.lib))
    .toThrow(/loads \/elsewhere\/lib\/libavcodec\.63\.dylib, and the libavcodec\.63\.dylib of .* has the install name .*: the engine is to be built against the FFmpeg that the package brings/s);
  const later = await build({ engineMinos: [15, 0] });
  expect(() => macLibraries([later.engine, later.ffmpeg], later.lib)).toThrow(/clavilux-engine is built for macOS 15\.0\.0 and later/);
  const gpl = await build({ swscaleLicense: 'GPL version 2 or later' });
  expect(() => macLibraries([gpl.engine, gpl.ffmpeg], gpl.lib)).toThrow(/libswscale\.10\.dylib is not of the LGPL.*"libswscale license: GPL version 2 or later"/);
});

it('names every library of the folder by @loader_path, and keeps no search path of the machine that built it', () => {
  const beside = new Set(['clavilux-engine', 'ffmpeg', 'libavcodec.63.dylib', 'libavutil.61.dylib']);
  const library = machO(machOFile({
    id: '/build/lib/libavcodec.63.dylib',
    loads: ['/build/lib/libavutil.61.dylib', '/usr/lib/libSystem.B.dylib', '/System/Library/Frameworks/VideoToolbox.framework/Versions/A/VideoToolbox'],
    rpaths: ['/build/lib', '/build/lib'],
  }));
  expect(relinking(library, 'libavcodec.63.dylib', beside)).toEqual([
    '-id', `${LOADER_PATH}/libavcodec.63.dylib`,
    '-change', '/build/lib/libavutil.61.dylib', `${LOADER_PATH}/libavutil.61.dylib`,
    '-delete_rpath', '/build/lib',
  ]);
  const program = machO(machOFile({ loads: ['/build/lib/libavcodec.63.dylib', '/usr/lib/libSystem.B.dylib'] }));
  expect(relinking(program, 'clavilux-engine', beside)).toEqual(['-change', '/build/lib/libavcodec.63.dylib', `${LOADER_PATH}/libavcodec.63.dylib`]);
  // What is so already is left as it is.
  const done = machO(machOFile({ id: `${LOADER_PATH}/libavutil.61.dylib`, loads: ['/usr/lib/libSystem.B.dylib'] }));
  expect(relinking(done, 'libavutil.61.dylib', beside)).toEqual([]);
});

it('finds in what otool -L lists each library that is neither beside the file by @loader_path nor of macOS', () => {
  const listed = [
    '/release/engine/clavilux-engine:',
    `\t${LOADER_PATH}/libavcodec.63.dylib (compatibility version 63.0.0, current version 63.1.103)`,
    '\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1359.0.0)',
    '\t/System/Library/Frameworks/Metal.framework/Versions/A/Metal (compatibility version 1.0.0, current version 370.0.0)',
    '\t/opt/homebrew/lib/libdav1d.7.dylib (compatibility version 7.0.0, current version 7.0.0)',
    '/release/engine/libavcodec.63.dylib (architecture arm64):',
    `\t${LOADER_PATH}/libavcodec.63.dylib (compatibility version 63.0.0, current version 63.1.103)`,
    `\t${LOADER_PATH}/libmissing.1.dylib (compatibility version 1.0.0, current version 1.0.0)`,
    '\t@rpath/libavutil.61.dylib (compatibility version 61.0.0, current version 61.1.103)',
    '',
  ].join('\n');
  expect(strangers(listed, new Set(['clavilux-engine', 'libavcodec.63.dylib']))).toEqual([
    'clavilux-engine loads /opt/homebrew/lib/libdav1d.7.dylib',
    `libavcodec.63.dylib loads ${LOADER_PATH}/libmissing.1.dylib`,
    'libavcodec.63.dylib loads @rpath/libavutil.61.dylib',
  ]);
});

/** Run a program to its end, and answer what it wrote; where it did not end well, the test fails. */
function ran(program: string, args: string[], cwd?: string) {
  const result = spawnSync(program, args, { encoding: 'utf8', cwd, env: { ...cleanEnvironment('darwin') } });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${program} ${args.join(' ')} ended with ${result.status ?? result.signal}:\n${result.stderr}`);
  return result.stdout;
}

it.skipIf(process.platform !== 'darwin' || process.arch !== 'arm64')('makes files built elsewhere load one another beside themselves, wherever the folder lies, signed', async () => {
  // A program that loads liba, which loads libb, each built where it is not shipped, with a search path.
  const sources = await folder();
  const built = path.join(sources, 'build');
  await mkdir(built);
  await writeFile(path.join(sources, 'b.c'), 'int b(void) { return 2; }\n');
  await writeFile(path.join(sources, 'a.c'), 'int b(void);\nint a(void) { return b() + 1; }\n');
  await writeFile(path.join(sources, 'main.c'), '#include <stdio.h>\nint a(void);\nint main(void) { printf("%d\\n", a()); return 0; }\n');
  const flags = ['-arch', 'arm64', `-mmacosx-version-min=${MACOS_LEAST.join('.')}`, '-Wl,-headerpad_max_install_names'];
  const libb = path.join(built, 'libb.1.dylib');
  const liba = path.join(built, 'liba.1.dylib');
  ran('cc', [...flags, '-dynamiclib', '-install_name', libb, '-o', libb, 'b.c'], sources);
  ran('cc', [...flags, '-dynamiclib', '-install_name', liba, '-o', liba, 'a.c', libb, `-Wl,-rpath,${built}`], sources);
  ran('cc', [...flags, '-o', path.join(built, 'program'), 'main.c', liba, `-Wl,-rpath,${built}`], sources);

  const shipped = path.join(await folder(), 'engine');
  await mkdir(shipped);
  const names = ['program', 'liba.1.dylib', 'libb.1.dylib'];
  for (const name of names) await copyFile(path.join(built, name), path.join(shipped, name));
  // As copied, they still load one another where they were built.
  expect(() => checkMacFolder(shipped, names)).toThrow(/program loads .*build\/liba\.1\.dylib.*liba\.1\.dylib has the install name .*keeps the search paths/s);

  await relink(shipped, names);
  checkMacFolder(shipped, names);
  expect(machO(await readFile(path.join(shipped, 'liba.1.dylib')))).toMatchObject({
    id: `${LOADER_PATH}/liba.1.dylib`, loads: expect.arrayContaining([`${LOADER_PATH}/libb.1.dylib`]), rpaths: [],
  });
  // Where they were built is gone, and the folder is moved: they still find one another.
  await rm(built, { recursive: true, force: true });
  const moved = path.join(path.dirname(shipped), 'moved');
  await rename(shipped, moved);
  expect(ran(path.join(moved, 'program'), [], tmpdir()).trim()).toBe('3');
}, 60_000);

/** The lines `<name>=<value>` of ffmpeg-pins.sh, each $<name> in a value replaced by what was said of it before. */
async function pins() {
  const said = new Map<string, string>();
  for (const line of (await readFile(path.join(repository, FFMPEG_PINS), 'utf8')).split(/\r?\n/)) {
    const pin = /^([a-z0-9_]+)="?([^"]*)"?$/.exec(line);
    if (pin) said.set(pin[1], pin[2].replace(/\$([a-z0-9_]+)/g, (_, name: string) => said.get(name) ?? ''));
  }
  return said;
}

it('names the source of the FFmpeg of macOS as ffmpeg-lgpl-macos.sh builds it from the pins: an LGPL build of macOS and the libraries it builds in', async () => {
  const script = await readFile(path.join(repository, FFMPEG_MACOS_SCRIPT), 'utf8');
  const pinned = await pins();
  expect(script).toContain('. "$here/ffmpeg-pins.sh"');
  expect(pinned.get('ffmpeg_version')).toBe(FFMPEG_MACOS_VERSION);
  expect(pinned.get('ffmpeg_sha256')).toBe(FFMPEG_MACOS_SHA256);
  expect(pinned.get('ffmpeg_url')).toBe(FFMPEG_MACOS_SOURCE);
  expect(FFMPEG_MACOS_SOURCE).toBe(`https://ffmpeg.org/releases/ffmpeg-${FFMPEG_MACOS_VERSION}.tar.xz`);
  expect(pinned.get('ffmpeg_licenses')?.split(' ')).toEqual(FFMPEG_OWN_LICENSES);
  // How it is configured: shared, of the LGPL version 2.1 or later, linking nothing that is found on the machine, and the
  // libraries of others that its notices name, which the script builds first.
  const configure = script.slice(script.indexOf('"$tree/configure"'), script.indexOf('\nmake ', script.indexOf('"$tree/configure"')));
  for (const option of ['--enable-shared', '--disable-static', '--enable-ffprobe', '--disable-autodetect', '-headerpad_max_install_names']) {
    expect(configure).toContain(option);
  }
  expect(configure).not.toMatch(/--enable-(gpl|nonfree|version3)\b/);
  expect([...configure.matchAll(/--enable-lib\S+/g)].map(match => match[0]).sort()).toEqual(FFMPEG_MACOS_LIBRARIES.map(one => one.option).sort());
  expect(pinned.get('ffmpeg_libraries_macos')?.split(' ')).toEqual(FFMPEG_MACOS_LIBRARIES.map(one => one.key));
  for (const one of FFMPEG_MACOS_LIBRARIES) {
    expect(pinned.get(`${one.key}_name`)).toBe(one.name);
    expect(pinned.get(`${one.key}_version`)).toBe(one.version);
    expect(pinned.get(`${one.key}_sha256`)).toBe(one.sha256);
    expect(pinned.get(`${one.key}_url`)).toBe(one.source);
    expect(pinned.get(`${one.key}_licenses`)?.split(' ')).toEqual(one.files);
  }
  // Only the libraries that it builds are found: pkg-config looks nowhere else, and they are static.
  expect(script).toContain('export PKG_CONFIG_LIBDIR="$codecs/lib/pkgconfig"');
  for (const option of ['--default-library=static', '-DBUILD_SHARED_LIBS=OFF', '--disable-shared --enable-static']) expect(script).toContain(option);
  // For the oldest macOS of the application, as OpenColorIO is.
  expect(/MACOSX_DEPLOYMENT_TARGET:-([\d.]+)/.exec(script)?.[1]).toBe(MACOS_LEAST.join('.'));
  const ocio = await readFile(path.join(repository, 'engine', 'crates', 'ocio', 'ci', 'build-ocio.sh'), 'utf8');
  expect(/MACOSX_DEPLOYMENT_TARGET:-([\d.]+)/.exec(ocio)?.[1]).toBe(MACOS_LEAST.join('.'));
});

it('tells in the notices of macOS the version, the source and the configuration of its FFmpeg', () => {
  const notice = ffmpegMacNotice('ffmpeg version 9.0.3 Copyright (c) 2000-2026 the FFmpeg developers\n', ['--prefix=/x', '--enable-shared']);
  expect(notice).toMatch(/^## This build of FFmpeg$/m);
  expect(notice).toContain('`ffmpeg version 9.0.3 Copyright (c) 2000-2026 the FFmpeg developers`');
  expect(notice).toContain(FFMPEG_MACOS_SOURCE);
  expect(notice).toContain(FFMPEG_MACOS_SHA256);
  expect(notice).toContain(`https://github.com/FFmpeg/FFmpeg/tree/n${FFMPEG_MACOS_VERSION}`);
  expect(notice).toContain(FFMPEG_MACOS_SCRIPT);
  expect(notice).toContain('`@loader_path/<name>`');
  expect(notice).toContain('```\n--prefix=/x\n--enable-shared\n```');
  for (const one of FFMPEG_MACOS_LIBRARIES) {
    for (const said of [one.name, one.version, one.source, one.sha256, one.license, one.option, ...one.files.map(file => `licenses/FFmpeg/${one.name}/${file}`)]) {
      expect(notice).toContain(said);
    }
  }
});

it('takes the license files of the FFmpeg of macOS and of the libraries linked into it from its share/licenses, and refuses one built otherwise', async () => {
  const root = await folder();
  const options = ['--prefix=/x', '--enable-shared', ...FFMPEG_MACOS_LIBRARIES.map(one => one.option)];
  expect(() => macCodecLicenses(root, options))
    .toThrow(/has no share[\\/]licenses[\\/]FFmpeg[\\/]COPYING\.LGPLv2\.1, .*share[\\/]licenses[\\/]dav1d[\\/]COPYING.*ffmpeg-lgpl-macos\.sh/s);
  await mkdir(path.join(root, 'share', 'licenses', 'FFmpeg'), { recursive: true });
  for (const file of FFMPEG_OWN_LICENSES) await writeFile(path.join(root, 'share', 'licenses', 'FFmpeg', file), `FFmpeg ${file}`);
  for (const one of FFMPEG_MACOS_LIBRARIES) {
    await mkdir(path.join(root, 'share', 'licenses', one.name), { recursive: true });
    for (const file of one.files) await writeFile(path.join(root, 'share', 'licenses', one.name, file), `${one.name} ${file}`);
  }
  const files = macCodecLicenses(root, options);
  expect(files).toEqual([
    ...FFMPEG_OWN_LICENSES.map(file => ['FFmpeg', path.join(root, 'share', 'licenses', 'FFmpeg', file)]),
    ...FFMPEG_MACOS_LIBRARIES.flatMap(one => one.files.map(file => [one.name, path.join(root, 'share', 'licenses', one.name, file)])),
  ]);
  // One that links fewer of them, or another one, is not the build that the notices are of.
  expect(() => macCodecLicenses(root, ['--enable-shared'])).toThrow(/no --enable-lib… option.*--enable-libdav1d/s);
  expect(() => macCodecLicenses(root, [...options, '--enable-libx264'])).toThrow(/--enable-libx264/);
});

it('ships THIRD_PARTY_ENGINE.md to each system with the passages of that system, and none of another', async () => {
  const notice = await readFile(path.join(desktop, 'THIRD_PARTY_ENGINE.md'), 'utf8');
  // Each passage of one system is closed before another begins.
  const markers = [...notice.matchAll(/^<!-- (\/?)(win32|darwin|linux) -->$/gm)].map(match => `${match[1]}${match[2]}`);
  expect(markers.length % 2).toBe(0);
  for (let at = 0; at < markers.length; at += 2) expect(markers[at + 1]).toBe(`/${markers[at]}`);
  const mac = shippedText(notice, 'darwin');
  const windows = shippedText(notice, 'win32');
  for (const text of [mac, windows]) {
    expect(text).not.toMatch(/<!--|-->/);
    for (const heading of ['FFmpeg', 'OpenColorIO', 'LibRaw', 'Signalsmith Stretch', 'Lensfun', 'ONNX Runtime', 'Rust crates']) {
      expect(text).toMatch(new RegExp(`^## ${heading}$`, 'm'));
    }
  }
  for (const said of ['`clavilux-engine`', 'Clavilux.app/Contents/Resources/engine/', 'libavcodec.63.dylib', '@loader_path/<name>', FFMPEG_MACOS_SCRIPT, 'install_name_tool', 'libonnxruntime.dylib', 'licenses/FFmpeg/<name>/', ...FFMPEG_MACOS_LIBRARIES.map(one => one.name)]) {
    expect(mac).toContain(said);
  }
  expect(mac).not.toMatch(/\.dll\b|\.exe\b|BtbN|DirectX|DirectML|onnxruntime-win-x64/);
  for (const said of ['`clavilux-engine.exe`', 'avcodec-63.dll', 'ffprobe.exe', FFMPEG_WINDOWS_SCRIPT, 'licenses/FFmpeg/changes.diff', 'onnxruntime-win-x64-1.32.0.zip', 'DirectML']) {
    expect(windows).toContain(said);
  }
  expect(windows).not.toMatch(/\.dylib\b|@loader_path|ffmpeg-lgpl-macos|BtbN|avdevice/);
  // Both are of the LGPL version 2.1 or later, and neither names the version 3 or the GPL that it builds on.
  for (const text of [mac, windows]) {
    const ffmpeg = text.slice(text.indexOf('## FFmpeg'), text.indexOf('## OpenColorIO'));
    expect(ffmpeg).toContain('GNU Lesser General Public License, version 2.1 or (at\n  your option) any later version');
    expect(ffmpeg).not.toMatch(/version 3 or|GPL-3\.0/);
  }
});

it('keeps the passage of a system whole for that system alone, and drops what is written for those who keep the repository', () => {
  const text = 'a\n<!-- darwin -->\nm\n<!-- /darwin -->\n<!-- win32 -->\nw\nw\n<!-- /win32 -->\nb\n';
  expect(forSystem(text, 'darwin')).toBe('a\nm\nb\n');
  expect(forSystem(text, 'win32')).toBe('a\nw\nw\nb\n');
  expect(forSystem(text, 'linux')).toBe('a\nb\n');
  expect(forSystem('a\r\n<!-- win32 -->\r\nw\r\n<!-- /win32 -->\r\nb\r\n', 'win32')).toBe('a\r\nw\r\nb\r\n');
  expect(shippedText('# T\n\n<!--\nFor maintainers.\n-->\n\n<!-- darwin -->\nText\n<!-- /darwin -->\n', 'darwin')).toBe('# T\n\nText\n');
});

it('looks for the engine of macOS as for that of Windows, and brings none only on Linux', async () => {
  expect(LAYOUT.darwin).toEqual({ engine: 'clavilux-engine', ffmpeg: 'ffmpeg', ffprobe: 'ffprobe', programs: 'bin', libraries: 'lib' });
  expect(locateEngine({ desktop, args: [], platform: 'linux' })).toEqual({ skipped: 'packages of Linux bring no engine yet.' });
  const empty = await folder();
  expect(() => locateEngine({ desktop, args: [`--engine-build=${empty}`], platform: 'darwin' }))
    .toThrow(`There is no engine at ${path.join(empty, 'clavilux-engine')}.`);
});

const ORT = ORT_VERSION.join('.');
/** The root of Microsoft's onnxruntime-osx-arm64 tgz: lib/ with the library of its version and the link to it, and the licences. */
async function ortTgz(library: Buffer = machOFile({ id: `@rpath/libonnxruntime.${ORT}.dylib`, loads: ['/usr/lib/libc++.1.dylib', '/System/Library/Frameworks/CoreML.framework/Versions/A/CoreML'], minos: [13, 4] }), more: Record<string, string> = { VERSION_NUMBER: `${ORT}\n` }) {
  const root = await folder();
  await mkdir(path.join(root, 'lib'));
  await writeFile(path.join(root, 'lib', `libonnxruntime.${ORT}.dylib`), library);
  await symlink(`libonnxruntime.${ORT}.dylib`, path.join(root, 'lib', ORT_MAC_LIBRARY));
  for (const [name, text] of Object.entries({ LICENSE: 'MIT License\n', 'ThirdPartyNotices.txt': 'THIRD PARTY SOFTWARE NOTICES\n', ...more })) {
    await writeFile(path.join(root, name), text);
  }
  return root;
}

// The tgz of ONNX Runtime holds a symbolic link, which Windows lets only an administrator or developer mode make; the job
// of macOS tries these.
const linksMade = process.platform !== 'win32';

it('packages macOS without ONNX Runtime only when asked to, as Windows, and else says what to name', async () => {
  expect(locateMacOrt({ args: ['--ort=none'], env: {} })).toHaveProperty('skipped');
  expect(locateMacOrt({ args: [], env: { CLAVILUX_ORT: 'NONE' } })).toHaveProperty('skipped');
  expect(() => locateMacOrt({ args: [], env: {} })).toThrow(new RegExp(`no ONNX Runtime named.*onnxruntime-osx-arm64-${ORT.replaceAll('.', '\\.')}\\.tgz.*--ort=none`, 's'));
  const empty = await folder();
  expect(() => locateMacOrt({ args: [`--ort=${empty}`], env: {} })).toThrow(/will not do: there is no LICENSE.*--ort=none/s);
});

it.runIf(linksMade)(`takes the ONNX Runtime ${ORT} of the tgz of macOS for Apple silicon, by its root or its library, and the file that the link names`, async () => {
  const root = await ortTgz();
  const real = await realpath(path.join(root, 'lib', `libonnxruntime.${ORT}.dylib`));
  const found = locateMacOrt({ args: [`--ort=${root}`], env: {} });
  expect(found).toEqual({
    folder: root, version: ORT, dll: real, licences: ORT_LICENCES.map(name => [name, path.join(root, name)]), needs: [], minos: [13, 4, 0],
  });
  // As the engine takes CLAVILUX_ORT in development: the library itself names the root of its tgz.
  expect(locateMacOrt({ args: [], env: { CLAVILUX_ORT: path.join(root, 'lib', ORT_MAC_LIBRARY) } })).toEqual(found);
  // Laid flat, with no VERSION_NUMBER: the version is in the name of the file, or in its install name.
  const flat = await folder();
  for (const name of ORT_LICENCES) await copyFile(path.join(root, name), path.join(flat, name));
  await writeFile(path.join(flat, ORT_MAC_LIBRARY), machOFile({ id: `@rpath/libonnxruntime.${ORT}.dylib`, minos: [12, 0] }));
  expect(ortMacIn(flat)).toMatchObject({ version: ORT, dll: await realpath(path.join(flat, ORT_MAC_LIBRARY)), minos: [12, 0, 0] });
  // A universal library is read by its part for Apple silicon.
  const both = await ortTgz(universal([
    { cpu: X86_64, body: machOFile({ cpu: X86_64, id: `@rpath/libonnxruntime.${ORT}.dylib` }) },
    { cpu: ARM64, body: machOFile({ id: `@rpath/libonnxruntime.${ORT}.dylib` }) },
  ]));
  expect(ortMacIn(both)).toMatchObject({ version: ORT });
  // As the NuGet package Microsoft.ML.OnnxRuntime lays it out: named for its major version alone, of the current version
  // that its LC_ID_DYLIB gives.
  const nuget = await folder();
  for (const name of ORT_LICENCES) await copyFile(path.join(root, name), path.join(nuget, name));
  const id = machOFile({ id: '@rpath/libonnxruntime.1.dylib', minos: [14, 0] });
  const current = id.indexOf(Buffer.from('@rpath/libonnxruntime.1.dylib')) - 24 + 16;
  expect(id.readUInt32LE(current)).toBe(0x10000);
  id.writeUInt32LE((ORT_VERSION[0] << 16) | (ORT_VERSION[1] << 8) | ORT_VERSION[2], current);
  await writeFile(path.join(nuget, ORT_MAC_LIBRARY), id);
  expect(ortMacIn(nuget)).toMatchObject({ version: ORT, minos: [14, 0, 0] });
});

it.runIf(linksMade)('takes no ONNX Runtime of macOS that lacks a file, is of another version or processor, or loads what macOS does not bring', async () => {
  const withoutNotices = await ortTgz();
  await rm(path.join(withoutNotices, 'ThirdPartyNotices.txt'));
  expect(ortMacIn(withoutNotices)).toEqual({ folder: withoutNotices, why: 'there is no ThirdPartyNotices.txt' });
  const withoutLibrary = await folder();
  for (const name of ORT_LICENCES) await writeFile(path.join(withoutLibrary, name), 'text');
  expect(ortMacIn(withoutLibrary)).toEqual({ folder: withoutLibrary, why: `there is no ${ORT_MAC_LIBRARY} in it or in its lib/` });
  const older = await ortTgz(undefined, { VERSION_NUMBER: '1.24.4\n' });
  expect(ortMacIn(older)).toMatchObject({ why: `it is ONNX Runtime 1.24.4, and the package brings ${ORT}` });
  const intel = await ortTgz(machOFile({ cpu: X86_64 }));
  expect(ortMacIn(intel)).toMatchObject({ why: expect.stringMatching(/is not a Mach-O file that can be read|processor 0x1000007/) });
  const others = await ortTgz(machOFile({ loads: ['/usr/lib/libc++.1.dylib', '@rpath/libprotobuf.dylib'] }));
  expect(ortMacIn(others)).toMatchObject({ why: `libonnxruntime.${ORT}.dylib loads @rpath/libprotobuf.dylib, which is not of macOS itself` });
  const silent = await ortTgz(machOFile({ minos: null }));
  expect(ortMacIn(silent)).toMatchObject({ why: expect.stringMatching(/does not say which macOS it runs on/) });
  const broken = await ortTgz(Buffer.from('not a library'));
  expect(ortMacIn(broken)).toMatchObject({ why: expect.stringMatching(/is not a Mach-O file that can be read/) });
});

it.runIf(linksMade)('says in the notices of macOS which ONNX Runtime is brought, what of it was changed, and the macOS that it needs', async () => {
  const root = await ortTgz();
  const out = await folder();
  const ort = ortMacIn(root);
  const said = await writeOrtNotices({ out, ort, platform: 'darwin', least: MACOS_LEAST });
  for (const part of ['`onnxruntime/libonnxruntime.dylib`', `onnxruntime-osx-arm64-${ORT}.tgz`, 'runtimes/osx-arm64/native/', 'CoreML', '`@loader_path/libonnxruntime.dylib`', 'It runs on macOS 13.4.0 and later']) {
    expect(said).toContain(part);
  }
  expect(said).not.toMatch(/\.dll\b|DirectML|win-x64/);
  expect(await readFile(path.join(out, 'licenses', 'ONNXRuntime', 'LICENSE'), 'utf8')).toBe('MIT License\n');
  // Where it runs on the oldest macOS of the application, nothing is said of it.
  const oldest = await writeOrtNotices({ out, ort: { ...ort, minos: [...MACOS_LEAST, 0] }, platform: 'darwin', least: MACOS_LEAST });
  expect(oldest).not.toContain('and later');
});

it.skipIf(process.platform !== 'darwin' || process.arch !== 'arm64')('makes the ONNX Runtime copied beside the engine a library of the folder, with no search path, signed', async () => {
  const sources = await folder();
  await writeFile(path.join(sources, 'ort.c'), 'int OrtGetApiBase(void) { return 24; }\n');
  const built = path.join(sources, `libonnxruntime.${ORT}.dylib`);
  ran('cc', ['-arch', 'arm64', `-mmacosx-version-min=${MACOS_LEAST.join('.')}`, '-Wl,-headerpad_max_install_names', '-dynamiclib',
    '-install_name', `@rpath/libonnxruntime.${ORT}.dylib`, `-Wl,-rpath,${sources}`, '-o', built, 'ort.c'], sources);
  const placed = path.join(await folder(), 'onnxruntime', ORT_MAC_LIBRARY);
  await mkdir(path.dirname(placed));
  await copyFile(built, placed);
  await placeMacOrt(placed);
  expect(machO(await readFile(placed))).toMatchObject({ id: `${LOADER_PATH}/${ORT_MAC_LIBRARY}`, rpaths: [] });
  expect(spawnSync('codesign', ['--verify', '--strict', placed]).status).toBe(0);
  // Placed again, it is as it was.
  await placeMacOrt(placed);
}, 60_000);

it('runs the programs of the package of macOS with nothing but macOS on PATH, and nothing that tells the loader where else to look', () => {
  const env = cleanEnvironment('darwin');
  expect(env.PATH).toBe('/usr/bin:/bin:/usr/sbin:/sbin');
  expect(Object.keys(env).filter(name => /^(DYLD_|FFMPEG_DIR$|CLAVILUX_)/.test(name))).toEqual([]);
});

it('builds, packages and tries the engine of macOS in desktop.yml, for the oldest macOS of the application', async () => {
  const workflow = await readFile(path.join(repository, '.github', 'workflows', 'desktop.yml'), 'utf8');
  expect(workflow).toContain(FFMPEG_MACOS_SCRIPT);
  expect(workflow).toContain('crates/ocio/ci/build-ocio.sh');
  expect(workflow).toContain(`MACOSX_DEPLOYMENT_TARGET: "${MACOS_LEAST.join('.')}"`);
  const steps = workflow.replace(/\r\n/g, '\n').split(/\n {6}- /);
  for (const name of ['LibRaw 0.22.3', 'Rust', 'Build the engine', 'Package', 'Try the engine of the package']) {
    const step = steps.find(one => one.startsWith(`name: ${name}\n`));
    expect(step, name).toBeDefined();
    expect(step, name).not.toContain("if: runner.os == 'Windows'");
  }
  expect(workflow).not.toContain('The package of macOS has no engine yet');
});
