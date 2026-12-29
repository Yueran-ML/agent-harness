import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { ArrowLeftRight } from 'lucide-react';
import type { EngineBridge } from '../../bridge';
import type { ExchangeText } from '../../messages/exchange';
import type { MenuItem } from '../color/ColorMenu';
import { CoveringMenu } from '../color/CoveringMenu';
import type { Media, Timeline } from '../engine';
import { isExported, type TimelineChosen, type TimelineExported } from './exchange';
import { ExportResult, ExportTimeline } from './ExportTimeline';
import { ImportTimeline } from './ImportTimeline';
import { useExchangeText } from './words';

/** What the pages ask of the exchange of a timeline with other editors. */
export interface ExchangeActions {
  /** Let the user choose the file of a timeline in the dialog of the system, and open the sheet of its import. */
  importTimeline: () => void;
  /** Open the dialog of an export, on the timeline named, or on the one that the page shows. */
  exportTimeline: (timeline?: string) => void;
  /** Write the markers of a timeline as a list, where Save As says, and show what came of it. */
  exportMarkers: (format: 'marker_csv' | 'marker_edl', timeline: Pick<Timeline, 'id' | 'name'>) => void;
  /** Whether the project has a timeline to export. */
  canExport: boolean;
}

/** What the dialogs are drawn from: what is open, and what they are given. */
interface ExchangeState {
  session: number;
  timelines: readonly Timeline[];
  selected: Timeline | null;
  media: readonly Media[];
  language: string;
  bridge: ExchangeBridge;
  chosen: { session: number; file: TimelineChosen } | null;
  exporting: { session: number; timeline: string | null } | null;
  markers: { session: number; exported: TimelineExported; timeline: string } | null;
  setChosen: (chosen: ExchangeState['chosen']) => void;
  setExporting: (exporting: ExchangeState['exporting']) => void;
  setMarkers: (markers: ExchangeState['markers']) => void;
  onSelect: (timeline: string) => void;
}

type ExchangeBridge = Required<Pick<EngineBridge, 'chooseTimeline' | 'importTimeline' | 'exportTimeline'>> & Partial<Pick<EngineBridge, 'call' | 'onEvent'>>;

const Actions = createContext<ExchangeActions | null>(null);
const State = createContext<ExchangeState | null>(null);

/** The exchange of a timeline, where the studio offers it: null in a shell that has none, where nothing of it is shown. */
export function useExchange(): ExchangeActions | null {
  return useContext(Actions);
}

/** The items of a menu that import a timeline and export one, as DaVinci Resolve has them under Timelines in the menu of its Media Pool. */
export function exchangeItems(exchange: ExchangeActions, t: (key: ExchangeText) => string): MenuItem[] {
  return [
    { id: 'import-timeline', label: `${t('Import Timeline')}…`, run: exchange.importTimeline },
    { id: 'export-timeline', label: `${t('Export Timeline')}…`, disabled: !exchange.canExport, run: () => exchange.exportTimeline() },
  ];
}

/**
 * The exchange of a timeline with other editors, for everything of the studio inside it: the
 * pages ask for an import or an export (`useExchange`), and the dialogs are drawn where
 * `ExchangeDialogs` stands. The file of an import is chosen in the dialog of the system before
 * its sheet opens, and an export is written where Save As says: the page names no path.
 *
 * A shell that cannot exchange a timeline (an older one, or a test's) offers nothing: the pages
 * then show no menu of it.
 *
 * Args:
 *   bridge: The shell, which opens the dialogs of the system and asks the engine.
 *   language: The language that the dialogs of the system are titled in.
 *   session: The session of the engine: what is open is closed when it changes.
 *   timelines, selected, media: The project, as the page has it.
 *   onSelect: Show a timeline: the one that an import added.
 *   onProblem: Say what failed outside a dialog, with what the engine said of it.
 */
