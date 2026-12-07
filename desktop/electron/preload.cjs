const { contextBridge, ipcRenderer, webUtils } = require('electron');
/** The ids of files that go with a message, and nothing else that came with them. */
const idsOf = (ids) => (Array.isArray(ids) ? ids.filter((id) => typeof id === 'string') : []);
/** The `audio` of an export as the page gave it, its fields one by one, and nothing else that came with them. */
const fieldsOf = (value, fields) => (value === null || typeof value !== 'object' || Array.isArray(value) ? value
  : Object.fromEntries(fields.filter((field) => value[field] !== undefined).map((field) => [field, value[field]])));
const soundOf = (audio) => {
  const sound = fieldsOf(audio, ['bus', 'buses', 'split_channels', 'rate', 'codec', 'bitrate', 'normalize']);
  if (sound === audio) return sound;
  // The list of buses is copied, as the list of subtitle tracks is.
  const copied = Array.isArray(sound.buses) ? { ...sound, buses: [...sound.buses] } : sound;
  return copied.normalize === undefined ? copied : { ...copied, normalize: fieldsOf(copied.normalize, ['standard', 'target', 'mode']) };
};
/**
 * What an export asks beside its codec, quality and sound (the picture, the subtitles, what is
 * burned in, each clip as a file), its fields one by one where they are given, and nothing else
 * that came with them: the main process checks each, and what is no such thing goes over as it is,
 * for it to refuse.
 */
