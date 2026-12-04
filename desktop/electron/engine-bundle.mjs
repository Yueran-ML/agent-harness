// The engine of the studio in the package: `resources/engine` gets the engine, the libraries of
// FFmpeg (an LGPL shared build) that it and the ffmpeg of its proxies load, that ffmpeg, and the
// notices and licenses of all of them. electron/package.mjs runs it once the application is packaged.
//
// Where they are taken from, each named by an argument of package.mjs or else by a variable:
//   --engine-build=<dir>  COLUMBINA_ENGINE_BUILD  the build of engine/, by default engine/target/release
//   --ffmpeg=<dir>        COLUMBINA_FFMPEG_LGPL   the LGPL shared build of FFmpeg 9.0 (with bin/ and
//                                                 LICENSE.txt, as BtbN's), by default FFMPEG_DIR
//   --dxc=<dir>           COLUMBINA_DXC           a folder with dxcompiler.dll and dxil.dll, by default
//                                                 Redist\D3D\x64 of the Windows SDK; `none` for none
//   --ocio=<dir>          OCIO_DIR                the OpenColorIO that the engine is built with (its
//                                                 OCIO_DIR), checked to be of the version of its notices
//   --libraw=<dir>        LIBRAW_DIR              the source of LibRaw that the engine is compiled with
//                                                 (its LIBRAW_DIR), checked to be of the version of its
//                                                 notices, whose LICENSE.CDDL and COPYRIGHT are shipped
//   --lensfun=<dir>       COLUMBINA_LENSFUN_DB    a checkout of Lensfun (the folder that holds data/db and
//                                                 docs/cc-by-sa-3.0.txt); `none` for none
//   --ort=<dir>           COLUMBINA_ORT           onnxruntime.dll, LICENSE and ThirdPartyNotices.txt of
//                                                 ONNX Runtime 1.32.0 for the processor, win-x64 (the lib/
//                                                 and the root of its official zip, or runtimes/win-x64/native/
//                                                 and the root of its NuGet package Microsoft.ML.OnnxRuntime,
//                                                 laid flat); `none` for none
// What is missing ends the packaging, saying what. No folder of a machine is taken by default for
// Lensfun or ONNX Runtime: each is named, or packaged without by `none`.
//
// Lensfun. The lens corrections of the Photo page find their profiles in the database of Lensfun:
// the XML files of data/db of a checkout of https://github.com/lensfun/lensfun are copied unchanged
// into resources/lensfun/, which the engine reads (lensfun::folders of engine/crates/media), and its
// licence, CC BY-SA 3.0 (docs/cc-by-sa-3.0.txt), into licenses/Lensfun/ of the engine's notices. No
// code of Lensfun is shipped (its library is under the LGPL): the engine reads the XML itself. The
// database is never kept in git.
//
// ONNX Runtime. The models of the Photo page run on the processor with onnxruntime.dll of ONNX
// Runtime 1.32.0 (its CPU build of Windows on x64, as its official zip or its NuGet package
// Microsoft.ML.OnnxRuntime brings it), in resources/engine/onnxruntime/, which the engine
// loads itself when a model first runs: it is in no table of imports of the engine, and is copied
// as DXC is. Its LICENSE (MIT) and ThirdPartyNotices.txt go into licenses/ONNXRuntime/. The build of
// DirectML, for the graphics card, is not shipped: it is downloaded when the graphics card is chosen.
// The DLL is never kept in git.
//
// DXC. Microsoft's DirectX Shader Compiler, dxcompiler.dll and dxil.dll of 1.8.2502 or later, goes
// beside the engine, which compiles its shaders with it where it finds both there (and with FXC of
// Windows where it does not). It is taken unmodified from Redist\D3D\x64 of the Windows SDK, whose
// license makes those files Distributable Code; the newest pair of the SDKs installed is taken, both
// files of one version. None found ends the packaging, so that no package loses DXC unnoticed:
// install the Windows SDK 10.0.26100, or name the folder with --dxc=, or package without it with
// --dxc=none (the engine then compiles with FXC). Its notices are THIRD_PARTY_DXC.md and
// licenses/DirectXShaderCompiler-THIRD-PARTY-NOTICES.txt. The DLLs are never kept in git.
//
// Which libraries: those that the engine and ffmpeg.exe import (the import tables of their PE
// files, read here, delay-loaded ones too), and what those import in turn, as long as it is a
// file of the FFmpeg build. Everything else they import must be a library that every Windows 10
// and 11 has (WINDOWS_LIBRARIES, and the api-ms-win-* sets). The engine is linked with the C
// runtime statically (engine/.cargo/config.toml): an engine that imports a VC runtime is refused.
//
// Which license: every library of FFmpeg says its own in a string that configure builds into it,
// `libavcodec license: LGPL version 3 or later`; a library without one, or with any other license
// (`GPL version …`, `nonfree and unredistributable`) is refused, and so is an ffmpeg whose
// `-buildconf` has --enable-gpl or --enable-nonfree, or whose `-L` is not the LGPL's.
//
// macOS and Linux. The engine of macOS is built in CI against the ffmpeg of Homebrew, which is
// configured with --enable-gpl, and is not to be shipped: the engine is left out of the package of
// macOS (the view of the studio is not supported there yet, and the application says it has no
// engine). To bring it, the engine has to be built against an LGPL build of FFmpeg 9.0 for macOS
// (one configured without --enable-gpl and --enable-nonfree; BtbN makes none for macOS), and
// resources/engine would hold `columbina-engine`, `ffmpeg`, and libavcodec.63.dylib,
// libavformat.63.dylib, libavutil.61.dylib, libswscale.10.dylib, libswresample.7.dylib (plus
// libavfilter.12 and libavdevice.63 for ffmpeg), each with an install name of
// @loader_path/<name>, found with `otool -L`, and signed with the application. On Linux (no package
// is made yet) the same names end in .so.<major>, found with `readelf -d`, with an RPATH of $ORIGIN.
import { spawnSync } from 'node:child_process';
import { copyFile, mkdir, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import {
  hostTarget, locateLibraw, locateOcio, rustCrates, writeCrateNotices, writeLensfunNotices, writeLibrawNotices, writeOcioNotices,
  writeOrtNotices, writeVendoredNotices,
} from '../scripts/engine-notices.mjs';

/** The files of the engine's folder on each system, as far as they are known. */
export const LAYOUT = {
  win32: { engine: 'columbina-engine.exe', ffmpeg: 'ffmpeg.exe', libraries: 'bin' },
  darwin: { engine: 'columbina-engine', ffmpeg: 'ffmpeg', libraries: 'lib', todo: 'macOS' },
  linux: { engine: 'columbina-engine', ffmpeg: 'ffmpeg', libraries: 'lib', todo: 'Linux' },
};

/** The C runtime of Microsoft: not a part of Windows. The engine is not to need it. */
const VC_RUNTIME = /^(vcruntime|msvcp|concrt|vccorlib|vcomp)\d|^ucrtbased\.dll$/;

/**
 * The libraries of Windows that the engine and ffmpeg may import: each is in every Windows 10 and
 * 11 on x64. A new one is added here once it is known to be so, not because the machine that
 * packages has it in System32 (where a VC runtime or a driver may have put anything).
 */
const WINDOWS_LIBRARIES = new Set([
  'advapi32.dll', 'avicap32.dll', 'avrt.dll', 'bcrypt.dll', 'bcryptprimitives.dll', 'cfgmgr32.dll', 'combase.dll',
  'crypt32.dll', 'd2d1.dll', 'd3d11.dll', 'd3d12.dll', 'd3dcompiler_47.dll', 'dnsapi.dll', 'dwmapi.dll', 'dwrite.dll',
  'dxgi.dll', 'gdi32.dll', 'imm32.dll', 'iphlpapi.dll', 'kernel32.dll', 'kernelbase.dll', 'mf.dll', 'mfplat.dll',
  'mfreadwrite.dll', 'mmdevapi.dll', 'msimg32.dll', 'ncrypt.dll', 'ntdll.dll', 'ole32.dll', 'oleaut32.dll',
  'propsys.dll', 'psapi.dll', 'rpcrt4.dll', 'secur32.dll', 'setupapi.dll', 'shcore.dll', 'shell32.dll',
  'shlwapi.dll', 'user32.dll', 'userenv.dll', 'usp10.dll', 'uxtheme.dll', 'version.dll', 'winmm.dll', 'ws2_32.dll',
]);

/** The libraries of FFmpeg, each of which says its license: libavcodec of avcodec-63.dll. */
const FFMPEG_LIBRARY = /^(avcodec|avformat|avutil|avfilter|avdevice|swscale|swresample|postproc)-\d+\.dll$/i;
const LGPL = new Set(['LGPL version 2.1 or later', 'LGPL version 3 or later']);

/** The value of --name=value among the arguments, or of the variable. */
function named(args, flag, variable) {
  const given = args.find((one) => one.startsWith(`${flag}=`));
  return given ? given.slice(flag.length + 1) : process.env[variable] || undefined;
}

/** The names of the libraries that a PE file imports, delay-loaded ones too. */
export function peImports(buffer, file = 'the file') {
  const bad = (why) => new Error(`${file} is not a PE file that can be read: ${why}`);
  if (buffer.length < 0x40 || buffer.readUInt16LE(0) !== 0x5a4d) throw bad('no MZ');
  const pe = buffer.readUInt32LE(0x3c);
  if (buffer.readUInt32LE(pe) !== 0x4550) throw bad('no PE signature');
  const coff = pe + 4;
  const sections = buffer.readUInt16LE(coff + 2);
  const optionalSize = buffer.readUInt16LE(coff + 16);
  const optional = coff + 20;
  const wide = buffer.readUInt16LE(optional) === 0x20b;
  const imageBase = wide ? Number(buffer.readBigUInt64LE(optional + 24)) : buffer.readUInt32LE(optional + 28);
  const directories = buffer.readUInt32LE(optional + (wide ? 108 : 92));
  const directory = (index) => {
    if (index >= directories) return { rva: 0, size: 0 };
    const at = optional + (wide ? 112 : 96) + index * 8;
    return { rva: buffer.readUInt32LE(at), size: buffer.readUInt32LE(at + 4) };
  };
  const table = optional + optionalSize;
  const offset = (rva) => {
    for (let index = 0; index < sections; index += 1) {
      const at = table + index * 40;
      const size = Math.max(buffer.readUInt32LE(at + 8), buffer.readUInt32LE(at + 16));
      const address = buffer.readUInt32LE(at + 12);
      if (rva >= address && rva < address + size) return rva - address + buffer.readUInt32LE(at + 20);
    }
    throw bad(`the address ${rva.toString(16)} is in no section`);
  };
  const text = (rva) => {
    const at = offset(rva);
    return buffer.toString('latin1', at, buffer.indexOf(0, at));
  };
  const names = [];
  const imports = directory(1);
  if (imports.rva) {
    for (let at = offset(imports.rva); buffer.readUInt32LE(at + 12) !== 0; at += 20) names.push(text(buffer.readUInt32LE(at + 12)));
  }
  const delayed = directory(13);
  if (delayed.rva) {
    for (let at = offset(delayed.rva); buffer.readUInt32LE(at + 4) !== 0; at += 32) {
      // Attributes of 1: the addresses are relative; of 0 (an old linker), they are virtual.
      const name = buffer.readUInt32LE(at + 4);
      names.push(text(buffer.readUInt32LE(at) & 1 ? name : name - imageBase));
    }
  }
  return names;
}

/**
 * The license that a library of FFmpeg says it is under, which must be the LGPL: the string
 * `lib<name> license: …` that configure builds into it. Answers it, or ends the packaging.
 */
export function libraryLicense(file) {
  const library = `lib${FFMPEG_LIBRARY.exec(path.basename(file))?.[1]?.toLowerCase() ?? '?'}`;
  const said = [...readFileSync(file).toString('latin1').matchAll(/\b(lib\w+) license: ([\x20-\x7e]{1,80})/g)]
    .map((match) => ({ library: match[1], license: match[2] }));
  const others = said.filter((one) => !LGPL.has(one.license));
  if (others.length > 0) {
    throw new Error(`${file} is not of the LGPL, and is not to be shipped: it says ${others.map((one) => `"${one.library} license: ${one.license}"`).join(', ')}.`);
  }
  const own = said.find((one) => one.library === library);
  if (!own) throw new Error(`${file} does not say its license ("${library} license: …"), and is not shipped without it.`);
  return own.license;
}

/**
 * The libraries to bring beside the engine and ffmpeg.exe: name (as the folder has it) to the file
 * it is copied from. What is not found, or not allowed, ends the packaging.
 */
async function windowsLibraries(programs, ffmpegBin) {
  const inBuild = new Map((await readdir(ffmpegBin)).filter((name) => /\.dll$/i.test(name)).map((name) => [name.toLowerCase(), path.join(ffmpegBin, name)]));
  const brought = new Map();
  const ofWindows = new Set();
  const waiting = [...programs];
  while (waiting.length > 0) {
    const file = waiting.pop();
    for (const imported of peImports(await readFile(file), file)) {
      const name = imported.toLowerCase();
      if (brought.has(name) || ofWindows.has(name)) continue;
      if (VC_RUNTIME.test(name)) {
        throw new Error(`${file} imports ${imported}, a VC runtime that Windows does not bring. The engine is to be linked with the C runtime statically (engine/.cargo/config.toml: target-feature=+crt-static); a RUSTFLAGS in the environment takes the place of that file.`);
      }
      if (inBuild.has(name)) {
        if (!FFMPEG_LIBRARY.test(name)) throw new Error(`${path.basename(file)} imports ${imported} of the FFmpeg build, which is not one of the libraries of FFmpeg whose license is checked.`);
        libraryLicense(inBuild.get(name));
        brought.set(name, inBuild.get(name));
        waiting.push(inBuild.get(name));
      } else if (name.startsWith('api-ms-win-') || WINDOWS_LIBRARIES.has(name)) {
        ofWindows.add(name);
      } else {
        throw new Error(`${path.basename(file)} imports ${imported}, which is neither in ${ffmpegBin} nor a library that every Windows has (WINDOWS_LIBRARIES of electron/engine-bundle.mjs).`);
      }
    }
  }
  return { brought, ofWindows };
}

/** The libraries of the C runtime that a program imports, which the engine of the package may not. */
export function runtimeImports(file) {
  return peImports(readFileSync(file), file).filter((name) => VC_RUNTIME.test(name.toLowerCase()) || /^api-ms-win-crt-/i.test(name));
}

/** The environment of a program of the package as a user without any toolchain has it: Windows, and nothing else, on PATH. */
export function cleanEnvironment() {
  const root = process.env.SystemRoot ?? 'C:\\Windows';
  const env = {};
  for (const name of ['SystemRoot', 'SystemDrive', 'windir', 'TEMP', 'TMP', 'USERPROFILE', 'LOCALAPPDATA', 'APPDATA', 'ComSpec', 'PATHEXT', 'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE', 'OS']) {
    if (process.env[name] !== undefined) env[name] = process.env[name];
  }
  env.PATH = [path.join(root, 'System32'), root, path.join(root, 'System32', 'Wbem')].join(path.delimiter);
  return env;
}

/** What `ffmpeg -hide_banner <flag>` writes, run from the folder of the package with nothing else on PATH. */
function ffmpegSays(ffmpeg, flag) {
  const result = spawnSync(ffmpeg, ['-hide_banner', flag], { encoding: 'utf8', env: cleanEnvironment(), cwd: path.dirname(ffmpeg), timeout: 60_000 });
  if (result.error) throw new Error(`${ffmpeg} ${flag} could not be run: ${result.error.message}`);
  if (result.status !== 0) throw new Error(`${ffmpeg} ${flag} ended with ${result.status ?? result.signal} (0xc0000135 is a library that is not found):\n${result.stderr}`);
  return `${result.stdout}${result.stderr}`;
}

/** The configuration of an ffmpeg, which must be that of an LGPL build. */
export function lgplConfiguration(ffmpeg) {
  const said = ffmpegSays(ffmpeg, '-buildconf');
  // One option a line, mostly; some lines hold two.
  const options = [...said.matchAll(/(?:^|\s)(--\S+)/g)].map((match) => match[1]);
  if (options.length === 0) throw new Error(`${ffmpeg} -buildconf names no options:\n${said}`);
  const forbidden = options.filter((option) => option === '--enable-gpl' || option === '--enable-nonfree');
  if (forbidden.length > 0) throw new Error(`${ffmpeg} is not an LGPL build: it is configured with ${forbidden.join(' and ')}, and is not to be shipped.`);
  // What the program says of its own license (fftools of a GPL build say the GPL's).
  const license = ffmpegSays(ffmpeg, '-L');
  if (!/GNU Lesser General Public License/.test(license) || /nonfree|unredistributable/i.test(license)) {
    throw new Error(`${ffmpeg} -L does not say that it is under the GNU Lesser General Public License, and it is not to be shipped:\n${license}`);
  }
  return options;
}

/** The notice of FFmpeg that only the build can tell: its version, where its source is, how it was configured. */
function ffmpegNotice(versionLine, options) {
  // n9.0.2-62-gac1c6e003f-20261123: the release tag n9.0.2, 62 commits after it, at commit ac1c6e003f.
  const described = /^ffmpeg version (\S+)/.exec(versionLine)?.[1] ?? 'unknown';
  const revision = /^(n[\d.]+)(?:-(\d+)-g([0-9a-f]+))?/.exec(described);
  const where = revision
    ? revision[3]
      ? `commit \`${revision[3]}\`, ${revision[2]} commits after the tag \`${revision[1]}\` on its release branch: https://github.com/FFmpeg/FFmpeg/commit/${revision[3]} (the same as git://source.ffmpeg.org/ffmpeg.git)`
      : `the tag \`${revision[1]}\`: https://github.com/FFmpeg/FFmpeg/tree/${revision[1]}`
    : 'the revision in the version line above, in https://git.ffmpeg.org/ffmpeg.git';
  // The release branch of BtbN's build: 9.0 of n9.0.2.
  const branch = /^n(\d+\.\d+)/.exec(described)?.[1];
  const extra = options.find((option) => option.startsWith('--extra-version='))?.slice('--extra-version='.length);
  return [
    '## This build of FFmpeg',
    '',
    `\`ffmpeg -version\` of the files in this folder says: \`${versionLine.trim()}\``,
    '',
    `- The source of FFmpeg that it is built from is ${where}.`,
    `- It is the \`win64-lgpl-shared${branch ? `-${branch}` : ''}\` build of BtbN${extra ? ` made on ${extra.slice(0, 4)}-${extra.slice(4, 6)}-${extra.slice(6, 8)}` : ''}: the scripts that`,
    '  built it, and with them the sources and versions of the libraries that its `--enable-lib…` options',
    '  link into the DLLs, are https://github.com/BtbN/FFmpeg-Builds (`scripts.d/`), as they were on that day.',
    '- It is configured (`ffmpeg -hide_banner -buildconf`) with:',
    '',
    '```',
    ...options,
    '```',
    '',
  ].join('\n');
}

/** The files of DXC that go beside the engine, and the least version of them. */
export const DXC_FILES = ['dxcompiler.dll', 'dxil.dll'];
export const DXC_LEAST = [1, 8, 2502, 0];

/** The file version of a PE file (of its VS_FIXEDFILEINFO), as four numbers, or undefined if it has none. */
export function peFileVersion(buffer, file = 'the file') {
  if (buffer.length < 0x40 || buffer.readUInt16LE(0) !== 0x5a4d) throw new Error(`${file} is not a PE file that can be read: no MZ`);
  const at = buffer.indexOf(Buffer.from([0xbd, 0x04, 0xef, 0xfe]));
  if (at < 0 || at + 16 > buffer.length) return undefined;
  const high = buffer.readUInt32LE(at + 8);
  const low = buffer.readUInt32LE(at + 12);
  return [high >>> 16, high & 0xffff, low >>> 16, low & 0xffff];
}

/** Below 0, 0 or above 0, as version `a` is older than, the same as, or newer than `b`. */
export function compareVersions(a, b) {
  for (let index = 0; index < 4; index += 1) {
    if ((a[index] ?? 0) !== (b[index] ?? 0)) return (a[index] ?? 0) - (b[index] ?? 0);
  }
  return 0;
}

/** The folders of the Windows SDKs installed where their DXC may be: Redist\D3D\x64, and Redist\<version>\D3D\x64. */
export function sdkDxcFolders(env = process.env) {
  const roots = [
    env.WindowsSdkDir,
    env['ProgramFiles(x86)'] && path.join(env['ProgramFiles(x86)'], 'Windows Kits', '10'),
    env.ProgramFiles && path.join(env.ProgramFiles, 'Windows Kits', '10'),
    'C:\\Program Files (x86)\\Windows Kits\\10',
  ].filter(Boolean);
  const folders = new Map();
  for (const root of roots) {
    const redist = path.join(root, 'Redist');
    const versions = existsSync(redist) ? readdirSync(redist).map((name) => path.join(redist, name, 'D3D', 'x64')) : [];
    for (const folder of [path.join(redist, 'D3D', 'x64'), ...versions]) folders.set(path.resolve(folder).toLowerCase(), path.resolve(folder));
  }
  return [...folders.values()];
}

/**
 * The DXC of a folder: both files there, of one version, 1.8.2502 or later, and importing nothing
 * that Windows does not have. Answers { folder, version, files } or { folder, why }.
 */
export function dxcIn(folder) {
  const missing = DXC_FILES.find((name) => !existsSync(path.join(folder, name)));
  if (missing) return { folder, why: `there is no ${missing}` };
  const versions = [];
  for (const name of DXC_FILES) {
    const file = path.join(folder, name);
    const buffer = readFileSync(file);
    const version = peFileVersion(buffer, file);
    if (!version) return { folder, why: `${name} says no version` };
    const foreign = peImports(buffer, file).filter((imported) => {
      const lower = imported.toLowerCase();
      return VC_RUNTIME.test(lower) || !(lower.startsWith('api-ms-win-') || WINDOWS_LIBRARIES.has(lower));
    });
    if (foreign.length > 0) return { folder, why: `${name} imports ${foreign.join(', ')}, which Windows does not have` };
    versions.push(version);
  }
  const [compiler, signer] = versions;
  if (compareVersions(compiler, signer) !== 0) return { folder, why: `dxcompiler.dll is ${compiler.join('.')} and dxil.dll ${signer.join('.')}, not one version` };
  if (compareVersions(compiler, DXC_LEAST) < 0) return { folder, why: `they are of version ${compiler.join('.')}, older than ${DXC_LEAST.slice(0, 3).join('.')}` };
  return { folder, version: compiler.join('.'), files: DXC_FILES.map((name) => [name, path.join(folder, name)]) };
}

/**
 * The DXC to bring beside the engine: that of the folder named by --dxc= or COLUMBINA_DXC, else the
 * newest of the Windows SDKs installed; { skipped } with --dxc=none. None that will do ends the packaging.
 */
export function locateDxc({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--dxc='))?.slice('--dxc='.length) ?? (env.COLUMBINA_DXC || undefined);
  if (given?.toLowerCase() === 'none') return { skipped: 'it was asked for none (--dxc=none or COLUMBINA_DXC=none): the engine compiles its shaders with FXC' };
  const looked = (given ? [path.resolve(given)] : sdkDxcFolders(env)).map(dxcIn);
  const usable = looked.filter((one) => !one.why).sort((a, b) => compareVersions(b.version.split('.').map(Number), a.version.split('.').map(Number)));
  if (usable.length > 0) return usable[0];
  const why = looked.map((one) => `${one.folder}: ${one.why}`).join('; ') || 'no Windows SDK was found';
  throw new Error(`There is no DXC of ${DXC_LEAST.slice(0, 3).join('.')} or later (dxcompiler.dll and dxil.dll) to bring beside the engine (${why}). Install the Windows SDK 10.0.26100, whose Redist\\D3D\\x64 has them, or name a folder that holds both with --dxc= or COLUMBINA_DXC; --dxc=none packages the engine without them, and it compiles its shaders with FXC.`);
}

/** The database of Lensfun in a checkout of its repository, and its licence there. */
export const LENSFUN_DB = ['data', 'db'];
export const LENSFUN_LICENCE = ['docs', 'cc-by-sa-3.0.txt'];

/** The commit that a checkout of git is at, where git can tell it of the checkout itself; undefined else. */
export function gitRevision(folder) {
  if (!existsSync(path.join(folder, '.git'))) return undefined;
  const result = spawnSync('git', ['-C', folder, 'rev-parse', 'HEAD'], { encoding: 'utf8', timeout: 30_000, shell: false });
  const said = result.status === 0 ? result.stdout.trim() : '';
  return /^[0-9a-f]{40}$/.test(said) ? said : undefined;
}

/**
 * The database of Lensfun to bring: the XML files of data/db of the checkout of Lensfun that
 * --lensfun= or COLUMBINA_LENSFUN_DB names, with its licence (docs/cc-by-sa-3.0.txt); { skipped }
 * with --lensfun=none. None named, or one without its files, ends the packaging, so that no package
 * loses its lens profiles unnoticed. Answers { folder, db, files, licence, revision }.
 */
export function locateLensfun({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--lensfun='))?.slice('--lensfun='.length) ?? (env.COLUMBINA_LENSFUN_DB || undefined);
  if (given?.toLowerCase() === 'none') {
    return { skipped: 'it was asked for none (--lensfun=none or COLUMBINA_LENSFUN_DB=none): the lens corrections find no profile until the XML files of the database of Lensfun are put in the folder lensfun of the Columbina of the user' };
  }
  if (!given) {
    throw new Error('There is no database of Lensfun named, whose lens profiles the package brings: name a checkout of https://github.com/lensfun/lensfun (the folder that holds data/db and docs/cc-by-sa-3.0.txt) with --lensfun= or COLUMBINA_LENSFUN_DB, or package without it with --lensfun=none.');
  }
  const folder = path.resolve(given);
  const db = path.join(folder, ...LENSFUN_DB);
  const licence = path.join(folder, ...LENSFUN_LICENCE);
  if (!existsSync(db)) throw new Error(`${folder} has no data/db: it is to be a checkout of Lensfun, whose database is the XML files of data/db.`);
  if (!existsSync(licence)) throw new Error(`${folder} has no docs/cc-by-sa-3.0.txt, the licence of the database of Lensfun, which goes with it.`);
  const files = readdirSync(db).filter((name) => /\.xml$/i.test(name)).sort();
  if (files.length === 0) throw new Error(`${db} holds no XML file of the database of Lensfun.`);
  return { folder, db, files, licence, revision: gitRevision(folder) };
}

/**
 * Put the XML files of the database of Lensfun into `<resources>/lensfun`, which the engine reads
 * from beside its own folder, in place of what was there. Answers the names of the files brought.
 */
export async function bundleLensfun({ resources, lensfun }) {
  const folder = path.join(resources, 'lensfun');
  await rm(folder, { recursive: true, force: true });
  if (lensfun.skipped) return [];
  await mkdir(folder, { recursive: true });
  for (const name of lensfun.files) await copyFile(path.join(lensfun.db, name), path.join(folder, name));
  return lensfun.files;
}

/** The files of ONNX Runtime that the package brings, as its official zip for Windows on x64 has them, and its version. */
export const ORT_DLL = 'onnxruntime.dll';
export const ORT_LICENCES = ['LICENSE', 'ThirdPartyNotices.txt'];
export const ORT_VERSION = [1, 32, 0];

/** The machine that a PE file is made for (its IMAGE_FILE_MACHINE: 0x8664 of x64). */
export function peMachine(buffer, file = 'the file') {
  if (buffer.length < 0x40 || buffer.readUInt16LE(0) !== 0x5a4d) throw new Error(`${file} is not a PE file that can be read: no MZ`);
  const pe = buffer.readUInt32LE(0x3c);
  if (pe + 6 > buffer.length || buffer.readUInt32LE(pe) !== 0x4550) throw new Error(`${file} is not a PE file that can be read: no PE signature`);
  return buffer.readUInt16LE(pe + 4);
}

/** The version that the VERSION_NUMBER of the official zip of ONNX Runtime says, as numbers; undefined where it says none. */
function versionNumberIn(folder) {
  const file = path.join(folder, 'VERSION_NUMBER');
  if (!existsSync(file)) return undefined;
  const said = /^(\d+)\.(\d+)\.(\d+)/.exec(readFileSync(file, 'utf8').trim());
  return said ? said.slice(1, 4).map(Number) : undefined;
}

/**
 * The ONNX Runtime of a folder: onnxruntime.dll made for x64, of ORT_VERSION (the VERSION_NUMBER
 * beside it, else the major and the minor version of its file version), the build for the processor
 * (it imports no DirectML), with its LICENSE and ThirdPartyNotices.txt. Answers { folder, version,
 * dll, licences, needs } or { folder, why }; `needs` are the libraries that it imports and Windows does
 * not bring (the C runtime of Microsoft, which the official build is linked with), which the notices say.
 */
export function ortIn(folder) {
  const missing = [ORT_DLL, ...ORT_LICENCES].find((name) => !existsSync(path.join(folder, name)));
  if (missing) return { folder, why: `there is no ${missing}` };
  const dll = path.join(folder, ORT_DLL);
  const buffer = readFileSync(dll);
  let machine;
  let imports;
  try {
    machine = peMachine(buffer, dll);
    imports = peImports(buffer, dll);
  } catch (error) {
    return { folder, why: error.message };
  }
  if (machine !== 0x8664) return { folder, why: `onnxruntime.dll is made for the machine 0x${machine.toString(16)}, and not for x64` };
  // The file version of Microsoft's builds says the major and the minor version, and the date of
  // the build in its other two parts (the onnxruntime.dll of 1.17 that Windows brings says
  // 1.17.2609.1409): the whole version is that of the VERSION_NUMBER of the zip, where it is beside it.
  const file = peFileVersion(buffer, dll)?.slice(0, 2);
  const said = versionNumberIn(folder) ?? file;
  if (!said) return { folder, why: 'onnxruntime.dll says no version, and no VERSION_NUMBER is beside it' };
  if (compareVersions(said, ORT_VERSION.slice(0, said.length)) !== 0) {
    return { folder, why: `it is ONNX Runtime ${said.join('.')}, and the package brings ${ORT_VERSION.join('.')}` };
  }
  if (file && compareVersions(file, said.slice(0, 2)) !== 0) {
    return { folder, why: `onnxruntime.dll is of ONNX Runtime ${file.join('.')}, and the VERSION_NUMBER beside it says ${said.join('.')}` };
  }
  if (imports.some((name) => name.toLowerCase() === 'directml.dll')) {
    return { folder, why: 'onnxruntime.dll imports DirectML.dll: it is the build for DirectML, which is downloaded when the graphics card is chosen, and the package brings the build for the processor' };
  }
  const needs = imports.filter((name) => {
    const lower = name.toLowerCase();
    return !(lower.startsWith('api-ms-win-') || WINDOWS_LIBRARIES.has(lower));
  });
  return { folder, version: ORT_VERSION.join('.'), dll, licences: ORT_LICENCES.map((name) => [name, path.join(folder, name)]), needs };
}

/**
 * The ONNX Runtime to bring beside the engine: that of the folder (or of the onnxruntime.dll) that
 * --ort= or COLUMBINA_ORT names; { skipped } with --ort=none. None named, or one that will not do,
 * ends the packaging, so that no package loses the models unnoticed.
 */
export function locateOrt({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--ort='))?.slice('--ort='.length) ?? (env.COLUMBINA_ORT || undefined);
  if (given?.toLowerCase() === 'none') {
    return { skipped: 'it was asked for none (--ort=none or COLUMBINA_ORT=none): the models of the Photo page do not run until ONNX Runtime is put beside the engine' };
  }
  const version = ORT_VERSION.join('.');
  if (!given) {
    throw new Error(`There is no ONNX Runtime named to bring beside the engine: name the folder that holds onnxruntime.dll, LICENSE and ThirdPartyNotices.txt of ONNX Runtime ${version} for the processor (the lib/ and the root of onnxruntime-win-x64-${version}.zip of its release, or runtimes/win-x64/native/ and the root of its NuGet package Microsoft.ML.OnnxRuntime ${version}, laid flat) with --ort= or COLUMBINA_ORT, or package without it with --ort=none.`);
  }
  const named = path.resolve(given);
  // A development names the DLL itself, as the engine takes COLUMBINA_ORT: its folder is meant.
  const folder = /\.dll$/i.test(named) ? path.dirname(named) : named;
  const found = ortIn(folder);
  if (found.why) {
    throw new Error(`The ONNX Runtime of ${folder} will not do: ${found.why}. Name a folder that holds onnxruntime.dll, LICENSE and ThirdPartyNotices.txt of ONNX Runtime ${version} for the processor with --ort= or COLUMBINA_ORT, or package without it with --ort=none.`);
  }
  return found;
}

/**
 * Where the engine and the FFmpeg to bring with it are, checked before anything is packaged: both
 * are there, and the FFmpeg is an LGPL build. Answers them, or why no engine is brought.
 */
export function locateEngine({ desktop, args = process.argv.slice(2), platform = process.platform }) {
  const layout = LAYOUT[platform];
  if (!layout) throw new Error(`There is no layout of the engine for ${platform}.`);
  if (layout.todo) {
    const why = platform === 'darwin'
      ? 'the engine of macOS is built against the ffmpeg of Homebrew, a GPL build, which is not shipped; it needs an LGPL build of FFmpeg 9.0 for macOS first (see electron/engine-bundle.mjs). The view of the studio is not supported on macOS yet.'
      : `packages of ${layout.todo} bring no engine yet.`;
    return { skipped: why };
  }
  const repository = path.resolve(desktop, '..');
  const build = path.resolve(named(args, '--engine-build', 'COLUMBINA_ENGINE_BUILD') ?? path.join(repository, 'engine', 'target', 'release'));
  const ffmpegRoot = named(args, '--ffmpeg', 'COLUMBINA_FFMPEG_LGPL') ?? process.env.FFMPEG_DIR;
  const engine = path.join(build, layout.engine);
  if (!existsSync(engine)) {
    throw new Error(`There is no engine at ${engine}. Build it (cargo build --release --locked --package columbina-server --bin columbina-engine in engine/), or name its folder with --engine-build= or COLUMBINA_ENGINE_BUILD.`);
  }
  if (!ffmpegRoot) {
    throw new Error('There is no FFmpeg to bring with the engine: name the LGPL shared build of FFmpeg 9.0 that it is built with by --ffmpeg=, COLUMBINA_FFMPEG_LGPL or FFMPEG_DIR.');
  }
  const root = path.resolve(ffmpegRoot);
  const ffmpegBin = path.join(root, layout.libraries);
  const ffmpeg = path.join(ffmpegBin, layout.ffmpeg);
  const ffmpegLicense = path.join(root, 'LICENSE.txt');
  for (const file of [ffmpeg, ffmpegLicense]) {
    if (!existsSync(file)) throw new Error(`The FFmpeg of ${root} has no ${path.relative(root, file)}: it is to be an LGPL shared build of BtbN.`);
  }
  // Not even copied if it is not an LGPL build: the program, and each of its libraries.
  lgplConfiguration(ffmpeg);
  const libraries = readdirSync(ffmpegBin).filter((name) => FFMPEG_LIBRARY.test(name));
  if (libraries.length === 0) throw new Error(`${ffmpegBin} has no libraries of FFmpeg: it is to be a shared build.`);
  for (const name of libraries) libraryLicense(path.join(ffmpegBin, name));
  // Nor is an engine that needs a VC runtime, or the C runtime of Windows, which it is to have in itself.
  const runtime = runtimeImports(engine);
  if (runtime.length > 0) {
    throw new Error(`${engine} imports ${runtime.join(', ')}: it is to be linked with the C runtime statically (engine/.cargo/config.toml: target-feature=+crt-static); a RUSTFLAGS in the environment takes the place of that file.`);
  }
  // Microsoft's compiler of shaders, beside it.
  const dxc = locateDxc({ args });
  // The OpenColorIO linked into it, of the version that its notices are of.
  const ocio = locateOcio({ args });
  // The LibRaw compiled into it, of the version that its notices are of.
  const libraw = locateLibraw({ args });
  // The database of Lensfun that its lens corrections read, and the ONNX Runtime that its models run with.
  const lensfun = locateLensfun({ args });
  const ort = locateOrt({ args });
  return { platform, layout, repository, engine, ffmpegBin, ffmpeg, ffmpegLicense, dxc, ocio, libraw, lensfun, ort };
}

/** What the notices of `folder` say of the database of Lensfun brought (its licence copied there), or that none is. */
async function lensfunNotice(lensfun, folder) {
  if (lensfun.skipped) {
    return 'The package brings no database of Lensfun. The lens corrections find their profiles in the XML files of that database that are put in the folder `lensfun` of the Columbina of the user (`~/.columbina/lensfun`).\n';
  }
  return writeLensfunNotices({ out: folder, licence: lensfun.licence, files: lensfun.files, revision: lensfun.revision });
}

/** What the notices of `folder` say of the ONNX Runtime brought (its licences copied there), or that none is. */
async function ortNotice(ort, folder) {
  if (ort.skipped) {
    return 'The package brings no ONNX Runtime: the models of the Photo page do not run until `onnxruntime/onnxruntime.dll` of ONNX Runtime is put beside the engine.\n';
  }
  return writeOrtNotices({ out: folder, ort });
}

/** What the notices say of the DXC brought, or of none. */
function dxcNotice(dxc) {
  if (dxc.skipped) return '';
  return [
    '## This build of the DirectX Shader Compiler',
    '',
    `\`dxcompiler.dll\` and \`dxil.dll\` of this folder are of version ${dxc.version} (their file version).`,
    '',
  ].join('\n');
}

/**
 * Put the engine, its libraries, the ffmpeg of its proxies and their notices into
 * `<resources>/engine`, as locateEngine() found them. Answers what was brought.
 */
export async function bundleEngine({ resources, desktop, located }) {
  if (located.skipped) {
    console.warn(`The package has no engine of the studio: ${located.skipped}`);
    return located;
  }
  const { platform, layout, repository, engine, ffmpegBin, ffmpeg, ffmpegLicense, dxc, lensfun, ort } = located;
  const { brought, ofWindows } = await windowsLibraries([engine, ffmpeg], ffmpegBin);
  const folder = path.join(resources, 'engine');
  await rm(folder, { recursive: true, force: true });
  await mkdir(folder, { recursive: true });
  // ONNX Runtime, which the engine loads from onnxruntime/ beside itself, and imports nowhere.
  const ortFile = `onnxruntime/${ORT_DLL}`;
  const files = [
    [layout.engine, engine], [layout.ffmpeg, ffmpeg], ...[...brought.values()].map((from) => [path.basename(from), from]),
    ...(dxc.skipped ? [] : dxc.files),
    ...(ort.skipped ? [] : [[ortFile, ort.dll]]),
  ];
  if (!ort.skipped) await mkdir(path.join(folder, 'onnxruntime'), { recursive: true });
  for (const [name, from] of files) await copyFile(from, path.join(folder, name));
  if (dxc.skipped) {
    console.warn(`The package has no DXC beside the engine: ${dxc.skipped}.`);
  } else {
    // As copied: still of the version that was checked.
    const copied = dxcIn(folder);
    if (copied.why || copied.version !== dxc.version) throw new Error(`The DXC copied beside the engine is not as it was checked: ${copied.why ?? copied.version}.`);
    console.log(`DXC ${dxc.version} of ${dxc.folder} is beside the engine.`);
  }
  if (ort.skipped) {
    console.warn(`The package has no ONNX Runtime beside the engine: ${ort.skipped}.`);
  } else {
    // As copied: still of the version that was checked (its major and minor version: see ortIn).
    const copied = peFileVersion(await readFile(path.join(folder, ortFile)), ortFile);
    if (copied && compareVersions(copied.slice(0, 2), ORT_VERSION.slice(0, 2)) !== 0) throw new Error(`The ONNX Runtime copied beside the engine is not as it was checked: it says ${copied.join('.')}.`);
    if (ort.needs.length > 0) console.warn(`onnxruntime.dll also loads ${ort.needs.join(', ')}, which Windows does not bring by itself and the package does not bring: the notices say so.`);
    console.log(`ONNX Runtime ${ort.version} of ${ort.folder} is beside the engine, in onnxruntime/.`);
  }
  // The database of Lensfun, beside the engine's folder, where the engine looks for it.
  const lenses = await bundleLensfun({ resources, lensfun });
  if (lensfun.skipped) console.warn(`The package has no database of Lensfun: ${lensfun.skipped}.`);
  else console.log(`${lenses.length} files of the database of Lensfun of ${lensfun.folder} are in ${path.join(resources, 'lensfun')}.`);

  // The ffmpeg of the package, run with nothing but Windows on PATH: it must start with the
  // libraries beside it, and be of the LGPL.
  const bundledFfmpeg = path.join(folder, layout.ffmpeg);
  const options = lgplConfiguration(bundledFfmpeg);
  const versionLine = ffmpegSays(bundledFfmpeg, '-version').split(/\r?\n/)[0];

  // The notices: the one of the repository, then what only this build can tell.
  const licenses = path.join(folder, 'licenses');
  await mkdir(path.join(licenses, 'FFmpeg'), { recursive: true });
  await copyFile(ffmpegLicense, path.join(licenses, 'FFmpeg', 'LICENSE.txt'));
  await copyFile(path.join(desktop, 'licenses', 'GPL-3.0.txt'), path.join(licenses, 'FFmpeg', 'GPL-3.0.txt'));
  const withoutComments = async (file) => (await readFile(path.join(desktop, file), 'utf8')).replace(/<!--[\s\S]*?-->\s*/g, '');
  let dxcTerms = '';
  if (!dxc.skipped) {
    await mkdir(path.join(licenses, 'DirectXShaderCompiler'), { recursive: true });
    await copyFile(path.join(desktop, 'licenses', 'DirectXShaderCompiler-THIRD-PARTY-NOTICES.txt'), path.join(licenses, 'DirectXShaderCompiler', 'THIRD-PARTY-NOTICES.txt'));
    dxcTerms = `${(await withoutComments('THIRD_PARTY_DXC.md')).trimEnd()}\n`;
  }
  const ocioList = await writeOcioNotices({ out: folder });
  const librawList = await writeLibrawNotices({ out: folder, from: located.libraw.folder });
  const lensfunList = await lensfunNotice(lensfun, folder);
  const ortList = await ortNotice(ort, folder);
  const vendoredList = await writeVendoredNotices({ out: folder });
  const crates = await rustCrates({ engine: path.join(repository, 'engine'), target: hostTarget(platform) });
  const crateList = await writeCrateNotices({ crates, out: folder });
  // What is written for those who keep the repository (in <!-- -->) is not shipped.
  const notice = await withoutComments('THIRD_PARTY_ENGINE.md');
  await writeFile(path.join(folder, 'THIRD_PARTY_ENGINE.md'), [
    notice.trimEnd(), '',
    ffmpegNotice(versionLine, options),
    ...(dxcTerms ? [dxcTerms, dxcNotice(dxc)] : []),
    '## OpenColorIO and the libraries linked with it', '',
    ocioList,
    '## The source of LibRaw', '',
    librawList,
    '## The database of Lensfun', '',
    lensfunList,
    '## This build of ONNX Runtime', '',
    ortList,
    '## Libraries compiled into the engine from their sources', '',
    vendoredList,
    '## The files of this folder', '',
    ...files.map(([name]) => `- \`${name}\``).sort(),
    '', `They load besides, from Windows itself: ${[...ofWindows].sort().join(', ')}.`, '',
    '## Rust crates in the engine', '',
    crateList,
  ].join('\n'));

  const size = (await Promise.all(files.map(([name]) => stat(path.join(folder, name))))).reduce((sum, one) => sum + one.size, 0);
  console.log(`The engine is in ${folder}: ${files.map(([name]) => name).sort().join(', ')} (${Math.round(size / 1024 / 1024)} MB), and the notices of FFmpeg, of OpenColorIO ${located.ocio.version}, of LibRaw ${located.libraw.version} and of ${crates.length} crates.`);
  return {
    folder, files: files.map(([name]) => name).sort(), libraries: [...brought.keys()].sort(), ofWindows: [...ofWindows].sort(), versionLine,
    crates: crates.length, dxc: dxc.skipped ? null : dxc.version, ocio: located.ocio.version, libraw: located.libraw.version,
    lensfun: lenses.length, ort: ort.skipped ? null : ort.version,
  };
}
