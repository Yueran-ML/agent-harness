import type {
  EngineAnswer, EngineEvent, EngineOpened, Imported, LutExported, Monitor, PageMethod, PhotoExportParams, PhotoImported, PresetsExported,
  PresetsImported, RenderOptions, RenderStarted, StillsExported, StillsImported, ViewRect, WatermarkChosen,
} from './studio/engine';
import type { AiModelStood } from './studio/photoEngine';
import type { DeliverFolder, QueueAdded, QueueJobAsked, QueueNameAsked, QueueNamed, RenderJob, RenderPreset } from './studio/render/queue';
import type { TimelineChosen, TimelineExportAsked, TimelineExported, TimelineImportAsked, TimelineImported } from './studio/exchange/exchange';
import type { ThemeChoice, ThemeColors, ThemeId } from './themes';
import type {
  VoiceAnswer, VoiceEvent, VoiceJob, VoiceJobRunning, VoicePlaceAsked, VoiceSaveAsked, VoiceSayAsked, VoiceSettingsChange, VoiceTake,
} from './studio/voiceModel';

export interface ClaviluxBridge {
  /** The system that the application runs on, as Node names it: `win32`, `darwin` or `linux`. */
  platform: string;
  /**
   * Let the user choose a folder in the dialog of the system, which the shell titles in the
   * language that is named. Null if none was chosen.
   */
  selectFolder(asked: { language: string }): Promise<string | null>;
  getLocalMusic(): Promise<{ name: string; bytes: ArrayBuffer; mimeType: string } | null>;
  start(options: { cwd: string }): Promise<{ mode: 'mock' | 'service'; cwd: string }>;
  /** Start the service for a conversation that belongs to no project, in a folder that the shell names. */
  startChat(): Promise<{ mode: 'mock' | 'service'; cwd: string }>;
  send(line: string): void;
  onLine(listener: (line: string) => void): () => void;
  onClose(listener: (reason: string) => void): () => void;
  onShutdown(listener: () => void): () => void;
  /** Hear when the window goes into full screen, and out of it. Told of on macOS only. */
  zoom?(change?: -1 | 0 | 1): Promise<{ chosen: number; actual: number }>;
  onEditMenu?(listener: (action: 'cut' | 'copy' | 'paste' | 'selectAll' | 'delete' | 'undo' | 'redo') => void): () => void;
  editNative?(action: string): void;
  onOpenSettings?(listener: () => void): () => void;
  onStudioKey?(listener: (key: KeyboardEventInit) => void): () => void;
  onFullScreen(listener: (full: boolean) => void): () => void;
  /**
   * A key that the page did not take, of those that the menu of the window had (Ctrl with plus,
   * minus or 0, F11, and from source F12): the shell does what the menu did. Not on macOS, where
   * the menu keeps its keys. Whether it did anything.
   */
  leftKey(key: { key: string; code: string; control: boolean; shift: boolean; alt: boolean; meta: boolean }): Promise<boolean>;
  stop(): Promise<void>;
  /** Cancel the pending native close and restore the window so the workflow sheet is visible. */
  keepOpen(): Promise<void>;
  /** How much room the studio has in the page, in pixels of the page, or null where none is shown. */
  studioRoom?(room: { width: number; height: number; studioWidth: number; studioHeight: number } | null): void;
  /** Retry native shutdown after the page has confirmed and awaited workflow cleanup. */
  closeAfterRuns(): Promise<void>;
  /** Put the window away in the tray while workflows go on, calling off a close that waits. */
  toTray(): Promise<void>;
  /**
   * Draw the frame of the window in a theme, and open in it at the next start: one of the two, or
   * a theme of the user's own by its file, which the shell reads. It fails for one that cannot be used.
   */
  setTheme(theme: ThemeChoice): Promise<void>;
  /** The themes of the user's own, in a folder of their own. */
  themes: ThemesBridge;
  /** Tell the shell the language of the page, in which the menu of the tray speaks, and on macOS the menu of the application. */
  setLanguage(language: string): Promise<void>;
  /** Whether the application can start with the system, in the tray, and whether it does. */
  loginItem(): Promise<unknown>;
  /** Have the application start with the system, in the tray, or not. It answers as `loginItem`. */
  setLoginItem(on: boolean): Promise<unknown>;
  /** The last lines that the service wrote for errors. They are still there after it has ended. */
  serviceTail(): Promise<string[]>;
  /** Show the log of the service in its folder. */
  showLog(): Promise<void>;
  /** Tell the user of something while the window is in the background. False if the window is looked at. */
  notify(message: { title: string; body: string; target?: 'workflows' | 'schedules' | 'conversation'; id?: string }): Promise<boolean>;
  onNoticeOpen?(listener: (value: { target: 'workflows' | 'schedules' | 'conversation'; id?: string }) => void): () => void;
  /** The folders that were chosen at earlier times and are still there, the last one first. */
  recentProjects(): Promise<{ path: string; name: string }[]>;
  /** Choose one of the recent projects again. The answer is the folder to start in. */
  openRecent(folder: string): Promise<string>;
  /** Take a folder off the recent projects. Nothing of the folder itself is touched. */
  forgetRecent(folder: string): Promise<void>;
  /**
   * Whether two paths name the same folder, as the shell takes them. On macOS the shell asks the disk how it spells each, which
   * the page cannot do: two names that differ in the case of their letters, or in the form of their accents, are one folder
   * only where their volume takes them for one. Elsewhere the shell compares the paths as they are written, whatever the case
   * of their letters on Windows, and takes no separator off their end and turns no slash: the page asks `sameFolder` of
   * `work.ts` there, and not the shell. It fails where either is not a string.
   */
  sameFolder(one: string, other: string): Promise<boolean>;
  /**
   * What `clavilux setup --list` says: the services, and where the key of each comes from.
   * It holds no key. Null where the application does not run the service itself.
   */
  services(): Promise<unknown>;
  /**
   * What `clavilux setup --check` answers for one of the services that `services` named: the
   * models that it lists, asked for with the key that a session would send, or why it listed
   * none. No key comes this way.
   */
  listModels(service: string): Promise<unknown>;
  /**
   * What `clavilux balance --json` says of a service that the window was told of: how much money
   * the account of its key has left, that the service does not say, or why it could not be asked.
   * It holds no key.
   */
  balance(service: string): Promise<unknown>;
  /**
   * Have the model reason in a language from the next turn on, in every conversation, or in
   * whatever language suits it, for `none`. It fails where the choice cannot be kept.
   */
  revealExport?(file: string): Promise<void>;
  readReasoning?(): Promise<'zh' | 'en' | 'ja' | null>;
  setReasoningLanguage(language: 'zh' | 'en' | 'ja' | 'none'): Promise<unknown>;
  /**
   * Keep a model as the one of a service that `services` named, for the next start, with
   * `clavilux setup --from-stdin`. The key of the service stays as it is.
   */
  chooseModel(asked: { service: string; model: string }): Promise<unknown>;
  /**
   * Keep how hard the model of a service that `services` named is to think, for the next start,
   * with `clavilux setup --from-stdin`. All else that was chosen stays, and so does the service
   * that is in use. Ultra holds for one run, and is not kept.
   */
  chooseEffort(asked: { service: string; effort: string }): Promise<unknown>;
  /**
   * Let the user choose files to go with a message, in the dialog of the system, which the shell
   * titles in the language that is named. The answer names the files that the shell holds, by id,
   * name and size, and the others with why not. Null if none was chosen.
   */
  chooseAttachments(asked: { language: string }): Promise<unknown>;
  /** Hold files that were dropped on the window, as `chooseAttachments` does those that are chosen. */
  attachDropped(files: File[]): Promise<unknown>;
  /**
   * Hold pictures that were pasted, as `attachDropped` does files: PNG, JPEG, GIF or WebP, by
   * their kind and their bytes. They have no file, so the shell writes each into a folder of its
   * own first.
   */
  attachPasted(pictures: { type: string; bytes: ArrayBuffer }[]): Promise<unknown>;
  /**
   * What `clavilux schedules` answers with `--json`: the tasks that run at set times with
   * `list`, the task that was added with `add` or changed with `edit` (by its id, with every value
   * of the form again), and what was done with the others. A task runs in a folder that was chosen
   * in the dialog of the system; the folders of the tasks that are listed may be opened as projects.
   */
  schedules(asked: {
    what: 'list' | 'add' | 'edit' | 'remove' | 'enable' | 'disable';
    id?: string;
    task?: {
      name: string; cwd: string; prompt: string; every: 'minutes' | 'hour' | 'day' | 'week';
      minutes?: number; at?: string; weekday?: string; missed?: 'run' | 'skip';
    };
  }): Promise<unknown>;
  /**
   * What `clavilux worktrees` answers with `--json`, in the project of a folder that was chosen:
   * the worktrees of its tasks, or the one that was made, merged or removed. A worktree that is
   * named so may be started in as a project.
   */
  worktrees(asked: { what: 'list' | 'add' | 'merge' | 'remove'; cwd: string; name?: string; force?: boolean }): Promise<unknown>;
  /**
   * What `clavilux qq` answers with `--json` of the groups of the assistant in QQ: the groups,
   * with their names and how full their memories are; or a group named, its memory, or its memory
   * forgotten. An empty name takes the name away.
   */
  qqGroups(asked: { what: 'list' | 'name' | 'memory' | 'forget'; id?: string; name?: string }): Promise<unknown>;
  /** Let go of files that are held and are not to go with a message after all. */
  forgetAttachments(ids: string[]): Promise<void>;
  /**
   * Copy files that are held into the project, beside the other files that went with messages.
   * The answer names where each is now, from the folder of the project.
   */
  keepAttachments(ids: string[]): Promise<unknown>;
  /**
   * A picture that is held for a message, by its id, as an address of its own data (a `data:`
   * address), to be shown small. Null where it is of no kind that is shown, too large, or gone.
   */
  attachmentPicture(id: string): Promise<string | null>;
  /**
   * A picture that went with a message, where the message names it from the folder of the project
   * of the service (`.clavilux/attachments/<when>/<name>`), as `attachmentPicture` gives one. Null
   * for any other path, and where it cannot be shown.
   */
  keptPicture(where: string): Promise<string | null>;
  /**
   * Open the window in which a service is chosen and its key is given, and wait until it is
   * closed. This window is told whether something was stored or deleted there, and nothing of what.
   */
  setUpService(asked: { service: string | null; language: string }): Promise<{ changed: boolean }>;
  openExternal(url: string): Promise<void>;
  /**
   * The version of the application that runs, and whether it looks for newer ones: a package does, and a checkout does not;
   * with the folder of its licences and what it brings, which a package has and a checkout does not.
   */
  about(): Promise<unknown>;
  /** Open the folder of the licences and notices of the package in the files of the system. */
  openLicences(): Promise<void>;
  /**
   * Ask which release of the application is the newest: the version that comes after the one that
   * runs, with the page of its release, or none, or why that is not known. The shell takes an
   * answer of the last hour as it is, unless it is asked now.
   */
  updates(asked: { now: boolean }): Promise<unknown>;
  /**
   * What `clavilux login --status --json` says: who is signed in to GitHub, with the picture
   * as an address of data, and what Clavilux may reach; with `skipped`, whether the user said
   * on the first page that GitHub can wait. Null where the application does not run the service.
   */
  githubStatus(): Promise<unknown>;
  /**
   * Begin a sign-in to GitHub, in the place of one that runs. What it says comes as documents to
   * `onGitHub`: the code and the page to enter it on, then how it ended, then `{ ended: true }`.
   */
  githubSignIn(): Promise<void>;
  /** Stop the sign-in that runs, if one does. Nothing more is told of it. */
  githubCancel(): Promise<void>;
  /** What `clavilux logout github --json` says: whether anybody was signed in, and where the right is taken back. */
  githubSignOut(): Promise<unknown>;
  /** Say whether GitHub is to wait, so that the first page offers it no more, or again. */
  skipGitHub(skipped: boolean): Promise<void>;
  onGitHub(listener: (said: Record<string, unknown>) => void): () => void;
  /**
   * What `clavilux feishu --status --json` says: which app of Feishu is set up and how its
   * assistant is doing, without the App Secret. With `own`, whether this application runs the
   * assistant; with `on`, whether it starts it when it starts; with `ended`, how the last one that
   * it ran ended badly, or why it did not start. Null where the application does not run the service.
   */
  feishuStatus(): Promise<unknown>;
  /**
   * Start the assistant in Feishu, which then runs whenever the application runs, until it is
   * stopped. What it says of how it is doing comes as documents to `onFeishu`, and so does its end.
   * What it says by itself, such as its help, it says in the language of the page where it can.
   */
  feishuStart(asked: { language: string }): Promise<void>;
  /** Stop the assistant in Feishu that this application runs. It no longer starts with the application. */
  feishuStop(): Promise<void>;
  /** Stop the assistant in Feishu, and delete its app, its App Secret and whom it answered. */
  feishuForget(): Promise<unknown>;
  /** Show the log of the assistant in Feishu in its folder. */
  feishuLog(): Promise<void>;
  /**
   * Say whether the agent of the assistant in Feishu may change the files of its folder. One that
   * runs is stopped first and started again after. The answer is what the program kept, or why not.
   */
  feishuWritable(writable: boolean): Promise<unknown>;
  /** Open the folder of the assistant in Feishu, as the program names it. */
  openFeishuFolder(): Promise<void>;
  /**
   * Open the window in which the app of Feishu and its App Secret are given, and wait until it is
   * closed. This window is told whether an app was stored there, and nothing of it.
   */
  setUpFeishu(asked: { language: string }): Promise<{ changed: boolean }>;
  /**
   * Hear how the assistant in Feishu that the application runs is doing: its state, whether it is
   * paired, the code of pairing and what went wrong. Its end comes as `{ ended: true, code, said }`.
   */
  onFeishu(listener: (said: Record<string, unknown>) => void): () => void;
  /**
   * Choose the model that the assistant in Feishu asks and how hard it thinks, or follow what holds
   * for all with null. One that runs starts again for it. What the program answered comes back.
   */
  feishuThinking(asked: { model: string | null; effort: 'default' | 'off' | 'low' | 'high' | 'max' | null }): Promise<unknown>;
  /**
   * What `clavilux wecom --status --json` says: which bot of WeCom is set up and how its assistant
   * is doing, without the Secret, with what the shell adds as to `feishuStatus`.
   */
  wecomStatus(): Promise<unknown>;
  /** Start the assistant in WeCom, as `feishuStart` starts the one in Feishu. Its lines come to `onWecom`. */
  wecomStart(asked: { language: string }): Promise<void>;
  /** Stop the assistant in WeCom that this application runs. It no longer starts with the application. */
  wecomStop(): Promise<void>;
  /** Stop the assistant in WeCom, and delete its bot, its Secret and whom it answered. */
  wecomForget(): Promise<unknown>;
  /** Show the log of the assistant in WeCom in its folder. */
  wecomLog(): Promise<void>;
  /** Say whether the agent of the assistant in WeCom may change the files of its folder, as `feishuWritable` does. */
  wecomWritable(writable: boolean): Promise<unknown>;
  /** Open the folder of the assistant in WeCom, as the program names it. */
  openWecomFolder(): Promise<void>;
  /**
   * Open the window in which the bot of WeCom and its Secret are given, and wait until it is
   * closed. This window is told whether a bot was stored there, and nothing of it.
   */
  setUpWecom(asked: { language: string }): Promise<{ changed: boolean }>;
  /** Hear how the assistant in WeCom that the application runs is doing, as `onFeishu` does of the one in Feishu. */
  onWecom(listener: (said: Record<string, unknown>) => void): () => void;
  /**
   * Choose the model that the assistant in WeCom asks and how hard it thinks, or follow what holds
   * for all with null. One that runs starts again for it. What the program answered comes back.
   */
  wecomThinking(asked: { model: string | null; effort: 'default' | 'off' | 'low' | 'high' | 'max' | null }): Promise<unknown>;
  /**
   * What `clavilux qq --status --json` says: which bot of QQ is set up and how its assistant is
   * doing, without the AppSecret, with what the shell adds as to `feishuStatus`.
   */
  qqStatus(): Promise<unknown>;
  /** Start the assistant in QQ, as `feishuStart` starts the one in Feishu. Its lines come to `onQq`. */
  qqStart(asked: { language: string }): Promise<void>;
  /** Stop the assistant in QQ that this application runs. It no longer starts with the application. */
  qqStop(): Promise<void>;
  /** Stop the assistant in QQ, and delete its bot, its AppSecret and whom it answered. */
  qqForget(): Promise<unknown>;
  /** Show the log of the assistant in QQ in its folder. */
  qqLog(): Promise<void>;
  /** Open the folder of the assistant in QQ, as the program names it. */
  openQqFolder(): Promise<void>;
  /**
   * Open the window in which the bot of QQ and its AppSecret are given, and wait until it is
   * closed. This window is told whether a bot was stored there, and nothing of it.
   */
  setUpQq(asked: { language: string }): Promise<{ changed: boolean }>;
  /** Hear how the assistant in QQ that the application runs is doing, as `onFeishu` does of the one in Feishu. */
  onQq(listener: (said: Record<string, unknown>) => void): () => void;
  /**
   * Choose the model that the assistant in QQ asks and how hard it thinks, or follow what holds
   * for all with null. One that runs starts again for it. What the program answered comes back.
   */
  qqThinking(asked: { model: string | null; effort: 'default' | 'off' | 'low' | 'high' | 'max' | null }): Promise<unknown>;
  /**
   * The pets that can be chosen, the one that is, whether it shows, the folder for pets of the
   * user's own, and the file in which the service process tells what its task does.
   */
  pets(): Promise<PetChoices>;
  /** Show or hide the pet, or choose another one. */
  setPet(asked: { on?: boolean; chosen?: string }): Promise<void>;
  /** Open the folder for pets of the user's own, made where it is not there. */
  openPetsFolder(): Promise<void>;
  /** Hear that the pet was hidden from its own menu. */
  onPet(listener: (said: { on: boolean }) => void): () => void;
  /**
   * Whether the agent of a project may use the tools of video and photo (`on`), and whether the service of the project that
   * runs now was started with them (`now`; null where none runs, or a chat does). A change counts from the next start.
   */
  videoTools(): Promise<VideoTools>;
  /** Let the agent of a project use the tools of video and photo from the next start of the service, or not. It answers as `videoTools`. */
  setVideoTools(on: boolean): Promise<VideoTools>;
  /**
   * Whether the engine brings the DirectX Shader Compiler (on Windows), what the user chose of its terms (null: not asked yet),
   * and the terms to show. Until they are accepted, engines compile their shaders with FXC. A choice counts from the next start
   * of an engine.
   */
  dxc(): Promise<DxcTerms>;
  /** Accept or decline the terms of the DirectX Shader Compiler. Anything but `accepted` declines. It answers as `dxc`. */
  setDxc(choice: DxcChoice): Promise<DxcTerms>;
  /** The settings of workflows, as their file holds them. The service reads the file when it starts. */
  workflowSettings(): Promise<WorkflowSettingsRead>;
  /**
   * Write the settings of workflows whole, in place of those of the file. Only the keys of `WorkflowSettings` are taken, each of
   * its kind and within its bounds; anything else is refused, and so is writing over a file that was not written here.
   */
  setWorkflowSettings(settings: WorkflowSettings): Promise<WorkflowSettingsKept>;
  /** The engine of the studio, which edits the project of a folder and draws its viewer. */
  engine: EngineBridge;
}

