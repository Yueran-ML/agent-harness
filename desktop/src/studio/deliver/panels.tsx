/**
 * The panels of the Render Settings of the Deliver page (DaVinci Resolve's Video, Audio and File panels and its Advanced
 * Settings, Reference Manual 20, pp. 4046–4058), with those for what is burned into the picture and for HDR. Each sets a part of
 * the form (`form.ts`), and offers only what the file and the codec chosen take (`formats.ts`): what the form holds beside that
 * is kept, and not asked for.
 */
import { useState } from 'react';
import { useWords } from '../../app/locale';
import type { AudioStandard, Bus, RenderAnchor, RenderCodec, RenderProfile, RenderQuality, RenderRateConversion, RenderScaling, RenderSubtitleFormat, SubtitleTrack, Timeline } from '../engine';
import { RATES, rateKey } from '../inspector/TimelineSettings';
import { rateText } from '../timecode';
import { Count, Line, Pick, Row, Tick, useDeliverText } from './fields';
import { withCodec, withFile, withVideo, soundCodecOf, type DeliverForm } from './form';
import {
  ALPHA_PROFILES, carriesVivid, CODEC_NAMES, COMMON_RATES, encodersOf, FILE_NAMES, FILM_FILES, isFilm, lightInStream, pictureCodecsOf, PROFILE_NAMES, PROFILES,
  RATE_CONTROL, SOUND_BITRATES, SOUND_FILES, SOUND_NAMES, SOUND_RATES, soundCodecsOf, subtitleFormatsOf, takesBitrate, type DeliverFile, type SoundCodec,
} from './formats';
import { VIVID_ADJUST } from './vividSlot';

export interface PanelProps {
  form: DeliverForm;
  /** Change the form: what it is made of what it was. */
  update: (make: (old: DeliverForm) => DeliverForm) => void;
  timeline: Timeline | null;
}

/** The sizes of picture to choose from; others are typed. */
const SIZES: readonly [number, number][] = [[1280, 720], [1920, 1080], [2560, 1440], [3840, 2160], [1080, 1920], [1080, 1080]];
const ANCHORS: readonly RenderAnchor[] = ['top_left', 'top', 'top_right', 'left', 'center', 'right', 'bottom_left', 'bottom', 'bottom_right'];
const ANCHOR_WORDS = {
  top_left: 'Top left', top: 'Top', top_right: 'Top right', left: 'Left', center: 'Center', right: 'Right',
  bottom_left: 'Bottom left', bottom: 'Bottom', bottom_right: 'Bottom right',
} as const;
/** A side of a picture as the engine takes it: even, from 2 to 16384. */
const even = (pixels: number) => Math.min(16384, Math.max(2, Math.round(pixels / 2) * 2));

