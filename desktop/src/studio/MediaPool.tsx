import { pageState, usePageState } from './pageState';
import { useFairlightText } from './fairlight/words';
import { memo, useCallback, useContext, useEffect, useId, useMemo, useRef, useState, type MouseEvent } from 'react';
import { FolderOpen, Grid2X2, Import, List, MessageCircle, RotateCw, Search, Trash2, X } from 'lucide-react';
import { useWords } from '../app/locale';
import { studioSupported } from '../app/system';
import type { EngineBridge } from '../bridge';
import { callEngine, EngineError, keptColor, type Bin, type ColorSettings, type Media, type Multicam, type Photo, type ProxyEvent, type Rate, type Track } from './engine';
import { mediaUse } from './photo/library';
import { RelinkContext } from './media/Relink';
import { MEDIA_DRAG } from './media/drag';
import type { Change, Edit } from './timeline/commands';
import type { Menu } from './color/ColorMenu';
import { CoveringMenu } from './color/CoveringMenu';
import { MEDIA_COLOR_REASONS, mediaColorItems } from './media/colorMenu';
import { useFavoriteLuts, useListedLuts } from './color/useLuts';
import { Bins } from './media/Bins';
import { Clips } from './media/Clips';
import { Details } from './media/Details';
import { RawCamera } from './media/RawCamera';
import { AudioAttributes, AudioFormats } from './media/AudioAttributes';
import { MediaFile } from './media/MediaFile';
import { audioSources, standardLayout } from './media/audioLayout';
import type { TrackFormat } from './engine';
import { chosenOf, NONE_CHOSEN, only, orderOf, type Chosen } from './media/chosen';
import { peopleNames, type ColumnId, type MediaKind, type Said } from './media/columns';
import { PoolSearch } from './media/PoolSearch';
import { SlatePanel } from './media/SlatePanel';
import { usePoolText } from './media/poolWords';
import { asks, found, MediaIndex, SEARCH_DELAY_MS, sortedBy, termsOf, type SearchField, type SearchScope, type Sort } from './media/search';
import { Thumbnails } from './media/Thumbnails';
import { AutoSyncAudio } from './media/AutoSyncAudio';
import { AngleEditor } from './media/AngleEditor';
import { MakeMulticam, useMulticamText } from './media/MakeMulticam';
import { exchangeItems, useExchange } from './exchange/ExchangeDialogs';
import { useExchangeText } from './exchange/words';
import { useAiContext, useAiShell } from './ai/context';
import { aiToolsMenu, poolAiItems } from './ai/menus';
import { transcribe } from './ai/actions/speech';
import { Collections } from './media/Collections';
import './ai/ai.css';
export { factsOf, proxyStanding } from './media/facts';

const NO_PHOTOS: readonly Photo[] = [];

/** A collection of the pool chosen (a smart bin or an automatic one), with the media it holds, which the pool shows alone. */
interface ChosenCollection { id: string; members: ReadonlySet<string> }

/**
 * The Collections of the pool, below its bins (spec of the video AI round, §17.1): they read the project from the AI context, so that
 * they are drawn again as the project changes and the pool is not. Nothing where the studio has no AI context.
 */
function PoolCollections({ chosen, onChoose, onProblem }: {
  chosen: string | null; onChoose: (id: string | null, members: ReadonlySet<string> | null) => void; onProblem: (said: string) => void;
}) {
  const ai = useAiContext();
  return ai === null ? null : <Collections bridge={ai.bridge} session={ai.session} revision={ai.revision} project={ai.project} chosen={chosen}
    onChoose={onChoose} onProblem={onProblem} />;
}

/**
 * What is said of media that the engine keeps as it is used (`in_use`): by a photo, as its still, as the still that a version of
 * it starts from or as its live video, where the refusal's `by` is a photo of the project; else on a timeline.
 */
function inUse(error: unknown, photos: readonly Photo[], said: { mediaUsed: string; mediaPhoto: string; mediaVersion: string; mediaLive: string }): string {
  const data = error instanceof EngineError && error.data !== null && typeof error.data === 'object' ? error.data as { id?: unknown; by?: unknown } : null;
  const photo = photos.find(each => each.id === data?.by);
  const use = photo === undefined || typeof data?.id !== 'string' ? null : mediaUse(photo, data.id);
  return use === 'photo' ? said.mediaPhoto : use === 'version' ? said.mediaVersion : use === 'live' ? said.mediaLive : said.mediaUsed;
}

