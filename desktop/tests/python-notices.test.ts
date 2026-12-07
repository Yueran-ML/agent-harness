/**
 * The notices of the Python of a package (scripts/python-notices.mjs): which libraries a probe of the
 * Python finds, the refusal of those under the GPL, what is read of its packages, and the file that is
 * written. The probe and the packages are made up; no Python is run.
 */
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
  componentsOf, isTestModule, metadataOf, PROBE, PYTHON_COMPONENTS, PYTHON_LICENCES, pythonNoticesText, readWheels, withoutDirectUrl,
} from '../scripts/python-notices.mjs';

const folders: string[] = [];
afterEach(() => {
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
});

/** What a probe says of a Python that has these modules, with these versions. */
const probed = (modules: string[], versions: Record<string, string> = {}) => ({
  python: '3.12.13', modules: Object.fromEntries(modules.map(name => [name, true])), versions,
});

describe('the libraries of the Python', () => {
  it('are those whose modules it has, each with the version that its module says', () => {
    const found = componentsOf(probed(['_ssl', '_hashlib', 'zlib', '_decimal'], { OpenSSL: 'OpenSSL 3.5.6 1 Jul 2025', zlib: '1.3.1' }));
    expect(found.map(one => [one.name, one.version])).toEqual([
      ['OpenSSL', 'OpenSSL 3.5.6 1 Jul 2025'],
      ['zlib', '1.3.1'],
      ['mpdecimal (libmpdec)', undefined],
    ]);
  });

  it('are refused where a module would bring code under the GPL', () => {
    expect(() => componentsOf(probed(['_gdbm']))).toThrow('under the GPL');
    expect(() => componentsOf(probed(['readline'], { readline: '8.2' }))).toThrow('not with libedit');
    expect(componentsOf(probed(['readline'], { readline: 'EditLine wrapper' })).map(one => one.name)).toEqual(['libedit']);
  });

  it('each have the text of its licence in the repository, and the probe asks of every one', () => {
    for (const one of PYTHON_COMPONENTS) {
      expect(existsSync(path.join(PYTHON_LICENCES, one.file))).toBe(true);
      expect(readFileSync(path.join(PYTHON_LICENCES, one.file), 'utf8').trim()).not.toBe('');
      for (const module of one.modules) expect(PROBE).toContain(`"${module}"`);
    }
    expect(PROBE).toContain('"_gdbm"');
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
    const components = componentsOf(probed(['zlib'], { zlib: '1.3.1' }));
    const text = pythonNoticesText({
      python: '3.12.13', components, texts: { 'zlib.txt': '﻿zlib text\r\n' }, vcruntime: true,
      wheels: [{ name: 'thing', version: '1.0', licence: undefined, files: [['LICENSE', 'thing text']] }],
    });
    expect(text).toContain('CPython 3.12.13 of python-build-standalone');
    expect(text).toContain('vcruntime140.dll');
    expect(text).toContain('zlib (1.3.1)\nLicence: Zlib\nPage: https://zlib.net\n\nzlib text\n');
    expect(text).toContain('Packages: 1');
    expect(text).toContain('thing 1.0\nLicence: not named in its METADATA\n\n--- LICENSE ---\n\nthing text\n');
    expect(text).not.toContain('\r');
    expect(text).not.toContain('﻿');
    expect(pythonNoticesText({ python: '3.12.13', components: [], texts: {}, wheels: [] })).not.toContain('vcruntime');
  });
});
