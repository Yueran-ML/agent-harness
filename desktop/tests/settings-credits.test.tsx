// @vitest-environment jsdom
import { cleanup, fireEvent, render } from '@testing-library/react';
import { readFileSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BackgroundMusic } from '../src/BackgroundMusic';
import { broughtSoftware, CLAVILUX_COPYRIGHT, Credits, FFMPEG_LICENCE, MODELS, SOFTWARE } from '../src/app/Credits';
import { Words } from '../src/app/locale';
import { Settings } from '../src/app/Settings';
import {
  creditsHintsEn, creditsHintsJa, creditsHintsZh, creditsLabelsEn, creditsLabelsJa, creditsLabelsZh,
} from '../src/messages/credits';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { gitHubWith, likeABrowser, modelsWith, workspaceWith } from './mounted';

// The assistants in Feishu and in WeCom are tried in page-assistant.test.tsx.
vi.mock('../src/useAssistant', async () => {
  const { noAssistant } = await import('./assistantAside');
  return { useAssistant: () => noAssistant };
});

beforeEach(likeABrowser);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found, ...more] = marked(name);
  if (!found || more.length > 0) throw new Error(`There is not exactly one "${name}" on the page.`);
  return found;
};
/** The rows of a list of the credits, each as its name, its licence and what it says. */
const rows = (list: string) => [...one(list).querySelectorAll('li')].map(row => ({
  name: row.querySelector('.credit-name')?.textContent,
  licence: row.querySelector('.credit-licence')?.textContent,
  said: [...row.querySelectorAll('p')].map(part => part.textContent),
}));

