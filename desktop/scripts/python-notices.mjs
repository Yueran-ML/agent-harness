// The notices of the Python that a package brings (build/python, which scripts/prepare-python.mjs
// puts together), written beside it as THIRD-PARTY-NOTICES.txt and copied with it into the package.
//
// The interpreter of python-build-standalone brings LICENSE.txt: the licence of Python, the
// conditions of the C runtime of Microsoft on Windows, and those of bzip2 and Tcl/Tk. It brings no
// text of the other libraries that it is built with. Which of them this Python holds is asked of the
// Python itself: whether the module that each is linked into is there (built in, or a file of its
// own), and the version that the module says. Which version of each library the build of each
// system carries is pinned below (PYTHON_COMPONENTS), with the licence file of the project at that
// version, kept unchanged in the repository in licenses/python/<library>-<version>/ and named here
// with the address that it was taken from. A library that is found and has no text here for the
// system stops the packaging, and so does one whose module says another version than the one pinned,
// a Python of another release of python-build-standalone than PYTHON_BUILD, and a module that would
// bring a library under the GPL (the readline of GNU, gdbm). A library that the Python of macOS
// takes from macOS itself (zlib, ncurses, libedit) is named as such, without a text: the package
// does not bring it.
//
// Then the packages installed into it (its site-packages): for each, its name, its version, its
// licence as its METADATA names it, and the text of each licence file of its .dist-info. A package
// without one stops the packaging.
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** The folder of the texts of the licences of the libraries of the Python, in the repository. */
export const PYTHON_LICENCES = fileURLToPath(new URL('../licenses/python/', import.meta.url));

/** The name of the notices file, at the top of the folder of the Python. */
export const PYTHON_NOTICES_FILE = 'THIRD-PARTY-NOTICES.txt';

/**
 * The release of python-build-standalone whose CPython the package brings: uv 0.11.7, the version
 * that CI installs, fetches CPython 3.12.13 (scripts/prepare-python.mjs) from it, and writes its
 * name into the file BUILD of the Python. The versions of PYTHON_COMPONENTS are those of this
 * release, as its pythonbuild/downloads.py, cpython-windows/build.py, cpython-unix/targets.yml and
 * cpython-unix/build-cpython.sh at the tag 20260414 have them, and as the Python of Windows says
 * them where its modules say one. A Python of another release stops the packaging, until they are
 * looked up again.
 */
export const PYTHON_BUILD = '20260414';

/** A library that the Python of a system takes from the system itself, which the package does not bring. */
export const SYSTEM = 'system';

/** The licence file `file` of licenses/python/, taken unchanged from `url` (from its file `member` where that is an archive). */
const text = (file, url, member) => ({ file, url: member ? `${member} in ${url}` : url });

/** The same build of a library on Windows and on macOS. */
const both = (build) => ({ win32: build, darwin: build });

/**
 * The libraries that a Python of python-build-standalone may be built with, by the modules that they
 * are linked into, and their builds by system (process.platform): the version that the Python of
 * PYTHON_BUILD carries, and the licence file of the project at that version (`texts`), or SYSTEM.
 * On Windows, libffi is built from python/cpython-source-deps at 16fad4855b3d (libffi 3.4.2), and
 * mpdecimal and Expat are the copies in the source of CPython 3.12.13 (cpython-windows/build.py
 * builds mpdecimal of its own only from 3.13 on); Tcl/Tk is not there, since the package takes
 * _tkinter out of the Python of Windows. On macOS, zlib, ncurses and libedit are those of macOS
 * (cpython-unix/targets.yml builds none of them for aarch64-apple-darwin).
 */
