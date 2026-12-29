import { serviceLanguage, ZH_COMMAND_SUMMARIES, JA_COMMAND_SUMMARIES } from '../messages/serviceText';
import { useReturnFocus } from './useReturnFocus';
import { useEffect, useLayoutEffect, useRef, useState, type DragEvent, type KeyboardEvent, type RefObject } from 'react';
import { ArrowUp, Clock3, Coins, FileImage, FileText, Network, Paperclip, Pencil, SendHorizontal, Square, SquareSlash, Undo2, X } from 'lucide-react';
import { messageText, type QueuedEntry } from '../state';
import { canSubmitInput, isCommand } from '../uiActions';
import type { ServiceModels } from '../useModels';
import type { Workspace } from '../useWorkspace';
import { EffortPicker } from './EffortPicker';
import { ModelPicker } from './ModelPicker';
import { Thumbnail } from './Thumbnail';
import { isPicture, sizeOf, type Attachment, type Refused } from './attachments';
import { effortOf, type Effort } from './effort';
import { composerKey, keyOf } from './keys';
import { useWords } from './locale';
import { useOverlay } from './overlay';
import { shortcutOf } from './system';
import { goneWords, servicesToSwitchTo } from './tell';
import { marksOf, taskText, type Mark } from './workflows/marks';

/** How long the first Esc of two stays in mind. */
const ESC_TWICE_MS = 2000;
/** How high the field grows before it scrolls, in pixels. */
const MOST_HEIGHT = 220;

/** The kinds of picture that can be pasted to go with a message, as a screenshot is. */
const PASTED_PICTURES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'];

/**
 * The keyword and the directives in what begins a task, each marked with what the service makes
 * of it: ultracode for that task, or a budget of it. They are spans, which also stand in a row of
 * what waits.
 */
function Marks({ marks, test }: { marks: readonly Mark[]; test: string }) {
  const labels = useWords().label.workflows;
  if (marks.length === 0) return null;
  return <span className="attachments" data-test={test}>
    {marks.map(mark => {
      const title = mark.kind === 'ultracode' ? labels['Ultracode for this task'] : labels['Budget of this task'];
      return <span className="attachment" key={mark.at} title={title} data-test="composer-mark" data-kind={mark.kind}>
        {mark.kind === 'ultracode' ? <Network size={13} aria-hidden="true" /> : <Coins size={13} aria-hidden="true" />}
        <span className="attachment-name">{mark.text}</span>
        <span className="sr-only">{title}</span>
      </span>;
    })}
  </span>;
}

/**
 * The field where the user writes, with what belongs to it: the list of
 * commands, what still waits to be read, and the way to stop a turn.
 *
 * Args:
 *   draft, onDraft: What is written and not sent. The caller keeps it, one for each task.
 *   onSend: Send a line, with `now` to have a turn that runs read it at once. It resolves to
 *     whether the line was taken.
 *   returned: Whether input that was dropped unread has just been put back into the field.
 *   declined: Whether the user has just said no to something that the agent asked for.
 *   commandsAsked: How often the list of commands was asked for from outside the field.
 *   models: The models of the services, as the page knows them.
 *   onChooseModel: Have the service process ask another model.
 *   onSwitchService: Have Clavilux go on with a model of another service that is set up. Without
 *     it only the models of the service in use are offered.
 *   onChooseEffort: Have the model think as hard as another level says. Without it no level is offered.
 *   onModelSettings: Open the settings at the model.
 *   attachments: The files that go with the message. The caller keeps them, one set for each task.
 *   refused: The files that were chosen or dropped last and not taken, with why.
 *   onAttach: Let the user choose files to go with the message. Without it, as in a replay, no
 *     file goes with a message.
 *   onDropFiles: Take files that were dropped on the field.
 *   onPastePictures: Take pictures that were pasted into the field, where nothing else was pasted.
 *   onRemoveAttachment: Take a file out of the message.
 *   edited: Whether something that the user said earlier has just been put into the field to be said anew.
 */
