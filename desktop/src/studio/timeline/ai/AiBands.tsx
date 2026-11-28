import { useEffect, useState } from 'react';
import { useAiShell, type AiClipDrawingProps } from '../../ai/context';
import { callEngine } from '../../engine';
import { bandAsks, bandSpans, runsOf, timelineOfClip, type BandAsk, type BandKind } from '../../inspector/ai/picture';
import type { ItemRuns } from '../../videoAiEngine';
import '../../inspector/ai/picture.css';

/** The kinds of video jobs whose news says that what a band shows may have grown. */
const BAND_KINDS: ReadonlySet<string> = new Set<BandKind>(['speed_warp', 'ultra_nr', 'depth', 'magic_mask']);
/** How often, at most, the bands of a clip ask again while jobs of their kinds go on. */
export const BANDS_EVERY_MS = 1000;

/**
 * The bands of what models have made of a clip of picture, along its foot (spec of the video AI round, §6.2, §17.6): one for Speed
 * Warp where it draws the clip, one for UltraNR where it is in force, and one for each Depth Map and Magic Mask of a node of its
 * grade, each over the spans of the clip whose frames are made, as `video.series` tells the runs held of the series that the job of
 * its kind makes, without running it. They are laid out in shares of the clip (a clip of picture is not drawn again at a zoom), told
 * at up to `BAND_SAMPLES` places along it through its speed, its direction and its speed points.
 *
 * They are asked again as the clip changes, and at most every second while jobs of their kinds tell their progress or end, whoever
 * asked them. The timeline of the clip, and the project's Frame Interpolation that decides whether Speed Warp draws it, are read of
 * the AI context of the moment. Nothing is drawn of a clip that has none of them, nor without the AI context; the bands are not read
 * out, as they show what the job bar and the inspector say.
 */
export function AiBands({ clip, media, rate, bridge, session }: AiClipDrawingProps) {
  const shell = useAiShell();
  const project = shell?.now()?.project ?? null;
  const timeline = project === null ? null : timelineOfClip(project, clip.id);
  const asks: BandAsk[] = timeline === null ? [] : bandAsks(project, timeline.id, clip);
  // What the bands are asked of, as one value: the effects below run again only where it changes.
  const asked = JSON.stringify(asks);
  const [runs, setRuns] = useState<Readonly<Record<string, ItemRuns>>>({});
  const [news, setNews] = useState(0);

  // News of a job of the kinds of the bands: asked again once a second has passed, at most.
  useEffect(() => {
    if (asked === '[]') return undefined;
    let waiting: ReturnType<typeof setTimeout> | null = null;
    const stop = bridge.onEvent((event) => {
      if (event.kind !== 'notification' || event.session !== session) return;
      if (event.method !== 'video.job.progress' && event.method !== 'video.job.finished') return;
      const kind = event.params !== null && typeof event.params === 'object' ? (event.params as { kind?: unknown }).kind : null;
      if (typeof kind !== 'string' || !BAND_KINDS.has(kind) || waiting !== null) return;
      waiting = setTimeout(() => { waiting = null; setNews(count => count + 1); }, BANDS_EVERY_MS);
    });
    return () => {
      stop();
      if (waiting !== null) clearTimeout(waiting);
    };
  }, [bridge, session, asked]);

  // The runs held of each band, by `video.series`: none where the engine refuses (a mock, an engine of before the round).
  useEffect(() => {
    const bands = JSON.parse(asked) as BandAsk[];
    if (bands.length === 0) return undefined;
    let live = true;
    void Promise.all(bands.map(band => callEngine(bridge, 'video.series', { job: band.job }, { expectedSession: session })
      .then(answer => runsOf(answer, media.id), () => [] as ItemRuns)))
      .then((found) => {
        if (live) setRuns(Object.fromEntries(bands.map((band, at) => [band.id, found[at]])));
      });
    return () => { live = false; };
  }, [bridge, session, asked, media.id, news]);

  if (asks.length === 0) return null;
  return <span className="timeline-clip-ai picture-ai-bands" aria-hidden="true" data-clip={clip.id} data-test="ai-bands">
    {asks.map((ask, row) => <span key={ask.id} className="picture-ai-band" data-kind={ask.kind} data-band={ask.id} style={{ bottom: `${row * 3}px` }}>
      {bandSpans(clip, rate, media, runs[ask.id] ?? [], ask.kind).map(span => <span key={span.from} className="picture-ai-band-run"
        data-from={span.from} data-to={span.to}
        style={{ left: `${(span.from * 100).toFixed(3)}%`, width: `${((span.to - span.from) * 100).toFixed(3)}%` }} />)}
    </span>)}
  </span>;
}