/** The Video panel: whether the picture is exported, its file and codec, and what the codec takes. */
export function VideoPanel({ form, update, timeline, platform }: PanelProps & { platform: string }) {
  const t = useDeliverText();
  const words = useWords().label.studio;
  const set = (change: Partial<DeliverForm>) => update(old => ({ ...old, ...change }));
  // Whether the size is typed: a size that is typed may be one of the list, and is still shown as typed.
  const [typed, setTyped] = useState(false);
  const listed = form.size !== null && SIZES.some(([width, height]) => width === form.size!.width && height === form.size!.height);
  const sizeKey = form.size === null ? 'timeline' : typed || !listed ? 'custom' : `${form.size.width}x${form.size.height}`;
  const control = RATE_CONTROL[form.codec];
  const profiles = PROFILES[form.codec];
  const files: readonly DeliverFile[] = form.video ? FILM_FILES : SOUND_FILES;
  const rates = timeline !== null && !RATES.some(rate => rateKey(rate) === rateKey(timeline.rate)) ? [...RATES, timeline.rate] : RATES;
  const codecName = (codec: RenderCodec) => (codec === 'prores' ? words.render.prores : CODEC_NAMES[codec]);
  return <div className="deliver-panel" role="tabpanel" data-panel="video">
    <Tick label={t('Export video')} checked={form.video} onChange={on => update(old => withVideo(old, on))} test="deliver-video" />
    <Pick label={t('Format')} value={form.extension} options={files.map(file => ({ value: file, label: `${FILE_NAMES[file]} (.${file})` }))}
      onChange={file => update(old => withFile(old, file))} test="deliver-format" />
    {form.video && isFilm(form.extension) && <>
      <Pick label={words.render.codec} value={form.codec} options={pictureCodecsOf(form.extension).map(codec => ({ value: codec, label: codecName(codec) }))}
        onChange={codec => update(old => withCodec(old, codec))} test="deliver-codec" />
      <Pick label={words.render.encoder} value={form.encoder ?? 'auto'}
        options={[{ value: 'auto', label: t('Auto') }, ...encodersOf(form.codec, platform).map(name => ({ value: name, label: name }))]}
        onChange={name => set({ encoder: name === 'auto' ? null : name })} test="deliver-encoder" />
      {profiles.length > 0 && <Pick label={t('Profile')} value={form.profile ?? 'auto'}
        options={[{ value: 'auto', label: t('Auto') }, ...profiles.map(profile => ({ value: profile, label: PROFILE_NAMES[profile] }))]}
        onChange={profile => set({ profile: profile === 'auto' ? null : profile as RenderProfile })} test="deliver-profile" />}
      {form.codec === 'prores' && form.profile !== null && ALPHA_PROFILES.includes(form.profile)
        && <Tick label={t('Export alpha')} checked={form.alpha} onChange={alpha => set({ alpha })} test="deliver-alpha" />}
      <Pick label={t('Resolution')} value={sizeKey} test="deliver-size"
        options={[
          { value: 'timeline', label: timeline === null ? t('Timeline') : `${t('Timeline')} (${timeline.width} × ${timeline.height})` },
          ...SIZES.map(([width, height]) => ({ value: `${width}x${height}`, label: `${width} × ${height}` })), { value: 'custom', label: t('Custom') },
        ]}
        onChange={(value) => {
          setTyped(value === 'custom');
          if (value === 'timeline') set({ size: null });
          else if (value === 'custom') set({ size: form.size ?? { width: timeline?.width ?? 1920, height: timeline?.height ?? 1080, scaling: 'fit' } });
          else { const [width, height] = value.split('x').map(Number); set({ size: { width, height, scaling: form.size?.scaling ?? 'fit' } }); }
        }} />
      {form.size !== null && <>
        {sizeKey === 'custom' && <>
          <Count label={t('Width')} value={form.size.width} min={2} max={16384} step={2} unit="px" test="deliver-width"
            onChange={width => update(old => (old.size === null ? old : { ...old, size: { ...old.size, width: even(width) } }))} />
          <Count label={t('Height')} value={form.size.height} min={2} max={16384} step={2} unit="px" test="deliver-height"
            onChange={height => update(old => (old.size === null ? old : { ...old, size: { ...old.size, height: even(height) } }))} />
        </>}
        <Pick label={t('Scaling')} value={form.size.scaling} test="deliver-scaling"
          options={[{ value: 'fit', label: t('Fit, with bars') }, { value: 'fill', label: t('Fill, cropping the rest') }, { value: 'stretch', label: t('Stretch') }]}
          onChange={scaling => update(old => (old.size === null ? old : { ...old, size: { ...old.size, scaling: scaling as RenderScaling } }))} />
      </>}
      <Pick label={t('Frame rate')} value={form.rate === null ? 'timeline' : rateKey(form.rate)} test="deliver-rate"
        options={[
          { value: 'timeline', label: timeline === null ? t('Timeline') : `${t('Timeline')} (${words.fps(rateText(timeline.rate))})` },
          ...rates.map(rate => ({ value: rateKey(rate), label: words.fps(rateText(rate)) })),
        ]}
        onChange={(value) => {
          if (value === 'timeline') { set({ rate: null }); return; }
          const [num, den] = value.split('/').map(Number);
          set({ rate: { num, den, conversion: form.rate?.conversion ?? 'nearest' } });
        }} />
      {form.rate !== null && <Pick label={t('Frame rate conversion')} value={form.rate.conversion} test="deliver-rate-conversion"
        options={[{ value: 'nearest', label: t('Nearest frame') }, { value: 'blend', label: t('Frame blend') }, { value: 'flow', label: t('Optical flow') }]}
        onChange={conversion => update(old => (old.rate === null ? old : { ...old, rate: { ...old.rate, conversion: conversion as RenderRateConversion } }))} />}
      <Pick label={t('Rate control')} value={control.bitrate && form.bitrate !== null ? 'bitrate' : 'quality'} test="deliver-rate-control"
        options={[{ value: 'quality', label: t('Constant quality') }, { value: 'bitrate', label: t('Bitrate'), disabled: !control.bitrate }]}
        onChange={mode => set({ bitrate: mode === 'bitrate' ? form.bitrate ?? { average: 8_000_000, max: null } : null })} />
      {control.bitrate && form.bitrate !== null ? <>
        <Count label={t('Average bitrate')} value={Math.round(form.bitrate.average / 1000)} min={100} max={800000} unit="kbps" test="deliver-bitrate"
          onChange={kilobits => update(old => (old.bitrate === null ? old : { ...old, bitrate: { ...old.bitrate, average: kilobits * 1000 } }))} />
        <Tick label={t('Limit the peak bitrate')} checked={form.bitrate.max !== null} test="deliver-bitrate-limit"
          onChange={on => update(old => (old.bitrate === null ? old : { ...old, bitrate: { ...old.bitrate, max: on ? Math.round(old.bitrate.average * 1.5) : null } }))} />
        {form.bitrate.max !== null && <Count label={t('Peak bitrate')} value={Math.round(form.bitrate.max / 1000)} min={Math.round(form.bitrate.average / 1000)} max={1600000}
          unit="kbps" test="deliver-bitrate-max"
          onChange={kilobits => update(old => (old.bitrate === null ? old : { ...old, bitrate: { ...old.bitrate, max: kilobits * 1000 } }))} />}
      </> : <Pick label={words.render.quality} value={form.quality} test="deliver-quality"
        options={[{ value: 'high', label: words.render.high }, { value: 'medium', label: words.render.medium }, { value: 'small', label: words.render.low }]}
        onChange={quality => set({ quality: quality as RenderQuality })} />}
      {control.keyframes && <>
        <Pick label={t('Key frames')} value={form.keyframes === null ? 'auto' : 'every'} test="deliver-keyframes-mode"
          options={[{ value: 'auto', label: t('Auto') }, { value: 'every', label: t('Every so many frames') }]}
          onChange={mode => set({ keyframes: mode === 'auto' ? null : form.keyframes ?? 50 })} />
        {form.keyframes !== null && <Count label={t('Key frame interval')} value={form.keyframes} min={1} max={6000} test="deliver-keyframes" onChange={keyframes => set({ keyframes })} />}
      </>}
      {control.bFrames && <Pick label={t('B-frames')} value={form.bFrames === null ? 'auto' : String(form.bFrames)} test="deliver-b-frames"
        options={[{ value: 'auto', label: t('Auto') }, ...[0, 1, 2, 3, 4, 5, 6, 7].map(count => ({ value: String(count), label: String(count) }))]}
        onChange={count => set({ bFrames: count === 'auto' ? null : Number(count) })} />}
    </>}
  </div>;
}

