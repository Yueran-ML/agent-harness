import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, expect, it } from 'vitest';
import { locateOrt, ORT_DLL, ORT_LICENCES, ORT_VERSION, ortIn, peImports, peMachine } from '../electron/engine-bundle.mjs';
import { ORT_SOURCE, writeOrtNotices } from '../scripts/engine-notices.mjs';

const desktop = fileURLToPath(new URL('..', import.meta.url));

const directories: string[] = [];
async function folder(files: Record<string, Buffer | string> = {}) {
  const directory = await mkdtemp(path.join(tmpdir(), 'columbina-ort-'));
  directories.push(directory);
  for (const [name, content] of Object.entries(files)) await writeFile(path.join(directory, name), content);
  return directory;
}
afterEach(async () => {
  await Promise.all(directories.splice(0).map(directory => rm(directory, { recursive: true, force: true })));
});

/**
 * A PE file of PE32+ with one section: made for `machine`, importing `imports` (its table of
 * imports at the address 0x1000, which the section holds from 0x400 of the file), and saying
 * `version` in a VS_FIXEDFILEINFO where one is given.
 */
function pe({ machine = 0x8664, version = [1, 32, 0, 0], imports = [] }: { machine?: number; version?: number[] | null; imports?: string[] } = {}) {
  const buffer = Buffer.alloc(0x1000);
  buffer.write('MZ', 0, 'latin1');
  const header = 0x80;
  buffer.writeUInt32LE(header, 0x3c);
  buffer.writeUInt32LE(0x4550, header);
  buffer.writeUInt16LE(machine, header + 4);
  // One section, and an optional header of PE32+ of 240 bytes.
  buffer.writeUInt16LE(1, header + 6);
  buffer.writeUInt16LE(240, header + 20);
  const optional = header + 24;
  buffer.writeUInt16LE(0x20b, optional);
  // Two directories: the exports (none) and the imports.
  buffer.writeUInt32LE(2, optional + 108);
  buffer.writeUInt32LE(0x1000, optional + 120);
  buffer.writeUInt32LE(20 * (imports.length + 1), optional + 124);
  // The section: its addresses from 0x1000, its bytes from 0x400 of the file.
  const section = optional + 240;
  buffer.writeUInt32LE(0x800, section + 8);
  buffer.writeUInt32LE(0x1000, section + 12);
  buffer.writeUInt32LE(0x800, section + 16);
  buffer.writeUInt32LE(0x400, section + 20);
  // One entry of 20 bytes a library, and one of nothing after them; their names from 0x1400.
  let name = 0x1400;
  imports.forEach((library, index) => {
    buffer.writeUInt32LE(name, 0x400 + index * 20 + 12);
    buffer.write(`${library}\0`, 0x400 + (name - 0x1000), 'latin1');
    name += library.length + 1;
  });
  if (version) {
    const [a, b, c, d] = version;
    const at = 0xe00;
    buffer.writeUInt32LE(0xfeef04bd, at);
    buffer.writeUInt32LE(0x00010000, at + 4);
    buffer.writeUInt32LE(((a << 16) | b) >>> 0, at + 8);
    buffer.writeUInt32LE(((c << 16) | d) >>> 0, at + 12);
  }
  return buffer;
}

/** A folder as the official zip of ONNX Runtime for Windows x64 lays out, its lib/ and its root laid flat. */
const official = (dll: Buffer = pe(), more: Record<string, string> = {}) => folder({
  [ORT_DLL]: dll,
  LICENSE: 'MIT License\n\nCopyright (c) Microsoft Corporation\n',
  'ThirdPartyNotices.txt': 'THIRD PARTY SOFTWARE NOTICES AND INFORMATION\n',
  ...more,
});

it('reads the machine that a PE file is made for, and the libraries that it imports', () => {
  expect(peMachine(pe())).toBe(0x8664);
  expect(peMachine(pe({ machine: 0xaa64 }))).toBe(0xaa64);
  expect(peImports(pe({ imports: ['KERNEL32.dll', 'MSVCP140.dll'] }))).toEqual(['KERNEL32.dll', 'MSVCP140.dll']);
  expect(peImports(pe())).toEqual([]);
  expect(() => peMachine(Buffer.alloc(0x100), 'x.dll')).toThrow(/x\.dll is not a PE file/);
});

it('packages without ONNX Runtime only when asked to, and else says what to do', async () => {
  expect(locateOrt({ args: ['--ort=none'], env: {} })).toHaveProperty('skipped');
  expect(locateOrt({ args: [], env: { COLUMBINA_ORT: 'NONE' } })).toHaveProperty('skipped');
  expect(() => locateOrt({ args: [], env: {} })).toThrow(/no ONNX Runtime named.*onnxruntime-win-x64-1\.32\.0\.zip.*--ort=none/s);
  const empty = await folder();
  expect(() => locateOrt({ args: [`--ort=${empty}`], env: {} })).toThrow(/will not do: there is no onnxruntime\.dll.*--ort=none/s);
});

it(`takes ONNX Runtime ${ORT_VERSION.join('.')} for x64 with its licence and its notices, of the folder or of the DLL named`, async () => {
  const given = await official();
  const found = locateOrt({ args: [`--ort=${given}`], env: {} });
  expect(found).toEqual({
    folder: given,
    version: ORT_VERSION.join('.'),
    dll: path.join(given, ORT_DLL),
    licences: ORT_LICENCES.map(name => [name, path.join(given, name)]),
    needs: [],
  });
  // As the engine takes COLUMBINA_ORT in development: the DLL itself names its folder.
  expect(locateOrt({ args: [], env: { COLUMBINA_ORT: path.join(given, ORT_DLL) } })).toEqual(found);
});

