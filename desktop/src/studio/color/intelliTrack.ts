import { useEffect, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import type { VideoAiLabel, VideoAiSentence } from '../../messages/videoAi';
import { callEngine, type TrackEnded } from '../engine';

/**
 * IntelliTrack (Reference Manual 20, pp. 2770, 3234; PROTOCOL.md, "Window tracking"), as the Tracker palette of the Color page and
 * the Tracker of the Fusion page offer it: the crosshairs of the point tracker, or the patterns of a Tracker, placed at each frame
 * where a model of points puts them. Its models are the engine's: causal BootsTAPIR, else VitTrack. What is said of it is in the
 * words of the video AI (`messages/videoAi.ts`).
 */

/** The models that IntelliTrack runs, by their ids in the AI models: BootsTAPIR where it is installed, else VitTrack. */
export const INTELLITRACK_MODELS: readonly string[] = ['bootstapir_causal', 'vittrack'];

/** The labels of IntelliTrack: its name, the Point button of the Fusion Tracker that chooses the tracker of old, and their group. */
export const INTELLITRACK_LABELS = {
  intelli: 'IntelliTrack', point: 'Point', mode: 'Tracking mode',
} as const satisfies Record<string, VideoAiLabel>;

/** What is said where its models are not installed, and where its model failed as a track went. */
export const INTELLITRACK_SAID = {
  needed: 'IntelliTrack needs BootsTAPIR or VitTrack, and neither is installed. Download one in the AI models of the Project Settings.',
  failed: 'The model of IntelliTrack failed, so the track stopped. The frames already tracked are kept.',
} as const satisfies Record<string, VideoAiSentence>;

/** A model as `ai.models` tells it: its id, and how it stands. */
interface ModelState { id: string; state: string }

/**
 * Whether one of IntelliTrack's models is installed (or imported), as `ai.models` tells its models; null where the answer tells
 * none (an engine that has no AI, a mock).
 */
export function intelliTrackReady(models: readonly ModelState[] | undefined): boolean | null {
  if (!Array.isArray(models)) return null;
  return models.some(model => INTELLITRACK_MODELS.includes(model.id) && (model.state === 'installed' || model.state === 'imported'));
}

/**
 * Whether IntelliTrack can run on the engine of `bridge`, read once by `ai.models` each time it is chosen (`chosen`): true where one
 * of its models is installed, false where neither is, null while it is not known or not chosen. A page says so above its controls
 * where it is false (spec of the video AI, §17.2).
 */
export function useIntelliTrackReady(bridge: (Pick<EngineBridge, 'call'> & Partial<Pick<EngineBridge, 'onEvent'>>) | null, chosen: boolean): boolean | null {
  const [ready, setReady] = useState<boolean | null>(null);
  useEffect(() => {
    if (!chosen || bridge === null) return undefined;
    let live = true;
    let version = 0;
    const read = () => {
    const current = ++version;
    setReady(null);
    void callEngine(bridge, 'ai.models').then(
      (answer) => { if (live && current === version) setReady(intelliTrackReady(answer?.models)); },
      () => { if (live && current === version) setReady(null); },
    );
    };
    read();
    const off = bridge.onEvent?.(event => { if (event.kind === 'notification' && event.method === 'ai.changed') read(); });
    return () => { live = false; off?.(); };
  }, [bridge, chosen]);
  return chosen ? ready : null;
}

/**
 * What is said of a track that IntelliTrack's model ended (`reason: "model"`): that its models are not installed, where the engine
 * told the models that the track needs (`result`), else that the model failed as the track went; null for any other end.
 */
export function modelEnded(told: TrackEnded, said: Readonly<Record<VideoAiSentence, string>>): string | null {
  if (told.phase !== 'failed' || told.reason !== 'model') return null;
  return said[told.result !== undefined ? INTELLITRACK_SAID.needed : INTELLITRACK_SAID.failed];
}
