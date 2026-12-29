/**
 * What .github/workflows/desktop.yml holds to: the packages are tested as ci.yml tests the desktop,
 * bring the database of Lensfun and ONNX Runtime of pinned versions, and are published only when the
 * author allows it, with the source of their FFmpeg. The workflow is read as text; nothing is run.
 */
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';
import { ORT_VERSION } from '../electron/engine-bundle.mjs';
import { FFMPEG_WINDOWS_RELEASE, FFMPEG_WINDOWS_SOURCE as FFMPEG_SOURCE } from '../scripts/engine-notices.mjs';

const repository = fileURLToPath(new URL('../..', import.meta.url));
const read = (...parts: string[]) => readFile(path.join(repository, ...parts), 'utf8').then(text => text.replace(/\r\n/g, '\n'));

/** The steps of a job of the workflow, each from its name (or its `uses`) to the next. */
function stepsOf(workflow: string, job: string): string[] {
  const start = workflow.indexOf(`\n  ${job}:\n`);
  const rest = workflow.slice(start + 1);
  const end = rest.slice(1).search(/\n {2}[a-z]+:\n/);
  return (end < 0 ? rest : rest.slice(0, end + 1)).split(/\n {6}- /).slice(1);
}
const named = (steps: string[], name: string) => steps.findIndex(step => step.startsWith(`name: ${name}\n`));

it('tests the desktop as ci.yml does before it packages, without the tests of performance', async () => {
  const workflow = await read('.github', 'workflows', 'desktop.yml');
  const ci = await read('.github', 'workflows', 'ci.yml');
  const steps = stepsOf(workflow, 'package');
  for (const command of ['npx tsc --noEmit', 'npx vitest run --project unit']) {
    expect(ci).toContain(`run: ${command}`);
    const at = steps.findIndex(step => step.includes(`run: ${command}\n`));
    expect(at, command).toBeGreaterThan(-1);
    expect(at, command).toBeLessThan(named(steps, 'Package'));
  }
  expect(workflow).not.toMatch(/run: npm test\b/);
});

it('packages the database of Lensfun and ONNX Runtime of pinned versions, with the folders of the runner remapped out of the engine', async () => {
  const workflow = await read('.github', 'workflows', 'desktop.yml');
  const steps = stepsOf(workflow, 'package');
  const lensfun = await read('.github', 'scripts', 'lensfun.sh');
  const ort = await read('.github', 'scripts', 'onnxruntime.sh');
  expect(/^commit=([0-9a-f]{40})$/m.exec(lensfun)?.[1]).toBe('37238fcef563196fb798f6151cb9023968b26c40');
  expect(/^version=([\d.]+)$/m.exec(ort)?.[1]).toBe(ORT_VERSION.join('.'));
  for (const pin of ['sha256', 'library_sha256', 'licence_sha256', 'notices_sha256']) expect(ort, pin).toMatch(new RegExp(`^\\s*${pin}=[0-9a-f]{64}$`, 'm'));
  const fetched = [named(steps, 'The database of Lensfun'), named(steps, `ONNX Runtime ${ORT_VERSION.join('.')}`)];
  for (const at of fetched) {
    expect(at).toBeGreaterThan(-1);
    expect(at).toBeLessThan(named(steps, 'Package'));
  }
  expect(workflow).not.toMatch(/CLAVILUX_(LENSFUN_DB|ORT): none/);
  const build = steps[named(steps, 'Build the engine')];
  expect(build).toContain('--remap-path-prefix=$cargo_home=');
  // RUSTFLAGS takes the place of the rustflags of engine/.cargo/config.toml.
  expect(await read('engine', '.cargo', 'config.toml')).toContain('target-feature=+crt-static');
  expect(build).toContain('-C target-feature=+crt-static');
});

it('publishes only a release that the author allows, with the source of its FFmpeg', async () => {
  const workflow = await read('.github', 'workflows', 'desktop.yml');
  const release = workflow.slice(workflow.indexOf('\n  release:\n'));
  expect(release).toMatch(/\n {4}environment: desktop-release\n/);
  const steps = stepsOf(workflow, 'release');
  // The first step stops it unless the variable of the repository names the tag.
  expect(steps[0]).toContain('name: The release of this tag is allowed');
  expect(steps[0]).toContain('${{ vars.DESKTOP_RELEASE_ALLOWED }}');
  expect(steps[0]).toContain('"$ALLOWED" != "$GITHUB_REF_NAME"');
  expect(release).toContain(`FFMPEG_SOURCE: ${FFMPEG_SOURCE}`);
  expect(release).toMatch(/FFMPEG_SOURCE_SHA256: \S+/);
  expect(release).toContain(`gh release download ${FFMPEG_WINDOWS_RELEASE}`);
  expect(release).toContain('sha256sum --check --strict');
  const publish = steps[named(steps, 'Publish')];
  expect(publish.match(/"packages\/\$FFMPEG_SOURCE"/g)).toHaveLength(2);
  // And the source of LibRaw, of the version and the SHA-256 that .github/scripts/libraw.sh pins.
  expect(steps[named(steps, 'The source of LibRaw')]).toContain('source/.github/scripts/libraw.sh');
  expect(publish.match(/"\$LIBRAW_SOURCE"/g)).toHaveLength(2);
  const libraw = /^version=([\d.]+)$/m.exec(await read('.github', 'scripts', 'libraw.sh'))?.[1];
  expect(publish).toContain(`\`LibRaw-${libraw}.tar.gz\` on this page`);
  // The notes say where the source is, and claim nothing of the law.
  expect(publish).toContain(FFMPEG_SOURCE);
  expect(publish).toContain('LGPL-2.1-or-later');
  expect(publish).not.toMatch(/\b(licensed|authori[sz]ed|patent-free|compliant)\b/i);
  // The release is ready: FFmpeg is built from pinned sources, and the warning against tagging is gone.
  expect(workflow).not.toContain('DO NOT TAG');
  expect(workflow).toContain(`The packages bring FFmpeg built from pinned sources (the release ${FFMPEG_WINDOWS_RELEASE})`);
});