/** What the page asks of an export of photos: what `photo.export` takes but the folder, which the shell asks for, and the language of its dialog. */
export type PhotoExportAsked = Omit<PhotoExportParams, 'folder' | 'revision'> & { language: string };

/** Renderer ownership of a call; carried by IPC, never passed to an engine method. */
export interface EngineCallContext { expectedSession: number }

/**
 * The engine of the studio, as the shell lets the page reach it. The page names no path to the
 * engine (media comes from the dialog of the system) and never attaches the view itself: it says
 * where the viewer lies, and the shell, which holds the handle of the window, makes the view there.
 */
export interface EngineBridge {
  /** Answer only a legacy receipt in the current open Studio workspace. */
  migrationDuck?(asked: {session: number; timeline: string; accept: boolean}): Promise<EngineAnswer<{timeline: string; duck_prompted: boolean; warnings?: string[]}>>;
  /**
   * Open a folder that was chosen in the dialog in the studio: its project is `.clavilux/studio`
   * there. The engine is started, or the one that has the project open (an agent's) is reached;
   * one of another folder is closed first, and one of this folder is kept. `opened` is told of
   * each time, also when it was kept.
   */
  open(cwd: string): Promise<EngineOpened>;
  /**
   * Call a method of the engine that the page may call (not `view.attach`, `view.detach` or
   * `media.import`). The answer holds the result, or the error as the engine gave it.
   */
  call(method: PageMethod, params?: Record<string, unknown>, context?: EngineCallContext): Promise<EngineAnswer>;
  /**
   * Let the user choose media in the dialog of the system, titled in the language that is named,
   * and import it into the project. The result is null where nothing was chosen.
   */
  /**
   * `stills`: raw files are taken in as stills (the Photo page). `rate`: the rate of the timeline that is shown, offered
   * first where a clip of CinemaDNG says none and its rate is asked.
   */
  missingMedia?(session: number): Promise<string[]>;
  relinkMedia?(asked: { session: number; ids: string[]; folder: boolean; language: string }): Promise<EngineAnswer<{ linked: string[]; failed: string[] } | null>>;
  cancelImport?(session: number): Promise<void>;
  importFiles(asked?: { language: string; folder?: boolean; files?: readonly File[]; session?: number; bin?: string; stills?: boolean; rate?: { num: number; den: number } }): Promise<EngineAnswer<Imported | null>>;
  /**
   * Import (Reference Manual 20, p. 3270): let the user choose pictures in the dialog of the system,
   * titled in the language that is named, and make each a still of the album named (`still.import`).
   * The result is null where nothing was chosen.
   */
  importStills(asked: { language: string; album?: string }): Promise<EngineAnswer<StillsImported | null>>;
  /**
   * Let the user choose a library of Apple Photos (a `.photoslibrary`, of macOS 10.15 or later) in
   * the dialog of the system, titled in the language named, and import it into the photos of the
   * project: its originals where they lie, Apple's renders of edits as the version `Apple 编辑`,
   * live videos, favourites as picks, keywords, titles, captions, times, places, and its albums
   * and folders as albums inside one another; its hidden photos and the names of its people as
   * keywords where they are asked for. It runs in batches, each one step to undo, and tells how
   * far it has come as `photo-import` events; a run again adds only what is new. The result is
   * null where nothing was chosen, and `{cancelled: true}` where `cancelPhotoImport` stopped it.
   */
  importAppleLibrary?(asked: { language: string; hidden?: boolean; people?: boolean }): Promise<EngineAnswer<PhotoImported | null>>;
  /**
   * Let the user choose a folder in the dialog and import its photos, and those of the folders
   * within it, with Apple's rules for its files: live photos, the edits `IMG_E1234` and
   * `(Edited)` as the version `Apple 编辑`, sidecars of XMP; its folders become albums unless
   * `albums` is false. As `importAppleLibrary` otherwise.
   */
  importPhotoFolder?(asked: { language: string; albums?: boolean }): Promise<EngineAnswer<PhotoImported | null>>;
  /** Stop the import of photos that runs: what it did stays. False where none runs. */
  cancelPhotoImport?(): Promise<boolean>;
  /**
   * Export (p. 3271): let the user choose a place and type a name in Save As, and write each still
   * named there, its picture and its grade, prefixed by that name (`still.export`). Files that are
   * there already are not replaced. The result is null where nothing was chosen.
   */
  exportStills(asked: { language: string; stills: string[] }): Promise<EngineAnswer<StillsExported | null>>;
  /**
   * Generate LUT (Reference Manual 20, p. 3413): let the user choose a file in Save As, `name`
   * suggested, and bake the grade named (or its node) into a cube of `size` points there
   * (`grade.export_lut`). The result is null where nothing was chosen.
   */
  exportLut(asked: { language: string; grade: Record<string, string>; size: 17 | 33 | 65; node?: string; frame?: number; name?: string }): Promise<EngineAnswer<LutExported | null>>;
  /**
   * Import Timeline (Reference Manual 20, p. 1191): let the user choose the file of a timeline (`.otio`, `.otioz`, `.edl`, `.fcpxml`,
   * `.fcpxmld`, `.xml`) in the dialog of the system, titled in the language named. The file is answered as a word that only the
   * shell can use (`importTimeline`), with its name without its ending and what it is, as its name says: the page is never told
   * where it is. The result is null where nothing was chosen.
   */
  chooseTimeline?(asked: { language: string }): Promise<EngineAnswer<TimelineChosen | null>>;
  /**
   * Add the timeline of the file that was chosen last (`chooseTimeline`) to the project, with the media that it is cut from
   * (`timeline.import`): one step to undo. Of an EDL, the rate that it is counted at, the number of the first frame of its
   * timeline, and whether the CDL of each clip is put as the first node of its grade. The answer tells what was not carried.
   */
  importTimeline?(asked: TimelineImportAsked): Promise<EngineAnswer<TimelineImported>>;
  /**
   * Export Timeline (Reference Manual 20, p. 4091): let the user choose a file in Save As, `name` suggested, with the ending of the
   * format, and write the timeline named there as that format (`timeline.export`); with `luts`, a folder is asked for after it,
   * where the grade of each graded clip is baked into a LUT; where LUTs of those names are there, the shell asks once, naming
   * them, before they are replaced. The answer tells what the file does not carry. The result is null where nothing was chosen
   * or the LUTs were not to be replaced.
   */
  exportTimeline?(asked: TimelineExportAsked): Promise<EngineAnswer<TimelineExported | null>>;
  /**
   * Let the user choose a file of presets of the Photo page in the dialog of the system, titled in the language named, and keep
   * each preset of it as a new preset of the user's (`photo_presets.import`). The result is null where nothing was chosen.
   */
  importPhotoPresets?(asked: { language: string }): Promise<EngineAnswer<PresetsImported | null>>;
  /**
   * Let the user choose a file in Save As, `name` suggested, and write the presets of the Photo page named there
   * (`photo_presets.export`); Save As asks before a file is replaced. The result is null where nothing was chosen.
   */
  exportPhotoPresets?(asked: { language: string; presets: string[]; name?: string }): Promise<EngineAnswer<PresetsExported | null>>;
  /**
   * Export photos (PROTOCOL.md, "Exporting photos"): let the user choose a folder in the dialog of the system, titled in the language
   * named, and write the photos named there as `photo.export` writes them, as a job of the queue of exports that `render.progress`
   * tells of (`kind` `photos`) and `render.cancel` cancels. The page names no folder. The result is null where none was chosen.
   */
  exportPhotos?(asked: PhotoExportAsked): Promise<EngineAnswer<{ job: string } | null>>;
  /**
   * Choose an export destination in Save As and start rendering. Existing outputs are not replaced;
   * of an export of each clip as a file of its own, the shell asks before the videos that are there
   * are replaced, and the export is cancelled without a yes.
   */
  render(options: RenderOptions): Promise<EngineAnswer<RenderStarted>>;
  /**
   * Let the user choose the picture of a watermark in the dialog of the system, titled in the
   * language named. The result names the picture for `burn_in.watermark.image` of `render`, which
   * takes no path; null where nothing was chosen.
   */
  chooseWatermark?(asked: { language: string }): Promise<EngineAnswer<WatermarkChosen | null>>;
  // --- The Deliver page (plan of phase 5, T11). ---
  /**
   * Let the user choose the folder that the jobs of the Deliver page render into, in the dialog of the system, titled in the
   * language named. The result names the folder for `addToQueue` and `changeQueueJob`, which take no path, and says its path to
   * read; null where none was chosen.
   */
  chooseDeliverFolder?(asked: { language: string }): Promise<EngineAnswer<DeliverFolder | null>>;
  /**
   * Add 1 to 64 jobs to the render queue (`render.queue.add`), into the folder named as `chooseDeliverFolder` named it, or one
   * that the shell asks for now. Each job is what `render` may ask and no more, with the name of its file and its extension. The
   * engine refuses a file that is there unless the job says `replace`. Null where the dialog was canceled.
   */
  addToQueue?(asked: { language: string; folder?: string | null; utc_offset?: number; jobs: QueueJobAsked[] }): Promise<EngineAnswer<QueueAdded | null>>;
  /**
   * Change a job of the queue that waits (`render.queue.change`): its name, the name of its preset, and with `change` its settings
   * whole. Its folder is the one named as `chooseDeliverFolder` named it, else the one that it has.
   */
  changeQueueJob?(asked: { job: string; folder?: string | null; name?: string; preset?: string; change?: QueueJobAsked }): Promise<EngineAnswer<RenderJob>>;
  /**
   * What a job would write, were it added now (`render.queue.name`): the name of its file with its variables filled, the names of
   * its files, which of them are there, and the job of the queue that writes one of them. The job is put into the folder named as
   * `chooseDeliverFolder` named it, else into the one of the job that is being changed (`editing`); with neither, the name alone is
   * worked out. No path either way.
   */
  nameQueueJob?(asked: QueueNameAsked): Promise<EngineAnswer<QueueNamed>>;
  /**
   * Show the file of a job of the render queue in its folder (of photos and of a job of clips, open their folder), by the id of
   * the job: the file that the queue of the engine says it wrote, or writes. False where there is no such file.
   */
  revealQueueJob?(job: string): Promise<boolean>;
  /** Let the user choose a file of render presets in the dialog of the system, and read it (`render.presets.import`). Null where none was chosen. */
  importRenderPresets?(asked: { language: string }): Promise<EngineAnswer<{ imported: RenderPreset[] } | null>>;
  /** Let the user choose a file in Save As, `name` suggested, and write the render presets named there (`render.presets.export`). Null where none was chosen. */
  exportRenderPresets?(asked: { language: string; presets: string[]; name?: string }): Promise<EngineAnswer<{ path: string; presets: number } | null>>;
  // --- The end of the Deliver page. ---
  /**
   * Show the file that an export of this window wrote in the folder that holds it, in the file
   * manager of the system. False where the shell knows of no such file.
   */
  reveal(job: string): Promise<boolean>;
  /**
   * Open LUT Folder (Reference Manual 20, p. 3409): show a root of LUTs that `luts.list` gave in
   * the file manager of the system. The shell asks the engine for its roots again and opens the
   * folder only where it is one of them and is there; false where it is not.
   */
  openPluginFolder?(): Promise<boolean>;
  openLutFolder(folder: string): Promise<boolean>;
  // --- The text files of the AI tools (spec of the video AI round, §17.1). ---
  /**
   * Let the user choose a text file in the dialog of the system, titled in the language named, of a kind: the script of
   * IntelliScript (`.txt`), subtitles to import (`.srt`, `.vtt`), or the cuts of the Scene Detect window (`.json`). The shell reads
   * it: UTF-8, or UTF-16 with its byte order mark, at most 16 MiB (refused as `too_large`, or `not_text`). The page is given its name
   * and its text, never where it lies. The result is null where nothing was chosen.
   */
  chooseTextFile?(asked: { language: string; kind: 'script' | 'subtitles' | 'scene_cuts' }): Promise<EngineAnswer<{ name: string; text: string } | null>>;
  /**
   * Save As: let the user choose a place for a text file of a kind, `name` offered (with its ending, where it is one of the kind's),
   * and have the shell write `text` there as UTF-8: a transcription (`.txt`), subtitles (`.srt`, `.vtt`), or the cuts of the Scene
   * Detect window (`.json`). Save As asks before a file is replaced. The result is where it was written; null where nothing was chosen.
   */
  saveTextFile?(asked: { language: string; kind: 'transcript' | 'subtitles' | 'scene_cuts'; name: string; text: string }): Promise<EngineAnswer<{ path: string } | null>>;
  // --- The AI models (spec of the photo tiers, §12.7). ---
  /**
   * Download every file of a model or a runtime, named by its id, that is not in place, its licence files among them: from the
   * hosts that the registry names, into the folder of AI on this computer, each checked by its size and SHA-256 as it comes, and the
   * entry then checked again by the engine (`ai.verify`). With a `device`, only the files of that device and those of none (spec of
   * the video AI round, §8.5). How far it has come and how it ended is told among the events of the engine (`ModelDownloadEvent`).
   * An entry that holds a file of no SHA-256 is refused before anything is fetched (reason `unpinned`), and so is one that names
   * another host (`host`) or a place outside the folder of AI (`path`), and one whose files left to fetch do not fit on the volume
   * with 1 GiB to spare (`disk_space`). The answer is how the entry stands, as `ai.verify` says it (null where no engine could say).
   */
  downloadModel?(model: string, options?: { device?: 'cpu' | 'gpu' }): Promise<EngineAnswer<AiModelStood | null>>;
  /** Cancel the download of a model or a runtime that runs: its part is deleted. False where none runs. */
  activeDownloads?(): Promise<Omit<ModelDownloadEvent, 'kind' | 'session'>[]>;
  cancelModelDownload?(model: string): Promise<boolean>;
  /**
   * Let the user choose files of a model or a runtime in the dialog of the system, titled in the language of the page, and have the
   * engine take each in as the file of its name (`ai.import`). The answer is how the entry stands after the last of them, or the
   * first refusal; null where nothing was chosen.
   */
  importModel?(model: string): Promise<EngineAnswer<AiModelStood | null>>;
  /** Open the licence that came with a model or a runtime with the viewer of the system. False where it is not there. */
  openModelLicence?(model: string): Promise<boolean>;
  /** The voice of Breeze TTS 2, which the program installs into WSL and runs (`VoiceBridge`). */
  voice?: VoiceBridge;
  /**
   * Say where the viewer lies, in device pixels from the corner of the client area. The view is
   * made there once an engine is open, and moved there as it changes.
   */
  viewRect(rect: ViewRect, monitor: Monitor): Promise<void>;
  /** Hide the view while something of the page lies over the viewer, and show it again after. */
  viewShow(shown: boolean, monitor: Monitor): Promise<void>;
  /**
   * The floating window of the video scopes of the Color page (Reference Manual 20, pp. 3007–3008,
   * 3018–3019): opened where `open`, at `bounds` where they are on a display, and told whether the
   * timeline viewer has something loaded and the language to speak; closed otherwise. The window
   * reaches the engine for its own scopes alone. As it is closed by itself, the page is told
   * `scopes-window` with `open: false`.
   */
  scopesWindow(asked: { open: boolean; loaded?: boolean; language?: string; bounds?: { x: number; y: number; width: number; height: number } | null }): Promise<{ open: boolean }>;
  /** Close the engine of the studio. One that this application started ends. */
  close(): Promise<void>;
  /** Hear what the engine tells, and how it stands, in order. */
  onEvent(listener: (event: EngineEvent) => void): () => void;
}

