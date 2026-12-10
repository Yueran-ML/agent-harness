// The notices of the Rust crates that are compiled into the engine of the studio, for the package:
// a table of each crate with its version and license, and the license files that each crate brings,
// copied into a folder of its own. The crates are those that `cargo metadata` resolves for the target
// from the package of the engine (clavilux-server), following normal dependencies only: what is
// only built for the build (bindgen, cc) or only for the tests is not in the program, and neither
// is a procedural macro (serde_derive, thiserror-impl), which runs in the compiler: it and what only
// it depends on (syn, quote) are left out. The crates of the workspace are Clavilux's own, under
// its MIT license, and are not listed.
//
//   node scripts/engine-notices.mjs --out <folder> [--engine <engine/>] [--target <triple>]
//
// writes <folder>/RUST-CRATES.md and <folder>/licenses/crates/<name>-<version>/ (a few crates as
// OVERRIDES below says: one published without a license file, from crate-licenses/; one under a
// choice of licenses, with the files of the one it is used under). electron/package.mjs
// runs the same through rustCrates() and writeCrateNotices(). cargo is taken from CARGO, else PATH;
// it runs in the engine's folder, so that its rust-toolchain.toml holds.
//
// The notices of OpenColorIO, which the engine links statically with the C++ libraries that it is
// built with, are OCIO_PARTS below and the license files of licenses/ocio/: electron/package.mjs
// checks with locateOcio() that the OpenColorIO of OCIO_DIR is of their version, and writes them with
// writeOcioNotices(). tests/engine-ocio-notices.test.ts holds them to engine/crates/ocio/build.rs.
//
// The notices of LibRaw, which the engine compiles in from its source, are LIBRAW_FILES below, copied
// from the folder of that source (LIBRAW_DIR): electron/package.mjs checks with locateLibraw() that
// it is of LIBRAW_VERSION, and writes them with writeLibrawNotices(). tests/engine-libraw-notices.test.ts
// holds them to .github/scripts/libraw.sh.
//
// The notices of the C++ libraries vendored into the engine's crates (Signalsmith Stretch and Linear,
// engine/crates/stretch/vendor/) are VENDORED_PARTS below, their license files read from those
// folders; electron/package.mjs writes them with writeVendoredNotices().
//
// The notices of the database of Lensfun and of ONNX Runtime, which the package brings beside the
// engine where electron/engine-bundle.mjs finds them (locateLensfun(), locateOrt()), are written by
// writeLensfunNotices() and writeOrtNotices(): their licence files, copied unchanged from the
// checkout of Lensfun and the zip of ONNX Runtime, and what of them is brought.
//
// The FFmpeg of each package is built from the tarballs of the releases that
// .github/scripts/ffmpeg-pins.sh pins: by .github/scripts/ffmpeg-lgpl-windows.sh for Windows and
// .github/scripts/ffmpeg-lgpl-macos.sh for macOS. FFMPEG_VERSION, FFMPEG_SOURCE and FFMPEG_SHA256
// below are what its notices name, and FFMPEG_LIBRARIES the libraries of others linked into it,
// written by ffmpegBuildNotice(); tests/engine-bundle-macos.test.ts and
// tests/engine-bundle-windows.test.ts hold them to the pins and the scripts. THIRD_PARTY_ENGINE.md has a few
// passages for one system only, which forSystem() keeps in the package of that system alone
// (shippedText() also drops the comments for those who keep the repository).
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { copyFile, mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

/** The package whose binary is the engine. */
const ENGINE_PACKAGE = 'clavilux-server';

/** The folder of the license files that are shipped in place of those that a crate publishes. */
const CRATE_LICENSES = path.join(path.dirname(fileURLToPath(import.meta.url)), 'crate-licenses');

/**
 * Crates whose license files are not shipped as they are published:
 * - `files`: files of crate-licenses/<name>/, shipped in place of the crate's, for a crate that is
 *   published without any; `source` says where they were taken from.
 * - `only` and `under`: of a crate under a choice of licenses, the files of the one that it is
 *   used under, and that license.
 */
const OVERRIDES = new Map([
  ['harfrust', {
    files: ['LICENSE'],
    source: 'the LICENSE of its repository, https://github.com/harfbuzz/harfrust, at the commit that 0.5.2 was published from (efdae3142ab76a2f1524d72cff9e3dfdc5afd7ca)',
  }],
  ['self_cell', { only: ['LICENSE-APACHE'], under: 'Apache-2.0' }],
  ['block2', {
    files: ['LICENSE.md', 'LICENSE-MIT.txt'],
    source: 'LICENSE.md of its repository, https://github.com/madsmtm/objc2, at the commit that it was published from (b4167b582b2f75f9a1be75495c41b765344fd03c), which puts it under the MIT license and holds no text of it; and the text of the MIT license, with no line of copyright, since the repository names no holder',
  }],
  ['objc2', {
    files: ['LICENSE.md', 'LICENSE-MIT.txt'],
    source: 'LICENSE.md of its repository, https://github.com/madsmtm/objc2, at the commit that it was published from (d7d2fa23ceaa5e6096c923b081040e5d81b3b9df), which puts it under the MIT license and holds no text of it; and the text of the MIT license, with no line of copyright, since the repository names no holder',
  }],
  ['objc2-encode', {
    files: ['LICENSE.md', 'LICENSE-MIT.txt'],
    source: 'LICENSE.md of its repository, https://github.com/madsmtm/objc2, at the commit that it was published from (8d214f5477365ffcbcbb7de058c86ed9a518efb7), which puts it under the MIT license and holds no text of it; and the text of the MIT license, with no line of copyright, since the repository names no holder',
  }],
  ['objc2-foundation', {
    files: ['LICENSE.md', 'LICENSE-MIT.txt'],
    source: 'LICENSE.md of its repository, https://github.com/madsmtm/objc2, at the commit that it was published from (7b1abfd750a2cacaea71d6a56ecfb83cb7de560b), which puts it under the MIT license and holds no text of it; and the text of the MIT license, with no line of copyright, since the repository names no holder',
  }],
]);

/**
 * OpenColorIO, which the crate clavilux-ocio links statically into the engine, and the libraries
 * linked with it: those of engine/crates/ocio/build.rs (`library` is its name there, `prefixes` the
 * beginnings of the names of its files there). They are built by engine/crates/ocio/ci/build-ocio.ps1
 * on Windows, and by build-ocio.sh beside it on macOS, from the release of OpenColorIO, whose CMake fetches the others at the versions that it
 * recommends (share/cmake/modules/FindExtPackages.cmake, OCIO_INSTALL_EXT_PACKAGES=ALL), at the tags
 * and commits below. Their license files, in licenses/ocio/<name>/, are copied unchanged from the
 * sources of that build, besides two notices taken from the head of a source file that is compiled
 * in (FileFormatCDL.cpp of OpenColorIO, the dragonbox of yaml-cpp), with a line saying where from.
 * A new version of OpenColorIO is a new list: its FindExtPackages.cmake, and the license files of each.
 */
export const OCIO_VERSION = '2.6.0';
export const OCIO_LICENSES = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'licenses', 'ocio');
export const OCIO_PARTS = [
  {
    name: 'OpenColorIO', library: 'OpenColorIO', prefixes: ['OpenColorIO'], version: OCIO_VERSION, license: 'BSD-3-Clause',
    source: 'https://github.com/AcademySoftwareFoundation/OpenColorIO, tag v2.6.0',
    files: ['LICENSE', 'THIRD-PARTY.md', 'FileFormatCDL-NOTICE.txt'],
  },
  {
    name: 'yaml-cpp', library: 'yaml-cpp', prefixes: ['yaml-cpp'], version: '0.9.0', license: 'MIT',
    source: 'https://github.com/jbeder/yaml-cpp, tag yaml-cpp-0.9.0 (56e3bb550c91fd7005566f19c079cb7a503223cf)',
    files: ['LICENSE', 'dragonbox-NOTICE.txt'],
  },
  {
    name: 'expat', library: 'expat', prefixes: ['libexpatMT', 'libexpat', 'expat'], version: '2.8.4', license: 'MIT',
    source: 'https://github.com/libexpat/libexpat, tag R_2_8_4 (12cf0b1f25f026a022fe728ad8f7e3d017285b80)',
    files: ['COPYING'],
  },
  {
    name: 'Imath', library: 'Imath', prefixes: ['Imath'], version: '3.2.3', license: 'BSD-3-Clause',
    source: 'https://github.com/AcademySoftwareFoundation/Imath, tag v3.2.3 (5f27ba266d3ea1565e912570c30b5eafc89959f1)',
    files: ['LICENSE.md'],
  },
  {
    name: 'pystring', library: 'pystring', prefixes: ['pystring'], version: '1.1.4', license: 'BSD-3-Clause',
    source: 'https://github.com/imageworks/pystring, tag v1.1.4 (7d16bc814ccb4cad03c300dcb77440034caa84f7)',
    files: ['LICENSE'],
  },
  {
    name: 'minizip-ng', library: 'minizip-ng', prefixes: ['minizip-ng', 'minizip'], version: '4.2.2', license: 'Zlib',
    source: 'https://github.com/zlib-ng/minizip-ng, tag 4.2.2 (7b2387161c542fa9f427352dcdef76097d0d692b)',
    files: ['LICENSE'],
  },
  {
    name: 'zlib', library: 'zlib', prefixes: ['zs', 'zlibstatic', 'zlib', 'z'], version: '1.3.2', license: 'Zlib',
    source: 'https://github.com/madler/zlib, tag v1.3.2 (da607da739fa6047df13e66a2af6b8bec7c2a498)',
    files: ['LICENSE'],
  },
];

