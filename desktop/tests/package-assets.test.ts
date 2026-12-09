import { existsSync } from 'node:fs';
import { mkdtemp, mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, expect, it } from 'vitest';
import { bundleLensfun, gitRevision, locateLensfun } from '../electron/engine-bundle.mjs';
import { checkPackageAssets } from '../scripts/check-package-assets.mjs';
import { ICON_FILE, ICON_SIZES, iconFileOf } from '../scripts/draw-icon.mjs';
import { prepareAssets, RETIRED_ASSETS } from '../scripts/prepare-assets.mjs';

const directories: string[] = [];
async function bundle() {
  const directory = await mkdtemp(path.join(tmpdir(), 'clavilux-package-'));
  directories.push(directory);
  return directory;
}
afterEach(async () => {
  await Promise.all(directories.splice(0).map(directory => rm(directory, { recursive: true, force: true })));
});

it('permits the icon, in its sizes, the pets and the notice', async () => {
  const directory = await bundle();
  await mkdir(path.join(directory, 'icons'));
  await mkdir(path.join(directory, 'pets', 'lumen'), { recursive: true });
  for (const name of ['clavilux-icon.png', 'icons/clavilux-16.png', 'icons/clavilux-256.png', 'pets/lumen/spritesheet.png', 'ASSET-NOTICES.txt']) {
    await writeFile(path.join(directory, name), 'fixture');
  }
  await expect(checkPackageAssets(directory)).resolves.toBeUndefined();
});

it('rejects local BGM even in a nested asset directory', async () => {
  const directory = await bundle();
  await mkdir(path.join(directory, 'music'));
  await writeFile(path.join(directory, 'music', 'somnias-a-luna.m4a'), 'fixture');
  await expect(checkPackageAssets(directory)).rejects.toThrow('must not enter a public package');
});

it('rejects any film, for the opening is drawn as it plays', async () => {
  for (const name of ['columbina-intro-extended.mp4', 'columbina-intro.mp4', 'opening.webm']) {
    const directory = await bundle();
    await writeFile(path.join(directory, name), 'fixture');
    await expect(checkPackageAssets(directory)).rejects.toThrow('No film belongs in the package');
  }
});

it('rejects the artwork of the old name that an older build left in public/', async () => {
  for (const name of ['moonlit-columbina.png', 'columbina-icon.png']) {
    const directory = await bundle();
    await writeFile(path.join(directory, name), 'fixture');
    await expect(checkPackageAssets(directory)).rejects.toThrow('artwork of the old name');
  }
});

it('draws the assets of the page, and takes away what an older build left there', async () => {
  const out = await bundle();
  for (const name of RETIRED_ASSETS) await writeFile(path.join(out, name), 'of an older build');
  const { icons, pets } = await prepareAssets(out);
  expect(icons).toEqual(expect.arrayContaining([ICON_FILE, ...ICON_SIZES.map(iconFileOf)]));
  for (const file of icons) expect((await readFile(path.join(out, file))).subarray(1, 4).toString()).toBe('PNG');
  expect(pets.length).toBeGreaterThan(0);
  expect(await readFile(path.join(out, 'ASSET-NOTICES.txt'), 'utf8')).toContain("drawn by Clavilux's own code");
  for (const name of RETIRED_ASSETS) expect(existsSync(path.join(out, name))).toBe(false);
  await expect(checkPackageAssets(out)).resolves.toBeUndefined();
}, 120_000);

// The database of Lensfun, which the package brings in resources/lensfun.

const LICENCE = 'Creative Commons Legal Code\n\nAttribution-ShareAlike 3.0 Unported\n';
const DATABASE = {
  'mil-canon.xml': '<lensdatabase version="2"/>',
  'slr-nikon.xml': '<lensdatabase version="2"><lens/></lensdatabase>',
  'lensfun-database.dtd': '<!ELEMENT lensdatabase ANY>',
};

/** A checkout of Lensfun as its repository lays it out: data/db with the files given, and docs/cc-by-sa-3.0.txt where it has its licence. */
async function checkout(files: Record<string, string> = DATABASE, licensed = true) {
  const directory = await bundle();
  await mkdir(path.join(directory, 'data', 'db'), { recursive: true });
  for (const [name, content] of Object.entries(files)) await writeFile(path.join(directory, 'data', 'db', name), content);
  if (licensed) {
    await mkdir(path.join(directory, 'docs'), { recursive: true });
    await writeFile(path.join(directory, 'docs', 'cc-by-sa-3.0.txt'), LICENCE);
  }
  return directory;
}

it('packages without the database of Lensfun only when asked to, and else says what to do', () => {
  expect(locateLensfun({ args: ['--lensfun=none'], env: {} })).toHaveProperty('skipped');
  expect(locateLensfun({ args: [], env: { CLAVILUX_LENSFUN_DB: 'None' } })).toHaveProperty('skipped');
  expect(() => locateLensfun({ args: [], env: {} })).toThrow(/no database of Lensfun named.*--lensfun=none/s);
});

it('takes the XML files of the database of a checkout of Lensfun with its licence, and no checkout without them', async () => {
  const given = await checkout();
  expect(locateLensfun({ args: [], env: { CLAVILUX_LENSFUN_DB: given } })).toEqual({
    folder: given,
    db: path.join(given, 'data', 'db'),
    files: ['mil-canon.xml', 'slr-nikon.xml'],
    licence: path.join(given, 'docs', 'cc-by-sa-3.0.txt'),
    revision: undefined,
  });
  // The argument before the variable.
  expect(locateLensfun({ args: [`--lensfun=${given}`], env: { CLAVILUX_LENSFUN_DB: 'none' } })).toHaveProperty('files');
  const unlicensed = await checkout(DATABASE, false);
  expect(() => locateLensfun({ args: [`--lensfun=${unlicensed}`], env: {} })).toThrow(/has no docs\/cc-by-sa-3\.0\.txt/);
  const empty = await checkout({});
  expect(() => locateLensfun({ args: [`--lensfun=${empty}`], env: {} })).toThrow(/holds no XML file/);
  const elsewhere = await bundle();
  expect(() => locateLensfun({ args: [`--lensfun=${elsewhere}`], env: {} })).toThrow(/has no data\/db/);
});

it('names the commit of a checkout where git can tell it, and none of a folder that is no checkout', async () => {
  const repository = path.resolve(fileURLToPath(new URL('..', import.meta.url)), '..');
  expect(gitRevision(repository)).toMatch(/^[0-9a-f]{40}$/);
  expect(gitRevision(await bundle())).toBeUndefined();
});

it('brings the XML files of the database into resources/lensfun and nothing else, in place of what was there', async () => {
  const resources = await bundle();
  await mkdir(path.join(resources, 'lensfun'));
  await writeFile(path.join(resources, 'lensfun', 'old.xml'), 'of a package made before');
  const lensfun = locateLensfun({ args: [`--lensfun=${await checkout()}`], env: {} });
  expect(await bundleLensfun({ resources, lensfun })).toEqual(['mil-canon.xml', 'slr-nikon.xml']);
  expect((await readdir(path.join(resources, 'lensfun'))).sort()).toEqual(['mil-canon.xml', 'slr-nikon.xml']);
  expect(await readFile(path.join(resources, 'lensfun', 'slr-nikon.xml'), 'utf8')).toBe(DATABASE['slr-nikon.xml']);
  // A package made without it has none, and keeps none of one made before.
  expect(await bundleLensfun({ resources, lensfun: locateLensfun({ args: ['--lensfun=none'], env: {} }) })).toEqual([]);
  expect(existsSync(path.join(resources, 'lensfun'))).toBe(false);
});