/** The buses of a timeline that an export may render: its main outputs (those that output to no bus) and the bus monitored. */
export function renderBuses(timeline: Timeline | null): Bus[] {
  const buses = timeline?.buses ?? [];
  const monitored = timeline?.audio?.monitor ?? null;
  return buses.filter(bus => bus.id === monitored || (bus.strip?.outputs ?? []).length === 0);
}

/** The Audio panel: the codec of the sound and its rates, which buses are rendered, and Audio Normalization. */
export function AudioPanel({ form, update, timeline, standards }: PanelProps & { standards: readonly AudioStandard[] }) {
  const t = useDeliverText();
  const set = (change: Partial<DeliverForm>) => update(old => ({ ...old, ...change }));
  const codec = soundCodecOf(form);
  const held = soundCodecsOf(form.extension);
  const film = form.video && isFilm(form.extension);
  const rates = SOUND_RATES[codec] ?? COMMON_RATES;
  const buses = renderBuses(timeline);
  const several = film && form.buses.length > 1;
  const normalize = form.normalize;
  return <div className="deliver-panel" role="tabpanel" data-panel="audio">
    <Pick label={t('Audio codec')} value={form.soundCodec !== null && held.includes(form.soundCodec) ? form.soundCodec : 'auto'} test="deliver-sound-codec"
      options={[{ value: 'auto', label: `${t('Auto')} (${SOUND_NAMES[held[0]]})` }, ...held.map(each => ({ value: each, label: SOUND_NAMES[each] }))]}
      onChange={value => set({ soundCodec: value === 'auto' ? null : value as SoundCodec })} />
    {takesBitrate(codec) && <Pick label={t('Audio bitrate')} value={String(form.soundBitrate)} test="deliver-sound-bitrate"
      options={SOUND_BITRATES.map(rate => ({ value: String(rate), label: `${rate / 1000} kbps` }))}
      onChange={rate => set({ soundBitrate: Number(rate) as DeliverForm['soundBitrate'] })} />}
    {form.extension === 'mxf'
      ? <Row label={t('Sample rate')}><span className="mono">48 kHz</span></Row>
      : <Pick label={t('Sample rate')} value={form.soundRate !== null && rates.includes(form.soundRate) ? String(form.soundRate) : 'timeline'} test="deliver-sound-rate"
        options={[
          { value: 'timeline', label: timeline === null ? t('Timeline') : `${t('Timeline')} (${timeline.sample_rate / 1000} kHz)` },
          ...rates.map(rate => ({ value: String(rate), label: `${rate / 1000} kHz` })),
        ]}
        onChange={rate => set({ soundRate: rate === 'timeline' ? null : Number(rate) })} />}
    <fieldset className="deliver-group" data-test="deliver-buses">
      <legend className="deliver-label">{t('Buses')}</legend>
      {buses.length === 0 && <p className="caption">{t('The bus that is monitored is rendered')}</p>}
      {buses.map(bus => <Tick key={bus.id} label={bus.name} note={bus.id === timeline?.audio?.monitor ? t('Monitored') : undefined}
        checked={form.buses.includes(bus.id)} disabled={!film && form.buses.length > 0 && !form.buses.includes(bus.id)}
        onChange={on => set({ buses: on ? buses.filter(each => each.id === bus.id || form.buses.includes(each.id)).map(each => each.id) : form.buses.filter(each => each !== bus.id) })} />)}
      {buses.length > 0 && form.buses.length === 0 && <p className="caption">{t('With none checked, the bus that is monitored is rendered')}</p>}
      {several && <p className="caption">{t('Each bus checked is a track of sound of the film')}</p>}
    </fieldset>
    {film && <Tick label={t('One track per channel')} checked={form.splitChannels} onChange={splitChannels => set({ splitChannels })} test="deliver-split" />}
    <Tick label={t('Normalize audio')} checked={normalize !== null && !several} disabled={several || standards.length === 0} test="deliver-normalize"
      onChange={on => set({ normalize: on ? { standard: standards[0]?.id ?? '', target: null, mode: 'normalize' } : null })} />
    {several && <p className="caption">{t('Audio is normalized where one bus is rendered')}</p>}
    {normalize !== null && !several && <>
      <Pick label={t('Loudness standard')} value={normalize.standard} test="deliver-standard"
        options={standards.map(each => ({ value: each.id, label: each.name }))}
        onChange={standard => set({ normalize: { ...normalize, standard, target: null } })} />
      <Pick label={t('Normalization')} value={normalize.mode} test="deliver-normalize-mode"
        options={[{ value: 'normalize', label: t('Gain alone') }, { value: 'optimize', label: t('Gain and a limiter') }]}
        onChange={mode => set({ normalize: { ...normalize, mode: mode as 'normalize' | 'optimize' } })} />
      <Tick label={t('Set a target of my own')} checked={normalize.target !== null} test="deliver-target-on"
        onChange={on => set({ normalize: { ...normalize, target: on ? standards.find(each => each.id === normalize.standard)?.target ?? -14 : null } })} />
      {normalize.target !== null && <Count label={t('Target loudness')} value={normalize.target} min={-60} max={0} step={0.5} unit="LUFS" test="deliver-target"
        onChange={target => set({ normalize: { ...normalize, target } })} />}
    </>}
  </div>;
}

