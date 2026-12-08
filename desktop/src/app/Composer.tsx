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

const ZH_COMMAND_SUMMARIES: Readonly<Record<string, string>> = {
  'List the commands.': '列出所有可用命令。',
  'Sum up the older part of the conversation to make room: /compact [WHAT TO KEEP].': '压缩较早的对话以腾出上下文空间：/compact [要保留的重点]。',
  'Say what the conversation is made of, and how much room is left.': '查看当前对话的上下文构成与剩余空间。',
  'Write the conversation into a page of HTML, or of Markdown: /export [md].': '将当前对话导出为 HTML 或 Markdown 文件：/export [md]。',
  'Go on in a copy of this session, and leave the session as it is.': '基于当前会话创建副本继续对话，保留原会话不变。',
  'List the MCP servers: how each is connected, and how many tools it has.': '列出已配置的 MCP 服务、连接状态与工具数量。',
  'Show what the session may do, or change it to a preset.': '查看当前会话权限，或切换权限预设。',
  'Go into plan mode, where nothing is changed, or out of it.': '进入或退出计划模式（仅制定计划，不修改文件或运行命令）。',
  'Go back to before a turn: /rewind [N [files|conversation]], /rewind back.': '回退到指定轮次之前：/rewind [N [files|conversation]] 或 /rewind back。',
  'List the sessions of this directory.': '列出当前项目目录下的历史会话。',
  'List the skills, and what cannot be used as one.': '列出所有可用 Skill 及加载异常项。',
  'Hand a skill to the agent: /skill NAME [TASK].': '指定 Agent 使用某个 Skill：/skill NAME [TASK]。',
  'Show the list of things to do that the agent keeps.': '查看 Agent 当前维护的待办事项列表。',
  'List the tools of the agent, and how their calls went.': '列出 Agent 可用的工具及调用统计。',
  'Say whether the last turn did what was asked: /verdict right|wrong [NOTE].': '标记上一轮回复是否符合预期：/verdict right|wrong [备注]。',
  'List the workflows of this directory, show one, or control it.': '列出、查看或控制当前目录下的工作流。',
};