/**
 * The voice of Breeze TTS 2, through `clavilux voice …` of the program, which owns Breeze: its status and settings (the answers of
 * `status` and `settings`, and of `voices`, are read by the page field by field: `voiceStatusOf`, `savedVoicesOf`), its install
 * (once the licence is accepted, `settings({licence_accepted: true})`; a run again goes on where the last stopped), its server, the
 * saved voices, and takes. A take is written by the shell into the folder `Voiceover` beside the project of the studio and named to
 * the page by a word (`take`); the page names a clip of a recording by its media, never a file. How an install, a start and a take
 * go is told as `VoiceEvent`s; a job is cancelled by its name, and one of a kind runs at a time (`running`).
 */
export interface VoiceBridge {
  status(): Promise<VoiceAnswer>;
  settings(changes: VoiceSettingsChange): Promise<VoiceAnswer>;
  install(): Promise<VoiceAnswer>;
  start(): Promise<VoiceAnswer>;
  stop(): Promise<VoiceAnswer>;
  /** Stop the server and delete the install (some 7 GB). Refused (`running`) while a job runs. */
  uninstall(): Promise<VoiceAnswer>;
  voices(): Promise<VoiceAnswer>;
  saveVoice(asked: VoiceSaveAsked): Promise<VoiceAnswer>;
  deleteVoice(name: string): Promise<VoiceAnswer>;
  /** Make a take of the text: refused as `clone_unconfirmed` where it clones a recording and `confirmed_clone` is not true. */
  say(asked: VoiceSayAsked): Promise<VoiceAnswer<VoiceTake>>;
  /** Cancel a job that runs: whether one did. */
  cancel(job: VoiceJob): Promise<boolean>;
  /** The jobs that run, each with how far it has come. */
  jobs(): Promise<VoiceJobRunning[]>;
  /** The bytes of a take, a WAV, to listen to; null where it is gone. */
  take(take: string): Promise<Uint8Array | null>;
  /** Place a take at a frame of a timeline, on a audio track or a new one: its file taken in as media and laid there, one step. */
  place(asked: VoicePlaceAsked): Promise<EngineAnswer>;
  /** Open the licence of the weights of Breeze TTS 2 in the browser of the system. */
  openLicence(): Promise<void>;
  onEvent(listener: (event: VoiceEvent) => void): () => void;
}

