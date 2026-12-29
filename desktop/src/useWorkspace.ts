import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { skillsOf } from './app/tell';
import type {
  ApprovalRequest, ApprovalWithdrawn, Hello, RpcId, RpcMessage, SavedWorkflow, ScheduleDone, SessionEvent, SessionStatus, SessionSummary,
  SkillSummary, StreamNotification, WorkflowAgentEvents, WorkflowDetail, WorkflowDone, WorkflowRun, WorkflowUpdate,
} from './protocol';
import { NOT_QUEUED } from './protocol';
import { createProjector, emptyPreview, emptyProjection, projectEvents, reduceChunk } from './state';
import { createElectronTransport, RpcClient, RpcError } from './transport';
import { HISTORY_PAGE } from './app/tell';
import { listedOf, type Listed } from './key/form';
import { createMockTransport } from './mock';
import { isCommand } from './uiActions';
import { emptyRuns, isLive, withDone, withListed, withUpdate, type PendingRunQuestion, type RunsState } from './app/workflows/runs';

export interface PendingApproval extends ApprovalRequest { requestId: string | number }
export interface WorkflowNotice { id: number; runId: string; name: string; status: WorkflowRun['status'] }
/**
 * What a command answered. The log does not hold it, so it is gone when the task is opened
 * again. `after` is the number of the last event that the log had when the answer came, and
 * -1 where it had none: that is where the answer stands in the conversation.
 */
export type CommandResult =
  | { kind: 'export'; path: string }
  | { kind: 'restore'; turn: number; changed: boolean }
  | { kind: 'undo' }
  | { kind: 'compact'; changed: boolean; before: number; after: number; error: string | null; dropped: number };
export interface CommandOutput { id: number; line: string; text: string; after: number; result?: CommandResult }

export interface VideoProgress {
  job: string;
  state: string;
  frame: number;
  frames: number;
  stage?: string | null;
}