/**
 * The OpenColorIO that the engine is linked with: the folder named by --ocio= or OCIO_DIR (as the
 * engine was built), of the version that the notices are of, with a static library of each part.
 * Answers { folder, version }, or ends the packaging, saying why.
 */
export function locateOcio({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--ocio='))?.slice('--ocio='.length) ?? (env.OCIO_DIR || undefined);
  if (!given) {
    throw new Error(`There is no OpenColorIO named, whose notices go with the engine: name the folder that the engine was built with (its OCIO_DIR) by OCIO_DIR or --ocio=. It is made by engine/crates/ocio/ci/build-ocio.ps1 on Windows and build-ocio.sh beside it on macOS, OpenColorIO ${OCIO_VERSION}.`);
  }
  const folder = path.resolve(given);
  const versionFile = path.join(folder, 'lib', 'cmake', 'OpenColorIO', 'OpenColorIOConfigVersion.cmake');
  if (!existsSync(versionFile)) throw new Error(`${folder} has no lib/cmake/OpenColorIO/OpenColorIOConfigVersion.cmake: it is to be the install of OpenColorIO that the engine was built with (OCIO_DIR).`);
  const version = /set\(PACKAGE_VERSION "([^"]+)"\)/.exec(readFileSync(versionFile, 'utf8'))?.[1];
  if (version !== OCIO_VERSION) {
    throw new Error(`The OpenColorIO of ${folder} is ${version ?? 'of no version that it says'}, and the notices of the engine are of OpenColorIO ${OCIO_VERSION} and the libraries that it is built with (OCIO_PARTS of scripts/engine-notices.mjs).`);
  }
  const files = readdirSync(path.join(folder, 'lib'));
  for (const part of OCIO_PARTS) {
    const found = files.some((file) => {
      const stem = /\.lib$/i.test(file) ? file.slice(0, -4) : /^lib.*\.a$/.test(file) ? file.slice(3, -2) : null;
      return stem !== null && part.prefixes.some((prefix) => stem.startsWith(prefix) && /^($|[-_.])/.test(stem.slice(prefix.length)));
    });
    if (!found) throw new Error(`${path.join(folder, 'lib')} has no static library of ${part.name}, which the engine is linked with and whose notices go with it.`);
  }
  return { folder, version };
}

