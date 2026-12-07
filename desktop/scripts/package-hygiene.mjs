// What a package must not bring, which scripts/try-package.mjs looks for in the whole of it:
//
// - the path of the checkout that it was made from, in any file (a compiled module of the Python, a
//   direct_url.json, a program built here), written with \ or /, as a file: address, or in UTF-16 as
//   Windows writes paths in programs;
// - in the files of the engine, the path of the crates of Cargo that it was built with (a panic of
//   Rust names the file of the crate that it is in, unless the build maps the path away with
//   --remap-path-prefix, as .github/workflows/desktop.yml does). The programs of others are not held
//   to it: the wheels of Python built with Rust on GitHub name the folders of their own builds;
// - a .pdb (the symbols of a program of Windows), a direct_url.json, a module of CPython's own tests;
// - in Columbina's own files (the page, the shell, its Python package), what looks like a key: of
//   OpenAI or DeepSeek (sk-...), of GitHub, of AWS, of Google, or a private key.
import { open, readdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { isTestModule } from './python-notices.mjs';

/** What looks like a key, in a file of text of Columbina's own. */
export const SECRET = /sk-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{22,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35}|-----BEGIN [A-Z ]*PRIVATE KEY-----/;

/** The spellings of a folder that a file may hold it by: as it is, with / or \, with the drive in either case, as a file: address. */
export function spellings(folder) {
  const forward = folder.replace(/\\/g, '/').replace(/\/+$/, '');
  const found = new Set([forward, forward.replace(/\//g, '\\')]);
  if (/^[A-Za-z]:/.test(forward)) {
    for (const one of [...found]) {
      found.add(one[0].toLowerCase() + one.slice(1));
      found.add(one[0].toUpperCase() + one.slice(1));
    }
  }
  const address = pathToFileURL(forward).href.replace(/\/+$/, '');
  found.add(address);
  found.add(address.replace(/^file:\/\/\/([A-Z]):/, (_all, drive) => `file:///${drive.toLowerCase()}:`));
  // A path of more than a few letters only: a short one would be found by chance.
  return [...found].filter((one) => one.length >= 8);
}

/**
 * Each spelling as the bytes that a file may hold it in: UTF-8, and UTF-16 of little endian.
 * @param {string[]} words
 */
export function needles(words) {
  return words.flatMap((word) => [Buffer.from(word, 'utf8'), Buffer.from(word, 'utf16le')]);
}

/** Every file under a folder, by its path from there, with / between the folders. */
async function filesUnder(root, folder = root) {
  const found = [];
  for (const entry of await readdir(folder, { withFileTypes: true })) {
    const location = path.join(folder, entry.name);
    if (entry.isDirectory()) found.push(...await filesUnder(root, location));
    else if (entry.isFile()) found.push(path.relative(root, location).split(path.sep).join('/'));
  }
  return found;
}

/** Whether a file holds any of these needles, read a piece at a time (a piece overlaps the one before by the longest needle). */
async function holds(file, wanted) {
  if (wanted.length === 0) return false;
  const longest = Math.max(...wanted.map((one) => one.length));
  const handle = await open(file, 'r');
  try {
    const size = 8 * 1024 * 1024;
    const buffer = Buffer.alloc(size + longest);
    let kept = 0;
    for (;;) {
      const { bytesRead } = await handle.read(buffer, kept, size, null);
      if (bytesRead === 0) return false;
      const piece = buffer.subarray(0, kept + bytesRead);
      if (wanted.some((one) => piece.includes(one))) return true;
      kept = Math.min(longest - 1, piece.length);
      piece.copy(buffer, 0, piece.length - kept);
    }
  } finally {
    await handle.close();
  }
}

/** Whether a file of the package is one of Columbina's own text, which is looked through for keys. */
export function isOwnText(name) {
  return /(^|\/)[Rr]esources\/app\/(dist\/(?!.*\.(png|jpe?g|webp|gif|mp4|woff2?|ico|icns)$)|electron\/|src\/|package\.json$)/.test(name)
    || /python\/(Lib|lib\/python3\.\d+)\/site-packages\/columbina\/.*\.(py|md|ya?ml|json|txt|toml)$/.test(name);
}

/**
 * What is wrong with the package in `root` (the folder of the zip: that of Columbina.exe, or of
 * Columbina.app), as sentences, or none. `checkout` is the folder of the repository that it was made
 * from, `cargo` the folders of the crates of Cargo (their registry and git checkouts) that its engine
 * was built with, and `engine` the folder of the engine from `root`.
 * @param {{ root: string, checkout: string, cargo?: string[], engine?: string }} options
 */
export async function hygieneProblems({ root, checkout, cargo = [], engine }) {
  const problems = [];
  const everywhere = needles(spellings(checkout));
  const inEngine = needles(cargo.flatMap(spellings));
  for (const name of await filesUnder(root)) {
    const base = path.posix.basename(name);
    if (/\.pdb$/i.test(base)) problems.push(`${name} is a file of symbols`);
    if (base === 'direct_url.json') problems.push(`${name} says where a package of the Python was installed from`);
    if (/(^|\/)python\//.test(name) && isTestModule(base)) problems.push(`${name} is a module of the tests of CPython`);
    const file = path.join(root, ...name.split('/'));
    const ofEngine = engine !== undefined && (name === engine || name.startsWith(`${engine}/`));
    if (await holds(file, ofEngine ? [...everywhere, ...inEngine] : everywhere)) {
      problems.push(`${name} names the folder that it was built in (${ofEngine ? 'the checkout or the crates of Cargo' : 'the checkout'})`);
    }
    if (isOwnText(name) && SECRET.test(await readFile(file, 'utf8'))) problems.push(`${name} holds what looks like a key`);
  }
  return problems;
}
