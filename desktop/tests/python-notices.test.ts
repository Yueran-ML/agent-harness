/**
 * The notices of the Python of a package (scripts/python-notices.mjs): which libraries a probe of the
 * Python finds, the refusal of those under the GPL, what is read of its packages, and the file that is
 * written. The probe and the packages are made up; no Python is run.
 */
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
  checkBuild, componentsOf, isTestModule, metadataOf, PROBE, PYTHON_BUILD, PYTHON_COMPONENTS, PYTHON_LICENCES, pythonNoticesText, readWheels,
  sameVersion, SYSTEM, withoutDirectUrl,
} from '../scripts/python-notices.mjs';

const folders: string[] = [];
afterEach(() => {
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
});

/** What a probe says of a Python that has these modules, with these versions. */
const probed = (modules: string[], versions: Record<string, string> = {}) => ({
  python: '3.12.13', modules: Object.fromEntries(modules.map(name => [name, true])), versions,
});

/** Every file under a folder, by its path from it with forward slashes. */
const filesUnder = (root: string, folder = root): string[] => readdirSync(folder, { withFileTypes: true }).flatMap(entry => (
  entry.isDirectory() ? filesUnder(root, path.join(folder, entry.name)) : [path.relative(root, path.join(folder, entry.name)).split(path.sep).join('/')]
));

describe('the libraries of the Python', () => {
  it('are those whose modules it has, each at the version that the build of its system carries', () => {
    const modules = ['_ssl', '_hashlib', 'zlib', '_decimal', 'pyexpat'];
    const windows = componentsOf(probed(modules, { OpenSSL: 'OpenSSL 3.5.6 7 Apr 2026', zlib: '1.3.1', 'mpdecimal (libmpdec)': '2.5.1', Expat: 'expat_2.7.4' }), 'win32');
    expect(windows.map(one => [one.name, one.version])).toEqual([
      ['OpenSSL', '3.5.6'],
      ['zlib', '1.3.1'],
      ['mpdecimal (libmpdec)', '2.5.1'],
      ['Expat', '2.7.4'],
    ]);
    // macOS has zlib of its own, and the libraries built for it are of other versions.
    const macos = componentsOf(probed(modules, { 'mpdecimal (libmpdec)': '4.0.0', Expat: 'expat_2.6.3' }), 'darwin');
    expect(macos.map(one => [one.name, one.build === SYSTEM ? SYSTEM : one.version])).toEqual([
      ['OpenSSL', '3.5.6'],
      ['zlib', SYSTEM],
      ['mpdecimal (libmpdec)', '4.0.0'],
      ['Expat', '2.6.3'],
    ]);
    // Tcl says its major and minor version only.
    expect(componentsOf(probed(['_tkinter'], { 'Tcl/Tk': '9.0' }), 'darwin').map(one => one.version)).toEqual(['9.0.3']);
  });

  it('are refused where a module says another version than the one whose licence is here, or none is pinned for the system', () => {
    expect(() => componentsOf(probed(['zlib'], { zlib: '1.3.2' }), 'win32')).toThrow('look up the versions');
    expect(() => componentsOf(probed(['pyexpat'], { Expat: 'expat_2.7.4' }), 'darwin')).toThrow('of 2.6.3');
    expect(() => componentsOf(probed(['_tkinter']), 'win32')).toThrow('no version and no text');
    expect(() => componentsOf(probed(['_curses']), 'win32')).toThrow('no version and no text');
    expect(() => componentsOf(probed(['_ssl']), 'linux')).toThrow('on linux');
    expect(sameVersion('OpenSSL 3.5.6 7 Apr 2026', '3.5.6')).toBe(true);
    expect(sameVersion('9.0', '9.0.3')).toBe(true);
    expect(sameVersion('9.1', '9.0.3')).toBe(false);
  });

  it('are refused where a module would bring code under the GPL', () => {
    expect(() => componentsOf(probed(['_gdbm']), 'darwin')).toThrow('under the GPL');
    expect(() => componentsOf(probed(['readline'], { readline: '8.2' }), 'darwin')).toThrow('not with libedit');
    expect(componentsOf(probed(['readline'], { readline: 'EditLine wrapper' }), 'darwin').map(one => one.name)).toEqual(['libedit']);
  });

  it('each have the licence file of their project at their version in the repository, and nothing else is there', () => {
    const named = new Set<string>();
    for (const one of PYTHON_COMPONENTS) {
      for (const build of Object.values(one.builds)) {
        if (typeof build === 'string') {
          expect(build).toBe(SYSTEM);
          continue;
        }
        expect(build.texts.length).toBeGreaterThan(0);
        for (const { file, url } of build.texts) {
          expect(file.split('/')[0].endsWith(`-${build.version}`)).toBe(true);
          expect(url).toMatch(/^(\S+ in )?https:\/\/\S+$/);
          expect(readFileSync(path.join(PYTHON_LICENCES, file), 'utf8').trim()).not.toBe('');
          named.add(file);
        }
      }
      for (const module of one.modules) expect(PROBE).toContain(`"${module}"`);
    }
    expect(PROBE).toContain('"_gdbm"');
    expect(filesUnder(PYTHON_LICENCES).sort()).toEqual([...named].sort());
  });

  it('are of the release of python-build-standalone that the file BUILD of the Python names', () => {
    const python = mkdtempSync(path.join(tmpdir(), 'columbina-python-'));
    folders.push(python);
    expect(() => checkBuild(python)).toThrow('no file BUILD');
    writeFileSync(path.join(python, 'BUILD'), '20260310');
    expect(() => checkBuild(python)).toThrow('release 20260310');
    writeFileSync(path.join(python, 'BUILD'), PYTHON_BUILD);
    expect(() => checkBuild(python)).not.toThrow();
  });
});

