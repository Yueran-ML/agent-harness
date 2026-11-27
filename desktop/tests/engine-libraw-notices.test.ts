import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, expect, it } from 'vitest';
import {
  LENSFUN_ATTRIBUTION, LENSFUN_LICENCE_FILE, LENSFUN_SOURCE, LIBRAW_FILES, LIBRAW_SHA256, LIBRAW_SOURCE, LIBRAW_VERSION, locateLibraw,
  writeLensfunNotices, writeLibrawNotices,
} from '../scripts/engine-notices.mjs';

const desktop = fileURLToPath(new URL('..', import.meta.url));
const repository = path.resolve(desktop, '..');

const directories: string[] = [];
async function folder() {
  const directory = await mkdtemp(path.join(tmpdir(), 'columbina-libraw-'));
  directories.push(directory);
  return directory;
}
afterEach(async () => {
  await Promise.all(directories.splice(0).map(directory => rm(directory, { recursive: true, force: true })));
});

/** A source of LibRaw as its release unpacks: the version in libraw/libraw_version.h, and the files of its notices. */
async function source(version: string, files: readonly string[] = LIBRAW_FILES) {
  const directory = await folder();
  const [major, minor, patch] = version.split('.');
  await mkdir(path.join(directory, 'libraw'), { recursive: true });
  await writeFile(path.join(directory, 'libraw', 'libraw_version.h'), [
    '#ifndef __VERSION_H',
    '#define __VERSION_H',
    '',
    `#define LIBRAW_MAJOR_VERSION ${major}`,
    `#define LIBRAW_MINOR_VERSION ${minor}`,
    `#define LIBRAW_PATCH_VERSION ${patch}`,
    '',
  ].join('\r\n'));
  for (const file of files) await writeFile(path.join(directory, file), `The ${file} of LibRaw ${version}.\n`);
  return directory;
}

it('is of the version and the checksum that .github/scripts/libraw.sh fetches for every build of the engine', async () => {
  const script = await readFile(path.join(repository, '.github', 'scripts', 'libraw.sh'), 'utf8');
  expect(/^version=([\d.]+)/m.exec(script)?.[1]).toBe(LIBRAW_VERSION);
  expect(/^sha256=([0-9a-f]{64})/m.exec(script)?.[1]).toBe(LIBRAW_SHA256);
  expect(script).toContain('https://www.libraw.org/data/LibRaw-$version.tar.gz');
  expect(LIBRAW_SOURCE).toBe(`https://www.libraw.org/data/LibRaw-${LIBRAW_VERSION}.tar.gz`);
  for (const workflow of ['ci.yml', 'desktop.yml']) {
    const text = await readFile(path.join(repository, '.github', 'workflows', workflow), 'utf8');
    expect(text, workflow).toContain('.github/scripts/libraw.sh');
  }
});