export function Composer({
  workspace, draft, onDraft, onSend, field, returned, declined, commandsAsked, models, onChooseModel, onSwitchService,
  onChooseEffort, onModelSettings, attachments, refused, onAttach, onDropFiles, onPastePictures, onRemoveAttachment,
  edited = false,
}: {
  workspace: Workspace;
  draft: string;
  onDraft: (text: string) => void;
  onSend: (text: string, now?: boolean) => Promise<boolean>;
  field: RefObject<HTMLTextAreaElement | null>;
  returned: boolean;
  declined: boolean;
  commandsAsked: number;
  models: ServiceModels;
  onChooseModel: (model: string) => void;
  onSwitchService?: (service: string, model: string) => void;
  onChooseEffort?: (effort: Effort) => void;
  onModelSettings: () => void;
  attachments: readonly Attachment[];
  refused: readonly Refused[];
  onAttach?: () => void;
  onDropFiles?: (files: File[]) => void;
  onPastePictures?: (files: File[]) => void;
  onRemoveAttachment: (attachment: Attachment) => void;
  edited?: boolean;
}) {
  const words = useWords();
  const { status, hello, projection } = workspace;
  const running = status?.status === 'running';
  const stopped = status?.status === 'stopped';
  const unavailable = workspace.loading || !workspace.connected || stopped || !workspace.hasProject;
  // The model that the service process asks is known once it has said how the task stands.
  const provider = status?.model.provider ?? '';
  const model = status?.model.model ?? '';
  const canModel = (hello?.commands ?? []).some(command => command.name === 'model');
  // How hard the model thinks, where the program tells of the levels and takes the command.
  const thinking = effortOf(status?.model);
  const canEffort = (hello?.commands ?? []).some(command => command.name === 'effort');
  const state = { unavailable, sending: workspace.sending, running };
  // Files go with a message of their own where nothing is written. A command takes none.
  const canSend = canSubmitInput(draft, state)
    || (draft.trim() === '' && attachments.length > 0 && canSubmitInput('files', state));

  // Files that are dragged over the field are taken where they are let go of. The field is told
  // of every element inside it that the drag enters and leaves, and counts them.
  const [dropping, setDropping] = useState(false);
  const inside = useRef(0);
  const takesDrop = (event: DragEvent) => onDropFiles !== undefined && !unavailable
    && Array.from(event.dataTransfer.types).includes('Files');
  useEffect(() => { if (unavailable) { inside.current = 0; setDropping(false); } }, [unavailable]);

  // The list of commands is open while the line is a slash and the beginning of a name.
  const [closedFor, setClosedFor] = useState<string | null>(null);
  const [chosen, setChosen] = useState(0);
  const [showCommands, setShowCommands] = useState(false);
  const typed = showCommands ? '' : draft.startsWith('/') && !/\s/.test(draft) ? draft.slice(1).toLowerCase() : null;
  const matching = typed === null ? [] : (hello?.commands ?? []).filter(command => command.name.startsWith(typed));
  const listOpen = matching.length > 0 && closedFor !== draft && !unavailable;
  const active = Math.min(chosen, matching.length - 1);
  useEffect(() => {
    if (listOpen) document.getElementById('commands')?.querySelector('[aria-selected=true]')
      ?.scrollIntoView?.({ block: 'nearest' });
  }, [active, listOpen, typed]);
  // The list opens above the field, and may reach over the viewer of the studio.
  useOverlay(listOpen);
  useEffect(() => {
    if (!listOpen) return;
    const dismiss = (event: Event) => {
      if (event.target === field.current || (event.target instanceof Element && event.target.closest('#commands'))) return;
      setShowCommands(false);
      setClosedFor(draft);
    };
    document.addEventListener('pointerdown', dismiss, true);
    document.addEventListener('focusin', dismiss, true);
    return () => {
      document.removeEventListener('pointerdown', dismiss, true);
      document.removeEventListener('focusin', dismiss, true);
    };
  }, [listOpen, draft, field]);
  useEffect(() => setChosen(0), [typed]);
  // Asked for from outside: the list opens again if it was closed, and on an empty field it
  // opens with every command. Whatever else is written stays as it is.
  useEffect(() => {
    if (commandsAsked === 0) return;
    setClosedFor(null);
    if (draft.trim() === '' && !running) onDraft('/');
    else setShowCommands(true);
    field.current?.focus();
  }, [commandsAsked]);

  // The first Esc of two. It is forgotten after a moment, and when the turn is over.
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const timer = setTimeout(() => setArmed(false), ESC_TWICE_MS);
    return () => clearTimeout(timer);
  }, [armed]);
  useEffect(() => { if (!running) setArmed(false); }, [running]);

  // The field is as high as what is written in it, up to a limit.
  useLayoutEffect(() => {
    const node = field.current;
    if (!node) return;
    node.style.height = 'auto';
    node.style.height = `${Math.min(MOST_HEIGHT, node.scrollHeight)}px`;
    // It scrolls only once it is as high as it gets. A field that was measured while it was
    // hidden would show a bar otherwise.
    node.style.overflowY = node.scrollHeight > MOST_HEIGHT ? 'auto' : 'hidden';
    // Measured again when the field comes into view, because a hidden one has no height.
  }, [draft, field, unavailable, workspace.hasProject, workspace.loading]);

  useEffect(() => {
    if (!running || workspace.cancelling || workspace.approval || unavailable) return;
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented || event.repeat || event.isComposing ||
          event.ctrlKey || event.metaKey || event.shiftKey || event.altKey ||
          document.querySelector('dialog[open], .shell[data-studio]') ||
          (event.target instanceof Element && event.target.closest('input,textarea,select,[contenteditable="true"],[role="menu"]'))) return;
      event.preventDefault();
      if (armed) void workspace.cancel();
      setArmed(!armed);
    };
    window.addEventListener('keydown', escape);
    return () => window.removeEventListener('keydown', escape);
  }, [running, workspace.cancelling, workspace.approval, workspace.cancel, unavailable, armed]);
  const [preparing, setPreparing] = useState(false);
  const submitting = useRef(false);
  const submit = async (now = false) => {
    if (!canSend || submitting.current) return;
    submitting.current = true;
    setPreparing(true);
    try {
      await (now ? onSend(draft, true) : onSend(draft));
    } finally {
      submitting.current = false;
      setPreparing(false);
    }
  };
  const fill = (name: string) => {
    onDraft(`/${name} ${showCommands ? draft : ''}`);
    setShowCommands(false);
    field.current?.focus();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    const asking = workspace.approval !== null;
    const action = composerKey(keyOf(event), { listOpen, running, cancelling: workspace.cancelling, armed, asking });
    if (action === null) return;
    event.preventDefault();
    switch (action) {
      case 'next':
        setChosen((active + 1) % matching.length);
        break;
      case 'previous':
        setChosen((active - 1 + matching.length) % matching.length);
        break;
      case 'take':
        fill(matching[active].name);
        break;
      case 'closeList':
        setShowCommands(false);
        setClosedFor(draft);
        break;
      case 'send':
        void submit();
        break;
      case 'sendNow':
        void submit(true);
        break;
      case 'arm':
        setArmed(true);
        break;
      case 'stop':
        setArmed(false);
        void workspace.cancel();
        break;
    }
  };

  const placeholder = !workspace.hasProject ? words.label.placeholderNoProject
    : workspace.closed !== null ? goneWords(words, workspace.hello !== null)
      : stopped ? words.label.placeholderStopped
        : !workspace.connected ? words.label.placeholderStarting
          : workspace.loading ? words.label.placeholderOpening
          : running ? words.label.placeholderRunning
            : workspace.chat ? words.label.placeholderChat : words.label.placeholderIdle;
  const hint = unavailable ? ''
    : workspace.cancelling ? words.label.stopping
      : workspace.approval ? words.hint.consentWaiting
      : armed ? words.hint.escAgain
        : returned ? words.hint.returned
          : edited ? words.hint.talk.said.edited
          : declined && running ? words.hint.afterNo
            : attachments.length > 0 && isCommand(draft) ? words.hint.attachments.command
              : running && isCommand(draft) ? words.hint.commandsWhenIdle
                : running ? words.hint.keysRunning(shortcutOf('Ctrl+Enter')) : words.hint.keysIdle(shortcutOf('Shift+Enter'));

  // What a person said and nothing has read yet, with the queue that it waits in. What a plugin put in is not shown here.
  const waiting = [
    ...projection.queues['next-turn'].map(entry => ({ entry, queue: 'next-turn' as const })),
    ...projection.queues['next-step'].map(entry => ({ entry, queue: 'next-step' as const })),
  ].filter(({ entry }) => entry.source === 'user' || entry.source === 'steer');
  // The service reads the keyword and the directives where it offers workflows, in a message of the
  // user that begins a task. What is written while a turn runs steers that turn and begins none, and
  // a command is no message. Of what waits, a task of its own waits for the next turn.
  const workflows = hello?.features?.includes('workflows') ?? false;
  // Where the user turned the keyword off, the service does not read it, and it is not marked. The service read the
  // settings when it started, so they are read again with each greeting.
  const [keyword, setKeyword] = useState(true);
  useEffect(() => {
    void window.clavilux?.workflowSettings?.()
      .then(found => setKeyword(found.state === 'other' || found.settings.keyword !== false)).catch(() => {});
  }, [hello]);
  const marks = workflows && !running && !isCommand(draft)
    ? marksOf(draft).filter(mark => keyword || mark.kind !== 'ultracode') : [];
  const tasks = new Set(workflows ? projection.queues['next-turn'].filter(entry => entry.source === 'user') : []);

  // What waits can be taken back, reworded in its place, or, where it waits for the next turn,
  // read at once by the turn that runs. Each is known by the id that the service gave it. What was
  // taken meanwhile is gone from the list, and nothing more is said of it.
  const queueWords = words.label.talk.queue;
  const [rewording, setRewording] = useState<{ key: string; text: string } | null>(null);
  const returnTo = useReturnFocus(rewording?.key ?? null);
  const queueBusy = useRef(false);
  const [savingQueue, setSavingQueue] = useState(false);
  const idOf = (entry: QueuedEntry) => `${entry.seq}:${entry.index ?? 0}`;
  const recoverEdit = (text: string) => {
    const existing = field.current?.value ?? draft;
    if (text.trim() && text !== existing) onDraft(existing ? text + '\n' + existing : text);
    setRewording(null);
    field.current?.focus();
  };
  useEffect(() => {
    if (rewording && !savingQueue && !waiting.some(({ entry }) => idOf(entry) === rewording.key)) {
      recoverEdit(rewording.text);
    }
  }, [waiting, rewording, savingQueue]);
  const withQueue = async (does: () => Promise<void>) => {
    if (queueBusy.current) return;
    queueBusy.current = true;
    try {
      await does();
    } catch (problem) {
      workspace.fail(problem);
    } finally {
      queueBusy.current = false;
    }
  };
  const withdraw = (entry: QueuedEntry) => withQueue(async () => {
    const text = await workspace.unqueue(entry.seq!, entry.index ?? 0);
    if (text !== null) {
      const current = field.current?.value ?? draft;
      onDraft(current ? text + '\n' + current : text);
      field.current?.focus();
    }
  });
  const sendNow = (entry: QueuedEntry) => withQueue(async () => {
    const text = await workspace.unqueue(entry.seq!, entry.index ?? 0);
    if (text === null) return;
    // As what is sent with Ctrl+Enter while a turn runs. What does not go is not lost: it comes into the field.
    if (!(await workspace.prompt(text, true))) onDraft(draft.trim() === '' ? text : `${text}\n${draft}`);
  });
  const reword = (entry: QueuedEntry, text: string) => withQueue(async () => {
    if (text.trim() === '') return;
    if (text === messageText(entry.message)) return setRewording(null);
    setSavingQueue(true);
    try {
      if (await workspace.requeue(entry.seq!, entry.index ?? 0, text)) setRewording(null);
      else recoverEdit(text);
    } finally { setSavingQueue(false); }
  });

  return <div className="composer-area" data-test="composer-area">
    {waiting.length > 0 && <ul className="queue" data-test="queue" aria-label={words.label.waiting}>
      {waiting.map(({ entry, queue }, index) => {
        const known = typeof entry.seq === 'number';
        const key = known ? idOf(entry) : String(index);
        if (known && rewording?.key === key) {
          return <li key={key} data-test="queued">
            <Pencil size={12} aria-hidden="true" />
            <textarea rows={2}
              className="field queue-edit"
              value={rewording.text}
              aria-label={queueWords.field}
              spellCheck={false}
              autoFocus
              onChange={event => setRewording({ key, text: event.target.value })}
              onKeyDown={event => {
                if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                if (event.key === 'Enter' && !event.shiftKey) {
                  event.preventDefault();
                  void reword(entry, rewording.text);
                } else if (event.key === 'Escape') {
                  event.preventDefault();
                  event.stopPropagation();
                  setRewording(null);
                }
              }}
              readOnly={savingQueue}
              data-test="queue-edit"
            />
            <button type="button" className="btn" disabled={savingQueue || !rewording.text.trim()}
              onClick={() => void reword(entry, rewording.text)}>{words.hint.saveEdit}</button>
            <button type="button" className="btn" disabled={savingQueue}
              onClick={() => setRewording(null)}>{words.hint.cancelEdit}</button>
          </li>;
        }
        return <li key={key} data-test="queued">
          <Clock3 size={12} aria-hidden="true" />
          <span className="queue-text">{messageText(entry.message)}</span>
          {tasks.has(entry) && <Marks marks={marksOf(taskText(entry.message.content))} test="queue-marks" />}
          <span className="caption">{words.label.waiting}</span>
          {known && !unavailable && <span className="queue-tools">
            {queue === 'next-turn' && running && <button
              type="button"
              className="icon-btn"
              aria-label={queueWords.sendNow}
              title={words.hint.talk.queue.sendNow}
              onClick={() => void sendNow(entry)}
              data-test="queue-send-now"
            >
              <SendHorizontal size={13} />
            </button>}
            <button
              type="button"
              className="icon-btn"
              aria-label={queueWords.edit}
              title={queueWords.edit}
              disabled={!!rewording}
              ref={returnTo(key)} onClick={() => setRewording({ key, text: messageText(entry.message) })}
              data-test="queue-reword"
            >
              <Pencil size={13} />
            </button>
            <button
              type="button"
              className="icon-btn"
              aria-label={queueWords.withdraw}
              title={queueWords.withdraw}
              onClick={() => void withdraw(entry)}
              data-test="queue-withdraw"
            >
              <Undo2 size={13} />
            </button>
          </span>}
        </li>;
      })}
    </ul>}

    <form
      className="composer"
      data-running={running || undefined}
      data-off={unavailable || undefined}
      data-dropping={dropping || undefined}
      onSubmit={event => { event.preventDefault(); void submit(); }}
      onDragEnter={(event) => {
        if (!takesDrop(event)) return;
        event.preventDefault();
        inside.current += 1;
        setDropping(true);
      }}
      onDragOver={(event) => {
        if (!takesDrop(event)) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = 'copy';
      }}
      onDragLeave={() => {
        inside.current = Math.max(0, inside.current - 1);
        if (inside.current === 0) setDropping(false);
      }}
      onDrop={(event) => {
        if (!takesDrop(event)) return;
        event.preventDefault();
        inside.current = 0;
        setDropping(false);
        const files = Array.from(event.dataTransfer.files);
        if (files.length > 0) onDropFiles!(files);
      }}
    >
      {dropping && <div className="composer-drop" aria-hidden="true" data-test="composer-drop">{words.hint.attachments.drop}</div>}
      {listOpen && <div className="commands" id="commands" role="listbox" aria-label={words.label.commands} data-test="commands">
        <p className="caption commands-note">{words.hint.commandsList}</p>
        {matching.map((command, index) => <button
          type="button"
          role="option"
          id={`command-${command.name}`}
          key={command.name}
          aria-selected={index === active}
          // The keyboard stays in the field, so the list is worked from there.
          tabIndex={-1}
          onMouseEnter={() => setChosen(index)}
          onClick={() => fill(command.name)}
        >
          <code>/{command.name}</code>
          <span>{command.name === 'model' ? words.hint.modelCommand
            : command.name === 'effort' ? words.hint.effortCommand
            : serviceLanguage(words) === 'zh' ? (ZH_COMMAND_SUMMARIES[command.summary] ?? command.summary)
            : serviceLanguage(words) === 'ja' ? (JA_COMMAND_SUMMARIES[command.summary] ?? command.summary)
              : command.summary}</span>
        </button>)}
      </div>}

      {attachments.length > 0 && <ul className="attachments" aria-label={words.label.attachments.list} data-test="attachments">
        {attachments.map(file => <li className="attachment" key={file.id} title={file.name} data-test="attachment">
          {/* A picture is shown small, as the shell reads it; its name stands beside it. */}
          {isPicture(file.name)
            ? <Thumbnail source={{ held: file.id }} alt="" className="attachment-thumb" fallback={<FileImage size={13} aria-hidden="true" />} />
            : <FileText size={13} aria-hidden="true" />}
          <span className="attachment-name">{file.name}</span>
          <span className="attachment-size">{sizeOf(file.size)}</span>
          <button
            type="button"
            className="attachment-remove"
            aria-label={words.label.attachments.remove(file.name)}
            title={words.label.attachments.remove(file.name)}
            onClick={() => { onRemoveAttachment(file); field.current?.focus(); }}
            data-test="attachment-remove"
          >
            <X size={12} />
          </button>
        </li>)}
      </ul>}
      {(refused.length > 0 || attachments.some(file => isPicture(file.name))) && <div className="attachments-notes" role="status" data-test="attachments-notes">
        {/* Of a picture the model has the file, and not what it shows. */}
        {attachments.some(file => isPicture(file.name)) && <p className="caption">{words.hint.attachments.picture}</p>}
        {refused.map(file => <p className="caption" key={`${file.why} ${file.name}`} data-tone="warn">
          {words.hint.attachments.refused[file.why](file.name)}
        </p>)}
      </div>}

      <Marks marks={marks} test="composer-marks" />
      <label htmlFor="composer" className="sr-only">{placeholder}</label>
      <textarea
        id="composer"
        ref={field}
        data-test="composer"
        value={draft}
        rows={1}
        disabled={unavailable}
        placeholder={placeholder}
        spellCheck={false}
        aria-describedby="composer-hint"
        aria-autocomplete="list"
        aria-expanded={listOpen}
        aria-controls={listOpen ? 'commands' : undefined}
        aria-activedescendant={listOpen ? `command-${matching[active].name}` : undefined}
        onChange={event => { setShowCommands(false); setClosedFor(null); onDraft(event.target.value); }}
        onKeyDown={onKeyDown}
        onPaste={event => {
          if (onPastePictures === undefined) return;
          // What comes with text, such as cells of a table that come as a picture too, is pasted as text.
          if (event.clipboardData.getData('text/plain') !== '') return;
          const pictures = Array.from(event.clipboardData.files).filter(file => PASTED_PICTURES.includes(file.type));
          if (pictures.length !== event.clipboardData.files.length) workspace.fail(words.hint.unavailableFile);
          if (pictures.length === 0) return;
          event.preventDefault();
          onPastePictures(pictures);
        }}
      />

      <div className="composer-row">
        <button
          type="button"
          className="icon-btn"
          disabled={unavailable || running}
          aria-label={words.label.commands}
          title={`${words.label.commands} (${shortcutOf('Ctrl+K')})`}
          onClick={() => { setClosedFor(null); if (!draft) onDraft('/'); else if (typed === null) setShowCommands(true); field.current?.focus(); }}
        >
          <SquareSlash size={16} />
        </button>
        {onAttach && <button
          type="button"
          className="icon-btn"
          disabled={unavailable}
          aria-label={words.label.attachments.attach}
          title={words.label.attachments.attach}
          onClick={onAttach}
          data-test="attach"
        >
          <Paperclip size={16} />
        </button>}
        {provider !== '' && model !== '' && <ModelPicker
          provider={provider}
          model={model}
          services={workspace.services}
          models={models.of(provider)}
          choice={unavailable || !canModel ? 'off' : running || workspace.sending ? 'busy' : 'free'}
          replay={workspace.mode === 'mock'}
          placement="up"
          // The list of commands is put away while the panel stands where it would stand.
          onOpen={() => { setClosedFor(draft); models.freshen(provider); }}
          onAsk={() => void models.ask(provider)}
          onChoose={onChooseModel}
          onSettings={onModelSettings}
          afterChoice={() => field.current?.focus()}
          switching={onSwitchService && {
            services: servicesToSwitchTo(workspace.services, provider),
            models: models.of,
            onShow: models.freshen,
            onAsk: service => void models.ask(service),
            onSwitch: onSwitchService,
          }}
        />}
        {thinking && canEffort && onChooseEffort && workspace.mode !== 'mock' && <EffortPicker
          effort={thinking.effort}
          efforts={thinking.efforts}
          choice={unavailable ? 'off' : running || workspace.sending ? 'busy' : 'free'}
          placement="up"
          // The list of commands is put away while the panel stands where it would stand.
          onOpen={() => setClosedFor(draft)}
          onChoose={onChooseEffort}
          afterChoice={() => field.current?.focus()}
        />}
        {/* A narrow window cuts the line short, and the whole of it is shown on the way over it. */}
        <p className="caption composer-hint" id="composer-hint" data-test="composer-hint" aria-live="polite" title={hint}>{hint}</p>
        {running && <button
          type="button"
          className="btn stop"
          data-test="stop"
          disabled={workspace.cancelling}
          onClick={() => void workspace.cancel()}
        >
          <Square size={11} fill="currentColor" aria-hidden="true" />
          {workspace.cancelling ? words.label.stopping : words.label.stop}
        </button>}
        <button type="submit" className="send" data-test="send" disabled={!canSend || preparing} aria-busy={preparing} aria-label={words.label.send} title={words.label.send}>
          {preparing ? '…' : <ArrowUp size={17} strokeWidth={2.2} />}
        </button>
      </div>
    </form>
  </div>;
}
