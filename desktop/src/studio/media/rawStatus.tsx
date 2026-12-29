import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import { useWords } from '../../app/locale';
import type { Messages } from '../../messages/en';
import { callEngine, type Media, type RawMediaState } from '../engine';

/** The media of camera raw of the project, by their ids, each as its plugin is now (`raw.status`). Media that is not camera raw is not among them. */
export type RawStates = ReadonlyMap<string, RawMediaState>;

/** What the pool and the timeline read of camera raw: the states, and a way to ask the engine of them again. */
export interface RawStanding {
  states: RawStates;
  /** Ask `raw.status` again: after `plugins.list` was rescanned, so that media whose plugin was installed is marked no more. */
  refresh: () => void;
}

const NONE: RawStanding = { states: new Map(), refresh: () => {} };

/** The standing of the camera raw of the project that is open. Outside a studio, nothing is camera raw. */
export const RawStatusContext = createContext<RawStanding>(NONE);

/** The state of a medium that cannot be read now, or null: of one that is available, and of one that is not camera raw. */
export function rawProblem(states: RawStates, media: string | null | undefined): RawMediaState | null {
  const state = media == null ? undefined : states.get(media);
  return state === undefined || (state.state === 'available' && state.sound === undefined) ? null : state;
}

/**
 * The name of what reads a medium of camera raw, as it is shown: ProRes RAW, which the engine reads itself through FFmpeg's
 * decoder, and CinemaDNG and the raw files of cameras, which it reads with LibRaw, in the words of the language, the decoder
 * named (the author's answer of the plan of phase 6); a plugin by its own name.
 */
export function rawSourceName(words: Messages, plugin: { id: string; name: string }): string {
  const said = words.label.studio.cameraRaw;
  if (plugin.id === 'prores-raw') return said.proresRawName;
  if (plugin.id === 'cinema-dng') return said.cinemaDngName;
  if (plugin.id === 'camera-raw') return said.cameraRawName;
  return plugin.name;
}

/** What the mark of a medium that cannot be read says when pointed at: its plugin by name, and why, in the engine's words where it gave some. */
export function rawTooltip(words: Messages, state: RawMediaState): string {
  const why = state.state === 'available' && state.sound ? state.sound.message : state.message ?? state.reason ?? rawLabel(words, state);
  return [...new Set([rawSourceName(words, state.plugin), state.format, rawLabel(words, state), why].filter(Boolean))].join(' · ');
}

/** The few words of the mark: what is wrong, by the state. */
export function rawLabel(words: Messages, state: RawMediaState): string {
  const said = words.label.studio.raw;
  if (state.state === 'available') return said.silent;
  return state.state === 'needs_plugin' ? said.needs_plugin : state.state === 'plugin_failed' ? said.plugin_failed : said.unreadable;
}

/**
 * Whether a medium may be camera raw, as the engine tells of one in `raw.status`: one that a
 * plugin read when it was taken in (`read_by`), or of a format of camera raw that the engine
 * knows by its extension (`KNOWN_RAW` of the engine: Blackmagic RAW). No other is asked of.
 */
export function mayBeCameraRaw(media: Pick<Media, 'path' | 'read_by'>): boolean {
  return media.read_by !== undefined || /\.braw$/i.test(media.path);
}

/**
 * The states of the camera raw of a project, asked of the engine when the project opens (a new
 * `session`), when media that may be camera raw comes to the project or leaves it (`count`, of
 * those media: none is asked of where there are none), and when `refresh` is called. There is no timer: the state changes only as plugins are installed, which
 * `plugins.list` with `rescan` finds, and whoever rescans calls `refresh`.
 *
 * An engine that does not answer (an older one, the browser's stand-in) leaves nothing marked.
 */
export function useRawStatus(bridge: Pick<EngineBridge, 'call'>, session: number | null, count: number): RawStanding {
  const [states, setStates] = useState<RawStates>(NONE.states);
  const [asked, setAsked] = useState(0);
  // The answer of an engine that is gone, or of an earlier question, is not kept.
  const latest = useRef(0);
  useEffect(() => {
    const mine = ++latest.current;
    if (session === null || count === 0) { setStates(NONE.states); return; }
    void callEngine(bridge, 'raw.status').then(
      answer => {
        // An engine that answers something else (a stand-in of a test, an older engine) marks nothing.
        const media: readonly RawMediaState[] = Array.isArray(answer?.media) ? answer.media : [];
        if (latest.current === mine) setStates(new Map(media.map(each => [each.id, each])));
      },
      () => { if (latest.current === mine) setStates(NONE.states); },
    );
  }, [bridge, session, count, asked]);
  const refresh = useCallback(() => setAsked(times => times + 1), []);
  return useMemo(() => ({ states, refresh }), [states, refresh]);
}

/**
 * The mark of a medium of camera raw that cannot be read now, in the media pool and on a clip of
 * the timeline: a few words in the colour of what failed, as the line of a proxy that failed is,
 * with the plugin and the reason when pointed at. Nothing for media that can be read.
 */
export function RawMark({ media, className = 'pool-proxy' }: { media: string | null | undefined; className?: string }) {
  const words = useWords();
  const state = rawProblem(useContext(RawStatusContext).states, media);
  if (state === null) return null;
  return <span className={className} data-tone="bad" data-raw={state.state} data-test="raw-mark" title={rawTooltip(words, state)}>
    {rawLabel(words, state)}
  </span>;
}
