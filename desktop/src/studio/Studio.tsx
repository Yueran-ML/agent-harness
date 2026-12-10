import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent } from 'react';
import { AudioLines, Film, FolderOpen, Image as PhotoIcon, Palette, PanelLeft, PanelRightClose, PanelRightOpen, Rocket, Scissors, Settings, WandSparkles, X } from 'lucide-react';
import { keyOf, redoesByY } from '../app/keys';
import { useWords } from '../app/locale';
import { onMac, shortcut, studioSupported } from '../app/system';
import { sentenceOf } from '../key/form';
import type { StudioEngine } from './connection';
import { callEngine, type Monitor, type PageMethod, type SourceTransportState, type TimelineTransportState } from './engine';
import { editingAllowed, inStudio, useStudioKeys } from './keys';
import { MediaPool } from './MediaPool';
import { gapsSaid } from './media/gaps';
import { mayBeCameraRaw, RawStatusContext, useRawStatus } from './media/rawStatus';
import { usePresence } from './presence';
import { MigrationBanner } from './MigrationBanner';
import { migrationsOf } from './migration';
import { MonitorPane } from './MonitorPane';
import { ColorPage } from './pages/ColorPage';
import { CutPage } from './pages/CutPage';
import { DeliverPage } from './pages/DeliverPage';
import { EditPage } from './pages/EditPage';
import { FairlightPage } from './pages/FairlightPage';
import { FusionPage } from './pages/FusionPage';
import { MediaPage } from './pages/MediaPage';
import { PhotoPage, type SettingsPanel } from './pages/PhotoPage';
import { RenderDialog } from './render/RenderDialog';
import { ExchangeDialogs, ExchangeProvider } from './exchange/ExchangeDialogs';
import { ExportProgress } from './render/RenderProgress';
import { rendersOf } from './render/renders';
import { isSettingsPanel, ProjectSettings } from './settings/ProjectSettings';
import { viewerDisplayOf } from './viewerDisplay';
import { rawSidecarsOf } from './rawSidecars';
import { rawProResOf } from './rawProRes';
import { hasViewerLut, useColorViewerLut } from './colorViewerLut';
import { duration } from './timeline/geometry';
import { NestedTimelines, useTimelineNames } from './timeline/nested';
import type { Marks } from './timeline/snap';
import { clockOf, framesOf, rateOf } from './timecode';
import { useMonitor } from './useMonitor';
import type { ViewerNotice } from './Viewer';
import type { PhotoSubject } from './color/photoSubject';
import { AiContextOf, AiShellOf, type AiContext, type AiShell } from './ai/context';
import { refusalSentence } from './ai/reasons';
import { useVideoJobs } from './ai/useVideoJobs';
import { VideoJobBar } from './ai/VideoJobBar';
import { AiWindows, useAiWindows } from './ai/windows';

/** The pages of the studio, at its foot as in DaVinci Resolve. Those of the later phases come with them. */
export type StudioPage = 'media' | 'cut' | 'edit' | 'fusion' | 'color' | 'photo' | 'fairlight' | 'deliver';
const PAGE_ICONS = { media: FolderOpen, cut: Scissors, edit: Film, fusion: WandSparkles, color: Palette, photo: PhotoIcon, fairlight: AudioLines, deliver: Rocket } as const;
/**
 * The pages, in DaVinci Resolve's order, the Fusion page between Edit and Color, the Photo page
 * of Resolve 21 after Color, and the Deliver page last (plan of phase 5, T11; Ctrl+M shows it). The
 * studio opens only on Windows and macOS; the Fusion, the Color, the Photo and the Deliver page are
 * held to that besides, so that they never show elsewhere before their time.
 */
export function studioPages(): readonly StudioPage[] {
  return studioSupported() ? ['media', 'cut', 'edit', 'fusion', 'color', 'photo', 'fairlight', 'deliver'] : ['media', 'cut', 'edit'];
}

/** The timelines of a project that is not there yet: the same list each time, so that the pool is not drawn again for it. */
const NO_TIMELINES: readonly never[] = [];
const NO_BINS: readonly never[] = [];
const NO_MEDIA: readonly never[] = [];
const NO_GROUPS: readonly never[] = [];
const NO_PHOTOS: readonly never[] = [];
const NO_ALBUMS: readonly never[] = [];
/** The rate of a timeline monitor that has no timeline to go by. */
const NO_RATE = { num: 25, den: 1 } as const;

