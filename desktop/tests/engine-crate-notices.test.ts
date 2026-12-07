/**
 * The notices of the crates of the engine (scripts/engine-notices.mjs) where a crate is published
 * without a license file, and where the notices of the standard library of Rust are put. The crates
 * are made up in a folder of their own; no cargo or rustc is run.
 */
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { afterEach, expect, it } from 'vitest';
import { BORROWED_COPYRIGHT, RUST_LIBRARY_NOTICES, writeCrateNotices } from '../scripts/engine-notices.mjs';

const roots: string[] = [];
afterEach(async () => {
  await Promise.all(roots.splice(0).map(root => rm(root, { recursive: true, force: true })));
});

/** A crate in a folder of its own, with these license files. */
async function crate(root: string, name: string, license: string, files: Record<string, string>, authors: string[] = []) {
  const folder = path.join(root, name);
  await mkdir(folder, { recursive: true });
  for (const [file, text] of Object.entries(files)) await writeFile(path.join(folder, file), text);
  return { name, version: '1.0.0', license, authors, folder, files: Object.keys(files), repository: `https://example.org/${name}` };
}

it('borrows the text of a license for a crate without one only where the text names no holder of a copyright', async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), 'crate-notices-'));
  roots.push(root);
  const apache = await crate(root, 'apache-one', 'Apache-2.0', {
    'LICENSE-APACHE': 'Apache License\nVersion 2.0, January 2004\n\n   Copyright [yyyy] [name of copyright owner]\n',
  });
  const bare = await crate(root, 'bare', 'MIT OR Apache-2.0', {}, ['Someone <someone@example.org>']);
  const table = await writeCrateNotices({ crates: [apache, bare], out: path.join(root, 'out') });
  const borrowed = await readFile(path.join(root, 'out', 'licenses', 'crates', 'bare-1.0.0', 'LICENSE-Apache-2.0.txt'), 'utf8');
  expect(borrowed).toContain('Authors: Someone <someone@example.org>');
  expect(borrowed).toContain('The text of Apache-2.0 below is that of apache-one 1.0.0, LICENSE-APACHE.');
  // Without the folder of the engine, the standard library of Rust is named, and its notices are not copied.
  expect(table).toContain('the standard library of Rust (MIT OR Apache-2.0, https://github.com/rust-lang/rust). Each crate');
  expect(table).not.toContain('COPYRIGHT-library.html');

  const mit = await crate(root, 'mit-one', 'MIT', { LICENSE: 'MIT License\n\nCopyright (c) 2020 Other Author\n\nPermission is hereby granted...\n' });
  const bareMit = await crate(root, 'bare-mit', 'MIT', {}, ['Someone']);
  await expect(writeCrateNotices({ crates: [mit, bareMit], out: path.join(root, 'out-mit') })).rejects.toThrow('names its own copyright');
});

it('knows a line that names who holds a copyright', () => {
  for (const line of ['Copyright (c) 2019 Someone', 'copyright 2020 The Authors', '  Copyright © Someone']) expect(BORROWED_COPYRIGHT.test(line), line).toBe(true);
  for (const line of ['   Copyright [yyyy] [name of copyright owner]', 'the above copyright notice and this permission notice']) {
    expect(BORROWED_COPYRIGHT.test(line), line).toBe(false);
  }
  expect(RUST_LIBRARY_NOTICES.split(path.sep)).toEqual(['licenses', 'Rust', 'COPYRIGHT-library.html']);
});