describe('what the package leaves out of the Python', () => {
  it('is the modules of its own tests', () => {
    for (const name of ['_testcapi.pyd', '_testinternalcapi.cp312-win_amd64.pyd', '_ctypes_test.pyd', 'xxlimited_35.pyd', '_xxtestfuzz.cpython-312-darwin.so']) {
      expect(isTestModule(name)).toBe(true);
    }
    for (const name of ['_ctypes.pyd', '_ssl.pyd', 'test.py', '_testcapi.py', 'pyexpat.cpython-312-darwin.so']) expect(isTestModule(name)).toBe(false);
  });

  it('is the line of direct_url.json in a RECORD', () => {
    const record = 'pkg/__init__.py,sha256=x,1\npkg-1.0.dist-info/direct_url.json,sha256=y,2\npkg-1.0.dist-info/RECORD,,\n';
    expect(withoutDirectUrl(record, 'pkg-1.0.dist-info')).toBe('pkg/__init__.py,sha256=x,1\npkg-1.0.dist-info/RECORD,,\n');
  });
});

describe('the packages installed in the Python', () => {
  it('are read from the headers of their METADATA, with the lines that continue a field', () => {
    const fields = metadataOf('Metadata-Version: 2.1\r\nName: thing\r\nLicense: MIT\r\n  and more\r\nClassifier: A\r\nClassifier: B\r\n\r\nName: body\r\n');
    expect(fields.get('name')).toEqual(['thing']);
    expect(fields.get('license')).toEqual(['MIT\nand more']);
    expect(fields.get('classifier')).toEqual(['A', 'B']);
  });

  it('are named with their licence and the licence files of their .dist-info, and those without one are named apart', () => {
    const site = mkdtempSync(path.join(tmpdir(), 'columbina-site-'));
    folders.push(site);
    const put = (info: string, files: Record<string, string>) => {
      for (const [name, text] of Object.entries(files)) {
        mkdirSync(path.dirname(path.join(site, info, name)), { recursive: true });
        writeFileSync(path.join(site, info, name), text);
      }
    };
    put('zeta-1.0.dist-info', { METADATA: 'Name: zeta\nVersion: 1.0\nLicense-Expression: MIT\n', 'licenses/LICENSE': 'zeta licence' });
    put('Alpha-2.0.dist-info', {
      METADATA: 'Name: Alpha\nVersion: 2.0\nClassifier: License :: OSI Approved :: BSD License\n', 'LICENSE.txt': 'alpha licence', RECORD: '',
    });
    put('bare-0.1.dist-info', { METADATA: 'Name: bare\nVersion: 0.1\nLicense: MIT\n' });
    mkdirSync(path.join(site, 'zeta'));
    const { wheels, unlicensed } = readWheels(site);
    expect(wheels.map(one => [one.name, one.version, one.licence, one.files.map(([name]) => name)])).toEqual([
      ['Alpha', '2.0', 'BSD License', ['LICENSE.txt']],
      ['bare', '0.1', 'MIT', []],
      ['zeta', '1.0', 'MIT', ['licenses/LICENSE']],
    ]);
    expect(unlicensed).toEqual(['bare 0.1']);
  });
});

describe('the notices of the Python', () => {
  it('name its version, its libraries with their texts, the C runtime where it is there, and its packages', () => {
    const components = componentsOf(probed(['zlib', '_lzma'], { zlib: '1.3.1' }), 'win32');
    const text = pythonNoticesText({
      python: '3.12.13', components,
      texts: { 'zlib-1.3.1/LICENSE': '﻿zlib text\r\n', 'xz-5.8.1/COPYING': 'xz summary', 'xz-5.8.1/COPYING.0BSD': '0BSD text' },
      vcruntime: true,
      wheels: [{ name: 'thing', version: '1.0', licence: undefined, files: [['LICENSE', 'thing text']] }],
    });
    expect(text).toContain(`CPython 3.12.13 of python-build-standalone\n${PYTHON_BUILD} (https://`);
    expect(text).toContain('vcruntime140.dll');
    expect(text).toContain(
      'zlib 1.3.1\nLicence: Zlib\nPage: https://zlib.net\nLicence file: https://raw.githubusercontent.com/madler/zlib/v1.3.1/LICENSE\n\nzlib text\n',
    );
    expect(text).toContain('\n--- COPYING ---\n\nxz summary\n\n--- COPYING.0BSD ---\n\n0BSD text\n');
    const system = pythonNoticesText({ python: '3.12.13', components: componentsOf(probed(['zlib']), 'darwin'), texts: {}, wheels: [] });
    expect(system).toContain('zlib\nPage: https://zlib.net\n\nThe library of the operating system itself');
    expect(text).toContain('Packages: 1');
    expect(text).toContain('thing 1.0\nLicence: not named in its METADATA\n\n--- LICENSE ---\n\nthing text\n');
    expect(text).not.toContain('\r');
    expect(text).not.toContain('﻿');
    expect(pythonNoticesText({ python: '3.12.13', components: [], texts: {}, wheels: [] })).not.toContain('vcruntime');
  });
});