/** The subtitle tracks of a timeline, in its order. */
export function subtitleTracks(timeline: Timeline | null): SubtitleTrack[] {
  return timeline?.tracks.filter((track): track is SubtitleTrack => track.kind === 'subtitle') ?? [];
}

const FORMAT_WORDS = { srt: 'SRT file beside the film', vtt: 'WebVTT file beside the film', embedded: 'Track inside the file', burned: 'Burned into the picture' } as const;

/** The File panel: which subtitle tracks go out, and how each is written. */
export function SubtitlePanel({ form, update, timeline }: PanelProps) {
  const t = useDeliverText();
  const tracks = subtitleTracks(timeline);
  const ways = subtitleFormatsOf(form.extension).filter(way => form.video || way === 'srt' || way === 'vtt');
  const clips = form.mode === 'clips' && form.video;
  const check = (id: string, on: boolean) => update(old => ({ ...old, subtitleTracks: on ? [...old.subtitleTracks.filter(each => each !== id), id] : old.subtitleTracks.filter(each => each !== id) }));
  const way = (format: RenderSubtitleFormat, on: boolean) => update(old => ({ ...old, subtitleFormats: on ? [...old.subtitleFormats.filter(each => each !== format), format] : old.subtitleFormats.filter(each => each !== format) }));
  return <div className="deliver-panel" role="tabpanel" data-panel="file">
    {clips && <p className="caption">{t('Individual clips have no subtitles')}</p>}
    <fieldset className="deliver-group" disabled={clips} data-test="deliver-subtitle-tracks">
      <legend className="deliver-label">{t('Subtitle tracks')}</legend>
      {tracks.length === 0 && <p className="caption">{t('The timeline has no subtitle track')}</p>}
      {tracks.map(track => <Tick key={track.id} label={track.language ? `${track.name} · ${track.language}` : track.name}
        checked={form.subtitleTracks.includes(track.id)} onChange={on => check(track.id, on)} />)}
    </fieldset>
    <fieldset className="deliver-group" disabled={clips || form.subtitleTracks.length === 0} data-test="deliver-subtitle-formats">
      <legend className="deliver-label">{t('Write them as')}</legend>
      {ways.map(each => <Tick key={each} label={t(FORMAT_WORDS[each])} checked={form.subtitleFormats.includes(each)} onChange={on => way(each, on)} test={`deliver-subtitles-${each}`} />)}
    </fieldset>
  </div>;
}