it('tells in THIRD_PARTY_ENGINE.md of LibRaw, the CDDL it is used under, that it is unmodified and where its source is', async () => {
  const notice = await readFile(path.join(desktop, 'THIRD_PARTY_ENGINE.md'), 'utf8');
  expect(notice).toMatch(/^## LibRaw$/m);
  const section = notice.slice(notice.indexOf('## LibRaw'), notice.indexOf('## Signalsmith Stretch'));
  expect(section).toContain(`LibRaw ${LIBRAW_VERSION}`);
  expect(section).toContain(LIBRAW_SOURCE);
  expect(section).toContain(LIBRAW_SHA256);
  expect(section).toContain('CDDL');
  expect(section).toMatch(/\*\*Unmodified\.\*\*/);
  expect(section).toContain('engine/crates/libraw/src/shim.cpp');
  for (const file of LIBRAW_FILES) expect(section).toContain(`licenses/LibRaw/${file}`);
});

it('copies the licence and the copyright of LibRaw unchanged into licenses/LibRaw/ and lists it with its version', async () => {
  const from = await source(LIBRAW_VERSION);
  const out = await folder();
  const list = await writeLibrawNotices({ out, from });
  for (const file of LIBRAW_FILES) {
    const copied = path.join(out, 'licenses', 'LibRaw', file);
    expect(existsSync(copied), copied).toBe(true);
    expect(await readFile(copied, 'utf8')).toBe(await readFile(path.join(from, file), 'utf8'));
    expect(list).toContain(`\`licenses/LibRaw/${file}\``);
  }
  expect(list).toContain(`linked statically with LibRaw ${LIBRAW_VERSION}`);
  expect(list).toMatch(new RegExp(`^\\| LibRaw \\| ${LIBRAW_VERSION.replaceAll('.', '\\.')} \\| CDDL-1\\.0`, 'm'));
  expect(list).toContain(LIBRAW_SHA256);
});

it('takes the LibRaw of LIBRAW_DIR or --libraw=, of the version of the notices, with its licence and its copyright', async () => {
  const good = await source(LIBRAW_VERSION);
  expect(locateLibraw({ args: [], env: { LIBRAW_DIR: good } })).toEqual({ folder: good, version: LIBRAW_VERSION });
  expect(locateLibraw({ args: [`--libraw=${good}`], env: {} }).folder).toBe(good);

  expect(() => locateLibraw({ args: [], env: {} })).toThrow(/LIBRAW_DIR/);
  const older = await source('0.21.4');
  expect(() => locateLibraw({ args: [], env: { LIBRAW_DIR: older } })).toThrow(/0\.21\.4.*0\.22\.3|0\.22\.3.*0\.21\.4/);
  const lacking = await source(LIBRAW_VERSION, ['COPYRIGHT']);
  expect(() => locateLibraw({ args: [], env: { LIBRAW_DIR: lacking } })).toThrow(/LICENSE\.CDDL/);
  const empty = await folder();
  expect(() => locateLibraw({ args: [], env: { LIBRAW_DIR: empty } })).toThrow(/libraw_version\.h/);
});

// The database of Lensfun, whose lens profiles LibRaw's facts of a lens find, and which the package brings beside the engine.

it('tells in THIRD_PARTY_ENGINE.md of the database of Lensfun, its attribution, CC BY-SA 3.0, and that changed files would keep it', async () => {
  const notice = await readFile(path.join(desktop, 'THIRD_PARTY_ENGINE.md'), 'utf8');
  expect(notice).toMatch(/^## Lensfun$/m);
  const section = notice.slice(notice.indexOf('## Lensfun'), notice.indexOf('## ONNX Runtime'));
  expect(section).toContain(`${LENSFUN_ATTRIBUTION}.`);
  expect(section).toContain('Creative Commons Attribution-ShareAlike 3.0 Unported');
  expect(section).toContain(`licenses/Lensfun/${LENSFUN_LICENCE_FILE}`);
  expect(section).toContain('released under the same licence');
  expect(section).toContain(LENSFUN_SOURCE);
  expect(section).toContain('resources/lensfun/');
  expect(section).toContain('engine/crates/media/src/lens/lensfun.rs');
});

it('copies the licence of the database of Lensfun unchanged into licenses/Lensfun/ and says how many files of which commit are brought', async () => {
  const from = await folder();
  const licence = path.join(from, LENSFUN_LICENCE_FILE);
  await writeFile(licence, 'Creative Commons Legal Code\n\nAttribution-ShareAlike 3.0 Unported\n');
  const out = await folder();
  const revision = '37238fcef563196fb798f6151cb9023968b26c40';
  const list = await writeLensfunNotices({ out, licence, files: ['mil-canon.xml', 'slr-nikon.xml'], revision });
  const copied = path.join(out, 'licenses', 'Lensfun', LENSFUN_LICENCE_FILE);
  expect(await readFile(copied, 'utf8')).toBe(await readFile(licence, 'utf8'));
  expect(list).toContain(`${LENSFUN_ATTRIBUTION}.`);
  expect(list).toContain('brings 2 files of that database, unchanged, in `resources/lensfun/`');
  expect(list).toContain(`${LENSFUN_SOURCE}/tree/${revision}/data/db`);
  expect(list).toMatch(/^\| The database of Lensfun \| 2 \| CC-BY-SA-3\.0 \|/m);
  expect(list).toContain(`\`licenses/Lensfun/${LENSFUN_LICENCE_FILE}\``);
  // Of a checkout whose commit is not known, no commit is named.
  expect(await writeLensfunNotices({ out, licence, files: ['mil-canon.xml'], revision: undefined })).not.toContain('commit');
});