/** What failed, in the words of whatever failed, without what Electron says of the call that carried it. */
export function failureOf(problem: unknown): string {
  const said = problem instanceof Error ? problem.message : String(problem);
  return said.replace(/^Error invoking remote method '[^']*': (?:[A-Za-z]*Error: )?/, '').trim();
}

/** What the shell says where it has no engine program to start: the engine is not installed. */
const NO_ENGINE = /\bno engine\b/i;

type Opening = { state: 'opening' } | { state: 'open'; session: number } | { state: 'failed'; message: string };

/** Something that did not work: what the page says of it, and what whatever failed said, in its own words. */
interface Problem {
  said: string;
  detail: string;
}

/** What the transports said when they were asked, before they told anything: after the page was loaded again. */
interface Asked {
  session: number;
  source: SourceTransportState | null;
  timeline: TimelineTransportState | null;
}

/**
 * The studio: the media of the project, a source monitor that plays one of them, and on the Cut and
 * Edit pages a timeline monitor and the timeline beside it. It opens the project of the folder in the
 * engine as it is shown (the engine is kept while the app is on the folder), and hides the
 * engine's views as it goes.
 *
 * Args:
 *   cwd: The folder of the project, which the app has opened.
 *   engine: The engine of the studio, as `studioEngine` gives it.
 *   language: The language of the page, in which the dialog of the system is titled.
 *   conversationHidden: Whether the conversation beside the studio is put away.
 *   onToggleConversation: Put the conversation away, or bring it back.
 *   onClose: Leave the studio.
 */
