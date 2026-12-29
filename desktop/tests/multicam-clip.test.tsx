// @vitest-environment jsdom
/**
 * A multicam clip on the timeline (Reference Manual 20, pp. 885, 894–899): its badge and the name
 * of its angle, at the widths where they fit; the items of its right-click menu and the edits they
 * send; Open in Timeline; Match Frame through the angle to its media; the keys of Multicam Cut,
 * Multicam Switch and Match Frame; and the panel of the Inspector. Written without being run: the
 * first run is to confirm them.
 */
import { act, cleanup, fireEvent, render, renderHook, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { keyOf } from '../src/app/keys';
import type { EngineBridge } from '../src/bridge';
import type { Clip, Media, Timeline as TimelineModel } from '../src/studio/engine';
import type { MenuItem } from '../src/studio/color/ColorMenu';
import { ClipMulticam } from '../src/studio/inspector/ClipMulticam';
import type { Commit } from '../src/studio/inspector/useCommit';
import { ClipView } from '../src/studio/timeline/ClipView';
import { CLIP_DETAIL, clipDetail } from '../src/studio/timeline/clipDetail';
import type { Edit } from '../src/studio/timeline/commands';
import { editKey } from '../src/studio/timeline/editKeys';
import {
  clipAngle, linkedAngles, matchedSource, MulticamClipActions, multicamKey, multicamKeyDown, multicamKeyEdit, multicamMenu,
  type MulticamActions, type MulticamMenuContext,
} from '../src/studio/timeline/multicamClip';
import { NestedTimelines, timelineNames } from '../src/studio/timeline/nested';
import { Timeline } from '../src/studio/timeline/Timeline';
import { useMulticamActions } from '../src/studio/timeline/useMulticamActions';
import { Waveforms } from '../src/studio/timeline/waveforms';
import { multicamClipEn } from '../src/messages/multicamClip';
import { likeABrowser } from './mounted';
import { clip, media, timeline } from './timeline-fixture';

beforeEach(() => {
  likeABrowser();
  vi.stubGlobal('PointerEvent', MouseEvent);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const settle = () => act(async () => { for (let i = 0; i < 8; i++) await Promise.resolve(); });

/** A place in a timeline of 25 frames a second, in the scale of a nested clip: `rate.num * 1024`, each frame `rate.den * 1024` ticks. */
const SCALE = 25 * 1024;
const frameOf = (frame: number) => ({ ticks: frame * 1024, scale: SCALE });
const closeUp: Media = { ...media, id: 'm2', name: 'Close up', path: 'C:/media/close.mov' };
const MEDIA = [media, closeUp];
const track = (id: string, kind: 'video' | 'audio', clips: Clip[], fields = {}) => ({ id, kind, name: id.toUpperCase(), enabled: true, locked: false, clips, transitions: [], ...fields });

/**
 * The multicam clip `t2`: angle Wide is V1 and A1 (Interview from its first frame), angle Close is
 * V2 (Close up from frame 30 of the multicam clip, from its second second). V3 is of no angle.
 */
const container = (): TimelineModel => ({
  ...timeline(), id: 't2', name: 'Multicam 1',
  tracks: [
    track('v1', 'video', [clip('c20', 0, 300)]),
    track('v2', 'video', [clip('c21', 30, 300, { source: { kind: 'media', media: 'm2', in: { ticks: 50, scale: 25 } } })]),
    track('v3', 'video', []),
    track('a1', 'audio', [clip('c22', 0, 300)]),
  ],
  multicam: { angles: [{ name: 'Wide', video: 'v1', audio: 'a1' }, { name: 'Close', video: 'v2' }], sync: 'timecode', bin: null },
});
/** A clip of the multicam clip from its frame 40, at frame 100 of `t1` for 50 frames, linked to the other. */
const cutFrom = (id: string, from: string, fields: Partial<Clip> = {}): Clip => clip(id, 100, 50, { source: { kind: 'nested', timeline: 't2', track: from, in: frameOf(40) }, link: 'l1', ...fields });
/** The timeline `t1`: its picture shows angle Close, its sound angle Wide. */
const main = (fields: { locked?: boolean } = {}): TimelineModel => ({
  ...timeline(),
  tracks: [track('v1', 'video', [cutFrom('c9', 'v2')], fields), track('a1', 'audio', [cutFrom('c10', 'a1')])],
});
const project = () => [main(), container()];
const names = () => timelineNames(project());
const withSecondAudio = () => {
  const second = container();
  second.tracks.push(track('a2', 'audio', [clip('c23', 0, 300)]));
  second.multicam!.angles[1] = { ...second.multicam!.angles[1], audio: 'a2' };
  return timelineNames([main(), second]);
};
const waves = () => new Waveforms({ call: vi.fn(), onEvent: () => () => {} } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>, 1);
const text = (key: keyof typeof multicamClipEn) => multicamClipEn[key];

describe('the angle of a multicam clip', () => {
  it('is named by the angle whose track it is cut from, of its picture or of its sound', () => {
    expect(clipAngle(cutFrom('c9', 'v2'), names())).toEqual({ index: 1, name: 'Close', count: 2 });
    expect(clipAngle(cutFrom('c10', 'a1'), names())).toEqual({ index: 0, name: 'Wide', count: 2 });
  });

  it('is named by its track where no angle is of that track', () => {
    expect(clipAngle(cutFrom('c11', 'v3'), names())).toEqual({ index: -1, name: 'V3', count: 2 });
  });

  it('is not there for a clip of media, or for a clip of a timeline that is not a multicam clip', () => {
    expect(clipAngle(clip('c1'), names())).toBeNull();
    const plain = timelineNames([main(), { ...container(), multicam: undefined }]);
    expect(clipAngle(cutFrom('c9', 'v2'), plain)).toBeNull();
  });

  it('is told for the picture and the sound of a clip and of the clip linked to it', () => {
    expect(linkedAngles(main(), 'c9', names())).toEqual({ video: 1, audio: 0 });
    expect(linkedAngles(main(), 'c10', names())).toEqual({ video: 1, audio: 0 });
  });
});

describe('a multicam clip drawn on the timeline', () => {
  const draw = (pixels: number) => render(<NestedTimelines.Provider value={names()}>
    <ClipView clip={cutFrom('c9', 'v2')} kind="video" media={undefined} rate={{ num: 25, den: 1 }} from={0} to={300} waves={waves()} detail={clipDetail(pixels)} />
  </NestedTimelines.Provider>);
  const badge = () => document.querySelector('[data-clip="c9"] [data-test="multicam-badge"]');
  const angle = () => document.querySelector('[data-clip="c9"] [data-test="multicam-angle"]');

  it('shows its badge before its name and the name of its angle where it is wide enough for everything', () => {
    draw(CLIP_DETAIL.overlayPx);
    expect(badge()).not.toBeNull();
    expect(badge()?.getAttribute('aria-label')).toBe('Multicam Clip');
    expect(document.querySelector('[data-clip="c9"] .timeline-clip-name')?.textContent).toBe('Multicam 1');
    expect(angle()?.textContent).toBe('Close');
    expect(document.querySelector<HTMLElement>('[data-clip="c9"]')?.title.startsWith('Multicam 1 · Close · ')).toBe(true);
  });

  it('shows its badge with its name, and not the name of its angle, where it is narrower than that', () => {
    draw(CLIP_DETAIL.overlayPx - 1);
    expect(badge()).not.toBeNull();
    expect(angle()).toBeNull();
    draw(CLIP_DETAIL.namePx);
    expect(document.querySelectorAll('[data-test="multicam-badge"]')).toHaveLength(2);
  });

  it('shows neither where it is too narrow for its name, and is called by its name all the same', () => {
    draw(CLIP_DETAIL.namePx - 1);
    expect(badge()).toBeNull();
    expect(angle()).toBeNull();
    expect(document.querySelector('[data-clip="c9"]')?.getAttribute('aria-label')).toBe('Multicam 1');
  });

  it('shows neither for a clip of media', () => {
    render(<NestedTimelines.Provider value={names()}>
      <ClipView clip={clip('c1')} kind="video" media={media} rate={{ num: 25, den: 1 }} from={0} to={300} waves={waves()} detail={3} />
    </NestedTimelines.Provider>);
    expect(document.querySelector('[data-test="multicam-badge"]')).toBeNull();
    expect(document.querySelector('[data-test="multicam-angle"]')).toBeNull();
  });
});

describe('the right-click menu of a multicam clip', () => {
  const menu = (fields: Partial<MulticamMenuContext> = {}) => {
    const send = vi.fn<(edit: Edit) => void>();
    const items = multicamMenu({ timeline: main(), clip: 'c9', selected: [], frame: 110, names: names(), actions: {}, pending: false, text, openText: 'Open in Timeline', send, ...fields });
    return { items, send };
  };
  /** The item at the end of `path`, through the submenus of the items before it. */
  const find = (items: MenuItem[], ...path: string[]): MenuItem | undefined => {
    let list: MenuItem[] | undefined = items;
    let found: MenuItem | undefined;
    for (const id of path) { found = list?.find(each => each.id === id); list = found?.items; }
    return found;
  };

  it('offers Switch Multicam Clip Angle and Flatten Multicam Clip, and Open in Timeline and Match Frame where the page lets it', () => {
    expect(menu().items.map(each => each.id)).toEqual(['switch-multicam-angle', 'flatten-multicam']);
    const actions: MulticamActions = { openTimeline: vi.fn(), matchFrame: vi.fn(() => true) };
    expect(menu({ actions }).items.map(each => each.label)).toEqual(['Switch Multicam Clip Angle', 'Flatten Multicam Clip', 'Open in Timeline', 'Match Frame']);
  });

  it('offers video and audio, video only and audio only, each with every angle', () => {
    const { items } = menu();
    expect(find(items, 'switch-multicam-angle')?.items?.map(each => each.label)).toEqual(['Video and Audio', 'Video Only', 'Audio Only']);
    expect(find(items, 'switch-multicam-angle', 'switch-multicam-video')?.items?.map(each => each.label)).toEqual(['Wide', 'Close']);
  });

  it('checks the angle that the picture shows, the one that the sound shows, and none for both where they differ', () => {
    const { items } = menu();
    const checked = (which: string) => find(items, 'switch-multicam-angle', `switch-multicam-${which}`)?.items?.map(each => each.checked);
    expect(checked('video')).toEqual([false, true]);
    expect(checked('audio')).toEqual([true, false]);
    expect(checked('both')).toEqual([false, false]);
  });

  it('switches the picture and the sound of the clip, with the clips linked to it', () => {
    const { items, send } = menu();
    find(items, 'switch-multicam-angle', 'switch-multicam-both', 'switch-multicam-both-0')?.run?.();
    expect(send).toHaveBeenCalledWith({ edit: 'switch_angle', timeline: 't1', clips: ['c9'], angle: 0, which: 'both', linked: true });
  });

  it('switches the picture alone, and the sound alone', () => {
    const { items, send } = menu();
    find(items, 'switch-multicam-angle', 'switch-multicam-video', 'switch-multicam-video-0')?.run?.();
    find(items, 'switch-multicam-angle', 'switch-multicam-audio', 'switch-multicam-audio-1')?.run?.();
    expect(send.mock.calls).toEqual([
      [{ edit: 'switch_angle', timeline: 't1', clips: ['c9'], angle: 0, which: 'video', linked: true }],
      [{ edit: 'switch_angle', timeline: 't1', clips: ['c9'], angle: 1, which: 'audio', linked: true }],
    ]);
  });

  it('flattens the clips chosen where the clip is one of them, and the clip alone where it is not', () => {
    const chosen = menu({ selected: ['c9', 'c10'] });
    find(chosen.items, 'flatten-multicam')?.run?.();
    expect(chosen.send).toHaveBeenCalledWith({ edit: 'flatten_multicam', timeline: 't1', clips: ['c9', 'c10'], linked: true });
    const alone = menu({ selected: ['c10'] });
    find(alone.items, 'flatten-multicam')?.run?.();
    expect(alone.send).toHaveBeenCalledWith({ edit: 'flatten_multicam', timeline: 't1', clips: ['c9'], linked: true });
  });

  it('is off on a locked track and while an edit is under way', () => {
    expect(menu({ timeline: main({ locked: true }) }).items.slice(0, 2).map(each => each.disabled)).toEqual([true, true]);
    expect(menu({ pending: true }).items.slice(0, 2).map(each => each.disabled)).toEqual([true, true]);
  });

  it('opens the multicam clip on the timeline, and matches the frame of the clip at the playhead', () => {
    const actions = { openTimeline: vi.fn(), matchFrame: vi.fn(() => true) };
    const { items } = menu({ actions });
    find(items, 'open-multicam-timeline')?.run?.();
    find(items, 'match-frame')?.run?.();
    expect(actions.openTimeline).toHaveBeenCalledWith('t2');
    expect(actions.matchFrame).toHaveBeenCalledWith(expect.objectContaining({ id: 't1' }), expect.objectContaining({ id: 'c9' }), 110);
  });

  it('adds nothing for a clip of media', () => {
    expect(menu({ timeline: timeline([clip('c1')]), clip: 'c1' }).items).toEqual([]);
  });
});

describe('Match Frame', () => {
  it('finds the media of the active angle at the frame that the multicam clip shows at the playhead', () => {
    // Frame 110 of t1 is frame 10 of the clip, frame 50 of the multicam clip, frame 20 of Close up there, which begins at its frame 50.
    expect(matchedSource(project(), MEDIA, main(), cutFrom('c9', 'v2'), 110)).toEqual({ media: 'm2', frame: 70 });
    expect(matchedSource(project(), MEDIA, main(), cutFrom('c10', 'a1'), 110)).toEqual({ media: 'm1', frame: 50 });
  });

  it('takes the speed of the clip into its frame', () => {
    expect(matchedSource(project(), MEDIA, main(), cutFrom('c9', 'v2', { speed: { num: 2, den: 1 } }), 110)).toEqual({ media: 'm2', frame: 80 });
  });

  it('takes the first frame of a clip that the playhead is before, and finds nothing where the angle has a gap', () => {
    expect(matchedSource(project(), MEDIA, main(), cutFrom('c9', 'v2'), 0)).toEqual({ media: 'm2', frame: 60 });
    expect(matchedSource(project(), MEDIA, main(), cutFrom('c9', 'v2', { source: { kind: 'nested', timeline: 't2', track: 'v2', in: frameOf(0) } }), 110)).toBeNull();
  });

  it('finds the media of a clip of media at its frame', () => {
    expect(matchedSource(project(), MEDIA, main(), clip('c1', 0, 100, { source: { kind: 'media', media: 'm1', in: { ticks: 25, scale: 25 } } }), 30)).toEqual({ media: 'm1', frame: 55 });
  });

  it('loads the source viewer with that media and puts its playhead at that frame', async () => {
    const call = vi.fn<EngineBridge['call']>(async () => ({ ok: true, result: {} }));
    const onSelect = vi.fn();
    const onFocus = vi.fn();
    const hook = renderHook(() => useMulticamActions({ bridge: { call }, timelines: project(), media: MEDIA, onSelect, onFocus, onFailure: vi.fn() }));
    expect(hook.result.current.matchFrame?.(main(), cutFrom('c9', 'v2'), 110)).toBe(true);
    await settle();
    expect(call.mock.calls).toEqual([
      ['transport.load', { monitor: 'source', media: 'm2' }],
      ['transport.seek', { monitor: 'source', frame: 70, scrubbing: false }],
    ]);
    expect(onFocus).toHaveBeenCalledWith('source');
  });

  it('loads nothing where the clip shows no media there', () => {
    const call = vi.fn<EngineBridge['call']>(async () => ({ ok: true, result: {} }));
    const hook = renderHook(() => useMulticamActions({ bridge: { call }, timelines: project(), media: MEDIA, onSelect: vi.fn(), onFocus: vi.fn(), onFailure: vi.fn() }));
    expect(hook.result.current.matchFrame?.(main(), cutFrom('c9', 'v2', { source: { kind: 'nested', timeline: 't2', track: 'v2', in: frameOf(0) } }), 110)).toBe(false);
    expect(call).not.toHaveBeenCalled();
  });
});

describe('Open in Timeline', () => {
  it('shows the multicam clip on the timeline of the page, and gives the keys to the timeline', () => {
    const onSelect = vi.fn();
    const onFocus = vi.fn();
    const hook = renderHook(() => useMulticamActions({ bridge: { call: vi.fn() }, timelines: project(), media: MEDIA, onSelect, onFocus, onFailure: vi.fn() }));
    hook.result.current.openTimeline?.('t2');
    expect(onSelect).toHaveBeenCalledWith('t2');
    expect(onFocus).toHaveBeenCalledWith('timeline');
  });

  it('gives the keys the mode of the Multicam Viewer that the page says, and both where it says none', () => {
    const given = (which?: 'video') => renderHook(() => useMulticamActions({ bridge: { call: vi.fn() }, timelines: project(), media: MEDIA, onSelect: vi.fn(), onFocus: vi.fn(),
      onFailure: vi.fn(), ...(which ? { which } : {}) })).result.current.which;
    expect(given('video')).toBe('video');
    expect(given()).toBeUndefined();
  });
});

describe('the keys of a multicam clip', () => {
  const key = (value: string, code: string, extra: Partial<KeyboardEventInit> = {}) => keyOf(new KeyboardEvent('keydown', { key: value, code, ...extra }));

  it('are 1 to 9 for Multicam Cut, Alt with 1 to 9 for Multicam Switch, and F for Match Frame', () => {
    expect(multicamKey(key('1', 'Digit1'))).toEqual({ kind: 'cut', angle: 0 });
    expect(multicamKey(key('9', 'Numpad9'))).toEqual({ kind: 'cut', angle: 8 });
    // Alt with a digit types another sign on many layouts: the key is known by where it lies.
    expect(multicamKey(key('™', 'Digit2', { altKey: true }))).toEqual({ kind: 'switch', angle: 1 });
    expect(multicamKey(key('f', 'KeyF'))).toEqual({ kind: 'match' });
  });

  it('leave Ctrl, Shift and Cmd with a digit, 0, and Alt with F to other keys', () => {
    expect(multicamKey(key('1', 'Digit1', { ctrlKey: true }))).toBeNull();
    expect(multicamKey(key('!', 'Digit1', { shiftKey: true }))).toBeNull();
    expect(multicamKey(key('1', 'Digit1', { altKey: true, shiftKey: true }))).toBeNull();
    expect(multicamKey(key('1', 'Digit1', { metaKey: true }))).toBeNull();
    expect(multicamKey(key('0', 'Digit0'))).toBeNull();
    expect(multicamKey(key('ƒ', 'KeyF', { altKey: true }))).toBeNull();
  });

  it('are keys that no edit of the timeline had', () => {
    expect(editKey(key('1', 'Digit1'))).toBeNull();
    expect(editKey(key('¡', 'Digit1', { altKey: true }))).toBeNull();
    expect(editKey(key('f', 'KeyF'))).toBeNull();
  });

  it('cut the multicam clip at the playhead and switch to the angle from there, or switch it there', () => {
    expect(multicamKeyEdit({ kind: 'cut', angle: 0 }, main(), 110, [], names(), 'both'))
      .toEqual({ edit: 'cut_angle', timeline: 't1', clips: ['c9'], at: 110, angle: 0, which: 'both', linked: true });
    expect(multicamKeyEdit({ kind: 'switch', angle: 0 }, main(), 110, [], names(), 'video'))
      .toEqual({ edit: 'switch_angle', timeline: 't1', clips: ['c9'], angle: 0, which: 'video', linked: true });
  });

  it('take a clip chosen at the playhead first, and the highest track of picture else', () => {
    expect(multicamKeyEdit({ kind: 'cut', angle: 0 }, main(), 110, ['c10'], names(), 'both')).toMatchObject({ clips: ['c10'] });
    expect(multicamKeyEdit({ kind: 'cut', angle: 0 }, main(), 110, ['c1'], names(), 'both')).toMatchObject({ clips: ['c9'] });
  });

  it('do nothing where no multicam clip is at the playhead, or where it has no such angle', () => {
    expect(multicamKeyEdit({ kind: 'cut', angle: 0 }, main(), 10, [], names(), 'both')).toBeNull();
    expect(multicamKeyEdit({ kind: 'cut', angle: 2 }, main(), 110, [], names(), 'both')).toBeNull();
  });

  it('cut or switch what the page says, and match the frame only while the timeline viewer has the keys', () => {
    const send = vi.fn<(edit: Edit) => void>();
    const matchFrame = vi.fn(() => true);
    const context = { timeline: main(), frame: 110, selected: [], names: names(), focus: 'timeline' as const, actions: { which: 'audio' as const, matchFrame }, send };
    expect(multicamKeyDown(key('2', 'Digit2'), context)).toBe(false);
    expect(send).not.toHaveBeenCalled();
    expect(multicamKeyDown(key('2', 'Digit2'), { ...context, names: withSecondAudio() })).toBe(true);
    expect(send).toHaveBeenCalledWith({ edit: 'cut_angle', timeline: 't1', clips: ['c9'], at: 110, angle: 1, which: 'audio', linked: true });
    expect(multicamKeyDown(key('f', 'KeyF'), context)).toBe(true);
    expect(matchFrame).toHaveBeenCalledWith(expect.objectContaining({ id: 't1' }), expect.objectContaining({ id: 'c9' }), 110);
    expect(multicamKeyDown(key('f', 'KeyF'), { ...context, focus: 'source' })).toBe(false);
    expect(multicamKeyDown(key('2', 'Digit2'), { ...context, actions: null })).toBe(false);
  });
});

describe('a multicam clip on the timeline of a page', () => {
  const setup = (actions: MulticamActions = { openTimeline: vi.fn(), matchFrame: vi.fn(() => true) }, subjects = names()) => {
    const call = vi.fn<EngineBridge['call']>(async () => ({ ok: true, result: { revision: 18, done: [], names: {} } }));
    const props = { timeline: main(), media: MEDIA, bridge: { call, onEvent: () => () => {} }, session: 1, revision: 17, frame: 110, playing: false, onSeek: vi.fn() };
    // A view as wide as a window's, so that the clip at frame 100 is drawn as an element.
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1200);
    render(<NestedTimelines.Provider value={subjects}><MulticamClipActions.Provider value={actions}><Timeline {...props} /></MulticamClipActions.Provider></NestedTimelines.Provider>);
    return { call, actions };
  };
  const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="menu-${id}"]`)!;

  it('flattens the clip from its right-click menu', async () => {
    const { call } = setup();
    await settle();
    fireEvent.contextMenu(document.querySelector('[data-clip="c9"]')!, { clientX: 200, clientY: 50 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Flatten Multicam Clip' }));
    await settle();
    expect(call).toHaveBeenCalledWith('transaction.apply', { revision: 17, ops: [{ edit: 'flatten_multicam', timeline: 't1', clips: ['c9'], linked: true }] }, { expectedSession: 1 });
  });

  it('switches the angle of its picture from the submenus of its right-click menu', async () => {
    const { call } = setup();
    await settle();
    fireEvent.contextMenu(document.querySelector('[data-clip="c9"]')!, { clientX: 200, clientY: 50 });
    fireEvent.click(item('switch-multicam-angle'));
    fireEvent.click(item('switch-multicam-video'));
    fireEvent.click(item('switch-multicam-video-0'));
    await settle();
    expect(call).toHaveBeenCalledWith('transaction.apply', { revision: 17, ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c9'], angle: 0, which: 'video', linked: true }] }, { expectedSession: 1 });
  });

  it('opens the multicam clip on the timeline from its right-click menu', async () => {
    const { actions } = setup();
    await settle();
    fireEvent.contextMenu(document.querySelector('[data-clip="c9"]')!, { clientX: 200, clientY: 50 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Open in Timeline' }));
    expect(actions.openTimeline).toHaveBeenCalledWith('t2');
  });

  it('cuts and switches at the playhead with 1, switches with Alt+2, and matches the frame with F', async () => {
    const { call, actions } = setup(undefined, withSecondAudio());
    await settle();
    fireEvent.keyDown(document.querySelector('.timeline')!, { key: '1', code: 'Digit1' });
    await settle();
    expect(call).toHaveBeenCalledWith('transaction.apply', { revision: 17, ops: [{ edit: 'cut_angle', timeline: 't1', clips: ['c9'], at: 110, angle: 0, which: 'both', linked: true }] }, { expectedSession: 1 });
    fireEvent.keyDown(document.querySelector('.timeline')!, { key: '™', code: 'Digit2', altKey: true });
    await settle();
    expect(call).toHaveBeenCalledWith('transaction.apply', { revision: 17, ops: [{ edit: 'switch_angle', timeline: 't1', clips: ['c9'], angle: 1, which: 'both', linked: true }] }, { expectedSession: 1 });
    fireEvent.keyDown(document.querySelector('.timeline')!, { key: 'f', code: 'KeyF' });
    expect(actions.matchFrame).toHaveBeenCalledWith(expect.objectContaining({ id: 't1' }), expect.objectContaining({ id: 'c9' }), 110);
  });

  it('has none of this on a page that does not let a multicam clip do more', async () => {
    const call = vi.fn<EngineBridge['call']>(async () => ({ ok: true, result: {} }));
    const props = { timeline: main(), media: MEDIA, bridge: { call, onEvent: () => () => {} }, session: 1, revision: 17, frame: 110, playing: false, onSeek: vi.fn() };
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1200);
    render(<NestedTimelines.Provider value={names()}><Timeline {...props} /></NestedTimelines.Provider>);
    await settle();
    fireEvent.contextMenu(document.querySelector('[data-clip="c9"]')!, { clientX: 200, clientY: 50 });
    expect(screen.queryByRole('menuitem', { name: 'Flatten Multicam Clip' })).toBeNull();
    fireEvent.keyDown(document.querySelector('.timeline')!, { key: '1', code: 'Digit1' });
    await settle();
    expect(call.mock.calls.filter(([method]) => method === 'transaction.apply')).toEqual([]);
  });
});

describe('the Inspector of a multicam clip', () => {
  const panel = (clips = [{ clip: cutFrom('c9', 'v2'), kind: 'video' as const }, { clip: cutFrom('c10', 'a1'), kind: 'audio' as const }], locked = false) => {
    const commit = vi.fn<Commit>(async () => true);
    render(<NestedTimelines.Provider value={names()}><ClipMulticam clips={clips} timeline={main()} commit={commit} locked={locked} /></NestedTimelines.Provider>);
    return commit;
  };
  const select = (kind: string) => document.querySelector<HTMLSelectElement>(`[data-test="multicam-${kind}-angle"]`)!;

  it('shows the multicam clip and the angles that the picture and the sound show', () => {
    panel();
    expect(document.querySelector('[data-test="multicam-container"]')?.textContent).toBe('Multicam 1');
    expect(select('video').value).toBe('1');
    expect(select('audio').value).toBe('0');
    expect([...select('video').options].map(each => each.textContent)).toEqual(['Wide', 'Close']);
  });

  it('switches the angle of the picture of the clips chosen', () => {
    const commit = panel();
    fireEvent.change(select('video'), { target: { value: '0' } });
    const build = commit.mock.calls[0][0];
    expect(build(main())).toEqual([{ edit: 'switch_angle', timeline: 't1', clips: ['c9'], angle: 0, which: 'video', linked: true }]);
  });

  it('shows nothing for clips that are not of a multicam clip, and no choice of what they do not have', () => {
    panel([{ clip: clip('c1'), kind: 'video' }]);
    expect(document.querySelector('[data-test="inspector-multicam"]')).toBeNull();
    cleanup();
    panel([{ clip: cutFrom('c9', 'v2'), kind: 'video' }]);
    expect(select('audio')).toBeNull();
  });

  it('cannot be changed on a locked track', () => {
    panel(undefined, true);
    expect(select('video').disabled).toBe(true);
  });
});
