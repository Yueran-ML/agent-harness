import { useContext } from 'react';
import { useWords } from '../../app/locale';
import type { Clip, Timeline } from '../engine';
import { clipAngle, switchAngle } from '../timeline/multicamClip';
import { NestedTimelines } from '../timeline/nested';
import type { Commit } from './useCommit';
import '../timeline/multicamClip.css';

/**
 * The multicam clip that the selected clips are cut from, in the Inspector (Reference Manual 20,
 * pp. 894–899): its name, and the angle that their picture and their sound show, each a choice of
 * its angles that switches them, as Switch Multicam Clip Angle of the right-click menu does (the
 * picture alone, or the sound alone, of every clip chosen of that kind). Shown where the clips
 * chosen of a multicam clip are all of the same one; a choice where they show different angles
 * shows none of them until one is chosen.
 */
export function ClipMulticam({ clips, timeline, commit, locked }: { clips: readonly { clip: Clip; kind: 'video' | 'audio' }[]; timeline: Timeline; commit: Commit; locked: boolean }) {
  const words = useWords().label.studio;
  const warning = useWords().hint.studio.edit.nested_silent;
  const text = words.multicamClip;
  const names = useContext(NestedTimelines);
  const shown = clips.flatMap(({ clip, kind }) => {
    const angle = clipAngle(clip, names);
    return angle && clip.source.kind === 'nested' ? [{ clip, kind, angle, container: clip.source.timeline }] : [];
  });
  if (shown.length === 0) return null;
  const container = shown[0].container;
  if (shown.some(each => each.container !== container)) return null;
  const named = names.get(container);
  const angles = named?.angles ?? [];
  const row = (kind: 'video' | 'audio') => {
    const ofKind = shown.filter(each => each.kind === kind);
    if (ofKind.length === 0) return null;
    const index = ofKind.every(each => each.angle.index === ofKind[0].angle.index) ? ofKind[0].angle.index : -1;
    const label = text[kind === 'video' ? 'Video Angle' : 'Audio Angle'];
    const ids = ofKind.map(each => each.clip.id);
    return <>
      <span className="caption">{label}</span>
      <select className="field" aria-label={label} value={index >= 0 ? String(index) : ''} disabled={locked} data-test={`multicam-${kind}-angle`}
        onChange={event => {
          const chosen = Number(event.target.value);
          if (event.target.value === '' || !Number.isInteger(chosen)) return;
          void commit(now => (now.id === timeline.id ? [switchAngle(now.id, ids, chosen, kind)] : null));
        }}>
        {index < 0 && <option value="" disabled />}
        {angles.map((angle, at) => <option key={at} value={String(at)}>{angle.name}</option>)}
      </select>
    </>;
  };
  return <section className="inspector-multicam" aria-label={text['Multicam Clip']} data-test="inspector-multicam">
    {shown.some(({ clip, kind }) => kind === 'audio' &&
      ((named?.sampleRate != null && named.sampleRate !== timeline.sample_rate) ||
        clip.reverse || clip.retime || (clip.speed && clip.speed.num !== clip.speed.den))) &&
        <p role="alert">{warning}</p>}
    <span className="caption">{text['Multicam Clip']}</span>
    <span className="inspector-name" data-test="multicam-container">{named?.name ?? container}</span>
    {row('video')}
    {row('audio')}
  </section>;
}