export const PYTHON_COMPONENTS = [
  {
    name: 'OpenSSL', modules: ['_ssl', '_hashlib'], licence: 'Apache-2.0', page: 'https://www.openssl.org',
    builds: both({ version: '3.5.6', texts: [text('OpenSSL-3.5.6/LICENSE.txt', 'https://raw.githubusercontent.com/openssl/openssl/openssl-3.5.6/LICENSE.txt')] }),
  },
  {
    name: 'libffi', modules: ['_ctypes'], licence: 'MIT', page: 'https://sourceware.org/libffi/',
    builds: {
      win32: { version: '3.4.2', texts: [text('libffi-3.4.2/LICENSE', 'https://raw.githubusercontent.com/libffi/libffi/v3.4.2/LICENSE')] },
      darwin: { version: '3.4.6', texts: [text('libffi-3.4.6/LICENSE', 'https://raw.githubusercontent.com/libffi/libffi/v3.4.6/LICENSE')] },
    },
  },
  {
    name: 'SQLite', modules: ['_sqlite3'], licence: 'blessing (public domain)', page: 'https://www.sqlite.org',
    builds: both({ version: '3.50.4', texts: [text('SQLite-3.50.4/LICENSE.md', 'https://sqlite.org/src/raw?filename=LICENSE.md&ci=version-3.50.4')] }),
  },
  {
    name: 'liblzma of XZ Utils', modules: ['_lzma'], licence: '0BSD', page: 'https://tukaani.org/xz/',
    builds: both({
      version: '5.8.1',
      texts: [
        text('xz-5.8.1/COPYING', 'https://raw.githubusercontent.com/tukaani-project/xz/v5.8.1/COPYING'),
        text('xz-5.8.1/COPYING.0BSD', 'https://raw.githubusercontent.com/tukaani-project/xz/v5.8.1/COPYING.0BSD'),
      ],
    }),
  },
  {
    name: 'zlib', modules: ['zlib'], licence: 'Zlib', page: 'https://zlib.net',
    builds: { win32: { version: '1.3.1', texts: [text('zlib-1.3.1/LICENSE', 'https://raw.githubusercontent.com/madler/zlib/v1.3.1/LICENSE')] }, darwin: SYSTEM },
  },
  {
    name: 'mpdecimal (libmpdec)', modules: ['_decimal'], licence: 'BSD-2-Clause', page: 'https://www.bytereef.org/mpdecimal/',
    builds: {
      win32: { version: '2.5.1', texts: [text('mpdecimal-2.5.1/LICENSE.txt', 'https://www.bytereef.org/software/mpdecimal/releases/mpdecimal-2.5.1.tar.gz', 'mpdecimal-2.5.1/LICENSE.txt')] },
      darwin: { version: '4.0.0', texts: [text('mpdecimal-4.0.0/COPYRIGHT.txt', 'https://www.bytereef.org/software/mpdecimal/releases/mpdecimal-4.0.0.tar.gz', 'mpdecimal-4.0.0/COPYRIGHT.txt')] },
    },
  },
  {
    name: 'Expat', modules: ['pyexpat'], licence: 'MIT', page: 'https://libexpat.github.io',
    builds: {
      win32: { version: '2.7.4', texts: [text('expat-2.7.4/COPYING', 'https://raw.githubusercontent.com/libexpat/libexpat/R_2_7_4/expat/COPYING')] },
      darwin: { version: '2.6.3', texts: [text('expat-2.6.3/COPYING', 'https://raw.githubusercontent.com/libexpat/libexpat/R_2_6_3/expat/COPYING')] },
    },
  },
  {
    name: 'bzip2', modules: ['_bz2'], licence: 'bzip2-1.0.6', page: 'https://sourceware.org/bzip2/',
    builds: both({ version: '1.0.8', texts: [text('bzip2-1.0.8/LICENSE', 'https://sourceware.org/git/?p=bzip2.git;a=blob_plain;f=LICENSE;hb=bzip2-1.0.8')] }),
  },
  {
    name: 'Tcl/Tk', modules: ['_tkinter'], licence: 'TCL', page: 'https://www.tcl-lang.org',
    builds: {
      darwin: {
        version: '9.0.3',
        texts: [
          text('Tcl-9.0.3/license.terms', 'https://core.tcl-lang.org/tcl/raw?filename=license.terms&ci=core-9-0-3'),
          text('Tk-9.0.3/license.terms', 'https://core.tcl-lang.org/tk/raw?filename=license.terms&ci=core-9-0-3'),
        ],
      },
    },
  },
  { name: 'ncurses', modules: ['_curses'], licence: 'X11-distribute-modifications-variant', page: 'https://invisible-island.net/ncurses/', builds: { darwin: SYSTEM } },
  { name: 'libedit', modules: ['readline'], licence: 'BSD-3-Clause', page: 'https://thrysoee.dk/editline/', builds: { darwin: SYSTEM } },
];