/** Copy the license files of OpenColorIO and its libraries into <out>/licenses/<name>/, and answer the Markdown that lists them. */
export async function writeOcioNotices({ out, from = OCIO_LICENSES }) {
  const rows = [];
  for (const part of OCIO_PARTS) {
    const folder = path.join(out, 'licenses', part.name);
    await rm(folder, { recursive: true, force: true });
    await mkdir(folder, { recursive: true });
    for (const file of part.files) await copyFile(path.join(from, part.name, file), path.join(folder, file));
    rows.push(`| ${part.name} | ${part.version} | ${part.license} | ${part.source} | ${part.files.map((file) => `\`licenses/${part.name}/${file}\``).join(', ')} |`);
  }
  return [
    `The engine is linked statically with OpenColorIO ${OCIO_VERSION} and with the libraries that it is built with,`,
    'each at the version of its source below. Their license files are copied unchanged into `licenses/<name>/`.',
    '',
    '| Library | Version | License | Source | License files |',
    '| --- | --- | --- | --- | --- |',
    ...rows,
    '',
  ].join('\n');
}

/**
 * The FFmpeg of the packages, which Clavilux builds from the tarballs of the releases that
 * .github/scripts/ffmpeg-pins.sh pins, each checked against its SHA-256: on Windows once, by
 * .github/scripts/ffmpeg-lgpl-windows.sh, as the build FFMPEG_WINDOWS_BUILD whose zip and source are the
 * assets of the release ffmpeg-build-<build> of the repository; on macOS by .github/scripts/ffmpeg-lgpl-macos.sh,
 * in CI. Both are LGPL shared builds, under the LGPL version 2.1 or later (neither --enable-gpl,
 * --enable-nonfree nor --enable-version3), that link nothing but the system and the libraries of
 * FFMPEG_LIBRARIES. electron/engine-bundle.mjs checks that the ffmpeg it brings says this version.
 * tests/engine-bundle-*.test.ts hold these to ffmpeg-pins.sh and the two scripts.
 */
export const FFMPEG_VERSION = '9.0.3';
export const FFMPEG_SHA256 = 'ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da';
export const FFMPEG_SOURCE = `https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz`;
export const FFMPEG_PINS = '.github/scripts/ffmpeg-pins.sh';
export const FFMPEG_LICENSE = 'GNU Lesser General Public License, version 2.1 or later';
/** The license files of FFmpeg itself that each build puts into share/licenses/FFmpeg/, from its source. */
export const FFMPEG_OWN_LICENSES = ['COPYING.LGPLv2.1', 'LICENSE.md'];
export const FFMPEG_MACOS_SCRIPT = '.github/scripts/ffmpeg-lgpl-macos.sh';
export const FFMPEG_WINDOWS_SCRIPT = '.github/scripts/ffmpeg-lgpl-windows.sh';
/** The build of Windows that the package brings (ffmpeg_build of ffmpeg-pins.sh): its folder, its zip and its source. */
export const FFMPEG_WINDOWS_BUILD = 1;
export const FFMPEG_WINDOWS_NAME = `columbina-ffmpeg-${FFMPEG_VERSION}-${FFMPEG_WINDOWS_BUILD}`;
export const FFMPEG_WINDOWS_RELEASE = `ffmpeg-build-${FFMPEG_WINDOWS_BUILD}`;
export const FFMPEG_WINDOWS_SOURCE = `${FFMPEG_WINDOWS_NAME}-source.tar.xz`;
/** The files of the root of the build of Windows besides bin/, lib/, include/ and share/, which the packaging checks and ships. */
export const FFMPEG_WINDOWS_RECORDS = ['MANIFEST.sha256', 'BUILD.txt', 'NOTICES.txt', 'changes.diff'];
/** What the packaging refuses in the configuration of an FFmpeg that it brings, besides --enable-gpl and --enable-nonfree. */
export const FFMPEG_FORBIDDEN = ['--enable-version3', '--enable-cuda-nvcc', '--enable-libnpp'];
/**
 * What the toolchain of the build of Windows (MSYS2 UCRT64) links into its files, whose notices go with them: the
 * start-up code of MinGW-w64, and winpthreads, which the C++ runtime of the dispatcher of libvpl uses. ffmpeg-lgpl-windows.sh
 * copies their license files from the packages of MSYS2 into share/licenses/<name>/, and its BUILD.txt names the versions
 * of those packages. libgcc and libstdc++, also linked in, are of GCC under its Runtime Library Exception.
 */
export const FFMPEG_WINDOWS_RUNTIME = [
  {
    name: 'MinGW-w64', use: 'the start-up code and runtime support of each file', package: 'mingw-w64-ucrt-x86_64-crt',
    license: 'MinGW-w64 runtime licensing (its own BSD-style license and those of the parts it names)', files: ['COPYING.MinGW-w64-runtime.txt'],
  },
  {
    name: 'winpthreads', use: 'the threads of the C++ runtime of the dispatcher of libvpl', package: 'mingw-w64-ucrt-x86_64-winpthreads',
    license: 'MIT, with parts under BSD 3-Clause', files: ['COPYING'],
  },
];

/**
 * The libraries of others in the FFmpeg of each system, as ffmpeg-pins.sh pins them: `key` is the prefix of their lines there,
 * `option` the option of configure that enables each (those of --enable-lib… are the only ones that the build is configured with),
 * `files` its license files, which the builds put into share/licenses/<name>/ and the packaging into licenses/FFmpeg/<name>/,
 * `systems` the packages that bring it. Each is built from its tarball as a static library and linked into the files of FFmpeg;
 * nv-codec-headers and AMF are headers, whose code loads the driver of the graphics card where there is one.
 */
export const FFMPEG_LIBRARIES = [
  {
    name: 'dav1d', key: 'dav1d', option: '--enable-libdav1d', use: 'decodes AV1', version: '1.5.5',
    source: 'https://downloads.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz',
    sha256: 'ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e',
    license: 'BSD 2-Clause', files: ['COPYING'], systems: ['win32', 'darwin'],
  },
  {
    name: 'SVT-AV1', key: 'svtav1', option: '--enable-libsvtav1', use: 'encodes AV1', version: '4.3.0',
    source: 'https://github.com/AOMediaCodec/SVT-AV1/archive/refs/tags/v4.3.0.tar.gz',
    sha256: '687da7bc19b7f1bc8a18325d4ce2a468ecb41e3e59a807a5bd3393c537c95363',
    license: 'BSD 3-Clause Clear and BSD 2-Clause, with the Alliance for Open Media Patent License 1.0',
    files: ['LICENSE.md', 'LICENSE-BSD2.md', 'PATENTS.md'], systems: ['win32', 'darwin'],
  },
  {
    name: 'Opus', key: 'opus', option: '--enable-libopus', use: 'encodes Opus', version: '1.6.1',
    source: 'https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz',
    sha256: '6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1',
    license: 'BSD 3-Clause', files: ['COPYING'], systems: ['win32', 'darwin'],
  },
  {
    name: 'LAME', key: 'lame', option: '--enable-libmp3lame', use: 'encodes MP3', version: '3.100',
    source: 'https://downloads.sourceforge.net/project/lame/lame/3.100/lame-3.100.tar.gz',
    sha256: 'ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e',
    license: 'LGPL version 2 or later', files: ['COPYING', 'LICENSE'], systems: ['win32', 'darwin'],
  },
  {
    name: 'zlib', key: 'zlib', option: '--enable-zlib', use: 'compresses in PNG, TIFF, OpenEXR, MOV and Matroska', version: '1.4',
    source: 'https://zlib.net/zlib-1.4.tar.gz',
    sha256: '02dd159783677a749c04adbdd02b55b8a2bcc7e054f51b76b549199a916ad584',
    license: 'zlib License', files: ['LICENSE'], systems: ['win32'],
  },
  {
    name: 'nv-codec-headers', key: 'nvcodec', option: '--enable-ffnvcodec', use: 'loads NVENC, NVDEC and CUDA of an NVIDIA driver', version: '13.0.19.1',
    source: 'https://github.com/FFmpeg/nv-codec-headers/releases/download/n13.0.19.1/nv-codec-headers-13.0.19.1.tar.gz',
    sha256: 'eab9d02d461035a4baded23d4f2e2834e5b17934820b79cea45baaf0c85383eb',
    license: 'MIT', files: ['LICENSE'], systems: ['win32'],
  },
  {
    name: 'AMF', key: 'amf', option: '--enable-amf', use: 'loads AMF of an AMD driver', version: '1.5.3',
    source: 'https://github.com/GPUOpen-LibrariesAndSDKs/AMF/releases/download/v1.5.3/AMF-headers-v1.5.3.tar.gz',
    sha256: '0f521ad98041f8001147cded4a660127f18b1c27a801a5cd691bda1fa48381be',
    license: 'MIT', files: ['LICENSE'], systems: ['win32'],
  },
  {
    name: 'libvpl', key: 'libvpl', option: '--enable-libvpl', use: 'loads the Intel VPL runtime of an Intel graphics', version: '2.17.0',
    source: 'https://github.com/intel/libvpl/archive/refs/tags/v2.17.0.tar.gz',
    sha256: '4de3e2faf1e8307fb282e4a43f443191810f6a6b0a484fffa7995ba1c814c6ec',
    license: 'MIT', files: ['LICENSE', 'third-party-programs.txt'], systems: ['win32'],
  },
];

/** The libraries of others in the FFmpeg of a system (win32 or darwin). */
export function ffmpegLibraries(platform) {
  return FFMPEG_LIBRARIES.filter((one) => one.systems.includes(platform));
}

/** The --enable-lib… options that the FFmpeg of a system is configured with, and no other. */
export function ffmpegLibOptions(platform) {
  return ffmpegLibraries(platform).map((one) => one.option).filter((option) => option.startsWith('--enable-lib')).sort();
}

/** The FFmpeg of macOS, as it was named before both systems shared one list (kept for what imports these names). */
export const FFMPEG_MACOS_VERSION = FFMPEG_VERSION;
export const FFMPEG_MACOS_SHA256 = FFMPEG_SHA256;
export const FFMPEG_MACOS_SOURCE = FFMPEG_SOURCE;
export const FFMPEG_MACOS_LIBRARIES = ffmpegLibraries('darwin');

/**
 * The notice of the FFmpeg of a package that only the build can tell: its version, its source, the libraries linked into it,
 * how it was configured. `platform` is win32 or darwin.
 */
export function ffmpegBuildNotice(versionLine, options, platform) {
  const mac = platform === 'darwin';
  const script = mac ? FFMPEG_MACOS_SCRIPT : FFMPEG_WINDOWS_SCRIPT;
  return [
    '## This build of FFmpeg',
    '',
    `\`ffmpeg -version\` of the files in this folder says: \`${versionLine.trim()}\``,
    '',
    `- The source of FFmpeg that it is built from is the tarball of its release ${FFMPEG_VERSION},`,
    `  ${FFMPEG_SOURCE} (SHA-256 \`${FFMPEG_SHA256}\`),`,
    `  whose files are those of the tag \`n${FFMPEG_VERSION}\`: https://github.com/FFmpeg/FFmpeg/tree/n${FFMPEG_VERSION}`,
    '  (the same as https://git.ffmpeg.org/ffmpeg.git). No file of it is changed.',
    `- It is built by \`${script}\` of Clavilux's repository, from the versions that \`${FFMPEG_PINS}\``,
    '  pins, which checks each tarball against its SHA-256, as a shared build under the',
    `  ${FFMPEG_LICENSE}, that links no library but those of ${mac ? 'macOS' : 'Windows'} itself and the libraries below.`,
    ...(mac
      ? [
        '  The install names of its libraries are then changed to `@loader_path/<name>`, so',
        '  that each finds the others beside it.',
      ]
      : [
        `  It is the build \`${FFMPEG_WINDOWS_NAME}\`: its zip and the archive of all of its source,`,
        `  \`${FFMPEG_WINDOWS_SOURCE}\` (every tarball unchanged, with the scripts that built it), are the`,
        `  assets of the release \`${FFMPEG_WINDOWS_RELEASE}\` of Clavilux's repository and of each release of Clavilux`,
        '  that brings it. How it was configured and built, with which tools, is `licenses/FFmpeg/BUILD.txt`;',
        '  its own notices are `licenses/FFmpeg/NOTICES.txt`.',
      ]),
    '- The libraries of others linked into it are built by the same script as static libraries, each from',
    '  the tarball of its release, checked against its SHA-256, unchanged. None is a file of its own in',
    '  this folder. Their license files are copied unchanged into `licenses/FFmpeg/<name>/`, and those of',
    '  FFmpeg itself into `licenses/FFmpeg/FFmpeg/`.',
    '',
    '| Library | Version | What it does | License | Source (SHA-256) | License files |',
    '| --- | --- | --- | --- | --- | --- |',
    ...ffmpegLibraries(platform).map((one) => `| ${one.name} | ${one.version} | ${one.use} (\`${one.option}\`) | ${one.license} | ${one.source} (\`${one.sha256}\`) | ${one.files.map((file) => `\`licenses/FFmpeg/${one.name}/${file}\``).join(', ')} |`),
    '',
    ...(mac
      ? []
      : [
        '- The toolchain that built it, MSYS2 UCRT64, links into each of its files what is below, at the versions of',
        '  its packages that `licenses/FFmpeg/BUILD.txt` lists. libgcc and libstdc++ of GCC are linked in too, under',
        '  the GCC Runtime Library Exception.',
        '',
        ...FFMPEG_WINDOWS_RUNTIME.map((one) => `  - ${one.name} (the package \`${one.package}\`): ${one.use}. ${one.license}: ${one.files.map((file) => `\`licenses/FFmpeg/${one.name}/${file}\``).join(', ')}.`),
        '',
      ]),
    '- It is configured (`ffmpeg -hide_banner -buildconf`) with:',
    '',
    '```',
    ...options,
    '```',
    '',
  ].join('\n');
}