/**
 * How a download of a model or a runtime goes (`downloadModel`), as the shell tells it among the events of the engine: the file
 * that is being fetched, its bytes so far and in all (null where neither the registry nor the server says how many), and how it
 * stands; why it failed, where it failed. Told of whatever project is open: the models are this computer's.
 */
export interface ModelDownloadEvent {
  kind: 'model-download';
  session: number | null;
  model: string;
  file: string | null;
  received: number;
  total: number | null;
  state: 'running' | 'done' | 'failed' | 'cancelled';
  reason?: string;
  doneOfModel?: number;
  totalOfModel?: number;
  need?: number;
  free?: number;
}

/** A pet that can be chosen. */
export interface PetChoice {
  key: string;
  name: string;
  description: string;
  /** Whether it comes with the application, or is one of the user's own. */
  origin: 'builtin' | 'user';
}

export interface PetChoices {
  rejected?: { name: string; reason: string }[];
  on: boolean;
  chosen: string | null;
  pets: PetChoice[];
  folder: string;
  stateFile: string;
}

/** What the user chose of the terms of the DirectX Shader Compiler. */
export type DxcChoice = 'accepted' | 'declined';

/** The DirectX Shader Compiler that the engine brings, what the user chose of its terms, and the terms (Markdown). */
export interface DxcTerms {
  brought: boolean;
  choice: DxcChoice | null;
  terms: string | null;
}

