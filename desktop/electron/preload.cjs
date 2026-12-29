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
/** What the page asks of the voice, its fields one by one, and of a recording its media, its range and its transcript alone. */
const voiceAskedOf = (asked, fields) => {
  const given = fieldsOf(asked, fields);
  if (given === null || typeof given !== 'object' || Array.isArray(given) || given.reference === undefined) return given;
  return { ...given, reference: fieldsOf(given.reference, ['media', 'start', 'end', 'transcript']) };
};
const subscribe = (channel, callback) => {
  const listener = (_event, value) => callback(value);
  ipcRenderer.on(channel, listener);
  return () => ipcRenderer.removeListener(channel, listener);
};
contextBridge.exposeInMainWorld('clavilux', {
  // Where the page draws the bar of the window, and which keys it names, go by the system.
  platform: process.platform,
  selectFolder: (asked) => ipcRenderer.invoke('clavilux:select-folder', { language: asked?.language }),
  getLocalMusic: () => ipcRenderer.invoke('clavilux:local-music'),
  start: (options) => ipcRenderer.invoke('clavilux:start', { cwd: options?.cwd }),
  startChat: () => ipcRenderer.invoke('clavilux:start-chat'),
  send: (line) => ipcRenderer.send('clavilux:send', line),
  onLine: (callback) => subscribe('clavilux:line', callback),
  onClose: (callback) => subscribe('clavilux:closed', callback),
  onShutdown: (callback) => subscribe('clavilux:shutdown', callback),
  zoom: (change) => ipcRenderer.invoke('clavilux:zoom', change),
  onEditMenu: (callback) => subscribe('clavilux:edit-menu', callback),
  editNative: (method) => ipcRenderer.send('clavilux:edit-native', method),
  onOpenSettings: (callback) => subscribe('clavilux:open-settings', callback),
  onStudioKey: (callback) => subscribe('clavilux:studio-key', callback),
  onFullScreen: (callback) => subscribe('clavilux:full-screen', callback),
  // A key that the page left, of those that the menu had: the shell does what the menu did.
  leftKey: (key) => ipcRenderer.invoke('clavilux:left-key', {
    key: key?.key, code: key?.code, control: key?.control === true, shift: key?.shift === true, alt: key?.alt === true, meta: key?.meta === true,
  }),
  // How much room the studio has in the page, or null where none is shown: the shell zooms the window out where it is too little.
  studioRoom: (room) => ipcRenderer.send('clavilux:studio-room', room === null ? null : {
    width: Number(room?.width), height: Number(room?.height), studioWidth: Number(room?.studioWidth), studioHeight: Number(room?.studioHeight),
  }),
  stop: () => ipcRenderer.invoke('clavilux:stop'),
  keepOpen: () => ipcRenderer.invoke('clavilux:keep-open'),
  closeAfterRuns: () => ipcRenderer.invoke('clavilux:close-after-runs'),
  toTray: () => ipcRenderer.invoke('clavilux:to-tray'),
  setTheme: (theme) => ipcRenderer.invoke('clavilux:set-theme', theme),
  // The themes of the user's own. The shell checks everything that the page hands over of them.
  themes: {
    list: () => ipcRenderer.invoke('clavilux:themes'),
    save: (theme) => ipcRenderer.invoke('clavilux:theme-save', {
      id: theme?.id, name: theme?.name, base: theme?.base,
      colors: theme?.colors !== null && typeof theme?.colors === 'object' ? { ...theme.colors } : theme?.colors,
    }),
    remove: (id) => ipcRenderer.invoke('clavilux:theme-delete', id),
    importFile: (asked) => ipcRenderer.invoke('clavilux:theme-import', { language: asked?.language }),
    exportFile: (asked) => ipcRenderer.invoke('clavilux:theme-export', { id: asked?.id, language: asked?.language }),
    openFolder: () => ipcRenderer.invoke('clavilux:theme-folder'),
    previewBar: (bar) => ipcRenderer.invoke('clavilux:theme-preview', { color: bar?.color, symbolColor: bar?.symbolColor }),
    onChanged: (callback) => subscribe('clavilux:themes', callback),
  },
  setLanguage: (language) => ipcRenderer.invoke('clavilux:set-language', language),
  loginItem: () => ipcRenderer.invoke('clavilux:login-item'),
  setLoginItem: (on) => ipcRenderer.invoke('clavilux:set-login-item', on === true),
  serviceTail: () => ipcRenderer.invoke('clavilux:service-tail'),
  showLog: () => ipcRenderer.invoke('clavilux:show-log'),
  notify: (message) => ipcRenderer.invoke('clavilux:notify', { title: message?.title, body: message?.body, target: message?.target, id: message?.id }),
  onNoticeOpen: (callback) => subscribe('clavilux:notice-open', callback),
  recentProjects: () => ipcRenderer.invoke('clavilux:recent-projects'),
  openRecent: (folder) => ipcRenderer.invoke('clavilux:open-recent', folder),
  forgetRecent: (folder) => ipcRenderer.invoke('clavilux:forget-recent', typeof folder === 'string' ? folder : ''),
  // Whether two paths name one folder: on macOS only the disk can say it, and the shell asks it. What is no string is refused there.
  sameFolder: (one, other) => ipcRenderer.invoke('clavilux:same-folder', one, other),
  services: () => ipcRenderer.invoke('clavilux:services'),
  listModels: (service) => ipcRenderer.invoke('clavilux:models', service),
  balance: (service) => ipcRenderer.invoke('clavilux:balance', service),
  revealExport: (file) => ipcRenderer.invoke('clavilux:reveal-export', file),
  readReasoning: () => ipcRenderer.invoke('clavilux:read-reasoning'),
  setReasoningLanguage: (language) => ipcRenderer.invoke('clavilux:reasoning-language', language),
  chooseModel: (asked) => ipcRenderer.invoke('clavilux:choose-model', { service: asked?.service, model: asked?.model }),
  chooseEffort: (asked) => ipcRenderer.invoke('clavilux:choose-effort', { service: asked?.service, effort: asked?.effort }),
  chooseAttachments: (asked) => ipcRenderer.invoke('clavilux:choose-attachments', { language: asked?.language }),
  // Where a file that was dropped lies is found here, from the file itself. The page hands over
  // the files and never names a path: a file that a page makes up has none, and is left out.
  attachDropped: (files) => ipcRenderer.invoke('clavilux:attach-paths', Array.from(files ?? [], (file) => {
    try {
      return webUtils.getPathForFile(file);
    } catch {
      return '';
    }
  }).filter((found) => typeof found === 'string' && found !== '')),
  // A picture that was pasted has no file: its bytes go over, with its kind.
  attachPasted: (pictures) => ipcRenderer.invoke('clavilux:attach-pasted', Array.from(
    Array.isArray(pictures) ? pictures : [],
    (picture) => ({ type: picture?.type, bytes: picture?.bytes }),
  )),
  schedules: (asked) => ipcRenderer.invoke('clavilux:schedules', {
    what: asked?.what, id: asked?.id, task: asked?.task === undefined ? undefined : { ...asked.task },
  }),
  worktrees: (asked) => ipcRenderer.invoke('clavilux:worktrees', {
    what: asked?.what, cwd: asked?.cwd, name: asked?.name, force: asked?.force === true,
  }),
  qqGroups: (asked) => ipcRenderer.invoke('clavilux:qq-groups', { what: asked?.what, id: asked?.id, name: asked?.name }),
  forgetAttachments: (ids) => ipcRenderer.invoke('clavilux:forget-attachments', idsOf(ids)),
  keepAttachments: (ids) => ipcRenderer.invoke('clavilux:keep-attachments', idsOf(ids)),
  attachmentPicture: (id) => ipcRenderer.invoke('clavilux:attachment-picture', typeof id === 'string' ? id : ''),
  keptPicture: (where) => ipcRenderer.invoke('clavilux:kept-picture', typeof where === 'string' ? where : ''),
  setUpService: (asked) => ipcRenderer.invoke('clavilux:set-up-service', { service: asked?.service, language: asked?.language }),
  openExternal: (url) => ipcRenderer.invoke('clavilux:open-external', url),
  about: () => ipcRenderer.invoke('clavilux:about'),
  openLicences: () => ipcRenderer.invoke('clavilux:open-licences'),
  updates: (asked) => ipcRenderer.invoke('clavilux:updates', { now: asked?.now === true }),
  githubStatus: () => ipcRenderer.invoke('clavilux:github-status'),
  githubSignIn: () => ipcRenderer.invoke('clavilux:github-sign-in'),
  githubCancel: () => ipcRenderer.invoke('clavilux:github-cancel'),
  githubSignOut: () => ipcRenderer.invoke('clavilux:github-sign-out'),
  skipGitHub: (skipped) => ipcRenderer.invoke('clavilux:skip-github', skipped === true),
  onGitHub: (callback) => subscribe('clavilux:github', callback),
  feishuStatus: () => ipcRenderer.invoke('clavilux:feishu-status'),
  feishuStart: (asked) => ipcRenderer.invoke('clavilux:feishu-start', { language: asked?.language }),
  feishuStop: () => ipcRenderer.invoke('clavilux:feishu-stop'),
  feishuForget: () => ipcRenderer.invoke('clavilux:feishu-forget'),
  feishuLog: () => ipcRenderer.invoke('clavilux:feishu-log'),
  feishuWritable: (writable) => ipcRenderer.invoke('clavilux:feishu-writable', writable === true),
  openFeishuFolder: () => ipcRenderer.invoke('clavilux:feishu-folder'),
  setUpFeishu: (asked) => ipcRenderer.invoke('clavilux:set-up-feishu', { language: asked?.language }),
  onFeishu: (callback) => subscribe('clavilux:feishu', callback),
  feishuThinking: (asked) => ipcRenderer.invoke('clavilux:feishu-thinking', { model: asked?.model ?? null, effort: asked?.effort ?? null }),
  wecomStatus: () => ipcRenderer.invoke('clavilux:wecom-status'),
  wecomStart: (asked) => ipcRenderer.invoke('clavilux:wecom-start', { language: asked?.language }),
  wecomStop: () => ipcRenderer.invoke('clavilux:wecom-stop'),
  wecomForget: () => ipcRenderer.invoke('clavilux:wecom-forget'),
  wecomLog: () => ipcRenderer.invoke('clavilux:wecom-log'),
  wecomWritable: (writable) => ipcRenderer.invoke('clavilux:wecom-writable', writable === true),
  openWecomFolder: () => ipcRenderer.invoke('clavilux:wecom-folder'),
  setUpWecom: (asked) => ipcRenderer.invoke('clavilux:set-up-wecom', { language: asked?.language }),
  onWecom: (callback) => subscribe('clavilux:wecom', callback),
  wecomThinking: (asked) => ipcRenderer.invoke('clavilux:wecom-thinking', { model: asked?.model ?? null, effort: asked?.effort ?? null }),
  qqStatus: () => ipcRenderer.invoke('clavilux:qq-status'),
  qqStart: (asked) => ipcRenderer.invoke('clavilux:qq-start', { language: asked?.language }),
  qqStop: () => ipcRenderer.invoke('clavilux:qq-stop'),
  qqForget: () => ipcRenderer.invoke('clavilux:qq-forget'),
  qqLog: () => ipcRenderer.invoke('clavilux:qq-log'),
  openQqFolder: () => ipcRenderer.invoke('clavilux:qq-folder'),
  setUpQq: (asked) => ipcRenderer.invoke('clavilux:set-up-qq', { language: asked?.language }),
  onQq: (callback) => subscribe('clavilux:qq', callback),
  qqThinking: (asked) => ipcRenderer.invoke('clavilux:qq-thinking', { model: asked?.model ?? null, effort: asked?.effort ?? null }),
  pets: () => ipcRenderer.invoke('clavilux:pets'),
  setPet: (asked) => ipcRenderer.invoke('clavilux:set-pet', { on: asked?.on, chosen: asked?.chosen }),
  openPetsFolder: () => ipcRenderer.invoke('clavilux:open-pets-folder'),
  onPet: (callback) => subscribe('clavilux:pet', callback),
  // Whether the agent of a project may use the tools of video and photo. Only a yes turns them on.
  videoTools: () => ipcRenderer.invoke('clavilux:video-tools'),
  setVideoTools: (on) => ipcRenderer.invoke('clavilux:set-video-tools', on === true),
  // The terms of the DirectX Shader Compiler that the engine brings: only the two answers are handed on.
  dxc: () => ipcRenderer.invoke('clavilux:dxc'),
  setDxc: (choice) => ipcRenderer.invoke('clavilux:set-dxc', choice === 'accepted' ? 'accepted' : 'declined'),
  // The settings of workflows. The shell checks all of what the page hands over, and refuses any other key.
  workflowSettings: () => ipcRenderer.invoke('clavilux:workflow-settings'),
  setWorkflowSettings: (settings) => ipcRenderer.invoke('clavilux:set-workflow-settings', settings),
  // The engine of the studio. The page names no path to it and holds no handle of the window:
  // media comes from the dialog of the system, and the view is made by the shell.
  engine: {
    migrationDuck: (asked) => ipcRenderer.invoke('clavilux:migration-duck', { session: asked?.session, timeline: asked?.timeline, accept: asked?.accept }),
    open: (cwd) => ipcRenderer.invoke('clavilux:engine-open', { cwd }),
    call: (method, params, context) => ipcRenderer.invoke('clavilux:engine-call', {
      method, params, ...(context?.expectedSession === undefined ? {} : { expectedSession: context.expectedSession }),
    }),
    missingMedia: (session) => ipcRenderer.invoke('clavilux:engine-missing-media', session),
    relinkMedia: (asked) => ipcRenderer.invoke('clavilux:engine-relink-media', {
      session: asked?.session, ids: asked?.ids, folder: asked?.folder, language: asked?.language,
    }),
    cancelImport: (session) => ipcRenderer.invoke('clavilux:engine-import-cancel', session),
    importFiles: (asked) => ipcRenderer.invoke('clavilux:engine-import', {
      ...(asked?.folder === true ? { folder: true } : {}),
      // Resolve native File handles here. A path string supplied by the renderer is never accepted.
      ...(asked?.files ? { dropped: Array.from(asked.files, file => webUtils.getPathForFile(file)).filter(Boolean), session: asked.session } : {}),
      language: asked?.language, ...(asked?.bin === undefined ? {} : { bin: asked.bin }),
      ...(asked?.stills === true ? { stills: true } : {}), ...(asked?.rate === undefined ? {} : { rate: asked.rate }),
    }),
    // Stills of the Gallery come from pictures chosen in the dialog of the system, and go where Save As says.
    importStills: (asked) => ipcRenderer.invoke('clavilux:engine-still-import', { language: asked?.language, ...(asked?.album === undefined ? {} : { album: asked.album }) }),
    // Photos come from a library or a folder chosen in the dialog of the system; how far the
    // import has come is told among the events of the engine (`photo-import`).
    importAppleLibrary: (asked) => ipcRenderer.invoke('clavilux:engine-import-apple-library', {
      language: asked?.language, hidden: asked?.hidden === true, people: asked?.people === true,
    }),
    importPhotoFolder: (asked) => ipcRenderer.invoke('clavilux:engine-import-photo-folder', { language: asked?.language, albums: asked?.albums !== false }),
    cancelPhotoImport: () => ipcRenderer.invoke('clavilux:engine-cancel-photo-import'),
    exportStills: (asked) => ipcRenderer.invoke('clavilux:engine-still-export', {
      language: asked?.language, stills: Array.isArray(asked?.stills) ? [...asked.stills] : asked?.stills,
    }),
    // Presets of the Photo page: read from a file chosen in the dialog of the system, and written where Save As says.
    importPhotoPresets: (asked) => ipcRenderer.invoke('clavilux:engine-photo-presets-import', { language: asked?.language }),
    exportPhotoPresets: (asked) => ipcRenderer.invoke('clavilux:engine-photo-presets-export', {
      language: asked?.language, presets: Array.isArray(asked?.presets) ? [...asked.presets] : asked?.presets, name: asked?.name,
    }),
    // Generate LUT: the grade and the size the page names, the file chosen in Save As.
    exportLut: (asked) => ipcRenderer.invoke('clavilux:engine-export-lut', {
      language: asked?.language, grade: asked?.grade, size: asked?.size, node: asked?.node, frame: asked?.frame, name: asked?.name,
    }),
    // The exchange of a timeline with other editors: the file of an import is chosen in the dialog of the system and named to the
    // page by a word that is worth nothing but in the shell, and an export is written where Save As says. No path either way.
    chooseTimeline: (asked) => ipcRenderer.invoke('clavilux:engine-choose-timeline', { language: asked?.language }),
    importTimeline: (asked) => ipcRenderer.invoke('clavilux:engine-import-timeline', {
      file: asked?.file, name: asked?.name, rate: asked?.rate === undefined ? undefined : { num: asked.rate?.num, den: asked.rate?.den },
      start: asked?.start, cdl: asked?.cdl,
    }),
    exportTimeline: (asked) => ipcRenderer.invoke('clavilux:engine-export-timeline', {
      language: asked?.language, timeline: asked?.timeline, format: asked?.format, track: asked?.track, cdl: asked?.cdl, luts: asked?.luts,
      name: asked?.name, flatten: asked?.flatten,
    }),
    // Photos: written into a folder that the shell asks for in the dialog of the system, as `photo.export` takes them; the page names
    // no folder.
    exportPhotos: (asked) => ipcRenderer.invoke('clavilux:engine-photo-export', {
      language: asked?.language, photos: Array.isArray(asked?.photos) ? [...asked.photos] : asked?.photos, format: asked?.format,
      quality: asked?.quality, bits: asked?.bits, space: asked?.space,
      size: asked?.size === undefined || asked.size === null ? asked?.size
        : { mode: asked.size.mode, pixels: asked.size.pixels, width: asked.size.width, height: asked.size.height, percent: asked.size.percent },
      enlarge: asked?.enlarge, strip_gps: asked?.strip_gps, name: asked?.name, suffix: asked?.suffix, overwrite: asked?.overwrite,
      retouched_flag: asked?.retouched_flag,
    }),
    render: (options) => ipcRenderer.invoke('clavilux:engine-render', {
      ...exportOf(options), language: options?.language, name: options?.name,
      // The extension that Save As offers first: that of a preset of Quick Export.
      ...(typeof options?.extension === 'string' ? { extension: options.extension } : {}),
    }),
    // --- The Deliver page (plan of phase 5, T11): the folder of its films is chosen in the dialog of the system, and named by the shell. ---
    chooseDeliverFolder: (asked) => ipcRenderer.invoke('clavilux:engine-deliver-folder', { language: asked?.language }),
    addToQueue: (asked) => ipcRenderer.invoke('clavilux:engine-queue-add', {
      language: asked?.language, folder: asked?.folder, utc_offset: asked?.utc_offset,
      jobs: Array.isArray(asked?.jobs) ? asked.jobs.map(queueJobOf) : asked?.jobs,
    }),
    changeQueueJob: (asked) => ipcRenderer.invoke('clavilux:engine-queue-change', {
      job: asked?.job, folder: asked?.folder,
      ...(asked?.name === undefined ? {} : { name: asked.name }),
      ...(asked?.preset === undefined ? {} : { preset: asked.preset }),
      ...(asked?.change === undefined ? {} : { change: queueJobOf(asked.change) }),
    }),
    // What a job would write, were it added now: the job as `addToQueue` hands one on, the folder by the name of the shell, and no path.
    nameQueueJob: (asked) => ipcRenderer.invoke('clavilux:engine-queue-name', {
      folder: asked?.folder, utc_offset: asked?.utc_offset, job: queueJobOf(asked?.job),
      ...(asked?.editing === undefined ? {} : { editing: asked.editing }),
    }),
    revealQueueJob: (job) => ipcRenderer.invoke('clavilux:engine-queue-reveal', { job }),
    importRenderPresets: (asked) => ipcRenderer.invoke('clavilux:engine-render-presets-import', { language: asked?.language }),
    exportRenderPresets: (asked) => ipcRenderer.invoke('clavilux:engine-render-presets-export', {
      language: asked?.language, presets: Array.isArray(asked?.presets) ? [...asked.presets] : asked?.presets, name: asked?.name,
    }),
    // --- The end of the Deliver page. ---
    // The picture of a watermark: chosen in the dialog of the system, and named by the shell.
    chooseWatermark: (asked) => ipcRenderer.invoke('clavilux:engine-watermark', { language: asked?.language }),
    reveal: (job) => ipcRenderer.invoke('clavilux:engine-reveal', { job }),
    // A root of LUTs that `luts.list` gave, which the shell opens only if the engine lists it.
    openPluginFolder: () => ipcRenderer.invoke('clavilux:engine-open-plugin-folder'),
    openLutFolder: (folder) => ipcRenderer.invoke('clavilux:engine-open-lut-folder', { path: folder }),
    // The text files of the AI tools: read from a file chosen in the dialog of the system, and written where Save As says. The page
    // names the kind, and to write the name that Save As offers and the text; no path either way.
    chooseTextFile: (asked) => ipcRenderer.invoke('clavilux:engine-choose-text-file', { language: asked?.language, kind: asked?.kind }),
    saveTextFile: (asked) => ipcRenderer.invoke('clavilux:engine-save-text-file', {
      language: asked?.language, kind: asked?.kind, name: asked?.name, text: asked?.text,
    }),
    // The AI models: a model or a runtime named by its id, and the device whose files are fetched; no file, no address and no
    // folder. How a download goes is told among the events of the engine (`model-download`); a file is imported from the dialog of
    // the system.
    downloadModel: (model, options) => ipcRenderer.invoke('clavilux:models-download', {
      model, ...(options?.device === undefined ? {} : { device: options.device }),
    }),
    activeDownloads: () => ipcRenderer.invoke('clavilux:models-active'),
    cancelModelDownload: (model) => ipcRenderer.invoke('clavilux:models-cancel', { model }),
    importModel: (model) => ipcRenderer.invoke('clavilux:models-import', { model }),
    openModelLicence: (model) => ipcRenderer.invoke('clavilux:models-licence', { model }),
    // The voice of Breeze TTS 2: what is said and with which voice, in the page's words; a clip by its media and a take by the word
    // that the shell named it with, never a path. How an install, a start and a take go is told on a channel of its own.
    voice: {
      status: () => ipcRenderer.invoke('clavilux:voice-status'),
      settings: (changes) => ipcRenderer.invoke('clavilux:voice-settings', fieldsOf(changes, ['distro', 'url', 'port', 'idle_minutes', 'licence_accepted'])),
      install: () => ipcRenderer.invoke('clavilux:voice-install'),
      start: () => ipcRenderer.invoke('clavilux:voice-start'),
      stop: () => ipcRenderer.invoke('clavilux:voice-stop'),
      uninstall: () => ipcRenderer.invoke('clavilux:voice-uninstall'),
      voices: () => ipcRenderer.invoke('clavilux:voice-voices'),
      saveVoice: (asked) => ipcRenderer.invoke('clavilux:voice-save', voiceAskedOf(asked, ['name', 'instruction', 'seed', 'reference', 'confirmed_clone', 'replace'])),
      deleteVoice: (name) => ipcRenderer.invoke('clavilux:voice-delete', { name }),
      say: (asked) => ipcRenderer.invoke('clavilux:voice-say', voiceAskedOf(asked, ['text', 'voice', 'instruction', 'reference', 'seed', 'confirmed_clone'])),
      cancel: (job) => ipcRenderer.invoke('clavilux:voice-cancel', { job }),
      jobs: () => ipcRenderer.invoke('clavilux:voice-jobs'),
      take: (take) => ipcRenderer.invoke('clavilux:voice-take', { take }),
      place: (asked) => ipcRenderer.invoke('clavilux:voice-place', fieldsOf(asked, ['take', 'timeline', 'track', 'at', 'revision', 'name'])),
      openLicence: () => ipcRenderer.invoke('clavilux:voice-licence'),
      onEvent: (callback) => subscribe('clavilux:voice-event', callback),
    },
    viewRect: (rect, monitor) => ipcRenderer.invoke('clavilux:engine-view-rect', {
      monitor, x: rect?.x, y: rect?.y, width: rect?.width, height: rect?.height, ...(rect?.scale !== undefined ? { scale: rect.scale } : {}),
    }),
    viewShow: (shown, monitor) => ipcRenderer.invoke('clavilux:engine-view-show', { monitor, shown: shown === true }),
    // The floating window of the video scopes: opened, told whether the viewer has something loaded, and closed.
    scopesWindow: (asked) => ipcRenderer.invoke('clavilux:engine-scopes-window', {
      open: asked?.open === true, loaded: asked?.loaded === true, language: asked?.language,
      bounds: asked?.bounds === undefined || asked.bounds === null ? undefined
        : { x: asked.bounds.x, y: asked.bounds.y, width: asked.bounds.width, height: asked.bounds.height },
    }),
    close: () => ipcRenderer.invoke('clavilux:engine-close'),
    onEvent: (callback) => subscribe('clavilux:engine-event', callback),
  },
});