export function ExchangeProvider({ bridge, language, session, timelines, selected, media, onSelect, onProblem, children }: {
  bridge: Pick<EngineBridge, 'chooseTimeline' | 'importTimeline' | 'exportTimeline'>;
  language: string;
  session: number;
  timelines: readonly Timeline[];
  selected: Timeline | null;
  media: readonly Media[];
  onSelect: (timeline: string) => void;
  onProblem: (said: string, failure: unknown) => void;
  children: ReactNode;
}) {
  const t = useExchangeText();
  const [chosen, setChosen] = useState<ExchangeState['chosen']>(null);
  const [exporting, setExporting] = useState<ExchangeState['exporting']>(null);
  const [markers, setMarkers] = useState<ExchangeState['markers']>(null);
  useEffect(() => { setChosen(null); setExporting(null); setMarkers(null); }, [session]);
  const able = bridge.chooseTimeline !== undefined && bridge.importTimeline !== undefined && bridge.exportTimeline !== undefined;
  // One dialog of the system at a time: a second press while one is open asks for nothing.
  const busy = useRef(false);
  const now = useRef({ bridge, language, session, onProblem, t });
  now.current = { bridge, language, session, onProblem, t };
  const canExport = timelines.length > 0;
  const actions = useMemo<ExchangeActions | null>(() => (!able ? null : {
    canExport,
    importTimeline: () => {
      const { bridge: shell, language: spoken, session: asked, onProblem: tell, t: said } = now.current;
      if (busy.current || !shell.chooseTimeline) return;
      busy.current = true;
      void shell.chooseTimeline({ language: spoken }).then((answer) => {
        if (now.current.session !== asked) return;
        if (!answer.ok) tell(said('The timeline could not be imported'), new Error(answer.error.message));
        else if (answer.result !== null) setChosen({ session: asked, file: answer.result });
      }, failure => tell(said('The timeline could not be imported'), failure)).finally(() => { busy.current = false; });
    },
    exportTimeline: timeline => setExporting({ session: now.current.session, timeline: timeline ?? null }),
    exportMarkers: (format, timeline) => {
      const { bridge: shell, language: spoken, session: asked, onProblem: tell, t: said } = now.current;
      if (busy.current || !shell.exportTimeline) return;
      busy.current = true;
      void shell.exportTimeline({ language: spoken, timeline: timeline.id, format, name: timeline.name }).then((answer) => {
        if (now.current.session !== asked) return;
        if (!answer.ok) tell(said('The markers could not be exported'), new Error(answer.error.message));
        else if (isExported(answer.result)) setMarkers({ session: asked, exported: answer.result, timeline: timeline.id });
      }, failure => tell(said('The markers could not be exported'), failure)).finally(() => { busy.current = false; });
    },
  }), [able, canExport]);
  const state: ExchangeState | null = !able ? null : {
    session, timelines, selected, media, language, bridge: bridge as ExchangeBridge, chosen, exporting, markers, setChosen, setExporting, setMarkers, onSelect,
  };
  return <Actions.Provider value={actions}><State.Provider value={state}>{children}</State.Provider></Actions.Provider>;
}

/** The dialogs of the exchange that are open, drawn where this stands inside an `ExchangeProvider`: nothing, where none is. */
export function ExchangeDialogs() {
  const state = useContext(State);
  if (state === null) return null;
  const { session, timelines, selected, media, language, bridge, chosen, exporting, markers } = state;
  return <>
    {chosen !== null && chosen.session === session && <ImportTimeline key={chosen.file.file} chosen={chosen.file} timelines={timelines} bridge={bridge} session={session}
      onImport={asked => bridge.importTimeline(asked)}
      onImported={(imported) => { if (imported.timeline !== null) state.onSelect(imported.timeline); }}
      onClose={() => state.setChosen(null)} />}
    {exporting !== null && exporting.session === session && <ExportTimeline timelines={timelines} chosen={exporting.timeline ?? selected?.id ?? null} media={media}
      onExport={asked => bridge.exportTimeline({ ...asked, language })} onClose={() => state.setExporting(null)} />}
    {markers !== null && markers.session === session && <ExportResult exported={markers.exported} markers
      timeline={timelines.find(each => each.id === markers.timeline) ?? null} media={media} onClose={() => state.setMarkers(null)} />}
  </>;
}

/**
 * The button of the bar of the Edit page that opens the menu of the exchange: Import Timeline
 * and Export Timeline, which DaVinci Resolve has in its File menu (Reference Manual 20, pp. 1191,
 * 4091); the studio has no menu bar, so they are here. Nothing, where the shell exchanges none.
 */
export function ExchangeButton() {
  const exchange = useExchange();
  const t = useExchangeText();
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  if (exchange === null) return null;
  return <>
    <button type="button" className="icon-btn" aria-label={t('Import and export timelines')} title={t('Import and export timelines')}
      aria-haspopup="menu" aria-expanded={menu !== null} data-test="exchange-menu"
      onClick={(event) => {
        const box = event.currentTarget.getBoundingClientRect();
        setMenu({ x: box.left, y: box.bottom });
      }}><ArrowLeftRight size={15} /></button>
    {menu !== null && <CoveringMenu menu={{ ...menu, label: t('Timelines'), items: exchangeItems(exchange, t) }} onClose={() => setMenu(null)} />}
  </>;
}
