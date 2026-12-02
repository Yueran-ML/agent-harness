import { useEffect, useState } from 'react';
import { Clapperboard, Folder, MessageCircle, Network, PanelLeftClose, Search, Settings2, SquarePen } from 'lucide-react';
import type { Workspace } from '../useWorkspace';
import { useWords } from './locale';
import { shortcut, studioSupported } from './system';
import { agoOf, folderName, standingOf, taskTitle } from './tell';
import { Worktrees } from './Worktrees';

/** The time, told anew every minute. */
export function useNow(): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/**
 * The tasks of the project, or of the chat, and the ways to a new task, another project, the
 * chat and the settings.
 */
export function Sidebar({ workspace, title, onNewTask, onOpenTask, onOpenProject, onOpenChat, onSettings, onHide, studio, running: workflowTasks }: {
  workspace: Workspace;
  /** What the task that is open is called. */
  title: string;
  onNewTask: () => void;
  onOpenTask: (id: string) => void;
  onOpenProject: () => void;
  /** Start a conversation that belongs to no project. */
  onOpenChat: () => void;
  onSettings: () => void;
  onHide: () => void;
  /** The way into the studio of the project, and out of it, where the project has one. */
  studio?: { open: boolean; onToggle: () => void };
  running?: ReadonlySet<string>;
}) {
  // Where the studio cannot run, its way in is shown greyed, and says why when it is chosen.
  const [studioRefused, setStudioRefused] = useState(false);
  const studioHere = studioSupported();
  const words = useWords();
  const now = useNow();
  const [search, setSearch] = useState('');
  const { sessions, sessionId, hello } = workspace;
  const running = workspace.status?.status === 'running';
  // How the task that is open stands. Its line in the list says so, as the status line does.
  const standing = standingOf(words, {
    status: workspace.status?.status, cancelling: workspace.cancelling, loading: workspace.loading,
    greeted: workspace.hello !== null, connected: workspace.connected,
  });
  const mark = running
    ? <span className="moon" role="img" aria-label={standing.words} data-test="task-stands" data-tone="live" />
    : <span className="dot" role="img" aria-label={standing.words} data-test="task-stands" data-tone={standing.tone} />;
  // While the log of a long task is read, another task can be opened in its place.
  const busy = (workspace.loading && workspace.reading === null) || !workspace.connected;

  const wanted = search.trim().toLowerCase();
  const shown = sessions.filter(session => (session.first_input ?? '').toLowerCase().includes(wanted));
  // A task that nothing was said in yet is in no list of the service.
  const fresh = sessionId !== null && !sessions.some(session => session.id === sessionId);

  return <aside className="sidebar" aria-label={words.label.tasks} data-test="sidebar">
    <div className="sidebar-head">
      <button type="button" className="btn new-task" disabled={busy} onClick={onNewTask} data-test="new-task">
        <SquarePen size={15} aria-hidden="true" />{words.label.newTask}
      </button>
      <button type="button" className="icon-btn" onClick={onHide} aria-label={words.label.hideTasks} title={`${words.label.hideTasks} (${shortcut('B')})`}>
        <PanelLeftClose size={16} />
      </button>
    </div>

    <label className="search">
      <Search size={14} aria-hidden="true" />
      <input
        type="search"
        value={search}
        onChange={event => setSearch(event.target.value)}
        placeholder={words.label.searchTasks}
        aria-label={words.label.searchTasks}
        spellCheck={false}
      />
    </label>

    <div className="overline sidebar-title">{words.label.tasks}</div>
    <nav className="tasks" aria-label={words.label.tasks}>
      {fresh && !wanted && <div className="task" aria-current="true" title={title}>
        <span className="task-name">{title}</span>
        {sessionId !== null && workflowTasks?.has(sessionId) && <Network size={12} role="img" aria-label={words.label.workflows['A workflow runs in this task']} />}
        {mark}
      </div>}
      {shown.map(session => {
        const current = session.id === sessionId;
        const title = taskTitle(words, session.first_input);
        return <button
          type="button"
          className="task"
          key={session.id}
          aria-current={current || undefined}
          disabled={busy}
          title={title}
          onClick={() => { if (!current) onOpenTask(session.id); }}
          data-test="task"
        >
          <span className="task-name">{title}</span>
          {workflowTasks?.has(session.id) && <Network size={12} role="img" aria-label={words.label.workflows['A workflow runs in this task']} />}
          {current && mark}
          {/* While the task is at work, when it was last written is this moment. */}
          {!(current && running) && <span className="task-when">{agoOf(words, session.modified_ms, now)}</span>}
        </button>;
      })}
      {shown.length === 0 && !(fresh && !wanted) && <p className="caption tasks-none">
        {wanted ? words.hint.noMatch : words.hint.noTasks}
      </p>}
    </nav>

    <Worktrees workspace={workspace} />

    <div className="sidebar-foot">
      {studio && studioHere && <button type="button" className="foot-row" aria-pressed={studio.open} onClick={studio.onToggle} data-test="open-studio">
        <Clapperboard size={15} aria-hidden="true" />
        <span>{words.label.studio.open}</span>
      </button>}
      {/* Kept in the tab order, so that the keyboard reaches the reason as the mouse does. */}
      {studio && !studioHere && <button
        type="button"
        className="foot-row"
        aria-disabled="true"
        title={words.hint.studio.windowsOnly}
        aria-describedby={studioRefused ? 'studio-windows-only' : undefined}
        onClick={() => setStudioRefused(true)}
        onBlur={() => setStudioRefused(false)}
        data-test="open-studio"
      >
        <Clapperboard size={15} aria-hidden="true" />
        <span>{words.label.studio.open}</span>
      </button>}
      {studio && !studioHere && studioRefused && <p id="studio-windows-only" className="caption studio-elsewhere" role="status" data-test="studio-windows-only">
        {words.hint.studio.windowsOnly}
      </p>}
      {/* In a chat no project is open, and this is the way into one. */}
      <button type="button" className="foot-row" onClick={onOpenProject} title={workspace.chat ? words.label.openProject : hello?.cwd ?? words.label.otherProject} aria-label={workspace.chat ? words.label.openProject : words.label.otherProject} data-test="open-project">
        <Folder size={15} aria-hidden="true" />
        <span>{hello && !workspace.chat ? folderName(hello.cwd) : words.label.openProject}</span>
      </button>
      {!workspace.chat && <button type="button" className="foot-row" onClick={onOpenChat} title={words.hint.justChat} data-test="open-chat">
        <MessageCircle size={15} aria-hidden="true" />
        <span>{words.label.justChat}</span>
      </button>}
      <button type="button" className="foot-row" onClick={onSettings} data-test="open-settings">
        <Settings2 size={15} aria-hidden="true" />
        <span>{words.label.settings}</span>
      </button>
    </div>
  </aside>;
}