const PLACE = ['anchor', 'x', 'y', 'size', 'opacity'];
const deliverOf = (options) => {
  if (options === null || typeof options !== 'object' || Array.isArray(options)) return {};
  const deliver = fieldsOf(options, ['profile', 'alpha', 'size', 'bitrate', 'keyframe_interval', 'b_frames', 'encoder', 'start_timecode', 'use_render_cache', 'rate', 'rate_conversion',
    'subtitle_formats', 'burn_in', 'mode', 'clips', 'hdr']);
  const inner = (field, fields) => { if (deliver[field] !== undefined) deliver[field] = fieldsOf(deliver[field], fields); };
  inner('size', ['width', 'height', 'scaling']);
  inner('bitrate', ['average', 'max']);
  inner('rate', ['num', 'den']);
  inner('clips', ['tracks', 'handles', 'name']);
  inner('burn_in', ['watermark', 'data']);
  inner('hdr', ['light', 'vivid']);
  if (Array.isArray(deliver.subtitle_formats)) deliver.subtitle_formats = [...deliver.subtitle_formats];
  if (Array.isArray(deliver.clips?.tracks)) deliver.clips.tracks = [...deliver.clips.tracks];
  const burn = deliver.burn_in;
  if (burn !== null && typeof burn === 'object' && !Array.isArray(burn)) {
    if (burn.watermark !== undefined) burn.watermark = fieldsOf(burn.watermark, ['image', 'text', ...PLACE]);
    if (burn.data !== undefined) burn.data = fieldsOf(burn.data, ['timecode', 'source_timecode', 'clip_name', 'frame', 'text', 'background', ...PLACE]);
  }
  return deliver;
};
/** What an export is asked for by, as `render` of the bridge hands it on: its fields one by one, and nothing else that came with them. */
const exportOf = (options) => ({
  timeline: options?.timeline, codec: options?.codec, quality: options?.quality,
  subtitle_tracks: Array.isArray(options?.subtitle_tracks) ? [...options.subtitle_tracks] : options?.subtitle_tracks,
  range: options?.range === undefined ? undefined : { from: options.range?.from, to: options.range?.to },
  // The sound alone (`video: null`), and the sound of the export, its fields one by one: the
  // main process checks both, and lets nothing else through.
  ...(options?.video === undefined ? {} : { video: options.video }),
  ...(options?.audio === undefined ? {} : { audio: soundOf(options.audio) }),
  // Phase 5 (Deliver): the picture, the subtitles, what is burned in, each clip as a file, and the HDR.
  ...deliverOf(options),
});
/** A job of the render queue as the Deliver page asks for it: its export, the name of its file and its extension, and what else is said of it. */
const queueJobOf = (job) => (job === null || typeof job !== 'object' || Array.isArray(job) ? job : {
  options: exportOf(job.options), file: job.file, extension: job.extension,
  ...(job.replace === undefined ? {} : { replace: job.replace }),
  ...(job.name === undefined ? {} : { name: job.name }),
  ...(job.preset === undefined ? {} : { preset: job.preset }),
});
const subscribe = (channel, callback) => {
  const listener = (_event, value) => callback(value);
  ipcRenderer.on(channel, listener);
  return () => ipcRenderer.removeListener(channel, listener);
};
contextBridge.exposeInMainWorld('columbina', {
  // Where the page draws the bar of the window, and which keys it names, go by the system.
  platform: process.platform,
  selectFolder: (asked) => ipcRenderer.invoke('columbina:select-folder', { language: asked?.language }),
  getLocalMusic: () => ipcRenderer.invoke('columbina:local-music'),
  start: (options) => ipcRenderer.invoke('columbina:start', { cwd: options?.cwd }),
  startChat: () => ipcRenderer.invoke('columbina:start-chat'),
  send: (line) => ipcRenderer.send('columbina:send', line),
  onLine: (callback) => subscribe('columbina:line', callback),
  onClose: (callback) => subscribe('columbina:closed', callback),
  onShutdown: (callback) => subscribe('columbina:shutdown', callback),
  onFullScreen: (callback) => subscribe('columbina:full-screen', callback),
  // A key that the page left, of those that the menu had: the shell does what the menu did.
  leftKey: (key) => ipcRenderer.invoke('columbina:left-key', {
    key: key?.key, code: key?.code, control: key?.control === true, shift: key?.shift === true, alt: key?.alt === true, meta: key?.meta === true,
  }),
  stop: () => ipcRenderer.invoke('columbina:stop'),
  keepOpen: () => ipcRenderer.invoke('columbina:keep-open'),
  closeAfterRuns: () => ipcRenderer.invoke('columbina:close-after-runs'),
  toTray: () => ipcRenderer.invoke('columbina:to-tray'),
  setTheme: (theme) => ipcRenderer.invoke('columbina:set-theme', theme),
  // The themes of the user's own. The shell checks everything that the page hands over of them.
  themes: {
    list: () => ipcRenderer.invoke('columbina:themes'),
    save: (theme) => ipcRenderer.invoke('columbina:theme-save', {
      id: theme?.id, name: theme?.name, base: theme?.base,
      colors: theme?.colors !== null && typeof theme?.colors === 'object' ? { ...theme.colors } : theme?.colors,
    }),
    remove: (id) => ipcRenderer.invoke('columbina:theme-delete', id),
    importFile: (asked) => ipcRenderer.invoke('columbina:theme-import', { language: asked?.language }),
    exportFile: (asked) => ipcRenderer.invoke('columbina:theme-export', { id: asked?.id, language: asked?.language }),
    openFolder: () => ipcRenderer.invoke('columbina:theme-folder'),
    previewBar: (bar) => ipcRenderer.invoke('columbina:theme-preview', { color: bar?.color, symbolColor: bar?.symbolColor }),
    onChanged: (callback) => subscribe('columbina:themes', callback),
  },
  setLanguage: (language) => ipcRenderer.invoke('columbina:set-language', language),
  loginItem: () => ipcRenderer.invoke('columbina:login-item'),
  setLoginItem: (on) => ipcRenderer.invoke('columbina:set-login-item', on === true),
  serviceTail: () => ipcRenderer.invoke('columbina:service-tail'),
  showLog: () => ipcRenderer.invoke('columbina:show-log'),
  notify: (message) => ipcRenderer.invoke('columbina:notify', { title: message?.title, body: message?.body }),
  recentProjects: () => ipcRenderer.invoke('columbina:recent-projects'),
  openRecent: (folder) => ipcRenderer.invoke('columbina:open-recent', folder),
  forgetRecent: (folder) => ipcRenderer.invoke('columbina:forget-recent', typeof folder === 'string' ? folder : ''),
  // Whether two paths name one folder: on macOS only the disk can say it, and the shell asks it. What is no string is refused there.
  sameFolder: (one, other) => ipcRenderer.invoke('columbina:same-folder', one, other),
  services: () => ipcRenderer.invoke('columbina:services'),
  listModels: (service) => ipcRenderer.invoke('columbina:models', service),
  balance: (service) => ipcRenderer.invoke('columbina:balance', service),
  setReasoningLanguage: (language) => ipcRenderer.invoke('columbina:reasoning-language', language),
  chooseModel: (asked) => ipcRenderer.invoke('columbina:choose-model', { service: asked?.service, model: asked?.model }),
  chooseEffort: (asked) => ipcRenderer.invoke('columbina:choose-effort', { service: asked?.service, effort: asked?.effort }),
  chooseAttachments: (asked) => ipcRenderer.invoke('columbina:choose-attachments', { language: asked?.language }),
  // Where a file that was dropped lies is found here, from the file itself. The page hands over
  // the files and never names a path: a file that a page makes up has none, and is left out.
  attachDropped: (files) => ipcRenderer.invoke('columbina:attach-paths', Array.from(files ?? [], (file) => {
    try {
      return webUtils.getPathForFile(file);
    } catch {
      return '';
    }
  }).filter((found) => typeof found === 'string' && found !== '')),
  // A picture that was pasted has no file: its bytes go over, with its kind.
  attachPasted: (pictures) => ipcRenderer.invoke('columbina:attach-pasted', Array.from(
    Array.isArray(pictures) ? pictures : [],
    (picture) => ({ type: picture?.type, bytes: picture?.bytes }),
  )),
  schedules: (asked) => ipcRenderer.invoke('columbina:schedules', {
    what: asked?.what, id: asked?.id, task: asked?.task === undefined ? undefined : { ...asked.task },
  }),
  worktrees: (asked) => ipcRenderer.invoke('columbina:worktrees', {
    what: asked?.what, cwd: asked?.cwd, name: asked?.name, force: asked?.force === true,
  }),
  qqGroups: (asked) => ipcRenderer.invoke('columbina:qq-groups', { what: asked?.what, id: asked?.id, name: asked?.name }),
  forgetAttachments: (ids) => ipcRenderer.invoke('columbina:forget-attachments', idsOf(ids)),
  keepAttachments: (ids) => ipcRenderer.invoke('columbina:keep-attachments', idsOf(ids)),
  attachmentPicture: (id) => ipcRenderer.invoke('columbina:attachment-picture', typeof id === 'string' ? id : ''),
  keptPicture: (where) => ipcRenderer.invoke('columbina:kept-picture', typeof where === 'string' ? where : ''),
  setUpService: (asked) => ipcRenderer.invoke('columbina:set-up-service', { service: asked?.service, language: asked?.language }),
  openExternal: (url) => ipcRenderer.invoke('columbina:open-external', url),
  about: () => ipcRenderer.invoke('columbina:about'),
  openLicences: () => ipcRenderer.invoke('columbina:open-licences'),
  updates: (asked) => ipcRenderer.invoke('columbina:updates', { now: asked?.now === true }),
  githubStatus: () => ipcRenderer.invoke('columbina:github-status'),
  githubSignIn: () => ipcRenderer.invoke('columbina:github-sign-in'),
  githubCancel: () => ipcRenderer.invoke('columbina:github-cancel'),
  githubSignOut: () => ipcRenderer.invoke('columbina:github-sign-out'),
  skipGitHub: (skipped) => ipcRenderer.invoke('columbina:skip-github', skipped === true),
  onGitHub: (callback) => subscribe('columbina:github', callback),
  feishuStatus: () => ipcRenderer.invoke('columbina:feishu-status'),
  feishuStart: (asked) => ipcRenderer.invoke('columbina:feishu-start', { language: asked?.language }),
  feishuStop: () => ipcRenderer.invoke('columbina:feishu-stop'),
  feishuForget: () => ipcRenderer.invoke('columbina:feishu-forget'),
  feishuLog: () => ipcRenderer.invoke('columbina:feishu-log'),
  feishuWritable: (writable) => ipcRenderer.invoke('columbina:feishu-writable', writable === true),
  openFeishuFolder: () => ipcRenderer.invoke('columbina:feishu-folder'),
  setUpFeishu: (asked) => ipcRenderer.invoke('columbina:set-up-feishu', { language: asked?.language }),
  onFeishu: (callback) => subscribe('columbina:feishu', callback),
  feishuThinking: (asked) => ipcRenderer.invoke('columbina:feishu-thinking', { model: asked?.model ?? null, effort: asked?.effort ?? null }),
  wecomStatus: () => ipcRenderer.invoke('columbina:wecom-status'),
  wecomStart: (asked) => ipcRenderer.invoke('columbina:wecom-start', { language: asked?.language }),
  wecomStop: () => ipcRenderer.invoke('columbina:wecom-stop'),
  wecomForget: () => ipcRenderer.invoke('columbina:wecom-forget'),
  wecomLog: () => ipcRenderer.invoke('columbina:wecom-log'),
  wecomWritable: (writable) => ipcRenderer.invoke('columbina:wecom-writable', writable === true),
  openWecomFolder: () => ipcRenderer.invoke('columbina:wecom-folder'),
  setUpWecom: (asked) => ipcRenderer.invoke('columbina:set-up-wecom', { language: asked?.language }),
  onWecom: (callback) => subscribe('columbina:wecom', callback),
  wecomThinking: (asked) => ipcRenderer.invoke('columbina:wecom-thinking', { model: asked?.model ?? null, effort: asked?.effort ?? null }),
  qqStatus: () => ipcRenderer.invoke('columbina:qq-status'),
  qqStart: (asked) => ipcRenderer.invoke('columbina:qq-start', { language: asked?.language }),
  qqStop: () => ipcRenderer.invoke('columbina:qq-stop'),
  qqForget: () => ipcRenderer.invoke('columbina:qq-forget'),
  qqLog: () => ipcRenderer.invoke('columbina:qq-log'),
  openQqFolder: () => ipcRenderer.invoke('columbina:qq-folder'),
  setUpQq: (asked) => ipcRenderer.invoke('columbina:set-up-qq', { language: asked?.language }),
  onQq: (callback) => subscribe('columbina:qq', callback),
  qqThinking: (asked) => ipcRenderer.invoke('columbina:qq-thinking', { model: asked?.model ?? null, effort: asked?.effort ?? null }),
  pets: () => ipcRenderer.invoke('columbina:pets'),
  setPet: (asked) => ipcRenderer.invoke('columbina:set-pet', { on: asked?.on, chosen: asked?.chosen }),
  openPetsFolder: () => ipcRenderer.invoke('columbina:open-pets-folder'),
  onPet: (callback) => subscribe('columbina:pet', callback),
  // Whether the agent of a project may use the tools of video and photo. Only a yes turns them on.
  videoTools: () => ipcRenderer.invoke('columbina:video-tools'),
  setVideoTools: (on) => ipcRenderer.invoke('columbina:set-video-tools', on === true),
  // The terms of the DirectX Shader Compiler that the engine brings: only the two answers are handed on.
  dxc: () => ipcRenderer.invoke('columbina:dxc'),
  setDxc: (choice) => ipcRenderer.invoke('columbina:set-dxc', choice === 'accepted' ? 'accepted' : 'declined'),
  // The settings of workflows. The shell checks all of what the page hands over, and refuses any other key.
  workflowSettings: () => ipcRenderer.invoke('columbina:workflow-settings'),
  setWorkflowSettings: (settings) => ipcRenderer.invoke('columbina:set-workflow-settings', settings),
  // The engine of the studio. The page names no path to it and holds no handle of the window:
  // media comes from the dialog of the system, and the view is made by the shell.
  engine: {
    migrationDuck: (asked) => ipcRenderer.invoke('columbina:migration-duck', { session: asked?.session, timeline: asked?.timeline, accept: asked?.accept }),
    open: (cwd) => ipcRenderer.invoke('columbina:engine-open', { cwd }),
    call: (method, params, context) => ipcRenderer.invoke('columbina:engine-call', {
      method, params, ...(context?.expectedSession === undefined ? {} : { expectedSession: context.expectedSession }),
    }),
    importFiles: (asked) => ipcRenderer.invoke('columbina:engine-import', {
      language: asked?.language, ...(asked?.bin === undefined ? {} : { bin: asked.bin }),
      ...(asked?.stills === true ? { stills: true } : {}), ...(asked?.rate === undefined ? {} : { rate: asked.rate }),
    }),
    // Stills of the Gallery come from pictures chosen in the dialog of the system, and go where Save As says.
    importStills: (asked) => ipcRenderer.invoke('columbina:engine-still-import', { language: asked?.language, ...(asked?.album === undefined ? {} : { album: asked.album }) }),
    // Photos come from a library or a folder chosen in the dialog of the system; how far the
    // import has come is told among the events of the engine (`photo-import`).
    importAppleLibrary: (asked) => ipcRenderer.invoke('columbina:engine-import-apple-library', {
      language: asked?.language, hidden: asked?.hidden === true, people: asked?.people === true,
    }),
    importPhotoFolder: (asked) => ipcRenderer.invoke('columbina:engine-import-photo-folder', { language: asked?.language, albums: asked?.albums !== false }),
    cancelPhotoImport: () => ipcRenderer.invoke('columbina:engine-cancel-photo-import'),
    exportStills: (asked) => ipcRenderer.invoke('columbina:engine-still-export', {
      language: asked?.language, stills: Array.isArray(asked?.stills) ? [...asked.stills] : asked?.stills,
    }),
    // Presets of the Photo page: read from a file chosen in the dialog of the system, and written where Save As says.
    importPhotoPresets: (asked) => ipcRenderer.invoke('columbina:engine-photo-presets-import', { language: asked?.language }),
    exportPhotoPresets: (asked) => ipcRenderer.invoke('columbina:engine-photo-presets-export', {
      language: asked?.language, presets: Array.isArray(asked?.presets) ? [...asked.presets] : asked?.presets, name: asked?.name,
    }),
    // Generate LUT: the grade and the size the page names, the file chosen in Save As.
    exportLut: (asked) => ipcRenderer.invoke('columbina:engine-export-lut', {
      language: asked?.language, grade: asked?.grade, size: asked?.size, node: asked?.node, frame: asked?.frame, name: asked?.name,
    }),
    // The exchange of a timeline with other editors: the file of an import is chosen in the dialog of the system and named to the
    // page by a word that is worth nothing but in the shell, and an export is written where Save As says. No path either way.
    chooseTimeline: (asked) => ipcRenderer.invoke('columbina:engine-choose-timeline', { language: asked?.language }),
    importTimeline: (asked) => ipcRenderer.invoke('columbina:engine-import-timeline', {
      file: asked?.file, name: asked?.name, rate: asked?.rate === undefined ? undefined : { num: asked.rate?.num, den: asked.rate?.den },
      start: asked?.start, cdl: asked?.cdl,
    }),
    exportTimeline: (asked) => ipcRenderer.invoke('columbina:engine-export-timeline', {
      language: asked?.language, timeline: asked?.timeline, format: asked?.format, track: asked?.track, cdl: asked?.cdl, luts: asked?.luts,
      name: asked?.name, flatten: asked?.flatten,
    }),
    // Photos: written into a folder that the shell asks for in the dialog of the system, as `photo.export` takes them; the page names
    // no folder.
    exportPhotos: (asked) => ipcRenderer.invoke('columbina:engine-photo-export', {
      language: asked?.language, photos: Array.isArray(asked?.photos) ? [...asked.photos] : asked?.photos, format: asked?.format,
      quality: asked?.quality, bits: asked?.bits, space: asked?.space,
      size: asked?.size === undefined || asked.size === null ? asked?.size
        : { mode: asked.size.mode, pixels: asked.size.pixels, width: asked.size.width, height: asked.size.height, percent: asked.size.percent },
      enlarge: asked?.enlarge, strip_gps: asked?.strip_gps, name: asked?.name, suffix: asked?.suffix, overwrite: asked?.overwrite,
      retouched_flag: asked?.retouched_flag,
    }),
    render: (options) => ipcRenderer.invoke('columbina:engine-render', {
      ...exportOf(options), language: options?.language, name: options?.name,
      // The extension that Save As offers first: that of a preset of Quick Export.
      ...(typeof options?.extension === 'string' ? { extension: options.extension } : {}),
    }),
    // --- The Deliver page (plan of phase 5, T11): the folder of its films is chosen in the dialog of the system, and named by the shell. ---
    chooseDeliverFolder: (asked) => ipcRenderer.invoke('columbina:engine-deliver-folder', { language: asked?.language }),
    addToQueue: (asked) => ipcRenderer.invoke('columbina:engine-queue-add', {
      language: asked?.language, folder: asked?.folder, utc_offset: asked?.utc_offset,
      jobs: Array.isArray(asked?.jobs) ? asked.jobs.map(queueJobOf) : asked?.jobs,
    }),
    changeQueueJob: (asked) => ipcRenderer.invoke('columbina:engine-queue-change', {
      job: asked?.job, folder: asked?.folder,
      ...(asked?.name === undefined ? {} : { name: asked.name }),
      ...(asked?.preset === undefined ? {} : { preset: asked.preset }),
      ...(asked?.change === undefined ? {} : { change: queueJobOf(asked.change) }),
    }),
    // What a job would write, were it added now: the job as `addToQueue` hands one on, the folder by the name of the shell, and no path.
    nameQueueJob: (asked) => ipcRenderer.invoke('columbina:engine-queue-name', {
      folder: asked?.folder, utc_offset: asked?.utc_offset, job: queueJobOf(asked?.job),
      ...(asked?.editing === undefined ? {} : { editing: asked.editing }),
    }),
    revealQueueJob: (job) => ipcRenderer.invoke('columbina:engine-queue-reveal', { job }),
    importRenderPresets: (asked) => ipcRenderer.invoke('columbina:engine-render-presets-import', { language: asked?.language }),
    exportRenderPresets: (asked) => ipcRenderer.invoke('columbina:engine-render-presets-export', {
      language: asked?.language, presets: Array.isArray(asked?.presets) ? [...asked.presets] : asked?.presets, name: asked?.name,
    }),
    // --- The end of the Deliver page. ---
    // The picture of a watermark: chosen in the dialog of the system, and named by the shell.
    chooseWatermark: (asked) => ipcRenderer.invoke('columbina:engine-watermark', { language: asked?.language }),
    reveal: (job) => ipcRenderer.invoke('columbina:engine-reveal', { job }),
    // A root of LUTs that `luts.list` gave, which the shell opens only if the engine lists it.
    openLutFolder: (folder) => ipcRenderer.invoke('columbina:engine-open-lut-folder', { path: folder }),
    // The text files of the AI tools: read from a file chosen in the dialog of the system, and written where Save As says. The page
    // names the kind, and to write the name that Save As offers and the text; no path either way.
    chooseTextFile: (asked) => ipcRenderer.invoke('columbina:engine-choose-text-file', { language: asked?.language, kind: asked?.kind }),
    saveTextFile: (asked) => ipcRenderer.invoke('columbina:engine-save-text-file', {
      language: asked?.language, kind: asked?.kind, name: asked?.name, text: asked?.text,
    }),
    // The AI models: a model or a runtime named by its id, and the device whose files are fetched; no file, no address and no
    // folder. How a download goes is told among the events of the engine (`model-download`); a file is imported from the dialog of
    // the system.
    downloadModel: (model, options) => ipcRenderer.invoke('columbina:models-download', {
      model, ...(options?.device === undefined ? {} : { device: options.device }),
    }),
    cancelModelDownload: (model) => ipcRenderer.invoke('columbina:models-cancel', { model }),
    importModel: (model) => ipcRenderer.invoke('columbina:models-import', { model }),
    openModelLicence: (model) => ipcRenderer.invoke('columbina:models-licence', { model }),
    viewRect: (rect, monitor) => ipcRenderer.invoke('columbina:engine-view-rect', {
      monitor, x: rect?.x, y: rect?.y, width: rect?.width, height: rect?.height,
    }),
    viewShow: (shown, monitor) => ipcRenderer.invoke('columbina:engine-view-show', { monitor, shown: shown === true }),
    // The floating window of the video scopes: opened, told whether the viewer has something loaded, and closed.
    scopesWindow: (asked) => ipcRenderer.invoke('columbina:engine-scopes-window', {
      open: asked?.open === true, loaded: asked?.loaded === true, language: asked?.language,
      bounds: asked?.bounds === undefined || asked.bounds === null ? undefined
        : { x: asked.bounds.x, y: asked.bounds.y, width: asked.bounds.width, height: asked.bounds.height },
    }),
    close: () => ipcRenderer.invoke('columbina:engine-close'),
    onEvent: (callback) => subscribe('columbina:engine-event', callback),
  },
});