/** The Burn-in panel: a watermark, a picture chosen in the dialog of the system or a line of text, and a line of data. */
export function BurnPanel({ form, update, onChooseWatermark }: PanelProps & { onChooseWatermark: () => void }) {
  const t = useDeliverText();
  const mark = form.watermark;
  const data = form.data;
  const setMark = (change: Partial<DeliverForm['watermark']>) => update(old => ({ ...old, watermark: { ...old.watermark, ...change } }));
  const setData = (change: Partial<DeliverForm['data']>) => update(old => ({ ...old, data: { ...old.data, ...change } }));
  const anchors = ANCHORS.map(anchor => ({ value: anchor, label: t(ANCHOR_WORDS[anchor]) }));
  const alpha = form.alpha && form.codec === 'prores' && form.profile !== null && ALPHA_PROFILES.includes(form.profile);
  if (!form.video) return <div className="deliver-panel" role="tabpanel" data-panel="burn"><p className="caption">{t('The sound alone has no picture to burn anything into')}</p></div>;
  return <div className="deliver-panel" role="tabpanel" data-panel="burn">
    {alpha && <p className="caption" role="note">{t('A film with alpha takes nothing that is burned in')}</p>}
    <Pick label={t('Watermark')} value={mark.kind} disabled={alpha} test="deliver-watermark"
      options={[{ value: 'none', label: t('None') }, { value: 'image', label: t('Picture') }, { value: 'text', label: t('Text') }]}
      onChange={kind => setMark({ kind, size: kind === 'text' ? 0.04 : 0.15 })} />
    {mark.kind === 'image' && <Row label={t('Picture')}>
      <button type="button" className="btn btn-quiet" disabled={alpha} onClick={onChooseWatermark} data-test="deliver-watermark-choose">{t('Choose a picture')}</button>
      <span className="caption deliver-file-name" title={mark.image?.name}>{mark.image?.name ?? t('No picture chosen')}</span>
    </Row>}
    {mark.kind === 'text' && <Line label={t('Text')} value={mark.text} longest={256} disabled={alpha} onChange={text => setMark({ text })} test="deliver-watermark-text" />}
    {mark.kind !== 'none' && <>
      <Pick label={t('Position')} value={mark.anchor} options={anchors} disabled={alpha} onChange={anchor => setMark({ anchor })} test="deliver-watermark-anchor" />
      <Count label={t('Size')} value={Math.round(mark.size * 100)} min={1} max={mark.kind === 'text' ? 50 : 100} unit="%" disabled={alpha} test="deliver-watermark-size"
        onChange={percent => setMark({ size: percent / 100 })} />
      <Count label={t('Opacity')} value={Math.round(mark.opacity * 100)} min={1} max={100} unit="%" disabled={alpha} test="deliver-watermark-opacity"
        onChange={percent => setMark({ opacity: percent / 100 })} />
    </>}
    <fieldset className="deliver-group" disabled={alpha} data-test="deliver-data">
      <legend className="deliver-label">{t('Data burn-in')}</legend>
      <Tick label={t('Record timecode')} checked={data.timecode} onChange={timecode => setData({ timecode })} test="deliver-data-timecode" />
      <Tick label={t('Source timecode')} checked={data.sourceTimecode} onChange={sourceTimecode => setData({ sourceTimecode })} test="deliver-data-source" />
      <Tick label={t('Clip name')} checked={data.clipName} onChange={clipName => setData({ clipName })} test="deliver-data-clip" />
      <Tick label={t('Frame number')} checked={data.frame} onChange={frame => setData({ frame })} test="deliver-data-frame" />
      <Line label={t('Text')} value={data.text} longest={256} onChange={text => setData({ text })} test="deliver-data-text" />
      <Pick label={t('Position')} value={data.anchor} options={anchors} onChange={anchor => setData({ anchor })} test="deliver-data-anchor" />
      <Tick label={t('Dark box behind the line')} checked={data.background} onChange={background => setData({ background })} test="deliver-data-background" />
    </fieldset>
  </div>;
}