/** The notice of the FFmpeg of the package of macOS (ffmpegBuildNotice of darwin). */
export function ffmpegMacNotice(versionLine, options) {
  return ffmpegBuildNotice(versionLine, options, 'darwin');
}

/**
 * A text of the repository (THIRD_PARTY_ENGINE.md) as the package of one system ships it: what
 * lies between the lines `<!-- darwin -->` and `<!-- /darwin -->` (or win32, or linux) is kept,
 * without those lines, for that system, and left out for the others.
 */
export function forSystem(text, platform) {
  return text.replace(/^<!-- (win32|darwin|linux) -->\r?\n([\s\S]*?)^<!-- \/\1 -->\r?\n?/gm, (_, system, kept) => (system === platform ? kept : ''));
}

/** A notice of the repository as the package of a system ships it: for that system, without what is written in <!-- --> for those who keep the repository. */
export function shippedText(text, platform) {
  return forSystem(text, platform).replace(/<!--[\s\S]*?-->\s*/g, '');
}

/**
 * LibRaw, which the crate clavilux-libraw compiles from its source into the engine, statically
 * (engine/crates/libraw/build.rs), from the folder that LIBRAW_DIR names: the tarball of its release,
 * unpacked unchanged by .github/scripts/libraw.sh, which checks it against LIBRAW_SHA256. LibRaw is
 * under a choice of the LGPL 2.1 and the CDDL 1.0, and the engine uses it under the CDDL. Its licence
 * (LICENSE.CDDL) and its COPYRIGHT are shipped as they are in that folder; they are not kept in the
 * repository.
 */
