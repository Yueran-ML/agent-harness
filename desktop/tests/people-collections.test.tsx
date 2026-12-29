// @vitest-environment jsdom
/**
 * The people of a project and the collections of the media pool (spec of the video AI round, §13.2–§13.4 and §17.6): the words
 * of `messages/people.ts`; the actions of the AI Tools menus (Analyze clips for people, People, Audio Classification's Analyze and
 * Clear Classification with its question); the class of a sound set by hand; the People and Audio Category columns of the pool;
 * the badges of a medium and its Audio Category cell; the names, roles and faces of People Management; and the Collections with
 * the editor of their smart bins. Every part is mounted on a bridge of the test's, which answers what the engine would.
 *
 * No bound below is a guess: every number that a test expects is one that it gave (a count of media or of faces, a revision that
 * the bridge answered).
 */
import { act, cleanup, configure, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { zhCN } from '../src/messages/zh-CN';
import {
  PEOPLE_RULE_FIELDS, PEOPLE_RULE_TESTS, peopleHintsEn, peopleHintsJa, peopleHintsZh, peopleLabelsEn, peopleLabelsJa, peopleLabelsZh,
} from '../src/messages/people';
import { poolEn, type PoolText } from '../src/messages/pool';
import { AiContextOf, AiShellOf, type AiContext } from '../src/studio/ai/context';
import type { VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import { analyzePeople, classifySound, clearClassification, openPeople } from '../src/studio/ai/actions/people';
import type { Media, Project } from '../src/studio/engine';
import { AiBadges, SoundCell, soundTitle, transcriptStale } from '../src/studio/media/AiBadges';
import { Collections } from '../src/studio/media/Collections';
import { COLUMN_IDS, columnOf, peopleNames, type Said } from '../src/studio/media/columns';
import { found, MediaIndex, sortedBy, termsOf } from '../src/studio/media/search';
import { ClearClassificationAsk } from '../src/studio/people/asks';
import { asksMembers, autoCollections, categoryOf, membersOf } from '../src/studio/people/collections';
import { assignee, byMedia, draggedFaces, faceKey, facesDragData, FACES_DRAG, listedOf } from '../src/studio/people/listed';
import { cleanName, nameOps, namesOf, roleOps } from '../src/studio/people/naming';
import { PeopleWindow } from '../src/studio/people/PeopleWindow';
import { addBinOp, draftOf, draftProblem, newBinName, newRule, RULE_FIELDS, setBinOps, testsOf, withField, withTest } from '../src/studio/people/rules';
import { classByHand, clearOps, soundByHand, SOUND_CATEGORIES } from '../src/studio/people/sound';
import type { SmartBinsMembers, VideoJobAsk, VideoJobFinished } from '../src/studio/videoAiEngine';
import type { ProjectAi, SmartBin } from '../src/studio/videoAiModel';
import { composing } from './composing';
import { likeABrowser } from './mounted';
import { media as interview } from './timeline-fixture';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let turn = 0; turn < 20; turn++) await Promise.resolve(); });

// --- A project: three people (Ada and Cy named, one not), media with people and classes of sound, a recording, a still.

const ADA = 'pe-0000000a';
const NOBODY = 'pe-0000000b';
const CY = 'pe-0000000c';
const digestOf = (id: string) => id.padEnd(64, '0');
const shot = (id: string, name: string, fields: Partial<Media> = {}): Media => ({
  ...interview, id, name, path: `C:/media/${name}.mov`, identity: { ...interview.identity, digest: digestOf(id) }, ...fields,
});
const talk = shot('m1', 'Interview', { ai: {
  people: [ADA], sound: { category: 'dialogue', labels: ['Speech', 'Conversation'], model: 'yamnet/1' },
  transcript: { digest: 'b'.repeat(64), language: 'en', engine: 'qwen3_asr_06b/1+qwen3_aligner_06b/1', of: digestOf('m1') },
} });
const street = shot('m2', 'Street', { ai: { people: [ADA, CY], sound: { category: 'effect', labels: ['Siren'], model: 'yamnet/1' } } });
const theme = shot('m3', 'Theme', {
  facts: { duration: { ticks: 48000, scale: 48000 }, video: null, audio: { rate: 48000, channels: 2, codec: 'pcm' } },
  ai: { sound: { category: 'music', model: 'manual' } },
});
const still = shot('m4', 'Poster', {
  facts: { duration: { ticks: 1, scale: 25 }, video: { still: true, width: 4000, height: 3000, rate: { num: 25, den: 1 }, codec: 'png', bits: 8, rotation: 0 }, audio: null },
});
const AI: ProjectAi = { people: [{ id: ADA, name: 'Ada', role: 'Host' }, { id: NOBODY }, { id: CY, name: 'Cy' }] };
const projectOf = (ai: ProjectAi = AI, media: Media[] = [talk, street, theme, still]): Project => ({
  schema: 6, next_id: 10, bins: [], groups: [], media, timelines: [], ai,
});

// --- A bridge of the test's: each method answered by the test, a refusal where it answers `{refused}`.

type Answered = unknown | { refused: string };
type Answers = Partial<Record<string, (params: Record<string, unknown> | undefined) => Answered>>;
const isRefusal = (value: unknown): value is { refused: string } => value !== null && typeof value === 'object' && 'refused' in value;

function bridgeOf(answers: Answers = {}) {
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown) => {
    const answer = answers[method];
    const result = answer === undefined ? {} : answer(params);
    if (isRefusal(result)) return { ok: false as const, error: { code: -32602, message: result.refused, data: null } };
    return { ok: true as const, result };
  });
  const bridge = { call, onEvent: () => () => {} };
  const calls = (method: string) => call.mock.calls.filter(([each]) => each === method).map(([, params]) => params);
  return { bridge, call, calls };
}