/**
 * The HDR panel: how the file comes by the light of its content (MaxCLL and MaxFALL), and the metadata of HDR Vivid, which is
 * named as uncertified and shown without a logo (PROTOCOL.md, "The HDR of an export"). All of it is of a film whose output is of
 * PQ. Beneath the settings of HDR Vivid is the place of its adjustment panel (`vividSlot.tsx`).
 */
export function HdrPanel({ form, update, timeline, pq }: PanelProps & { pq: boolean }) {
  const t = useDeliverText();
  const set = (change: Partial<DeliverForm>) => update(old => ({ ...old, ...change }));
  const vivid = form.vivid;
  const setVivid = (change: Partial<DeliverForm['vivid']>) => update(old => ({ ...old, vivid: { ...old.vivid, ...change } }));
  const carried = form.video && carriesVivid(form.codec, form.extension);
  const off = !pq || !form.video;
  const Adjust = VIVID_ADJUST;
  return <div className="deliver-panel" role="tabpanel" data-panel="hdr">
    {!form.video ? <p className="caption" role="note">{t('The sound alone has no HDR')}</p>
      : !pq && <p className="caption" role="note" data-test="deliver-not-pq">{t('The output of the project is not PQ, so nothing of HDR is written')}</p>}
    <Pick label={t('Content light level')} value={form.light} disabled={off} test="deliver-light"
      options={[{ value: 'written', label: t('As measured while writing') }, { value: 'given', label: t('Given numbers') }, { value: 'measure', label: t('Measure first') }]}
      onChange={light => set({ light })} />
    {form.light === 'given' && <>
      <Count label="MaxCLL" value={form.maxCll} min={1} max={10000} unit="nits" disabled={off} onChange={maxCll => set({ maxCll })} test="deliver-max-cll" />
      <Count label="MaxFALL" value={form.maxFall} min={1} max={10000} unit="nits" disabled={off} onChange={maxFall => set({ maxFall })} test="deliver-max-fall" />
    </>}
    {form.light === 'measure' && <p className="caption">{lightInStream(form.codec) ? t('The film is drawn once before it is written, which takes about twice as long')
      : t('This codec says the light in the file alone, so no pass is run first')}</p>}
    <Tick label={t('HDR Vivid metadata (uncertified)')} checked={vivid.enabled && carried} disabled={off || !carried} onChange={enabled => setVivid({ enabled })} test="deliver-vivid" />
    {form.video && !carried && <p className="caption">{t('HDR Vivid is written into HEVC in MP4 or QuickTime')}</p>}
    {vivid.enabled && carried && !off && <>
      <Pick label={t('Statistics')} value={vivid.statistics} test="deliver-vivid-statistics"
        options={[{ value: 'frame', label: t('Of each frame') }, { value: 'scene', label: t('Of each scene, measured first') }]}
        onChange={statistics => setVivid({ statistics })} />
      <Pick label={t('Tone mapping curve')} value={vivid.curve} test="deliver-vivid-curve"
        options={[
          { value: 'display', label: t('Left to the display') }, { value: 'base', label: t('Base curve for given displays') },
          // The curve that the adjustment panel gives: offered once the panel is there, or where a job that was loaded has one.
          ...(Adjust !== null || vivid.curve === 'given' ? [{ value: 'given' as const, label: t('Adjusted') }] : []),
        ]}
        onChange={curve => setVivid({ curve })} />
      {vivid.curve === 'base' && <>
        <Count label={t('Display peak')} value={vivid.targets[0] ?? 1000} min={101} max={10000} unit="nits" test="deliver-vivid-target"
          onChange={nits => setVivid({ targets: [nits, ...vivid.targets.slice(1)] })} />
        <Tick label={t('A second display')} checked={vivid.targets.length > 1} test="deliver-vivid-second"
          onChange={on => setVivid({ targets: on ? [vivid.targets[0] ?? 1000, (vivid.targets[0] ?? 1000) === 600 ? 1000 : 600] : vivid.targets.slice(0, 1) })} />
        {vivid.targets.length > 1 && <Count label={t('Second display peak')} value={vivid.targets[1]} min={101} max={10000} unit="nits" test="deliver-vivid-target-2"
          onChange={nits => setVivid({ targets: [vivid.targets[0], nits] })} />}
      </>}
      {/* SLOT studio5-vivid-panel: the adjustment panel of HDR Vivid mounts here (see `vividSlot.tsx`); this page writes none of it. */}
      <div className="deliver-vivid-slot" data-slot="hdr-vivid-adjust" data-test="deliver-vivid-slot">
        {Adjust !== null && <Adjust value={vivid} timeline={timeline} disabled={off} onChange={setVivid} />}
      </div>
    </>}
  </div>;
}

/** The Advanced panel: the timecode of the first frame of the file, that of the timeline where none is typed. */
export function AdvancedPanel({ form, update, placeholder, invalid }: PanelProps & { placeholder: string; invalid: boolean }) {
  const t = useDeliverText();
  if (!form.video) return <div className="deliver-panel" role="tabpanel" data-panel="advanced"><p className="caption">{t('The sound alone has no timecode')}</p></div>;
  return <div className="deliver-panel" role="tabpanel" data-panel="advanced">
    <Line label={t('Start timecode')} value={form.startTimecode} placeholder={placeholder} mono invalid={invalid} longest={12}
      onChange={startTimecode => update(old => ({ ...old, startTimecode }))} test="deliver-start-timecode" />
    <p className="caption">{invalid ? t('This is not a timecode at the frame rate of the film') : t('Left empty, the file starts at the timecode of the timeline')}</p>
  </div>;
}