it('takes no ONNX Runtime that lacks a file, is of another version or machine, or is the build of DirectML', async () => {
  const withoutNotices = await folder({ [ORT_DLL]: pe(), LICENSE: 'MIT' });
  expect(ortIn(withoutNotices)).toEqual({ folder: withoutNotices, why: 'there is no ThirdPartyNotices.txt' });
  const older = await official(pe({ version: [1, 24, 4, 0] }));
  expect(ortIn(older)).toEqual({ folder: older, why: 'it is ONNX Runtime 1.24, and the package brings 1.32.0' });
  const arm = await official(pe({ machine: 0xaa64 }));
  expect(ortIn(arm)).toMatchObject({ why: expect.stringMatching(/machine 0xaa64, and not for x64/) });
  const directml = await official(pe({ imports: ['DirectML.dll', 'KERNEL32.dll'] }));
  expect(ortIn(directml)).toMatchObject({ why: expect.stringMatching(/imports DirectML\.dll: it is the build for DirectML/) });
  const broken = await official(Buffer.from('not a library'));
  expect(ortIn(broken)).toMatchObject({ why: expect.stringMatching(/is not a PE file that can be read/) });
});

it('reads the whole version from VERSION_NUMBER, and of the file version only its major and minor version', async () => {
  const unversioned = await official(pe({ version: null }), { VERSION_NUMBER: '1.32.0\n' });
  expect(ortIn(unversioned)).toMatchObject({ version: '1.32.0', needs: [] });
  const silent = await official(pe({ version: null }));
  expect(ortIn(silent)).toEqual({ folder: silent, why: 'onnxruntime.dll says no version, and no VERSION_NUMBER is beside it' });
  // Microsoft's builds put the date of the build in the other two parts of the file version.
  const dated = await official(pe({ version: [1, 32, 2611, 1409] }), { VERSION_NUMBER: '1.32.0\n' });
  expect(ortIn(dated)).toMatchObject({ version: '1.32.0', needs: [] });
  const datedAlone = await official(pe({ version: [1, 32, 2611, 1409] }));
  expect(ortIn(datedAlone)).toMatchObject({ version: '1.32.0', needs: [] });
  // The patch is for VERSION_NUMBER to say, and the DLL beside it is of the same major and minor version.
  const patched = await official(pe(), { VERSION_NUMBER: '1.32.1\n' });
  expect(ortIn(patched)).toEqual({ folder: patched, why: 'it is ONNX Runtime 1.32.1, and the package brings 1.32.0' });
  const mixed = await official(pe({ version: [1, 31, 0, 0] }), { VERSION_NUMBER: '1.32.0\n' });
  expect(ortIn(mixed)).toEqual({ folder: mixed, why: 'onnxruntime.dll is of ONNX Runtime 1.31, and the VERSION_NUMBER beside it says 1.32.0' });
});

it('tells what onnxruntime.dll loads that Windows does not bring', async () => {
  const given = await official(pe({ imports: ['KERNEL32.dll', 'MSVCP140.dll', 'VCRUNTIME140.dll', 'api-ms-win-crt-runtime-l1-1-0.dll'] }));
  expect(ortIn(given)).toMatchObject({ version: '1.32.0', needs: ['MSVCP140.dll', 'VCRUNTIME140.dll'] });
});

it('copies the licence and the notices of ONNX Runtime unchanged into licenses/ONNXRuntime/ and lists them with its version', async () => {
  const given = await official(pe({ imports: ['KERNEL32.dll', 'VCRUNTIME140.dll'] }));
  const ort = ortIn(given);
  expect(ort).toMatchObject({ version: '1.32.0', needs: ['VCRUNTIME140.dll'] });
  const out = await folder();
  const list = await writeOrtNotices({ out, ort });
  for (const name of ORT_LICENCES) {
    const copied = path.join(out, 'licenses', 'ONNXRuntime', name);
    expect(existsSync(copied), copied).toBe(true);
    expect(await readFile(copied, 'utf8')).toBe(await readFile(path.join(given, name), 'utf8'));
    expect(list).toContain(`\`licenses/ONNXRuntime/${name}\``);
  }
  expect(list).toContain('`onnxruntime/onnxruntime.dll` is ONNX Runtime 1.32.0 for the processor');
  expect(list).toContain(`${ORT_SOURCE}/releases/tag/v1.32.0`);
  expect(list).toMatch(/^\| ONNX Runtime \| 1\.32\.0 \| MIT \|/m);
  // What it loads besides, which the package does not bring.
  expect(list).toContain('It loads besides VCRUNTIME140.dll');
  expect(list).toContain('VCRUNTIME140.dll is of the Visual C++ Redistributable of Microsoft.');
});

it('tells in THIRD_PARTY_ENGINE.md of ONNX Runtime, its MIT licence, its notices, and that DirectML and the models are not in the package', async () => {
  const notice = await readFile(path.join(desktop, 'THIRD_PARTY_ENGINE.md'), 'utf8');
  expect(notice).toMatch(/^## ONNX Runtime$/m);
  const section = notice.slice(notice.indexOf('## ONNX Runtime'), notice.indexOf('## Rust crates'));
  expect(section).toContain('ONNX Runtime 1.32.0');
  expect(section).toContain('onnxruntime-win-x64-1.32.0.zip');
  expect(section).toContain('MIT License');
  for (const name of ORT_LICENCES) expect(section).toContain(`licenses/ONNXRuntime/${name}`);
  expect(section).toContain('https://github.com/microsoft/onnxruntime');
  expect(section).toContain('DirectML');
  expect(section).toContain('No model is in the package');
});