/** Media IDs and metadata are edited through one engine transaction; the original files stay where they are. */
export const MediaPool = memo(function MediaPool({ media, bins, timelines, proxies, loaded, bridge, session, onImport, importing = false, destination, revision, playhead, onLoad, onMakeAgain, initialGrid = false, onBin, follow = null, color, audioFilters = false, photos = NO_PHOTOS, onOpenTimeline, people }: {
  media: readonly Media[] | null; bins: readonly Bin[]; timelines: readonly { id: string; name: string; rate: Rate; multicam?: Multicam; tracks?: readonly Track[] }[];
  proxies: Readonly<Record<string, ProxyEvent>>; loaded: string | null; bridge: Pick<EngineBridge, 'call' | 'onEvent'>; session: number;
  importing?: boolean; destination?: string | null; revision?: number; playhead?: () => number;
  onImport: (bin: string | null, folder?: boolean) => void; onLoad: (id: string) => void; onMakeAgain: (id: string) => void;
  /** Whether it opens in the thumbnail view, as the Cut page's pool does. */
  initialGrid?: boolean;
  /** Told of the bin shown (null for the master bin), whose media the source tape of the Cut page plays. */
  onBin?: (bin: string | null) => void;
  /** A medium to choose as it changes: the one under the playhead of the Cut page's source tape. */
  follow?: string | null;
  /** The colour management of the project, which says what the menu of media offers (its Input Color Space, p. 230). */
  color?: ColorSettings;
  /** Fairlight's three views of the shared pool; only its visible list is filtered. */
  audioFilters?: boolean;
  /** The photos of the project: media that one uses is refused as `in_use` with the photo as `by`, which is then said so. */
  photos?: readonly Photo[];
  /** Open a timeline on the timeline: a multicam clip of the bin, by Open in Timeline (p. 895). */
  onOpenTimeline?: (id: string) => void;
  /** The people of the project, whose names the People column says of the media they are seen in (`project.ai.people`). */
  people?: readonly { id: string; name?: string }[];
}) {
  const words = useWords();
  const t = useFairlightText();
  const labels = words.label.studio.media;
  const relink = useContext(RelinkContext);
  const formatId = useId();
  const keptPage = pageState(bridge, session, initialGrid ? 'cut-pool' : audioFilters ? 'audio-pool' : 'media-pool');
  const [bin, setBin] = usePageState<string | null>(keptPage, 'bin', null);
  const poolText = usePoolText();
  // What is chosen: a set of media, with the one that has the keyboard and the one that a range of Shift begins at (`media/chosen.ts`).
  const [chosen, setChosen] = usePageState<Chosen>(keptPage, 'chosen', NONE_CHOSEN);
  const [grid, setGrid] = usePageState(keptPage, 'grid', initialGrid);
  const [audioFilter, setAudioFilter] = usePageState(keptPage, 'audioFilter', 'all');
  // The search (Reference Manual 20, pp. 401–402): whether it is open, what is typed and what is searched for, a moment after it
  // was typed; where it looks and at what; the kind of media shown; and what the pool is sorted by, the order of the project where null.
  const [searching, setSearching] = usePageState(keptPage, 'searching', false);
  const [typed, setTyped] = usePageState(keptPage, 'typed', '');
  const [query, setQuery] = usePageState(keptPage, 'query', '');
  const [scope, setScope] = usePageState<SearchScope>(keptPage, 'scope', 'bin');
  const [field, setField] = usePageState<SearchField>(keptPage, 'field', 'all');
  const [kind, setKind] = usePageState<MediaKind | 'all'>(keptPage, 'kind', 'all');
  const [sort, setSort] = usePageState<Sort | null>(keptPage, 'sort', null);
  const searchButton = useRef<HTMLButtonElement>(null);
  const [problem, setProblem] = useState<{ said: string; detail: string } | null>(null);
  // What Refresh Media Info found: how many it set again, and the names of those it could not read.
  const [refreshing, setRefreshing] = useState<number | null>(null);
  const reading = useRef<number | null>(null);
  const [told, setTold] = useState<{ said: string; failed: string | null; ids: string[] } | null>(null);
  // A first selection must leave the row and bin targets in place until the drag or double click is over.
  const [delayDetails, setDelayDetails] = useState(false);
  const revealTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    if (!delayDetails) return;
    const release = () => {
      clearTimeout(revealTimer.current);
      revealTimer.current = setTimeout(() => setDelayDetails(false), 460);
    };
    const finish = () => setDelayDetails(false);
    const drag = () => clearTimeout(revealTimer.current);
    window.addEventListener('pointerup', release, true);
    window.addEventListener('pointercancel', release, true);
    window.addEventListener('dragstart', drag, true);
    window.addEventListener('dragend', finish, true);
    window.addEventListener('blur', finish);
    return () => {
      clearTimeout(revealTimer.current);
      window.removeEventListener('pointerup', release, true);
      window.removeEventListener('pointercancel', release, true);
      window.removeEventListener('dragstart', drag, true);
      window.removeEventListener('dragend', finish, true);
      window.removeEventListener('blur', finish);
    };
  }, [delayDetails]);
  // The right-click menu: where, and of which media; its items are made as it is drawn, so the LUTs listed meanwhile show.
  const [angles, setAngles] = useState<string | null>(null);
  const [nestedMenu, setNestedMenu] = useState<Menu | null>(null);
  const [renameRequest, setRenameRequest] = useState<{ id: string } | null>(null);
  const [menuOf, setMenu] = useState<{ x: number; y: number; of: Media[] } | null>(null);
  // The media that a multicam clip is being made of (Create New Multicam Clip Using Selected Clips, p. 890).
  const [making, setMaking] = useState<{ session: number; of: Media[] } | null>(null);
  // The media whose recordings are being synced with their pictures (Auto Sync Audio, p. 438).
  const [syncing, setSyncing] = useState<{ session: number; of: Media[] } | null>(null);
  const mt = useMulticamText();
  const currentSession = useRef(session);
  currentSession.current = session;
  const [audioOpened, setAudioOpened] = useState<{ session: number; ids: string[] } | null>(null);
  // The AI tools of the pool (spec of the video AI round, §17.1): the AI context of the studio is read when an item is chosen, and
  // the collection chosen below the bins, whose members alone the pool then shows.
  const aiShell = useAiShell();
  const aiLabels = words.label.studio.videoAi;
  const [collection, setCollection] = useState<ChosenCollection | null>(null);
  const chooseCollection = useCallback((id: string | null, members: ReadonlySet<string> | null) => {
    setCollection(id === null || members === null ? null : { id, members });
    setChosen(NONE_CHOSEN);
  }, []);
  const sayCollections = useCallback((said: string) => setProblem({ said, detail: '' }), []);
  useEffect(() => { setAudioOpened(null); setAngles(null); setMenu(null); setNestedMenu(null); setProblem(null); setTold(null); setCollection(null); }, [session]);
  const selectedBin = bins.some(each => each.id === bin) ? bin : null;
  // The multicam clips kept in the bin shown, which DaVinci Resolve shows among its media (p. 891).
  const multicams = useMemo(() => timelines.filter(each => each.multicam !== undefined && each.multicam.bin === selectedBin), [timelines, selectedBin]);
  useEffect(() => { onBin?.(selectedBin); }, [selectedBin, onBin]);
  useEffect(() => { if (follow !== null) setChosen(only(follow)); }, [follow]);
  // What is typed is searched for once the typing rests a moment; a field that is emptied shows everything at once.
  useEffect(() => {
    if (typed === query) return undefined;
    if (typed === '') { setQuery(''); return undefined; }
    const timer = setTimeout(() => setQuery(typed), SEARCH_DELAY_MS);
    return () => clearTimeout(timer);
  }, [typed, query]);
  // The words that the columns say, and the rate that sound alone is counted at: the index of the search is made anew only
  // when one of them changes, and otherwise follows the project by itself (`media/search.ts`).
  const soundRate = timelines[0]?.rate;
  const counted = useMemo(() => (soundRate === undefined ? [] : [{ rate: { num: soundRate.num, den: soundRate.den } }]), [soundRate?.num, soundRate?.den]);
  // The names that the People column says: the index is made anew where a person is named (`media/columns.ts`).
  const named = useMemo(() => peopleNames(people), [people]);
  const said = useMemo<Said>(() => ({ text: poolText, timelines: counted, people: named }), [poolText, counted, named]);
  const index = useMemo(() => new MediaIndex(said), [said]);
  const terms = useMemo(() => termsOf(query), [query]);
  // A search looks in the bin that is open, or in all bins where it is set to (p. 402); with nothing typed the open bin is shown.
  const everywhere = scope === 'all' && (terms.length > 0 || kind !== 'all' || (audioFilters && audioFilter !== 'all'));
  // A collection chosen shows its members, from whatever bin they are in.
  const within = useMemo(() => (media ?? []).filter(each => (collection !== null ? collection.members.has(each.id) : everywhere || each.bin === selectedBin)
    && (!audioFilters || audioFilter === 'all' || (each.facts.audio !== null && (audioFilter === 'with-audio' || each.facts.video === null)))),
  [media, everywhere, selectedBin, audioFilters, audioFilter, collection]);
  const asked = useMemo(() => ({ terms, field, kind }), [terms, field, kind]);
  const matching = useMemo(() => found(index, within, asked), [index, within, asked]);
  const visible = useMemo(() => sortedBy(index, matching, sort), [index, matching, sort]);
  const order = useMemo(() => orderOf(visible.map(each => each.id)), [visible]);
  // Those chosen among the media shown, in the order shown: what a drag, a removal, the menu and the pane beneath act on.
  const picked = useMemo(() => chosenOf(visible, chosen), [visible, chosen]);
  const details = picked.find(each => each.id === chosen.focus) ?? picked[0];
  const failed = picked.find(each => proxies[each.id]?.state === 'failed');
  const thumbnails = useMemo(() => new Thumbnails(bridge), [bridge, session]);
  const edit = useCallback(async (ops: Change[], base?: number): Promise<boolean> => {
    if (ops.length === 0 || currentSession.current !== session) return false;
    setProblem(null);
    try {
      await callEngine(bridge, 'transaction.apply', { ops, ...(base === undefined ? {} : { revision: base }) }, { expectedSession: session });
      return currentSession.current === session;
    } catch (error) {
      const reason = error instanceof EngineError ? (error.data as { reason?: string } | null)?.reason : null;
      const said = reason === 'not_empty' ? words.hint.studio.binUsed
        : reason === 'in_use' ? inUse(error, photos, words.hint.studio)
          : MEDIA_COLOR_REASONS.find(each => each === reason) ? words.hint.studio.edit[reason as typeof MEDIA_COLOR_REASONS[number]]
            : words.hint.studio.mediaEditFailed;
      if (currentSession.current === session) setProblem({ said, detail: error instanceof Error ? error.message : String(error) });
      return false;
    }
  }, [bridge, words, session, photos]);
  // Refresh Media Info: the engine reads the files of the selected media again and sets, as one step to undo, what an older
  // import did not read of them (the turn of a photo); it says which it set and which it could not read.
  const refresh = useCallback(async (items: readonly Media[]) => {
    if (items.length === 0 || currentSession.current !== session || reading.current === session) return;
    reading.current = session;
    setRefreshing(session);
    setProblem(null);
    setTold({ said: words.label.studio.refreshingMedia, failed: null, ids: [] });
    try {
      let answer = await callEngine(bridge, 'media.refresh', { ids: items.map(item => item.id) }, { expectedSession: session });
      if (currentSession.current !== session) return;
      const changed = items.filter(item => answer.failed.some(each => each.id === item.id && each.reason === 'other_file'));
      if (changed.length && window.confirm(words.label.studio.mediaReplaced + '\n' + changed.map(item => item.path).join('\n'))) {
        const ids = changed.map(item => item.id);
        const replaced = await callEngine(bridge, 'media.refresh', { ids, use_changed: true }, { expectedSession: session });
        if (currentSession.current !== session) return;
        answer = { ...replaced, refreshed: [...answer.refreshed, ...replaced.refreshed],
          failed: [...answer.failed.filter(item => !ids.includes(item.id)), ...replaced.failed] };
      }
      const names = answer.failed.map(each => items.find(item => item.id === each.id)?.name ?? each.id);
      const updated = labels.refreshed(answer.refreshed.length);
      setTold({
        said: names.length === 0 ? updated : labels.unreadable(names.length),
        failed: names.length === 0 ? null : [answer.refreshed.length ? updated : '', labels.refreshFailed(names.join(', '))].filter(Boolean).join(' · '),
        ids: answer.failed.map(each => each.id),
      });
    } catch (error) {
      if (currentSession.current === session) setProblem({ said: words.hint.studio.mediaEditFailed, detail: error instanceof Error ? error.message : String(error) });
      if (currentSession.current === session) setTold(null);
    } finally {
      if (reading.current === session) { reading.current = null; setRefreshing(null); }
    }
  }, [bridge, words, labels, session]);
  const selectBin = (id: string | null) => { setBin(id); setChosen(NONE_CHOSEN); setCollection(null); };
  const move = (ids: string[], target: string | null) => {
    const dragged = new Set(ids);
    const moving = (media ?? []).filter(each => dragged.has(each.id) && each.bin !== target);
    // Media already in that bin does not move; the engine refuses a step that changes nothing.
    if (moving.length === 0) return;
    void edit(moving.map(each => ({ op: 'set_media', id: each.id, bin: target })));
  };
  // The LUTs of the source clips' 1D LUT ▸ and 3D LUT ▸ (pp. 3409–3410), listed as the menu is first opened.
  const listedLuts = useListedLuts(bridge);
  const favoriteLuts = useFavoriteLuts();
  // The right-click menu of media: its colour, for those chosen where it is one of them, else for it alone, which is then chosen.
  // Timelines ▸ Import and Export, as the menu of DaVinci Resolve's Media Pool has them (Reference Manual 20, p. 1191): on media,
  // and on the background of the pool, where the menu has nothing else.
  const exchange = useExchange();
  const exchangeText = useExchangeText();
  const colorMenu = (event: MouseEvent) => {
    const id = (event.target as Element).closest<HTMLElement>('[data-media]')?.dataset.media;
    if (!studioSupported()) return;
    if (!id) {
      if (exchange === null) return;
      event.preventDefault();
      setMenu({ x: event.clientX, y: event.clientY, of: [] });
      return;
    }
    event.preventDefault();
    const at = order.at.get(id);
    const of = chosen.ids.has(id) ? picked : at === undefined ? [] : [visible[at]];
    if (!chosen.ids.has(id)) setChosen(only(id));
    listedLuts.ensure();
    setMenu({ x: event.clientX, y: event.clientY, of });
  };
  const removeMedia = useCallback(async (items: readonly Media[]) => {
    const used = new Map<string, string[]>();
    const add = (id: string, where: string) => used.set(id, [...(used.get(id) ?? []), where]);
    for (const timeline of timelines) for (const track of timeline.tracks ?? []) {
      if (track.kind !== 'subtitle') for (const clip of track.clips) {
        if (clip.source.kind === 'media') add(clip.source.media, timeline.name);
      }
    }
    for (const item of items) for (const photo of photos) {
      const use = mediaUse(photo, item.id);
      if (use) {
        const hint = words.hint.studio;
        const reason = use === 'photo' ? hint.mediaPhoto : use === 'version' ? hint.mediaVersion : hint.mediaLive;
        add(item.id, photo.title ? `${photo.title} · ${reason}` : reason);
      }
    }
    const blocked = items.filter(item => used.has(item.id));
    const free = items.filter(item => !used.has(item.id));
    if (blocked.length) {
      const names = blocked.map(item => item.name + ' · ' + [...new Set(used.get(item.id))].join(', ')).join('\n');
      const reason = blocked.some(item => photos.some(photo => mediaUse(photo, item.id))) ? words.label.key.inUse : words.hint.studio.mediaUsed;
      if (!free.length) { setProblem({ said: reason, detail: names }); return false; }
      if (!window.confirm([reason, names, words.label.studio.removeUnused, free.map(item => item.name).join(', ')].join('\n'))) return false;
    }
    return edit(free.map(item => ({ op: 'remove_media', id: item.id })));
  }, [timelines, photos, words, edit]);
  const closeMenu = useCallback(() => { setMenu(null); setNestedMenu(null); }, []);
  const showNested = (id: string, x: number, y: number) => {
    const target = destination === undefined ? timelines.find(item => !item.multicam)?.id : destination;
    const place = (action: 'insert' | 'overwrite' | 'append') => {
      if (!target || target === id) return;
      const source = { kind: 'nested' as const, timeline: id };
      const op: Edit = action === 'append' ? { edit: action, timeline: target, source }
        : { edit: action, timeline: target, source, at: playhead?.() ?? 0 };
      void edit([op], revision);
    };
    const disabled = !target || target === id;
    const remove = () => {
      const item = timelines.find(each => each.id === id);
      if (item && window.confirm(item.name + '\n' + labels.confirmTimeline)) void edit([{ op: 'remove_timeline', id }], revision);
    };
    setNestedMenu({ x, y, label: labels.menu, items: [
      { id: 'insert-nested', label: labels.insertNested, disabled, run: () => place('insert') },
      { id: 'overwrite-nested', label: labels.overwriteNested, disabled, run: () => place('overwrite') },
      { id: 'append-nested', label: labels.appendNested, disabled, run: () => place('append') },
      { id: 'edit-angles', label: mt('Edit angles'), run: () => setAngles(id) },
      { id: 'remove-nested', label: labels.removeTimeline, run: remove },
    ] });
  };
  const audioTargets = (items: readonly Media[]) => {
    const audio = items.filter(item => item.facts.audio !== null && item.facts.audio !== undefined);
    return [...audio.filter(item => item.id !== details?.id), ...audio.filter(item => item.id === details?.id)];
  };
  const attributeTargets = (items: readonly Media[]) => items.filter(item => item.facts.audio || item.facts.video && !item.facts.video.still);
  // Of these, those with moving pictures and no proxy as the project is now, since one may be made while the menu is open, whatever
  // was told of one: that it is queued may have been told before the page was there.
  const withoutProxy = (items: readonly Media[]) => {
    const ids = new Set(items.map(item => item.id));
    return (media ?? []).filter(item => ids.has(item.id) && item.facts.video && !item.facts.video.still && !item.proxy);
  };
  const openAudio = (items: readonly Media[]) => setAudioOpened({ session, ids: attributeTargets(items).map(item => item.id).sort((a, b) => Number(a === details?.id) - Number(b === details?.id)) });
  const openedMedia = useMemo(() => {
    if (audioOpened === null || media === null) return [];
    const byId = new Map(media.map(item => [item.id, item]));
    return audioOpened.ids.map(id => byId.get(id)).filter((item): item is Media => !!item);
  }, [audioOpened, media]);
  const selectedAudio = audioTargets(picked);
  // The head of a column sorts by it, and again the other way (p. 396).
  const sortBy = useCallback((by: ColumnId) => setSort(old => (old !== null && old.by === by ? { by, descending: !old.descending } : { by, descending: false })), []);
  // Leaving the search shows the bin as it is: nothing typed, every kind, the open bin. The order stays.
  const leaveSearch = () => {
    setSearching(false); setTyped(''); setQuery(''); setScope('bin'); setField('all'); setKind('all');
    searchButton.current?.focus();
  };
  const matches = asks(asked) ? { found: matching.length, of: within.length } : null;
  // Names what the list shows, for it to begin at its top when that changes: the bin, the search, the kinds and the order.
  const shownAs = [selectedBin ?? '', everywhere ? 'all' : 'bin', query, field, kind, sort === null ? '' : `${sort.by}${sort.descending ? '-' : '+'}`, audioFilter,
    collection?.id ?? ''].join('/');
  const formatOf = (details: Media | undefined) => details?.audio_config?.length === 1 ? details.audio_config[0].format
    : details?.audio_config ? 'custom' : details?.facts.audio?.channels === 1 ? 'mono' : details?.facts.audio?.channels === 2 ? 'stereo' : details?.facts.audio?.channels === 6 ? '5.1' : 'adaptive';
  const fileFormat = selectedAudio.some(item => formatOf(item) !== formatOf(details)) ? '' : formatOf(details);
  const timelinesMenu = exchange === null ? [] : [{ id: 'timelines', label: exchangeText('Timelines'), items: exchangeItems(exchange, exchangeText) }];
  // AI Tools of the selected media, with the AI context as it is now (none where the studio has none).
  const aiNow = menuOf === null || menuOf.of.length === 0 ? null : aiShell?.now() ?? null;
  const aiMenu = menuOf === null || aiNow === null ? [] : aiToolsMenu(poolAiItems(aiNow, menuOf.of.map(each => each.id), aiLabels), aiLabels);
  const menu: Menu | null = menuOf === null ? null : {
    x: menuOf.x, y: menuOf.y, label: labels.menu, items: menuOf.of.length === 0 ? timelinesMenu : [...mediaColorItems(menuOf.of, keptColor({ color }), labels, ops => void edit(ops),
      { library: listedLuts.library, favorites: favoriteLuts, words: words.label.studio.colorPage.lutPanel }),
      { id: 'rename-media', label: labels.rename, keys: 'F2', disabled: menuOf.of.length !== 1, run: () => setRenameRequest({ id: menuOf.of[0].id }) },
    { id: 'remove-media', label: labels.remove, keys: 'Delete', run: () => { void removeMedia(menuOf.of); } },
    { id: 'clip-attributes', label: t('Clip Attributes'), disabled: !attributeTargets(menuOf.of).length, run: () => openAudio(menuOf.of) },
      ...(relink ? [
        { id: 'relink-media', label: labels.relink, disabled: relink.busy || menuOf.of.length !== 1, run: () => relink.choose([menuOf.of[0].id], false) },
        { id: 'relink-folder', label: labels.relinkFolder, disabled: relink.busy, run: () => relink.choose(menuOf.of.map(item => item.id), true) },
      ] : []),
      { id: 'refresh-media', label: labels.refresh, disabled: refreshing === session, run: () => void refresh(menuOf.of) },
      { id: 'make-proxy', label: labels.makeProxy, disabled: !withoutProxy(menuOf.of).length,
        run: () => withoutProxy(menuOf.of).forEach(each => onMakeAgain(each.id)) },
      { id: 'make-multicam', label: mt('Create New Multicam Clip Using Selected Clips'), run: () => setMaking({ session, of: menuOf.of }) },
      { id: 'auto-sync-audio', label: mt('Auto Sync Audio'), disabled: menuOf.of.length < 2, run: () => setSyncing({ session, of: menuOf.of }) }, ...aiMenu,
      ...timelinesMenu],
  };
  // Transcribe Audio of the pool's tool bar (Reference Manual 20, p. 848): the selected media that have sound.
  const sounding = picked.filter(each => Boolean(each.facts.audio)).map(each => each.id);
  const transcribeChosen = () => {
    const ai = aiShell?.now() ?? null;
    if (ai !== null && sounding.length > 0) transcribe(ai, sounding);
  };
  return <section className="pool" aria-label={words.label.studio.pool} data-test="pool">
    <header className="pool-head">
      <h2 className="overline">{words.label.studio.pool}</h2>
      <div className="pool-toolbar">
        <button ref={searchButton} type="button" className="icon-btn" aria-label={poolText('Search')} title={poolText('Search')} aria-pressed={searching}
          onClick={() => { if (searching) leaveSearch(); else setSearching(true); }} data-test="pool-search-open"><Search size={14} /></button>
        <button type="button" className="icon-btn" aria-label={labels.list} title={labels.list} aria-pressed={!grid} onClick={() => setGrid(false)}><List size={14} /></button>
        <button type="button" className="icon-btn" aria-label={labels.thumbnails} title={labels.thumbnails} aria-pressed={grid} onClick={() => setGrid(true)}><Grid2X2 size={14} /></button>
        {aiShell !== null && <button type="button" className="icon-btn" aria-label={aiLabels['Transcribe Audio']} title={aiLabels['Transcribe Audio']}
          disabled={sounding.length === 0} onClick={transcribeChosen} data-test="transcribe-audio"><MessageCircle size={14} /></button>}
        <button type="button" className="btn btn-quiet" disabled={importing} aria-busy={importing} onClick={() => onImport(selectedBin)} data-test="import"><Import size={14} aria-hidden="true" />{importing ? labels.importBusy : words.label.studio.import}</button>
        <button type="button" className="icon-btn" disabled={importing} aria-label={words.label.studio.photoPage.importFolder}
          title={words.label.studio.photoPage.importFolder} onClick={() => onImport(selectedBin, true)}><FolderOpen size={14} /></button>
      </div>
    </header>
    {searching && <PoolSearch typed={typed} onType={setTyped} onLeave={leaveSearch} scope={scope} onScope={setScope} field={field} onField={setField}
      kind={kind} onKind={setKind} sort={sort} onSort={setSort} matches={matches} />}
    {audioFilters && <select aria-label={t('Media audio filter')} value={audioFilter} onChange={event => setAudioFilter(event.target.value)}>
      <option value="all">{t('All clips')}</option><option value="audio-only">{t('Audio only')}</option><option value="with-audio">{t('Clips with audio')}</option>
    </select>}
    {problem && <div className="pool-problem" role="alert"><p>{problem.said}<span className="caption">{problem.detail}</span></p>
      <button type="button" className="icon-btn" aria-label={words.label.close} onClick={() => setProblem(null)}><X size={14} /></button></div>}
    {told && <div className="pool-told" role="status" data-test="pool-told"><p>{told.said}{told.failed && <span className="caption">{told.failed}</span>}</p>
      {relink && told.ids.length > 0 && <button type="button" className="btn" disabled={relink.busy}
        onClick={() => { relink.choose(told.ids, told.ids.length > 1); setTold(null); }}>
        {told.ids.length > 1 ? labels.relinkFolder : labels.relink}
      </button>}
      <button type="button" className="icon-btn" aria-label={words.label.close} onClick={() => setTold(null)}><X size={14} /></button></div>}
    {/* The list keeps a height of its own: what is told of the chosen medium is one pane beneath it that scrolls by itself. */}
    <div className="pool-body">
      <div className="pool-browser">
        {aiShell === null ? <Bins bins={bins} selected={selectedBin} onSelect={selectBin} onEdit={edit} onMove={move} session={session} />
          : <div className="pool-side">
            <Bins bins={bins} selected={selectedBin} onSelect={selectBin} onEdit={edit} onMove={move} session={session} />
            <PoolCollections chosen={collection?.id ?? null} onChoose={chooseCollection} onProblem={sayCollections} />
          </div>}
        <div className="pool-clips" onContextMenu={colorMenu}
          onPointerDownCapture={event => {
            if (event.button !== 0 || !(event.target as Element).closest('[data-media]')) return;
            clearTimeout(revealTimer.current);
            if (!details) setDelayDetails(true);
          }} onDoubleClickCapture={() => setDelayDetails(false)}>
          {multicams.length > 0 && <ul className="pool-multicams" aria-label={mt('Multicam clips')} data-test="pool-multicams">
            {multicams.map(each => <li key={each.id} data-test="pool-multicam" draggable
              onDragStart={event => {
                event.dataTransfer.effectAllowed = 'copy';
                event.dataTransfer.setData(MEDIA_DRAG, JSON.stringify({ session, nested: each.id }));
              }}
              onDoubleClick={event => { if (!(event.target as Element).closest('button')) onOpenTimeline?.(each.id); }}
              onContextMenu={event => {
                event.preventDefault(); event.stopPropagation(); showNested(each.id, event.clientX, event.clientY);
              }}>
              <span className="pool-multicam-name" title={each.name}>{each.name}</span>
              <span className="caption" title={mt('Angles')}>{each.multicam?.angles.length ?? 0}</span>
              <button type="button" className="btn btn-quiet" aria-label={labels.menu} onClick={event => {
                const box = event.currentTarget.getBoundingClientRect();
                showNested(each.id, box.left, box.bottom);
              }}>…</button>
              {onOpenTimeline && <button type="button" className="btn btn-quiet" onClick={() => onOpenTimeline(each.id)} data-test="open-multicam">
                {mt('Open in Timeline')}</button>}
            </li>)}
          </ul>}
          {media !== null && visible.length === 0 && <p className="caption pool-none" data-test="pool-none">{media.length === 0 ? words.hint.studio.noMedia
            : matches !== null || collection !== null || (audioFilters && audioFilter !== 'all') ? poolText('No media matches the search') : words.hint.studio.emptyBin}</p>}
          <Clips media={visible} onRemove={removeMedia} renameRequest={renameRequest} order={order} said={said} proxies={proxies} loaded={loaded} chosen={chosen} onChoose={setChosen}
            onLoad={onLoad} onMakeAgain={onMakeAgain} onEdit={edit} session={session} thumbnails={grid ? thumbnails : null}
            sort={sort} onSort={sortBy} view={shownAs} />
        </div>
      </div>
      {!delayDetails && picked.length > 0 && <footer className="pool-foot">
        <span className="caption" data-test="pool-selected">{labels.selected(picked.length)}</span>
        <button type="button" className="icon-btn" aria-label={labels.remove} title={labels.remove}
          onClick={() => void removeMedia(picked)}><Trash2 size={14} /></button>
        {failed && <button type="button" className="btn btn-quiet" onClick={() => onMakeAgain(failed.id)} data-test="make-proxy-again"><RotateCw size={14} aria-hidden="true" />{words.label.studio.makeProxyAgain}</button>}
      </footer>}
      {!delayDetails && details && <div className="pool-pane" data-test="pool-pane">
        <Details media={details} told={proxies[details.id]} timelines={timelines} onMakeAgain={() => onMakeAgain(details.id)} />
        <RawCamera media={details} bridge={bridge} session={session} />
        <SlatePanel media={picked} onApply={edit} />
        {details.facts.audio && <section className="audio-config pool-audio" aria-label={t('Audio Configuration')}>
          <div className="inspector-row">
            <label htmlFor={formatId} className="inspector-label">{t('Format')}</label>
            <select id={formatId} className="field inspector-select" aria-label={t('Format')} value={fileFormat} onChange={event => {
              if (event.target.value === 'custom') openAudio(picked);
              else if (selectedAudio.every(item => audioSources(item).length > 0)) void edit(selectedAudio.map(item => ({
                op: 'set_media_audio', id: item.id,
                config: standardLayout(item, event.target.value as TrackFormat),
              })));
            }}>{fileFormat === '' && <option value="" disabled>—</option>}<AudioFormats disabled={!selectedAudio.every(item => audioSources(item).length > 0)} /><option value="custom">{t('Custom mapping')}</option></select>
          </div>
          {!selectedAudio.every(item => audioSources(item).length > 0) && <p role="status">{t('Audio stream information is unavailable.')}</p>}
          <button type="button" className="btn" onClick={() => openAudio(picked)}>{t('Clip Attributes')}</button>
          <MediaFile key={JSON.stringify([session, selectedAudio.map(item => item.id)])} media={selectedAudio}
            bridge={bridge} session={session} onApply={edit} />
        </section>}
      </div>}
    </div>
    {audioOpened && audioOpened.session === session && openedMedia.length > 0 && openedMedia.length === audioOpened.ids.length &&
      <AudioAttributes media={openedMedia} onApply={edit} onClose={() => setAudioOpened(null)} />}
    {angles && <AngleEditor id={angles} session={session} bridge={bridge} onClose={() => setAngles(null)} />}
    {nestedMenu && <CoveringMenu menu={nestedMenu} onClose={closeMenu} />}
    {menu && <CoveringMenu menu={menu} onClose={closeMenu} />}
    {making !== null && making.session === session && <MakeMulticam timeline={destination} media={making.of} bin={selectedBin} bridge={bridge} session={session}
      onClose={() => setMaking(null)} />}
    {syncing !== null && syncing.session === session && <AutoSyncAudio timeline={destination} media={syncing.of} bin={selectedBin} bridge={bridge} session={session}
      onClose={() => setSyncing(null)} />}
  </section>;
});