/** Whether a file of compiled code is a module of CPython's own tests (_testcapi, _ctypes_test, xxlimited and the like), which the package leaves out. */
export function isTestModule(name) {
  return /^(_test\w*|_ctypes_test|_xxtestfuzz|xxlimited(_35)?|xxsubtype)(\.[\w.-]+)?\.(pyd|so)$/.test(name);
}

/**
 * The RECORD of a .dist-info without the line of its direct_url.json, which says where the package
 * was installed from: for a wheel built here, a path of the computer that built the package.
 */
export function withoutDirectUrl(record, info) {
  return record.split('\n').filter((line) => !line.startsWith(`${info}/direct_url.json,`)).join('\n');
}

/** The modules that would bring a library under the GPL into the package. */
const GPL_MODULES = ['_gdbm'];

/** What the Python is asked: which modules it has, and the versions of the libraries that they say. As JSON on one line. */
export const PROBE = `
import importlib.util, json, sys
names = ${JSON.stringify([...new Set([...PYTHON_COMPONENTS.flatMap((one) => one.modules), ...GPL_MODULES])])}
modules = {}
for name in names:
    try:
        modules[name] = importlib.util.find_spec(name) is not None
    except Exception:
        modules[name] = False
versions = {}
def put(name, read):
    try:
        versions[name] = str(read())
    except Exception:
        pass
put('OpenSSL', lambda: __import__('ssl').OPENSSL_VERSION)
put('SQLite', lambda: __import__('sqlite3').sqlite_version)
put('zlib', lambda: __import__('zlib').ZLIB_RUNTIME_VERSION)
put('mpdecimal (libmpdec)', lambda: __import__('decimal').__libmpdec_version__)
put('Expat', lambda: __import__('pyexpat').EXPAT_VERSION)
put('Tcl/Tk', lambda: __import__('_tkinter').TCL_VERSION)
put('ncurses', lambda: '.'.join(map(str, __import__('curses').ncurses_version)))
put('readline', lambda: __import__('readline')._READLINE_LIBRARY_VERSION)
print(json.dumps({'python': sys.version.split()[0], 'modules': modules, 'versions': versions}))
`;

/** Whether the version that a module says (`OpenSSL 3.5.6 7 Apr 2026`, `expat_2.7.4`, `9.0` of Tcl) is the version pinned. */
export function sameVersion(said, pinned) {
  return said.includes(pinned) || pinned.startsWith(`${said}.`);
}

/**
 * The libraries of the Python of `platform` that a probe found, each with its build there, as
 * [{ ...component, build, version }]: `build` the pinned build or SYSTEM, `version` the pinned
 * version (none of a library of the system). Throws where a module would bring code under the GPL,
 * where a library has no build pinned for the system, and where its module says another version.
 */
export function componentsOf(probe, platform = process.platform) {
  const has = (name) => probe?.modules?.[name] === true;
  const gpl = GPL_MODULES.filter(has);
  if (gpl.length > 0) throw new Error(`The Python of the package has ${gpl.join(', ')}, which would bring a library under the GPL into it.`);
  const readline = probe?.versions?.readline;
  if (has('readline') && readline !== undefined && !/editline|libedit/i.test(readline)) {
    throw new Error(`The module readline of the Python of the package is linked with ${readline}, and not with libedit: the readline of GNU is under the GPL.`);
  }
  return PYTHON_COMPONENTS.filter((one) => one.modules.some(has)).map((one) => {
    const build = one.builds[platform];
    if (build === undefined) {
      throw new Error(`The Python of the package has ${one.name} on ${platform}, for which no version and no text of its licence are pinned in PYTHON_COMPONENTS.`);
    }
    const said = probe.versions?.[one.name];
    if (build !== SYSTEM && said !== undefined && !sameVersion(said, build.version)) {
      throw new Error(`The Python of the package has ${one.name} ${said}, and the text of its licence in licenses/python/ is of ${build.version}: look up the versions of PYTHON_COMPONENTS again.`);
    }
    return { ...one, build, version: build === SYSTEM ? undefined : build.version };
  });
}

