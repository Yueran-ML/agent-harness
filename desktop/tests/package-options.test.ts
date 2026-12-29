/**
 * What electron/package.mjs asks the packager for, and what it writes into the package beside it, on each system that packages
 * are made on. The packager, the programs that it runs and the disk are made up, so nothing is packaged.
 */
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// What the packager was asked for, what was written, and every step in its order.
const made = vi.hoisted(() => ({ options: [] as Record<string, unknown>[], written: new Map<string, string>(), steps: [] as string[] }));

vi.mock('@electron/packager', () => ({
  packager: vi.fn(async (options: Record<string, unknown>) => {
    made.options.push(options);
    made.steps.push('packager');
    return [];
  }),
}));
vi.mock('node:child_process', () => ({
  spawnSync: vi.fn((program: string, args: string[]) => {
    made.steps.push([program, ...args].join(' '));
    return { status: 0 };
  }),
}));
vi.mock('node:fs/promises', () => ({
  cp: vi.fn(async () => undefined),
  mkdir: vi.fn(async () => undefined),
  readdir: vi.fn(async () => []),
  readFile: vi.fn(async () => JSON.stringify({ version: '1.2.3' })),
  realpath: vi.fn(async (place: string) => place),
  rm: vi.fn(async () => undefined),
  stat: vi.fn(async () => ({})),
  writeFile: vi.fn(async (file: string, text: string) => {
    made.written.set(file, text);
    made.steps.push(`write ${file}`);
  }),
}));
vi.mock('../scripts/check-package-assets.mjs', () => ({ checkPackageAssets: vi.fn(async () => undefined) }));
vi.mock('../scripts/package-licences.mjs', () => ({
  gatherLicences: vi.fn(async ({ resources }: { resources: string }) => {
    made.steps.push(`licences ${resources}`);
    return {};
  }),
}));
vi.mock('../electron/engine-bundle.mjs', () => ({
  locateEngine: vi.fn(() => ({})),
  bundleEngine: vi.fn(async ({ resources }: { resources: string }) => ({ folder: `${resources}/engine`, code: [] })),
}));

const desktop = path.resolve(fileURLToPath(new URL('..', import.meta.url)));

beforeEach(() => {
  vi.spyOn(console, 'log').mockImplementation(() => {});
});
afterEach(() => {
  vi.restoreAllMocks();
});

/** Run electron/package.mjs as it runs on a system, and answer what it asked the packager for. */
async function packagedOn(platform: 'darwin' | 'win32'): Promise<Record<string, unknown>> {
  made.options.length = 0;
  made.written.clear();
  made.steps.length = 0;
  vi.resetModules();
  const was = { platform: Object.getOwnPropertyDescriptor(process, 'platform')!, arch: Object.getOwnPropertyDescriptor(process, 'arch')! };
  Object.defineProperty(process, 'platform', { ...was.platform, value: platform });
  Object.defineProperty(process, 'arch', { ...was.arch, value: platform === 'darwin' ? 'arm64' : 'x64' });
  try {
    await import('../electron/package.mjs');
  } finally {
    Object.defineProperty(process, 'platform', was.platform);
    Object.defineProperty(process, 'arch', was.arch);
  }
  expect(made.options).toHaveLength(1);
  return made.options[0];
}

describe('the package of macOS', () => {
  it('says in its Info.plist, and in Japanese and in Chinese beside it, why it reaches the local network', async () => {
    const options = await packagedOn('darwin');
    expect(options.extendInfo).toEqual({
      NSLocalNetworkUsageDescription: 'Clavilux uses the local network to reach the services that you set up there, '
        + 'such as a model service or a proxy on another computer.',
    });
    // In the folders of the languages that Electron brings, which macOS takes for Japanese and for Simplified Chinese.
    const resources = path.join(desktop, 'release', 'Clavilux-darwin-arm64', 'Clavilux.app', 'Contents', 'Resources');
    expect([...made.written]).toEqual([
      [
        path.join(resources, 'ja.lproj', 'InfoPlist.strings'),
        'NSLocalNetworkUsageDescription = "ローカルネットワーク上に設定したサービス（別のコンピューターで動くモデルのサービスやプロキシなど）に接続するために使います。";\n',
      ],
      [
        path.join(resources, 'zh_CN.lproj', 'InfoPlist.strings'),
        'NSLocalNetworkUsageDescription = "用于连接你在局域网里设置的服务，例如另一台电脑上的模型服务或代理。";\n',
      ],
    ]);
    // They are written after the packager and before the application is signed, so that its seal covers them.
    const writes = made.steps.flatMap((step, at) => (step.startsWith('write ') ? [at] : []));
    const signed = made.steps.findIndex(step => step.startsWith('codesign --force --deep --sign -'));
    expect(writes).toHaveLength(2);
    expect(Math.min(...writes)).toBeGreaterThan(made.steps.indexOf('packager'));
    expect(Math.max(...writes)).toBeLessThan(signed);
    // The licences are gathered into its resources after the packager, and before it is signed too.
    const licences = made.steps.indexOf(`licences ${resources}`);
    expect(licences).toBeGreaterThan(made.steps.indexOf('packager'));
    expect(licences).toBeLessThan(signed);
  });
});

describe('the package of Windows', () => {
  it('is asked of the packager as before, with nothing of macOS', async () => {
    const options = await packagedOn('win32');
    expect(Object.keys(options).sort()).toEqual([
      'appBundleId', 'appCategoryType', 'appCopyright', 'appVersion', 'arch', 'asar', 'buildVersion', 'dir', 'electronVersion', 'executableName', 'icon',
      'ignore', 'name', 'out', 'overwrite', 'platform', 'prune', 'win32metadata',
    ]);
    expect(options).toMatchObject({
      dir: desktop, out: path.join(desktop, 'release'), name: 'Clavilux', executableName: 'Clavilux', platform: 'win32', arch: 'x64',
      appBundleId: 'dev.clavilux.desktop', appCategoryType: 'public.app-category.developer-tools',
      win32metadata: { CompanyName: 'Clavilux', FileDescription: 'Clavilux agent workspace', ProductName: 'Clavilux' },
      asar: false, prune: false, overwrite: true,
    });
    expect(made.written.size).toBe(0);
    // Its licences are gathered into the resources of the package, after the packager.
    const resources = path.join(desktop, 'release', 'Clavilux-win32-x64', 'resources');
    expect(made.steps.indexOf(`licences ${resources}`)).toBeGreaterThan(made.steps.indexOf('packager'));
  });
});

describe('the files of the shell', () => {
  it('are all in the package, so that main.cjs finds every file that it loads', async () => {
    const ignore = (await packagedOn('win32')).ignore as (entry: string) => boolean;
    const shell = path.join(desktop, 'electron');
    const main = readFileSync(path.join(shell, 'main.cjs'), 'utf8');
    const loaded = new Set([
      ...[...main.matchAll(/require\('\.\/([^']+)'\)/g)].map((found) => found[1]),
      ...[...main.matchAll(/path\.join\(__dirname, '([^']+)'\)/g)].map((found) => found[1]),
      ...readdirSync(shell).filter((name) => name.endsWith('.cjs')),
    ]);
    expect(loaded.has('voice.cjs')).toBe(true);
    for (const name of loaded) expect(ignore(`/electron/${name}`), name).toBe(false);
  });
});
