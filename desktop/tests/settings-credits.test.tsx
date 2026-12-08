// @vitest-environment jsdom
import { cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BackgroundMusic } from '../src/BackgroundMusic';
import { Credits, MODELS, SOFTWARE } from '../src/app/Credits';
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
      .toBe('Columbina is made with the software and the data of others, each under its own license.');
    expect(credits.lastElementChild?.textContent)
      .toBe('Their whole notices and the texts of their licenses come with the application, beside its engine.');
  });

  it('name the software that the application brings, each with its licence and what it is used for', () => {
    render(sheet());
    expect(rows('credits-software').map(row => [row.name, row.licence])).toEqual([
      ['FFmpeg', 'LGPL-3.0-or-later'],
      ['OpenColorIO', 'BSD-3-Clause'],
      ['LibRaw', 'CDDL-1.0'],
      ['Lensfun', 'CC BY-SA 3.0'],
      ['ONNX Runtime', 'MIT'],
      ['Independent JPEG Group', 'IJG'],
    ]);
    const [ffmpeg, , , lensfun, , ijg] = rows('credits-software');
    expect(ffmpeg.said).toEqual(['Reads, writes and converts video and sound.']);
    // What the licence of the database of Lensfun asks to be said, and what that of the IJG does.
    expect(lensfun.said).toEqual([
      'Finds the corrections of a lens.',
      "Lens profiles from the Lensfun project's database, CC BY-SA 3.0.",
      'Changed files of the database would be released under the same license.',
    ]);
    expect(ijg.said).toContain('This software is based in part on the work of the Independent JPEG Group.');
  });

  it('name the models that are downloaded, each with its licence, and what the makers of each ask to be said', () => {
    render(sheet());
    expect(one('credits').querySelector('.credits-title')?.textContent).toBe('Models that are downloaded when they are first used');
    const models = rows('credits-models');
    expect(models.map(row => [row.name, row.licence])).toEqual([
      ['BlazeFace (MediaPipe)', 'Apache-2.0'],
      ['Face Landmarker (MediaPipe)', 'Apache-2.0'],
      ['Pose Landmarker (MediaPipe)', 'Apache-2.0'],
      ['Selfie Multiclass Segmentation (MediaPipe)', 'Apache-2.0'],
      ['MI-GAN', 'MIT'],
      ['EfficientSAM', 'Apache-2.0'],
      ['BiRefNet', 'MIT'],
      ['MODNet', 'Apache-2.0'],
      ['Real-ESRGAN', 'BSD-3-Clause'],
    ]);
    const migan = models.find(row => row.name === 'MI-GAN')!;
    expect(migan.said).toContain('MI-GAN was trained on the Places2 dataset, which its makers offer for non-commercial research and education only.');
    // The models that the Columbina project made ONNX of say so, as their licences ask of a changed work.
    for (const row of models.slice(0, 4)) {
      expect(row.said).toContain('Converted to ONNX from the models of MediaPipe by the Columbina project.');
    }
    expect(models.at(-1)!.said).toContain('Converted to ONNX from the models of Real-ESRGAN by the Columbina project.');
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
      'Columbina is made with the software and the data of others, each under its own license.',
      'Their whole notices and the texts of their licenses come with the application, beside its engine.',
      ...[...SOFTWARE, ...MODELS].flatMap(credit => [credit.use, ...(credit.notices ?? [])]),
    ]);
    expect(Object.keys(creditsHintsEn).filter(sentence => !said.has(sentence))).toEqual([]);
  });
});