/** Throws unless the Python in `target` is of the release PYTHON_BUILD of python-build-standalone, as the file BUILD that uv writes into it says. */
export function checkBuild(target) {
  const file = path.join(target, 'BUILD');
  const build = existsSync(file) ? readFileSync(file, 'utf8').trim() : undefined;
  if (build !== PYTHON_BUILD) {
    throw new Error(`The Python of the package is of the release ${build ?? '(no file BUILD)'} of python-build-standalone, and the versions of its libraries in PYTHON_COMPONENTS are those of ${PYTHON_BUILD}: look them up again for this release.`);
  }
}

/** The fields of a METADATA file (the headers before its body), by name, each a list of its values. */
export function metadataOf(text) {
  const fields = new Map();
  let last;
  for (const line of text.replace(/\r\n?/g, '\n').split('\n')) {
    if (line === '') break;
    if (/^[ \t]/.test(line) && last) {
      const values = fields.get(last);
      values[values.length - 1] += `\n${line.trim()}`;
      continue;
    }
    const at = line.indexOf(':');
    if (at < 0) continue;
    last = line.slice(0, at).trim().toLowerCase();
    fields.set(last, [...(fields.get(last) ?? []), line.slice(at + 1).trim()]);
  }
  return fields;
}

/**
 * Every file under a folder, by its path from that folder with forward slashes, in order.
 * @returns {string[]}
 */
function filesUnder(root, folder = root) {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const location = path.join(folder, entry.name);
    return entry.isDirectory() ? filesUnder(root, location) : [path.relative(root, location).split(path.sep).join('/')];
  }).sort((a, b) => a.localeCompare(b, 'en'));
}

/** Whether a file of a .dist-info holds a licence: those in its licenses/ (of PEP 639), and LICENSE, COPYING, NOTICE and AUTHORS beside its METADATA. */
const isLicenceFile = (name) => name.startsWith('licenses/') || /^(licen[cs]e|copying|notice|authors)([-._ ][^/]*)?$/i.test(name);

/**
 * The packages installed in a site-packages, from their .dist-info: { name, version, licence, files },
 * `files` being their licence files as [path, text], in the order of their names. Answers { wheels, unlicensed }.
 */
export function readWheels(sitePackages) {
  const wheels = readdirSync(sitePackages).filter((name) => name.endsWith('.dist-info') && statSync(path.join(sitePackages, name)).isDirectory()).map((info) => {
    const folder = path.join(sitePackages, info);
    const fields = metadataOf(readFileSync(path.join(folder, 'METADATA'), 'utf8'));
    const classifiers = (fields.get('classifier') ?? []).filter((one) => one.startsWith('License ::')).map((one) => one.split('::').at(-1).trim());
    const named = fields.get('license-expression')?.[0] ?? fields.get('license')?.[0]?.split('\n')[0];
    const licence = named && named.length <= 120 ? named : classifiers.join(', ') || named?.slice(0, 120) || undefined;
    const files = filesUnder(folder).filter(isLicenceFile).map((name) => [name, readFileSync(path.join(folder, ...name.split('/')), 'utf8')]);
    return { name: fields.get('name')?.[0] ?? info, version: fields.get('version')?.[0] ?? '', licence, files };
  }).sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase(), 'en'));
  return { wheels, unlicensed: wheels.filter((one) => one.files.length === 0).map((one) => `${one.name} ${one.version}`) };
}