const JA_COMMAND_SUMMARIES: Readonly<Record<string, string>> = {
  'List the commands.': '利用可能なコマンドを一覧表示します。',
  'Sum up the older part of the conversation to make room: /compact [WHAT TO KEEP].': '古い対話を要約してコンテキストの空きを作ります：/compact [残したい内容]。',
  'Say what the conversation is made of, and how much room is left.': '現在のコンテキストの内訳と残り容量を表示します。',
  'Write the conversation into a page of HTML, or of Markdown: /export [md].': '現在の対話を HTML または Markdown に書き出します：/export [md]。',
  'Go on in a copy of this session, and leave the session as it is.': '現在のセッションを複製して対話を続け、元のセッションはそのまま残します。',
  'List the MCP servers: how each is connected, and how many tools it has.': 'MCP サーバーの一覧、接続状態、ツール数を表示します。',
  'Show what the session may do, or change it to a preset.': '現在のセッション権限を表示するか、プリセットを切り替えます。',
  'Go into plan mode, where nothing is changed, or out of it.': '計画モード（変更や実行を行わず計画のみ作成）を切り替えます。',
  'Go back to before a turn: /rewind [N [files|conversation]], /rewind back.': '指定したターンの前の状態に戻します：/rewind [N [files|conversation]]、/rewind back。',
  'List the sessions of this directory.': 'このディレクトリの過去のセッションを一覧表示します。',
  'List the skills, and what cannot be used as one.': '利用可能なスキルと読み込めなかった項目を一覧表示します。',
  'Hand a skill to the agent: /skill NAME [TASK].': '指定したスキルをエージェントに渡します：/skill NAME [TASK]。',
  'Show the list of things to do that the agent keeps.': 'エージェントが管理している TODO リストを表示します。',
  'List the tools of the agent, and how their calls went.': 'エージェントが使えるツールと呼び出し結果の集計を表示します。',
  'Say whether the last turn did what was asked: /verdict right|wrong [NOTE].': '直前のターンの結果が期待どおりだったか記録します：/verdict right|wrong [メモ]。',
  'List the workflows of this directory, show one, or control it.': 'このディレクトリのワークフローを一覧・表示・操作します。',
};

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
 *   onSwitchService: Have Columbina go on with a model of another service that is set up. Without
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
  const typed = draft.startsWith('/') && !/\s/.test(draft) ? draft.slice(1).toLowerCase() : null;
  const matching = typed === null ? [] : (hello?.commands ?? []).filter(command => command.name.startsWith(typed));
  const listOpen = matching.length > 0 && closedFor !== draft && !unavailable;
  const active = Math.min(chosen, matching.length - 1);
  // The list opens above the field, and may reach over the viewer of the studio.
  useOverlay(listOpen);
  useEffect(() => setChosen(0), [typed]);
  // Asked for from outside: the list opens again if it was closed, and on an empty field it
  // opens with every command. Whatever else is written stays as it is.
  useEffect(() => {
    if (commandsAsked === 0) return;
    setClosedFor(null);
    if (draft.trim() === '' && !running) onDraft('/');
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

  const submitting = useRef(false);
  const submit = async (now = false) => {
    if (!canSend || submitting.current) return;
    submitting.current = true;
    try {
      await (now ? onSend(draft, true) : onSend(draft));
    } finally {
      submitting.current = false;
    }
  };
  const fill = (name: string) => {
    onDraft(`/${name} `);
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
      : armed ? words.hint.escAgain
        : returned ? words.hint.returned
          : edited ? words.hint.talk.said.edited
          : declined && running ? words.hint.afterNo
            : attachments.length > 0 && isCommand(draft) ? words.hint.attachments.command
              : running && draft.trim().startsWith('/') ? words.hint.commandsWhenIdle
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
    void window.columbina?.workflowSettings?.()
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
  const queueBusy = useRef(false);
  const idOf = (entry: QueuedEntry) => `${entry.seq}:${entry.index ?? 0}`;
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
    // What was taken back comes into the field, where nothing is written there.
    if (text !== null && draft.trim() === '') {
      onDraft(text);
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
    setRewording(null);
    if (text.trim() === '' || text === messageText(entry.message)) return;
    await workspace.requeue(entry.seq!, entry.index ?? 0, text);
  });

  return <div className="composer-area" data-test="composer-area">
    {waiting.length > 0 && <ul className="queue" data-test="queue" aria-label={words.label.waiting}>
      {waiting.map(({ entry, queue }, index) => {
        const known = typeof entry.seq === 'number';
        const key = known ? idOf(entry) : String(index);
        if (known && rewording?.key === key) {
          return <li key={key} data-test="queued">
            <Pencil size={12} aria-hidden="true" />
            <input
              className="field queue-edit"
              value={rewording.text}
              aria-label={queueWords.field}
              spellCheck={false}
              autoFocus
              onChange={event => setRewording({ key, text: event.target.value })}
              onKeyDown={event => {
                if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                if (event.key === 'Enter') {
                  event.preventDefault();
                  void reword(entry, rewording.text);
                } else if (event.key === 'Escape') {
                  event.preventDefault();
                  event.stopPropagation();
                  setRewording(null);
                }
              }}
              onBlur={() => setRewording(null)}
              data-test="queue-edit"
            />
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
              onClick={() => setRewording({ key, text: messageText(entry.message) })}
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
          <span>{words.label.commands === '命令' ? (ZH_COMMAND_SUMMARIES[command.summary] ?? command.summary)
            : words.label.commands === 'コマンド' ? (JA_COMMAND_SUMMARIES[command.summary] ?? command.summary)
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
        onChange={event => { setClosedFor(null); onDraft(event.target.value); }}
        onKeyDown={onKeyDown}
        onPaste={event => {
          if (onPastePictures === undefined) return;
          // What comes with text, such as cells of a table that come as a picture too, is pasted as text.
          if (event.clipboardData.getData('text/plain') !== '') return;
          const pictures = Array.from(event.clipboardData.files).filter(file => PASTED_PICTURES.includes(file.type));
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
          title={words.label.commands}
          onClick={() => { setClosedFor(null); onDraft('/'); field.current?.focus(); }}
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
        <button type="submit" className="send" data-test="send" disabled={!canSend} aria-label={words.label.send} title={words.label.send}>
          <ArrowUp size={17} strokeWidth={2.2} />
        </button>
      </div>
    </form>
  </div>;
}
