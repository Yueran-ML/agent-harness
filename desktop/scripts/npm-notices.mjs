// The notices of the packages of npm that the build of the page bundles into dist/: written by the
// build itself (vite.config.ts, `npmNotices()`), from the modules that Rollup put into the files of
// the page, so that it names exactly the packages whose code or files the page carries, and none that
// were only installed (the tools of the build, the tests, Electron) or whose code was shaken out.
//
// A module lies in a package where its path goes through node_modules: the package is the folder after
// the last node_modules/ (two folders for a scoped one, @scope/name). The code that Vite itself puts
// into the page (the helper that preloads the chunks of a page, `\0vite/...`) is of the package vite.
// The fonts that a stylesheet of a package names are files of that package too.
//
// For each package, the notices file has its name, its version, its licence as its package.json names
// it, its page, and the whole text of every licence file in its folder (LICENSE, LICENCE, COPYING and
// NOTICE, with any ending). A package without any such file stops the build, so that no package is
// shipped without the text of its licence; a package whose licence file is elsewhere can be given it
// with `extra`.
//
// Run on its own, it says which packages a list of modules is of and writes their notices:
//   node scripts/npm-notices.mjs <node_modules> <file of module paths, one a line> [<out file>]
import { readdirSync, readFileSync, realpathSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** The name of the file of the notices, beside index.html in dist/. */
export const NOTICES_FILE = 'THIRD-PARTY-NOTICES.txt';

/** The files of a package that hold its licence or what its makers ask to be said. */
export const LICENCE_FILE = /^(licen[cs]e|copying|notice)([-._ ][^/\\]*)?$/i;

const SEGMENT = '/node_modules/';

/**
 * The folder of the package that a module of the build lies in, with forward slashes, or undefined for
 * a module of no package (the page's own, or one that a plugin makes). An id may begin with the \0 of
 * a module that a plugin makes from a file, and end with a query (`?commonjs-proxy`, `?url`).
 */
export function packageFolderOf(id) {
  const file = String(id).replace(/^\0+/, '').replace(/[?#].*$/s, '').replace(/\\/g, '/');
  const at = file.lastIndexOf(SEGMENT);
  if (at < 0) return undefined;
  const parts = file.slice(at + SEGMENT.length).split('/');
  const count = parts[0].startsWith('@') ? 2 : 1;
  if (parts.length <= count || parts.slice(0, count).some((part) => part === '' || part === '.' || part === '..')) return undefined;
  return file.slice(0, at + SEGMENT.length) + parts.slice(0, count).join('/');
}

/**
 * Whether a module is one that Vite itself puts into the page: its helpers (`\0vite/...`), and the
 * helpers of the CommonJS plugin of Rollup that it brings (`\0commonjsHelpers.js`), whose licence is
 * in that of vite.
 */
export function isViteHelper(id) {
  return /^\0*(vite\/|\/?@vite\/|commonjsHelpers\.js$)/.test(String(id));
}

/** The licence that a package.json names: its `license`, or the types of its old `licenses` list. */
export function licenceOf(manifest) {
  const { license, licenses } = manifest ?? {};
  if (typeof license === 'string' && license.trim()) return license.trim();
  if (license && typeof license.type === 'string') return license.type;
  if (Array.isArray(licenses)) {
    const types = licenses.map((one) => (typeof one === 'string' ? one : one?.type)).filter((one) => typeof one === 'string' && one);
    if (types.length > 0) return types.length === 1 ? types[0] : `(${types.join(' OR ')})`;
  }
  return undefined;
}

/** The page that a package.json names: its homepage, else its repository as an address. */
export function pageOf(manifest) {
  const { homepage, repository, name } = manifest ?? {};
  if (typeof homepage === 'string' && /^https?:\/\//.test(homepage)) return homepage;
  const given = typeof repository === 'string' ? repository : repository?.url;
  if (typeof given === 'string') {
    const url = given.replace(/^git\+/, '').replace(/^git:\/\//, 'https://').replace(/\.git$/, '');
    if (/^https?:\/\//.test(url)) return url;
    // The short form of npm, `owner/name` or `github:owner/name`.
    const short = /^(?:github:)?([\w.-]+\/[\w.-]+)$/.exec(given);
    if (short) return `https://github.com/${short[1]}`;
  }
  return typeof name === 'string' ? `https://www.npmjs.com/package/${name}` : undefined;
}

/**
 * What is known of the package in a folder: { folder, name, version, licence, page, files }, `files`
 * being its licence files as [name, text] in the order of their names.
 */
export function readPackage(folder) {
  const manifest = JSON.parse(readFileSync(path.join(folder, 'package.json'), 'utf8'));
  const files = readdirSync(folder, { withFileTypes: true })
    .filter((entry) => LICENCE_FILE.test(entry.name) && (entry.isFile() || (entry.isSymbolicLink() && statSync(path.join(folder, entry.name)).isFile())))
    .map((entry) => entry.name)
    .sort((a, b) => a.localeCompare(b, 'en'))
    .map((name) => [name, readFileSync(path.join(folder, name), 'utf8')]);
  return {
    folder, name: manifest.name, version: manifest.version, licence: licenceOf(manifest), page: pageOf(manifest), files,
  };
}

/**
 * The packages that these modules are of, read from their folders, once each (a package installed in
 * two places at one version is one), in the order of their names and versions. `vite` is the folder of
 * the package vite, for the helpers that it puts into the page. Answers { packages, unlicensed }:
 * `unlicensed` names those with no licence file.
 */
export function bundledPackages(ids, { vite } = {}) {
  const folders = new Set();
  let helpers = false;
  for (const id of ids) {
    if (isViteHelper(id)) helpers = true;
    const folder = packageFolderOf(id);
    if (folder) folders.add(folder);
  }
  if (helpers && vite) folders.add(vite.replace(/\\/g, '/'));
  const byKey = new Map();
  for (const folder of folders) {
    let real;
    try {
      real = realpathSync(folder);
    } catch {
      throw new Error(`The build took a module of ${folder}, which is not there to read its licence from.`);
    }
    const one = readPackage(real);
    if (typeof one.name !== 'string' || typeof one.version !== 'string') throw new Error(`${real}/package.json names no package and version.`);
    byKey.set(`${one.name}@${one.version}`, one);
  }
  const packages = [...byKey.values()].sort((a, b) => a.name.localeCompare(b.name, 'en') || a.version.localeCompare(b.version, 'en'));
  return { packages, unlicensed: packages.filter((one) => one.files.length === 0).map((one) => `${one.name}@${one.version}`) };
}

const RULE = '-'.repeat(78);

/** The text of the notices file of these packages, which ends with a new line. */
export function noticesText(packages) {
  const lines = [
    'Third-party software in the page of Columbina',
    '=============================================',
    '',
    'The page of the application (dist/ in resources/app) is built with Vite, which bundles into it',
    'the code and the files of the following packages of npm. Each is listed with its version, its',
    'licence as its package.json names it, its page, and the licence files that it comes with.',
    '',
    `Packages: ${packages.length}`,
    '',
  ];
  for (const one of packages) {
    lines.push(RULE, `${one.name} ${one.version}`, `Licence: ${one.licence ?? 'not named in its package.json'}`);
    if (one.page) lines.push(`Page: ${one.page}`);
    for (const [name, text] of one.files) {
      lines.push('', `--- ${name} ---`, '', text.replace(/\r\n?/g, '\n').replace(/\s+$/, ''));
    }
    lines.push('');
  }
  lines.push(RULE, '');
  return lines.join('\n');
}

/**
 * The plugin of the build that writes the notices: at the end of the build it takes every module that
 * Rollup kept after shaking the trees, and every file of a package that the build emitted (the fonts),
 * and emits dist/THIRD-PARTY-NOTICES.txt. A package with no licence file ends the build.
 * @returns {import('vite').Plugin}
 */
export function npmNotices() {
  let root = process.cwd();
  return {
    name: 'columbina-npm-notices',
    apply: 'build',
    configResolved(config) { root = config.root; },
    generateBundle(_options, bundle) {
      const ids = [];
      for (const id of this.getModuleIds()) {
        if (this.getModuleInfo(id)?.isIncluded !== false) ids.push(id);
      }
      for (const output of Object.values(bundle)) {
        if (output.type === 'asset') ids.push(...(output.originalFileNames ?? []).map((name) => path.resolve(root, name)));
      }
      const { packages, unlicensed } = bundledPackages(ids, { vite: path.join(root, 'node_modules', 'vite') });
      if (unlicensed.length > 0) this.error(`These packages of npm are bundled into the page and bring no licence file: ${unlicensed.join(', ')}.`);
      this.emitFile({ type: 'asset', fileName: NOTICES_FILE, source: noticesText(packages) });
    },
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [modules, list, out] = process.argv.slice(2);
  if (!modules || !list) {
    console.error('Usage: node scripts/npm-notices.mjs <node_modules> <file of module paths, one a line> [<out file>]');
    process.exit(2);
  }
  const ids = readFileSync(list, 'utf8').split(/\r?\n/).filter(Boolean);
  const { packages, unlicensed } = bundledPackages(ids, { vite: path.join(modules, 'vite') });
  const text = noticesText(packages);
  if (out) writeFileSync(out, text);
  console.log(`${packages.length} packages${unlicensed.length > 0 ? `; without a licence file: ${unlicensed.join(', ')}` : ''}`);
  if (unlicensed.length > 0) process.exit(1);
}
