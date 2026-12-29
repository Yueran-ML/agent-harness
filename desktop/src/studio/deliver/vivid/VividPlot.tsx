import type { HdrCurvePoint, HdrPreview, HdrStatistics } from '../../engine';
import type { VividText } from './words';

/** The side of the plot, in units of its view box; light is laid along each axis by its value of PQ. */
const SIDE = 300;

/** The nits of a tick as it is labelled: 0.01, 1, 100, 1000, 10000. */
const tick = (nits: number) => nits >= 1 ? String(Math.round(nits)) : String(nits);

/** The statistics that the curves are made of: those of the scene where the video would carry them and they were measured, else the frame's. */
export function basisStatistics(preview: HdrPreview): HdrStatistics {
  return preview.basis === 'scene' && preview.scene.statistics ? preview.scene.statistics : preview.statistics;
}

/** How far the axes of a plot go, in PQ: a little beyond the brightest that is drawn or marked, and no further than PQ has. */
export function plotExtent(preview: HdrPreview): number {
  const shown = [
    basisStatistics(preview).maximum.pq,
    ...preview.references.flatMap(reference => [reference.max_lum?.pq ?? 0, ...(reference.points ?? []).map(point => point.out)]),
    ...preview.sets.flatMap(set => (set.points ?? []).flatMap(point => [point.in, point.out])),
  ].filter(Number.isFinite);
  return Math.min(1, Math.max(0.1, ...shown) * 1.04);
}

/**
 * The curves of HDR Vivid of a frame, drawn from the points that the engine tells
 * (`render.hdr.preview`): light in along the bottom and light out up the side, each laid by its
 * value of PQ and labelled in nits at the decades. The statistics are marks on the bottom axis;
 * the curve of each display is a dashed line (the reference: what the display makes itself), and
 * the curve of a set that is given a full one; the line across is the most of that display.
 * Nothing of the curves is worked out here.
 */
export function VividPlot({ preview, custom, t }: {
  preview: HdrPreview;
  /** Whether the curves of the sets given are drawn: of the curve `given`. */
  custom: boolean;
  t: (key: VividText) => string;
}) {
  const extent = plotExtent(preview);
  const x = (pq: number) => Math.min(1, Math.max(0, pq / extent)) * SIDE;
  const y = (pq: number) => SIDE - Math.min(1, Math.max(0, pq / extent)) * SIDE;
  const line = (points: readonly HdrCurvePoint[]) => points.map(point => `${x(point.in).toFixed(1)},${y(point.out).toFixed(1)}`).join(' ');
  const statistics = basisStatistics(preview);
  const marks: [key: 'minimum' | 'average' | 'maximum', name: VividText][] = [['minimum', 'Minimum'], ['average', 'Average'], ['maximum', 'Maximum']];
  const ticks = preview.axis.filter(each => each.pq <= extent);
  return <svg className="vivid-plot" viewBox={`-44 -12 ${SIDE + 60} ${SIDE + 48}`} role="img" aria-label={t('Tone mapping curves')} data-basis={preview.basis}>
    {ticks.map(each => <g key={each.nits} className="vivid-tick">
      <line x1={x(each.pq)} x2={x(each.pq)} y1={0} y2={SIDE} className="vivid-grid" />
      <line x1={0} x2={SIDE} y1={y(each.pq)} y2={y(each.pq)} className="vivid-grid" />
      <text x={x(each.pq)} y={SIDE + 14} textAnchor="middle">{tick(each.nits)}</text>
      <text x={-6} y={y(each.pq) + 3} textAnchor="end">{tick(each.nits)}</text>
    </g>)}
    <rect x={0} y={0} width={SIDE} height={SIDE} className="vivid-frame" />
    <line x1={0} y1={SIDE} x2={SIDE} y2={0} className="vivid-identity" />
    <text x={SIDE / 2} y={SIDE + 30} textAnchor="middle" className="vivid-axis-name">{t('Input')} (nits)</text>
    <text x={-34} y={SIDE / 2} textAnchor="middle" transform={`rotate(-90 -34 ${SIDE / 2})`} className="vivid-axis-name">{t('Output')} (nits)</text>
    {marks.map(([key, name]) => <g key={key} className="vivid-mark" data-testid={`vivid-mark-${key}`} data-nits={statistics[key].nits}>
      <line x1={x(statistics[key].pq)} x2={x(statistics[key].pq)} y1={0} y2={SIDE} />
      <text x={x(statistics[key].pq)} y={-3} textAnchor="middle">{t(name)}</text>
    </g>)}
    {preview.references.map((reference, at) => reference.points && <g key={`reference-${at}`} data-set={at}>
      {reference.target !== undefined && <line x1={0} x2={SIDE} y1={y(reference.target / 4095)} y2={y(reference.target / 4095)} className="vivid-display" />}
      <polyline data-testid={`vivid-reference-${at}`} fill="none" className="vivid-reference" points={line(reference.points)} />
    </g>)}
    {custom && preview.sets.map((set, at) => set.points && <polyline key={`set-${at}`} data-testid={`vivid-custom-${at}`} data-set={at}
      fill="none" className="vivid-custom" points={line(set.points)} />)}
  </svg>;
}