const RULE = '-'.repeat(78);
const plain = (text) => text.replace(/^﻿/, '').replace(/\r\n?/g, '\n').replace(/\s+$/, '');

/**
 * The text of the notices of the Python: its libraries with the texts of their licences (`texts`, by
 * their files in licenses/python/), the C runtime of Microsoft where it is beside it (`vcruntime`),
 * then its packages.
 */
export function pythonNoticesText({ python, build = PYTHON_BUILD, components, texts, vcruntime = false, wheels }) {
  const lines = [
    'Third-party software in the Python of Columbina',
    '===============================================',
    '',
    `The Python of the application (resources/python) is CPython ${python} of python-build-standalone`,
    `${build} (https://github.com/astral-sh/python-build-standalone). The licence of Python, and the terms of`,
    'what else its build brings that it names, are in LICENSE.txt beside this file. The libraries that',
    'it is built with are below, each with the licence file of its project at its version, and then the',
    'packages installed in it (Lib/site-packages), each with the licence files of its .dist-info.',
    '',
  ];
  if (vcruntime) {
    lines.push(
      'The C runtime of Microsoft (vcruntime140.dll, vcruntime140_1.dll) is Microsoft Distributable Code:',
      'see "Additional Conditions for this Windows binary build" in LICENSE.txt.',
      '',
    );
  }
  lines.push('Libraries', '=========', '');
  for (const one of components) {
    if (one.build === SYSTEM) {
      lines.push(RULE, one.name, `Page: ${one.page}`, '', 'The library of the operating system itself, which the Python is linked with; the package does not bring it.', '');
      continue;
    }
    lines.push(RULE, `${one.name} ${one.version}`, `Licence: ${one.licence}`, `Page: ${one.page}`);
    for (const { url } of one.build.texts) lines.push(`Licence file: ${url}`);
    for (const { file } of one.build.texts) {
      if (one.build.texts.length > 1) lines.push('', `--- ${path.posix.basename(file)} ---`);
      lines.push('', plain(texts[file]));
    }
    lines.push('');
  }
  lines.push(RULE, '', `Packages: ${wheels.length}`, '=========', '');
  for (const one of wheels) {
    lines.push(RULE, `${one.name} ${one.version}`, `Licence: ${one.licence ?? 'not named in its METADATA'}`);
    for (const [name, text] of one.files) lines.push('', `--- ${name} ---`, '', plain(text));
    lines.push('');
  }
  lines.push(RULE, '');
  return lines.join('\n');
}

/**
 * Ask the Python of `target` what it is built with, read its packages, and write its notices beside
 * it. `python` is its program and `library` its folder of the standard library. Answers the libraries
 * and the number of packages.
 */
export function writePythonNotices({ python, target, library, platform = process.platform }) {
  const result = spawnSync(python, ['-I', '-B', '-c', PROBE], { encoding: 'utf8', timeout: 120_000 });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`The Python of the package could not say what it is built with: ${result.stderr}`);
  const probe = JSON.parse(result.stdout.trim().split(/\r?\n/).at(-1));
  checkBuild(target);
  const components = componentsOf(probe, platform);
  const texts = {};
  for (const one of components) {
    if (one.build === SYSTEM) continue;
    for (const { file } of one.build.texts) {
      const location = path.join(PYTHON_LICENCES, ...file.split('/'));
      if (!existsSync(location)) throw new Error(`The Python of the package has ${one.name}, and there is no text of its licence in ${location}.`);
      texts[file] = readFileSync(location, 'utf8');
    }
  }
  const { wheels, unlicensed } = readWheels(path.join(library, 'site-packages'));
  if (unlicensed.length > 0) throw new Error(`These packages of the Python of the package bring no licence file: ${unlicensed.join(', ')}.`);
  const vcruntime = platform === 'win32' && existsSync(path.join(target, 'vcruntime140.dll'));
  writeFileSync(path.join(target, PYTHON_NOTICES_FILE), pythonNoticesText({ python: probe.python, components, texts, vcruntime, wheels }));
  return { components: components.map((one) => one.name), wheels: wheels.length };
}
