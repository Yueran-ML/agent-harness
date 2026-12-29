// The engine of the studio in the package: `resources/engine` gets the engine, the libraries of
// FFmpeg (an LGPL shared build) that it and the ffmpeg of its proxies load, that ffmpeg, and the
// notices and licenses of all of them. electron/package.mjs runs it once the application is packaged.
//
// Where they are taken from, each named by an argument of package.mjs or else by a variable:
//   --engine-build=<dir>  CLAVILUX_ENGINE_BUILD  the build of engine/, by default engine/target/release
//   --ffmpeg=<dir>        CLAVILUX_FFMPEG_LGPL   Columbina's LGPL shared build of FFmpeg 9.0.3, by
//                                                 default FFMPEG_DIR: on Windows the folder
//                                                 columbina-ffmpeg-<version>-<build> that
//                                                 .github/scripts/ffmpeg-lgpl-windows.sh writes (the
//                                                 zip of the release ffmpeg-build-<build>, unpacked),
//                                                 on macOS the prefix of
//                                                 .github/scripts/ffmpeg-lgpl-macos.sh
//   --dxc=<dir>           CLAVILUX_DXC           a folder with dxcompiler.dll and dxil.dll, by default
//                                                 Redist\D3D\x64 of the Windows SDK; `none` for none
//                                                 (Windows only: macOS has no Direct3D)
//   --ocio=<dir>          OCIO_DIR                the OpenColorIO that the engine is built with (its
//                                                 OCIO_DIR), checked to be of the version of its notices
//   --libraw=<dir>        LIBRAW_DIR              the source of LibRaw that the engine is compiled with
//                                                 (its LIBRAW_DIR), checked to be of the version of its
//                                                 notices, whose LICENSE.CDDL and COPYRIGHT are shipped
//   --lensfun=<dir>       CLAVILUX_LENSFUN_DB    a checkout of Lensfun (the folder that holds data/db and
//                                                 docs/cc-by-sa-3.0.txt); `none` for none
//   --ort=<dir>           CLAVILUX_ORT           onnxruntime.dll, LICENSE and ThirdPartyNotices.txt of
//                                                 ONNX Runtime 1.32.0 for the processor, win-x64 (the lib/
//                                                 and the root of its official zip, or runtimes/win-x64/native/
//                                                 and the root of its NuGet package Microsoft.ML.OnnxRuntime,
//                                                 laid flat); on macOS the root of its official
//                                                 onnxruntime-osx-arm64-1.32.0.tgz (libonnxruntime.dylib in
//                                                 its lib/), or the three laid flat (runtimes/osx-arm64/
//                                                 native/ and the root of the NuGet package); `none` for none.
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
// The DLL is never kept in git. On macOS the package brings libonnxruntime.dylib of Microsoft's build
// for Apple silicon (onnxruntime-osx-arm64-1.32.0.tgz), which runs the graphics card too with CoreML:
// nothing is downloaded for the card there. It goes into onnxruntime/ as the files of FFmpeg go beside
// the engine: its install name made @loader_path/libonnxruntime.dylib, no search path of the machine
// that built it kept, signed again ad hoc, and checked to load nothing but macOS itself (placeMacOrt).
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
// Which libraries, on Windows: those that the engine and ffmpeg.exe import (the import tables of
// their PE files, read here, delay-loaded ones too), and what those import in turn, as long as it
// is a file of the FFmpeg build. Everything else they import must be a library that every Windows
// 10 and 11 has (WINDOWS_LIBRARIES, and the api-ms-win-* sets). The engine is linked with the C
// runtime statically (engine/.cargo/config.toml): an engine that imports a VC runtime is refused.
//
// Which license: every library of FFmpeg says its own in a string that configure builds into it,
// `libavcodec license: LGPL version 2.1 or later`; a library without one, or with any other license
// (`LGPL version 3 …`, `GPL version …`, `nonfree and unredistributable`) is refused, and so is an
// ffmpeg whose `-buildconf` has --enable-gpl, --enable-nonfree, --enable-version3 (or the options of
// CUDA that are not free, --enable-cuda-nvcc and --enable-libnpp), any --enable-lib… but those of the
// libraries whose notices the package brings (FFMPEG_LIBRARIES of scripts/engine-notices.mjs), or
// whose `-L` is not the LGPL's. The license files of FFmpeg and of each of those libraries are in
// share/licenses/<name>/ of the build, both systems alike, and go into licenses/FFmpeg/<name>/;
// one missing ends the packaging.
//
// Which build, on Windows: the one that .github/scripts/ffmpeg-lgpl-windows.sh makes from the pins of
// .github/scripts/ffmpeg-pins.sh, and no other. Its MANIFEST.sha256 names every file of the folder
// with its SHA-256, and each is checked against it, so that nothing was added, left out or changed
// since it was built; its BUILD.txt says that it is that build (FFMPEG_WINDOWS_NAME); its NOTICES.txt,
// BUILD.txt and changes.diff go into licenses/FFmpeg/ with the license files. The ffmpeg and ffprobe
// of the build go beside the engine: ffmpeg makes the proxies, and the agent runs both.
//
// macOS. The package of macOS on Apple silicon brings the engine in Clavilux.app/Contents/
// Resources/engine, with the LGPL shared build of FFmpeg 9.0 that it is built against: the ffmpeg
// of Homebrew is configured with --enable-gpl, so .github/scripts/ffmpeg-lgpl-macos.sh builds it from the source of its release, linking nothing
// but macOS and the libraries of others that it builds statically into those of FFmpeg, as the
// LGPL build of Windows has them (dav1d, SVT-AV1, Opus and LAME: FFMPEG_LIBRARIES of darwin, whose
// license files it puts into share/licenses/<name>/ and the packaging into licenses/FFmpeg/<name>/).
// The folder holds `clavilux-engine`, `ffmpeg`, `ffprobe`, and libavcodec.63.dylib,
// libavformat.63.dylib, libavutil.61.dylib, libswscale.10.dylib and libswresample.7.dylib (with
// libavfilter.12.dylib and libavdevice.63.dylib for ffmpeg and ffprobe): those that the engine,
// ffmpeg and ffprobe load (the load commands of their Mach-O files, read here) and what those load in turn, each
// the library of the FFmpeg build that has the install name that it is loaded by. Everything else
// that they load must be of macOS itself, in /usr/lib or /System/Library/Frameworks, which the
// system keeps sealed. Every file is to be made for Apple silicon and to run on macOS 12, as the
// application does (MACOS_LEAST). Once copied, each library gets the install name
// @loader_path/<name>, each file loads the libraries by those names and keeps no search path of
// the machine that built it (install_name_tool), so that they are found beside whatever loads
// them wherever the application lies, which `otool -L` then checks. A file that was changed is
// signed again, ad hoc, since Apple silicon runs nothing that is not signed; package.mjs signs
// them all with the application. The studio opens on macOS, its view hosted by the module of
// build/view-host, and the agent edits video with the same engine. DXC is a compiler of Direct3D
// and is not brought. ONNX Runtime is, as said above.
//
// On Linux (no package is made yet) the same names end in .so.<major>, found with `readelf -d`,
// with an RPATH of $ORIGIN.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { chmod, copyFile, mkdir, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import { existsSync, readdirSync, readFileSync, realpathSync } from 'node:fs';
import path from 'node:path';
import {
  FFMPEG_PINS, FFMPEG_FORBIDDEN, FFMPEG_MACOS_SCRIPT, FFMPEG_OWN_LICENSES, FFMPEG_VERSION, FFMPEG_WINDOWS_NAME, FFMPEG_WINDOWS_RECORDS, FFMPEG_WINDOWS_RUNTIME, FFMPEG_WINDOWS_SCRIPT,
  ffmpegBuildNotice, ffmpegLibOptions, ffmpegLibraries, hostTarget, locateLibraw, locateOcio, rustCrates, shippedText, writeCrateNotices,
  writeLensfunNotices, writeLibrawNotices, writeOcioNotices, writeOrtNotices, writeVendoredNotices,
} from '../scripts/engine-notices.mjs';

