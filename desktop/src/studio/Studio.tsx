import { modelDownloadOf, useModelDownloads } from './settings/AiModels';
import { pageState, usePageState } from './pageState';
import type { Install } from './settings/VoiceSettings';
import { useJobs } from './photo/jobs/useJobs';
import { reasonHint } from './photo/jobs/reasons';
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent } from 'react';
import { ShortcutHelp } from './ShortcutHelp';
import { Keyboard as ShortcutIcon, AudioLines, Film, FolderOpen, Image as PhotoIcon, Palette, PanelLeft, PanelRightClose, PanelRightOpen, Rocket, Scissors, Settings, WandSparkles, X } from 'lucide-react';
import { keyOf, redoesByY } from '../app/keys';
import { useWords } from '../app/locale';
import { onMac, shortcut, studioSupported } from '../app/system';
import { sentenceOf } from '../key/form';
import type { StudioEngine } from './connection';
import { EngineError, onHistory, type EngineNotifications, type ProjectChanged, callEngine, type Monitor, type SourceTransportState, type TimelineTransportState } from './engine';
import { editKey, sourceMark } from './timeline/editKeys';
import { editingAllowed, inStudio, useStudioKeys } from './keys';
import { RelinkContext, useRelink } from './media/Relink';
import { MediaPool } from './MediaPool';
import { gapsSaid } from './media/gaps';
import { mayBeCameraRaw, RawStatusContext, useRawStatus } from './media/rawStatus';
import { usePresence } from './presence';
import { MigrationBanner } from './MigrationBanner';
import { migrationsOf } from './migration';
import { MonitorPane } from './MonitorPane';
import { ColorPage } from './pages/ColorPage';
import { CutPage } from './pages/CutPage';
import { useDeliverText } from './deliver/fields';
import { DeliverPage } from './pages/DeliverPage';
import { EditPage } from './pages/EditPage';
import { MonitorWarning } from './fairlight/MonitorWarning';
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
import { SoundProject } from './timeline/NestedSound';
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
const NO_ENGINE = /has no engine of its own|there is no engine program/i;