export function Studio({ cwd, engine, language, conversationHidden = false, onToggleConversation, onShowTasks, onClose }: {
  cwd: string;
  engine: StudioEngine;
  language: string;
  conversationHidden?: boolean;
  onToggleConversation?: () => void;
  /** Show the list of tasks, which is hidden, where the conversation and the button in it are put away too. */
  onShowTasks?: () => void;
  onClose: () => void;
}) {
  const words = useWords();
  const { bridge, copy, native } = engine;
  const snapshot = useSyncExternalStore(copy.subscribe, copy.getSnapshot, copy.getSnapshot);
  const [page, setPage] = useState<StudioPage>('media');
  const [attempt, setAttempt] = useState(0);
  const [opening, setOpening] = useState<Opening>({ state: 'opening' });
  // The session of an engine that ended, which is said in the viewer until one is opened again.
  const [ended, setEnded] = useState<number | null>(null);
  const [asked, setAsked] = useState<Asked | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  // What the engine said last that the user put away: it is not shown again until it says something else.
  const [putAway, setPutAway] = useState<string | null>(null);
  const [dismissedJournals, setDismissedJournals] = useState<string[]>([]);
  // The monitor that the keys go to on the Edit page, and the timeline chosen there.
  const [focus, setFocus] = useState<Monitor>('timeline');
  const [chosenTimeline, setChosenTimeline] = useState<string | null>(null);
  // The clips chosen on the Edit or the Cut page as it was left, which the Fusion page opens on: kept apart from what is drawn, as only that
  // page reads them.
  const editChosen = useRef<readonly string[]>([]);
  const onEditChosen = useCallback((clips: readonly string[]) => { editChosen.current = clips; }, []);
  // Open in Fusion, in the Effects tab of the Edit page's inspector: the Fusion page opens on the one clip of picture chosen there.
  const openFusion = useCallback(() => setPage('fusion'), []);
  // The bin that the pool shows: the Cut page's source tape is made of its media.
  const [bin, setBin] = useState<string | null>(null);
  // Whether the Cut page's viewer shows the source tape: the pool then chooses the medium under its playhead.
  const [onTape, setOnTape] = useState(false);
  // The dialog of the export, with the In and Out points of the timeline shown where it was opened.
  const [exporting, setExporting] = useState<{ marks: Marks | null } | null>(null);
  // The export of the window, and what became of the old projects of the folder: both are kept
  // while the page lives, also while the studio is left.
  const renders = rendersOf(bridge);
  // Only whether one is going on: the progress, told several times a second, is followed by the strip alone.
  const exportGoing = () => { const state = renders.getSnapshot().job?.state; return state === 'running' || state === 'cancelling'; };
  const exportRunning = useSyncExternalStore(renders.subscribe, exportGoing, exportGoing);
  const migrations = migrationsOf(bridge);
  // Display HDR On Viewers If Available, sent to each engine as it is opened (p. 244).
  viewerDisplayOf(bridge);
  // Whether the sidecars of camera raw are written, sent to each engine as it is opened (plan of phase 6, Q31).
  rawSidecarsOf(bridge);
  // Whether ProRes RAW is read, sent to each engine as it is opened (the author's answer: a switch that turns it off).
  rawProResOf(bridge);
  // The Project Settings, from the gear at the lower right of every page (p. 19), on the panel that a page asks for (the Photo page
  // asks for its AI models where a job needs a model, at that model where it names one), else on the one that they open on; each
  // asking opens them anew.
  const [settingsOpen, setSettingsOpen] = useState<{ panel?: SettingsPanel; model?: string; asked: number } | null>(null);
  const openSettings = useCallback((panel?: SettingsPanel, model?: string) => {
    setSettingsOpen(old => ({ ...(panel === undefined ? {} : { panel }), ...(model === undefined ? {} : { model }), asked: (old?.asked ?? 0) + 1 }));
  }, []);
  const migrated = useSyncExternalStore(migrations.subscribe, migrations.getSnapshot, migrations.getSnapshot);
  const root = useRef<HTMLElement>(null);
  const tabs = useRef<HTMLElement>(null);
  const pages = studioPages();

  // The keyboard comes to the studio as it opens, for its keys.
  useEffect(() => { root.current?.focus({ preventScroll: true }); }, []);
  // The shell is told how much room the studio has, as it changes and once it closes: where the window gives it less than
  // the room that its pages are laid out for, the shell zooms the whole window out, rather than press the panels into each other.
  useEffect(() => {
    const shell = window.clavilux;
    const section = root.current;
    if (!shell?.studioRoom || !section || typeof ResizeObserver === 'undefined') return undefined;
    const tell = () => {
      const box = section.getBoundingClientRect();
      if (box.width > 0 && box.height > 0) shell.studioRoom!({ width: window.innerWidth, height: window.innerHeight, studioWidth: box.width, studioHeight: box.height });
    };
    const watch = new ResizeObserver(tell);
    watch.observe(section);
    window.addEventListener('resize', tell);
    return () => { watch.disconnect(); window.removeEventListener('resize', tell); shell.studioRoom!(null); };
  }, []);
  // Ctrl+M shows the Deliver page, from every page of the studio (the author's choice of key, Q24 of phase 5), where the
  // studio has it and nothing lies over the page. Elsewhere it is taken with Ctrl or ⌘; on a Mac it is pressed with the Control
  // key itself, since ⌘M is the system's there, whose menu minimizes the window with it.
  const hasDeliver = pages.includes('deliver');
  useEffect(() => {
    if (!hasDeliver) return undefined;
    const down = (event: globalThis.KeyboardEvent) => {
      const held = onMac() ? event.ctrlKey && !event.metaKey : event.ctrlKey || event.metaKey;
      if (event.defaultPrevented || event.repeat || event.altKey || event.shiftKey || !held || event.key.toLowerCase() !== 'm') return;
      if (!inStudio(event.target) || document.querySelector('dialog[open]')) return;
      event.preventDefault();
      setPage('deliver');
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, [hasDeliver]);

  useEffect(() => {
    let gone = false;
    setOpening({ state: 'opening' });
    bridge.open(cwd).then((opened) => {
      if (gone) return;
      setOpening({ state: 'open', session: opened.session });
      const told = (state: SourceTransportState | TimelineTransportState) => setAsked(old => {
        const kept = old !== null && old.session === opened.session ? old : { session: opened.session, source: null, timeline: null };
        return { ...kept, [state.monitor]: state };
      });
      for (const monitor of ['source', 'timeline'] as const) {
        callEngine(bridge, 'transport.state', { monitor }).then((state) => {
          if (!gone && state.monitor === monitor) told(state);
        }, () => {});
      }
    }, (failure: unknown) => {
      if (!gone) setOpening({ state: 'failed', message: failureOf(failure) });
    });
    return () => { gone = true; };
  }, [bridge, cwd, attempt]);

  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'exited') setEnded(event.session);
    else if (event.kind === 'opened') setEnded(null);
  }), [bridge]);

  // A timeline chosen in one engine's project is not one of another's.
  useEffect(() => { setChosenTimeline(null); }, [snapshot.session]);
  // What the Color page grades, kept from page to page: the clips of the timeline (null), or the photos of an album, which the
  // Photo page opens it on (Open in Color page, Resolve 21), on a photo's own grade or on that of one of its adjustment layers (the
  // Photo tab of an adjustment layer). Another engine grades clips again.
  const [colorPhotos, setColorPhotos] = useState<PhotoSubject | null>(null);
  useEffect(() => { setColorPhotos(null); }, [snapshot.session]);
  const openInColor = useCallback((photo: string, album: string | null, layer?: string) => {
    setColorPhotos({ album, photo, ...(layer === undefined ? {} : { layer }) });
    setPage('color');
  }, []);

  const project = snapshot.project;
  // The Color Viewer LUT on the Color page alone (p. 672), told to each engine as the page changes where the project has one.
  useColorViewerLut(bridge, native, snapshot.session ?? null, page === 'color', hasViewerLut(project?.color));
  const timelines = project?.timelines ?? NO_TIMELINES;
  // What the timelines and their tracks are called, for the clips that are cut from a track of another timeline.
  const timelineNames = useTimelineNames(timelines);
  // The media of camera raw as its plugins are now, asked as the project opens and as media comes or goes: the pool and the timeline mark what cannot be read.
  const rawStanding = useRawStatus(bridge, snapshot.session ?? null, project?.media.filter(mayBeCameraRaw).length ?? 0);
  // The engine makes proxies and fills the render cache of itself only while the user is here (plan of phase 6, Q34).
  usePresence(bridge, snapshot.session ?? null);
  // The AI features of video (spec of the video AI round, §17.1): the video jobs of the project, whoever asked them, the windows and
  // dialogs of the AI tools, and the AI context that every AI part of the pages is given (none until a project is open); with the
  // part of it that changes with the session alone, for what is drawn often and kept as it is (the rows of the pool, the clips of a
  // timeline). A job or a cancel that the engine refuses is said as the studio says what failed, in the words of its reason.
  const aiSession = snapshot.session ?? 0;
  const aiRevision = snapshot.revision ?? 0;
  const aiWords = useRef(words);
  aiWords.current = words;
  const videoJobs = useVideoJobs({ bridge, session: aiSession, onFailure: (failure) => {
    setProblem({ said: refusalSentence(failure, aiWords.current.hint.studio.videoAi), detail: sentenceOf(failureOf(failure)) });
  } });
  const aiWindows = useAiWindows(aiSession);
  const sayAiProblem = useCallback((said: string) => setProblem({ said: aiWords.current.hint.studio.failed, detail: said }), []);
  const openAiSettings = useCallback((panel: string, model?: string) => openSettings(isSettingsPanel(panel) ? panel : undefined, model),
    [openSettings]);
  const aiContext = useMemo((): AiContext | null => (project === null || project === undefined || aiSession <= 0 ? null : {
    bridge, session: aiSession, revision: aiRevision, project, onProblem: sayAiProblem, openWindow: aiWindows.openWindow,
    openSettings: openAiSettings, jobs: videoJobs,
  }), [bridge, aiSession, aiRevision, project, sayAiProblem, aiWindows.openWindow, openAiSettings, videoJobs]);
  const aiNow = useRef(aiContext);
  aiNow.current = aiContext;
  const aiShell = useMemo((): AiShell | null => (aiSession <= 0 ? null : { bridge, session: aiSession, now: () => aiNow.current }), [bridge, aiSession]);
  const thisSession = asked !== null && asked.session === snapshot.session ? asked : null;
  const sourceState = snapshot.transports.source ?? thisSession?.source ?? null;
  const timelineState = snapshot.transports.timeline ?? thisSession?.timeline ?? null;
  const loaded = project?.media.find(media => media.id === sourceState?.media) ?? null;
  const rate = rateOf(loaded, timelines);
  const last = sourceState?.media == null ? null
    : sourceState.last ?? (loaded ? Math.max(0, framesOf(loaded.facts.duration, rate) - 1) : null);
  // The timeline of the Edit page: the one chosen there, else the one the monitor has, else the first.
  const known = (id: string | null | undefined): id is string => id != null && timelines.some(timeline => timeline.id === id);
  const selectedId = known(chosenTimeline) ? chosenTimeline : known(timelineState?.timeline) ? timelineState.timeline : timelines[0]?.id ?? null;
  const selected = timelines.find(timeline => timeline.id === selectedId) ?? null;
  const playing = timelines.find(timeline => timeline.id === timelineState?.timeline) ?? null;
  const timelineLast = timelineState?.timeline == null ? null
    : timelineState.last ?? (playing ? Math.max(0, duration(playing) - 1) : null);

  const fail = (said: string) => (failure: unknown) => setProblem({ said, detail: sentenceOf(failureOf(failure)) });
  const ask = (method: PageMethod, params: Record<string, unknown> | undefined, said: string) => {
    void callEngine(bridge, method, params).catch(fail(said));
  };
  const source = useMonitor(bridge, 'source', sourceState, rate, last, fail(words.hint.studio.failed));
  // The timeline monitor writes its frames by the clock of its timeline: from the timecode that the timeline starts at.
  const shownTimeline = playing ?? selected;
  const timelineClock = useMemo(() => (shownTimeline ? clockOf(shownTimeline) : NO_RATE),
    [shownTimeline?.rate.num, shownTimeline?.rate.den, shownTimeline?.start_timecode?.frame, shownTimeline?.start_timecode?.drop_frame]);
  const timelineMonitor = useMonitor(bridge, 'timeline', timelineState, timelineClock, timelineLast, fail(words.hint.studio.failed));
  // The keys of the Media page go to its source monitor; the Edit page takes its own.
  useStudioKeys(page === 'media' && source.loaded, source.context, source.run);
  // Ctrl+Z takes back the last step of the project on the Media page too (a bin made, a clip renamed), and Ctrl+Shift+Z does it
  // again, as on the pages that edit a timeline; so does Ctrl+Y on Windows and Linux.
  const mediaSession = page === 'media' ? snapshot.session ?? null : null;
  const historyFailed = words.hint.studio.failed;
  useEffect(() => {
    if (mediaSession === null) return undefined;
    const down = (event: globalThis.KeyboardEvent) => {
      const key = keyOf(event);
      const again = redoesByY(key, event.code === 'KeyY' || key.key.toLowerCase() === 'y' ? 'y' : '');
      if (event.defaultPrevented || key.alt || !(key.ctrl || key.meta) || (event.code !== 'KeyZ' && key.key.toLowerCase() !== 'z' && !again)) return;
      if (!inStudio(event.target) || !editingAllowed(event.target, key)) return;
      event.preventDefault();
      void callEngine(bridge, key.shift || again ? 'history.redo' : 'history.undo', undefined, { expectedSession: mediaSession })
        .catch((failure: unknown) => setProblem({ said: historyFailed, detail: sentenceOf(failureOf(failure)) }));
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, [mediaSession, bridge, historyFailed]);

  // What the pool is given stays the same from one moment to the next, so that it is drawn
  // again only when the project or the proxies change, not at every move of the playhead.
  const now = useRef({ load: (_media: string) => {}, importMedia: async (_bin: string | null) => {}, makeAgain: (_media: string) => {} });
  now.current = {
    load: (media) => {
      setProblem(null);
      // As in DaVinci Resolve, media opened from the pool is seen, and its keys taken, in the source monitor.
      setFocus('source');
      ask('transport.load', { media, monitor: 'source' }, words.hint.studio.loadFailed);
    },
    importMedia: async (bin: string | null) => {
      setProblem(null);
      try {
        const answer = await bridge.importFiles({
          language, ...(bin === null ? {} : { bin }), ...(shownTimeline ? { rate: { num: shownTimeline.rate.num, den: shownTimeline.rate.den } } : {}),
        });
        if (!answer.ok) fail(words.hint.studio.importFailed)(new Error(answer.error.message));
        // A sequence of CinemaDNG taken in with frames missing is told of, as its gaps are drawn as the frame before them.
        else if (answer.result?.gaps?.length) setProblem({ said: gapsSaid(answer.result.gaps, words.hint.studio.framesMissing), detail: '' });
      } catch (failure) {
        fail(words.hint.studio.importFailed)(failure);
      }
    },
    makeAgain: media => ask('media.make_proxy', { media }, words.hint.studio.failed),
  };
  const onLoad = useCallback((media: string) => now.current.load(media), []);
  const onImport = useCallback((bin: string | null) => void now.current.importMedia(bin), []);
  const onMakeAgain = useCallback((media: string) => now.current.makeAgain(media), []);

  const noticeOf = (monitor: Monitor): ViewerNotice | null => (opening.state === 'failed'
    ? { kind: 'failed', missing: NO_ENGINE.test(opening.message), detail: opening.message }
    : snapshot.takingOver ? { kind: 'takingOver' }
      : ended !== null && ended === snapshot.session ? { kind: 'stopped' }
        : opening.state === 'opening' ? { kind: 'opening' }
          : snapshot.views[monitor].state === 'unsupported' ? { kind: snapshot.views[monitor].reason === 'headless' ? 'headless' : 'unsupported' }
            : native ? null : { kind: 'browser' });
  const again = () => {
    setEnded(null);
    setProblem(null);
    setAttempt(count => count + 1);
  };

  // What is said of what failed: what the page did, else what the engine said by itself.
  const recoveryKey = (path: string | undefined) => `${snapshot.session}:${path}`;
  const recovery = snapshot.recoveredJournals?.find(notice => !dismissedJournals.includes(recoveryKey(notice.path)));
  const shownProblem: Problem | null = problem
    ?? (recovery ? { said: recovery.reason === 'schema' ? words.hint.studio.journalSchema : words.hint.studio.journalRefused,
      detail: words.hint.studio.journalBackup(recovery.path ?? '') } : null)
    ?? (snapshot.error !== null && snapshot.error !== putAway ? {
      said: snapshot.softwareGrade?.message === snapshot.error
        ? words.hint.studio.softwareGrade(snapshot.softwareGrade.correctors ?? 0, snapshot.softwareGrade.most ?? 0)
        : words.hint.studio.engineError,
      detail: sentenceOf(snapshot.error),
    } : null);
  const dismiss = () => {
    if (problem) setProblem(null);
    else if (recovery) setDismissedJournals(previous => [...previous, recoveryKey(recovery.path)]);
    else setPutAway(snapshot.error);
  };

  // The tabs of the pages, as a keyboard knows them: one takes the Tab key, the arrows go from one to the other.
  const tabKey = (event: KeyboardEvent) => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    event.preventDefault();
    const at = pages.indexOf(page);
    const next = pages[(at + (event.key === 'ArrowRight' ? 1 : pages.length - 1)) % pages.length];
    setPage(next);
    tabs.current?.querySelector<HTMLElement>(`[data-test="page-${next}"]`)?.focus();
  };

  const pool = <MediaPool
    key={snapshot.session}
    bridge={bridge}
    session={snapshot.session ?? 0}
    bins={project?.bins ?? NO_BINS}
    media={project?.media ?? null}
    timelines={timelines}
    proxies={snapshot.proxies}
    loaded={loaded?.id ?? null}
    onImport={onImport}
    onLoad={onLoad}
    onMakeAgain={onMakeAgain}
    initialGrid={page === 'cut'}
    audioFilters={page === 'fairlight'}
    onBin={setBin}
    follow={page === 'cut' && onTape ? loaded?.id ?? null : null}
    color={project?.color}
    photos={project?.photos ?? NO_PHOTOS}
    onOpenTimeline={setChosenTimeline}
    people={project?.ai?.people}
  />;
  const onExport = useCallback((marks: Marks | null) => setExporting({ marks }), []);
  const conversationWords = conversationHidden ? words.label.studio.showConversation : words.label.studio.hideConversation;
  return <ExchangeProvider bridge={bridge} language={language} session={snapshot.session ?? 0} timelines={timelines} selected={selected}
    media={project?.media ?? NO_MEDIA} onSelect={setChosenTimeline} onProblem={(said, failure) => fail(said)(failure)}>
  <NestedTimelines.Provider value={timelineNames}><RawStatusContext.Provider value={rawStanding}>
  <AiContextOf.Provider value={aiContext}><AiShellOf.Provider value={aiShell}>
  <section ref={root} className="studio" tabIndex={-1} aria-label={words.label.studio.open} data-page={page} data-test="studio">
    <header className="studio-head">
      {onShowTasks && <button
        type="button"
        className="icon-btn"
        onClick={onShowTasks}
        aria-label={words.label.showTasks}
        title={`${words.label.showTasks} (${shortcut('B')})`}
        data-test="studio-show-tasks"
      >
        <PanelLeft size={16} />
      </button>}
      <h1 className="studio-title">{words.label.studio.open}</h1>
      <span className="studio-media" title={loaded?.path} data-test="loaded">
        {loaded ? loaded.name : words.label.studio.nothingLoaded}
      </span>
      {onToggleConversation && <button
        type="button"
        className="icon-btn"
        aria-pressed={!conversationHidden}
        aria-label={conversationWords}
        title={`${conversationWords} (${shortcut('Shift+B')})`}
        onClick={onToggleConversation}
        data-test="toggle-conversation"
      >
        {conversationHidden ? <PanelRightOpen size={16} /> : <PanelRightClose size={16} />}
      </button>}
      <button type="button" className="icon-btn" onClick={onClose} aria-label={words.label.studio.close} title={words.label.studio.close} data-test="close-studio">
        <X size={16} />
      </button>
    </header>
    {shownProblem && <div className="studio-problem" role="alert" data-test="studio-problem">
      <div className="studio-problem-words">
        <p data-test="problem-said">{shownProblem.said}</p>
        {shownProblem.detail && <p className="caption" lang={!problem && recovery ? undefined : 'en'} title={shownProblem.detail} data-test="problem-detail">{shownProblem.detail}</p>}
      </div>
      <button type="button" className="icon-btn" onClick={dismiss} aria-label={words.label.close} title={words.label.close} data-test="problem-close">
        <X size={14} />
      </button>
    </div>}
    {migrated !== null && migrated.session === snapshot.session && <MigrationBanner key={migrated.session} migrated={migrated} timelines={timelines}
      onDismiss={() => migrations.dismiss()} onAnswer={async (timeline, accept) => {
        if (!bridge.migrationDuck) throw new Error('Migration answers are unavailable in this preview.');
        const answer = await bridge.migrationDuck({session: migrated.session, timeline, accept});
        if (!answer.ok) throw new Error(answer.error.message);
        migrations.answered(migrated.session, timeline);
      }} />}
    <ExportProgress renders={renders} />
    {aiContext !== null && <VideoJobBar ctx={aiContext} />}
    {page === 'media' && <MediaPage pool={pool} loaded={loaded?.id ?? null} monitor={<MonitorPane controls={source} bridge={bridge} native={native} active
      notice={noticeOf('source')} onRetry={again} hint={words.hint.studio.load} />} />}
    {page === 'cut' && <CutPage
      bridge={bridge}
      native={native}
      session={snapshot.session ?? 0}
      revision={snapshot.revision ?? 0}
      pool={pool}
      media={project?.media ?? NO_MEDIA}
      bins={project?.bins ?? NO_BINS}
      bin={bin}
      timelines={timelines}
      selected={selected}
      onSelect={setChosenTimeline}
      source={source}
      sourceMedia={loaded}
      timelineMonitor={timelineMonitor}
      focus={focus}
      onFocus={setFocus}
      noticeOf={noticeOf}
      onRetry={again}
      onProblem={(said, failure) => fail(said)(failure)}
      onExport={onExport}
      onTape={setOnTape}
      onChosenClips={onEditChosen}
    />}
    {page === 'edit' && <EditPage
      bridge={bridge}
      native={native}
      session={snapshot.session ?? 0}
      revision={snapshot.revision ?? 0}
      pool={pool}
      media={project?.media ?? NO_MEDIA}
      timelines={timelines}
      selected={selected}
      onSelect={setChosenTimeline}
      source={source}
      sourceMedia={loaded}
      timelineMonitor={timelineMonitor}
      focus={focus}
      onFocus={setFocus}
      noticeOf={noticeOf}
      onRetry={again}
      onProblem={(said, failure) => fail(said)(failure)}
      onExport={onExport}
      onChosenClips={onEditChosen}
      onOpenFusion={pages.includes('fusion') ? openFusion : undefined}
    />}
    {page === 'fusion' && pages.includes('fusion') && <FusionPage
      bridge={bridge}
      native={native}
      session={snapshot.session ?? 0}
      revision={snapshot.revision ?? 0}
      media={project?.media ?? NO_MEDIA}
      timelines={timelines}
      selected={selected}
      onSelect={setChosenTimeline}
      timelineMonitor={timelineMonitor}
      noticeOf={noticeOf}
      onRetry={again}
      onProblem={(said, failure) => fail(said)(failure)}
      chosen={editChosen.current}
    />}
    {page === 'fairlight' && pages.includes('fairlight') && <FairlightPage bridge={bridge} native={native} session={snapshot.session ?? 0} revision={snapshot.revision ?? 0}
      pool={pool} media={project?.media ?? NO_MEDIA} timelines={timelines} selected={selected} onSelect={setChosenTimeline} timelineMonitor={timelineMonitor}
      noticeOf={noticeOf} onRetry={again} onProblem={(said, failure) => fail(said)(failure)} />}
    {page === 'color' && pages.includes('color') && <ColorPage
      bridge={bridge}
      native={native}
      session={snapshot.session ?? 0}
      revision={snapshot.revision ?? 0}
      pool={pool}
      media={project?.media ?? NO_MEDIA}
      timelines={timelines}
      groups={project?.groups ?? NO_GROUPS}
      color={project?.color}
      nextId={project?.next_id}
      project={cwd}
      language={language}
      photos={project?.photos ?? NO_PHOTOS}
      albums={project?.albums ?? NO_ALBUMS}
      photoSubject={colorPhotos}
      onPhotoSubject={setColorPhotos}
      selected={selected}
      onSelect={setChosenTimeline}
      timelineMonitor={timelineMonitor}
      noticeOf={noticeOf}
      onRetry={again}
      onProblem={(said, failure) => fail(said)(failure)}
    />}
    {page === 'photo' && pages.includes('photo') && <PhotoPage
      bridge={bridge}
      native={native}
      noticeOf={noticeOf}
      onRetry={again}
      session={snapshot.session ?? 0}
      revision={snapshot.revision ?? 0}
      media={project?.media ?? NO_MEDIA}
      photos={project?.photos ?? NO_PHOTOS}
      albums={project?.albums ?? NO_ALBUMS}
      color={project?.color}
      language={language}
      onProblem={(said, failure) => fail(said)(failure)}
      onOpenInColor={pages.includes('color') ? openInColor : undefined}
      onOpenSettings={openSettings}
    />}
    {page === 'deliver' && pages.includes('deliver') && <DeliverPage bridge={bridge} native={native} session={snapshot.session ?? 0} revision={snapshot.revision ?? 0}
      language={language} media={project?.media ?? NO_MEDIA} timelines={timelines} selected={selected} onSelect={setChosenTimeline} timelineMonitor={timelineMonitor}
      color={project?.color} noticeOf={noticeOf} onRetry={again} onProblem={(said, failure) => fail(said)(failure)} />}
    {exporting !== null && <RenderDialog
      timelines={timelines}
      chosen={selected?.id ?? null}
      marks={exporting.marks}
      running={exportRunning}
      bridge={bridge}
      onStart={options => renders.start({ ...options, language }, snapshot.session ?? 0)}
      onClose={() => setExporting(null)}
    />}
    <ExchangeDialogs />
    {aiContext !== null && <AiWindows ctx={aiContext} windows={aiWindows} />}
    <nav ref={tabs} className="studio-pages" role="tablist" aria-label={words.label.studio.pages} onKeyDown={tabKey}>
      {pages.map((each) => {
        const Icon = PAGE_ICONS[each];
        return <button
          key={each}
          type="button"
          role="tab"
          aria-selected={page === each}
          tabIndex={page === each ? 0 : -1}
          aria-label={words.label.studio.page[each]}
          title={words.label.studio.page[each]}
          onClick={() => setPage(each)}
          data-test={`page-${each}`}
        >
          <Icon size={15} aria-hidden="true" />
          <span>{words.label.studio.page[each]}</span>
        </button>;
      })}
    </nav>
    {studioSupported() && <button type="button" className="icon-btn studio-settings-button" aria-label={words.label.studio.settings.title}
      title={words.label.studio.settings.title} onClick={() => openSettings()} data-test="project-settings-open"><Settings size={15} /></button>}
    {settingsOpen !== null && <ProjectSettings key={settingsOpen.asked} bridge={bridge} project={project} initialPanel={settingsOpen.panel}
      initialModel={settingsOpen.model} session={aiSession} revision={aiRevision} onClose={() => setSettingsOpen(null)} />}
  </section>
  </AiShellOf.Provider></AiContextOf.Provider>
  </RawStatusContext.Provider></NestedTimelines.Provider>
  </ExchangeProvider>;
}