/**
 * The files of the engine's folder on each system, as far as they are known: the engine, the
 * ffmpeg of its proxies and the ffprobe beside it (which the agent runs with that ffmpeg), which are
 * in the folder `programs` of the FFmpeg build, and whose libraries are in its folder `libraries`.
 */
export const LAYOUT = {
  win32: { engine: 'clavilux-engine.exe', ffmpeg: 'ffmpeg.exe', ffprobe: 'ffprobe.exe', programs: 'bin', libraries: 'bin' },
  darwin: { engine: 'clavilux-engine', ffmpeg: 'ffmpeg', ffprobe: 'ffprobe', programs: 'bin', libraries: 'lib' },
  linux: { engine: 'clavilux-engine', ffmpeg: 'ffmpeg', ffprobe: 'ffprobe', programs: 'bin', libraries: 'lib', todo: 'Linux' },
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

/**
 * The libraries of FFmpeg, each of which says its license: libavcodec of avcodec-63.dll on Windows,
 * and of libavcodec.63.dylib on macOS (the name that the others load it by).
 */
const FFMPEG_NAMES = 'avcodec|avformat|avutil|avfilter|avdevice|swscale|swresample|postproc';
const FFMPEG_LIBRARY = new RegExp(`^(?:(${FFMPEG_NAMES})-\\d+\\.dll|lib(${FFMPEG_NAMES})\\.\\d+\\.dylib)$`, 'i');
const LGPL = new Set(['LGPL version 2.1 or later']);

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
  const named = FFMPEG_LIBRARY.exec(path.basename(file));
  const library = `lib${(named?.[1] ?? named?.[2])?.toLowerCase() ?? '?'}`;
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
 * it is copied from; and what they import of Windows itself. What is not found, or not allowed,
 * ends the packaging.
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
  return { brought, ofSystem: ofWindows };
}

/** The libraries of the C runtime that a program imports, which the engine of the package may not. */
export function runtimeImports(file) {
  return peImports(readFileSync(file), file).filter((name) => VC_RUNTIME.test(name.toLowerCase()) || /^api-ms-win-crt-/i.test(name));
}

/**
 * The environment of a program of the package as a user without any toolchain has it: the system,
 * and nothing else, on PATH. On macOS nothing tells the loader to look anywhere else (no DYLD_*).
 */
export function cleanEnvironment(platform = process.platform) {
  const env = {};
  if (platform !== 'win32') {
    for (const name of ['HOME', 'USER', 'LOGNAME', 'SHELL', 'TMPDIR', 'LANG']) {
      if (process.env[name] !== undefined) env[name] = process.env[name];
    }
    env.PATH = '/usr/bin:/bin:/usr/sbin:/sbin';
    return env;
  }
  const root = process.env.SystemRoot ?? 'C:\\Windows';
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
  if (result.status !== 0) {
    const missing = process.platform === 'win32' ? ' (0xc0000135 is a library that is not found)' : '';
    throw new Error(`${ffmpeg} ${flag} ended with ${result.status ?? result.signal}${missing}:\n${result.stderr}`);
  }
  return `${result.stdout}${result.stderr}`;
}

/** The oldest macOS that the application runs on (that of its Electron), and so every file of the engine's folder. */
export const MACOS_LEAST = [12, 0];

/** The libraries of macOS itself, in the part of the system that it keeps sealed: /usr/lib, and its frameworks. */
const MACOS_LIBRARY = /^\/(?:usr\/lib|System\/Library\/Frameworks)\//;

/** How a file of the engine's folder on macOS names another: by the folder of the file that loads it. */
export const LOADER_PATH = '@loader_path';

/** The processor of Apple silicon (CPU_TYPE_ARM64), and the load commands of a Mach-O file that are read here. */
const ARM64 = 0x0100000c;
const LC_ID_DYLIB = 0xd;
// LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB, LC_LAZY_LOAD_DYLIB, LC_LOAD_UPWARD_DYLIB.
const LC_LOADS = new Set([0xc, 0x80000018, 0x8000001f, 0x20, 0x80000023]);
const LC_RPATH = 0x8000001c;
const LC_BUILD_VERSION = 0x32;
const LC_VERSION_MIN_MACOSX = 0x24;
const PLATFORM_MACOS = 1;

/**
 * What a Mach-O file says of itself: the processor that it is made for, its own install name (that
 * of a library, LC_ID_DYLIB) and the version that it gives itself there (`idVersion`, its current
 * version, as `otool -L` shows it), the libraries that it loads (weak, re-exported, lazy and upward ones
 * too), its search paths (LC_RPATH), and the oldest macOS that it runs on. Of a universal file, the
 * part for Apple silicon is read.
 */
export function machO(buffer, file = 'the file') {
  const bad = (why) => new Error(`${file} is not a Mach-O file that can be read: ${why}`);
  if (buffer.length < 32) throw bad('it is too short');
  let start = 0;
  if (buffer.readUInt32BE(0) === 0xcafebabe) {
    const parts = Math.min(buffer.readUInt32BE(4), Math.floor((buffer.length - 8) / 20));
    const part = Array.from({ length: parts }, (_, index) => 8 + index * 20).find((at) => buffer.readUInt32BE(at) === ARM64);
    if (part === undefined) throw bad('it is universal, and has no part for Apple silicon');
    start = buffer.readUInt32BE(part + 8);
  }
  if (start + 32 > buffer.length || buffer.readUInt32LE(start) !== 0xfeedfacf) throw bad('it has no header of a 64-bit Mach-O file');
  const said = { cpu: buffer.readUInt32LE(start + 4), id: undefined, idVersion: undefined, loads: [], rpaths: [], minos: undefined };
  const version = (value) => [value >>> 16, (value >>> 8) & 0xff, value & 0xff];
  let at = start + 32;
  for (let left = buffer.readUInt32LE(start + 16); left > 0; left -= 1) {
    if (at + 8 > buffer.length) throw bad('its load commands run past its end');
    const command = buffer.readUInt32LE(at);
    const size = buffer.readUInt32LE(at + 4);
    if (size < 8 || at + size > buffer.length) throw bad(`it has a load command of ${size} bytes`);
    // A name in the command: where it starts, counted from the start of the command, up to a NUL.
    const name = () => {
      const from = at + buffer.readUInt32LE(at + 8);
      const end = buffer.indexOf(0, from);
      return buffer.toString('utf8', from, end < 0 || end > at + size ? at + size : end);
    };
    if (command === LC_ID_DYLIB) {
      said.id = name();
      // struct dylib: the offset of the name, a timestamp, the current version, the compatibility version.
      if (size >= 24) said.idVersion = version(buffer.readUInt32LE(at + 16));
    }
    else if (LC_LOADS.has(command)) said.loads.push(name());
    else if (command === LC_RPATH) said.rpaths.push(name());
    else if (command === LC_BUILD_VERSION && buffer.readUInt32LE(at + 8) === PLATFORM_MACOS) said.minos = version(buffer.readUInt32LE(at + 12));
    else if (command === LC_VERSION_MIN_MACOSX) said.minos = version(buffer.readUInt32LE(at + 8));
    at += size;
  }
  return said;
}