/** Whether the agent of a project may use the tools of video and photo, and whether the service that runs now was started so. */
export interface VideoTools {
  on: boolean;
  now: boolean | null;
}

/**
 * The settings of workflows of the user, by the names that their file gives them. One that is left out is the program's own:
 * workflows and the keyword on, no heavy command, no quiet hours, caps of USD 20, a ceiling of 1000000 tokens where prices
 * are unknown, no other service, 10 agents as the usual number, and no bound of a run's own on agents at once.
 */
export interface WorkflowSettings {
  /** Whether a workflow can be run at all. */
  enabled?: boolean;
  /** Whether the keyword `ultracode` in a task turns Ultracode on for it. */
  keyword?: boolean;
  /** Patterns of commands of the shell, as a rule writes them, that workflow agents run one at a time. */
  heavy?: string[];
  /** `HH:MM-HH:MM` in local time, in which no workflow agent begins; null for none. */
  quiet_hours?: string | null;
  /** The cap of spending of a run and the runs that resume it, by currency. */
  caps?: Record<string, number>;
  /** The cap of spending of all runs of a task, by currency. */
  task_caps?: Record<string, number>;
  /** The ceiling of tokens where a price is unknown. */
  fallback_tokens?: number;
  /** Services besides the conversation's own that a script may name for its agents. */
  allowed_services?: string[];
  /** How many agents the instructions take as usual. */
  guideline?: number;
  /** How many agents of a run work at once, at most; null for no bound of its own. */
  concurrent?: number | null;
}

