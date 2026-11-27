import { useContext, useEffect, useRef, useState } from 'react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Media, type PluginSettingValue, type RawGot } from '../engine';
import { GAP_KEYS, gapsOfMetadata } from './gaps';
import { RawStatusContext } from './rawStatus';

/** A value as it is shown: a choice by the label of its option where the plugin gives one. */
function shown(value: PluginSettingValue | string, options: { value: string; label?: string }[] | undefined): string {
  if (typeof value === 'string') return options?.find(option => option.value === value)?.label ?? value;
  return String(value);
}

/**
 * What the camera wrote of a medium of camera raw, in the details of the media pool (plan of phase 6,
 * R18), read-only: the value of each setting of the developing as the file says it (`said.camera` of
 * `raw.get`, named as the plugin names its settings), and the rest of what the camera wrote
 * (`said.metadata`, by the plugin's own names). Nothing of a medium that is not camera raw, nor of one
 * whose plugin cannot be used now, since only the plugin can read it. Of a sequence of CinemaDNG, the frames that
 * are missing and the WAV that is its sound are shown in words, first.
 */
export function RawCamera({ media, bridge, session }: { media: Media; bridge: Pick<EngineBridge, 'call'>; session: number }) {
  const labels = useWords().label.studio.cameraRaw;
  const state = useContext(RawStatusContext).states.get(media.id);
  const available = state?.state === 'available';
  const [said, setSaid] = useState<RawGot['said']>(null);
  const latest = useRef(0);
  useEffect(() => {
    const mine = ++latest.current;
    setSaid(null);
    if (!available) return;
    void callEngine(bridge, 'raw.get', { media: media.id }, { expectedSession: session }).then(
      // An engine that answers something else (an older one, a stand-in of a test) shows nothing.
      answer => { if (latest.current === mine) setSaid(answer?.said ?? null); },
      () => { if (latest.current === mine) setSaid(null); },
    );
  }, [bridge, session, media.id, available]);
  if (said === null) return null;
  const camera = Object.entries(said.camera ?? {});
  const written = said.metadata ?? {};
  const gaps = gapsOfMetadata(written);
  const sound = written[GAP_KEYS.sound] ?? null;
  const told: string[] = Object.values(GAP_KEYS);
  const metadata = Object.entries(written).filter(([name]) => !told.includes(name));
  if (camera.length === 0 && metadata.length === 0 && gaps === null && sound === null) return null;
  return <section className="pool-details" aria-label={labels.metadata} data-test="raw-camera">
    <h3>{labels.metadata}</h3>
    <dl>
      {gaps !== null && <div data-test="raw-missing-frames"><dt>{labels.missingFrames}</dt><dd title={gaps}>{gaps}</dd></div>}
      {sound !== null && <div data-test="raw-sound-file"><dt>{labels.soundFile}</dt><dd title={sound}>{sound}</dd></div>}
      {camera.map(([id, value]) => {
        const spec = said.specs.find(each => each.id === id);
        const text = shown(value, spec?.options);
        return <div key={`setting-${id}`} data-test={`raw-camera-${id}`}><dt>{spec?.label ?? id}</dt><dd title={text}>{text}</dd></div>;
      })}
      {metadata.map(([name, value]) => <div key={`metadata-${name}`} data-test={`raw-metadata-${name}`}>
        <dt>{name}</dt><dd title={String(value)}>{String(value)}</dd>
      </div>)}
    </dl>
  </section>;
}
