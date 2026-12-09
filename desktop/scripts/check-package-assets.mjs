import { readdir } from 'node:fs/promises';
import path from 'node:path';

const audioExtensions = new Set(['.mp3', '.m4a', '.aac', '.ogg', '.oga', '.opus', '.flac', '.wav', '.aiff', '.wma']);
const videoExtensions = new Set(['.mp4', '.webm', '.mov', '.mkv', '.avi']);
/** The artwork that Clavilux had under its old name, which no package may bring again. */
const retired = /^(moonlit-)?columbina/i;

/**
 * Look through the page of a package for what must not be in it: local music, any film (the opening
 * is drawn as it plays), and the old artwork.
 */
export async function checkPackageAssets(dist) {
  async function visit(directory) {
    for (const entry of await readdir(directory, { withFileTypes: true })) {
      const location = path.join(directory, entry.name);
      if (entry.isDirectory()) {
        await visit(location);
      } else {
        const extension = path.extname(entry.name).toLowerCase();
        if (audioExtensions.has(extension)) {
          throw new Error(`Local background music must not enter a public package: ${path.relative(dist, location)}`);
        }
        if (videoExtensions.has(extension)) {
          throw new Error(`No film belongs in the package, the opening is drawn as it plays: ${path.relative(dist, location)}`);
        }
        if (retired.test(entry.name)) {
          throw new Error(`The artwork of the old name must not enter a package: ${path.relative(dist, location)}`);
        }
      }
    }
  }
  await visit(dist);
}