describe('the credits and licences', () => {
  const music = {
    hasTrack: false, name: undefined, localTrack: false, canRestoreLocal: false, busy: false, muted: false, setMuted: vi.fn(),
    playback: 'empty', problem: null, unkept: null, stands: 'none', play: vi.fn(), chooseFile: vi.fn(), remove: vi.fn(),
    restoreLocal: vi.fn(), fileInput: null,
  } as unknown as BackgroundMusic;
  const calls = {
    onTheme: vi.fn(), onSize: vi.fn(), onLanguage: vi.fn(), onPlayOpening: vi.fn(), onPlayNow: vi.fn(), onTellMe: vi.fn(),
    onCommand: vi.fn(), onClose: vi.fn(), onOpen: vi.fn(), onChooseModel: vi.fn(), onCheckingUpdates: vi.fn(), onSkip: vi.fn(),
    onChooseEffort: vi.fn(), onReasoning: vi.fn(),
  };
  const updates = { about: null, found: null, asking: false, checkNow: vi.fn() };
  const sheet = () => <Settings
    workspace={workspaceWith()} part="appearance" theme="moonveil" size="standard" language="system" shownLanguage="en" reasoning="none"
    playOpening={false} tellMe music={music} github={gitHubWith()} models={modelsWith()} updates={updates} checkingUpdates
    skipped={null} notKept={null} themeLibrary={{ themes: [], reload: vi.fn(), put: vi.fn() }} onThemePreview={vi.fn()} {...calls}
  />;
  beforeEach(() => { for (const call of Object.values(calls)) call.mockClear(); });

  it('end the settings, after what the application is', () => {
    render(sheet());
    const credits = one('credits');
    expect(credits.previousElementSibling).toBe(one('about'));
    expect(credits.nextElementSibling).toBeNull();
    expect(credits.querySelector('h3')?.textContent).toBe('Credits and licenses');
    expect(credits.querySelector('h3 + p')?.textContent)
      .toBe('Clavilux is made with the software and the data of others, each under its own license.');
    expect(credits.lastElementChild?.textContent)
      .toBe('Their whole notices and the texts of their licenses come with the application, in its folder of licenses.');
  });

  it('name the software that the application brings, each with its licence and what it is used for', () => {
    render(sheet());
    expect(rows('credits-software').map(row => [row.name, row.licence])).toEqual([
      ['FFmpeg', 'LGPL-2.1-or-later'],
      ['OpenColorIO', 'BSD-3-Clause'],
      ['LibRaw', 'CDDL-1.0'],
      ['Lensfun', 'CC BY-SA 3.0'],
      ['ONNX Runtime', 'MIT'],
      ['DirectX Shader Compiler', 'Windows SDK'],
      ['Signalsmith Stretch', 'MIT'],
      ['Independent JPEG Group', 'IJG'],
      ['Electron', 'MIT'],
      ['Chromium', 'BSD-3-Clause'],
      ['Python', 'PSF-2.0'],
    ]);
    const software = rows('credits-software');
    const named = (name: string) => software.find(row => row.name === name)!;
    expect(named('FFmpeg').said).toEqual(['Reads, writes and converts video and sound.']);
    // What the licence of the database of Lensfun asks to be said, and what that of the IJG does.
    expect(named('Lensfun').said).toEqual([
      'Finds the corrections of a lens.',
      "Lens profiles from the Lensfun project's database, CC BY-SA 3.0.",
      'Changed files of the database would be released under the same license.',
    ]);
    expect(named('Independent JPEG Group').said).toContain('This software is based in part on the work of the Independent JPEG Group.');
    expect(named('DirectX Shader Compiler').said)
      .toContain('It comes from the Windows SDK of Microsoft, whose terms for it are in the notices of the engine.');
  });

  it('name only what a package says it brings, with the licence of its FFmpeg', () => {
    const bundled = { ffmpeg: 'LGPL-2.1-or-later', dxc: false, lensfun: false, onnxruntime: true };
    expect(broughtSoftware(null)).toBe(SOFTWARE);
    const brought = broughtSoftware(bundled).map(credit => credit.name);
    expect(brought).not.toContain('Lensfun');
    expect(brought).not.toContain('DirectX Shader Compiler');
    expect(brought).toContain('ONNX Runtime');
    expect(brought).toHaveLength(SOFTWARE.length - 2);
    expect(broughtSoftware({ ...bundled, ffmpeg: 'LGPL-3.0-or-later' })[0].licence).toBe('LGPL-3.0-or-later');
    expect(FFMPEG_LICENCE).toBe('LGPL-2.1-or-later');
    render(<Credits onOpen={vi.fn()} bundled={{ ...bundled, onnxruntime: false }} />);
    expect(rows('credits-software').map(row => row.name)).not.toContain('ONNX Runtime');
  });

  it('name the models that are downloaded, each with its licence, and what the makers of each ask to be said', () => {
    render(sheet());
    expect(one('credits').querySelector('.credits-title')?.textContent).toBe('Models that are downloaded when they are first used');
    const models = rows('credits-models');
    expect(models.map(row => [row.name, row.licence])).toEqual([
      ['Breeze TTS 2', 'BreezeBlue Research and Non-Commercial License'],
      ['MI-GAN', 'MIT'],
      ['EfficientSAM', 'Apache-2.0'],
      ['BiRefNet', 'MIT'],
      ['MODNet', 'Apache-2.0'],
      ['Silero VAD', 'MIT'],
      ['VitTrack (OpenCV Zoo)', 'Apache-2.0'],
    ]);
    const migan = models.find(row => row.name === 'MI-GAN')!;
    expect(migan.said).toContain('MI-GAN was trained on the Places2 dataset, which its makers offer for non-commercial research and education only.');
  });

  it('say the copyright of Clavilux as its LICENSE does', () => {
    const licence = readFileSync('../LICENSE', 'utf8');
    expect(licence.split(/\r?\n/)).toContain(CLAVILUX_COPYRIGHT);
  });

  it('name downloadable registry models and the separately installed voice model', () => {
    // A model can be downloaded only where every one of its files is pinned by its SHA-256.
    type Entry = { id: string; licence: string; files: { sha256: string | null }[] };
    const registry: { models: Entry[] } = JSON.parse(readFileSync('../engine/crates/infer/src/models.json', 'utf8'));
    const pinned = registry.models.filter(model => model.files.every(file => typeof file.sha256 === 'string'));
    expect(MODELS.filter(credit => !credit.id)).toMatchObject([
      { name: 'Breeze TTS 2', licence: 'BreezeBlue Research and Non-Commercial License' },
    ]);
    const downloads = MODELS.filter(credit => credit.id);
    expect(downloads.map(credit => credit.id)).toEqual(pinned.map(model => model.id));
    for (const credit of downloads) {
      expect(pinned.find(model => model.id === credit.id)!.licence.startsWith(credit.licence)).toBe(true);
    }
  });

  it('open the page of what a name names in the browser of the system', () => {
    render(sheet());
    const lensfun = [...one('credits').querySelectorAll('button')].find(button => button.textContent === 'Lensfun')!;
    expect(lensfun.title).toBe('Open its page');
    fireEvent.click(lensfun);
    expect(calls.onOpen.mock.calls).toEqual([['https://lensfun.github.io']]);
    // Every page is one of the web, over https.
    for (const credit of [...SOFTWARE, ...MODELS]) expect(credit.page).toMatch(/^https:\/\/[^\s]+$/);
  });

  it('are said in Chinese and in Japanese, with the names and the licences as their makers write them', () => {
    for (const [messages, heading, notice] of [
      [zhCN, '致谢与许可', '镜头配置文件来自 Lensfun 项目的数据库，依据 CC BY-SA 3.0 许可。'],
      [ja, 'クレジットとライセンス', 'レンズプロファイルは Lensfun プロジェクトのデータベースのもので、CC BY-SA 3.0 のもとで提供されています。'],
    ] as const) {
      cleanup();
      render(<Words.Provider value={messages}><Credits onOpen={vi.fn()} /></Words.Provider>);
      expect(one('credits').querySelector('h3')?.textContent).toBe(heading);
      const lensfun = rows('credits-software')[3];
      expect([lensfun.name, lensfun.licence]).toEqual(['Lensfun', 'CC BY-SA 3.0']);
      expect(lensfun.said).toContain(notice);
    }
  });

  it('have each of their words in three languages, and say every sentence that they hold', () => {
    for (const table of [creditsLabelsZh, creditsLabelsJa]) expect(Object.keys(table)).toEqual(Object.keys(creditsLabelsEn));
    for (const table of [creditsHintsZh, creditsHintsJa]) expect(Object.keys(table)).toEqual(Object.keys(creditsHintsEn));
    // A label ends without a full stop, and a sentence with one.
    for (const table of [creditsLabelsEn, creditsLabelsZh, creditsLabelsJa]) {
      expect(Object.values(table).filter(text => /[.。]$/.test(text))).toEqual([]);
    }
    expect(Object.values(creditsHintsEn).filter(text => !text.endsWith('.'))).toEqual([]);
    for (const table of [creditsHintsZh, creditsHintsJa]) expect(Object.values(table).filter(text => !text.endsWith('。'))).toEqual([]);
    // No sentence is held that the list does not say.
    const said = new Set([
      'Clavilux is made with the software and the data of others, each under its own license.',
      'Their whole notices and the texts of their licenses come with the application, in its folder of licenses.',
      ...[...SOFTWARE, ...MODELS].flatMap(credit => [credit.use, ...(credit.notices ?? [])]),
    ]);
    expect(Object.keys(creditsHintsEn).filter(sentence => !said.has(sentence))).toEqual([]);
  });
});