export function useWorkspace() {
  const [videoProgress, setVideoProgress] = useState<Record<string, VideoProgress>>({});
  const [hello, setHello] = useState<Hello | null>(null);
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [listedSessions, setSessions] = useState<SessionSummary[]>([]);
  const [events, setEvents] = useState<SessionEvent[]>([]);
  const [liveProjection, setLiveProjection] = useState(emptyProjection);
  const projector = useRef<ReturnType<typeof createProjector> | null>(null);
  const latestSeq = useRef(-1);
  const [status, setStatus] = useState<SessionStatus | null>(null);
  const [preview, setPreview] = useState(emptyPreview);
  const [approval, setApproval] = useState<PendingApproval | null>(null);
  const approvalNow = useRef<PendingApproval | null>(null);
  const [runs, setRuns] = useState<RunsState>(emptyRuns);
  const [runQuestions, setRunQuestions] = useState<PendingRunQuestion[]>([]);
  const [pendingRun, setPendingRun] = useState<string | null>(null);
  const [runDetail, setRunDetail] = useState<WorkflowDetail | null>(null);
  const [invalidWorkflows, setInvalidWorkflows] = useState<{ file: string; reason: string }[]>([]);
  const [savedWorkflows, setSavedWorkflows] = useState<SavedWorkflow[]>([]);
  const [runNotices, setRunNotices] = useState<WorkflowNotice[]>([]);
  const noticeNumber = useRef(0);
  const doneNoticed = useRef(new Set<string>());
  const [askingToClose, setAskingToClose] = useState<'close' | 'project' | 'chat' | 'restart' | null>(null);
  const runState = useRef(emptyRuns);
  const questions = useRef<PendingRunQuestion[]>([]);
  const workflows = useRef(false);
  const runsKnown = useRef(false);
  const initialRuns = useRef<Promise<void> | null>(null);
  const runRevision = useRef(0);
  const runChanged = useRef(new Map<string, number>());
  const listAsked = useRef(0);
  const detailAsked = useRef(0);
  const confirmedClose = useRef(false);
  const closingRuns = useRef(false);
  const [stoppingRuns, setStoppingRuns] = useState(false);
  const pendingNavigation = useRef<(() => Promise<void>) | null>(null);
  const [outputs, setOutputs] = useState<CommandOutput[]>([]);
  const [connected, setConnected] = useState(false);
  const [loading, setLoading] = useState(!window.clavilux);
  const [hasProject, setHasProject] = useState(!window.clavilux);
  const [sending, setSending] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [errorCode, setErrorCode] = useState<number | null>(null);
  // Why the connection to the service ended, as the shell said it. Null while it holds.
  const [closed, setClosed] = useState<string | null>(null);
  // How many events the log of the task held when it was opened. What came before is history.
  const [openedAt, setOpenedAt] = useState(0);
  // The folder of the project, from the moment it is chosen.
  const [folder, setFolder] = useState<string | null>(null);
  // Whether what is open is a conversation that belongs to no project, in a folder that the shell names.
  const [chat, setChat] = useState(false);
  const inChat = useRef(false);
  // The folders that were chosen at earlier times, as the shell keeps them.
  const [recent, setRecent] = useState<{ path: string; name: string }[]>([]);
  // The services of the model and where the key of each comes from, as the program of the
  // service tells of them. Null where the application does not run that program, or before it answered.
  const [services, setServices] = useState<Listed | null>(null);
  // Whether the program is being asked for the services. It is asked as soon as the page is
  // there, also before any project is open: the first page tells whether a service is set up.
  const [checkingServices, setCheckingServices] = useState(false);
  // The asks for the services, by number. Only the answer to the last one counts.
  const servicesAsked = useRef(0);
  // The skills of the task that is open, as the service process lists them.
  const [skills, setSkills] = useState<SkillSummary[]>([]);
  // The last lines that the service wrote for errors, asked for when its connection ends.
  const [lastWords, setLastWords] = useState<string[]>([]);
  // How far the log of a long task is read. Null for a log of one page, and when none is read.
  const [reading, setReading] = useState<{ read: number; of: number } | null>(null);
  const [mode, setMode] = useState<'mock' | 'service'>('mock');
  // The task that runs at set times that ran last, and when that was told.
  const [scheduled, setScheduled] = useState<(ScheduleDone & { told: number }) | null>(null);
  const client = useRef<RpcClient | null>(null);
  const active = useRef<string | null>(null);
  const generation = useRef(0);
  const eventStore = useRef(new Map<number, SessionEvent>());
  const buffered = useRef(new Map<string, SessionEvent[]>());
  const statuses = useRef(new Map<string, SessionStatus>());
  const approvalBuffer = useRef(new Map<string, PendingApproval>());
  const connectionCleanup = useRef<() => void>(() => {});
  const retrySession = useRef<string | undefined>(undefined);
  const streamKey = useRef('');
  const pendingPreview = useRef(emptyPreview());
  const frame = useRef<number | null>(null);
  const clearPreview = useCallback(() => {
    if (frame.current !== null) cancelAnimationFrame(frame.current);
    frame.current = null;
    streamKey.current = '';
    pendingPreview.current = emptyPreview();
    setPreview(pendingPreview.current);
  }, []);
  const opening = useRef(false);
  // Whether the task that is being opened has answered, and its log is being read.
  const paging = useRef(false);
  const connecting = useRef(false);
  // The starts that were asked for, by number. One that is given up is no longer the last.
  const attempts = useRef(0);
  const choosingDirectory = useRef(false);
  const selectedDirectory = useRef<string | null>(null);

  const fail = useCallback((problem: unknown) => {
    setErrorCode(problem instanceof RpcError ? problem.code : null);
    const message = problem instanceof Error ? problem.message : String(problem);
    setError(message.replace(/^Error invoking remote method ['"][^'"]+['"]:\s*(?:Error:\s*)?/, ''));
  }, []);
  const changeApproval = useCallback((next: PendingApproval | null) => {
    approvalNow.current = next;
    setApproval(next);
  }, []);
  const changeRuns = useCallback((next: RunsState) => {
    runState.current = next;
    setRuns(next);
  }, []);
  const changeQuestions = useCallback((next: PendingRunQuestion[]) => {
    questions.current = next;
    setRunQuestions(next);
  }, []);
  const consumeRunNotices = useCallback((through: number) => {
    setRunNotices(current => current.filter(notice => notice.id > through));
  }, []);
  const noticeRun = useCallback((runId: string, name: string, status: WorkflowRun['status']) => {
    const notice = { id: ++noticeNumber.current, runId, name, status };
    setRunNotices(current => [...current, notice]);
  }, []);
  const listRuns = useCallback(async () => {
    const rpc = client.current;
    if (!rpc || !workflows.current) return;
    const asked = ++listAsked.current;
    const revision = runRevision.current;
    let result: { runs: WorkflowRun[] };
    try { result = await rpc.request<{ runs: WorkflowRun[] }>('workflow/list', { archived: true }); }
    catch (problem) {
      if (client.current === rpc && asked === listAsked.current) throw problem;
      return;
    }
    if (client.current !== rpc || asked !== listAsked.current) return;
    let next = withListed(runState.current, result.runs);
    // An update arriving during the list request is newer than its answer.
    for (const id of runState.current.order) {
      if ((runChanged.current.get(id) ?? 0) > revision) {
        next = withUpdate(next, { run: runState.current.runs[id], agents: runState.current.rows[id] });
      }
    }
    changeRuns(next);
    runsKnown.current = true;
  }, [changeRuns]);
  const archiveRun = useCallback(async (id: string, archived: boolean) => {
    const rpc = client.current;
    if (!rpc || !workflows.current) return;
    await rpc.request('workflow/archive', { run_id: id, archived });
    if (client.current !== rpc) return;
    if (archived) setRunDetail(current => current?.run.run_id === id ? null : current);
    await listRuns();
  }, [listRuns]);
  const getRun = useCallback(async (id: string) => {
    const rpc = client.current;
    if (!rpc || !workflows.current) return;
    const asked = ++detailAsked.current;
    setPendingRun(id);
    const before = runState.current;
    // Refreshing the same run keeps its script/log disclosure state mounted.
    setRunDetail(current => current?.run.run_id === id ? current : null);
    let detail: WorkflowDetail;
    try { detail = await rpc.request<WorkflowDetail>('workflow/get', { run_id: id }); }
    catch (problem) {
      if (client.current === rpc && asked === detailAsked.current) { setPendingRun(null); throw problem; }
      return;
    }
    if (client.current !== rpc || asked !== detailAsked.current) return;
    const current = runState.current;
    // A fresh detail replaces old watched rows; updates received since this request win.
    changeRuns(withUpdate(current, {
      run: current.runs[id] && current.runs[id] !== before.runs[id] ? current.runs[id] : detail.run,
      agents: current.rows[id] === before.rows[id] ? detail.agents : undefined,
    }));
    runChanged.current.set(id, ++runRevision.current);
    setRunDetail(detail);
    setPendingRun(null);
  }, [changeRuns]);
  const watchRuns = useCallback(async (ids: string[]) => {
    const rpc = client.current;
    if (!rpc || !workflows.current) return;
    try { await rpc.request('workflow/watch', { run_ids: ids }); }
    catch (problem) { if (client.current === rpc) throw problem; }
  }, []);
  const runAction = useCallback(async (method: string, id: string, extra: Record<string, unknown> = {}) => {
    const rpc = client.current;
    if (!rpc || !workflows.current) return;
    try { await rpc.request(method, { run_id: id, ...extra }); }
    catch (problem) { if (client.current === rpc) throw problem; }
  }, []);
  const stopRun = useCallback((id: string) => runAction('workflow/stop', id), [runAction]);
  const pauseRun = useCallback((id: string) => runAction('workflow/pause', id), [runAction]);
  const continueRun = useCallback((id: string, caps?: Record<string, number>, options?: {
    fallback_tokens?: number; acknowledge_unknown?: boolean;
  }) => runAction('workflow/continue', id, { ...(caps && { caps }), ...options }), [runAction]);
  const skipAgent = useCallback((id: string, key: string) => runAction('workflow/skip', id, { key }), [runAction]);
  /** Tell a running agent something; it reads the words at its next step. */
  const steerAgent = useCallback((id: string, key: string, text: string) =>
    runAction('workflow/steer', id, { key, text }), [runAction]);
  /** Give a queued agent another prompt before it begins; its result keeps the call's key. */
  const repromptAgent = useCallback((id: string, key: string, prompt: string) =>
    runAction('workflow/reprompt', id, { key, prompt }), [runAction]);
  /** Read a page of the events of one agent of a run, for showing only. */
  const agentEvents = useCallback(async (id: string, key: string, from: number): Promise<WorkflowAgentEvents | null> => {
    const rpc = client.current;
    if (!rpc || !workflows.current) return null;
    try { return await rpc.request<WorkflowAgentEvents>('workflow/agent_events', { run_id: id, key, from }); }
    catch (problem) { if (client.current === rpc) throw problem; return null; }
  }, []);
  /** Take up an ended run; with reuseAll, every finished call that comes again is reused. */
  const resumeRun = useCallback(async (id: string, reuseAll = false) => {
    const rpc = client.current;
    if (!rpc || !workflows.current) return;
    let resumed: { run_id: string };
    try { resumed = await rpc.request<{ run_id: string }>('workflow/resume', { run_id: id, ...(reuseAll ? { reuse: 'all' } : {}) }); }
    catch (problem) { if (client.current === rpc) throw problem; return; }
    if (client.current !== rpc) return;
    await listRuns();
    if (client.current !== rpc) return;
    await getRun(resumed.run_id);
  }, [getRun, listRuns]);
  const answerRunQuestion = useCallback((requestId: RpcId, outcome: 'allowed-once' | 'rejected', forRun: boolean) => {
    const question = questions.current.find(one => one.requestId === requestId);
    if (!question || !client.current) return;
    client.current.respond(requestId, { outcome, ...(outcome === 'allowed-once' && forRun && question.run_standing != null ? { remember: 'run' } : {}) });
    changeQuestions(questions.current.filter(one => one.requestId !== requestId));
  }, [changeQuestions]);
  const unsent = useRef(false);
  const activeSchedules = useRef(new Map<string, string>());
  const [scheduleCount, setScheduleCount] = useState(0);
  const aiJobs = useRef(new Map<string, string>());
  const exportsNow = useRef(new Map<string, string>());
  const saveFailed = useRef(false);
  const [leavingWork, setLeavingWork] = useState<{
    agent: boolean; jobs: string[]; exports: string[]; unsent: boolean; schedules: string[]; saveFailed: boolean;
  } | null>(null);
  useEffect(() => window.clavilux?.engine?.onEvent?.(event => {
    if (event.kind === 'exited' || event.kind === 'opened') {
      exportsNow.current.clear();
      aiJobs.current.clear();
      saveFailed.current = false;
    } else if (event.kind === 'notification') {
      const data = event.params as { job?: string; state?: string; path?: string; running?: boolean; kind?: string };
      if (data.job && /^(photo|video)\.job\.(progress|finished)$/.test(event.method)) {
        if (event.method.endsWith('.finished')) aiJobs.current.delete(data.job);
        else aiJobs.current.set(data.job, data.kind ?? data.job);
      }
      if (event.method === 'engine.error' && data.kind === 'save') saveFailed.current = true;
      if (event.method === 'engine.saved') saveFailed.current = false;
      if (event.method === 'render.progress' && data.job) {
        if (data.state === 'running') exportsNow.current.set(data.job, data.path ?? data.job);
        else exportsNow.current.delete(data.job);
      }
      if (event.method === 'render.queue.progress' && data.state === 'running') {
        exportsNow.current.set('queue', data.path ?? data.job ?? '');
      }
      if (event.method === 'render.queue.changed') {
        if (data.running) exportsNow.current.set('queue', '');
        else exportsNow.current.delete('queue');
      }
    }
  }), []);
  const sendingNow = useRef(false);
  sendingNow.current = sending;
  const workAtRisk = useCallback((reason: 'close' | 'project' | 'chat' | 'restart') => {
    const agent = sendingNow.current || [...statuses.current.values()].some(state => state.status === 'running');
    const schedules = [...activeSchedules.current.values()];
    const jobs = reason === 'chat' ? [] : [...aiJobs.current.values()];
    const exports = reason === 'chat' ? [] : [...exportsNow.current.values()];
    const failed = reason !== 'chat' && saveFailed.current;
    const draft = reason === 'close' && unsent.current;
    return agent || jobs.length || exports.length || draft || schedules.length || failed
      ? { agent, jobs, exports, unsent: draft, schedules, saveFailed: failed } : null;
  }, []);
  const localRuns = useCallback(() => Object.values(runState.current.runs).filter(run => run.here && isLive(run)), []);
  const navigate = useCallback(async (reason: 'close' | 'project' | 'chat' | 'restart', go: () => Promise<void>) => {
    if (pendingNavigation.current || closingRuns.current) return;
    const rpc = client.current;
    pendingNavigation.current = go;
    try {
      // Unknown is not empty: initialization and its first list may still be in flight.
      if (initialRuns.current) await initialRuns.current;
      if (pendingNavigation.current !== go || client.current !== rpc) return;
      if (workflows.current && !runsKnown.current) await listRuns();
      if (pendingNavigation.current !== go || client.current !== rpc) return;
      const other = workAtRisk(reason);
      if (localRuns().length || other) {
        setLeavingWork(other);
        setAskingToClose(reason);
        return;
      }
      pendingNavigation.current = null;
    } catch (problem) {
      if (pendingNavigation.current === go) {
        pendingNavigation.current = null;
        fail(problem);
      }
      return;
    }
    await go();
  }, [fail, listRuns, localRuns, workAtRisk]);
  const cancelClosing = useCallback(() => {
    pendingNavigation.current = null;
    setAskingToClose(null);
    setLeavingWork(null);
  }, []);
  const stopAndContinue = useCallback(async () => {
    const go = pendingNavigation.current;
    if (!go || closingRuns.current) return;
    closingRuns.current = true;
    setStoppingRuns(true);
    const rpc = client.current;
    try {
      // A stop answers after cleanup. Include runs started while earlier stops were awaited.
      const stopped = new Set<string>();
      for (;;) {
        const remaining = localRuns().filter(run => !stopped.has(run.run_id));
        if (!remaining.length) break;
        const results = await Promise.allSettled(remaining.map(async run => {
          await stopRun(run.run_id);
          stopped.add(run.run_id);
        }));
        if (pendingNavigation.current !== go || client.current !== rpc) return;
        const failed = results.find(result => result.status === 'rejected');
        if (failed?.status === 'rejected') throw failed.reason;
      }
      if (pendingNavigation.current !== go) return;
      pendingNavigation.current = null;
      setAskingToClose(null);
      setLeavingWork(null);
      await go();
    } catch (problem) {
      fail(problem);
    } finally {
      closingRuns.current = false;
      setStoppingRuns(false);
    }
  }, [fail, localRuns, stopRun]);
  const publish = useCallback((batch: SessionEvent[]) => {
    if (batch.length === 0) return;
    const store = eventStore.current;
    let replay = store.size === 0 || projector.current === null;
    let last = store.size === 0 ? -1 : latestSeq.current;
    for (const event of batch) {
      if (event.seq <= last) replay = true;
      last = Math.max(last, event.seq);
      store.set(event.seq, event);
    }
    latestSeq.current = last;
    if (replay || !projector.current) {
      // A history page can overlap live events, or replace an earlier sequence.
      const ordered = Array.from(store.values()).sort((a, b) => a.seq - b.seq);
      projector.current = createProjector();
      setLiveProjection(projector.current(ordered));
      setEvents(ordered);
    } else {
      const added = batch.slice();
      setLiveProjection(projector.current(added));
      setEvents(previous => previous.concat(added));
    }
  }, []);

  // Whether the tasks that were put away are listed too, as the user chose at the foot of the list.
  const [archivedShown, setArchivedShown] = useState(false);
  const sessions = useMemo(() => archivedShown ? listedSessions : listedSessions.filter(
    session => !session.archived || session.id === sessionId), [archivedShown, listedSessions, sessionId]);
  const listing = useRef(0);
  const refreshSessions = useCallback(async () => {
    const rpc = client.current;
    if (!rpc) return;
    const request = ++listing.current;
    const result = await rpc.request<{ sessions: SessionSummary[] }>('session/list', { all: true });
    if (request === listing.current && rpc === client.current) setSessions(result.sessions);
  }, []);
  /** List the tasks that were put away as well, or no longer. */
  const showArchived = useCallback(async (shown: boolean) => {
    setArchivedShown(shown);
    await refreshSessions();
  }, [refreshSessions]);
  /**
   * Change a stored task. The list is read again afterwards, also where the service refused: it
   * says how the tasks stand. What the service refused with is thrown, in its own words.
   */
  const changeSession = useCallback(async (method: string, params: Record<string, unknown>) => {
    const rpc = client.current;
    if (!rpc) return;
    try {
      await rpc.request(method, params);
    } finally {
      if (client.current === rpc) await refreshSessions().catch(() => {});
    }
  }, [refreshSessions]);
  /** Give a task a name. An empty one takes the name away: the task is called by what it began with again. */
  const renameSession = useCallback((id: string, title: string) =>
    changeSession('session/rename', { session_id: id, title: title.trim() === '' ? null : title.trim() }), [changeSession]);
  const pinSession = useCallback((id: string, pinned: boolean) =>
    changeSession('session/pin', { session_id: id, pinned }), [changeSession]);
  const archiveSession = useCallback((id: string, archived: boolean) =>
    changeSession('session/archive', { session_id: id, archived }), [changeSession]);
  /** Delete a stored task and the tasks of its agents, for good. The service refuses one that is open. */
  const deleteSession = useCallback((id: string) => changeSession('session/delete', { session_id: id }), [changeSession]);

  const refreshSkills = useCallback(async () => {
    const rpc = client.current;
    const asked = active.current;
    if (!rpc || asked === null) return;
    let found: SkillSummary[] = [];
    try {
      found = skillsOf(await rpc.request('session/skills'));
    } catch {
      // A service process of an earlier day does not know the request. There are no skills to name then.
    }
    // The answer is of the task that was open when it was asked for.
    if (active.current === asked) setSkills(found);
  }, []);

  const openSession = useCallback(async (id?: string) => {
    const rpc = client.current;
    // While the log of a task is being read, another task may be opened in its place.
    if (!rpc || (opening.current && !paging.current)) return;
    setRunNotices([]);
    doneNoticed.current.clear();
    opening.current = true;
    paging.current = false;
    const version = ++generation.current;
    // What comes for the other task before it is the one shown is kept until then.
    buffered.current.clear();
    approvalBuffer.current.clear();
    setLoading(true);
    setReading(null);
    if (active.current) setError(null);
    try {
      const opened = await rpc.request<{ session_id: string; events: number }>('session/open', id ? { session_id: id } : {});
      if (version !== generation.current) return;
      // Only now is the task that was shown left behind. Had the other one not opened, this one
      // would still be here, with whatever runs in it: the service keeps it then.
      if (active.current && active.current !== opened.session_id) statuses.current.delete(active.current);
      active.current = opened.session_id;
      retrySession.current = opened.session_id;
      eventStore.current.clear();
      setEvents([]);
      setLiveProjection(emptyProjection());
      clearPreview();
      streamKey.current = '';
      setOutputs([]);
      setCancelling(false);
      setOpenedAt(opened.events);
      setSkills([]);
      setSessionId(opened.session_id);
      setStatus(statuses.current.get(opened.session_id) ?? null);
      changeApproval(approvalBuffer.current.get(opened.session_id) ?? null);
      publish(buffered.current.get(opened.session_id) ?? []);
      paging.current = true;
      // A log of more than one page takes long enough to be told of.
      const long = opened.events > HISTORY_PAGE;
      if (long) setReading({ read: 0, of: opened.events });
      let from = 0;
      const history: SessionEvent[] = [];
      while (from < opened.events) {
        const page = await rpc.request<{ events: SessionEvent[]; next: number | null }>('session/events', { from, limit: Math.min(HISTORY_PAGE, opened.events - from) });
        if (version !== generation.current) return;
        for (const event of page.events) if (event.seq < opened.events) history.push(event);
        const next = page.next ?? opened.events;
        if (next <= from) throw new Error('The service did not advance the history page. Reconnect to try again.');
        from = next;
        if (long) setReading({ read: Math.min(from, opened.events), of: opened.events });
      }
      publish(history);
      await refreshSessions();
      await refreshSkills();
    } catch (problem) {
      if (version === generation.current) {
        fail(problem);
        if (!active.current) {
          setClosed(problem instanceof Error ? problem.message : String(problem));
          setConnected(false);
          await refreshSessions().catch(fail);
        }
      }
    } finally {
      // Only the opening that is still wanted puts things back. One that another overtook is
      // over without a word, and the other has the say.
      if (version === generation.current) {
        opening.current = false;
        paging.current = false;
        setLoading(false);
        setReading(null);
      }
    }
  }, [changeApproval, fail, publish, refreshSessions, refreshSkills]);

  const refreshRecent = useCallback(async () => {
    try {
      setRecent(await window.clavilux?.recentProjects() ?? []);
    } catch {
      // Without the list, a folder can still be chosen in the dialog.
    }
  }, []);

  const refreshServices = useCallback(async (): Promise<Listed | null> => {
    const number = ++servicesAsked.current;
    setCheckingServices(true);
    try {
      const listed = listedOf(await window.clavilux?.services());
      if (number === servicesAsked.current) setServices(listed);
      return listed;
    } catch (problem) {
      if (number === servicesAsked.current) {
        setServices(null);
        fail(problem);
      }
      return null;
    } finally {
      if (number === servicesAsked.current) setCheckingServices(false);
    }
  }, [fail]);
  const connect = useCallback(async (cwd?: string, resumeId?: string) => {
    if (connecting.current || (window.clavilux && !cwd && !inChat.current)) return;
    connecting.current = true;
    retrySession.current = resumeId;
    const attempt = ++attempts.current;
    // A start that was given up goes on to its next wait, and is to change nothing after that.
    const wanted = () => attempt === attempts.current;
    if (cwd) setFolder(cwd);
    connectionCleanup.current();
    client.current?.close();
    client.current = null;
    active.current = null;
    statuses.current.clear();
    activeSchedules.current.clear();
    setScheduled(null);
    setScheduleCount(0);
    setVideoProgress({});
    for (const key of exportsNow.current.keys()) if (key.startsWith('agent:')) exportsNow.current.delete(key);
    ++generation.current;
    // Whatever task was being opened belonged to the service before this one.
    opening.current = false;
    paging.current = false;
    setReading(null);
    setLoading(true);
    setConnected(false);
    setError(null);
    setClosed(null);
    setLastWords([]);
    setHello(null);
    setStatus(null);
    setSessionId(null);
    setSessions([]);
    eventStore.current.clear();
    setEvents([]);
      setLiveProjection(emptyProjection());
    setOutputs([]);
    clearPreview();
    changeApproval(null);
    approvalBuffer.current.clear();
    changeRuns(emptyRuns);
    changeQuestions([]);
    setRunDetail(null);
    setSavedWorkflows([]);
    setInvalidWorkflows([]);
    setRunNotices([]);
    doneNoticed.current.clear();
    workflows.current = false;
    runsKnown.current = false;
    initialRuns.current = null;
    runChanged.current.clear();
    ++listAsked.current;
    ++detailAsked.current;
    setPendingRun(null);
    confirmedClose.current = false;
    try {
      const bridge = window.clavilux;
      if (bridge) {
        await bridge.stop();
        if (!wanted()) return;
        const started = inChat.current ? await bridge.startChat() : await bridge.start({ cwd: cwd! });
        if (!wanted()) return;
        // A conversation in no project is started again as one, wherever its folder is.
        if (!inChat.current) selectedDirectory.current = started.cwd;
        setMode(started.mode);
      } else setMode('mock');
      const transport = bridge ? createElectronTransport(bridge) : createMockTransport({ cwd });
      const rpc = new RpcClient(transport);
      client.current = rpc;
      const unsubscribe = rpc.subscribe((message: RpcMessage) => {
        if (client.current !== rpc) return;
        if (!('method' in message)) return;
        const params = message.params ?? {};
        const id = String(params.session_id ?? '');
        if (message.method === 'session.status') {
          const next = params as unknown as SessionStatus;
          statuses.current.set(id, next);
          if (active.current === id) {
            setStatus(next);
            if (next.status !== 'running') setCancelling(false);
          }
        } else if (message.method === 'session.event') {
          const event = params.event as SessionEvent;
          if (!event || typeof event.seq !== 'number') return;
          if (active.current === id) {
            publish([event]);
            if (event.type === 'assistant/message' || event.type === 'assistant/attempt' || event.type === 'turn/end') {
              clearPreview();
              streamKey.current = '';
            }
            if (event.type === 'turn/end') { setCancelling(false); void refreshSessions().catch(fail); }
          } else {
            const batch = buffered.current.get(id) ?? [];
            batch.push(event);
            buffered.current.set(id, batch);
          }
          if (event.type === 'approval/decided') {
            const call = event.data.call_id;
            if (approvalBuffer.current.get(id)?.call_id === call) approvalBuffer.current.delete(id);
            if (approvalNow.current?.session_id === id && approvalNow.current.call_id === call) changeApproval(null);
            changeQuestions(questions.current.filter(one => one.session_id !== id || one.call_id !== call));
          }
        } else if (message.method === 'session.stream' && active.current === id) {
          const stream = params as unknown as StreamNotification;
          const key = `${id}:${stream.turn}:${stream.step}`;
          const reset = streamKey.current !== key;
          streamKey.current = key;
          pendingPreview.current = reduceChunk(reset ? emptyPreview() : pendingPreview.current, stream.chunk);
          if (frame.current === null) frame.current = requestAnimationFrame(() => {
            frame.current = null;
            setPreview(pendingPreview.current);
          });
        } else if (message.method === 'video.progress' && typeof params.call_id === 'string') {
          const call = params.call_id;
          const { job, frame, frames, stage, state } = params as unknown as VideoProgress;
          const key = 'agent:' + call;
          if (state === 'running') exportsNow.current.set(key, String(params.project ?? job));
          else exportsNow.current.delete(key);
          setVideoProgress(previous => {
            const next = { ...previous };
            if (state === 'running') next[call] = { job, frame, frames, stage, state };
            else delete next[call];
            return next;
          });
        } else if (message.method === 'service.notice' && typeof params.message === 'string') {
          fail(params.message);
        } else if (message.method === 'schedule.started') {
          activeSchedules.current.set(String(params.id), String(params.name));
          setScheduleCount(activeSchedules.current.size);
        } else if (message.method === 'schedule.done') {
          activeSchedules.current.delete(String(params.id));
          setScheduleCount(activeSchedules.current.size);
          // A task that runs at set times ran in a session of its own, whichever task is open.
          const done = params as unknown as ScheduleDone;
          void refreshSessions().catch(fail);
          if (typeof done.name === 'string' && typeof done.end === 'string') setScheduled({ ...done, told: ++noticeNumber.current });
        } else if (message.method === 'workflow.update') {
          const update = params as unknown as WorkflowUpdate;
          if (update.run.status === 'held' && runState.current.runs[update.run.run_id]?.status !== 'held') {
            noticeRun(update.run.run_id, update.run.name, 'held');
          }
          runChanged.current.set(update.run.run_id, ++runRevision.current);
          changeRuns(withUpdate(runState.current, update));
        } else if (message.method === 'workflow.done') {
          const done = params as unknown as WorkflowDone;
          if (!doneNoticed.current.has(done.run_id)) {
            doneNoticed.current.add(done.run_id);
            noticeRun(done.run_id, done.name, done.status);
          }
          runChanged.current.set(done.run_id, ++runRevision.current);
          changeRuns(withDone(runState.current, done));
          changeQuestions(questions.current.filter(one => one.run_id !== done.run_id));
          void listRuns().catch(fail);
        } else if (message.method === 'approval.withdrawn') {
          const withdrawn = params as unknown as ApprovalWithdrawn;
          changeQuestions(questions.current.filter(one => one.requestId !== withdrawn.request_id));
          for (const [session, question] of approvalBuffer.current) {
            if (question.requestId === withdrawn.request_id) approvalBuffer.current.delete(session);
          }
          if (approvalNow.current?.requestId === withdrawn.request_id) changeApproval(null);
        } else if (message.method === 'approval/ask' && 'id' in message) {
          const pending = { ...params, requestId: message.id } as unknown as PendingApproval;
          if (typeof pending.run_id === 'string') {
            changeQuestions([...questions.current.filter(one => one.requestId !== pending.requestId), { ...pending, run_id: pending.run_id }]);
          } else {
            approvalBuffer.current.set(id, pending);
            if (active.current === id) changeApproval(pending);
          }
        }
      });
      const offClose = transport.onClose?.(reason => {
        if (client.current !== rpc) return;
        // No running service remains to protect, even if its first inventory never arrived.
        runsKnown.current = true;
        initialRuns.current = null;
        setVideoProgress({});
        for (const key of exportsNow.current.keys()) if (key.startsWith('agent:')) exportsNow.current.delete(key);
        setConnected(false);
        setLoading(false);
        changeApproval(null);
        approvalBuffer.current.clear();
        changeQuestions([]);
        let ended = runState.current;
        for (const run of localRuns()) ended = withDone(ended, {
          run_id: run.run_id, session_id: run.session_id, name: run.name, status: 'interrupted', detail: reason || null,
        });
        changeRuns(ended);
        pendingNavigation.current = null;
        setAskingToClose(null);
        clearPreview();
        statuses.current.clear();
        activeSchedules.current.clear();
        // Whatever the service was doing went with it. Its last word was that a turn runs.
        setStatus(current => (current?.status === 'running' ? { ...current, status: 'idle' } : current));
        setCancelling(false);
        setClosed(reason || '');
        // Why it ended is most often in what it wrote last.
        void bridge?.serviceTail().then(setLastWords).catch(() => {});
      });
      const offShutdown = bridge?.onShutdown(() => {
        if (connecting.current && !workflows.current && !workAtRisk('close')) {
          void bridge.stop().catch(fail);
          return;
        }
        if (!confirmedClose.current && (initialRuns.current || (workflows.current && !runsKnown.current)
          || localRuns().length || workAtRisk('close') || closingRuns.current || pendingNavigation.current)) {
          const kept = bridge.keepOpen();
          void kept.catch(fail);
          void navigate('close', async () => {
            await kept;
            if (client.current !== rpc) return;
            confirmedClose.current = true;
            try { await bridge.closeAfterRuns(); }
            catch (problem) { confirmedClose.current = false; throw problem; }
          }).catch(fail);
          return;
        }
        void rpc.request('shutdown').catch(() => {}).finally(() => bridge.stop());
      });
      connectionCleanup.current = () => { unsubscribe(); offClose?.(); offShutdown?.(); };
      const about = await bridge?.about?.().catch(() => null) as { version?: unknown } | null | undefined;
      if (!wanted()) return;
      const version = typeof about?.version === 'string' ? about.version : bridge ? 'unknown' : 'replay';
      const initialized = rpc.request<Hello>('initialize', { protocol: 1, client: { name: 'clavilux-desktop', version } });
      const inventory = initialized.then(async greeting => {
        if (!wanted()) return;
        setHello(greeting);
        workflows.current = greeting.features?.includes('workflows') ?? false;
        setConnected(true);
        if (workflows.current) await listRuns();
        else runsKnown.current = true;
      });
      initialRuns.current = inventory;
      // Opening a conversation need not wait for this project-wide inventory.
      void inventory.catch(problem => { if (client.current === rpc && wanted()) fail(problem); }).finally(() => {
        if (initialRuns.current === inventory) initialRuns.current = null;
      });
      await initialized;
      if (!wanted()) return;
      void refreshRecent();
      void refreshServices();
      await openSession(resumeId);
    } catch (problem) {
      if (wanted()) {
        fail(problem);
        setClosed(problem instanceof Error ? problem.message : String(problem));
        setConnected(false);
        setLoading(false);
      }
    } finally {
      // A start that was given up is put away by whoever gave it up.
      if (wanted()) connecting.current = false;
    }
  }, [changeApproval, changeQuestions, changeRuns, fail, listRuns, localRuns, navigate, noticeRun, openSession, publish, refreshRecent, refreshServices, refreshSessions]);

  /**
   * Give up a start that has not been answered, and go back to where no project is open.
   *
   * The service may be starting, or may have started and say nothing. Either way it is
   * told to stop. The shell takes its orders one after the other, so this one comes after
   * the start that is under way and before any start that is asked for later: no service is
   * left behind, and none that is started next is ended by it.
   */
  const cancelStart = useCallback(async () => {
    const abandon = async () => {
      if (!connecting.current) return;
      ++attempts.current;
      ++generation.current;
      connectionCleanup.current();
      connectionCleanup.current = () => {};
      client.current?.close();
      client.current = null;
      active.current = null;
      opening.current = false;
      paging.current = false;
      selectedDirectory.current = null;
      inChat.current = false;
      setChat(false);
      setLoading(false);
      setConnected(false);
      setReading(null);
      setHello(null);
      setStatus(null);
      setClosed(null);
      setError(null);
      setFolder(null);
      setHasProject(false);
      connecting.current = false;
      try {
        await window.clavilux?.stop();
      } catch (problem) {
        fail(problem);
      }
    };
    // A service that never answers initialize must still be cancellable. Once it has
    // offered workflows, its inventory protects any runs before the start is abandoned.
    if (workflows.current) await navigate('project', abandon);
    else {
      cancelClosing();
      await abandon();
    }
  }, [cancelClosing, fail, navigate]);

  useEffect(() => {
    if (!window.clavilux) void connect();
    // The first page tells of the projects of earlier days, and of whether a service is set up.
    void refreshRecent();
    if (window.clavilux) void refreshServices();
    return () => {
      ++generation.current;
      ++attempts.current;
      pendingNavigation.current = null;
      if (frame.current !== null) cancelAnimationFrame(frame.current);
      connectionCleanup.current();
      const rpc = client.current;
      client.current = null;
      rpc?.close();
    };
  }, [connect, refreshRecent, refreshServices]);

  /**
   * Have a command carried out.
   *
   * Args:
   *   line: The command.
   *   quiet: Whether what it answers is left out of the conversation. A change that the user
   *     made in the settings shows there, and a line of the service about it would stand in
   *     a conversation in which nobody typed a command.
   */
  const command = useCallback(async (line: string, quiet = false) => {
    if (!client.current) return;
    const rpc = client.current;
    const session = active.current;
    const result = await rpc.request<{ text: string; result?: CommandResult }>('session/command', { line });
    if (client.current !== rpc || active.current !== session) return;
    if (!result.text || quiet) return;
    // What the command did is in the log by now: the service tells of it before it answers.
    let after = -1;
    for (const seq of eventStore.current.keys()) if (seq > after) after = seq;
    setOutputs(current => [...current, { id: (current.at(-1)?.id ?? 0) + 1, line, text: result.text, result: result.result, after }]);
  }, []);

  const sent = useCallback(async (give: () => Promise<unknown>) => {
    setSending(true);
    setError(null);
    try {
      await give();
      return true;
    } catch (problem) {
      fail(problem);
      return false;
    } finally {
      setSending(false);
    }
  }, [fail]);

  /**
   * Give the agent something to read: a task while it rests, words for its next step while it
   * works. With `now` the step that runs is cut short, so that the agent reads them at once.
   * Whatever the text looks like, it is never carried out as a command.
   */
  const prompt = useCallback(async (text: string, now = false) => {
    const rpc = client.current;
    if (!rpc || !text.trim()) return false;
    if (status?.status !== 'running') return sent(() => rpc.request('session/prompt', { text }));
    return sent(() => rpc.request('session/steer', now ? { text, now } : { text }));
  }, [sent, status]);

  /**
   * Send a line: a command if it begins with a slash, and input for the agent otherwise.
   * `quiet` keeps what a command answers out of the conversation, see `command`. `now` has a
   * turn that runs read the input at once.
   */
  const send = useCallback(async (text: string, quiet = false, now = false) => {
    if (!isCommand(text)) return prompt(text, now);
    if (!client.current) return false;
    return sent(() => command(text.trim(), quiet));
  }, [command, prompt, sent]);

  /**
   * Take back something that the user said and that waits to be read, by the id that the service
   * knows it by. Resolves to its text, or to null where it waits no longer: it was taken meanwhile.
   */
  const unqueue = useCallback(async (seq: number, index: number): Promise<string | null> => {
    const rpc = client.current;
    if (!rpc) return null;
    try {
      return (await rpc.request<{ text: string }>('session/unqueue', { seq, index })).text;
    } catch (problem) {
      if (problem instanceof RpcError && problem.code === NOT_QUEUED) return null;
      throw problem;
    }
  }, []);
  /** Reword something that waits to be read. Resolves to whether it still waited. */
  const requeue = useCallback(async (seq: number, index: number, text: string): Promise<boolean> => {
    const rpc = client.current;
    if (!rpc) return false;
    try {
      await rpc.request('session/requeue', { seq, index, text });
      return true;
    } catch (problem) {
      if (problem instanceof RpcError && problem.code === NOT_QUEUED) return false;
      throw problem;
    }
  }, []);

  /** Ask for the saved workflows anew: the ones of the project, the user's and the built-in ones. */
  const listSaved = useCallback(async () => {
    const rpc = client.current;
    if (!rpc || !workflows.current) return;
    let listed: { workflows: SavedWorkflow[]; invalid?: { file: string; reason: string }[] };
    try { listed = await rpc.request<{ workflows: SavedWorkflow[] }>('workflow/saved'); }
    catch (problem) { if (client.current === rpc) throw problem; return; }
    if (client.current === rpc) {
      setSavedWorkflows(listed.workflows);
      setInvalidWorkflows(listed.invalid ?? []);
    }
  }, []);
  /**
   * Save the script of a run as a workflow: the person's doing, never the model's. It fails,
   * and is never taken as saved, where no service of workflows is there to write it.
   */
  const saveRun = useCallback(async (id: string, name: string, home: boolean, replace: boolean) => {
    const rpc = client.current;
    if (!rpc || !workflows.current) throw new Error('No service of workflows is there to save the run.');
    await rpc.request('workflow/save', { run_id: id, name, home, replace });
    if (client.current === rpc) await listSaved();
  }, [listSaved]);
  /**
   * Run a task that runs at set times once now, in a conversation of its own, whatever its times say. The answer is the
   * conversation, once the run has begun, or null where it could not begin (schedule.done says why). It fails where no
   * service of a project runs: a chat runs no such task.
   */
  const rewindPreview = useCallback(async (session: string, turn: number | 'back') => {
    const rpc = client.current;
    if (!rpc || active.current !== session) throw new Error('The conversation is no longer open.');
    const result = await rpc.request<{ files: string[] }>('session/rewindPreview', { session_id: session, turn });
    return result.files;
  }, []);
  const revokeGrants = useCallback(async () => {
    const rpc = client.current;
    if (rpc && active.current) await rpc.request('session/revokeGrants', { session_id: active.current });
  }, []);
  const stopSchedule = useCallback(async (id: string) => {
    const rpc = client.current;
    if (!rpc) throw new Error('No service is connected.');
    await rpc.request('schedule/stop', { id });
  }, []);
  const runSchedule = useCallback(async (id: string): Promise<string | null> => {
    const rpc = client.current;
    if (!rpc) throw new Error('No service runs to start the task in.');
    const begun = await rpc.request<{ session_id?: unknown }>('schedule/run', { id });
    return typeof begun?.session_id === 'string' ? begun.session_id : null;
  }, []);
  /** Have the conversation run a saved workflow: the model gives the args that it asks for. */
  const runSaved = useCallback((name: string) => prompt(`Run the saved workflow ${name}`), [prompt]);

  const cancel = useCallback(async () => {
    if (!client.current) return;
    setCancelling(true);
    try { await client.current.request('session/cancel'); }
    catch (problem) { fail(problem); setCancelling(false); }
  }, [fail]);

  /**
   * Answer a question of the agent.
   *
   * Args:
   *   requestId: The question that was on the screen when the answer was given. An answer
   *     is for that question and for no other: if another one has taken its place, nothing is sent.
   */
  const answer = useCallback((requestId: string | number, outcome: 'allowed-once' | 'rejected', remember = false) => {
    const pending = approvalNow.current;
    if (!pending || pending.requestId !== requestId || !client.current) return;
    client.current.respond(requestId, { outcome, remember });
  }, []);

  /**
   * Open the window in which a service is chosen and its key is given, and wait until it is
   * closed. The answer is the services as they are set up afterwards, or null where nothing
   * was stored or deleted there. The key itself never comes to this window.
   */
  const setUpService = useCallback(async (service: string | null, language: string): Promise<{ listed: Listed | null } | null> => {
    if (!window.clavilux) return null;
    try {
      const { changed } = await window.clavilux.setUpService({ service, language });
      return changed ? { listed: await refreshServices() } : null;
    } catch (problem) {
      fail(problem);
      return null;
    }
  }, [fail, refreshServices]);

  /**
   * Let the user choose a folder in the dialog of the system. Null if none was chosen.
   *
   * Args:
   *   language: The language of the words that are shown, as a page names it. The dialog is
   *     titled in it.
   */
  const pickFolder = useCallback(async (language: string): Promise<string | null> => {
    if (!window.clavilux) { fail('Folder selection is available in the desktop app. This preview uses the replay workspace.'); return null; }
    if (choosingDirectory.current || connecting.current) return null;
    choosingDirectory.current = true;
    try {
      return await window.clavilux.selectFolder({ language });
    } catch (problem) {
      fail(problem);
      return null;
    } finally {
      choosingDirectory.current = false;
    }
  }, [fail]);

  /** Start the service in a folder that the shell has let through, and open a task there: the one named, or a new one. */
  const openFolder = useCallback(async (chosen: string, resumeId?: string) => navigate('project', async () => {
    if (connecting.current) return;
    inChat.current = false;
    setChat(false);
    selectedDirectory.current = chosen;
    setHasProject(true);
    await connect(chosen, resumeId);
  }), [connect, navigate]);

  /** Start a conversation that belongs to no project, and open a task in it. */
  const openChat = useCallback(async () => navigate('chat', async () => {
    if (connecting.current) return;
    inChat.current = true;
    setChat(true);
    selectedDirectory.current = null;
    setFolder(null);
    setHasProject(true);
    await connect();
  }), [connect, navigate]);

  /** Take a folder off the recent projects, and list them anew. */
  const forgetRecent = useCallback(async (folder: string) => {
    try {
      await window.clavilux?.forgetRecent?.(folder);
    } catch (problem) {
      fail(problem);
    }
    await refreshRecent();
  }, [fail, refreshRecent]);

  /** The folder to start in for one of the recent projects, or null if the shell does not let it through. */
  const pickRecent = useCallback(async (kept: string): Promise<string | null> => {
    if (!window.clavilux || connecting.current) return null;
    try {
      return await window.clavilux.openRecent(kept);
    } catch (problem) {
      fail(problem);
      // It may be gone, or lead somewhere else now. The list says what is still there.
      void refreshRecent();
      return null;
    }
  }, [fail, refreshRecent]);

  const projection = useMemo(() => closed === null ? liveProjection : projectEvents(events, true), [events, closed, liveProjection]);
  // If every run ended naturally while the sheet was open, there is nothing left to stop.
  useEffect(() => {
    if (askingToClose && !leavingWork && localRuns().length === 0) void stopAndContinue();
  }, [askingToClose, leavingWork, runs, localRuns, stopAndContinue]);
  return {
    hello, sessionId, sessions, events, status, preview, approval, outputs, connected, loading, hasProject, sending,
    cancelling, error, errorCode, closed, lastWords, openedAt, folder, chat, recent, services, checkingServices, skills, mode, projection,
    scheduled, scheduleCount, videoProgress, serviceBusy: sending || scheduleCount > 0 || localRuns().length > 0 ||
      [...statuses.current.values()].some(state => state.status === 'running'), unsent, leavingWork, runs, runQuestions, runDetail, pendingRun, runNotices, consumeRunNotices, askingToClose,
    listRuns, archiveRun, getRun, watchRuns, stopRun, pauseRun, continueRun, resumeRun, skipAgent, steerAgent, repromptAgent, agentEvents,
    answerRunQuestion,
    savedWorkflows, invalidWorkflows, listSaved, saveRun, runSaved,
    runSchedule, stopSchedule, revokeGrants, rewindPreview,
    cancelClosing, stopAndContinue, stoppingRuns,
    archivedShown, showArchived, renameSession, pinSession, archiveSession, deleteSession, unqueue, requeue,
    reading, openSession, send, prompt, cancel, answer, command, pickFolder, pickRecent, forgetRecent, openFolder, openChat, setUpService,
    refreshServices, cancelStart,
    reconnect: () => navigate('restart', () => connect(selectedDirectory.current ?? undefined, sessionId ?? retrySession.current)),
    showLog: () => void window.clavilux?.showLog().catch(fail),
    clearError: () => setError(null), fail,
  };
}

export type Workspace = ReturnType<typeof useWorkspace>;