/** Why a Mach-O file named `name`, as machO() read it, will not do in the package of macOS; undefined where it will. */
export function macUnfit(said, name) {
  if (said.cpu !== ARM64) return `${name} is made for the processor 0x${said.cpu.toString(16)}, and the package is for Apple silicon (arm64)`;
  if (!said.minos) return `${name} does not say which macOS it runs on`;
  if (compareVersions(said.minos, MACOS_LEAST) > 0) {
    return `${name} is built for macOS ${said.minos.join('.')} and later, and the application runs on macOS ${MACOS_LEAST.join('.')}: build it with MACOSX_DEPLOYMENT_TARGET=${MACOS_LEAST.join('.')}`;
  }
  return undefined;
}

/**
 * The libraries to bring beside the engine and ffmpeg on macOS: name (the last part of the install
 * name that they are loaded by) to the file of the FFmpeg build that is copied; and what they load
 * of macOS itself. Each is the library of the build that has the install name that it is loaded by,
 * and is of the LGPL. What is not found or not allowed, or is made for another processor or a later
 * macOS, ends the packaging.
 */
export function macLibraries(programs, ffmpegLib) {
  const inBuild = new Map();
  for (const name of readdirSync(ffmpegLib).filter((one) => FFMPEG_LIBRARY.test(one))) {
    const file = path.join(ffmpegLib, name);
    inBuild.set(name, { file, id: machO(readFileSync(file), file).id });
  }
  const brought = new Map();
  const ofMacos = new Set();
  const waiting = [...programs];
  while (waiting.length > 0) {
    const file = waiting.pop();
    const said = machO(readFileSync(file), file);
    const unfit = macUnfit(said, path.basename(file));
    if (unfit) throw new Error(`${unfit}.`);
    for (const loaded of said.loads) {
      if (MACOS_LIBRARY.test(loaded)) {
        ofMacos.add(loaded);
        continue;
      }
      const name = path.posix.basename(loaded);
      const library = inBuild.get(name);
      if (!library) {
        throw new Error(`${path.basename(file)} loads ${loaded}, which is neither a library of the FFmpeg of ${ffmpegLib} nor of macOS itself (in /usr/lib or /System/Library/Frameworks). The FFmpeg of the package links nothing else: ${FFMPEG_MACOS_SCRIPT} builds it so.`);
      }
      if (loaded !== library.id) {
        throw new Error(`${path.basename(file)} loads ${loaded}, and the ${name} of ${ffmpegLib} has the install name ${library.id}: the engine is to be built against the FFmpeg that the package brings (its FFMPEG_DIR, or PKG_CONFIG_PATH).`);
      }
      if (brought.has(name)) continue;
      libraryLicense(library.file);
      brought.set(name, library.file);
      waiting.push(library.file);
    }
  }
  return { brought, ofSystem: ofMacos };
}

/**
 * What install_name_tool is to do to a Mach-O file of the engine's folder, named `name`, as machO()
 * read it: a library takes the install name @loader_path/<name>, every library of `beside` (the files
 * of the folder) is loaded by @loader_path/<its name>, and no search path of the machine that built
 * it is kept. Empty where it is so already.
 */
export function relinking(said, name, beside) {
  const args = [];
  if (said.id !== undefined && said.id !== `${LOADER_PATH}/${name}`) args.push('-id', `${LOADER_PATH}/${name}`);
  for (const loaded of said.loads) {
    const library = path.posix.basename(loaded);
    const wanted = `${LOADER_PATH}/${library}`;
    if (!MACOS_LIBRARY.test(loaded) && beside.has(library) && loaded !== wanted) args.push('-change', loaded, wanted);
  }
  for (const rpath of new Set(said.rpaths)) args.push('-delete_rpath', rpath);
  return args;
}

/** Run a tool of the system to its end and answer what it wrote; where it does not end well, the packaging ends. */
function tool(program, args) {
  const result = spawnSync(program, args, { encoding: 'utf8', timeout: 120_000, maxBuffer: 64 * 1024 * 1024 });
  if (result.error) {
    const where = result.error.code === 'ENOENT' ? ' (it comes with the Command Line Tools of Xcode: xcode-select --install)' : '';
    throw new Error(`${program} could not be run: ${result.error.message}${where}`);
  }
  if (result.status !== 0) throw new Error(`${program} ${args.join(' ')} ended with ${result.status ?? result.signal}:\n${result.stderr}`);
  return result.stdout;
}

/**
 * Make the Mach-O files of the engine's folder on macOS (`names`: the engine, ffmpeg and the
 * libraries of FFmpeg) load one another beside themselves, and sign each file that was changed
 * again, ad hoc: Apple silicon runs nothing whose signature does not hold.
 */
export async function relink(folder, names) {
  const beside = new Set(names);
  for (const name of names) {
    const file = path.join(folder, name);
    await chmod(file, 0o755);
    const args = relinking(machO(await readFile(file), file), name, beside);
    if (args.length === 0) continue;
    tool('install_name_tool', [...args, file]);
    tool('codesign', ['--force', '--timestamp=none', '--sign', '-', file]);
  }
}

/**
 * What `otool -L` lists for files of the engine's folder (`listed`, what it wrote of them) that is
 * neither @loader_path/<a file of the folder> (`names`) nor a library of macOS itself.
 */
