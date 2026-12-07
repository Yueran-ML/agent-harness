/**
 * The notices of the packages of npm that the build bundles into the page (scripts/npm-notices.mjs):
 * which package a module of the build is of, what is read of a package, and the file that is written.
 * The packages are made up in a folder of their own.
 */
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
  bundledPackages, isViteHelper, LICENCE_FILE, licenceOf, NOTICES_FILE, noticesText, packageFolderOf, pageOf,
} from '../scripts/npm-notices.mjs';

const folders: string[] = [];
afterEach(() => {
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
});

/** A folder of node_modules with these packages, each a package.json and its files. */
function modules(packages: Record<string, { manifest: Record<string, unknown>; files?: Record<string, string> }>) {
  const root = mkdtempSync(path.join(tmpdir(), 'columbina-npm-'));
  folders.push(root);
  const nodeModules = path.join(root, 'node_modules');
  for (const [name, { manifest, files = {} }] of Object.entries(packages)) {
    const folder = path.join(nodeModules, ...name.split('/'));
    mkdirSync(folder, { recursive: true });
    writeFileSync(path.join(folder, 'package.json'), JSON.stringify(manifest));
    for (const [file, text] of Object.entries(files)) writeFileSync(path.join(folder, file), text);
  }
  return nodeModules.replace(/\\/g, '/');
}

describe('the package of a module', () => {
  it('is the folder after the last node_modules, two folders for a scoped one', () => {
    expect(packageFolderOf('/a/node_modules/react/index.js')).toBe('/a/node_modules/react');
    expect(packageFolderOf('C:\\a\\node_modules\\@scope\\name\\dist\\x.js')).toBe('C:/a/node_modules/@scope/name');
    expect(packageFolderOf('/a/node_modules/b/node_modules/c/x.js')).toBe('/a/node_modules/b/node_modules/c');
    expect(packageFolderOf('\0/a/node_modules/react/index.js?commonjs-proxy')).toBe('/a/node_modules/react');
  });

  it('is none for a module of the page, or for a path that names no package', () => {
    expect(packageFolderOf('/a/src/main.tsx')).toBeUndefined();
    expect(packageFolderOf('/a/node_modules/react')).toBeUndefined();
    expect(packageFolderOf('/a/node_modules/@scope/x')).toBeUndefined();
    expect(packageFolderOf('/a/node_modules/../x.js')).toBeUndefined();
  });

  it('is vite for the helpers that Vite puts into the page', () => {
    expect(isViteHelper('\0vite/preload-helper.js')).toBe(true);
    expect(isViteHelper('\0commonjsHelpers.js')).toBe(true);
    expect(isViteHelper('/a/src/vite.ts')).toBe(false);
  });
});

describe('what is read of a package', () => {
  it('names its licence by its license, or by the types of an old licenses list', () => {
    expect(licenceOf({ license: ' MIT ' })).toBe('MIT');
    expect(licenceOf({ license: { type: 'BSD-3-Clause' } })).toBe('BSD-3-Clause');
    expect(licenceOf({ licenses: [{ type: 'MIT' }, 'Apache-2.0'] })).toBe('(MIT OR Apache-2.0)');
    expect(licenceOf({})).toBeUndefined();
  });

  it('names its page by its homepage, else by its repository', () => {
    expect(pageOf({ homepage: 'https://react.dev' })).toBe('https://react.dev');
    expect(pageOf({ repository: { url: 'git+https://github.com/a/b.git' } })).toBe('https://github.com/a/b');
    expect(pageOf({ repository: 'github:a/b' })).toBe('https://github.com/a/b');
    expect(pageOf({ name: 'x' })).toBe('https://www.npmjs.com/package/x');
  });

  it('takes the files of its licence and notices, with any ending', () => {
    for (const name of ['LICENSE', 'LICENCE.md', 'license.txt', 'COPYING', 'NOTICE', 'LICENSE-MIT']) expect(LICENCE_FILE.test(name)).toBe(true);
    for (const name of ['README.md', 'licensed.js', 'package.json']) expect(LICENCE_FILE.test(name)).toBe(false);
  });
});

describe('the packages of a build', () => {
  it('are those of its modules, once each, in the order of their names, with vite for its helpers', () => {
    const root = modules({
      zeta: { manifest: { name: 'zeta', version: '1.0.0', license: 'MIT' }, files: { LICENSE: 'zeta licence\r\n', 'index.js': '' } },
      '@scope/alpha': { manifest: { name: '@scope/alpha', version: '2.0.0', license: 'ISC' }, files: { 'LICENSE.md': 'alpha licence' } },
      vite: { manifest: { name: 'vite', version: '7.0.0', license: 'MIT' }, files: { 'LICENSE.md': 'vite licence' } },
      installed: { manifest: { name: 'installed', version: '1.0.0', license: 'MIT' }, files: { LICENSE: 'only installed' } },
    });
    const { packages, unlicensed } = bundledPackages([
      `${root}/zeta/index.js`, `${root}/zeta/other.js?commonjs-proxy`, `${root}/@scope/alpha/x.js`, '/page/src/main.tsx', '\0vite/preload-helper.js',
    ], { vite: `${root}/vite` });
    expect(packages.map(one => `${one.name}@${one.version}`)).toEqual(['@scope/alpha@2.0.0', 'vite@7.0.0', 'zeta@1.0.0']);
    expect(unlicensed).toEqual([]);
    const text = noticesText(packages);
    expect(text).toContain('Packages: 3\n');
    expect(text).toContain('zeta 1.0.0\nLicence: MIT\nPage: https://www.npmjs.com/package/zeta\n\n--- LICENSE ---\n\nzeta licence\n');
    expect(text).not.toContain('only installed');
    expect(text).not.toContain('\r');
    expect(text.endsWith('\n')).toBe(true);
  });

  it('name those that bring no licence file, and stop on a module whose package is not there', () => {
    const root = modules({ bare: { manifest: { name: 'bare', version: '0.1.0', license: 'MIT' } } });
    expect(bundledPackages([`${root}/bare/x.js`]).unlicensed).toEqual(['bare@0.1.0']);
    expect(() => bundledPackages([`${root}/gone/x.js`])).toThrow('not there to read its licence from');
  });

  it('are written beside index.html', () => {
    expect(NOTICES_FILE).toBe('THIRD-PARTY-NOTICES.txt');
  });
});