/** The jobs of a context: each ask named `vj7`, and the ends that the test tells. */
function jobsOf() {
  const listeners = new Set<(finished: VideoJobFinished) => void>();
  const ask = vi.fn(async (_job: VideoJobAsk, _revision?: number): Promise<string | null> => 'vj7');
  const handle: VideoJobsHandle = {
    jobs: [], ask, cancel: vi.fn(), dismiss: vi.fn(), of: () => [],
    onFinished: (listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  const end = (job: string, outcome: VideoJobFinished['outcome']) => {
    for (const listener of [...listeners]) listener({ job, kind: 'people', subject: { media: ['m1'] }, outcome });
  };
  return { ask, handle, end, listening: () => listeners.size };
}

/** An AI context as the studio gives one, on a bridge of the test's, with what each part of it was asked. */
function contextOf(project: Project = projectOf(), answers: Answers = {}) {
  const { bridge, call, calls } = bridgeOf(answers);
  const jobs = jobsOf();
  const onProblem = vi.fn();
  const openWindow = vi.fn();
  const openSettings = vi.fn();
  const ctx: AiContext = { bridge, session: 1, revision: 5, project, onProblem, openWindow, openSettings, jobs: jobs.handle };
  return { ctx, call, calls, jobs, onProblem, openWindow, openSettings };
}

const english: Said = { text: (key: PoolText) => poolEn[key], timelines: [] };
const withPeople = (project: Project): Said => ({ ...english, people: peopleNames(project.ai?.people) });

describe('the words of people and of the collections', () => {
  const tables: [string, Readonly<Record<string, string>>, Readonly<Record<string, string>>, RegExp][] = [
    ['Chinese', peopleLabelsZh, peopleHintsZh, /[\u4e00-\u9fff]/], ['Japanese', peopleLabelsJa, peopleHintsJa, /[\u3040-\u30ff\u4e00-\u9fff]/],
  ];

  it.each(tables)('are all said in %s, none left as it is in English', (_name, labels, hints, written) => {
    expect(Object.keys(labels)).toEqual(Object.keys(peopleLabelsEn));
    expect(Object.keys(hints)).toEqual(Object.keys(peopleHintsEn));
    const said = [...Object.entries(labels), ...Object.entries(hints)];
    expect(said.filter(([key, text]) => text === key || !written.test(text))).toEqual([]);
  });

  it('end a sentence with a full stop in each language, and a label without one', () => {
    expect(Object.values(peopleHintsEn).filter(text => !text.endsWith('.'))).toEqual([]);
    expect([...Object.values(peopleHintsZh), ...Object.values(peopleHintsJa)].filter(text => !text.endsWith('。'))).toEqual([]);
    expect([...Object.values(peopleLabelsEn), ...Object.values(peopleLabelsZh), ...Object.values(peopleLabelsJa)].filter(text => /[.。]$/.test(text)))
      .toEqual([]);
  });

  it('name every field and every test that a rule offers', () => {
    expect(RULE_FIELDS.filter(field => !Object.hasOwn(PEOPLE_RULE_FIELDS, field))).toEqual([]);
    expect(RULE_FIELDS.flatMap(field => testsOf(field)).filter(test => !Object.hasOwn(PEOPLE_RULE_TESTS, test))).toEqual([]);
  });
});

describe('the actions of people and of classes of sound', () => {
  it('analyze the media chosen for people, and open People Management once the job is done', async () => {
    const { ctx, jobs, openWindow } = contextOf();
    analyzePeople(ctx, ['m1', 'm2']);
    await settle();
    expect(jobs.ask.mock.calls.map(([job]) => job)).toEqual([{ kind: 'people', media: ['m1', 'm2'] }]);
    expect(openWindow).not.toHaveBeenCalled();
    jobs.end('vj3', 'done');
    expect(openWindow).not.toHaveBeenCalled();
    jobs.end('vj7', 'done');
    expect(openWindow.mock.calls).toEqual([['people']]);
    expect(jobs.listening()).toBe(0);
  });

  it('open People Management where the job ended before the answer that names it was read, and not where it failed', async () => {
    const early = contextOf();
    analyzePeople(early.ctx, ['m1']);
    early.jobs.end('vj7', 'done');
    await settle();
    expect(early.openWindow.mock.calls).toEqual([['people']]);

    const failed = contextOf();
    analyzePeople(failed.ctx, ['m1']);
    await settle();
    failed.jobs.end('vj7', 'failed');
    expect(failed.openWindow).not.toHaveBeenCalled();
    expect(failed.jobs.listening()).toBe(0);
  });

  it('ask nothing of no media, classify the sound of the media chosen, and open People Management', async () => {
    const { ctx, jobs, openWindow } = contextOf();
    analyzePeople(ctx, []);
    classifySound(ctx, []);
    classifySound(ctx, ['m1', 'm3']);
    openPeople(ctx);
    await settle();
    expect(jobs.ask.mock.calls.map(([job]) => job)).toEqual([{ kind: 'classify_sound', media: ['m1', 'm3'] }]);
    expect(openWindow.mock.calls).toEqual([['people']]);
  });

  it('ask before Clear Classification, then take the class of each media chosen that has one away as one step', async () => {
    const { ctx, calls } = contextOf();
    render(<AiContextOf.Provider value={ctx}><ClearClassificationAsk /></AiContextOf.Provider>);
    await settle();
    act(() => { clearClassification(ctx, ['m4', 'm3', 'm1', 'gone']); });
    expect(screen.getByTestId('clear-classification-words').textContent)
      .toBe('The audio category and subcategories of 2 media items will be removed. Undo brings them back.');
    expect(calls('transaction.apply')).toEqual([]);
    fireEvent.click(screen.getByTestId('clear-classification-remove'));
    await settle();
    expect(calls('transaction.apply')).toEqual([{ revision: 5, ops: [{ op: 'set_media_ai', id: 'm1', sound: null }, { op: 'set_media_ai', id: 'm3', sound: null }] }]);
    expect(screen.queryByTestId('clear-classification-words')).toBeNull();
  });

  it('clear nothing where Cancel is chosen, where no media chosen has a class, or where nothing is mounted to ask', async () => {
    const { ctx, calls } = contextOf();
    clearClassification(ctx, ['m1']);
    await settle();
    expect(calls('transaction.apply')).toEqual([]);

    render(<AiContextOf.Provider value={ctx}><ClearClassificationAsk /></AiContextOf.Provider>);
    await settle();
    act(() => { clearClassification(ctx, ['m4']); });
    expect(screen.queryByTestId('clear-classification-words')).toBeNull();
    act(() => { clearClassification(ctx, ['m2']); });
    fireEvent.click(screen.getByTestId('clear-classification-cancel'));
    await settle();
    expect(screen.queryByTestId('clear-classification-words')).toBeNull();
    expect(calls('transaction.apply')).toEqual([]);
  });
});

describe('the class of a sound set by hand', () => {
  it('keeps its labels, is told by hand, and writes no labels where it had none', () => {
    expect(soundByHand(street, 'music')).toEqual({ op: 'set_media_ai', id: 'm2', sound: { category: 'music', labels: ['Siren'], model: 'manual' } });
    expect(classByHand(undefined, 'silence')).toEqual({ category: 'silence', model: 'manual' });
    expect(soundByHand(shot('m9', 'Plain'), 'dialogue')).toEqual({ op: 'set_media_ai', id: 'm9', sound: { category: 'dialogue', model: 'manual' } });
  });

  it('is no operation for the category the sound has, or for media of no sound', () => {
    expect(soundByHand(street, 'effect')).toBeNull();
    expect(soundByHand(still, 'music')).toBeNull();
  });

  it('is cleared of the media that have a class, in the order of the project', () => {
    expect(clearOps(projectOf(), ['m3', 'm4', 'm1'])).toEqual([{ op: 'set_media_ai', id: 'm1', sound: null }, { op: 'set_media_ai', id: 'm3', sound: null }]);
    expect(SOUND_CATEGORIES).toEqual(['dialogue', 'effect', 'music', 'silence', 'uncategorized']);
  });
});

describe('the People and Audio Category columns of the pool', () => {
  const project = projectOf();
  const said = withPeople(project);
  const media = project.media;
  const idsOf = (list: readonly Media[]) => list.map(each => each.id);

  it('stand after the slate, each named once, and say the people seen by their names and the category of the sound', () => {
    expect(COLUMN_IDS.slice(COLUMN_IDS.indexOf('take') + 1, COLUMN_IDS.indexOf('take') + 3)).toEqual(['people', 'sound']);
    expect(new Set(COLUMN_IDS).size).toBe(COLUMN_IDS.length);
    expect([english.text(columnOf('people').head), english.text(columnOf('sound').head)]).toEqual(['People', 'Audio Category']);
    expect(media.map(each => columnOf('people').cell(each, said))).toEqual(['Ada', 'Ada, Cy', '', '']);
    expect(media.map(each => columnOf('sound').cell(each, said))).toEqual(['Dialogue', 'Effect', 'Music', '']);
    // Without the names of the project, the People column says nothing.
    expect(columnOf('people').cell(street, english)).toBe('');
  });

  it('leave the people of no name out of the names that the pool knows', () => {
    expect([...peopleNames(project.ai?.people)]).toEqual([[ADA, 'Ada'], [CY, 'Cy']]);
    expect(namesOf(project, [CY, NOBODY, ADA])).toEqual(['Ada', 'Cy']);
  });

  it('are sorted by the names and by the order of the categories, and searched by what they say', () => {
    const index = new MediaIndex(said);
    expect(idsOf(sortedBy(index, media, { by: 'people', descending: false }))).toEqual(['m3', 'm4', 'm1', 'm2']);
    expect(idsOf(sortedBy(index, media, { by: 'sound', descending: false }))).toEqual(['m4', 'm1', 'm2', 'm3']);
    expect(idsOf(found(index, media, { terms: termsOf('cy'), field: 'people', kind: 'all' }))).toEqual(['m2']);
    expect(idsOf(found(index, media, { terms: termsOf('effect'), field: 'sound', kind: 'all' }))).toEqual(['m2']);
  });
});

describe('the badges of a medium and its Audio Category cell', () => {
  it('show the speech balloon of a transcript and the class of the sound, told with its subcategories', () => {
    render(<AiBadges media={talk} />);
    expect(screen.getByTestId('ai-badge-transcript').getAttribute('title')).toBe('Transcribed');
    expect(screen.getByTestId('ai-badge-sound').getAttribute('title')).toBe('Dialogue · Speech, Conversation');
    expect(screen.getByTestId('ai-badge-sound').dataset.category).toBe('dialogue');
  });

  it('say a transcript of another file and a class set by hand, and show nothing of media that holds neither', () => {
    const moved = { ...talk, identity: { ...talk.identity, digest: 'c'.repeat(64) } };
    expect([transcriptStale(talk), transcriptStale(moved), transcriptStale(street)]).toEqual([false, true, false]);
    render(<><AiBadges media={moved} /><AiBadges media={theme} /><AiBadges media={still} /></>);
    expect(screen.getByTestId('ai-badge-transcript').getAttribute('title')).toBe('Transcribed from another file');
    expect(screen.getByTestId('ai-badge-transcript').dataset.stale).toBe('true');
    expect(screen.getAllByTestId('ai-badge-sound').map(badge => badge.getAttribute('title'))).toEqual(['Dialogue · Speech, Conversation', 'Music · Set by hand']);
    expect(screen.getAllByTestId('ai-badge-sound').map(badge => badge.dataset.manual)).toEqual([undefined, 'true']);
    expect(screen.getAllByTestId('ai-badges').map(badges => badges.dataset.media)).toEqual(['m1', 'm3']);
    expect(soundTitle({ category: 'effect', labels: ['Siren', 'Dog'], model: 'manual' }, 'Effect', 'Set by hand')).toBe('Effect · Siren, Dog · Set by hand');
  });

  it('set the category of a sound by hand from the five, the one in force checked, its labels kept, as one step', async () => {
    const { ctx, calls } = contextOf();
    const shell = { bridge: ctx.bridge, session: 1, now: () => ctx };
    render(<AiShellOf.Provider value={shell}><SoundCell media={street} said={english} /></AiShellOf.Provider>);
    expect(screen.getByTestId('pool-sound').textContent).toBe('Effect');
    expect(screen.getByTestId('pool-sound').getAttribute('title')).toBe('Effect · Siren');
    fireEvent.click(screen.getByTestId('pool-sound-choose'));
    const items = screen.getAllByRole('menuitemcheckbox');
    expect(items.map(item => item.textContent)).toEqual(['Dialogue', '✓Effect', 'Music', 'Silence', 'Uncategorized']);
    fireEvent.click(screen.getByTestId('menu-sound-music'));
    await settle();
    expect(calls('transaction.apply')).toEqual([{ revision: 5, ops: [
      { op: 'set_media_ai', id: 'm2', sound: { category: 'music', labels: ['Siren'], model: 'manual' } },
    ] }]);
  });

  it('offer no choice of a category for media of no sound, or outside a studio', () => {
    const { ctx } = contextOf();
    const shell = { bridge: ctx.bridge, session: 1, now: () => ctx };
    render(<>
      <AiShellOf.Provider value={shell}><SoundCell media={still} said={english} /></AiShellOf.Provider>
      <SoundCell media={street} said={english} />
    </>);
    expect(screen.queryAllByTestId('pool-sound-choose')).toHaveLength(0);
    expect(screen.getAllByTestId('pool-sound').map(cell => cell.textContent)).toEqual(['', 'Effect']);
  });
});

describe('the names and roles of people', () => {
  const project = projectOf();

  it('write a name given a person of none with the People of the media they are seen in, in the order of the project', () => {
    expect(nameOps(project, NOBODY, '  Bea ', ['m2', 'm1'])).toEqual([
      { op: 'set_person', id: NOBODY, name: 'Bea' },
      { op: 'set_media_ai', id: 'm1', people: [ADA, NOBODY] },
      { op: 'set_media_ai', id: 'm2', people: [ADA, NOBODY, CY] },
    ]);
  });

  it('take a name away from the media that name the person before the person loses it, and rename a named person alone', () => {
    expect(nameOps(project, ADA, '', ['m1', 'm2'])).toEqual([
      { op: 'set_media_ai', id: 'm1', people: [] },
      { op: 'set_media_ai', id: 'm2', people: [CY] },
      { op: 'set_person', id: ADA, name: '' },
    ]);
    expect(nameOps(project, ADA, 'Adele', ['m1'])).toEqual([{ op: 'set_person', id: ADA, name: 'Adele' }]);
  });

  it('write nothing of a name or a role as it is, or of a person that the project has not, and a role alone', () => {
    expect(nameOps(project, ADA, ' Ada ', [])).toEqual([]);
    expect(nameOps(project, 'pe-ffffffff', 'Zed', [])).toEqual([]);
    expect(roleOps(project, ADA, 'Host')).toEqual([]);
    expect(roleOps(project, CY, 'Guest')).toEqual([{ op: 'set_person', id: CY, role: 'Guest' }]);
    expect([...cleanName(`  ${'名'.repeat(120)} `)]).toHaveLength(100);
  });
});

describe('the faces that People Management reads and gives', () => {
  const rect = [0.1, 0.2, 0.3, 0.4];

  it('are read of people.list with each person and the faces of nobody, what is not a face left out', () => {
    const listed = listedOf({
      people: [{ id: ADA, name: 'Ada', role: '', media: ['m1'], tracks: 1, faces: [{ media: 'm1', track: 0, frame: 4, rect, manual: true }, { media: 'm1' }] }],
      unassigned: 1,
      others: [{ media: 'm2', track: 2, frame: 9, rect }, { media: 'm2', track: 3, frame: 9, rect: [1, 2] }],
    });
    expect(listed.people[0].sample).toBeNull();
    expect(listed.people[0].faces).toEqual([{ media: 'm1', track: 0, frame: 4, rect, manual: true }]);
    expect(listed.others).toEqual([{ media: 'm2', track: 2, frame: 9, rect, manual: false }]);
    expect(listed.unassigned).toBe(1);
    expect(listedOf(null)).toEqual({ people: [], others: [], unassigned: 0 });
  });

  it('are given a media at a time, each once, in the order of their first face', () => {
    expect(byMedia([{ media: 'm2', track: 1 }, { media: 'm1', track: 0 }, { media: 'm2', track: 4 }, { media: 'm2', track: 1 }]))
      .toEqual([{ media: 'm2', tracks: [1, 4] }, { media: 'm1', tracks: [0] }]);
    expect([assignee({ person: ADA }), assignee({ untag: true }), assignee({ new: true })]).toEqual([ADA, null, { new: { name: '' } }]);
  });

  it('are dragged within one session only', () => {
    const data = facesDragData(3, [{ media: 'm1', track: 0 }]);
    expect(draggedFaces(data, 3)).toEqual([{ media: 'm1', track: 0 }]);
    expect(draggedFaces(data, 4)).toEqual([]);
    expect(draggedFaces('not json', 3)).toEqual([]);
    expect(faceKey({ media: 'm1', track: 7 })).toBe('m1#7');
  });
});

// --- People Management, on a bridge that answers people.list, people.face, people.assign, people.reset and ai.models.

const box: [number, number, number, number] = [0.1, 0.1, 0.2, 0.3];
const face = (media: string, track: number, manual = false) => ({ media, track, frame: track * 10, rect: box, manual });
const LIST = {
  people: [
    { id: ADA, name: 'Ada', role: 'Host', media: ['m1', 'm2'], tracks: 2, sample: { media: 'm1', frame: 0, rect: box }, faces: [face('m1', 0), face('m2', 3, true)] },
    { id: NOBODY, name: '', role: '', media: ['m2'], tracks: 1, sample: { media: 'm2', frame: 10, rect: box }, faces: [face('m2', 1)] },
    { id: CY, name: 'Cy', role: '', media: ['m2'], tracks: 1, sample: { media: 'm2', frame: 20, rect: box }, faces: [face('m2', 2)] },
  ],
  unassigned: 2,
  others: [face('m1', 4), face('m2', 5)],
};
const models = (states: Record<string, string>) => ({
  runtime: {}, runtimes: [], models: Object.entries(states).map(([id, state]) => ({ id, title: id, state })),
});

function windowOf({ listed = LIST as unknown, faceModels = { yunet: 'installed', sface: 'installed' } as Record<string, string> } = {}) {
  let revision = 5;
  const answers: Answers = {
    'people.list': () => listed,
    'people.face': () => ({ png: 'iVBORw0K', width: 96, height: 96 }),
    'people.assign': (params) => {
      revision += 1;
      const person = params?.person;
      return { revision, person: person !== null && typeof person === 'object' ? 'pe-0000000d' : person };
    },
    'people.reset': () => ({ revision: revision + 1 }),
    'ai.models': () => models(faceModels),
    'transaction.apply': () => ({ revision: revision + 1 }),
  };
  const shell = contextOf(projectOf(), answers);
  const onClose = vi.fn();
  render(<PeopleWindow ctx={shell.ctx} onClose={onClose} />);
  return { ...shell, onClose };
}

/** A transfer of a drag, as a browser gives one to the handlers: what is set is what is got. */
function transfer() {
  const data: Record<string, string> = {};
  return {
    data, types: [] as string[], dropEffect: 'none', effectAllowed: 'none',
    setData(kind: string, value: string) { data[kind] = value; if (!this.types.includes(kind)) this.types.push(kind); },
    getData: (kind: string) => data[kind] ?? '',
  };
}

const named = (test: string, root: ParentNode = document) => [...root.querySelectorAll<HTMLElement>(`[data-test="${test}"]`)];
const cellOf = (person: string) => document.querySelector<HTMLElement>(`[data-test="person"][data-person="${person}"]`)!;
const binOf = (person: string) => document.querySelector<HTMLElement>(`[data-test="people-bin"][data-person="${person}"]`)!;
const tileOf = (key: string) => document.querySelector<HTMLElement>(`[data-test="face"][data-face="${key}"]`)!;
const fieldOf = (cell: HTMLElement, test: string) => cell.querySelector<HTMLInputElement>(`[data-test="${test}"]`)!;
const type = (input: HTMLInputElement, text: string) => { fireEvent.change(input, { target: { value: text } }); fireEvent.blur(input); };

describe('People Management', () => {
  it('shows a cell of each person with their face, name, role and faces, and the bins of People, each person and Other People', async () => {
    const { calls } = windowOf();
    await settle();
    expect(named('person').map(cell => cell.dataset.person)).toEqual([ADA, NOBODY, CY]);
    expect(fieldOf(cellOf(ADA), 'person-name').value).toBe('Ada');
    expect(fieldOf(cellOf(ADA), 'person-role').value).toBe('Host');
    expect(fieldOf(cellOf(NOBODY), 'person-name').placeholder).toBe('Unnamed');
    expect(named('person-faces').map(each => each.textContent)).toEqual(['Faces: 2', 'Faces: 1', 'Faces: 1']);
    expect(cellOf(ADA).querySelector('img')!.getAttribute('src')).toBe('data:image/png;base64,iVBORw0K');
    // Each face that shows a person is asked once, at the window's size.
    const faces = calls('people.face');
    expect(faces).toHaveLength(3);
    expect(faces).toEqual(expect.arrayContaining([
      { media: 'm1', frame: 0, rect: box, size: 96 }, { media: 'm2', frame: 10, rect: box, size: 96 }, { media: 'm2', frame: 20, rect: box, size: 96 },
    ]));
    expect(screen.getByTestId('people-bin-all').textContent).toBe('People3');
    expect(named('people-bin').map(bin => bin.textContent)).toEqual(['Ada2', 'Unnamed 21', 'Cy1']);
    expect(screen.getByTestId('people-bin-others').textContent).toBe('Other People2');
    expect(screen.queryByTestId('people-models')).toBeNull();
  });

  it('writes a name typed in the cell of a person of none with the People of the media they are seen in, as one step', async () => {
    const { calls } = windowOf();
    await settle();
    type(fieldOf(cellOf(NOBODY), 'person-name'), 'Bea');
    await settle();
    expect(calls('transaction.apply')).toEqual([{ revision: 5, ops: [
      { op: 'set_person', id: NOBODY, name: 'Bea' }, { op: 'set_media_ai', id: 'm2', people: [ADA, NOBODY, CY] },
    ] }]);
  });

  it('takes a name away from the media first, and writes a role alone', async () => {
    const { calls } = windowOf();
    await settle();
    type(fieldOf(cellOf(ADA), 'person-name'), '');
    type(fieldOf(cellOf(CY), 'person-role'), 'Guest');
    await settle();
    expect(calls('transaction.apply')).toEqual([
      { revision: 5, ops: [{ op: 'set_media_ai', id: 'm1', people: [] }, { op: 'set_media_ai', id: 'm2', people: [CY] }, { op: 'set_person', id: ADA, name: '' }] },
      { revision: 5, ops: [{ op: 'set_person', id: CY, role: 'Guest' }] },
    ]);
  });

  it('leaves Enter and Escape in a name to an input method that is putting it together', async () => {
    const { calls } = windowOf();
    await settle();
    const field = fieldOf(cellOf(NOBODY), 'person-name');
    act(() => { field.focus(); });
    fireEvent.change(field, { target: { value: 'ベア' } });
    fireEvent.keyDown(field, composing('Enter'));
    await settle();
    expect(calls('transaction.apply')).toEqual([]);
    fireEvent.keyDown(field, composing('Escape'));
    expect([field.value, document.activeElement === field]).toEqual(['ベア', true]);
    fireEvent.keyDown(field, { key: 'Enter' });
    await settle();
    expect(calls('transaction.apply')).toEqual([{ revision: 5, ops: [
      { op: 'set_person', id: NOBODY, name: 'ベア' }, { op: 'set_media_ai', id: 'm2', people: [ADA, NOBODY, CY] },
    ] }]);
  });

  it('shows the faces of a person, which are picked and untagged, one call a media, each at the revision of the one before', async () => {
    const { calls } = windowOf();
    await settle();
    fireEvent.click(binOf(ADA));
    expect(named('face').map(tile => tile.dataset.face)).toEqual(['m1#0', 'm2#3']);
    expect(tileOf('m2#3').dataset.manual).toBe('true');
    fireEvent.click(tileOf('m1#0'));
    fireEvent.click(tileOf('m2#3'), { ctrlKey: true });
    expect(named('face').map(tile => tile.getAttribute('aria-selected'))).toEqual(['true', 'true']);
    fireEvent.click(screen.getByTestId('faces-untag'));
    await settle();
    expect(calls('people.assign')).toEqual([
      { media: 'm1', tracks: [0], person: null, revision: 5 }, { media: 'm2', tracks: [3], person: null, revision: 6 },
    ]);
  });

  it('gives a face of Other People dropped on a person to that person', async () => {
    const { calls } = windowOf();
    await settle();
    fireEvent.click(screen.getByTestId('people-bin-others'));
    expect(named('face').map(tile => tile.dataset.face)).toEqual(['m1#4', 'm2#5']);
    const dataTransfer = transfer();
    fireEvent.dragStart(tileOf('m2#5'), { dataTransfer });
    expect(dataTransfer.types).toEqual([FACES_DRAG]);
    fireEvent.dragOver(binOf(CY), { dataTransfer });
    expect(dataTransfer.dropEffect).toBe('move');
    fireEvent.drop(binOf(CY), { dataTransfer });
    await settle();
    expect(calls('people.assign')).toEqual([{ media: 'm2', tracks: [5], person: CY, revision: 5 }]);
  });

  it('makes a new person of the faces picked, gives the next media to the person the first call made, and shows them', async () => {
    const { calls } = windowOf();
    await settle();
    fireEvent.click(screen.getByTestId('people-bin-others'));
    fireEvent.click(tileOf('m1#4'));
    fireEvent.click(tileOf('m2#5'), { shiftKey: true });
    fireEvent.click(screen.getByTestId('faces-new-person'));
    await settle();
    expect(calls('people.assign')).toEqual([
      { media: 'm1', tracks: [4], person: { new: { name: '' } }, revision: 5 }, { media: 'm2', tracks: [5], person: 'pe-0000000d', revision: 6 },
    ]);
  });

  it('tags the faces picked as the person chosen in Tag As', async () => {
    const { calls } = windowOf();
    await settle();
    fireEvent.click(binOf(NOBODY));
    fireEvent.click(tileOf('m2#1'));
    const tagAs = screen.getByTestId('faces-tag-as') as HTMLSelectElement;
    expect([...tagAs.options].map(option => option.value)).toEqual(['', ADA, CY]);
    fireEvent.change(tagAs, { target: { value: ADA } });
    await settle();
    expect(calls('people.assign')).toEqual([{ media: 'm2', tracks: [1], person: ADA, revision: 5 }]);
  });

  it('resets the face database only once it is confirmed', async () => {
    const { calls } = windowOf();
    await settle();
    fireEvent.click(screen.getByTestId('people-reset'));
    expect(screen.getByTestId('people-reset-words').textContent)
      .toBe('All analyzed faces and people will be removed from the project. Undo brings them back.');
    fireEvent.click(screen.getByTestId('people-reset-cancel'));
    expect(calls('people.reset')).toEqual([]);
    fireEvent.click(screen.getByTestId('people-reset'));
    fireEvent.click(screen.getByTestId('people-reset-confirm'));
    await settle();
    expect(calls('people.reset')).toEqual([{ revision: 5 }]);
    expect(screen.queryByTestId('people-reset-words')).toBeNull();
  });

  it('says that the models of faces are not installed, with Download that opens the AI models panel', async () => {
    const { onClose, openSettings } = windowOf({ faceModels: { yunet: 'installed', sface: 'missing' } });
    await settle();
    fireEvent.click(screen.getByTestId('people-download'));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(openSettings.mock.calls).toEqual([['ai', 'sface']]);
  });

  it('says that no faces were analysed where the project has none, and offers no reset then', async () => {
    windowOf({ listed: { people: [], unassigned: 0, others: [] } });
    await settle();
    expect(screen.getByTestId('people-empty').textContent).toBe(peopleHintsEn[
      'No faces have been analyzed yet: choose media in the media pool, then Analyze clips for people in its AI Tools.']);
    expect((screen.getByTestId('people-reset') as HTMLButtonElement).disabled).toBe(true);
  });

  it('says why faces could not be tagged', async () => {
    const shell = contextOf(projectOf(), {
      'people.list': () => LIST, 'people.assign': () => ({ refused: 'the person given tracks is an id' }), 'ai.models': () => models({}),
    });
    render(<PeopleWindow ctx={shell.ctx} onClose={vi.fn()} />);
    await settle();
    fireEvent.click(binOf(ADA));
    fireEvent.click(tileOf('m1#0'));
    fireEvent.click(screen.getByTestId('faces-untag'));
    await settle();
    expect(screen.getByTestId('people-problem').textContent).toBe('The faces could not be tagged.The edit could not be completed. the person given tracks is an id');
  });
});

// --- The Collections, on a bridge that answers smart_bins.members as the test sets it.

const INTERVIEWS: SmartBin = { id: 'f1', name: 'Interviews', rules: [{ field: 'name', test: 'contains', value: 'interview' }] };
const MEMBERS: SmartBinsMembers = {
  bins: [{ id: 'f1', media: ['m1'] }],
  auto: [
    { id: `people:${ADA}`, name: 'Ada', media: ['m1', 'm2'] }, { id: `people:${CY}`, name: 'Cy', media: ['m2'] },
    { id: 'sound:dialogue', name: 'Dialogue', media: ['m1'] }, { id: 'sound:effect', name: 'Effect', media: ['m2'] },
    { id: 'sound_label:Siren', name: 'Siren', media: ['m2'] },
  ],
};
const WITH_BINS: ProjectAi = { ...AI, smart_bins: [INTERVIEWS], auto_bins: { people: true, sound: true } };

function collectionsOf({ ai = WITH_BINS, members = MEMBERS }: { ai?: ProjectAi; members?: SmartBinsMembers } = {}) {
  const told = { members };
  const { bridge, call, calls } = bridgeOf({
    'smart_bins.members': () => told.members, 'transaction.apply': () => ({ revision: 6 }),
  });
  const onChoose = vi.fn();
  const onProblem = vi.fn();
  const project = projectOf(ai);
  const shown = (chosen: string | null, revision = 5): ReactNode => <Collections bridge={bridge} session={1} revision={revision} project={project}
    chosen={chosen} onChoose={onChoose} onProblem={onProblem} />;
  const view = render(shown(null));
  const again = (chosen: string | null, revision = 5) => view.rerender(shown(chosen, revision));
  return { call, calls, onChoose, onProblem, told, again, view };
}

const collection = (id: string) => document.querySelector<HTMLElement>(`[data-test="collection"][data-collection="${id}"]`)!;

describe('the Collections of the pool', () => {
  it('ask nothing of the engine where the project has no smart bin and no Automatic Smart Bin on', async () => {
    const { calls } = collectionsOf({ ai: AI });
    await settle();
    expect(calls('smart_bins.members')).toEqual([]);
    expect(asksMembers(projectOf(AI))).toBe(false);
    expect(asksMembers(projectOf({ auto_bins: { sound: true } }))).toBe(true);
  });

  it('list the smart bins and the automatic collections by kind, the categories in the words of the page, with their counts', async () => {
    collectionsOf();
    await settle();
    expect(named('collection-group').map(group => group.dataset.group)).toEqual(['smart', 'people', 'sound', 'sound_label']);
    expect(named('collection').map(each => each.querySelector('.pool-bin-name')!.textContent)).toEqual(['Interviews', 'Ada', 'Cy', 'Dialogue', 'Effect', 'Siren']);
    expect(named('collection-count').map(each => each.textContent)).toEqual(['1', '2', '1', '1', '1', '1']);
  });

  it('name the automatic categories in Chinese with the Chinese words', async () => {
    const { bridge } = bridgeOf({ 'smart_bins.members': () => MEMBERS });
    render(<Words.Provider value={zhCN}>
      <Collections bridge={bridge} session={1} revision={5} project={projectOf(WITH_BINS)} chosen={null} onChoose={vi.fn()} onProblem={vi.fn()} />
    </Words.Provider>);
    await settle();
    expect(collection('sound:dialogue').querySelector('.pool-bin-name')!.textContent).toBe('对白');
    expect(collection('sound_label:Siren').querySelector('.pool-bin-name')!.textContent).toBe('警笛');
  });

  it('choose a collection with its media, and put it away once it is chosen again', async () => {
    const { onChoose, again } = collectionsOf();
    await settle();
    fireEvent.click(collection(`people:${ADA}`));
    expect(onChoose.mock.calls).toEqual([[`people:${ADA}`, new Set(['m1', 'm2'])]]);
    again(`people:${ADA}`);
    await settle();
    expect(onChoose).toHaveBeenCalledTimes(1);
    expect(collection(`people:${ADA}`).getAttribute('aria-selected')).toBe('true');
    fireEvent.click(collection(`people:${ADA}`));
    expect(onChoose.mock.calls[1]).toEqual([null, null]);
  });

  it('tell the collection chosen again once its media change, and let it go once the engine tells it no more', async () => {
    const { onChoose, again, told } = collectionsOf();
    await settle();
    fireEvent.click(collection('sound:effect'));
    again('sound:effect');
    await settle();
    told.members = { ...MEMBERS, auto: MEMBERS.auto.map(each => (each.id === 'sound:effect' ? { ...each, media: ['m2', 'm3'] } : each)) };
    again('sound:effect', 6);
    await settle();
    await waitFor(() => expect(onChoose.mock.calls[1]).toEqual(['sound:effect', new Set(['m2', 'm3'])]));
    told.members = { ...MEMBERS, auto: MEMBERS.auto.filter(each => each.id !== 'sound:effect') };
    again('sound:effect', 7);
    await settle();
    await waitFor(() => expect(onChoose.mock.calls[2]).toEqual([null, null]));
    expect(membersOf(told.members, 'sound:effect')).toBeNull();
  });

  it('make a smart bin of a name, Match Any and a rule of the category of sound, as one step', async () => {
    const { calls } = collectionsOf();
    await settle();
    fireEvent.click(screen.getByTestId('new-smart-bin'));
    const editor = screen.getByTestId('smart-bin-editor');
    expect((within(editor).getByTestId('smart-bin-name') as HTMLInputElement).value).toBe('Smart Bin 1');
    fireEvent.change(within(editor).getByTestId('rule-field'), { target: { value: 'sound_category' } });
    const value = within(editor).getByTestId('rule-value') as HTMLSelectElement;
    expect([...value.options].map(option => option.textContent)).toEqual(['Dialogue', 'Effect', 'Music', 'Silence', 'Uncategorized']);
    fireEvent.change(value, { target: { value: 'effect' } });
    fireEvent.change(within(editor).getByTestId('smart-bin-match'), { target: { value: 'any' } });
    fireEvent.click(screen.getByTestId('smart-bin-save'));
    await settle();
    expect(calls('transaction.apply')).toEqual([{ revision: 5, ops: [
      { op: 'add_smart_bin', bin: { id: '', name: 'Smart Bin 1', all: false, rules: [{ field: 'sound_category', test: 'is', value: 'effect' }] } },
    ] }]);
    expect(screen.queryByTestId('smart-bin-editor')).toBeNull();
  });

  it('edit a smart bin from its right click and send what changed alone, and delete one by Delete', async () => {
    const { calls } = collectionsOf();
    await settle();
    fireEvent.contextMenu(collection('f1'));
    fireEvent.click(screen.getByTestId('menu-smart-bin-edit'));
    const name = screen.getByTestId('smart-bin-name') as HTMLInputElement;
    expect(name.value).toBe('Interviews');
    fireEvent.change(name, { target: { value: 'Talks' } });
    fireEvent.click(screen.getByTestId('smart-bin-save'));
    await settle();
    fireEvent.keyDown(collection('f1'), { key: 'Delete' });
    await settle();
    expect(calls('transaction.apply')).toEqual([
      { revision: 5, ops: [{ op: 'set_smart_bin', id: 'f1', name: 'Talks' }] },
      { revision: 5, ops: [{ op: 'remove_smart_bin', id: 'f1' }] },
    ]);
  });

  it('write the key that deletes a smart bin in its menu as the system does, ⌫ on macOS, where Backspace deletes it too, and Delete elsewhere', async () => {
    for (const [platform, written, named] of [['darwin', '⌫', 'Backspace'], ['win32', 'Delete', 'Delete'], ['linux', 'Delete', 'Delete']]) {
      cleanup();
      vi.stubGlobal('clavilux', { platform });
      const { calls } = collectionsOf();
      await settle();
      fireEvent.contextMenu(collection('f1'));
      const item = screen.getByTestId('menu-smart-bin-delete');
      // A reader is told the key by its name, as the events of the keyboard name it.
      expect([item.querySelector('.color-menu-keys')?.textContent, item.getAttribute('aria-keyshortcuts')], platform).toEqual([written, named]);
      fireEvent.keyDown(item, { key: 'Escape' });
      fireEvent.keyDown(collection('f1'), { key: named });
      await settle();
      expect(calls('transaction.apply'), platform).toEqual([{ revision: 5, ops: [{ op: 'remove_smart_bin', id: 'f1' }] }]);
    }
  });

  it('say what a rule of the codec and of the size reads, and of whom a test of not holding holds', async () => {
    collectionsOf();
    await settle();
    fireEvent.click(screen.getByTestId('new-smart-bin'));
    expect([screen.queryByTestId('smart-bin-picture'), screen.queryByTestId('smart-bin-none')]).toEqual([null, null]);
    fireEvent.change(screen.getByTestId('rule-field'), { target: { value: 'width' } });
    expect(screen.getByTestId('smart-bin-picture')).toBeTruthy();
    fireEvent.change(screen.getByTestId('rule-field'), { target: { value: 'people' } });
    fireEvent.change(screen.getByTestId('rule-test'), { target: { value: 'excludes' } });
    expect([screen.queryByTestId('smart-bin-picture'), screen.getByTestId('smart-bin-none').textContent])
      .toEqual([null, 'Is Not and Does Not Contain hold of media that names no one or has no subcategories.']);
  });

  it('save no rule of a number whose value is not one, and say so', async () => {
    const { calls } = collectionsOf();
    await settle();
    fireEvent.click(screen.getByTestId('new-smart-bin'));
    fireEvent.change(screen.getByTestId('rule-field'), { target: { value: 'duration' } });
    expect((screen.getByTestId('rule-test') as HTMLSelectElement).value).toBe('above');
    fireEvent.change(screen.getByTestId('rule-value'), { target: { value: 'long' } });
    expect(screen.getByTestId('smart-bin-problem').textContent).toBe('A rule of a number needs a number as its value.');
    expect((screen.getByTestId('smart-bin-save') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByTestId('rule-value'), { target: { value: ' 90 ' } });
    fireEvent.click(screen.getByTestId('smart-bin-save'));
    await settle();
    expect(calls('transaction.apply')).toEqual([{ revision: 5, ops: [
      { op: 'add_smart_bin', bin: { id: '', name: 'Smart Bin 1', rules: [{ field: 'duration', test: 'above', value: '90' }] } },
    ] }]);
  });
});

describe('the rules of a smart bin and the automatic collections', () => {
  it('keep a test and a value where another field takes them, and take those of a new rule of the field where not', () => {
    const rule = { field: 'name' as const, test: 'starts_with' as const, value: 'A0' };
    expect(withField(rule, 'codec')).toEqual({ field: 'codec', test: 'starts_with', value: 'A0' });
    expect(withField(rule, 'width')).toEqual({ field: 'width', test: 'above', value: '' });
    expect(withField(rule, 'kind')).toEqual({ field: 'kind', test: 'is', value: 'video' });
    expect(withTest({ field: 'kind', test: 'is', value: 'still' }, 'contains')).toEqual({ field: 'kind', test: 'is', value: 'still' });
  });

  it('refuse a smart bin of no name, and set only what changed of one', () => {
    expect(draftProblem({ name: '  ', all: true, rules: [newRule()] })).toBe('name');
    expect(draftProblem({ name: 'Wide', all: true, rules: [] })).toBe('name');
    expect(draftProblem({ name: 'Wide', all: true, rules: [{ field: 'rate', test: 'below', value: '30' }] })).toBeNull();
    const draft = draftOf(INTERVIEWS, 'unused');
    expect(setBinOps(INTERVIEWS, draft)).toEqual([]);
    expect(setBinOps(INTERVIEWS, { ...draft, all: false })).toEqual([{ op: 'set_smart_bin', id: 'f1', all: false }]);
    expect(addBinOp({ name: ' Wide ', all: true, rules: [{ field: 'name', test: 'contains', value: ' wide ' }] }))
      .toEqual({ op: 'add_smart_bin', bin: { id: '', name: 'Wide', rules: [{ field: 'name', test: 'contains', value: 'wide' }] } });
    expect(newBinName([INTERVIEWS, { ...INTERVIEWS, id: 'f2', name: 'Smart Bin 1' }], 'Smart Bin {n}')).toBe('Smart Bin 2');
  });

  it('group the automatic collections by kind and tell the category of each of sound', () => {
    const auto = autoCollections(MEMBERS);
    expect([auto.people.length, auto.sound.length, auto.sound_label.length]).toEqual([2, 2, 1]);
    expect(auto.sound.map(each => each.category)).toEqual(['dialogue', 'effect']);
    expect([categoryOf('sound:silence'), categoryOf('sound:noise'), categoryOf('sound_label:Siren')]).toEqual(['silence', null, null]);
    expect(membersOf(MEMBERS, 'f1')).toEqual(['m1']);
    expect(membersOf(null, 'f1')).toBeNull();
  });
});