/** The settings of workflows that were written here, or that there is no file yet (`none`). */
export interface WorkflowSettingsKept {
  state: 'none' | 'kept';
  /** The file, in the home of the program. */
  file: string;
  settings: WorkflowSettings;
}

/** The settings of workflows as their file holds them: or a file of another kind, as one written by hand, which is not shown. */
export type WorkflowSettingsRead = WorkflowSettingsKept | { state: 'other'; file: string };

/** Why a file of the folder of the themes cannot be used as a theme. */
export type ThemeFault = 'filename' | 'json' | 'version' | 'base' | 'name' | 'colors' | 'size' | 'unreadable';

/** A colour of a file that was left out: under a name that a theme does not have, or not in hex. */
export interface ThemeLeftOut {
  key: string;
  why: 'unknown' | 'value';
}

/** A theme of the user's own as the shell read its file, known by the name of the file. */
export type ThemeEntry =
  | { id: string; usable: true; name: string; base: ThemeId; colors: ThemeColors; problems: ThemeLeftOut[] }
  | { id: string; usable: false; why: ThemeFault };

/** What came of a file that was chosen to be imported: nothing where none was chosen. */
export type ThemeImported =
  | null
  | { imported: false; why: ThemeFault }
  | { imported: true; id: string; name: string; problems: ThemeLeftOut[] };

/** The themes of the user's own, as the shell keeps them. The page names no path. */
export interface ThemesBridge {
  /** The folder of the themes, and every theme in it as it was read. */
  list(): Promise<{ folder: string; themes: ThemeEntry[] }>;
  /** Keep a theme: in its own file where it has one, else in a new one named after it. The answer is what was kept. */
  save(theme: { id: string | null; name: string; base: ThemeId; colors: ThemeColors }): Promise<Extract<ThemeEntry, { usable: true }>>;
  /** Move the file of a theme to the trash of the system. */
  remove(id: string): Promise<void>;
  /** Have the user choose a file, and keep it as a theme where it can be one. */
  importFile(asked: { language: string }): Promise<ThemeImported>;
  /** Write a theme where the user says in Save As. Whether it was written. */
  exportFile(asked: { id: string; language: string }): Promise<boolean>;
  /** Open the folder of the themes, made where it is not there. */
  openFolder(): Promise<void>;
  /** Draw the bar of the window in two colours in hex while a theme is being made. */
  previewBar(bar: { color: string; symbolColor: string }): Promise<void>;
  /** Hear that something in the folder of the themes changed. */
  onChanged(listener: () => void): () => void;
}

declare global {
  interface Window { clavilux?: ClaviluxBridge }
}
