import { onMac } from '../../app/system';
import { useWords } from '../../app/locale';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useMulticamText } from '../media/MakeMulticam';
import type { MulticamText } from '../../messages/multicam';
import type { MulticamWhich } from './grid';
import type { MulticamViewer } from './useMulticamViewer';
import './multicamViewer.css';

/** The three states of what a click switches, with their words, in the order of DaVinci Resolve (p. 896). */
const STATES: readonly (readonly [MulticamWhich, MulticamText])[] = [
  ['both', 'Video and Audio'], ['video', 'Video Only'], ['audio', 'Audio Only'],
];

/** The switch of the source viewer to its mode Multicam (the viewer's option menu in DaVinci Resolve, p. 896), at the right of its title bar. */
export function MulticamModeButton({ viewer, disabled }: { viewer: MulticamViewer; disabled: boolean }) {
  const say = useMulticamText();
  const words = useWords();
  return <button type="button" aria-pressed={viewer.on} disabled={disabled} title={disabled ? words.label.studio.openTimelineHint : say('Show the angles of the multicam clip under the playhead')}
    onClick={() => viewer.setOn(!viewer.on)} data-test="multicam-mode">{say('Multicam')}</button>;
}

/**
 * The controls of the Multicam Viewer beneath its picture: the size of the grid (4 × 4 offered only where it is allowed), the pages
 * where the angles are more than the cells, what a click switches, and a button for each angle on the page, which chooses it as a
 * click on its cell does (Alt switches only).
 */
export function MulticamControls({ viewer }: { viewer: MulticamViewer }) {
  const say = useMulticamText();
  const words = useWords();
  const { grid } = viewer;
  const pages = grid?.pages ?? 1;
  return <div className="multicam-controls" data-test="multicam-controls">
    <div className="multicam-row">
      <label className="multicam-field">
        <span>{say('Grid')}</span>
        <select className="field" value={viewer.side} onChange={event => viewer.setSide(Number(event.target.value))} data-test="multicam-side">
          {viewer.sides.map(side => <option key={side} value={side}>{`${side} × ${side}`}</option>)}
        </select>
      </label>
      <label className="multicam-field">
        <input type="checkbox" checked={viewer.large} onChange={event => viewer.setLarge(event.target.checked)} data-test="multicam-large" />
        <span>{say('Allow a grid of 16 angles')}</span>
      </label>
      <span className="caption">{say(onMac() ? 'Paused clicks switch the whole clip. Number keys cut here. Hold ⌥ to switch without cutting.'
        : 'Paused clicks switch the whole clip. Number keys cut here. Hold Alt to switch without cutting.')}</span>
      {pages > 1 && <span className="multicam-pages">
        <button type="button" className="icon-btn" aria-label={say('Previous page')} title={say('Previous page')} disabled={viewer.page <= 0}
          onClick={() => viewer.turn(-1)} data-test="multicam-previous"><ChevronLeft size={14} /></button>
        <span className="caption" data-test="multicam-page">{`${viewer.page + 1} / ${pages}`}</span>
        <button type="button" className="icon-btn" aria-label={say('Next page')} title={say('Next page')} disabled={viewer.page >= pages - 1}
          onClick={() => viewer.turn(1)} data-test="multicam-next"><ChevronRight size={14} /></button>
      </span>}
      <span className="multicam-gap" />
      <div className="multicam-which" role="group" aria-label={say('What a click switches')}>
        {STATES.map(([which, word]) => <button key={which} type="button" disabled={grid?.clip === null} aria-pressed={viewer.which === which} onClick={() => viewer.setWhich(which)}
          data-test={`multicam-which-${which}`}>{say(word)}</button>)}
      </div>
    </div>
    {grid === null || !grid.angles.length
      ? <p className="caption multicam-none" role="status" data-test="multicam-none">{say('No multicam clip under the playhead')}</p>
      : <div className="multicam-angles" role="group" aria-label={say('Angles of the multicam clip')}>
        {grid.cells.map((angle, cell) => <button key={angle} type="button" title={grid.angles[angle]}
          disabled={grid.clip === null} aria-pressed={grid.active === angle} data-audio={grid.audio === angle || undefined}
          onClick={event => viewer.choose(angle, event.altKey)} data-test={`multicam-angle-${angle}`}>
          <span className="multicam-number">{cell + 1}</span><span className="multicam-angle-name">{grid.angles[angle] ?? ''}</span>
        </button>)}
        {grid.late > 0 && <span className="caption multicam-late" role="status" data-test="multicam-late">{say('Some angles are shown late')}</span>}
        {!!grid.failed?.length && <span className="caption multicam-late" role="status">
          {words.hint.studio.edit.angle_failed} · {grid.failed.map(angle => grid.angles[angle] ?? angle + 1).join(', ')}
        </span>}
      </div>}
  </div>;
}
