import { useId, useState } from 'react';
import { useWords } from '../../app/locale';
import type { Op, Rate, Timeline } from '../engine';
import { dropsFrames, enteredStart, rateText, startTimecode, timecodeAtRate, timecodeText } from '../timecode';
import { useMarkerText } from '../timeline/markerWords';
import { ChoiceField, NumberField, TextField } from './fields';
import type { Commit } from './useCommit';

/** Sizes of picture to choose from, as DaVinci Resolve lists them; others are typed. */
const SIZES: readonly [number, number][] = [[1280, 720], [1920, 1080], [2560, 1440], [3840, 2160], [4096, 2160], [1080, 1920], [1080, 1080]];
/** Frame rates to choose from, here and for a new timeline. */
export const RATES: readonly Rate[] = [
  { num: 24000, den: 1001 }, { num: 24, den: 1 }, { num: 25, den: 1 }, { num: 30000, den: 1001 }, { num: 30, den: 1 },
  { num: 48, den: 1 }, { num: 50, den: 1 }, { num: 60000, den: 1001 }, { num: 60, den: 1 },
];
/** The sample rates that the engine takes. */
const SAMPLE_RATES = [44100, 48000, 96000] as const;
/** A size that the engine takes: even, from 16 to 16384 pixels. */
const even = (pixels: number) => Math.min(16384, Math.max(16, Math.floor(pixels / 2) * 2));
export const rateKey = (rate: Rate) => `${rate.num}/${rate.den}`;

/**
 * The settings of the timeline: its name, the size of its picture, its frame rate and the rate of
 * its sound, each sent as one change. As in DaVinci Resolve, the frame rate is locked once the
 * timeline has a clip or a subtitle, and says that a new timeline can take another; the other
 * settings stay open. Should the engine still refuse a rate (content came meanwhile), it is said
 * in a sentence of its own.
 *
 * The timecode that the timeline starts at is typed whole, `01:00:00:00`, and whether it drops
 * frames is offered only at a rate that can (29.97 and its whole multiples). A change of the
 * rate keeps what the start is written as: one hour is one hour at the new rate, sent with it.
 */
export function TimelineSettings({ timeline, commit }: { timeline: Timeline; commit: Commit }) {
  const words = useWords();
  const labels = words.label.studio.inspector;
  const hints = words.hint.studio.inspector;
  const mt = useMarkerText();
  const start = startTimecode(timeline);
  const startText = timecodeText(start, timeline.rate);
  const set = (change: Omit<Extract<Op, { op: 'set_timeline' }>, 'op' | 'id'>) =>
    void commit(() => [{ op: 'set_timeline', id: timeline.id, ...change }], { overrides: { out_of_source: hints.rateRefused } });
  const rateNote = useId();
  const [custom, setCustom] = useState<string | null>(null);
  const hasClips = timeline.tracks.some(track => track.kind === 'subtitle' ? track.cues.length > 0 : track.clips.length > 0);
  const size = SIZES.find(([width, height]) => width === timeline.width && height === timeline.height);
  const rates = RATES.some(rate => rateKey(rate) === rateKey(timeline.rate)) ? RATES : [...RATES, timeline.rate];
  return <div className="inspector-panel" data-panel="timeline">
    <TextField name="name" label={labels.name} value={timeline.name} onCommit={name => set({ name: name.trim() })} />
    <ChoiceField name="resolution" label={labels.resolution} value={size && custom !== timeline.id ? `${size[0]}x${size[1]}` : 'custom'}
      options={[...SIZES.map(([width, height]) => ({ value: `${width}x${height}`, label: `${width} × ${height}` })), { value: 'custom', label: labels.custom }]}
      onCommit={value => {
        setCustom(value === 'custom' ? timeline.id : null);
        if (value === 'custom') {
          document.querySelector<HTMLInputElement>('[data-panel="timeline"] [data-field="width"] input')?.select();
          return;
        }
        const [width, height] = value.split('x').map(Number);
        set({ width, height });
      }} />
    <NumberField name="width" label={labels.width} value={timeline.width} fallback={1920} unit="px" min={16} max={16384} digits={0} scrub={2} fit={even}
      onCommit={width => set({ width })} />
    <NumberField name="height" label={labels.height} value={timeline.height} fallback={1080} unit="px" min={16} max={16384} digits={0} scrub={2} fit={even}
      onCommit={height => set({ height })} />
    <ChoiceField name="rate" label={labels.frameRate} value={rateKey(timeline.rate)} disabled={hasClips} describedBy={hasClips ? rateNote : undefined}
      options={rates.map(rate => ({ value: rateKey(rate), label: words.label.studio.fps(rateText(rate)) }))}
      onCommit={value => {
        const [num, den] = value.split('/').map(Number);
        set({ rate: { num, den }, ...(timeline.start_timecode ? { start_timecode: timecodeAtRate(timeline.start_timecode, timeline.rate, { num, den }) } : {}) });
      }} />
    {hasClips && <p id={rateNote} className="caption inspector-note" data-test="rate-locked">{hints.rate}</p>}
    <TextField name="start_timecode" label={mt('Start timecode')} value={startText} validate={text => enteredStart(text, timeline.rate, start.drop_frame) ? null : words.label.studio.invalidStudioStart}
      onCommit={text => { const read = enteredStart(text, timeline.rate, start.drop_frame); if (read) set({ start_timecode: read }); }} />
    {dropsFrames(timeline.rate) && <ChoiceField name="drop_frame" label={mt('Drop frame timecode')} value={start.drop_frame ? 'drop' : 'whole'}
      options={[{ value: 'whole', label: mt('Non-drop frame') }, { value: 'drop', label: mt('Drop frame') }]}
      onCommit={value => set({ start_timecode: enteredStart(startText, timeline.rate, value === 'drop') ?? start })} />}
    <ChoiceField name="sample_rate" label={labels.sampleRate} value={String(timeline.sample_rate)}
      options={SAMPLE_RATES.map(rate => ({ value: String(rate), label: `${rate / 1000} kHz` }))}
      onCommit={value => set({ sample_rate: Number(value) })} />
  </div>;
}