export const LIBRAW_VERSION = '0.22.3';
export const LIBRAW_SHA256 = '789f3c33466210a1a0907f747a97c715d21bbf4af712f257fcbbd90111b227e4';
export const LIBRAW_SOURCE = `https://www.libraw.org/data/LibRaw-${LIBRAW_VERSION}.tar.gz`;
export const LIBRAW_FILES = ['LICENSE.CDDL', 'COPYRIGHT'];

/**
 * The source of LibRaw that the engine is compiled with: the folder named by --libraw= or
 * LIBRAW_DIR (as the engine was built), of the version that the notices are of, with its licence
 * and its COPYRIGHT. Answers { folder, version }, or ends the packaging, saying why.
 */
export function locateLibraw({ args = process.argv.slice(2), env = process.env } = {}) {
  const given = args.find((one) => one.startsWith('--libraw='))?.slice('--libraw='.length) ?? (env.LIBRAW_DIR || undefined);
  if (!given) {
    throw new Error(`There is no LibRaw named, whose licence goes with the engine: name the folder that the engine was built with (its LIBRAW_DIR) by LIBRAW_DIR or --libraw=. It is the source of LibRaw ${LIBRAW_VERSION}, ${LIBRAW_SOURCE}, unpacked (as .github/scripts/libraw.sh does).`);
  }
  const folder = path.resolve(given);
  const versionFile = path.join(folder, 'libraw', 'libraw_version.h');
  if (!existsSync(versionFile)) throw new Error(`${folder} has no libraw/libraw_version.h: it is to be the source of LibRaw that the engine was built with (LIBRAW_DIR).`);
  const text = readFileSync(versionFile, 'utf8');
  const said = ['MAJOR', 'MINOR', 'PATCH'].map((part) => new RegExp(`^\\s*#\\s*define\\s+LIBRAW_${part}_VERSION\\s+(\\d+)`, 'm').exec(text)?.[1]);
  const version = said.every((one) => one !== undefined) ? said.join('.') : undefined;
  if (version !== LIBRAW_VERSION) {
    throw new Error(`The LibRaw of ${folder} is ${version ?? 'of no version that it says'}, and the notices of the engine are of LibRaw ${LIBRAW_VERSION} (scripts/engine-notices.mjs).`);
  }
  for (const file of LIBRAW_FILES) {
    if (!existsSync(path.join(folder, file))) throw new Error(`${folder} has no ${file}, which goes with the engine that LibRaw is compiled into: it is to be the source of LibRaw ${LIBRAW_VERSION} as its release unpacks.`);
  }
  return { folder, version };
}

/** Copy the licence and the COPYRIGHT of LibRaw from its source into <out>/licenses/LibRaw/, and answer the Markdown that lists them. */
export async function writeLibrawNotices({ out, from }) {
  const folder = path.join(out, 'licenses', 'LibRaw');
  await rm(folder, { recursive: true, force: true });
  await mkdir(folder, { recursive: true });
  for (const file of LIBRAW_FILES) await copyFile(path.join(from, file), path.join(folder, file));
  return [
    `The engine is linked statically with LibRaw ${LIBRAW_VERSION}, compiled from the source of its release, unmodified,`,
    `and used under the CDDL 1.0. The source is ${LIBRAW_SOURCE} (SHA-256 ${LIBRAW_SHA256}).`,
    'Its licence and its copyright notice are copied unchanged into `licenses/LibRaw/`.',
    '',
    '| Library | Version | License | Source | License files |',
    '| --- | --- | --- | --- | --- |',
    `| LibRaw | ${LIBRAW_VERSION} | CDDL-1.0 (offered as LGPL-2.1 OR CDDL-1.0) | ${LIBRAW_SOURCE}; https://github.com/LibRaw/LibRaw, tag ${LIBRAW_VERSION} | ${LIBRAW_FILES.map((file) => `\`licenses/LibRaw/${file}\``).join(', ')} |`,
    '',
  ].join('\n');
}

/**
 * The database of Lensfun (https://lensfun.github.io): the XML files of data/db of its repository,
 * which the package brings unchanged in resources/lensfun and the engine reads with a reader of its
 * own (engine/crates/media/src/lens/lensfun.rs; no code of Lensfun is in the engine). It is under
 * CC BY-SA 3.0, whose text, docs/cc-by-sa-3.0.txt of the checkout, is shipped in licenses/Lensfun/,
 * with the attribution that the licence asks for.
 */
export const LENSFUN_SOURCE = 'https://github.com/lensfun/lensfun';
export const LENSFUN_LICENCE_FILE = 'cc-by-sa-3.0.txt';
export const LENSFUN_ATTRIBUTION = "Lens profiles from the Lensfun project's database, CC BY-SA 3.0";

/**
 * Copy the licence of the database of Lensfun (`licence`, its docs/cc-by-sa-3.0.txt) into
 * <out>/licenses/Lensfun/, and answer the Markdown that says what of the database is brought: its
 * `files` in resources/lensfun, from the commit `revision` of its repository where it is known.
 */
export async function writeLensfunNotices({ out, licence, files, revision }) {
  const folder = path.join(out, 'licenses', 'Lensfun');
  await rm(folder, { recursive: true, force: true });
  await mkdir(folder, { recursive: true });
  await copyFile(licence, path.join(folder, LENSFUN_LICENCE_FILE));
  const at = revision ? `, at the commit \`${revision}\` (${LENSFUN_SOURCE}/tree/${revision}/data/db)` : '';
  return [
    `${LENSFUN_ATTRIBUTION}. The package brings ${files.length} files of that database, unchanged, in \`resources/lensfun/\`:`,
    `the XML files of \`data/db/\` of ${LENSFUN_SOURCE}${at}. Its licence, the Creative Commons`,
    `Attribution-ShareAlike 3.0 Unported License, is copied unchanged into \`licenses/Lensfun/${LENSFUN_LICENCE_FILE}\`.`,
    'Files of the database that were changed would be released under the same licence.',
    '',
    '| Data | Files | License | Source | License files |',
    '| --- | --- | --- | --- | --- |',
    `| The database of Lensfun | ${files.length} | CC-BY-SA-3.0 | ${LENSFUN_SOURCE}${revision ? `, commit ${revision}` : ''} | \`licenses/Lensfun/${LENSFUN_LICENCE_FILE}\` |`,
    '',
  ].join('\n');
}

