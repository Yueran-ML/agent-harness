import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ChevronRight, Download, FileDiff, FileOutput, FileText, ListTree, MessageSquare, Network, NotebookPen, PanelLeft, Settings2,
  SlidersHorizontal, X,
} from 'lucide-react';
import { MusicTitlebar, useBackgroundMusic } from '../BackgroundMusic';
import { StartupVideo } from '../StartupVideo';
import type { ActionKey } from '../outcomes';
import { messageText, type UserItem } from '../state';
import { initialSize, storeSize, type SizeId } from '../size';
import {
  applyTheme, colorsOf, customOf, initialLook, initialTheme, isThemeId, resolveTheme, storeTheme, type ThemeChoice, type ThemeLook,
} from '../themes';
import type { Turn } from '../turns';
import {
  canSubmitInput, isCommand, permissionNeedsConfirmation, permissionPresetFromCommand, type PermissionPreset,
} from '../uiActions';
import { sentenceOf, storedOf } from '../key/form';
import { useGitHub } from '../useGitHub';
import { useModels } from '../useModels';
import { useUpdates } from '../useUpdates';
import { useWorkspace, type Workspace } from '../useWorkspace';
import { studioEngine } from '../studio/connection';
import { typing as typingInto } from '../studio/keys';
import { Studio } from '../studio/Studio';
import { ApprovalCard } from './ApprovalCard';
import { useLeftKeys } from './leftKeys';
import { Composer } from './Composer';
import { Conversation } from './Conversation';
import { changesOf, Inspector, type InspectorTab } from './Inspector';
import { Settings, type SettingsPart } from './Settings';
import { Sheet } from './Sheet';
import { Sidebar } from './Sidebar';
import { themeShelf, useThemeLibrary } from './themeLibrary';
import { Recent, StartHead, StartSkills } from './Start';
import { StatusLine } from './StatusLine';
import { TraceView } from './TraceView';
import { WorkflowsView } from './workflows/WorkflowsView';
import { CloseRuns } from './workflows/CloseRuns';
import { isLive } from './workflows/runs';
import { WorkflowsAvailable } from './EffortPicker';
import type { RpcId } from '../protocol';
import {
  added, Attachments, attachedOf, keptOf, withAttachments, type Attachment, type Refused,
} from './attachments';
import { Drafts, samePlace, Unread, type Place } from './drafts';
import { effortStoredOf, keptLevel, type Effort } from './effort';
import { shownLanguage, storedLanguage, storeLanguage, useWords, Words, wordsFor, type LanguageChoice } from './locale';
import { reasoningLanguage, rememberTold, shellSkipped, storedReasoning, storeReasoning, toldReasoning, type ReasoningChoice } from './reasoning';
import { storedOpening, storeOpening } from './opening';
import { onMac, shortcut, studioSupported } from './system';
import {
  anotherServiceChosen, folderName, goneWords, joined, retryText, sessionTitle, skillLine, STILL_STARTING_MS, taskTitle, waitingWords,
} from './tell';
import { storeChecking, storedChecking, storedSkipped, storeSkipped, toldOf } from './updates';
import { Clapperboard } from 'lucide-react';
import { useVideoTools, videoToolsWaiting } from './videoTools';
import { DxcPrompt } from './Dxc';
import { sameFolder } from './work';

const tellingKey = 'columbina-tell-me';
/** Whether the conversation beside the studio was put away, as the user left it. */
export const conversationKey = 'columbina-studio-conversation';
/** A window narrower than this puts the conversation away as the studio opens: the viewer would have no room. */
export const STUDIO_ROOMY_PX = 1280;
/**
 * A window narrower than this has no room for the tasks, the studio and the conversation side by side: while the
 * conversation is beside the studio, the list of tasks is put away, and its button brings it back.
 */
export const STUDIO_CROWDED_PX = 1024;

function storedConversationHidden(): boolean {
  try {
    return localStorage.getItem(conversationKey) === 'hidden';
  } catch {
    return false;
  }
}

/**
 * The line that stands while the page waits for the service. A start that takes long says
 * so, and can be given up then: a service that starts and never answers would otherwise
 * leave no way out but to close the window.
 */
function Starting({ workspace }: { workspace: Workspace }) {
  const words = useWords();
  const answered = workspace.hello !== null;
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    setSlow(false);
    if (answered) return undefined;
    const timer = setTimeout(() => setSlow(true), STILL_STARTING_MS);
    return () => clearTimeout(timer);
  }, [answered, workspace.folder]);
  return <div className="starting" data-test="starting">
    <p className="working" role="status">
      <span className="moon" aria-hidden="true" />
      {waitingWords(words, { answered, folder: workspace.folder, reading: workspace.reading })}
      {slow && <span className="working-more" data-test="still-starting">{words.hint.stillStarting}</span>}
    </p>
    {slow && <button type="button" className="btn btn-quiet" onClick={() => void workspace.cancelStart()} data-test="cancel-start">
      {words.label.cancel}
    </button>}
  </div>;
}

/** Whether the user is told of what waits for them while the window is in the background. */
function storedTelling(): boolean {
  try {
    return localStorage.getItem(tellingKey) !== 'false';
  } catch {
    return true;
  }
}

/** A change of what the task may do that waits for a yes. */
interface PendingPermission {
  preset: PermissionPreset;
  line: string;
  sessionId: string | null;
  /** Whether the change was made in the settings, where it shows without a line in the conversation. */
  quiet: boolean;
}

/** How a task is shown: as its conversation, or as its trace. */
type TaskView = 'conversation' | 'trace' | 'workflows';