export function strangers(listed, names) {
  const found = [];
  let file = '?';
  for (const line of listed.split(/\r?\n/)) {
    if (line.trim() === '') continue;
    if (!/^\s/.test(line)) {
      file = path.posix.basename(line.replace(/(?: \(architecture \w+\))?:$/, ''));
      continue;
    }
    const loaded = /^\s+(.+?) \(compatibility version /.exec(line)?.[1] ?? line.trim();
    const beside = loaded.startsWith(`${LOADER_PATH}/`) && names.has(loaded.slice(LOADER_PATH.length + 1));
    if (!beside && !MACOS_LIBRARY.test(loaded)) found.push(`${file} loads ${loaded}`);
  }
  return found;
}

/**
 * Check the Mach-O files of the engine's folder on macOS (`names`) as the package has them: `otool
 * -L` lists nothing but files of the folder, by @loader_path, and macOS itself; each library has the
 * install name @loader_path/<its name>; no file keeps a search path; each is for Apple silicon and
 * macOS 12; and the signature of each holds. Where one is not so, the packaging ends, saying why.
 */
export function checkMacFolder(folder, names) {
  const problems = strangers(tool('otool', ['-L', ...names.map((name) => path.join(folder, name))]), new Set(names));
  for (const name of names) {
    const file = path.join(folder, name);
    const said = machO(readFileSync(file), file);
    const unfit = macUnfit(said, name);
    if (unfit) problems.push(unfit);
    if (said.id !== undefined && said.id !== `${LOADER_PATH}/${name}`) problems.push(`${name} has the install name ${said.id}, not ${LOADER_PATH}/${name}`);
    if (said.rpaths.length > 0) problems.push(`${name} keeps the search paths ${said.rpaths.join(', ')}`);
    const signed = spawnSync('codesign', ['--verify', '--strict', file], { encoding: 'utf8' });
    if (signed.status !== 0) problems.push(`the signature of ${name} does not hold: ${(signed.stderr ?? signed.error?.message ?? '').trim()}`);
  }
  if (problems.length > 0) throw new Error(`The files of ${folder} are not as macOS is to load them: ${problems.join('; ')}.`);
}

/** The script that makes the FFmpeg of a system for the package. */
const ffmpegScript = (platform) => (platform === 'darwin' ? FFMPEG_MACOS_SCRIPT : FFMPEG_WINDOWS_SCRIPT);

/**
 * The license files of the FFmpeg at `root` of a system (win32 or darwin), configured with `options`: it is to enable the
 * libraries of others that FFMPEG_LIBRARIES names for that system by --enable-lib…, and no other, and to have the license
 * files of FFmpeg and of each of those libraries in share/licenses/<name>/, as ffmpeg-lgpl-windows.sh and
 * ffmpeg-lgpl-macos.sh make it. Answers [name, file] of each, or ends the packaging, saying why.
 */
export function ffmpegLicenseFiles(root, options, platform) {
  const script = ffmpegScript(platform);
  const linked = [...new Set(options.filter((option) => option.startsWith('--enable-lib')))].sort();
  const named = ffmpegLibOptions(platform);
  if (linked.join(' ') !== named.join(' ')) {
    throw new Error(`The FFmpeg of ${root} is configured with ${linked.length > 0 ? linked.join(', ') : 'no --enable-lib… option'}, and the notices of the package name the libraries of ${named.join(', ')}, as ${script} builds it: it is not to be shipped.`);
  }
  const files = [
    ...FFMPEG_OWN_LICENSES.map((file) => ['FFmpeg', path.join(root, 'share', 'licenses', 'FFmpeg', file)]),
    ...ffmpegLibraries(platform).flatMap((one) => one.files.map((file) => [one.name, path.join(root, 'share', 'licenses', one.name, file)])),
    ...(platform === 'darwin' ? [] : FFMPEG_WINDOWS_RUNTIME.flatMap((one) => one.files.map((file) => [one.name, path.join(root, 'share', 'licenses', one.name, file)]))),
  ];
  const missing = files.filter(([, file]) => !existsSync(file)).map(([, file]) => path.relative(root, file));
  if (missing.length > 0) {
    throw new Error(`The FFmpeg of ${root} has no ${missing.join(', ')}: ${script} puts the license files of FFmpeg and of the libraries that it links in there, and the package is not made without them.`);
  }
  return files;
}

/** The license files of the FFmpeg of macOS (ffmpegLicenseFiles of darwin). */
export function macCodecLicenses(root, options) {
  return ffmpegLicenseFiles(root, options, 'darwin');
}

/** The SHA-256 of a file, in lowercase hexadecimal. */
function sha256Of(file) {
  return createHash('sha256').update(readFileSync(file)).digest('hex');
}

/** Every file under a folder, by its path in it with forward slashes. */
function filesUnder(root, at = '') {
  return readdirSync(path.join(root, at), { withFileTypes: true }).flatMap((entry) => {
    const inside = at ? `${at}/${entry.name}` : entry.name;
    return entry.isDirectory() ? filesUnder(root, inside) : [inside];
  });
}

/**
 * Check that the FFmpeg of Windows at `root` is Clavilux's build, as ffmpeg-lgpl-windows.sh wrote it: its BUILD.txt says that
 * it is FFMPEG_WINDOWS_NAME, it has its NOTICES.txt and changes.diff, and every file of the folder is one that its MANIFEST.sha256
 * names, with that SHA-256, and none that it names is missing. Answers the first line of BUILD.txt, or ends the packaging.
 */
export function checkWindowsBuild(root) {
  const made = `Columbina's build of FFmpeg ${FFMPEG_VERSION} (${FFMPEG_WINDOWS_NAME}), which ${FFMPEG_WINDOWS_SCRIPT} makes and the release ffmpeg-build-<n> of the repository holds`;
  const missing = FFMPEG_WINDOWS_RECORDS.filter((name) => !existsSync(path.join(root, name)));
  if (missing.length > 0) throw new Error(`The FFmpeg of ${root} has no ${missing.join(', ')}: it is to be ${made}.`);
  const record = readFileSync(path.join(root, 'BUILD.txt'), 'utf8');
  const built = record.split(/\r?\n/)[0];
  const expected = `Columbina's build of FFmpeg ${FFMPEG_VERSION} for Windows on x64: ${FFMPEG_WINDOWS_NAME} `;
  if (!built.startsWith(expected)) throw new Error(`The BUILD.txt of the FFmpeg of ${root} says "${built}", and the package brings ${FFMPEG_WINDOWS_NAME}: it is to be ${made}.`);
  // A build can still pass its own manifest after the repository has changed the pinned codecs.
  const pins = new URL('../../' + FFMPEG_PINS, import.meta.url);
  const digest = sha256Of(pins);
  if (!record.includes(FFMPEG_PINS + ' (SHA-256 ' + digest + ')')) {
    throw new Error('The FFmpeg BUILD.txt does not match ' + FFMPEG_PINS + '. Rebuild the Windows archive.');
  }
  const named = new Map();
  for (const line of readFileSync(path.join(root, 'MANIFEST.sha256'), 'utf8').split(/\r?\n/)) {
    if (line.trim() === '') continue;
    const said = /^([0-9a-f]{64}) {2}(.+)$/.exec(line);
    if (!said) throw new Error(`The MANIFEST.sha256 of the FFmpeg of ${root} has a line that is not "<SHA-256>  <file>": ${line}`);
    named.set(said[2], said[1]);
  }
  const problems = [];
  const present = new Set(filesUnder(root).filter((file) => file !== 'MANIFEST.sha256'));
  for (const [file, sha256] of named) {
    if (!present.has(file)) problems.push(`${file} is missing`);
    else if (sha256Of(path.join(root, file)) !== sha256) problems.push(`${file} is not as it was built`);
  }
  for (const file of present) if (!named.has(file)) problems.push(`${file} is not of the build`);
  if (problems.length > 0) {
    throw new Error(`The FFmpeg of ${root} is not as its MANIFEST.sha256 says, and is not to be shipped: ${problems.slice(0, 8).join('; ')}${problems.length > 8 ? `; and ${problems.length - 8} more` : ''}.`);
  }
  return built;
}

/** The configuration of an ffmpeg, which must be that of an LGPL build. */
export function lgplConfiguration(ffmpeg) {
  const said = ffmpegSays(ffmpeg, '-buildconf');
  // One option a line, mostly; some lines hold two.
  const options = [...said.matchAll(/(?:^|\s)(--\S+)/g)].map((match) => match[1]);
  if (options.length === 0) throw new Error(`${ffmpeg} -buildconf names no options:\n${said}`);
  const forbidden = options.filter((option) => option === '--enable-gpl' || option === '--enable-nonfree' || FFMPEG_FORBIDDEN.includes(option));
  if (forbidden.length > 0) throw new Error(`${ffmpeg} is not an LGPL build of version 2.1 or later: it is configured with ${forbidden.join(' and ')}, and is not to be shipped.`);
  // What the program says of its own license (fftools of a GPL build say the GPL's).
  const license = ffmpegSays(ffmpeg, '-L');
  if (!/GNU Lesser General Public\s+License/.test(license) || /nonfree|unredistributable/i.test(license)) {
    throw new Error(`${ffmpeg} -L does not say that it is under the GNU Lesser General Public License, and it is not to be shipped:\n${license}`);
  }
  return options;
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
 * The DXC to bring beside the engine: that of the folder named by --dxc= or CLAVILUX_DXC, else the
 * newest of the Windows SDKs installed; { skipped } with --dxc=none. None that will do ends the packaging.
 */
export function locateDxc({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--dxc='))?.slice('--dxc='.length) ?? (env.CLAVILUX_DXC || undefined);
  if (given?.toLowerCase() === 'none') return { skipped: 'it was asked for none (--dxc=none or CLAVILUX_DXC=none): the engine compiles its shaders with FXC' };
  const looked = (given ? [path.resolve(given)] : sdkDxcFolders(env)).map(dxcIn);
  const usable = looked.filter((one) => !one.why).sort((a, b) => compareVersions(b.version.split('.').map(Number), a.version.split('.').map(Number)));
  if (usable.length > 0) return usable[0];
  const why = looked.map((one) => `${one.folder}: ${one.why}`).join('; ') || 'no Windows SDK was found';
  throw new Error(`There is no DXC of ${DXC_LEAST.slice(0, 3).join('.')} or later (dxcompiler.dll and dxil.dll) to bring beside the engine (${why}). Install the Windows SDK 10.0.26100, whose Redist\\D3D\\x64 has them, or name a folder that holds both with --dxc= or CLAVILUX_DXC; --dxc=none packages the engine without them, and it compiles its shaders with FXC.`);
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
 * --lensfun= or CLAVILUX_LENSFUN_DB names, with its licence (docs/cc-by-sa-3.0.txt); { skipped }
 * with --lensfun=none. None named, or one without its files, ends the packaging, so that no package
 * loses its lens profiles unnoticed. Answers { folder, db, files, licence, revision }.
 */
export function locateLensfun({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--lensfun='))?.slice('--lensfun='.length) ?? (env.CLAVILUX_LENSFUN_DB || undefined);
  if (given?.toLowerCase() === 'none') {
    return { skipped: 'it was asked for none (--lensfun=none or CLAVILUX_LENSFUN_DB=none): the lens corrections find no profile until the XML files of the database of Lensfun are put in the folder lensfun of the Clavilux of the user' };
  }
  if (!given) {
    throw new Error('There is no database of Lensfun named, whose lens profiles the package brings: name a checkout of https://github.com/lensfun/lensfun (the folder that holds data/db and docs/cc-by-sa-3.0.txt) with --lensfun= or CLAVILUX_LENSFUN_DB, or package without it with --lensfun=none.');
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
 * --ort= or CLAVILUX_ORT names; { skipped } with --ort=none. None named, or one that will not do,
 * ends the packaging, so that no package loses the models unnoticed.
 */
export function locateOrt({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--ort='))?.slice('--ort='.length) ?? (env.CLAVILUX_ORT || undefined);
  if (given?.toLowerCase() === 'none') {
    return { skipped: 'it was asked for none (--ort=none or CLAVILUX_ORT=none): the models of the Photo page do not run until ONNX Runtime is put beside the engine' };
  }
  const version = ORT_VERSION.join('.');
  if (!given) {
    throw new Error(`There is no ONNX Runtime named to bring beside the engine: name the folder that holds onnxruntime.dll, LICENSE and ThirdPartyNotices.txt of ONNX Runtime ${version} for the processor (the lib/ and the root of onnxruntime-win-x64-${version}.zip of its release, or runtimes/win-x64/native/ and the root of its NuGet package Microsoft.ML.OnnxRuntime ${version}, laid flat) with --ort= or CLAVILUX_ORT, or package without it with --ort=none.`);
  }
  const named = path.resolve(given);
  // A development names the DLL itself, as the engine takes CLAVILUX_ORT: its folder is meant.
  const folder = /\.dll$/i.test(named) ? path.dirname(named) : named;
  const found = ortIn(folder);
  if (found.why) {
    throw new Error(`The ONNX Runtime of ${folder} will not do: ${found.why}. Name a folder that holds onnxruntime.dll, LICENSE and ThirdPartyNotices.txt of ONNX Runtime ${version} for the processor with --ort= or CLAVILUX_ORT, or package without it with --ort=none.`);
  }
  return found;
}

/** The library of ONNX Runtime that the engine of macOS loads from onnxruntime/ beside itself (engine/crates/infer). */
export const ORT_MAC_LIBRARY = 'libonnxruntime.dylib';

/** The version in the name of a library of ONNX Runtime of macOS, libonnxruntime.<version>.dylib, as numbers; undefined where it has none. */
function versionInName(name) {
  const said = /^libonnxruntime\.(\d+)\.(\d+)\.(\d+)\.dylib$/.exec(path.posix.basename(name ?? ''));
  return said ? said.slice(1, 4).map(Number) : undefined;
}

/**
 * The ONNX Runtime of a folder for macOS: the root of Microsoft's onnxruntime-osx-arm64-<version>.tgz,
 * whose lib/ holds libonnxruntime.dylib (a link to libonnxruntime.<version>.dylib), or a folder that
 * holds the library and the licences laid flat. The library (the file that the link names) is made
 * for Apple silicon, of ORT_VERSION (the VERSION_NUMBER beside it, else the version in its name or in
 * its install name, else the current version of its LC_ID_DYLIB: the library of the NuGet package
 * Microsoft.ML.OnnxRuntime, runtimes/osx-arm64/native/libonnxruntime.dylib, is named
 * @rpath/libonnxruntime.1.dylib, of the current version 1.32.0), says which macOS it runs on, and loads nothing but macOS itself; its LICENSE and
 * ThirdPartyNotices.txt are there. Answers { folder, version, dll, licences, needs, minos } or
 * { folder, why }: `minos` is the oldest macOS that it runs on, which the notices say where it is later
 * than the application's (the engine then says on an older one that it does not load).
 */
export function ortMacIn(folder) {
  const missing = ORT_LICENCES.find((name) => !existsSync(path.join(folder, name)));
  if (missing) return { folder, why: `there is no ${missing}` };
  const named = [path.join(folder, 'lib', ORT_MAC_LIBRARY), path.join(folder, ORT_MAC_LIBRARY)].find((file) => existsSync(file));
  if (!named) return { folder, why: `there is no ${ORT_MAC_LIBRARY} in it or in its lib/` };
  const dll = realpathSync(named);
  const name = path.basename(dll);
  let said;
  try {
    said = machO(readFileSync(dll), dll);
  } catch (error) {
    return { folder, why: error.message };
  }
  if (said.cpu !== ARM64) return { folder, why: `${name} is made for the processor 0x${said.cpu.toString(16)}, and the package is for Apple silicon (arm64)` };
  const version = versionNumberIn(folder) ?? versionInName(dll) ?? versionInName(said.id) ?? (said.idVersion?.[0] ? said.idVersion : undefined);
  if (!version) return { folder, why: `${name} says no version, and no VERSION_NUMBER is beside it` };
  if (compareVersions(version, ORT_VERSION) !== 0) return { folder, why: `it is ONNX Runtime ${version.join('.')}, and the package brings ${ORT_VERSION.join('.')}` };
  const strange = said.loads.filter((loaded) => !MACOS_LIBRARY.test(loaded));
  if (strange.length > 0) return { folder, why: `${name} loads ${strange.join(', ')}, which ${strange.length === 1 ? 'is' : 'are'} not of macOS itself` };
  if (!said.minos) return { folder, why: `${name} does not say which macOS it runs on` };
  return { folder, version: ORT_VERSION.join('.'), dll, licences: ORT_LICENCES.map((file) => [file, path.join(folder, file)]), needs: [], minos: said.minos };
}

/**
 * The ONNX Runtime to bring beside the engine of macOS: that of the folder (or of the library) that
 * --ort= or CLAVILUX_ORT names; { skipped } with --ort=none. None named, or one that will not do,
 * ends the packaging, as on Windows, so that no package loses the models unnoticed.
 */
export function locateMacOrt({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--ort='))?.slice('--ort='.length) ?? (env.CLAVILUX_ORT || undefined);
  if (given?.toLowerCase() === 'none') {
    return { skipped: `it was asked for none (--ort=none or CLAVILUX_ORT=none): the models of the Photo page do not run until onnxruntime/${ORT_MAC_LIBRARY} of ONNX Runtime is put beside the engine` };
  }
  const version = ORT_VERSION.join('.');
  const what = `the folder of onnxruntime-osx-arm64-${version}.tgz of its release (or one that holds ${ORT_MAC_LIBRARY}, LICENSE and ThirdPartyNotices.txt of ONNX Runtime ${version} laid flat, as runtimes/osx-arm64/native/ and the root of its NuGet package Microsoft.ML.OnnxRuntime have them)`;
  if (!given) {
    throw new Error(`There is no ONNX Runtime named to bring beside the engine: name ${what} with --ort= or CLAVILUX_ORT, or package without it with --ort=none.`);
  }
  const named = path.resolve(given);
  // A development names the library itself, as the engine takes CLAVILUX_ORT: its folder is meant,
  // and the root of the tgz where that folder is its lib/.
  let folder = named;
  if (/\.dylib$/i.test(named)) {
    folder = path.dirname(named);
    if (path.basename(folder) === 'lib' && !existsSync(path.join(folder, ORT_LICENCES[0]))) folder = path.dirname(folder);
  }
  const found = ortMacIn(folder);
  if (found.why) {
    throw new Error(`The ONNX Runtime of ${folder} will not do: ${found.why}. Name ${what} with --ort= or CLAVILUX_ORT, or package without it with --ort=none.`);
  }
  return found;
}

/**
 * Make the library of ONNX Runtime copied beside the engine of macOS (`file`, onnxruntime/<ORT_MAC_LIBRARY>
 * of the engine's folder) one of the package, as the libraries of FFmpeg are made (relinking()): the
 * install name @loader_path/libonnxruntime.dylib, no search path of the machine that built it, signed
 * again ad hoc; then check it so, as `otool -L` lists it, and that its signature holds. Where it is not
 * so, the packaging ends.
 */
export async function placeMacOrt(file) {
  await chmod(file, 0o755);
  // Microsoft's signature is taken off first: codesign refuses to replace it, since its time of
  // signing and its timestamp are minutes apart ("timestamps differ by 181 seconds").
  tool('codesign', ['--remove-signature', file]);
  const args = relinking(machO(await readFile(file), file), ORT_MAC_LIBRARY, new Set([ORT_MAC_LIBRARY]));
  if (args.length > 0) tool('install_name_tool', [...args, file]);
  tool('codesign', ['--force', '--timestamp=none', '--sign', '-', file]);
  const said = machO(await readFile(file), file);
  const problems = strangers(tool('otool', ['-L', file]), new Set([ORT_MAC_LIBRARY]));
  if (said.cpu !== ARM64) problems.push(`it is made for the processor 0x${said.cpu.toString(16)}`);
  if (said.id !== `${LOADER_PATH}/${ORT_MAC_LIBRARY}`) problems.push(`it has the install name ${said.id}, not ${LOADER_PATH}/${ORT_MAC_LIBRARY}`);
  if (said.rpaths.length > 0) problems.push(`it keeps the search paths ${said.rpaths.join(', ')}`);
  const signed = spawnSync('codesign', ['--verify', '--strict', file], { encoding: 'utf8' });
  if (signed.status !== 0) problems.push(`its signature does not hold: ${(signed.stderr ?? signed.error?.message ?? '').trim()}`);
  if (problems.length > 0) throw new Error(`The ONNX Runtime copied beside the engine, ${file}, is not as macOS is to load it: ${problems.join('; ')}.`);
}

/**
 * Where the engine and the FFmpeg to bring with it are, checked before anything is packaged: both
 * are there, and the FFmpeg is an LGPL build. Answers them, or why no engine is brought.
 */
export function locateEngine({ desktop, args = process.argv.slice(2), platform = process.platform }) {
  const layout = LAYOUT[platform];
  if (!layout) throw new Error(`There is no layout of the engine for ${platform}.`);
  if (layout.todo) return { skipped: `packages of ${layout.todo} bring no engine yet.` };
  const repository = path.resolve(desktop, '..');
  const build = path.resolve(named(args, '--engine-build', 'CLAVILUX_ENGINE_BUILD') ?? path.join(repository, 'engine', 'target', 'release'));
  const ffmpegRoot = named(args, '--ffmpeg', 'CLAVILUX_FFMPEG_LGPL') ?? process.env.FFMPEG_DIR;
  const engine = path.join(build, layout.engine);
  if (!existsSync(engine)) {
    throw new Error(`There is no engine at ${engine}. Build it (cargo build --release --locked --package clavilux-server --bin clavilux-engine in engine/), or name its folder with --engine-build= or CLAVILUX_ENGINE_BUILD.`);
  }
  if (!ffmpegRoot) {
    throw new Error(`There is no FFmpeg to bring with the engine: name the LGPL shared build of FFmpeg ${FFMPEG_VERSION} that it is built with by --ffmpeg=, CLAVILUX_FFMPEG_LGPL or FFMPEG_DIR.`);
  }
  const root = path.resolve(ffmpegRoot);
  const ffmpegBin = path.join(root, layout.libraries);
  const ffmpeg = path.join(root, layout.programs, layout.ffmpeg);
  const ffprobe = path.join(root, layout.programs, layout.ffprobe);
  const ffmpegLicense = path.join(root, 'LICENSE.txt');
  const made = platform === 'darwin'
    ? `an LGPL shared build that ${FFMPEG_MACOS_SCRIPT} makes`
    : `Columbina's LGPL shared build ${FFMPEG_WINDOWS_NAME}, which ${FFMPEG_WINDOWS_SCRIPT} makes (the zip of the release ffmpeg-build-<n>, unpacked)`;
  for (const file of [ffmpeg, ffprobe, ffmpegLicense]) {
    if (!existsSync(file)) throw new Error(`The FFmpeg of ${root} has no ${path.relative(root, file)}: it is to be ${made}.`);
  }
  // On Windows, that very build, every file as it was built.
  const ffmpegBuild = platform === 'win32' ? checkWindowsBuild(root) : null;
  // Not even copied if it is not an LGPL build: the program, and each of its libraries.
  const options = lgplConfiguration(ffmpeg);
  const libraries = readdirSync(ffmpegBin).filter((name) => FFMPEG_LIBRARY.test(name));
  if (libraries.length === 0) throw new Error(`${ffmpegBin} has no libraries of FFmpeg: it is to be a shared build.`);
  for (const name of libraries) libraryLicense(path.join(ffmpegBin, name));
  // Of the release whose source its notices name.
  const versionLine = ffmpegSays(ffmpeg, '-version').split(/\r?\n/)[0];
  if (!versionLine.startsWith(`ffmpeg version ${FFMPEG_VERSION} `)) {
    throw new Error(`The FFmpeg of ${root} says "${versionLine}", and the notices of the package are of FFmpeg ${FFMPEG_VERSION} as ${ffmpegScript(platform)} builds it.`);
  }
  // With the libraries of others that its notices name, and the license files of FFmpeg and of each.
  const licenseFiles = ffmpegLicenseFiles(root, options, platform);
  let loaded = null;
  if (platform === 'darwin') {
    // Nor is an engine that loads anything but the libraries of that build and macOS itself, or
    // that is made for another processor or a later macOS.
    loaded = macLibraries([engine, ffmpeg, ffprobe], ffmpegBin);
  } else {
    // Nor is an engine that needs a VC runtime, or the C runtime of Windows, which it is to have in itself.
    const runtime = runtimeImports(engine);
    if (runtime.length > 0) {
      throw new Error(`${engine} imports ${runtime.join(', ')}: it is to be linked with the C runtime statically (engine/.cargo/config.toml: target-feature=+crt-static); a RUSTFLAGS in the environment takes the place of that file.`);
    }
  }
  // Microsoft's compiler of shaders, beside it, on Windows.
  const dxc = platform === 'win32' ? locateDxc({ args }) : null;
  // The OpenColorIO linked into it, of the version that its notices are of.
  const ocio = locateOcio({ args });
  // The LibRaw compiled into it, of the version that its notices are of.
  const libraw = locateLibraw({ args });
  // The database of Lensfun that its lens corrections read, and the ONNX Runtime that its models run with.
  const lensfun = locateLensfun({ args });
  const ort = platform === 'darwin' ? locateMacOrt({ args }) : locateOrt({ args });
  return { platform, layout, repository, engine, ffmpegBin, ffmpeg, ffprobe, ffmpegRoot: root, ffmpegLicense, licenseFiles, ffmpegBuild, loaded, dxc, ocio, libraw, lensfun, ort };
}

/** What the notices of `folder` say of the database of Lensfun brought (its licence copied there), or that none is. */
async function lensfunNotice(lensfun, folder) {
  if (lensfun.skipped) {
    return 'The package brings no database of Lensfun. The lens corrections find their profiles in the XML files of that database that are put in the folder `lensfun` of the Clavilux of the user (`~/.clavilux/lensfun`).\n';
  }
  return writeLensfunNotices({ out: folder, licence: lensfun.licence, files: lensfun.files, revision: lensfun.revision });
}

/** What the notices of `folder` say of the ONNX Runtime brought (its licences copied there), or that none is. */
async function ortNotice(ort, folder, platform) {
  if (ort.skipped) {
    const library = platform === 'darwin' ? ORT_MAC_LIBRARY : ORT_DLL;
    return `The package brings no ONNX Runtime: the models of the Photo page do not run until \`onnxruntime/${library}\` of ONNX Runtime is put beside the engine.\n`;
  }
  return writeOrtNotices({ out: folder, ort, platform, least: MACOS_LEAST });
}

/** What the notices say of the DXC brought, or of none. */
function dxcNotice(dxc) {
  if (!dxc || dxc.skipped) return '';
  return [
    '## This build of the DirectX Shader Compiler',
    '',
    `\`dxcompiler.dll\` and \`dxil.dll\` of this folder are of version ${dxc.version} (their file version).`,
    '',
  ].join('\n');
}

/**
 * Put the engine, its libraries, the ffmpeg of its proxies and their notices into
 * `<resources>/engine`, as locateEngine() found them. Answers what was brought: on macOS, `code`
 * names the files of code, which package.mjs signs with the application.
 */
export async function bundleEngine({ resources, desktop, located }) {
  if (located.skipped) {
    console.warn(`The package has no engine of the studio: ${located.skipped}`);
    return located;
  }
  const { platform, layout, repository, engine, ffmpegBin, ffmpeg, ffprobe, ffmpegRoot, ffmpegLicense, licenseFiles, dxc, lensfun, ort } = located;
  const mac = platform === 'darwin';
  const system = mac ? 'macOS' : 'Windows';
  // What the engine, ffmpeg and ffprobe load: the libraries of FFmpeg that are brought, and those of the system.
  const { brought, ofSystem } = located.loaded ?? await windowsLibraries([engine, ffmpeg, ffprobe], ffmpegBin);
  const folder = path.join(resources, 'engine');
  await rm(folder, { recursive: true, force: true });
  await mkdir(folder, { recursive: true });
  // ONNX Runtime, which the engine loads from onnxruntime/ beside itself, and imports nowhere.
  const ortFile = `onnxruntime/${mac ? ORT_MAC_LIBRARY : ORT_DLL}`;
  const withDxc = Boolean(dxc && !dxc.skipped);
  const files = [
    [layout.engine, engine], [layout.ffmpeg, ffmpeg], [layout.ffprobe, ffprobe], ...[...brought.values()].map((from) => [path.basename(from), from]),
    ...(withDxc ? dxc.files : []),
    ...(ort.skipped ? [] : [[ortFile, ort.dll]]),
  ];
  if (!ort.skipped) await mkdir(path.join(folder, 'onnxruntime'), { recursive: true });
  for (const [name, from] of files) await copyFile(from, path.join(folder, name));
  // The files of code that are signed with the application on macOS: all but the notices.
  const machOs = mac ? [layout.engine, layout.ffmpeg, layout.ffprobe, ...brought.keys()] : [];
  if (mac) {
    // Each loads the others beside itself, wherever the application lies, and nothing of the machine
    // that built it; signed again where it was changed.
    await relink(folder, machOs);
    checkMacFolder(folder, machOs);
    console.log(`${machOs.join(', ')} load one another by ${LOADER_PATH}/, and nothing else but macOS itself.`);
    // ONNX Runtime too, which the engine loads by its path, and which is signed with them.
    if (!ort.skipped) {
      await placeMacOrt(path.join(folder, ortFile));
      machOs.push(ortFile);
    }
  }
  if (withDxc) {
    // As copied: still of the version that was checked.
    const copied = dxcIn(folder);
    if (copied.why || copied.version !== dxc.version) throw new Error(`The DXC copied beside the engine is not as it was checked: ${copied.why ?? copied.version}.`);
    console.log(`DXC ${dxc.version} of ${dxc.folder} is beside the engine.`);
  } else if (dxc) {
    console.warn(`The package has no DXC beside the engine: ${dxc.skipped}.`);
  }
  if (ort.skipped) {
    console.warn(`The package has no ONNX Runtime beside the engine: ${ort.skipped}.`);
  } else if (mac) {
    if (compareVersions(ort.minos, MACOS_LEAST) > 0) {
      console.warn(`${ORT_MAC_LIBRARY} runs on macOS ${ort.minos.join('.')} and later, and the application on macOS ${MACOS_LEAST.join('.')}: on an older one the models do not run, and the engine says why. The notices say so.`);
    }
    console.log(`ONNX Runtime ${ort.version} of ${ort.folder} is beside the engine, in onnxruntime/.`);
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

  // The ffmpeg of the package, run with nothing but the system on PATH: it must start with the
  // libraries beside it, and be of the LGPL.
  const bundledFfmpeg = path.join(folder, layout.ffmpeg);
  const options = lgplConfiguration(bundledFfmpeg);
  const versionLine = ffmpegSays(bundledFfmpeg, '-version').split(/\r?\n/)[0];
  // And the ffprobe beside it starts too.
  ffmpegSays(path.join(folder, layout.ffprobe), '-version');

  // The notices: the one of the repository, then what only this build can tell.
  const licenses = path.join(folder, 'licenses');
  await mkdir(path.join(licenses, 'FFmpeg'), { recursive: true });
  await copyFile(ffmpegLicense, path.join(licenses, 'FFmpeg', 'LICENSE.txt'));
  // The license files of FFmpeg and of the libraries linked into it, as checked; the ffmpeg brought
  // is still configured as the one that was checked.
  if (JSON.stringify(ffmpegLicenseFiles(ffmpegRoot, options, platform)) !== JSON.stringify(licenseFiles)) {
    throw new Error(`The ffmpeg brought beside the engine is not configured as the one of ${ffmpegRoot} that was checked.`);
  }
  for (const [name, file] of licenseFiles) {
    await mkdir(path.join(licenses, 'FFmpeg', name), { recursive: true });
    await copyFile(file, path.join(licenses, 'FFmpeg', name, path.basename(file)));
  }
  // On Windows, what the build says of itself: its notices, how it was built, and what was changed in its sources.
  if (!mac) {
    for (const name of FFMPEG_WINDOWS_RECORDS.filter((one) => one !== 'MANIFEST.sha256')) {
      await copyFile(path.join(ffmpegRoot, name), path.join(licenses, 'FFmpeg', name));
    }
  }
  // What is written for one system only (<!-- darwin --> … <!-- /darwin -->) is kept in the package
  // of that system; what is written for those who keep the repository (in <!-- -->) is not shipped.
  const withoutComments = async (file) => shippedText(await readFile(path.join(desktop, file), 'utf8'), platform);
  let dxcTerms = '';
  if (withDxc) {
    await mkdir(path.join(licenses, 'DirectXShaderCompiler'), { recursive: true });
    await copyFile(path.join(desktop, 'licenses', 'DirectXShaderCompiler-THIRD-PARTY-NOTICES.txt'), path.join(licenses, 'DirectXShaderCompiler', 'THIRD-PARTY-NOTICES.txt'));
    dxcTerms = `${(await withoutComments('THIRD_PARTY_DXC.md')).trimEnd()}\n`;
  }
  const ocioList = await writeOcioNotices({ out: folder });
  const librawList = await writeLibrawNotices({ out: folder, from: located.libraw.folder });
  const lensfunList = await lensfunNotice(lensfun, folder);
  const ortList = await ortNotice(ort, folder, platform);
  const vendoredList = await writeVendoredNotices({ out: folder });
  const crates = await rustCrates({ engine: path.join(repository, 'engine'), target: hostTarget(platform) });
  const crateList = await writeCrateNotices({ crates, out: folder, engine: path.join(repository, 'engine') });
  const notice = await withoutComments('THIRD_PARTY_ENGINE.md');
  await writeFile(path.join(folder, 'THIRD_PARTY_ENGINE.md'), [
    notice.trimEnd(), '',
    ffmpegBuildNotice(versionLine, options, platform),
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
    '', `They load besides, from ${system} itself: ${[...ofSystem].sort().join(', ')}.`, '',
    '## Rust crates in the engine', '',
    crateList,
  ].join('\n'));

  const size = (await Promise.all(files.map(([name]) => stat(path.join(folder, name))))).reduce((sum, one) => sum + one.size, 0);
  console.log(`The engine is in ${folder}: ${files.map(([name]) => name).sort().join(', ')} (${Math.round(size / 1024 / 1024)} MB), and the notices of FFmpeg, of OpenColorIO ${located.ocio.version}, of LibRaw ${located.libraw.version} and of ${crates.length} crates.`);
  return {
    folder, files: files.map(([name]) => name).sort(), code: [...machOs].sort(), libraries: [...brought.keys()].sort(), ofSystem: [...ofSystem].sort(), versionLine,
    crates: crates.length, dxc: withDxc ? dxc.version : null, ocio: located.ocio.version, libraw: located.libraw.version,
    lensfun: lenses.length, ort: ort.skipped ? null : ort.version,
  };
}