/**
 * ONNX Runtime (https://onnxruntime.ai), copyright (c) Microsoft Corporation, under the MIT License:
 * the onnxruntime.dll of its official build for the processor on Windows x64, which the package
 * brings in resources/engine/onnxruntime/ and the engine loads when a model first runs
 * (engine/crates/infer); on macOS the libonnxruntime.dylib of its official build for Apple silicon,
 * which runs the graphics card too, with CoreML. Its LICENSE and its ThirdPartyNotices.txt, of the
 * same zip, NuGet package or tgz, are shipped unchanged in licenses/ONNXRuntime/.
 */
export const ORT_SOURCE = 'https://github.com/microsoft/onnxruntime';

/**
 * Copy the LICENSE and the ThirdPartyNotices.txt of ONNX Runtime (`ort.licences`: their names and
 * the files they are copied from, as electron/engine-bundle.mjs found them with locateOrt(), or
 * locateMacOrt() on macOS) into <out>/licenses/ONNXRuntime/, and answer the Markdown that says which
 * build is brought: on Windows what it loads that Windows does not bring (`ort.needs`), on macOS what
 * was changed of it and the oldest macOS that it runs on (`ort.minos`) where that is later than the
 * application's.
 */
export async function writeOrtNotices({ out, ort, platform = 'win32', least = [12, 0] }) {
  const folder = path.join(out, 'licenses', 'ONNXRuntime');
  await rm(folder, { recursive: true, force: true });
  await mkdir(folder, { recursive: true });
  for (const [name, from] of ort.licences) await copyFile(from, path.join(folder, name));
  // The libraries of the C runtime of Microsoft, which the official build is linked with.
  const runtime = ort.needs.filter((name) => /^(vcruntime|msvcp|concrt|vcomp)\d/i.test(name));
  const needs = ort.needs.length === 0 ? [] : [
    `It loads besides ${ort.needs.join(', ')}, which Windows does not bring by itself and this package does not bring:`,
    'where they are missing, the models do not run, and the engine says why.',
    ...(runtime.length > 0 ? [`${runtime.join(', ')} ${runtime.length === 1 ? 'is' : 'are'} of the Visual C++ Redistributable of Microsoft.`] : []),
    '',
  ];
  const table = [
    '| Library | Version | License | Source | License files |',
    '| --- | --- | --- | --- | --- |',
    `| ONNX Runtime | ${ort.version} | MIT | ${ORT_SOURCE}, tag v${ort.version} | ${ort.licences.map(([name]) => `\`licenses/ONNXRuntime/${name}\``).join(', ')} |`,
    '',
  ];
  if (platform === 'darwin') {
    // `least`: the oldest macOS that the application runs on (MACOS_LEAST of electron/engine-bundle.mjs).
    const later = Boolean(ort.minos) && (ort.minos[0] > least[0] || (ort.minos[0] === least[0] && ort.minos[1] > least[1]));
    return [
      `\`onnxruntime/libonnxruntime.dylib\` is ONNX Runtime ${ort.version}, Microsoft's build for macOS on Apple silicon of its`,
      `release (${ORT_SOURCE}/releases/tag/v${ort.version}) as \`onnxruntime-osx-arm64-${ort.version}.tgz\` (\`lib/libonnxruntime.${ort.version}.dylib\`)`,
      `or its NuGet package \`Microsoft.ML.OnnxRuntime\` ${ort.version} (\`runtimes/osx-arm64/native/libonnxruntime.dylib\`) brings it.`,
      'It runs the models on the processor and, with CoreML, on the graphics card. Its',
      'install name is made `@loader_path/libonnxruntime.dylib` and it is signed again, ad hoc; nothing else of it is changed. Its',
      'licence and the notices of the software of others that it holds are copied unchanged into `licenses/ONNXRuntime/`.',
      '',
      ...(later ? [`It runs on macOS ${ort.minos.join('.')} and later: on an older macOS the models do not run, and the engine says why.`, ''] : []),
      ...table,
    ].join('\n');
  }
  return [
    `\`onnxruntime/onnxruntime.dll\` is ONNX Runtime ${ort.version} for the processor, Microsoft's build for Windows x64`,
    `of its release (${ORT_SOURCE}/releases/tag/v${ort.version}) as \`onnxruntime-win-x64-${ort.version}.zip\` or the NuGet`,
    `package \`Microsoft.ML.OnnxRuntime\` ${ort.version} (\`runtimes/win-x64/native/\`) brings it, unmodified. Its licence and the notices of the`,
    'software of others that it holds are copied unchanged into `licenses/ONNXRuntime/`.',
    '',
    ...needs,
    ...table,
  ].join('\n');
}

/**
 * The C++ libraries that the engine is compiled from, their headers vendored into a crate of it
 * (`engine/crates/stretch/vendor/<name>/`, clavilux-stretch, which links them statically): the
 * name of each folder there, its version and source (as `engine/crates/stretch/src/lib.rs` lists
 * them, with the SHA-256 of each archive), and its license files, which are shipped unchanged from
 * that folder. tests/engine-vendored-notices.test.ts holds this list to the folders and to that table.
 */
export const VENDORED_LICENSES = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'engine', 'crates', 'stretch', 'vendor');
export const VENDORED_PARTS = [
  {
    name: 'signalsmith-stretch', title: 'Signalsmith Stretch', version: '1.4.0', license: 'MIT',
    source: 'https://github.com/Signalsmith-Audio/signalsmith-stretch, tag 1.4.0 (a670068d9aeb64913331d5cc29337b19a457a7df)',
    files: ['LICENSE.txt'],
  },
  {
    name: 'signalsmith-linear', title: 'Signalsmith Linear', version: '0.6.4', license: 'MIT',
    source: 'https://github.com/Signalsmith-Audio/linear, tag 0.6.4 (de55e6a50ffcf6f8f43f649692d94691c7025151)',
    files: ['LICENSE.txt'],
  },
];

