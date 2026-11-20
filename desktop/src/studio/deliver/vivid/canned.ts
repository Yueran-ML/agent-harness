/**
 * What the replay of the page in a browser answers `render.hdr.preview`, where there is no
 * engine: the same frame whatever is asked, so that the panel of HDR Vivid draws. Nothing is
 * measured and nothing is checked: the statistics are those of one frame of a film mastered for
 * 1000 nits, and every curve is one shape kept as numbers (a base curve of `m_p` 3.75 and `m_m`
 * 2.4, worked out once) laid to the display that is asked for. They show the panel; they say
 * nothing of the picture or of the parameters that are set.
 */
import type { HdrCurvePoint, HdrLevel, HdrPreview, HdrReference, HdrSetPreview, RenderVividBase, RenderVividSet } from '../../engine';
import { SDR_TARGET, nitsOfPq, pqOfNits, targetCode } from './model';

/** A curve from black to the light shown at the most of its display, each as a share of that: 17 points evenly apart. */
const SHAPE = [0, 0.0123, 0.0513, 0.1093, 0.1788, 0.2543, 0.3323, 0.4103, 0.487, 0.5615, 0.6332, 0.7019, 0.7676, 0.8301, 0.8896, 0.9462, 1];
/** The base curve of that shape, as codes: `m_p` 3.75, `m_m` 2.4, `m_n` 1, K 1. */
const BASE: RenderVividBase = { m_p: 6144, m_m: 24, m_a: 924, m_b: 0, m_n: 10, k1: 1, k2: 1, k3: 1, delta_mode: 0, delta: 0 };
/** How long a scene of the replay is, in frames. */
const SCENE = 120;

const level = (code: number): HdrLevel => {
  const pq = code / 4095;
  return { code, pq, nits: nitsOfPq(pq) };
};

/** The canned shape laid from black to `upto` (in PQ), shown at `most` (in PQ) there. */
function points(upto: number, most: number): HdrCurvePoint[] {
  return SHAPE.map((share, at) => {
    const into = upto * at / (SHAPE.length - 1), out = most * share;
    return { in: into, out, in_nits: nitsOfPq(into), out_nits: nitsOfPq(out) };
  });
}

function reference(target: number, nits: number): HdrReference {
  const display = target / 4095;
  // The frame is dimmer than every display of HDR is bright: its light correction value is the display's most.
  const most = Math.max(display, 0.5081);
  return {
    target, target_nits: nits, max_lum: { pq: most, nits: nitsOfPq(most) }, base: { ...BASE },
    values: { m_p: 3.75, m_m: 2.4, m_a: 924 / 1023, m_b: 0, m_n: 1, k1: 1, k2: 1, k3: 1 },
    points: points(most, display),
  };
}

/** The canned answer of `render.hdr.preview` to `params`. */
export function cannedPreview(params: Record<string, unknown>): HdrPreview {
  const frame = typeof params.frame === 'number' ? params.frame : 0;
  const vivid = (params.hdr as { vivid?: { statistics?: string; sets?: RenderVividSet[] } } | undefined)?.vivid;
  const targets = Array.isArray(params.targets) ? params.targets.filter((each): each is number => typeof each === 'number') : [];
  const statistics = { minimum: level(88), average: level(2327), variance: { code: 1066, pq: 1066 / 4095 }, maximum: level(3079) };
  const scene = Math.floor(Math.max(0, frame) / SCENE);
  const measured = params.scene === true;
  const sets: HdrSetPreview[] = (vivid?.sets ?? []).map(set => {
    const sdr = set.target === SDR_TARGET;
    const nits = nitsOfPq(set.target / 4095);
    const own = reference(set.target, nits);
    return sdr ? { target: set.target, sdr, target_nits: nits, faults: [] }
      : { target: set.target, sdr, target_nits: nits, values: own.values, delta: 0, points: own.points, reference: own, faults: [] };
  });
  return {
    timeline: String(params.timeline ?? ''),
    frame,
    width: 480,
    height: 270,
    mastering_nits: 1000,
    light: { max: 1000, average: 180 },
    statistics,
    scene: { index: scene, from: scene * SCENE, to: (scene + 1) * SCENE, ...(measured ? { statistics, drawn: SCENE } : {}) },
    basis: measured && vivid?.statistics === 'scene' ? 'scene' : 'frame',
    axis: [0.01, 0.1, 1, 10, 100, 1000, 10000].map(nits => ({ nits, pq: pqOfNits(nits) })),
    references: targets.map(nits => reference(targetCode(nits), nits)),
    sets,
    faults: [],
    valid: true,
  };
}
