import { copyFile, mkdir, rm } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { drawIcons } from './draw-icon.mjs';
import { drawPets } from './draw-pets.mjs';

const desktop = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/**
 * What an older build put into public/ and no build makes now: the film, the poster and the icon of
 * the artwork that Clavilux had under its old name. Left there, the page would bring them along.
 */
export const RETIRED_ASSETS = ['columbina-intro-extended.mp4', 'columbina-intro.mp4', 'moonlit-columbina.png', 'columbina-icon.png'];

/**
 * Make the assets of the page in `out` (public/ of the desktop folder): everything that is drawn is
 * drawn there, by code, for every build, and the repository keeps no picture of it. The icon, in
 * every size (scripts/draw-icon.mjs), and the pets (scripts/draw-pets.mjs); the opening is drawn as
 * it plays, by the page itself. ASSETS.md goes beside them as ASSET-NOTICES.txt.
 */
export async function prepareAssets(out = path.join(desktop, 'public')) {
  await mkdir(out, { recursive: true });
  for (const name of RETIRED_ASSETS) await rm(path.join(out, name), { force: true });
  const icons = drawIcons(out);
  const pets = drawPets(path.join(out, 'pets'));
  await copyFile(path.join(desktop, 'ASSETS.md'), path.join(out, 'ASSET-NOTICES.txt'));
  return { icons, pets };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { icons, pets } = await prepareAssets();
  console.log(`Drew the icon (${icons.length} files) and the pets ${pets.join(', ')}.`);
}
