import { useReturnFocus } from './useReturnFocus';
import { useEffect, useState, type KeyboardEvent } from 'react';
import {
  Archive, ArchiveRestore, Clapperboard, Ellipsis, Folder, MessageCircle, Network, PanelLeftClose, Pencil, Pin, PinOff, Search, Settings2,
  SquarePen, Trash2,
} from 'lucide-react';
import type { SessionSummary } from '../protocol';
import { PortalMenu } from '../studio/audio/PortalMenu';
import type { Workspace } from '../useWorkspace';
import { useWords } from './locale';
import { Sheet } from './Sheet';
import { shortcut, studioSupported } from './system';
import { agoOf, folderName, sessionTitle, standingOf } from './tell';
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
export function Sidebar({ workspace, title, onNewTask, onOpenTask, onOpenProject, onOpenRecent, onOpenChat, onSettings, onHide, studio, running: workflowTasks }: {
  workspace: Workspace;
  /** What the task that is open is called. */
  title: string;
  onNewTask: () => void;
  onOpenTask: (id: string) => void;
  onOpenProject: () => void;
  onOpenRecent?: (path: string) => void;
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
  // A task is found by the name that it was given and by what it began with. The pinned ones stand first.
  const shown = sessions.filter(session => (session.first_input ?? '').toLowerCase().includes(wanted)
    || (session.title ?? '').toLowerCase().includes(wanted))
    .sort((one, other) => Number(other.pinned === true) - Number(one.pinned === true));
  // A task that nothing was said in yet is in no list of the service.
  const fresh = sessionId !== null && workspace.events.length === 0 && !sessions.some(session => session.id === sessionId);

  // What can be done with a stored task: its menu, by its button or a right-click, a new name
  // written in its place, and a question before it is deleted. A replay changes nothing.
  const labels = words.label.talk.tasks;
  const canChange = workspace.mode !== 'mock' && workspace.connected;
  const [menu, setMenu] = useState<{ id: string; x: number; y: number } | null>(null);
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);
  const returnTo = useReturnFocus(renaming?.id ?? null);
  const [deleting, setDeleting] = useState<SessionSummary | null>(null);
  // What the service said when it refused the last change, in its own words.
  const [refused, setRefused] = useState<string | null>(null);
  const change = (made: () => Promise<void>) => {
    setRefused(null);
    void made().catch((problem: unknown) => setRefused(problem instanceof Error ? problem.message : String(problem)));
  };
  const menuOf = menu === null ? undefined : sessions.find(session => session.id === menu.id);
  const saveName = () => {
    if (!renaming) return;
    const { id, name } = renaming;
    setRenaming(null);
    change(async () => {
      try { await workspace.renameSession(id, name); }
      catch (problem) {
        setRenaming(current => current ?? { id, name });
        throw problem;
      }
    });
  };
  const rename = (event: KeyboardEvent<HTMLInputElement>) => {
    if (renaming === null || event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      saveName();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      setRenaming(null);
    }
  };

  return <aside className="sidebar" aria-label={words.label.tasks} data-test="sidebar">
    <div className="sidebar-head">
      <button type="button" className="btn new-task" disabled={busy} onClick={onNewTask} title={`${words.label.newTask} (${shortcut('N')})`} data-test="new-task">
        <SquarePen size={15} aria-hidden="true" />{words.label.newTask}
      </button>
      <button type="button" className="icon-btn" onClick={onHide} aria-label={words.label.hideTasks} title={studio?.open ? words.label.hideTasks : `${words.label.hideTasks} (${shortcut('B')})`}>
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
        const title = sessionTitle(words, session);
        if (renaming?.id === session.id) {
          return <div className="task-row" key={session.id}>
            <input
              className="field task-rename"
              value={renaming.name}
              aria-label={labels.name}
              placeholder={sessionTitle(words, { first_input: session.first_input })}
              spellCheck={false}
              autoFocus
              onFocus={event => event.currentTarget.select()}
              onChange={event => setRenaming({ id: session.id, name: event.target.value })}
              onKeyDown={rename}
              onBlur={saveName}
              data-test="task-rename"
            />
          </div>;
        }
        return <div className="task-row" key={session.id} data-archived={session.archived || undefined}>
          <button
            type="button"
            className="task"
            aria-current={current || undefined}
            disabled={busy}
            title={title}
            onClick={() => { if (!current) onOpenTask(session.id); }}
            onContextMenu={event => {
              if (!canChange) return;
              event.preventDefault();
              setMenu({ id: session.id, x: event.clientX, y: event.clientY });
            }}
            data-test="task"
          >
            {session.pinned && <Pin size={12} className="task-mark" role="img" aria-label={labels.pinned} data-test="task-pinned" />}
            {session.archived && <Archive size={12} className="task-mark" role="img" aria-label={labels.archived} data-test="task-archived" />}
            <span className="task-name">{title}</span>
            {workflowTasks?.has(session.id) && <Network size={12} role="img" aria-label={words.label.workflows['A workflow runs in this task']} />}
            {current && mark}
            {/* While the task is at work, when it was last written is this moment. */}
            {!(current && running) && <span className="task-when">{agoOf(words, session.modified_ms, now)}</span>}
          </button>
          {canChange && <button
            type="button"
            className="icon-btn task-more"
            aria-label={labels.menu}
            title={labels.menu}
            aria-haspopup="menu"
            aria-expanded={menu?.id === session.id}
            onClick={event => {
              const box = event.currentTarget.getBoundingClientRect();
              setMenu(open => (open?.id === session.id ? null : { id: session.id, x: box.left, y: box.bottom }));
            }}
            ref={returnTo(session.id)} data-test="task-more"
          >
            <Ellipsis size={14} />
          </button>}
        </div>;
      })}
      {!workspace.loading && workspace.connected && shown.length === 0 && !(fresh && !wanted) && <p className="caption tasks-none">
        {wanted ? words.hint.noMatch : words.hint.noTasks}
      </p>}
    </nav>
    {refused !== null && <div className="tasks-refused" role="alert" data-test="task-refused">
      <p className="caption">{words.hint.talk.tasks.refused}</p>
      <p className="caption">{refused}</p>
    </div>}
    {canChange && <button
      type="button"
      className="foot-row tasks-archived"
      aria-pressed={workspace.archivedShown}
      onClick={() => change(() => workspace.showArchived(!workspace.archivedShown))}
      data-test="show-archived"
    >
      <Archive size={15} aria-hidden="true" />
      <span>{workspace.archivedShown ? labels.hideArchived : labels.showArchived}</span>
    </button>}

    {menu !== null && menuOf && <PortalMenu anchor={{ x: menu.x, y: menu.y }} label={labels.menu} onClose={() => setMenu(null)} className="task-menu" test="task-menu">
      <button type="button" role="menuitem" onClick={() => {
        setMenu(null);
        setRenaming({ id: menuOf.id, name: menuOf.title ?? '' });
      }} data-test="task-menu-rename">
        <Pencil size={14} aria-hidden="true" />{labels.rename}
      </button>
      <button type="button" role="menuitem" onClick={() => {
        setMenu(null);
        change(() => workspace.pinSession(menuOf.id, !menuOf.pinned));
      }} data-test="task-menu-pin">
        {menuOf.pinned ? <PinOff size={14} aria-hidden="true" /> : <Pin size={14} aria-hidden="true" />}
        {menuOf.pinned ? labels.unpin : labels.pin}
      </button>
      <button type="button" role="menuitem" onClick={() => {
        setMenu(null);
        change(() => workspace.archiveSession(menuOf.id, !menuOf.archived));
      }} data-test="task-menu-archive">
        {menuOf.archived ? <ArchiveRestore size={14} aria-hidden="true" /> : <Archive size={14} aria-hidden="true" />}
        {menuOf.archived ? labels.unarchive : labels.archive}
      </button>
      <button type="button" role="menuitem" data-tone="bad" disabled={menuOf.id === sessionId} onClick={() => {
        setMenu(null);
        setDeleting(menuOf);
      }} data-test="task-menu-delete">
        <Trash2 size={14} aria-hidden="true" />{labels.delete}
      </button>
    </PortalMenu>}

    {deleting !== null && <Sheet
      title={labels.deleteTitle}
      onClose={() => setDeleting(null)}
      foot={<>
        <button type="button" className="btn" data-first onClick={() => setDeleting(null)}>{words.label.cancel}</button>
        <button
          type="button"
          className="btn btn-bad"
          onClick={() => {
            const gone = deleting;
            setDeleting(null);
            change(() => workspace.deleteSession(gone.id));
          }}
          data-test="task-delete-yes"
        >
          {labels.delete}
        </button>
      </>}
    >
      <p className="task-delete-name" data-test="task-delete-name">{sessionTitle(words, deleting)}</p>
      <p>{words.hint.talk.tasks.deleteForever}</p>
    </Sheet>}

    <Worktrees key={workspace.chat ? "chat" : workspace.folder ?? ""} workspace={workspace} />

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
        title={words.hint.studio.notHere}
        aria-describedby={studioRefused ? 'studio-not-here' : undefined}
        onClick={() => setStudioRefused(true)}
        onBlur={() => setStudioRefused(false)}
        data-test="open-studio"
      >
        <Clapperboard size={15} aria-hidden="true" />
        <span>{words.label.studio.open}</span>
      </button>}
      {studio && !studioHere && studioRefused && <p id="studio-not-here" className="caption studio-elsewhere" role="status" data-test="studio-not-here">
        {words.hint.studio.notHere}
      </p>}
      {onOpenRecent && !!workspace.recent?.length && <select
        className="field" value="" disabled={workspace.loading} aria-label={words.label.recentProjects}
        onChange={event => { if (event.target.value) onOpenRecent(event.target.value); }}>
        <option value="" disabled>{words.label.recentProjects}</option>
        {workspace.recent.map(project => <option key={project.path} value={project.path}>{project.path}</option>)}
      </select>}
      {/* In a chat no project is open, and this is the way into one. */}
      <button type="button" className="foot-row" disabled={workspace.loading} onClick={onOpenProject} title={workspace.chat ? words.label.openProject : hello?.cwd ?? words.label.otherProject} aria-label={workspace.chat ? words.label.openProject : words.label.otherProject} data-test="open-project">
        <Folder size={15} aria-hidden="true" />
        <span>{hello && !workspace.chat ? folderName(hello.cwd) : words.label.openProject}</span>
      </button>
      {!workspace.chat && <button type="button" className="foot-row" disabled={workspace.loading} onClick={onOpenChat} title={words.hint.justChat} data-test="open-chat">
        <MessageCircle size={15} aria-hidden="true" />
        <span>{words.label.justChat}</span>
      </button>}
      <button type="button" className="foot-row" onClick={onSettings} title={`${words.label.settings} (${shortcut(',')})`} data-test="open-settings">
        <Settings2 size={15} aria-hidden="true" />
        <span>{words.label.settings}</span>
      </button>
    </div>
  </aside>;
}