export default function App() {
  const workspace = useWorkspace();
  const github = useGitHub();
  const models = useModels();
  const music = useBackgroundMusic();
  const { projection, status } = workspace;

  const [theme, setTheme] = useState<ThemeChoice>(initialTheme);
  // The themes of the user's own, and one that is being made: the window and its bar show it until it is kept or given up.
  const themeLibrary = useThemeLibrary();
  const [themePreview, setThemePreview] = useState<ThemeLook | null>(null);
  const [size, setSize] = useState<SizeId>(initialSize);
  const [language, setLanguage] = useState<LanguageChoice>(storedLanguage);
  const [reasoning, setReasoning] = useState<ReasoningChoice>(storedReasoning);
  const words = useMemo(() => wordsFor(language), [language]);
  // The opening plays at the first start. After that it plays where the user chose to see it
  // at every start, which is what the switch in the settings says.
  const [opening] = useState(storedOpening);
  const [playOpening, setPlayOpening] = useState(opening.always);
  const [showOpening, setShowOpening] = useState(opening.show);
  const [tellMe, setTellMe] = useState(storedTelling);
  // Newer versions of the application: whether it looks for them, and the one the user skipped.
  const [checkingUpdates, setCheckingUpdates] = useState(storedChecking);
  const [skipped, setSkipped] = useState(storedSkipped);
  const updates = useUpdates(checkingUpdates);
  const told = toldOf(updates.found, skipped);

  const [sidebarHidden, setSidebarHidden] = useState(false);
  // On macOS the buttons of the window are hidden in full screen, and the bar gives their room back.
  const [fullScreen, setFullScreen] = useState(false);
  useEffect(() => (onMac() ? window.columbina!.onFullScreen(setFullScreen) : undefined), []);
  // The keys that the menu of the window had, where the page leaves them.
  useLeftKeys();
  const [inspector, setInspector] = useState<InspectorTab | null>(null);
  const [settings, setSettings] = useState<SettingsPart | null>(null);
  // What each task was last looked at as, by its id: its conversation, or its trace. A task
  // that was not looked at yet shows its conversation.
  const [views, setViews] = useState<Readonly<Record<string, TaskView>>>({});
  // A model or a level that was chosen and is in use, and could not be kept: what the settings say of it.
  const [notKept, setNotKept] = useState<string | null>(null);
  const [link, setLink] = useState<string | null>(null);
  const [pendingPermission, setPendingPermission] = useState<PendingPermission | null>(null);
  // Something that would stop the turn that is under way, and waits for a yes.
  const [pendingLeave, setPendingLeave] = useState<(() => void) | null>(null);
  // How often the list of commands was asked for with the keyboard.
  const [commandsAsked, setCommandsAsked] = useState(0);
  // The folder whose project the studio shows, while it shows; the conversation goes beside it.
  const [studioFor, setStudioFor] = useState<string | null>(null);

  const field = useRef<HTMLTextAreaElement>(null);
  const firstButton = useRef<HTMLButtonElement>(null);
  const restartButton = useRef<HTMLButtonElement>(null);

  const running = status?.status === 'running';
  const stopped = status?.status === 'stopped';
  const unavailable = workspace.loading || !workspace.connected || stopped || !workspace.hasProject;
  // The studio edits the project of the folder that the conversation works in. A chat has none,
  // and while the service starts again (another model, a restart) none is said: the studio stays.
  const projectFolder = workspace.chat ? null : workspace.hello?.cwd ?? null;
  const studioFolder = workspace.chat || !workspace.hasProject ? null : projectFolder ?? studioFor;
  const studioShown = studioFor !== null && !workspace.chat && workspace.hasProject;
  // The folder whose project the engine of the studio has open, since the studio was opened on it.
  const engineFor = useRef<string | null>(null);
  useEffect(() => {
    if (workspace.chat) {
      setStudioFor(null);
      return;
    }
    if (projectFolder === null) return;
    // Another folder: its studio is left, and the engine of the one before is closed, which would
    // otherwise keep its project, and go on making its proxies.
    setStudioFor(shown => (shown === null || shown === projectFolder ? shown : null));
    if (engineFor.current !== null && engineFor.current !== projectFolder) {
      engineFor.current = null;
      void Promise.resolve().then(() => studioEngine().bridge.close()).catch(() => {});
    }
  }, [projectFolder, workspace.chat]);
  // Whether the conversation beside the studio is put away.
  const [conversationHidden, setConversationHidden] = useState(false);
  const openStudio = (folder: string) => {
    // The studio runs only on Windows and macOS: elsewhere its way in says so, and nothing opens.
    if (!studioSupported()) return;
    engineFor.current = folder;
    setConversationHidden(window.innerWidth < STUDIO_ROOMY_PX || storedConversationHidden());
    setStudioFor(folder);
  };
  useEffect(() => {
    if (!studioShown || conversationHidden) return undefined;
    const crowded = () => { if (window.innerWidth < STUDIO_CROWDED_PX) setSidebarHidden(true); };
    crowded();
    window.addEventListener('resize', crowded);
    return () => window.removeEventListener('resize', crowded);
  }, [studioShown, conversationHidden]);
  const toggleConversation = () => {
    const hidden = !conversationHidden;
    setConversationHidden(hidden);
    try {
      localStorage.setItem(conversationKey, hidden ? 'hidden' : 'shown');
    } catch {
      // Without storage the choice holds for this window.
    }
  };

  // --- What the window looks like, and the language it speaks.
  // What the page wears: before the shell has listed the themes of the user's own, the one that was
  // chosen as it looked when it was kept; then as its file says.
  const worn = useRef<ThemeLook | null>(null);
  worn.current ??= initialLook(theme);
  const chosenLook = useMemo((): ThemeLook | null => {
    if (isThemeId(theme)) return { base: theme, colors: {} };
    if (themeLibrary.themes === null) return worn.current!;
    const found = themeLibrary.themes.find(entry => entry.id === customOf(theme));
    return found !== undefined && found.usable ? { base: found.base, colors: found.colors } : null;
  }, [theme, themeLibrary.themes]);
  useEffect(() => {
    // A theme of the user's own whose file is gone, or cannot be used any more, gives way to its base.
    if (chosenLook === null) setTheme(worn.current!.base);
  }, [chosenLook]);
  const look = themePreview ?? chosenLook;
  // A theme of the user's own is told to the shell once the shell has listed it: until then the
  // page wears what was kept of it, and the shell opened in its base where its file is gone.
  const themeListed = isThemeId(theme) || themeLibrary.themes !== null;
  // The look is put on again only where it changed, and told to the shell only where it is chosen.
  const lookKey = look === null ? null : JSON.stringify([themePreview ? null : theme, themeListed, look.base, colorsOf(look.colors)]);
  useEffect(() => {
    if (look === null) return;
    applyTheme(look);
    if (themePreview) {
      // The bar of the window shows a theme that is being made, and nothing of it is kept.
      const palette = resolveTheme(look.base, look.colors);
      void Promise.resolve().then(() => themeShelf().previewBar({ color: palette['ink-0'], symbolColor: palette['moon-0'] })).catch(() => {});
      return;
    }
    worn.current = look;
    if (!themeListed) return;
    storeTheme(theme, look);
    void window.columbina?.setTheme(theme).catch(workspace.fail);
  }, [lookKey, workspace.fail]);
  useEffect(() => {
    document.documentElement.dataset.size = size;
    storeSize(size);
  }, [size]);
  useEffect(() => {
    // The language that is shown, which is English where the system has one that there are no words for.
    document.documentElement.lang = shownLanguage(language);
    // The menu of the tray speaks it too, and on macOS the menu of the application. What goes wrong there is nothing to the page.
    void Promise.resolve().then(() => window.columbina?.setLanguage(shownLanguage(language))).catch(() => {});
    storeLanguage(language);
  }, [language]);
  // The language that the model reasons in. The program is told of it where it was told another.
  const reasoningIn = reasoningLanguage(reasoning, shownLanguage(language));
  useEffect(() => {
    storeReasoning(reasoning);
    // A replay has no program to tell.
    const bridge = window.columbina;
    if (typeof bridge?.setReasoningLanguage !== 'function' || toldReasoning() === reasoningIn) return;
    // A shell without a program to tell skips it: it is told at a later start, once there is one.
    void bridge.setReasoningLanguage(reasoningIn).then((said) => {
      if (!shellSkipped(said)) rememberTold(reasoningIn);
    }, workspace.fail);
  }, [reasoning, reasoningIn, workspace.fail]);
  useEffect(() => {
    try {
      localStorage.setItem(tellingKey, String(tellMe));
    } catch {
      // Without storage the choice holds for this window.
    }
  }, [tellMe]);
  useEffect(() => storeChecking(checkingUpdates), [checkingUpdates]);
  const skip = (version: string) => {
    setSkipped(version);
    storeSkipped(version);
  };
  // Kept from the first moment on: a start that came this far has had its opening.
  useEffect(() => storeOpening(playOpening), [playOpening]);
  // A question of the agent is not kept waiting behind a film.
  useEffect(() => {
    if (workspace.approval || workspace.runQuestions.length || workspace.askingToClose) setShowOpening(false);
  }, [workspace.approval, workspace.runQuestions.length, workspace.askingToClose]);

  // --- What is written and not sent. Every task of every project keeps its own.
  const [draft, setDraft] = useState('');
  const [returned, setReturned] = useState(false);
  const drafts = useRef(new Drafts());
  const draftNow = useRef(draft);
  draftNow.current = draft;
  const returnedNow = useRef(returned);
  returnedNow.current = returned;
  // The files that go with the message, and those that were not taken. Every task keeps its own
  // files, as it keeps its draft.
  const attachmentsKept = useRef(new Attachments());
  const [attached, setAttached] = useState<Attachment[]>([]);
  const [refused, setRefused] = useState<Refused[]>([]);
  const attachedNow = useRef(attached);
  attachedNow.current = attached;
  const project = workspace.hello?.cwd ?? null;
  const place = useMemo<Place | null>(
    () => (workspace.sessionId === null ? null : { project, task: workspace.sessionId }),
    [project, workspace.sessionId],
  );
  const placeNow = useRef<Place | null>(null);
  // What waits unread in the task that is shown. The service drops it without a word when a
  // task is left while its turn is under way, so it is kept with the task as a part of its draft.
  const unread = useRef(new Unread());
  const waiting = [...projection.queues['next-turn'], ...projection.queues['next-step']]
    .filter(entry => entry.source === 'user' || entry.source === 'steer')
    .map(entry => messageText(entry.message));
  unread.current.see(place, running, waiting);
  useEffect(() => {
    const left = unread.current.take(place, running, waiting);
    if (placeNow.current !== null) {
      drafts.current.keep(placeNow.current, joined([...left, draftNow.current]), returnedNow.current || left.length > 0);
      attachmentsKept.current.keep(placeNow.current, attachedNow.current);
    }
    placeNow.current = place;
    setDraft(place === null ? '' : drafts.current.of(place));
    setAttached(place === null ? [] : attachmentsKept.current.of(place));
    setRefused([]);
    // What came back unread is still what the field holds, and the field goes on saying so.
    setReturned(place !== null && drafts.current.returned(place));
    setPendingPermission(null);
  }, [place]);
  // Whether the user has just said no to what the agent asked for. The field says then what can be done.
  const [declined, setDeclined] = useState(false);
  // Whether something said earlier has just been put into the field, to be changed and said anew.
  const [edited, setEdited] = useState(false);
  const write = (text: string) => { setReturned(false); setDeclined(false); setEdited(false); setDraft(text); };
  const editFrom = (text: string) => {
    write(joined([text, draftNow.current]));
    setEdited(true);
    field.current?.focus();
  };
  useEffect(() => setEdited(false), [place]);
  useEffect(() => { if (!running) setDeclined(false); }, [running]);
  // A question that is answered goes away, and with it the button that had the keyboard.
  useEffect(() => {
    if (workspace.approval === null && document.activeElement === document.body) field.current?.focus();
  }, [workspace.approval]);

  // --- What was said and dropped unread comes back into the field. What a log
  // tells of earlier times is left alone: only what is dropped now comes back.
  const returnedUpTo = useRef(-1);
  useEffect(() => {
    returnedUpTo.current = workspace.openedAt - 1;
  }, [workspace.sessionId, workspace.openedAt]);
  useEffect(() => {
    const fresh = projection.dropped.filter(input => input.seq > returnedUpTo.current
      && (input.source === 'user' || input.source === 'steer'));
    if (fresh.length === 0) return;
    returnedUpTo.current = Math.max(...fresh.map(input => input.seq));
    setDraft(current => joined([...fresh.map(input => input.text), current]));
    setReturned(true);
    field.current?.focus();
  }, [projection.dropped]);

  // --- Sending.
  const state = { unavailable, sending: workspace.sending, running };
  const send = async (line: string, quiet = false, now = false): Promise<boolean> => {
    if (!canSubmitInput(line, state)) return false;
    const preset = permissionPresetFromCommand(line);
    if (preset && permissionNeedsConfirmation(preset, status)) {
      setPendingPermission({ preset, line, sessionId: workspace.sessionId, quiet });
      return false;
    }
    return now ? workspace.send(line, quiet, true) : workspace.send(line, quiet);
  };
  /** What was sent from a task is no draft of it any more, wherever the user is by the time the answer comes. */
  const forget = (from: Place | null, line: string) => {
    if (from === null) return;
    if (samePlace(from, placeNow.current)) {
      setDraft(current => (current === line ? '' : current));
      // Whatever came back unread has been sent again, or was written over before this.
      setReturned(false);
    } else drafts.current.sent(from, line);
  };
  const sendDraft = async (line: string, now = false): Promise<boolean> => {
    const from = placeNow.current;
    const files = attachedNow.current;
    // A command takes no files: they wait for the next message.
    if (files.length === 0 || isCommand(line)) {
      const taken = await send(line, false, now);
      if (taken) forget(from, line);
      return taken;
    }
    if (!window.columbina || !canSubmitInput('files', state)) return false;
    // The files are copied into the project first, and the message names where they are.
    let kept: string[] | null = null;
    let said = '';
    try {
      kept = keptOf(await window.columbina.keepAttachments(files.map(file => file.id)), files.length);
    } catch (problem) {
      said = problem instanceof Error ? problem.message : String(problem);
    }
    if (kept === null) {
      workspace.fail(`${words.hint.attachments.notKept} ${sentenceOf(said)}`.trim());
      return false;
    }
    const taken = await send(withAttachments(line, words.label.attachments.heading, kept), false, now);
    if (!taken) return false;
    forget(from, line);
    // The files went with the message. The shell lets go of them, and the task has them no more.
    void window.columbina.forgetAttachments(files.map(file => file.id)).catch(() => {});
    if (samePlace(from, placeNow.current)) setAttached([]);
    else if (from !== null) attachmentsKept.current.keep(from, []);
    setRefused([]);
    return taken;
  };
  /** Take the files that the shell holds now, as many as go with the message, and say of the others why not. */
  const takeAttached = (answer: unknown) => {
    const { attached: coming, refused: notTaken } = attachedOf(answer);
    const { files, over } = added(attachedNow.current, coming);
    if (over.length > 0) void window.columbina?.forgetAttachments(over.map(file => file.id)).catch(() => {});
    setAttached(files);
    setRefused([...notTaken, ...over.map(file => ({ name: file.name, why: 'tooMany' as const }))]);
  };
  // Files go with a message where the application runs the service itself, and not in a replay.
  const canAttach = window.columbina !== undefined && workspace.mode === 'service';
  const chooseAttachments = async () => {
    try {
      const answer = await window.columbina!.chooseAttachments({ language: shownLanguage(language) });
      if (answer !== null) takeAttached(answer);
    } catch (problem) {
      workspace.fail(problem);
    }
    field.current?.focus();
  };
  const dropAttachments = async (files: File[]) => {
    try {
      takeAttached(await window.columbina!.attachDropped(files));
    } catch (problem) {
      workspace.fail(problem);
    }
    field.current?.focus();
  };
  const pasteAttachments = async (files: File[]) => {
    try {
      const pictures = await Promise.all(files.map(async file => ({ type: file.type, bytes: await file.arrayBuffer() })));
      takeAttached(await window.columbina!.attachPasted(pictures));
    } catch (problem) {
      workspace.fail(problem);
    }
    field.current?.focus();
  };
  const removeAttachment = (file: Attachment) => {
    setAttached(current => current.filter(each => each.id !== file.id));
    setRefused([]);
    void window.columbina?.forgetAttachments([file.id]).catch(() => {});
  };
  /**
   * Have the service process ask another model from its next request on, and keep the model as
   * that of its service, for the next start. Where another service was chosen since and waits for
   * the next start, nothing is kept: what is stored for a service chooses that service.
   */
  const chooseModel = async (model: string) => {
    const provider = status?.model.provider;
    if (!provider || !(await send(`/model ${model}`, true))) return;
    setNotKept(null);
    if (!window.columbina || anotherServiceChosen(workspace.services, provider)) return;
    let said: string;
    try {
      const told = storedOf(await window.columbina.chooseModel({ service: provider, model }));
      if (told.kind === 'stored') {
        void workspace.refreshServices();
        return;
      }
      said = told.said;
    } catch (problem) {
      said = problem instanceof Error ? problem.message : String(problem);
    }
    // The model is in use all the same. The user is told that it is not kept, also in the settings.
    const notice = `${words.hint.models.notKept} ${sentenceOf(said)}`.trim();
    workspace.fail(notice);
    setNotKept(notice);
  };
  /**
   * Have Columbina go on with a model of another service. The model is kept as that of the service,
   * which chooses the service, and the service process is started again at the task that is open,
   * as it is after a change in the window of the key. It is offered at rest only.
   */
  const switchService = async (service: string, model: string) => {
    if (!window.columbina) return;
    setNotKept(null);
    let said: string;
    try {
      const told = storedOf(await window.columbina.chooseModel({ service, model }));
      if (told.kind === 'stored') {
        void workspace.refreshServices();
        void workspace.reconnect();
        return;
      }
      said = told.said;
    } catch (problem) {
      said = problem instanceof Error ? problem.message : String(problem);
    }
    // Nothing was changed. The user is told so, also in the settings.
    const notice = `${words.hint.models.notSwitched} ${sentenceOf(said)}`.trim();
    workspace.fail(notice);
    setNotKept(notice);
  };
  /**
   * Have the service process ask for another level of thinking from its next request on, and keep
   * the level for its service, for the next start. Ultra holds for this run, and is not kept.
   */
  const chooseEffort = async (effort: Effort) => {
    const provider = status?.model.provider;
    if (!provider || !(await send(`/effort ${effort}`, true))) return;
    setNotKept(null);
    if (!window.columbina || !keptLevel(effort)) return;
    let said: string;
    try {
      const told = effortStoredOf(await window.columbina.chooseEffort({ service: provider, effort }));
      if (told.kind === 'stored') return;
      said = told.said;
    } catch (problem) {
      said = problem instanceof Error ? problem.message : String(problem);
    }
    // The level is in use all the same. The user is told that it is not kept, also in the settings.
    const notice = `${words.hint.effort.notKept} ${sentenceOf(said)}`.trim();
    workspace.fail(notice);
    setNotKept(notice);
  };
  // --- Whether the agent of a project may use the tools of video and photo. The service reads it as it starts: where nothing
  // is under way, the service of the project starts again at once, at the task that is open. A turn is not cut off, and the
  // settings offer the new start for when it has ended.
  const videoTools = useVideoTools(workspace.hello);
  const chooseVideoTools = async (on: boolean) => {
    const atRest = workspace.hasProject && !workspace.chat && !running && !workspace.loading && !workspace.sending
      && workspace.approval === null;
    const told = await videoTools.choose(on).catch((problem: unknown) => { workspace.fail(problem); return null; });
    if (atRest && videoToolsWaiting(told)) void workspace.reconnect();
  };
  const confirmPermission = async () => {
    const change = pendingPermission;
    setPendingPermission(null);
    if (!change || change.sessionId !== workspace.sessionId || !canSubmitInput(change.line, state)) return;
    const from = placeNow.current;
    if (await workspace.send(change.line, change.quiet)) forget(from, change.line);
  };

  // --- Leaving a task. A turn that is under way is not stopped without a yes.
  const leave = (go: () => void) => {
    if (running) setPendingLeave(() => go);
    else go();
  };
  const newTask = () => {
    // A task in which nothing was said yet is the new task already.
    if (workspace.sessionId !== null && workspace.events.length === 0 && !running) field.current?.focus();
    else leave(() => void workspace.openSession());
  };
  // The service stops the turn of a task that is left and drops what waited in it, and it does
  // not tell of either: the conversation is with another task by then. What waited is kept
  // above, with the draft of the task.
  const openTask = (id: string) => leave(() => void workspace.openSession(id));
  // The conversation of a run of a task at set times, from the settings: in the project that is open where the task runs in its
  // folder, and otherwise in the folder of the task, opened as a project at that conversation. On macOS only the disk knows
  // whether two names that differ in the case of their letters are one folder, and the shell is asked; where it cannot say,
  // the folder of the task is opened, where the run is either way.
  const openScheduled = (session: string, cwd: string) => {
    setSettings(null);
    setNotKept(null);
    const open = (here: boolean) => {
      if (here) openTask(session);
      else leave(() => void workspace.openFolder(cwd, session));
    };
    const project = workspace.hasProject && !workspace.chat ? workspace.folder : null;
    if (project === null) open(false);
    else if (onMac()) void Promise.resolve().then(() => window.columbina!.sameFolder(project, cwd)).catch(() => false).then(open);
    else open(sameFolder(project, cwd));
  };
  const leaveProject = async (chosen: Promise<string | null>) => {
    const folder = await chosen;
    if (folder !== null) await workspace.openFolder(folder);
  };
  const openProject = () => leave(() => void leaveProject(workspace.pickFolder(shownLanguage(language))));
  const openRecent = (kept: string) => leave(() => void leaveProject(workspace.pickRecent(kept)));
  const openChat = () => leave(() => void workspace.openChat());

  // A page that the application itself leads to, such as one of GitHub. It is opened without a question.
  const openPage = (url: string) => {
    if (window.columbina) void window.columbina.openExternal(url).catch(workspace.fail);
    else window.open(url, '_blank', 'noopener,noreferrer');
  };

  // --- What a button under the end of a turn does. One press does it once.
  const acting = useRef(false);
  const act = async (give: () => Promise<boolean>) => {
    if (acting.current || workspace.sending || running || unavailable) return;
    acting.current = true;
    try {
      await give();
    } finally {
      acting.current = false;
    }
  };
  const onAction = (action: ActionKey, turn: Turn) => {
    if (action === 'openModelSettings') setSettings('model');
    else if (action === 'openPermissions') setSettings('permissions');
    else if (action === 'compact') void act(() => workspace.send('/compact'));
    // The task of a turn is given again as what it is: words for the agent. It is not looked
    // at for a command, whatever it begins with.
    else if (action === 'retry') void act(() => workspace.prompt(retryText(turn, words.prompt.goOn)));
  };

  // --- Telling the user of what waits for them while the window is in the background.
  // A name that the user gave the task stands for it, and what it began with otherwise.
  const named = workspace.sessions.find(session => session.id === workspace.sessionId)?.title?.trim();
  const title = named || taskTitle(words, projection.items.find(
    (item): item is UserItem => item.type === 'user' && item.source === 'user')?.text ?? null);
  const asked = workspace.approval;
  useEffect(() => {
    if (asked === null || !tellMe || document.hasFocus()) return;
    void window.columbina?.notify({ title: words.label.notice.consent, body: asked.target ?? asked.summary }).catch(() => {});
    // Told once for each question. The words are those of the moment it came.
  }, [asked?.requestId]);
  const priorQuestions = useRef(new Set<RpcId>());
  useEffect(() => {
    const last = workspace.runNotices.at(-1);
    if (!last) return;
    if (tellMe && !document.hasFocus()) for (const notice of workspace.runNotices) {
      const key = notice.status === 'held' ? 'A workflow waits for you'
        : notice.status === 'stopped' || notice.status === 'interrupted' ? 'A workflow has stopped' : 'A workflow has finished';
      void window.columbina?.notify({ title: words.label.workflows[key], body: notice.name }).catch(() => {});
    }
    workspace.consumeRunNotices(last.id);
  }, [workspace.runNotices, workspace.consumeRunNotices]);
  useEffect(() => {
    const before = priorQuestions.current;
    priorQuestions.current = new Set(workspace.runQuestions.map(question => question.requestId));
    if (!tellMe || document.hasFocus()) return;
    for (const question of workspace.runQuestions) {
      if (!before.has(question.requestId)) void window.columbina?.notify({
        title: words.label.workflows['A workflow agent needs your consent'], body: question.target ?? question.summary,
      }).catch(() => {});
    }
  }, [workspace.runQuestions]);
  const wasRunning = useRef(false);
  useEffect(() => {
    const ended = wasRunning.current && !running;
    wasRunning.current = running;
    if (!ended || !tellMe || document.hasFocus()) return;
    const last = projection.turns.at(-1)?.end;
    const well = last?.reason === 'completed';
    void window.columbina?.notify({ title: well ? words.label.notice.finished : words.label.notice.stopped, body: title })
      .catch(() => {});
  }, [running]);
  useEffect(() => {
    const done = workspace.scheduled;
    if (!done || !tellMe) return;
    void window.columbina?.notify({ title: words.hint.work.scheduled(done.name), body: done.end }).catch(() => {});
  }, [workspace.scheduled?.told]);
  useEffect(() => {
    if (workspace.closed === null || !tellMe || document.hasFocus()) return;
    void window.columbina?.notify({ title: words.label.notice.stopped, body: goneWords(words, workspace.hello !== null) })
      .catch(() => {});
  }, [workspace.closed]);

  // --- The keyboard.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (showOpening || document.querySelector('dialog[open]')) return;
      // On macOS the Control key edits text: Control+B goes back a character, Control+N down a line, Control+K deletes to
      // the end of the paragraph. Where the keyboard types text, the window leaves a key pressed with Control alone to it.
      // Elsewhere, as in a list, a check box or a field that is read only, Control does what ⌘ does, as Ctrl does on Windows.
      if (onMac() && event.ctrlKey && !event.metaKey && typingInto(event.target)) return;
      if (workspace.hasProject && workflowsOffered && (event.ctrlKey || event.metaKey) && event.shiftKey && !event.altKey && !event.repeat
        && event.key.toLowerCase() === 'j') {
        event.preventDefault();
        showView(view === 'workflows' ? 'conversation' : 'workflows');
        return;
      }
      // The conversation beside the studio is put away, or brought back.
      if (studioShown && (event.ctrlKey || event.metaKey) && event.shiftKey && !event.altKey && !event.repeat
        && event.key.toLowerCase() === 'b') {
        event.preventDefault();
        toggleConversation();
        return;
      }
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.repeat) return;
      const key = event.key.toLowerCase();
      if (key === 'b') {
        event.preventDefault();
        setSidebarHidden(hidden => !hidden);
      } else if (key === 'n' && workspace.connected && !workspace.loading) {
        event.preventDefault();
        newTask();
      } else if (key === ',') {
        event.preventDefault();
        setSettings('appearance');
      } else if (key === 'j' && traced) {
        event.preventDefault();
        showView(view === 'trace' ? 'conversation' : 'trace');
      } else if (key === 'k' && !unavailable) {
        event.preventDefault();
        setCommandsAsked(count => count + 1);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });
  // The keyboard begins where the next thing is done, unless it is somewhere already.
  useEffect(() => {
    if (showOpening || document.querySelector('dialog[open]')) return;
    if (document.activeElement !== document.body && document.activeElement !== document.documentElement) return;
    if (!workspace.hasProject) firstButton.current?.focus();
    // The studio keeps the keyboard for its keys, until the field is chosen.
    else if (!unavailable && !studioShown) field.current?.focus();
    // The field cannot be used and has let go of the keyboard. What is done next is a new start.
    else if (workspace.closed !== null || stopped) restartButton.current?.focus();
  }, [showOpening, unavailable, workspace.hasProject, workspace.sessionId, workspace.closed, stopped, studioShown]);
  // The studio is left: the field has the keyboard again, wherever it was.
  const studioWasShown = useRef(false);
  useEffect(() => {
    const left = studioWasShown.current && !studioShown;
    studioWasShown.current = studioShown;
    if (left && !unavailable && !showOpening && !document.querySelector('dialog[open]')) field.current?.focus();
  }, [studioShown]);

  // --- What is shown.
  // A conversation in no project is called a chat, and not by the name of its folder.
  const folder = workspace.chat ? words.label.chat
    : workspace.hello ? folderName(workspace.hello.cwd)
      : workspace.folder ? folderName(workspace.folder) : '';
  const changes = changesOf(workspace).length;
  const writing = workspace.preview.text !== '' || workspace.preview.reasoning !== '' || workspace.preview.tools.length > 0;
  const empty = projection.items.length === 0 && projection.turns.length === 0
    && workspace.outputs.length === 0 && !writing && !running;
  // A long log is not shown page by page as it comes: the line that counts stands until all of it is there.
  const starting = workspace.hasProject && workspace.loading && (empty || workspace.reading !== null);
  // A page with nothing on it yet: the field stands in its middle.
  const bare = !workspace.hasProject || empty;
  // A service that ended with nothing on the page: there is nothing to welcome anyone to,
  // and the line that says so stands alone.
  const gone = workspace.hasProject && workspace.closed !== null && empty;
  // A task with something to show can be shown as its conversation or as its trace.
  const traced = workspace.hasProject && !bare && !starting && !gone && workspace.sessionId !== null;
  const viewId = workspace.sessionId ?? `project:${workspace.folder ?? ''}`;
  const wantedView = views[viewId] ?? 'conversation';
  // A service that offers no workflows has no view of them, and no way into one.
  const workflowsOffered = workspace.hello?.features?.includes('workflows') ?? false;
  const view: TaskView = workspace.hasProject && workflowsOffered && wantedView === 'workflows' ? 'workflows'
    : traced ? wantedView : 'conversation';
  const planToggle = <button
    type="button"
    className="btn btn-quiet"
    aria-pressed={status?.plan === true}
    disabled={unavailable || running}
    title={words.hint.work.plan}
    onClick={() => void act(() => workspace.send(status?.plan ? '/plan off' : '/plan on', true))}
    data-test="plan"
  >
    <NotebookPen size={15} aria-hidden="true" />{words.label.work.plan}
  </button>;
  const showView = (next: TaskView) => {
    setViews(current => ({ ...current, [viewId]: next }));
  };
  const openRun = (id: string) => {
    showView('workflows');
    void workspace.getRun(id).catch(workspace.fail);
  };
  const selectedRun = view === 'workflows' ? workspace.runDetail?.run.run_id : undefined;
  useEffect(() => {
    void workspace.watchRuns(selectedRun ? [selectedRun] : []).catch(workspace.fail);
  }, [selectedRun, workspace.hello, workspace.watchRuns, workspace.fail]);
  // The saved workflows are looked for anew whenever the view of workflows is opened.
  useEffect(() => {
    if (view === 'workflows') void workspace.listSaved().catch(workspace.fail);
  }, [view, workspace.hello, workspace.listSaved, workspace.fail]);
  const workflowTasks = useMemo(() => new Set(Object.values(workspace.runs.runs).filter(isLive).map(run => run.session_id)), [workspace.runs]);
  const runTasks = useMemo(() => Object.fromEntries(workspace.sessions.map(task => [task.id, sessionTitle(words, task)])), [workspace.sessions, words]);
  // Without a project there are no tasks to list.
  const noSidebar = sidebarHidden || !workspace.hasProject;
  const showInspector = (tab: InspectorTab) => setInspector(current => (current === tab ? null : tab));
  // The name of the window, as the system shows it where windows are listed.
  useEffect(() => {
    document.title = folder ? `${folder} · Columbina` : 'Columbina';
  }, [folder]);

  return <Words.Provider value={words}><WorkflowsAvailable.Provider value={workflowsOffered}>
    <div
      className="window"
      data-native={window.columbina ? window.columbina.platform ?? '' : undefined}
      data-full-screen={fullScreen ? '' : undefined}
    >
      <header className="titlebar">
        <span className="brand"><span className="brand-moon" aria-hidden="true" />Columbina</span>
        {folder && <span className="titlebar-project" title={workspace.hello?.cwd}>{folder}</span>}
        <MusicTitlebar music={music} />
        {/* How the task that is open is shown: as its conversation, or as its trace. Not over the opening. */}
        {workspace.hasProject && !showOpening && (traced || workflowsOffered) && <div className="titlebar-views" role="group" aria-label={words.label.trace.views} data-test="views">
          {traced && (['conversation', 'trace'] as const).map(each => <button
            key={each}
            type="button"
            aria-pressed={view === each}
            title={`${words.label.trace.view[each]} (${shortcut('J')})`}
            onClick={() => showView(each)}
            data-test={`view-${each}`}
          >
            {each === 'conversation' ? <MessageSquare size={13} aria-hidden="true" /> : <ListTree size={13} aria-hidden="true" />}
            <span>{words.label.trace.view[each]}</span>
          </button>)}
          {workflowsOffered && <button type="button" aria-pressed={view === 'workflows'} title={`${words.label.workflows.Workflows} (${shortcut('Shift+J')})`}
            onClick={() => showView(view === 'workflows' ? 'conversation' : 'workflows')} data-test="view-workflows">
            <Network size={13} aria-hidden="true" /><span>{words.label.workflows.Workflows}</span>
            {/* What the agents of the runs wait for the user to allow. */}
            {workspace.runQuestions.length > 0 && <span
              className="count"
              title={`${words.label.workflows['Waiting for you']} ${workspace.runQuestions.length}`}
              data-test="workflows-waiting"
            >{workspace.runQuestions.length}</span>}
          </button>}
        </div>}
        {/* A newer version, at the end of the bar: a click opens the page of its release. Not over the opening. */}
        {told && !showOpening && <button
          type="button"
          className="titlebar-update"
          aria-label={words.label.updates.toldInFull(told.version)}
          title={words.label.updates.toldInFull(told.version)}
          onClick={() => openPage(told.page)}
          data-test="update-told"
        >
          <Download size={13} aria-hidden="true" /><span>{words.label.updates.told(told.version)}</span>
        </button>}
      </header>

      {showOpening && <StartupVideo
        hasBackgroundMusic={music.hasTrack}
        muted={music.muted}
        onMutedChange={music.setMuted}
        onComplete={() => setShowOpening(false)}
      />}

      <div
        className="shell"
        inert={showOpening}
        aria-hidden={showOpening || undefined}
        data-sidebar={noSidebar ? 'hidden' : undefined}
        data-inspector={inspector ? '' : undefined}
        data-studio={studioShown ? '' : undefined}
        data-conversation={studioShown && conversationHidden ? 'hidden' : undefined}
      >
        <a href="#composer" className="skip">{words.label.skipToInput}</a>

        {!noSidebar && <Sidebar
          workspace={workspace}
          running={workflowTasks}
          title={title}
          onNewTask={newTask}
          onOpenTask={openTask}
          onOpenProject={openProject}
          onOpenChat={openChat}
          onSettings={() => setSettings('appearance')}
          onHide={() => setSidebarHidden(true)}
          studio={studioFolder === null ? undefined : {
            open: studioShown,
            onToggle: () => (studioShown ? setStudioFor(null) : openStudio(studioFolder)),
          }}
        />}

        {studioShown && <Studio
          cwd={studioFor}
          engine={studioEngine()}
          conversationHidden={conversationHidden}
          onToggleConversation={toggleConversation}
          // With the conversation put away, its button for the list of tasks is gone, and the studio has one.
          onShowTasks={sidebarHidden && workspace.hasProject && conversationHidden ? () => setSidebarHidden(false) : undefined}
          language={shownLanguage(language)}
          onClose={() => setStudioFor(null)}
        />}

        <main className="main">
          <header className="topbar">
            {sidebarHidden && workspace.hasProject && <button
              type="button"
              className="icon-btn"
              onClick={() => setSidebarHidden(false)}
              aria-label={words.label.showTasks}
              title={`${words.label.showTasks} (${shortcut('B')})`}
            >
              <PanelLeft size={16} />
            </button>}
            {/* An empty page says what it is in its middle, and the panel has these two ways into it itself. */}
            <h1 className="topbar-title" title={title} data-test="title">{bare ? '' : title}</h1>
            {/* Beside the studio, the conversation of a project says whether its agent may use the tools of video. */}
            {studioShown && !workspace.chat && videoTools.tools && <button
              type="button"
              className="icon-btn"
              aria-pressed={videoTools.tools.on}
              aria-label={words.label.work.videoTools.allow}
              title={videoToolsWaiting(videoTools.tools)
                ? `${words.label.work.videoTools.allow}\n${words.hint.work.videoTools.restart}` : words.label.work.videoTools.allow}
              onClick={() => void chooseVideoTools(!videoTools.tools!.on)}
              data-test="video-tools"
            >
              <Clapperboard size={16} />
            </button>}
            {!workspace.hasProject && <button
              type="button"
              className="icon-btn"
              onClick={() => setSettings('appearance')}
              aria-label={words.label.settings}
              title={words.label.settings}
              data-test="open-settings"
            >
              <Settings2 size={16} />
            </button>}
            {/* A plan can be asked for before the first message, so the page with nothing on it has the toggle too. */}
            {bare && workspace.hasProject && !workspace.chat && !inspector && !starting && !gone && view !== 'workflows'
              && <div className="topbar-tools">{planToggle}</div>}
            {!bare && !inspector && <div className="topbar-tools">
              {/* A conversation in no project changes nothing anyway, and has nothing to plan. */}
              {!workspace.chat && planToggle}
              <button
                type="button"
                className="icon-btn"
                aria-label={words.label.work.exportTask}
                title={words.hint.work.exportTask}
                disabled={unavailable || running}
                onClick={() => void act(() => workspace.send('/export'))}
                data-test="export"
              >
                <FileOutput size={16} />
              </button>
              <button type="button" className="btn btn-quiet" aria-pressed={inspector === 'changes'} onClick={() => showInspector('changes')} data-test="show-changes">
                <FileDiff size={15} aria-hidden="true" />{words.label.changes}
                {changes > 0 && <span className="count">{changes}</span>}
              </button>
              <button
                type="button"
                className="icon-btn"
                aria-pressed={inspector === 'details'}
                aria-label={words.label.details}
                title={words.label.details}
                onClick={() => showInspector('details')}
                data-test="show-details"
              >
                <SlidersHorizontal size={16} />
              </button>
            </div>}
          </header>

          {workspace.closed !== null && <div className="banner" data-tone="bad" role="alert" data-test="banner-closed">
            <div className="banner-words">
              <p data-test="closed-what">{goneWords(words, workspace.hello !== null)}</p>
              {/* Why is most often in what it wrote last, so that is not put away. */}
              {workspace.lastWords.length > 0 && <>
                <div className="overline last-words-title">{words.label.lastWords}</div>
                <pre className="block last-words" tabIndex={0} data-test="last-words">{workspace.lastWords.join('\n')}</pre>
              </>}
              {workspace.closed && <details className="aside">
                <summary><ChevronRight size={13} aria-hidden="true" />{words.label.details}</summary>
                <p className="tool-code mono">{workspace.closed}</p>
              </details>}
            </div>
            <div className="banner-actions">
              {window.columbina && <button type="button" className="btn btn-quiet" onClick={workspace.showLog} data-test="show-log">
                <FileText size={14} aria-hidden="true" />{words.label.showLog}
              </button>}
              <button type="button" ref={restartButton} className="btn" disabled={workspace.loading} onClick={() => void workspace.reconnect()} data-test="restart">
                {words.label.restart}
              </button>
            </div>
          </div>}
          {stopped && workspace.closed === null && <div className="banner" data-tone="bad" role="alert" data-test="banner-stopped">
            <div className="banner-words">
              <p>{words.hint.taskStopped}</p>
              {status?.detail && <details className="aside">
                <summary><ChevronRight size={13} aria-hidden="true" />{words.label.details}</summary>
                <p className="tool-code mono">{status.detail}</p>
              </details>}
            </div>
            <button type="button" ref={restartButton} className="btn" disabled={workspace.loading} onClick={() => void workspace.reconnect()} data-test="restart">
              {words.label.restart}
            </button>
          </div>}
          {/* What failed because the service is gone is said by the line above. */}
          {workspace.error && workspace.closed === null && <div className="banner" data-tone="warn" role="alert" data-test="banner-error">
            <div className="banner-words">
              <p>{words.hint.requestFailed}</p>
              <p className="caption">{workspace.error}</p>
            </div>
            <button type="button" className="icon-btn" onClick={workspace.clearError} aria-label={words.label.close} title={words.label.close}>
              <X size={15} />
            </button>
          </div>}

          {/* The field keeps its place among these, so that it keeps the keyboard when the page changes. */}
          <div className="stage" data-empty={bare ? '' : undefined}>
            {view === 'workflows'
              ? <WorkflowsView state={workspace.runs} detail={workspace.runDetail} questions={workspace.runQuestions}
                  tasks={runTasks} onOpen={openRun}
                  onStop={id => void workspace.stopRun(id).catch(workspace.fail)}
                  onPause={id => void workspace.pauseRun(id).catch(workspace.fail)}
                  onContinue={(id, caps) => void workspace.continueRun(id, caps).catch(workspace.fail)}
                  onResume={id => void workspace.resumeRun(id).catch(workspace.fail)}
                  onSkip={(id, key) => void workspace.skipAgent(id, key).catch(workspace.fail)}
                  onSteer={(id, key, text) => void workspace.steerAgent(id, key, text).catch(workspace.fail)}
                  onReprompt={(id, key, prompt) => void workspace.repromptAgent(id, key, prompt).catch(workspace.fail)}
                  onResumeAll={id => void workspace.resumeRun(id, true).catch(workspace.fail)}
                  agentEvents={workspace.agentEvents} locale={shownLanguage(language)}
                  onAnswer={workspace.answerRunQuestion}
                  saved={workspace.savedWorkflows}
                  onSave={(id, name, home, replace) => workspace.saveRun(id, name, home, replace)
                    .then(() => true, (problem: unknown) => { workspace.fail(problem); return false; })}
                  onRunSaved={name => { showView('conversation'); void workspace.runSaved(name).catch(workspace.fail); }} />
              : starting
              ? <Starting workspace={workspace} />
              : gone ? null
                : bare
                  ? <StartHead
                      workspace={workspace}
                      github={github}
                      onOpenProject={openProject}
                      onOpenRecent={openRecent}
                      onOpenChat={openChat}
                      onPermissions={() => setSettings('permissions')}
                      onSetUp={service => void workspace.setUpService(service, shownLanguage(language))}
                      onOpenPage={openPage}
                      firstButton={firstButton}
                    />
                  : view === 'trace'
                    ? <TraceView workspace={workspace} locale={shownLanguage(language)} />
                    : <Conversation workspace={workspace} onLink={setLink} onAction={onAction} onOpenRun={openRun} onEditFrom={workspace.hasProject ? editFrom : undefined} />}
            <div className="dock" hidden={!workspace.hasProject || starting || gone}>
              {/* A card of its own for every question, so that nothing of one question is left for the next. */}
              {workspace.approval && <ApprovalCard
                key={`${typeof workspace.approval.requestId}:${workspace.approval.requestId}`}
                approval={workspace.approval}
                cancelling={workspace.cancelling}
                onAnswer={(outcome, remember) => {
                  workspace.answer(workspace.approval!.requestId, outcome, remember);
                  if (outcome === 'rejected') setDeclined(true);
                }}
                onStop={() => void workspace.cancel()}
              />}
              <Composer
                workspace={workspace}
                draft={draft}
                onDraft={write}
                onSend={sendDraft}
                field={field}
                returned={returned}
                declined={declined}
                commandsAsked={commandsAsked}
                models={models}
                onChooseModel={model => void chooseModel(model)}
                onSwitchService={(service, model) => void switchService(service, model)}
                onChooseEffort={effort => void chooseEffort(effort)}
                onModelSettings={() => setSettings('model')}
                attachments={attached}
                refused={refused}
                onAttach={canAttach ? () => void chooseAttachments() : undefined}
                onDropFiles={canAttach ? files => void dropAttachments(files) : undefined}
                onPastePictures={canAttach ? files => void pasteAttachments(files) : undefined}
                onRemoveAttachment={removeAttachment}
                edited={edited}
              />
            </div>
            {view !== 'workflows' && bare && !starting && !gone && workspace.hasProject && <>
              <Recent workspace={workspace} onOpenTask={openTask} />
              <StartSkills
                workspace={workspace}
                onUse={(name) => {
                  // The command that hands the skill over, with the field ready for the task to do by it.
                  write(skillLine(name));
                  field.current?.focus();
                }}
              />
            </>}
          </div>

          <StatusLine
            workspace={workspace}
            locale={shownLanguage(language)}
            onPermissions={() => setSettings('permissions')}
            onDetails={() => setInspector('details')}
            onPlan={() => void act(() => workspace.send('/plan off', true))}
          />
        </main>

        {inspector && <Inspector
          workspace={workspace}
          tab={inspector}
          onTab={setInspector}
          onClose={() => setInspector(null)}
          locale={shownLanguage(language)}
        />}
      </div>

      {settings && <Settings
        workspace={workspace}
        part={settings}
        theme={theme}
        onTheme={setTheme}
        themeLibrary={themeLibrary}
        onThemePreview={setThemePreview}
        size={size}
        onSize={setSize}
        language={language}
        onLanguage={setLanguage}
        shownLanguage={shownLanguage(language)}
        reasoning={reasoning}
        onReasoning={setReasoning}
        playOpening={playOpening}
        onPlayOpening={setPlayOpening}
        tellMe={tellMe}
        onTellMe={setTellMe}
        onPlayNow={() => { setSettings(null); setShowOpening(true); }}
        music={music}
        github={github}
        models={models}
        updates={updates}
        checkingUpdates={checkingUpdates}
        onCheckingUpdates={setCheckingUpdates}
        skipped={skipped}
        onSkip={skip}
        onOpen={openPage}
        onChooseModel={model => void chooseModel(model)}
        onSwitchService={(service, model) => void switchService(service, model)}
        onChooseEffort={effort => void chooseEffort(effort)}
        // What is changed here shows here: the answer of the command is not written into the conversation.
        onCommand={line => void send(line, true)}
        notKept={notKept}
        videoTools={videoTools.tools === null ? undefined : { ...videoTools.tools, onChoose: on => void chooseVideoTools(on) }}
        onOpenScheduled={openScheduled}
        onClose={() => { setSettings(null); setNotKept(null); }}
      />}

      {/* The terms of the DirectX Shader Compiler that the engine brings, asked once nothing was chosen, after the opening. */}
      {!showOpening && <DxcPrompt onLink={setLink} />}

      {pendingPermission && <Sheet
        title={pendingPermission.preset === 'full-access' ? words.label.confirmFullAccess : words.label.confirmWrite}
        onClose={() => setPendingPermission(null)}
        foot={<>
          <button type="button" className="btn" data-first onClick={() => setPendingPermission(null)}>{words.label.cancel}</button>
          <button
            type="button"
            className={pendingPermission.preset === 'full-access' ? 'btn btn-bad' : 'btn btn-main'}
            onClick={() => void confirmPermission()}
            data-test="confirm-permission"
          >
            {pendingPermission.preset === 'full-access' ? words.label.allowFullAccess : words.label.allowWrite}
          </button>
        </>}
      >
        <p>{pendingPermission.preset === 'full-access' ? words.hint.confirmFullAccess : words.hint.confirmWrite}</p>
        {workspace.hello && <p className="caption mono">{workspace.hello.cwd}</p>}
      </Sheet>}

      {workspace.askingToClose && <CloseRuns
        runs={Object.values(workspace.runs.runs)} reason={workspace.askingToClose}
        onCancel={workspace.cancelClosing} onStopAndContinue={() => void workspace.stopAndContinue()}
      />}

      {pendingLeave && <Sheet
        title={words.label.confirmLeave}
        onClose={() => setPendingLeave(null)}
        foot={<>
          <button type="button" className="btn" data-first onClick={() => setPendingLeave(null)}>{words.label.stay}</button>
          <button
            type="button"
            className="btn btn-bad"
            onClick={() => { const go = pendingLeave; setPendingLeave(null); go(); }}
            data-test="confirm-leave"
          >
            {words.label.stopAndLeave}
          </button>
        </>}
      >
        <p>{words.hint.confirmLeave}</p>
      </Sheet>}

      {link && <Sheet
        title={words.label.openLinkTitle}
        onClose={() => setLink(null)}
        foot={<>
          <button type="button" className="btn" data-first onClick={() => setLink(null)}>{words.label.cancel}</button>
          <button
            type="button"
            className="btn btn-main"
            // Only an address of the web is handed on. The shell checks the same.
            disabled={!/^https?:\/\//i.test(link)}
            onClick={() => {
              const address = link;
              setLink(null);
              if (window.columbina) void window.columbina.openExternal(address).catch(workspace.fail);
              else window.open(address, '_blank', 'noopener,noreferrer');
            }}
          >
            {words.label.openLink}
          </button>
        </>}
      >
        <p>{words.hint.openLink}</p>
        <pre className="block" tabIndex={0}>{link}</pre>
      </Sheet>}
    </div>
  </WorkflowsAvailable.Provider></Words.Provider>;
}