type Opening = { state: 'opening' } | { state: 'open'; session: number; folder: string; project: string } | { state: 'failed'; message: string };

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
export function Studio({ cwd, engine, language, conversationHidden = false, awaitingConsent = false, onToggleConversation, onShowTasks, onClose }: {
  cwd: string;
  engine: StudioEngine;
  language: string;
  conversationHidden?: boolean;
  awaitingConsent?: boolean;
  onToggleConversation?: () => void;
  /** Show the list of tasks, which is hidden, where the conversation and the button in it are put away too. */
  onShowTasks?: () => void;
  onClose: () => void;
}) {
  const words = useWords();
  const { bridge, copy, native } = engine;
  const snapshot = useSyncExternalStore(copy.subscribe, copy.getSnapshot, copy.getSnapshot);
  const lastPlace = useMemo(() => {
    const key = 'clavilux.studio.last:' + cwd;
    try {
      const saved = JSON.parse(localStorage.getItem(key) ?? 'null');
      return { key, page: studioPages().find(item => item === saved?.page) ?? 'media' as StudioPage,
        timeline: typeof saved?.timeline === 'string' ? saved.timeline as string : null };
    } catch { return { key, page: 'media' as StudioPage, timeline: null }; }
  }, [cwd]);
  const [page, setPage] = useState<StudioPage>(lastPlace.page);
  useEffect(() => setPage(lastPlace.page), [lastPlace]);
  const [attempt, setAttempt] = useState(0);
  const [opening, setOpening] = useState<Opening>({ state: 'opening' });
  // The session of an engine that ended, which is said in the viewer until one is opened again.
  const [history, setHistory] = useState<{ title: string; detail: string } | null>(null);
  const historyLabels = words.label.studio;
  const historyProject = useRef(snapshot.project);
  historyProject.current = snapshot.project;
  useEffect(() => {
    setHistory(null);
    const show = (title: string, change: Pick<ProjectChanged, 'done' | 'made_by'>) => {
      const step = change.done[0];
      if (!step) return;
      const op = step.op;
      const timelineId = 'timeline' in step ? step.timeline : undefined;
      const timeline = historyProject.current?.timelines.find(t => t.id === timelineId);
      const category = /audio|bus|eq|dynamics|fairlight/.test(op) ? historyLabels.audioStep
        : /grade|node|color|window/.test(op) ? historyLabels.colorStep
        : /photo|album/.test(op) ? historyLabels.photoStep : /media|bin/.test(op) ? historyLabels.mediaStep
        : timeline || /timeline|clip|track|cue/.test(op) ? historyLabels.timelineStep : historyLabels.generalStep;
      setHistory({ title: [title, change.made_by, category, timeline?.name].filter(Boolean).join(' · '),
        detail: change.done.map(item => item.op.replaceAll('_', ' ')).join(', ') });
    };
    const stop = onHistory(bridge, (method, step, session) => {
      if (session !== undefined && session !== snapshot.session) return;
      if (!step?.done?.length) setHistory({ title: historyLabels.historyEmpty, detail: '' });
      else show(method === 'history.undo' ? historyLabels.undoStep : historyLabels.redoStep,
        { done: step.done, made_by: step.made_by ?? 'desktop' });
    });
    const unbind = bridge.onEvent(event => {
      if (event.kind !== 'notification' || event.method !== 'project.changed' || event.session !== snapshot.session) return;
      const change = event.params as ProjectChanged;
      if (change?.by === 'agent' || change?.by === 'cli') show(historyLabels.projectChange, change);
    });
    return () => { stop(); unbind(); };
  }, [bridge, snapshot.session, historyLabels]);
  const [ended, setEnded] = useState<number | null>(null);
  const [asked, setAsked] = useState<Asked | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const photoJobs = useJobs({
    bridge, session: snapshot.session ?? 0, enabled: page !== 'photo' && snapshot.session !== null,
    onFailure: failure => setProblem({ said: words.hint.studio.failed, detail: sentenceOf(failureOf(failure)) }),
    onFinished: job => {
      if (job.outcome === 'failed') setProblem({ said: words.hint.studio.photoJobs[reasonHint(job.reason)], detail: job.message ?? '' });
    },
  });
  const [downloads, setDownloads] = useModelDownloads(bridge);
  const [install, setInstall] = usePageState<Install>(pageState({ call: bridge.voice?.install ?? bridge }, 0, 'voice-install'), 'state', { state: 'idle' });
  const downloading = Object.values(downloads).find(each => each.state === 'running');
  useEffect(() => bridge.voice?.onEvent?.(event => {
    if (event.job !== 'install') return;
    setInstall(event);
    if (event.state === 'running' || event.state === 'cancelled') return;
    const title = words.label.studio.voice['Voice (Breeze TTS 2)'];
    const body = event.state === 'failed' ? event.error.message : words.hint.studio.voice['Breeze TTS 2 is installed.'];
    if (event.state === 'failed') setProblem({ said: title, detail: body });
    void window.clavilux?.notify?.({ title, body }).catch(() => {});
  }), [bridge, words]);
  useEffect(() => bridge.onEvent(told => {
    const event = modelDownloadOf(told);
    if (!event) return;
    setDownloads(was => ({ ...was, [event.model]: event }));
    if (event.state === 'running') return;
    window.dispatchEvent(new Event('studio-models-updated'));
    if (event.state === 'cancelled') return;
    const title = words.label.studio.photoAi['AI models'];
    const body = event.model + ' · ' + (event.state === 'done' ? words.label.studio.photoAi.Installed : event.reason ?? words.hint.studio.failed);
    if (event.state === 'failed') setProblem({ said: title, detail: body });
    void window.clavilux?.notify?.({ title, body }).catch(() => {});
  }), [bridge, words, setDownloads]);
  useEffect(() => bridge.onEvent(event => {
    if (event.kind !== 'notification' || !['render.progress', 'render.queue.progress'].includes(event.method)) return;
    const progress = event.params as { state?: string; missing_fills?: string[]; missing_luts?: { name: string }[] };
    if (progress?.state === 'done' && progress.missing_luts?.length) {
      setProblem({ said: words.label.studio.deliver['The export skipped missing LUTs'], detail: [
        ...progress.missing_luts.map(lut => lut.name), ...(progress.missing_fills ?? []),
      ].join(', ') });
      return;
    }
    if (progress?.state === 'done' && progress.missing_fills?.length) {
      setProblem({ said: words.hint.work.missingFills, detail: progress.missing_fills.join(', ') });
    }
  }), [bridge, words]);
  // What the engine said last that the user put away: it is not shown again until it says something else.
  const queueText = useDeliverText();
  const [queueStatus, setQueueStatus] = useState<string | null>(null);
  const activeJobs = useRef(new Set<string>());
  useEffect(() => bridge.onEvent(event => {
    const jobs = activeJobs.current;
    if (event.kind === 'exited' || event.kind === 'opened') { jobs.clear(); setQueueStatus(null); return; }
    if (event.kind !== 'notification') return;
    const data = event.params as { job?: string; running?: boolean; state?: string; frame?: number; frames?: number; path?: string };
    if (event.method === 'render.queue.changed') {
      if (data.running) jobs.add('queue');
      else jobs.delete('queue');
    }
    if (event.method === 'photo.job.progress' && data.job) jobs.add(data.job);
    if (event.method === 'photo.job.finished' && data.job) jobs.delete(data.job);
    if (event.method !== 'render.queue.progress' && event.method !== 'render.progress') return;
    const title = queueText(data.state === 'running' ? 'Rendering' : data.state === 'done' ? 'Rendered' : data.state === 'failed' ? 'Failed' : 'Stopped');
    const progress = data.frames && data.state === 'running' ? ' ' + Math.floor(100 * (data.frame ?? 0) / data.frames) + '%' : '';
    if (event.method === 'render.queue.progress') setQueueStatus(title + progress + ' · ' + (data.path?.split(/[\\/]/).at(-1) || data.job || ''));
    if (data.state !== 'running') void window.clavilux?.notify?.({ title, body: data.path ?? data.job ?? '' }).catch(() => {});
  }), [bridge, queueText]);
  const [putAway, setPutAway] = useState<string | null>(null);
  const [dismissedJournals, setDismissedJournals] = useState<string[]>([]);
  // The monitor that the keys go to on the Edit page, and the timeline chosen there.
  const [focus, setFocus] = useState<Monitor>('timeline');
  const [chosenTimeline, setChosenTimeline] = useState<string | null>(null);
  // The selected clips on the Edit or the Cut page as it was left, which the Fusion page opens on: kept apart from what is drawn, as only that
  // page reads them.
  const editChosen = useRef<readonly string[]>([]);
  useEffect(() => { if (page !== 'edit' && page !== 'cut') editChosen.current = []; }, [page]);
  const onEditChosen = useCallback((clips: readonly string[]) => { editChosen.current = clips; }, []);
  // Open in Fusion, in the Effects tab of the Edit page's inspector: the Fusion page opens on the one clip of picture chosen there.
  const openFusion = useCallback((clip: string) => { editChosen.current = [clip]; setPage('fusion'); }, []);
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
  const [saveHelp, setSaveHelp] = useState(false);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const save = (event: globalThis.KeyboardEvent) => {
      const key = keyOf(event);
      if (event.defaultPrevented || !(key.ctrl || key.meta) || key.shift || key.alt || key.key.toLowerCase() !== 's'
        || !inStudio(event.target) || !editingAllowed(event.target, key)) return;
      event.preventDefault();
      setSaveHelp(true);
      clearTimeout(timer);
      timer = setTimeout(() => setSaveHelp(false), 3500);
    };
    window.addEventListener('keydown', save);
    return () => { clearTimeout(timer); window.removeEventListener('keydown', save); };
  }, [snapshot.session]);
  const [keysOpen, setKeysOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState<{ panel?: SettingsPanel; model?: string; asked: number } | null>(null);
  const openSettings = useCallback((panel?: SettingsPanel, model?: string) => {
    setSettingsOpen(old => ({ ...(panel === undefined ? {} : { panel }), ...(model === undefined ? {} : { model }), asked: (old?.asked ?? 0) + 1 }));
  }, []);
  const migrated = useSyncExternalStore(migrations.subscribe, migrations.getSnapshot, migrations.getSnapshot);
  const root = useRef<HTMLElement>(null);
  useEffect(() => {
    let current: HTMLElement | null = null;
    const clear = () => { current?.removeAttribute('data-drop-active'); current = null; };
    const over = (event: globalThis.DragEvent) => {
      const target = event.defaultPrevented && event.target instanceof Element ? event.target.closest<HTMLElement>('[data-studio-drop]') : null;
      if (current === target) return;
      clear();
      if (target && root.current?.contains(target)) { current = target; target.setAttribute('data-drop-active', 'true'); }
    };
    const leave = (event: globalThis.DragEvent) => { if (!(event.relatedTarget instanceof Node) || !current?.contains(event.relatedTarget)) clear(); };
    window.addEventListener('dragover', over);
    window.addEventListener('dragleave', leave, true);
    window.addEventListener('dragend', clear, true);
    window.addEventListener('drop', clear, true);
    return () => {
      clear(); window.removeEventListener('dragover', over); window.removeEventListener('dragleave', leave, true);
      window.removeEventListener('dragend', clear, true); window.removeEventListener('drop', clear, true);
    };
  }, []);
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
      if (event.isComposing || event.keyCode === 229) return;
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
      setOpening({ state: 'open', session: opened.session, folder: cwd, project: opened.project });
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
    else if (event.kind === 'opened') {
      setEnded(null);
      // A restart can reopen the same project without another bridge.open.
      setOpening(old => old.state === 'open' && old.project === event.project && event.session > old.session
        ? { ...old, session: event.session } : old);
    }
  }), [bridge]);

  // A timeline chosen in one engine's project is not one of another's.
  useEffect(() => { setChosenTimeline(lastPlace.timeline); }, [snapshot.session, lastPlace]);
  // What the Color page grades, kept from page to page: the clips of the timeline (null), or the photos of an album, which the
  // Photo page opens it on (Open in Color page, Resolve 21), on a photo's own grade or on that of one of its adjustment layers (the
  // Photo tab of an adjustment layer). Another engine grades clips again.
  const [colorPhotos, setColorPhotos] = useState<PhotoSubject | null>(null);
  useEffect(() => { setColorPhotos(null); }, [snapshot.session]);
  const openInColor = useCallback((photo: string, album: string | null, layer?: string) => {
    setColorPhotos({ album, photo, ...(layer === undefined ? {} : { layer }) });
    setPage('color');
  }, []);

  const currentFolder = opening.state === 'open' && opening.folder === cwd && opening.session === snapshot.session;
  const project = currentFolder ? snapshot.project : null;
  // The Color Viewer LUT on the Color page alone (p. 672), told to each engine as the page changes where the project has one.
  useColorViewerLut(bridge, native, snapshot.session ?? null, page === 'color', hasViewerLut(project?.color));
  const timelines = project?.timelines ?? NO_TIMELINES;
  // What the timelines and their tracks are called, for the clips that are cut from a track of another timeline.
  const timelineNames = useTimelineNames(timelines);
  // The media of camera raw as its plugins are now, asked as the project opens and as media comes or goes: the pool and the timeline mark what cannot be read.
  const rawCount = useMemo(() => project?.media.filter(mayBeCameraRaw).length ?? 0, [project?.media]);
  const rawStanding = useRawStatus(bridge, snapshot.session ?? null, rawCount);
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
  const sayAiProblem = useCallback((said: string) => setProblem({ said, detail: '' }), []);
  const openAiSettings = useCallback((panel: string, model?: string) => openSettings(isSettingsPanel(panel) ? panel : undefined, model),
    [openSettings]);
  const aiContext = useMemo((): AiContext | null => (project === null || project === undefined || aiSession <= 0 ? null : {
    bridge, session: aiSession, revision: aiRevision, project, chosenTimeline, onProblem: sayAiProblem, openWindow: aiWindows.openWindow,
    openSettings: openAiSettings, jobs: videoJobs,
  }), [bridge, aiSession, aiRevision, project, chosenTimeline, sayAiProblem, aiWindows.openWindow, openAiSettings, videoJobs]);
  const aiNow = useRef(aiContext);
  aiNow.current = aiContext;
  const aiShell = useMemo((): AiShell | null => (aiSession <= 0 ? null : { bridge, session: aiSession, now: () => aiNow.current }), [bridge, aiSession]);
  const thisSession = asked !== null && asked.session === snapshot.session ? asked : null;
  const [loadRequested, setLoadRequested] = useState<string | null>(null);
  const requestNumber = useRef(0);
  const reportedSource = currentFolder ? snapshot.transports.source ?? thisSession?.source ?? null : null;
  useEffect(() => { if (reportedSource?.media === loadRequested) setLoadRequested(null); }, [reportedSource?.media, loadRequested]);
  useEffect(() => { requestNumber.current++; setLoadRequested(null); }, [snapshot.session]);
  useEffect(() => {
    if (!aiSession) return;
    return () => {
      for (const monitor of ['source', 'timeline'] as const) {
        void callEngine(bridge, 'transport.pause', { monitor }, { expectedSession: aiSession }).catch(() => {});
      }
    };
  }, [bridge, aiSession]);
  const loadingSource = loadRequested !== null && reportedSource?.media !== loadRequested;
  const sourceState = loadingSource ? null : reportedSource;
  const timelineState = currentFolder ? snapshot.transports.timeline ?? thisSession?.timeline ?? null : null;
  const loaded = useMemo(() => project?.media.find(media => media.id === sourceState?.media) ?? null,
    [project?.media, sourceState?.media]);
  const rate = rateOf(loaded, timelines);
  const last = sourceState?.media == null ? null
    : sourceState.last ?? (loaded ? Math.max(0, framesOf(loaded.facts.duration, rate) - 1) : null);
  // The timeline of the Edit page: the one chosen there, else the one the monitor has, else the first.
  const known = (id: string | null | undefined): id is string => id != null && timelines.some(timeline => timeline.id === id);
  const selectedId = known(chosenTimeline) ? chosenTimeline : known(timelineState?.timeline) ? timelineState.timeline : timelines[0]?.id ?? null;
  const selected = timelines.find(timeline => timeline.id === selectedId) ?? null;
  useEffect(() => {
    if (!project || !currentFolder) return;
    try { localStorage.setItem(lastPlace.key, JSON.stringify({ page, timeline: selectedId })); } catch { /* Storage disabled. */ }
  }, [lastPlace, currentFolder, page, selectedId, !!project]);
  const playing = timelines.find(timeline => timeline.id === timelineState?.timeline) ?? null;
  const timelineLast = timelineState?.timeline == null ? null
    : timelineState.last ?? (playing ? Math.max(0, duration(playing) - 1) : null);

  const fail = (said: string) => (failure: unknown) => setProblem({ said, detail: sentenceOf(failureOf(failure)) });
  function mediaFailure(lead: string, failure: unknown) {
    const data = failure instanceof EngineError ? failure.data as { path?: string; reason?: string } | null : null;
    const reason = data?.reason || (/\.(aiff?|wmv|gif|caf|flv)$/i.test(data?.path ?? '') ? 'unsupported' : '');
    const why = words.hint.studio.mediaProblem(reason);
    setProblem({ said: [lead, why].filter(Boolean).join(' '),
      detail: [data?.path, sentenceOf(failureOf(failure))].filter(Boolean).join(' · ') });
  }
  const source = useMonitor(bridge, 'source', sourceState, rate, last, fail(words.hint.studio.failed));
  // The timeline monitor writes its frames by the clock of its timeline: from the timecode that the timeline starts at.
  const shownTimeline = playing ?? selected;
  const timelineClock = useMemo(() => (shownTimeline ? clockOf(shownTimeline) : NO_RATE),
    [shownTimeline?.rate.num, shownTimeline?.rate.den, shownTimeline?.start_timecode?.frame, shownTimeline?.start_timecode?.drop_frame]);
  useEffect(() => {
    const follow = (event: Event) => {
      const { session, item } = (event as CustomEvent<{ session: number; item: string }>).detail;
      if (session === snapshot.session && timelines.some(each => each.id === item)) setChosenTimeline(item);
    };
    window.addEventListener('studio-transcript-timeline', follow);
    return () => window.removeEventListener('studio-transcript-timeline', follow);
  }, [snapshot.session, timelines]);
  const [returnTo, setReturnTo] = useState<{ timeline: string; frame: number } | null>(null);
  const restoring = useRef<{ timeline: string; frame: number } | null>(null);
  useEffect(() => { setReturnTo(null); restoring.current = null; }, [snapshot.session]);
  const chooseTimeline = useCallback((id: string) => {
    const context = timelineContext.current;
    if (context.selected && !context.selected.multicam && context.timelines.some(t => t.id === id && t.multicam)) {
      setReturnTo({ timeline: context.selected.id, frame: context.frame });
    }
    setChosenTimeline(id);
  }, []);
  useEffect(() => {
    const pending = restoring.current;
    if (!pending || pending.timeline !== timelineState?.timeline || pending.timeline !== selectedId) return;
    restoring.current = null;
    void callEngine(bridge, 'transport.seek', { monitor: 'timeline', frame: pending.frame, scrubbing: false }).catch(fail(words.hint.studio.failed));
  }, [timelineState?.timeline, selectedId, bridge]);
  const timelineMonitor = useMonitor(bridge, 'timeline', timelineState, timelineClock, timelineLast, fail(words.hint.studio.failed));
  // The keys of the Media page go to its source monitor; the Edit page takes its own.
  useEffect(() => {
    if (!aiSession) return;
    if ((page === 'media' || page === 'photo') && (timelineState?.playing || timelineMonitor.context().playing)) {
      void callEngine(bridge, 'transport.pause', { monitor: 'timeline' }, { expectedSession: aiSession }).catch(() => {});
    }
    if (page === 'photo' && (reportedSource?.playing || source.context().playing)) {
      void callEngine(bridge, 'transport.pause', { monitor: 'source' }, { expectedSession: aiSession }).catch(() => {});
    }
  }, [page, aiSession, bridge, timelineState?.playing, reportedSource?.playing, timelineMonitor.context, source.context]);
  useStudioKeys(page === 'media' && source.loaded, source.context, source.run);
  // Ctrl+Z takes back the last step of the project on the Media page too (a bin made, a clip renamed), and Ctrl+Shift+Z does it
  // again, as on the pages that edit a timeline; so does Ctrl+Y on Windows and Linux.
  const mediaSession = page === 'media' ? snapshot.session ?? null : null;
  useEffect(() => {
    if (mediaSession === null || !loaded || source.frame === null) return;
    const frame = source.frame;
    const mark = (event: globalThis.KeyboardEvent) => {
      if (event.defaultPrevented || event.repeat || !inStudio(event.target)) return;
      const key = keyOf(event);
      if (!editingAllowed(event.target, key)) return;
      const action = editKey(key);
      if (action?.kind !== 'mark') return;
      event.preventDefault();
      const op = sourceMark(action, { media: loaded, frame, rate });
      if (op) void callEngine(bridge, 'transaction.apply', { revision: snapshot.revision, ops: [op] }, { expectedSession: mediaSession })
        .catch(fail(words.hint.studio.failed));
    };
    window.addEventListener('keydown', mark);
    return () => window.removeEventListener('keydown', mark);
  }, [mediaSession, loaded, source.frame, rate, bridge, snapshot.revision, words]);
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
  const importingNow = useRef(false);
  const [importing, setImporting] = useState(false);
  const [readingFile, setReadingFile] = useState('');
  useEffect(() => bridge.onEvent(event => {
    if (event.kind !== 'notification' || event.session !== aiSession || event.method !== 'media.import.progress') return;
    const { current, total, path } = event.params as EngineNotifications['media.import.progress'];
    setReadingFile(`${current} / ${total} · ${path}`);
  }), [bridge, aiSession]);
  const position = useRef(0);
  position.current = timelineState?.timeline === selectedId ? timelineMonitor.frame ?? 0 : 0;
  const timelineContext = useRef({ selected, timelines, frame: position.current });
  timelineContext.current = { selected, timelines, frame: position.current };
  const playhead = useCallback(() => position.current, []);
  const now = useRef({ load: (_media: string) => {}, importMedia: async (_bin: string | null, _files?: File[], _folder?: boolean) => {}, makeAgain: (_media: string) => {} });
  now.current = {
    load: (media) => {
      setProblem(null);
      // As in DaVinci Resolve, media opened from the pool is seen, and its keys taken, in the source monitor.
      setFocus('source');
      window.dispatchEvent(new Event('studio-open-source'));
      setLoadRequested(media);
      const request = ++requestNumber.current;
      void callEngine(bridge, 'transport.load', { media, monitor: 'source' }).catch(failure => {
        if (request !== requestNumber.current) return;
        setLoadRequested(null);
        mediaFailure(words.hint.studio.loadFailed, failure);
      });
    },
    importMedia: async (bin: string | null, files?: File[], folder?: boolean) => {
      if (importingNow.current) return;
      importingNow.current = true;
      setImporting(true);
      setReadingFile('');
      setProblem(null);
      try {
        const answer = await bridge.importFiles({
          ...(files ? { files, session: aiSession } : {}), ...(folder ? { folder: true } : {}),
          language, ...(bin === null ? {} : { bin }), ...(shownTimeline ? { rate: { num: shownTimeline.rate.num, den: shownTimeline.rate.den } } : {}),
        });
        if (!answer.ok) mediaFailure(words.hint.studio.importFailed, new EngineError(answer.error));
        else if (answer.result?.warnings?.length) {
          const { warnings, skipped, gaps } = answer.result;
          setProblem({
            said: words.label.studio.importSummary,
            detail: [
              ...warnings.map(note => words.hint.studio.importWarning(note.warning) + ' · ' + note.path),
              ...(skipped ?? []), ...(gaps?.length ? [gapsSaid(gaps, words.hint.studio.framesMissing)] : []),
            ].join('\n'),
          });
        }
        else if (answer.result?.skipped?.length) setProblem({
          said: words.label.studio.importSummary + ' · ' + answer.result.added.length + ' / ' + (answer.result.added.length + answer.result.skipped.length),
          detail: answer.result.skipped.join(', '),
        });
        // A sequence of CinemaDNG taken in with frames missing is told of, as its gaps are drawn as the frame before them.
        else if (answer.result?.gaps?.length) setProblem({ said: gapsSaid(answer.result.gaps, words.hint.studio.framesMissing), detail: '' });
      } catch (failure) {
        fail(words.hint.studio.importFailed)(failure);
      } finally {
        importingNow.current = false;
        setImporting(false);
      }
    },
    makeAgain: media => {
      void callEngine(bridge, 'media.make_proxy', { media }).catch(error => {
        const reason = error?.data?.reason;
        fail(reason === 'no_video' ? historyLabels.noVideoProxy : reason === 'raw_developed' ? historyLabels.rawProxy : words.hint.studio.failed)(error);
      });
    },
  };
  const onLoad = useCallback((media: string) => now.current.load(media), []);
  const onImport = useCallback((bin: string | null, folder?: boolean) => void now.current.importMedia(bin, undefined, folder), []);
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
    if (Object.values(snapshot.views).some(view => view.state === 'unsupported' && view.reason === 'headless')) {
      if ((exportRunning || activeJobs.current.size || videoJobs.jobs.some(job => job.state !== 'ended'))
          && !window.confirm(queueText('Leaving Studio may interrupt running jobs. Leave anyway?'))) return;
      setOpening({ state: 'opening' });
      void bridge.close().then(() => { setEnded(null); setAttempt(count => count + 1); },
        failure => setOpening({ state: 'failed', message: failureOf(failure) }));
    } else setAttempt(count => count + 1);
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

  const relink = useRelink(bridge, snapshot.session ?? 0, language, project?.media ?? NO_MEDIA, setProblem);
  const openPoolTimeline = useCallback((id: string) => {
    chooseTimeline(id);
    setPage('edit');
    setFocus('timeline');
  }, [chooseTimeline]);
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
    importing={importing}
    destination={selected?.multicam ? null : selectedId}
    revision={snapshot.revision ?? 0}
    playhead={playhead}
    onLoad={onLoad}
    onMakeAgain={onMakeAgain}
    initialGrid={page === 'cut'}
    audioFilters={page === 'fairlight'}
    onBin={setBin}
    follow={page === 'cut' && onTape ? loaded?.id ?? null : null}
    color={project?.color}
    photos={project?.photos ?? NO_PHOTOS}
    onOpenTimeline={openPoolTimeline}
    people={project?.ai?.people}
  />;
  const onExport = useCallback((marks: Marks | null) => setExporting({ marks }), []);
  const conversationWords = conversationHidden ? words.label.studio.showConversation : words.label.studio.hideConversation;
  if (ended !== null && ended === snapshot.session) return <section className="studio" data-test="studio">
    <div className="studio-problem" role="alert">
      <strong>{words.hint.studio.stopped}</strong>
      <ExportProgress renders={renders} />
      {snapshot.saveFailure && <span>{words.hint.work.saveFailed} {snapshot.saveFailure}</span>}
      <button type="button" className="btn" onClick={again} data-test="retry">{words.label.studio.retry}</button>
      <button type="button" className="btn" onClick={onClose}>{words.label.studio.close}</button>
    </div>
  </section>;
  return <ExchangeProvider bridge={bridge} language={language} session={snapshot.session ?? 0} timelines={timelines} selected={selected}
    media={project?.media ?? NO_MEDIA} onSelect={chooseTimeline} onProblem={(said, failure) => fail(said)(failure)}>
  <RelinkContext.Provider value={relink}><SoundProject.Provider value={project ?? null}><NestedTimelines.Provider value={timelineNames}><RawStatusContext.Provider value={rawStanding}>
  <AiContextOf.Provider value={aiContext}><AiShellOf.Provider value={aiShell}>
  <section ref={root} className="studio" tabIndex={-1} aria-label={words.label.studio.open} data-page={page} data-test="studio"
    onPointerDownCapture={event => {
      if (!(event.target instanceof HTMLElement)) return;
      const target = event.target.closest('input, select');
      if (!(target instanceof HTMLSelectElement || (target instanceof HTMLInputElement && ['range', 'checkbox', 'radio'].includes(target.type)))) return;
      const finish = () => {
        window.removeEventListener('pointerup', finish, true);
        window.removeEventListener('pointercancel', finish, true);
        window.removeEventListener('change', changed, true);
        requestAnimationFrame(() => { if (target === document.activeElement) target.blur(); });
      };
      const changed = (change: Event) => { if (change.target === target && target instanceof HTMLSelectElement) finish(); };
      window.addEventListener('pointerup', finish, true);
      window.addEventListener('pointercancel', finish, true);
      window.addEventListener('change', changed, true);
    }}
    onDragOverCapture={event => {
      if (!event.dataTransfer?.types?.includes('Files')) return;
      event.preventDefault(); event.stopPropagation();
      event.dataTransfer.dropEffect = importing ? 'none' : 'copy';
    }}
    onDropCapture={event => {
      if (!event.dataTransfer?.types?.includes('Files')) return;
      event.preventDefault(); event.stopPropagation();
      const files = Array.from(event.dataTransfer.files);
      if (files.length && !importing) void now.current.importMedia(bin, files);
    }}>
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
    {(page === 'fairlight' || page === 'deliver') && snapshot.transports.timeline?.bypass && <div className="studio-problem" role="status">
      <button type="button" className="btn" onClick={() => void callEngine(bridge, 'viewer.bypass', { on: false }, { expectedSession: aiSession })
        .catch(fail(words.hint.studio.failed))}>{words.hint.studio.edit.bypass_warning}</button>
    </div>}
    {!!snapshot.transports.timeline?.unplayable_audio?.length && <div className="studio-problem" role="status">
      {words.hint.studio.edit.silent_audio} · {snapshot.transports.timeline.unplayable_audio.join(', ')}
    </div>}
      <h1 className="studio-title">{words.label.studio.open}</h1>
      {snapshot.status === 'connected' && <span className="caption" role="status" title={snapshot.saveFailure || words.label.studio.automaticSaveNote}>
        {snapshot.saveFailure ? words.hint.work.saveFailed : saveHelp ? words.label.studio.automaticSaveNote : words.label.studio.automaticSave}
      </span>}
      {history && <span className="studio-media" role="status" data-test="studio-history" title={history.detail}>
        <button type="button" className="btn btn-quiet" onClick={() => setHistory(null)}>
          {history.title} {history.detail && ' · ' + history.detail.split(', ', 1)[0]} <X size={12} />
        </button>
      </span>}
      <span className="studio-media" title={loaded?.path} data-test="loaded">
        {loaded ? loaded.name : words.label.studio.nothingLoaded}
      </span>
      {conversationHidden && awaitingConsent && <button type="button" className="btn btn-main"
        onClick={onToggleConversation} data-test="studio-awaiting-consent">{words.label.consentTitle}</button>}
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
      {(downloading || install.state === 'running') && <button type="button" className="btn btn-quiet"
        onClick={() => openAiSettings('ai', downloading?.model)}>
        {downloading?.model ?? words.label.studio.voice['Voice (Breeze TTS 2)']}
        <progress style={{ width: '5em' }} max={1} value={downloading?.totalOfModel ? (downloading.doneOfModel ?? 0) / downloading.totalOfModel : downloading?.total ? downloading.received / downloading.total : undefined} />
      </button>}
      {selected?.multicam && returnTo && timelines.some(t => t.id === returnTo.timeline) && <button type="button" className="btn btn-quiet"
        onClick={() => { restoring.current = returnTo; chooseTimeline(returnTo.timeline); setReturnTo(null); }}>
        ↩ {timelines.find(t => t.id === returnTo.timeline)?.name}
      </button>}
      {loadingSource && <span role="status">{words.label.studio.loadingSource} · {project?.media.find(each => each.id === loadRequested)?.name}</span>}
      {page !== 'photo' && photoJobs.jobs.some(job => job.outcome === null) && <button
        type="button" className="btn btn-quiet" onClick={() => setPage('photo')}>
        {words.label.studio.page.photo} · {photoJobs.jobs.filter(job => job.outcome === null)
          .map(job => Math.round(job.share * 100) + '%').join(', ')}
      </button>}
      {queueStatus && page !== 'deliver' && <button type="button" className="btn btn-quiet" title={queueStatus}
        style={{ maxWidth: '35%', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
        onClick={() => { setPage('deliver'); setQueueStatus(null); }}>{queueStatus}</button>}
      <button type="button" className="icon-btn" onClick={() => {
        if ((exportRunning || activeJobs.current.size || videoJobs.jobs.some(job => job.state !== 'ended'))
          && !window.confirm(queueText('Leaving Studio may interrupt running jobs. Leave anyway?'))) return;
        onClose();
      }} aria-label={words.label.studio.close} title={words.label.studio.close} data-test="close-studio">
        <X size={16} />
      </button>
    </header>
    {importing && <div className="studio-problem" role="status">
      <span>{words.label.studio.media.importBusy} {readingFile}</span>
      {bridge.cancelImport && <button type="button" className="btn" onClick={() =>
        void bridge.cancelImport?.(aiSession).catch(fail(words.hint.studio.importFailed))}>{words.label.cancel}</button>}
    </div>}
    {relink?.busy && <div className="studio-problem" role="status">{words.label.studio.media.relinkBusy}</div>}
    {snapshot.session != null && <MonitorWarning key={'monitor:' + snapshot.session} bridge={bridge} session={snapshot.session} visible={page !== 'fairlight'} />}
    {snapshot.saveFailure && <div className="studio-problem" role="alert" data-test="save-failure">
      <strong>{words.hint.work.saveFailed}</strong> <span>{snapshot.saveFailure}</span>
    </div>}
    {!!snapshot.transports.timeline?.missing_media?.length && <div className="studio-problem" role="status" data-test="offline-media">
      {words.hint.work.offlineMedia} · {snapshot.transports.timeline.missing_media.map(item => item.path).join(', ')}
    </div>}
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
    {page === 'media' && <MediaPage pool={pool} loaded={loaded?.id ?? null} monitor={<MonitorPane controls={source} sourceMedia={loaded} bridge={bridge} native={native} active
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
      onSelect={chooseTimeline}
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
      onSelect={chooseTimeline}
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
      onSelect={chooseTimeline}
      timelineMonitor={timelineMonitor}
      noticeOf={noticeOf}
      onRetry={again}
      onProblem={(said, failure) => fail(said)(failure)}
      chosen={editChosen.current}
    />}
    {page === 'fairlight' && pages.includes('fairlight') && <FairlightPage bridge={bridge} native={native} session={snapshot.session ?? 0} revision={snapshot.revision ?? 0}
      pool={pool} media={project?.media ?? NO_MEDIA} timelines={timelines} selected={selected} onSelect={chooseTimeline} timelineMonitor={timelineMonitor}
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
      onSelect={chooseTimeline}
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
      language={language} media={project?.media ?? NO_MEDIA} timelines={timelines} selected={selected} onSelect={chooseTimeline} timelineMonitor={timelineMonitor}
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
          onClick={event => { setPage(each); if (event.detail > 0) root.current?.focus({ preventScroll: true }); }}
          data-test={`page-${each}`}
        >
          <Icon size={15} aria-hidden="true" />
          <span>{words.label.studio.page[each]}</span>
        </button>;
      })}
    </nav>
    {studioSupported() && <button type="button" className="icon-btn studio-settings-button studio-shortcuts" aria-label={words.label.studio.studioShortcuts}
      title={words.label.studio.studioShortcuts} onClick={() => setKeysOpen(true)} data-test="studio-shortcuts"><ShortcutIcon size={15} /></button>}
    {keysOpen && <ShortcutHelp onClose={() => setKeysOpen(false)} />}
    {studioSupported() && <button type="button" className="icon-btn studio-settings-button" aria-label={words.label.studio.settings.title}
      title={words.label.studio.settings.title} onClick={() => openSettings()} data-test="project-settings-open"><Settings size={15} /></button>}
    {settingsOpen !== null && <ProjectSettings key={'settings:' + settingsOpen.asked} bridge={bridge} project={project} initialPanel={settingsOpen.panel}
      initialModel={settingsOpen.model} session={aiSession} revision={aiRevision} onClose={() => setSettingsOpen(null)} />}
  </section>
  </AiShellOf.Provider></AiContextOf.Provider>
  </RawStatusContext.Provider></NestedTimelines.Provider></SoundProject.Provider></RelinkContext.Provider>
  </ExchangeProvider>;
}