/** Copy the license files of the vendored libraries into <out>/licenses/<name>/, and answer the Markdown that lists them. */
export async function writeVendoredNotices({ out, from = VENDORED_LICENSES }) {
  const rows = [];
  for (const part of VENDORED_PARTS) {
    const folder = path.join(out, 'licenses', part.name);
    await rm(folder, { recursive: true, force: true });
    await mkdir(folder, { recursive: true });
    for (const file of part.files) await copyFile(path.join(from, part.name, file), path.join(folder, file));
    rows.push(`| ${part.title} | ${part.version} | ${part.license} | ${part.source} | ${part.files.map((file) => `\`licenses/${part.name}/${file}\``).join(', ')} |`);
  }
  return [
    'The engine is compiled with these libraries, from their sources at the versions below. Their license files are',
    'copied unchanged into `licenses/<name>/`.',
    '',
    '| Library | Version | License | Source | License files |',
    '| --- | --- | --- | --- | --- |',
    ...rows,
    '',
  ].join('\n');
}

/** The target of a package made on this system. */
export function hostTarget(platform = process.platform, arch = process.arch) {
  const targets = {
    'win32 x64': 'x86_64-pc-windows-msvc',
    'darwin arm64': 'aarch64-apple-darwin',
    'darwin x64': 'x86_64-apple-darwin',
    'linux x64': 'x86_64-unknown-linux-gnu',
    'linux arm64': 'aarch64-unknown-linux-gnu',
  };
  const target = targets[`${platform} ${arch}`];
  if (!target) throw new Error(`There is no Rust target known for ${platform} ${arch}.`);
  return target;
}

/** Whether a file at the top of a crate is one of its licenses or notices. */
const isLicenseFile = (name) => /^(licen[cs]e|copying|notice|copyright|unlicense)/i.test(name);

/**
 * The third-party crates of the engine for a target: name, version, license expression, where its
 * source is, and the license files at the top of the crate (and in a LICENSES folder there).
 */
export async function rustCrates({ engine, target }) {
  const cargo = process.env.CARGO || 'cargo';
  const result = spawnSync(cargo, [
    'metadata', '--format-version', '1', '--locked', '--filter-platform', target,
    '--manifest-path', path.join(engine, 'Cargo.toml'),
  ], { cwd: engine, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, shell: false });
  if (result.error) throw new Error(`cargo metadata could not be run (${cargo}): ${result.error.message}`);
  if (result.status !== 0) throw new Error(`cargo metadata ended with ${result.status}:\n${result.stderr}`);
  const metadata = JSON.parse(result.stdout);
  const packages = new Map(metadata.packages.map((one) => [one.id, one]));
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const members = new Set(metadata.workspace_members);
  const root = metadata.packages.find((one) => one.name === ENGINE_PACKAGE && members.has(one.id));
  if (!root) throw new Error(`The workspace of ${engine} has no package ${ENGINE_PACKAGE}.`);

  // Normal dependencies only, for the target that the metadata was filtered for, and no
  // procedural macro, nor what is reached only through one.
  const isMacro = (id) => packages.get(id).targets.some((target) => target.kind.includes('proc-macro'));
  const reached = new Set([root.id]);
  const waiting = [root.id];
  while (waiting.length > 0) {
    for (const dependency of nodes.get(waiting.pop()).deps) {
      if (!dependency.dep_kinds.some((kind) => kind.kind === null)) continue;
      if (reached.has(dependency.pkg) || isMacro(dependency.pkg)) continue;
      reached.add(dependency.pkg);
      waiting.push(dependency.pkg);
    }
  }

  const crates = [];
  for (const id of reached) {
    if (members.has(id)) continue;
    const one = packages.get(id);
    const folder = path.dirname(one.manifest_path);
    const files = [];
    for (const entry of await readdir(folder, { withFileTypes: true })) {
      if (entry.isFile() && isLicenseFile(entry.name)) files.push(entry.name);
      if (entry.isDirectory() && /^licen[cs]es$/i.test(entry.name)) {
        for (const inner of await readdir(path.join(folder, entry.name), { withFileTypes: true })) {
          if (inner.isFile()) files.push(`${entry.name}/${inner.name}`);
        }
      }
    }
    if (one.license_file && !files.includes(one.license_file.replaceAll('\\', '/'))) files.push(one.license_file.replaceAll('\\', '/'));
    crates.push({
      name: one.name, version: one.version, license: one.license ?? null, authors: one.authors ?? [],
      repository: one.repository ?? null, registry: (one.source ?? '').startsWith('registry+'),
      folder, files: files.sort(),
    });
  }
  crates.sort((one, other) => one.name.localeCompare(other.name) || one.version.localeCompare(other.version));
  return crates;
}

/**
 * The full text of a license, for a crate that brings none of its own: taken from another crate of
 * the same list that does (the Apache License 2.0 from any LICENSE-APACHE that is the license itself;
 * any other from a crate under that license alone, with a single license file).
 */
async function licenseText(spdx, crates) {
  for (const one of crates) {
    for (const file of one.files) {
      if (spdx === 'Apache-2.0' && !/apache/i.test(file)) continue;
      if (spdx !== 'Apache-2.0' && (one.license !== spdx || one.files.length !== 1)) continue;
      const text = await readFile(path.join(one.folder, file), 'utf8');
      if (spdx === 'Apache-2.0' && !/Version 2\.0, January 2004/.test(text)) continue;
      return { text, from: `${one.name} ${one.version}, ${file}` };
    }
  }
  return null;
}

/** A line of a license text that says who holds the copyright ("Copyright (c) 2019 Someone", "Copyright 2020 ..."). */
export const BORROWED_COPYRIGHT = /^\s*copyright\s+(\(c\)|©|\d{4})/im;

/** Where the notices of the standard library of Rust are put, in the folder of the engine. */
export const RUST_LIBRARY_NOTICES = path.join('licenses', 'Rust', 'COPYRIGHT-library.html');

/**
 * The notices of the standard library of Rust as the toolchain of the engine brings them
 * (share/doc/rust/COPYRIGHT-library.html of its sysroot: the library's licenses, and those of the
 * crates that it is built from, with their texts). rustc runs in the engine's folder, so that its
 * rust-toolchain.toml holds; it is taken from RUSTC, else PATH.
 */
export function rustLibraryNotices(engine) {
  const rustc = process.env.RUSTC || 'rustc';
  const result = spawnSync(rustc, ['--print', 'sysroot'], { cwd: engine, encoding: 'utf8', timeout: 120_000, shell: false });
  if (result.error) throw new Error(`rustc could not be run (${rustc}): ${result.error.message}`);
  if (result.status !== 0) throw new Error(`rustc --print sysroot ended with ${result.status}:\n${result.stderr}`);
  const file = path.join(result.stdout.trim(), 'share', 'doc', 'rust', 'COPYRIGHT-library.html');
  if (!existsSync(file)) throw new Error(`The toolchain of the engine has no notices of the standard library of Rust: there is no ${file}.`);
  return file;
}

/**
 * Write the license files of the crates into <out>/licenses/crates, and answer the Markdown that
 * lists them. With `engine`, the notices of the standard library of Rust of its toolchain are
 * written into <out>/licenses/Rust too.
 * @param {{ crates: any[], out: string, engine?: string }} options
 */
export async function writeCrateNotices({ crates, out, engine }) {
  let library = null;
  if (engine) {
    const target = path.join(out, RUST_LIBRARY_NOTICES);
    await mkdir(path.dirname(target), { recursive: true });
    await copyFile(rustLibraryNotices(engine), target);
    library = RUST_LIBRARY_NOTICES.split(path.sep).join('/');
  }
  const root = path.join(out, 'licenses', 'crates');
  await rm(root, { recursive: true, force: true });
  await mkdir(root, { recursive: true });
  const rows = [];
  for (const one of crates) {
    const named = `${one.name}-${one.version}`;
    const folder = path.join(root, named);
    await mkdir(folder, { recursive: true });
    let shipped = one.files;
    let license = one.license ?? 'not stated';
    const override = OVERRIDES.get(one.name);
    if (override?.files) {
      if (one.files.length > 0) throw new Error(`${one.name} ${one.version} now brings license files of its own (${one.files.join(', ')}): take it out of the overrides of scripts/engine-notices.mjs.`);
      for (const file of override.files) {
        await copyFile(path.join(CRATE_LICENSES, one.name, file), path.join(folder, file));
      }
      await writeFile(path.join(folder, 'SOURCE.txt'), `${one.name} ${one.version} is published without a license file. Shipped here: ${override.source}.\n`);
      shipped = [...override.files, 'SOURCE.txt'];
    } else if (override?.only) {
      const missing = override.only.filter((file) => !one.files.includes(file));
      if (missing.length > 0) throw new Error(`${one.name} ${one.version} brings no ${missing.join(', ')}: see the overrides of scripts/engine-notices.mjs.`);
      for (const file of override.only) await copyFile(path.join(one.folder, file), path.join(folder, file));
      shipped = override.only;
      license = `${one.license}, used here under ${override.under}`;
    } else if (one.files.length > 0) {
      for (const file of one.files) {
        await mkdir(path.dirname(path.join(folder, file)), { recursive: true });
        await copyFile(path.join(one.folder, file), path.join(folder, file));
      }
    } else {
      // A crate published without a license file: the text of a license that its expression
      // offers, taken from another crate, with who wrote the crate.
      const offered = (one.license ?? '').split(/\s+OR\s+|\//).map((name) => name.replace(/[()]/g, '').trim());
      const chosen = offered.includes('Apache-2.0') ? 'Apache-2.0' : offered.length === 1 ? offered[0] : null;
      const found = chosen ? await licenseText(chosen, crates) : null;
      if (!found) throw new Error(`${one.name} ${one.version} brings no license file, and no text of ${one.license ?? 'its license'} was found among the other crates.`);
      // A text that names who holds the copyright names the authors of the other crate, not of this one.
      if (BORROWED_COPYRIGHT.test(found.text)) {
        throw new Error(`${one.name} ${one.version} brings no license file, and the text of ${chosen} of ${found.from} names its own copyright: give ${one.name} the text with its own authors in the overrides of scripts/engine-notices.mjs.`);
      }
      const head = [
        `${one.name} ${one.version} (${one.repository ?? `https://crates.io/crates/${one.name}`})`,
        `Authors: ${one.authors.join(', ') || 'not named'}`,
        `License: ${one.license}${chosen !== one.license ? `, used here under ${chosen}` : ''}.`,
        `The crate as published has no license file. The text of ${chosen} below is that of ${found.from}.`,
        '', '',
      ].join('\n');
      await writeFile(path.join(folder, `LICENSE-${chosen}.txt`), head + found.text);
      shipped = [`LICENSE-${chosen}.txt`];
    }
    if (one.name === 'nnnoiseless') {
      // Voice mode uses DenoiseState::new and the crate's built-in RnnModel, not a separately
      // downloaded model. Keep that provenance beside the crate's own COPYING in the package.
      const notice = 'MODEL-NOTICE.txt';
      await writeFile(path.join(folder, notice), [
        `Noise Reduction Voice mode uses the built-in neural-network weights from nnnoiseless ${one.version}.`,
        'The model is weights.rnn included by src/rnn.rs in that crate. Its source README describes',
        'this built-in model and the separate option of loading custom models. Clavilux uses the',
        'built-in model; no custom model is bundled. The crate\'s original license and copyright',
        'notices are included alongside this file.', '',
      ].join('\n'));
      shipped = [...shipped, notice];
    }
    const source = one.repository ?? `https://crates.io/crates/${one.name}`;
    rows.push(`| ${one.name} | ${one.version} | ${license} | ${source} | ${shipped.map((file) => `\`licenses/crates/${named}/${file}\``).join(', ')} |`);
  }
  return [
    `The engine is compiled from ${crates.length} crates of crates.io besides Clavilux's own (MIT), and with`,
    `the standard library of Rust (MIT OR Apache-2.0, https://github.com/rust-lang/rust)${library ? `, whose notices, with the texts of`
      + ` the licenses of the crates that it is built from, are \`${library}\` as its toolchain brings them` : ''}. Each crate's`,
    'license files are copied unchanged into `licenses/crates/<name>-<version>/`.',
    '',
    '| Crate | Version | License | Source | License files |',
    '| --- | --- | --- | --- | --- |',
    ...rows,
    '',
  ].join('\n');
}

// Run by itself: write the notices of the crates into the folder that --out names.
if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  const args = new Map();
  for (let index = 2; index < process.argv.length; index += 2) args.set(process.argv[index], process.argv[index + 1]);
  const out = args.get('--out');
  if (!out) throw new Error('Name the folder to write into with --out.');
  const engine = path.resolve(args.get('--engine') ?? path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'engine'));
  const crates = await rustCrates({ engine, target: args.get('--target') ?? hostTarget() });
  await mkdir(out, { recursive: true });
  await writeFile(path.join(out, 'RUST-CRATES.md'), `# Rust crates in the engine\n\n${await writeCrateNotices({ crates, out, engine })}`);
  console.log(`${crates.length} crates, written to ${path.resolve(out)}`);
}
