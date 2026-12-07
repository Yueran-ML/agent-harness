// The notices of the Python that a package brings (build/python, which scripts/prepare-python.mjs
// puts together), written beside it as THIRD-PARTY-NOTICES.txt and copied with it into the package.
//
// The interpreter of python-build-standalone brings LICENSE.txt: the licence of Python, the
// conditions of the C runtime of Microsoft on Windows, and those of bzip2 and Tcl/Tk. It brings no
// text of the other libraries that it is built with. Which of them this Python holds is asked of the
// Python itself: whether the module that each is linked into is there (built in, or a file of its
// own), and the version that the module says. The text of each licence is kept in the repository, in
// licenses/python/. A library that is found and has no text here stops the packaging, and so does a
// module that would bring a library under the GPL (the readline of GNU, gdbm).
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

/** The libraries that a Python of python-build-standalone may be built with, by the modules that they are linked into. */
export const PYTHON_COMPONENTS = [
  { name: 'OpenSSL', modules: ['_ssl', '_hashlib'], licence: 'Apache-2.0', file: 'OpenSSL.txt', page: 'https://www.openssl.org' },
  { name: 'libffi', modules: ['_ctypes'], licence: 'MIT', file: 'libffi.txt', page: 'https://sourceware.org/libffi/' },
  { name: 'SQLite', modules: ['_sqlite3'], licence: 'blessing (public domain)', file: 'SQLite.txt', page: 'https://www.sqlite.org' },
  { name: 'liblzma of XZ Utils', modules: ['_lzma'], licence: '0BSD (public domain before 5.6.0)', file: 'xz.txt', page: 'https://tukaani.org/xz/' },
  { name: 'zlib', modules: ['zlib'], licence: 'Zlib', file: 'zlib.txt', page: 'https://zlib.net' },
  { name: 'mpdecimal (libmpdec)', modules: ['_decimal'], licence: 'BSD-2-Clause', file: 'mpdecimal.txt', page: 'https://www.bytereef.org/mpdecimal/' },
  { name: 'Expat', modules: ['pyexpat'], licence: 'MIT', file: 'expat.txt', page: 'https://libexpat.github.io' },
  { name: 'bzip2', modules: ['_bz2'], licence: 'bzip2-1.0.6', file: 'bzip2.txt', page: 'https://sourceware.org/bzip2/' },
  { name: 'Tcl/Tk', modules: ['_tkinter'], licence: 'TCL', file: 'Tcl-Tk.txt', page: 'https://www.tcl-lang.org' },
  { name: 'ncurses', modules: ['_curses'], licence: 'X11-distribute-modifications-variant', file: 'ncurses.txt', page: 'https://invisible-island.net/ncurses/' },
  { name: 'libedit', modules: ['readline'], licence: 'BSD-3-Clause', file: 'libedit.txt', page: 'https://thrysoee.dk/editline/' },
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

/**
 * The libraries of the Python that a probe found, each with its version where its module says one,
 * as [{ ...component, version }]. Throws where a module would bring code under the GPL.
 */
export function componentsOf(probe) {
  const has = (name) => probe?.modules?.[name] === true;
  const gpl = GPL_MODULES.filter(has);
  if (gpl.length > 0) throw new Error(`The Python of the package has ${gpl.join(', ')}, which would bring a library under the GPL into it.`);
  const readline = probe?.versions?.readline;
  if (has('readline') && readline !== undefined && !/editline|libedit/i.test(readline)) {
    throw new Error(`The module readline of the Python of the package is linked with ${readline}, and not with libedit: the readline of GNU is under the GPL.`);
  }
  return PYTHON_COMPONENTS.filter((one) => one.modules.some(has)).map((one) => ({ ...one, version: probe.versions?.[one.name] }));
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
 * file name), the C runtime of Microsoft where it is beside it (`vcruntime`), then its packages.
 */
export function pythonNoticesText({ python, components, texts, vcruntime = false, wheels }) {
  const lines = [
    'Third-party software in the Python of Columbina',
    '===============================================',
    '',
    `The Python of the application (resources/python) is CPython ${python} of python-build-standalone`,
    '(https://github.com/astral-sh/python-build-standalone). The licence of Python, and the terms of',
    'what else its build brings that it names, are in LICENSE.txt beside this file. The libraries that',
    'it is built with are below, each with the text of its licence, and then the packages installed in',
    'it (Lib/site-packages), each with the licence files of its .dist-info.',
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
    lines.push(RULE, `${one.name}${one.version ? ` (${one.version})` : ''}`, `Licence: ${one.licence}`, `Page: ${one.page}`, '', plain(texts[one.file]), '');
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
  const components = componentsOf(probe);
  const texts = {};
  for (const one of components) {
    const file = path.join(PYTHON_LICENCES, one.file);
    if (!existsSync(file)) throw new Error(`The Python of the package has ${one.name}, and there is no text of its licence in ${file}.`);
    texts[one.file] = readFileSync(file, 'utf8');
  }
  const { wheels, unlicensed } = readWheels(path.join(library, 'site-packages'));
  if (unlicensed.length > 0) throw new Error(`These packages of the Python of the package bring no licence file: ${unlicensed.join(', ')}.`);
  const vcruntime = platform === 'win32' && existsSync(path.join(target, 'vcruntime140.dll'));
  writeFileSync(path.join(target, PYTHON_NOTICES_FILE), pythonNoticesText({ python: probe.python, components, texts, vcruntime, wheels }));
  return { components: components.map((one) => one.name), wheels: wheels.length };
}
