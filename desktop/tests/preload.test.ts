import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { describe, expect, it } from 'vitest';

const read = (file: string) => readFileSync(new URL(`../${file}`, import.meta.url), 'utf8');

type Call = (...given: any[]) => any;
type Listener = (...given: unknown[]) => void;

/** A script of a bridge, run with an Electron that writes down what is asked of it, on a system. */
function bridgeOf(file: string, platform = 'win32') {
  const invoked: unknown[][] = [];
  const sent: unknown[][] = [];
  const listening = new Map<string, Set<Listener>>();
  const exposed: Record<string, Record<string, Call>> = {};
  const electron = {
    // Where a file lies, as Electron knows it of a file that was dropped: what the test wrote on it.
    // A file that a page makes up has no place, and one that is no file at all is refused.
    webUtils: {
      getPathForFile: (file: unknown) => {
        if (file === null || typeof file !== 'object' || !('name' in file)) throw new TypeError('That is no file.');
        return (file as { at?: string }).at ?? '';
      },
    },
    contextBridge: { exposeInMainWorld: (name: string, calls: Record<string, Call>) => { exposed[name] = calls; } },
    ipcRenderer: {
      invoke: (...given: unknown[]) => { invoked.push(given); return Promise.resolve('what the shell answers'); },
      send: (...given: unknown[]) => { sent.push(given); },
      on: (channel: string, listener: Listener) => { listening.set(channel, (listening.get(channel) ?? new Set()).add(listener)); },
      removeListener: (channel: string, listener: Listener) => { listening.get(channel)?.delete(listener); },
    },
  };
  const require = (name: string) => {
    if (name !== 'electron') throw new Error(`The script of a bridge asks for ${name}.`);
    return electron;
  };
  runInNewContext(read(file), { require, process: { platform } });
  return { exposed, invoked, sent, listening };
}

/** The calls and the values that an interface declares, by their names. */
function declared(file: string, name: string): string[] {
  const body = new RegExp(`export interface ${name} \\{\\n([\\s\\S]*?)\\n\\}`).exec(read(file))?.[1] ?? '';
  return [...body.matchAll(/^  (\w+)\??(?:\(|: )/gm)].map(found => found[1]);
}

const shell = read('electron/main.cjs');
/** The assistants that the shell runs, by the names of their commands, which name their channels too. */
const kinds = [...shell.matchAll(/^ {2}(\w+): assistantOf\('(\w+)'/gm)].map(([, key, kind]) => (key === kind ? kind : `${key}?`));
/** A channel that the shell names, or the channels of each assistant where it names them by the assistant. */
const channels = (named: string) => (/\$\{(?:one\.)?kind\}/.test(named)
  ? kinds.map(kind => named.replace(/\$\{(?:one\.)?kind\}/g, kind)) : [named]);
/** The assistants whose agents change no file: the shell answers them no question of it. */
const unchanging = [...shell.matchAll(/^ {2}(\w+): assistantOf\([^)]*, false\),$/gm)].map(found => found[1]);
/** What the shell answers, what it takes without an answer, and what it tells a page without being asked. */
const answered = [...shell.matchAll(/ipcMain\.handle\((['`])([^'`]+)\1/g)]
  .flatMap(found => channels(found[2]))
  .filter(channel => !unchanging.some(kind => channel === `clavilux:${kind}-writable`));
const taken = [...shell.matchAll(/ipcMain\.on\('([^']+)'/g)].map(found => found[1]);
const told = [...new Set([...shell.matchAll(/\btell\((['`])([^'`]+)\1/g)].flatMap(found => channels(found[2])))];

/** Every call of a bridge made once, and the channels that this reached. */
function reached(file: string, name: string) {
  const bridge = bridgeOf(file);
  const touch = (calls: Record<string, unknown>) => {
    for (const [call, make] of Object.entries(calls)) {
      // A value, such as the system, is there to be read, and is not called. A group of calls,
      // such as those of the engine, is gone through as the bridge is.
      if (typeof make === 'function') make(call.startsWith('on') ? () => undefined : {});
      else if (make !== null && typeof make === 'object') touch(make as Record<string, unknown>);
    }
  };
  touch(bridge.exposed[name]);
  return {
    asked: bridge.invoked.map(given => given[0] as string),
    said: bridge.sent.map(given => given[0] as string),
    heard: [...bridge.listening.keys()],
  };
}

describe('the channels of the assistants', () => {
  it('are those of the ones in Feishu, in WeCom and in QQ', () => {
    expect(kinds).toEqual(['feishu', 'wecom', 'qq']);
    expect(answered.filter(channel => channel.startsWith('clavilux-wecom:')).sort())
      .toEqual(['clavilux-wecom:close', 'clavilux-wecom:context', 'clavilux-wecom:open-page', 'clavilux-wecom:store']);
    expect(answered).toContain('clavilux:set-up-wecom');
    expect(told).toContain('clavilux:wecom');
    expect(answered.filter(channel => channel.startsWith('clavilux-qq:')).sort())
      .toEqual(['clavilux-qq:close', 'clavilux-qq:context', 'clavilux-qq:open-page', 'clavilux-qq:store']);
    expect(answered).toContain('clavilux:set-up-qq');
    expect(told).toContain('clavilux:qq');
    // Its agents change no file, and nothing asks whether they may.
    expect(unchanging).toEqual(['qq']);
    expect(answered).not.toContain('clavilux:qq-writable');
  });
});

describe('the bridge of the main window', () => {
  it('offers the calls that the page is told of, and no other', () => {
    const { exposed } = bridgeOf('electron/preload.cjs');
    expect(Object.keys(exposed)).toEqual(['clavilux']);
    expect(Object.keys(exposed.clavilux).sort()).toEqual(declared('src/bridge.d.ts', 'ClaviluxBridge').sort());
    expect(Object.keys(exposed.clavilux).length).toBeGreaterThan(15);
  });

  it('asks the shell for everything that the shell answers to this window, and for nothing else', () => {
    const { asked, said, heard } = reached('electron/preload.cjs', 'clavilux');
    expect([...asked].sort()).toEqual(answered.filter(channel => channel.startsWith('clavilux:')).sort());
    // A line for the service is said and not asked: the shell gives no answer to it.
    expect(said).toEqual(taken.filter(channel => channel.startsWith('clavilux:')));
    expect(said).toEqual(['clavilux:send', 'clavilux:edit-native', 'clavilux:studio-room']);
    // And it listens to everything that the shell tells of.
    expect([...heard].sort()).toEqual([...told].sort());
    // Among them, that the folder of the themes changed.
    expect(told).toContain('clavilux:themes');
    expect(told.length).toBe(16);
  });

  it('hands on what a call names, and nothing else that came with it', () => {
    const { exposed, invoked } = bridgeOf('electron/preload.cjs');
    const more = { language: 'ja', cwd: 'C:/work', title: 'a title', body: 'a body', service: 'deepseek', api_key: 'never', then: 'more' };
    const handed = (call: string, ...given: unknown[]) => {
      exposed.clavilux[call](...given);
      return invoked.at(-1);
    };
    expect(handed('selectFolder', more)).toEqual(['clavilux:select-folder', { language: 'ja' }]);
    expect(handed('start', more)).toEqual(['clavilux:start', { cwd: 'C:/work' }]);
    expect(handed('startChat', more)).toEqual(['clavilux:start-chat']);
    expect(handed('notify', more)).toEqual(['clavilux:notify', { title: 'a title', body: 'a body' }]);
    expect(handed('setUpService', more)).toEqual(['clavilux:set-up-service', { service: 'deepseek', language: 'ja' }]);
    expect(handed('setUpFeishu', more)).toEqual(['clavilux:set-up-feishu', { language: 'ja' }]);
    expect(handed('feishuStart', more)).toEqual(['clavilux:feishu-start', { language: 'ja' }]);
    expect(handed('setUpWecom', more)).toEqual(['clavilux:set-up-wecom', { language: 'ja' }]);
    expect(handed('wecomStart', more)).toEqual(['clavilux:wecom-start', { language: 'ja' }]);
    expect(handed('setUpQq', more)).toEqual(['clavilux:set-up-qq', { language: 'ja' }]);
    expect(handed('qqStart', more)).toEqual(['clavilux:qq-start', { language: 'ja' }]);
    expect(handed('chooseModel', { ...more, model: 'deepseek-pro' }))
      .toEqual(['clavilux:choose-model', { service: 'deepseek', model: 'deepseek-pro' }]);
    expect(handed('chooseEffort', { ...more, effort: 'max' }))
      .toEqual(['clavilux:choose-effort', { service: 'deepseek', effort: 'max' }]);
    expect(handed('listModels', 'deepseek', more)).toEqual(['clavilux:models', 'deepseek']);
    expect(handed('balance', 'deepseek', more)).toEqual(['clavilux:balance', 'deepseek']);
    expect(handed('setReasoningLanguage', 'zh', more)).toEqual(['clavilux:reasoning-language', 'zh']);
    expect(handed('chooseAttachments', more)).toEqual(['clavilux:choose-attachments', { language: 'ja' }]);
    expect(handed('forgetAttachments', ['attachment-1', 7, 'attachment-2'], more))
      .toEqual(['clavilux:forget-attachments', ['attachment-1', 'attachment-2']]);
    expect(handed('keepAttachments', ['attachment-1', { then: 'more' }])).toEqual(['clavilux:keep-attachments', ['attachment-1']]);
    expect(handed('keepAttachments', 'attachment-1')).toEqual(['clavilux:keep-attachments', []]);
    expect(handed('forgetRecent', 'F:/work', more)).toEqual(['clavilux:forget-recent', 'F:/work']);
    expect(handed('forgetRecent', ['F:/work'])).toEqual(['clavilux:forget-recent', '']);
    // Two paths that are compared go as they are, and what is no string goes for the shell to refuse.
    expect(handed('sameFolder', '/Vol/Proj', '/Vol/proj', more)).toEqual(['clavilux:same-folder', '/Vol/Proj', '/Vol/proj']);
    expect(handed('sameFolder', ['/Vol/Proj'])).toEqual(['clavilux:same-folder', ['/Vol/Proj'], undefined]);
    expect(handed('attachmentPicture', 'attachment-1', more)).toEqual(['clavilux:attachment-picture', 'attachment-1']);
    expect(handed('attachmentPicture', 7)).toEqual(['clavilux:attachment-picture', '']);
    expect(handed('keptPicture', '.clavilux/attachments/1/x.png', more)).toEqual(['clavilux:kept-picture', '.clavilux/attachments/1/x.png']);
    expect(handed('keptPicture', { where: 'x' })).toEqual(['clavilux:kept-picture', '']);
    const bytes = new ArrayBuffer(4);
    expect(handed('attachPasted', [{ type: 'image/png', bytes, name: 'more' }], more))
      .toEqual(['clavilux:attach-pasted', [{ type: 'image/png', bytes }]]);
    expect(handed('attachPasted', 'not pictures')).toEqual(['clavilux:attach-pasted', []]);
    expect(handed('schedules', { what: 'add', id: 'x', task: { name: 'n', every: 'day' }, ...more }))
      .toEqual(['clavilux:schedules', { what: 'add', id: 'x', task: { name: 'n', every: 'day' } }]);
    expect(handed('worktrees', { what: 'add', name: 'task', force: 'yes', ...more }))
      .toEqual(['clavilux:worktrees', { what: 'add', cwd: 'C:/work', name: 'task', force: false }]);
    expect(handed('qqGroups', { what: 'name', id: 'G1', name: 'Home', ...more }))
      .toEqual(['clavilux:qq-groups', { what: 'name', id: 'G1', name: 'Home' }]);
    // Asked now only where the page says so in so many words.
    expect(handed('updates', { ...more, now: true })).toEqual(['clavilux:updates', { now: true }]);
    for (const asked of [{ now: 'yes' }, { now: 1 }, {}, undefined]) expect(handed('updates', asked)).toEqual(['clavilux:updates', { now: false }]);
    // On only where the page says so in so many words.
    expect(handed('feishuWritable', true)).toEqual(['clavilux:feishu-writable', true]);
    expect(handed('wecomWritable', true)).toEqual(['clavilux:wecom-writable', true]);
    expect(handed('qqThinking', { model: 'm', effort: 'off', more: 1 })).toEqual(['clavilux:qq-thinking', { model: 'm', effort: 'off' }]);
    expect(handed('feishuThinking')).toEqual(['clavilux:feishu-thinking', { model: null, effort: null }]);
    expect(handed('wecomThinking', { effort: 'low' })).toEqual(['clavilux:wecom-thinking', { model: null, effort: 'low' }]);
    expect(handed('setLoginItem', true)).toEqual(['clavilux:set-login-item', true]);
    expect(handed('leftKey', { key: 'F11', code: 'F11', control: 1, shift: false, alt: 'yes', meta: true, more: 1 }))
      .toEqual(['clavilux:left-key', { key: 'F11', code: 'F11', control: false, shift: false, alt: false, meta: true }]);
    expect(handed('setPet', { on: true, chosen: 'builtin/cat', share: false, more: 1 }))
      .toEqual(['clavilux:set-pet', { on: true, chosen: 'builtin/cat' }]);
    expect(handed('setPet')).toEqual(['clavilux:set-pet', { on: undefined, chosen: undefined }]);
    expect(handed('setVideoTools', true, more)).toEqual(['clavilux:set-video-tools', true]);
    // The terms of the DirectX Shader Compiler are accepted only in so many words.
    expect(handed('setDxc', 'accepted', more)).toEqual(['clavilux:set-dxc', 'accepted']);
    for (const asked of ['declined', 'yes', true, undefined]) expect(handed('setDxc', asked)).toEqual(['clavilux:set-dxc', 'declined']);
    // The settings of workflows go as the page gave them, with any key too much: the shell refuses those.
    expect(handed('setWorkflowSettings', { enabled: false, more: 1 }))
      .toEqual(['clavilux:set-workflow-settings', { enabled: false, more: 1 }]);
    for (const asked of ['true', 1, {}, undefined]) {
      expect(handed('feishuWritable', asked)).toEqual(['clavilux:feishu-writable', false]);
      expect(handed('wecomWritable', asked)).toEqual(['clavilux:wecom-writable', false]);
      expect(handed('setLoginItem', asked)).toEqual(['clavilux:set-login-item', false]);
      expect(handed('setVideoTools', asked)).toEqual(['clavilux:set-video-tools', false]);
    }
    // A call that is made with nothing asks all the same, and the shell says what is missing.
    for (const call of [
      'selectFolder', 'start', 'notify', 'setUpService', 'setUpFeishu', 'feishuStart', 'setUpWecom', 'wecomStart', 'chooseModel',
      'chooseEffort', 'setUpQq', 'qqStart',
    ]) {
      const [, given] = handed(call) as [string, Record<string, unknown>];
      expect(Object.values(given).every(value => value === undefined), call).toBe(true);
    }
    // What needs no word of the page is asked for without one.
    for (const call of [
      'getLocalMusic', 'stop', 'serviceTail', 'showLog', 'recentProjects', 'services', 'about', 'openLicences',
      'feishuStatus', 'feishuStop', 'feishuForget', 'feishuLog', 'openFeishuFolder',
      'wecomStatus', 'wecomStop', 'wecomForget', 'wecomLog', 'openWecomFolder',
      'qqStatus', 'qqStop', 'qqForget', 'qqLog', 'openQqFolder', 'pets', 'openPetsFolder', 'workflowSettings',
      'videoTools', 'dxc',
    ]) {
      expect(handed(call, more), call).toHaveLength(1);
    }
  });

  it('offers the calls of the engine that the page is told of, and no other', () => {
    const { exposed } = bridgeOf('electron/preload.cjs');
    const engine = exposed.clavilux.engine as unknown as Record<string, Call>;
    expect(Object.keys(engine).sort()).toEqual(declared('src/bridge.d.ts', 'EngineBridge').sort());
    expect(Object.keys(engine)).toHaveLength(44);
  });

  it('offers the calls of the themes that the page is told of, and no other', () => {
    const { exposed } = bridgeOf('electron/preload.cjs');
    const themes = exposed.clavilux.themes as unknown as Record<string, Call>;
    expect(Object.keys(themes).sort()).toEqual(declared('src/bridge.d.ts', 'ThemesBridge').sort());
    expect(Object.keys(themes)).toHaveLength(8);
  });

  it('hands the shell what a call of the themes names, and nothing else that came with it', () => {
    const { exposed, invoked, listening } = bridgeOf('electron/preload.cjs');
    const themes = exposed.clavilux.themes as unknown as Record<string, Call>;
    const handed = (call: string, ...given: unknown[]) => {
      themes[call](...given);
      return invoked.at(-1);
    };
    const more = { language: 'ja', path: 'C:/secret.json', then: 'more' };
    expect(handed('list', more)).toEqual(['clavilux:themes']);
    expect(handed('save', { id: 'sakura', name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' }, ...more }))
      .toEqual(['clavilux:theme-save', { id: 'sakura', name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' } }]);
    // The colours go over as a copy of what was named, and anything else as it is, for the shell to refuse.
    expect(handed('save', { name: 'x', colors: 'red' })).toEqual(['clavilux:theme-save', { id: undefined, name: 'x', base: undefined, colors: 'red' }]);
    expect(handed('save')).toEqual(['clavilux:theme-save', { id: undefined, name: undefined, base: undefined, colors: undefined }]);
    expect(handed('remove', 'sakura', more)).toEqual(['clavilux:theme-delete', 'sakura']);
    expect(handed('importFile', more)).toEqual(['clavilux:theme-import', { language: 'ja' }]);
    expect(handed('exportFile', { id: 'sakura', ...more })).toEqual(['clavilux:theme-export', { id: 'sakura', language: 'ja' }]);
    expect(handed('openFolder', more)).toEqual(['clavilux:theme-folder']);
    expect(handed('previewBar', { color: '#ffffff', symbolColor: '#000000', ...more }))
      .toEqual(['clavilux:theme-preview', { color: '#ffffff', symbolColor: '#000000' }]);
    const heard: unknown[] = [];
    const stop = themes.onChanged((value: unknown) => heard.push(value));
    for (const listener of listening.get('clavilux:themes')!) listener({ sender: 'the shell' }, undefined);
    expect(heard).toEqual([undefined]);
    stop();
    expect(listening.get('clavilux:themes')!.size).toBe(0);
  });

  it('hands the engine what a call names, and nothing else that came with it', () => {
    const { exposed, invoked } = bridgeOf('electron/preload.cjs');
    const engine = exposed.clavilux.engine as unknown as Record<string, Call>;
    const handed = (call: string, ...given: unknown[]) => {
      engine[call](...given);
      return invoked.at(-1);
    };
    const more = { language: 'ja', cwd: 'C:/work', parent: '123', then: 'more' };
    expect(handed('open', 'C:/work', more)).toEqual(['clavilux:engine-open', { cwd: 'C:/work' }]);
    expect(handed('call', 'transaction.apply', { ops: [] }, more))
      .toEqual(['clavilux:engine-call', { method: 'transaction.apply', params: { ops: [] } }]);
    expect(handed('call', 'transaction.apply', { ops: [] }, { expectedSession: 7, ...more }))
      .toEqual(['clavilux:engine-call', { method: 'transaction.apply', params: { ops: [] }, expectedSession: 7 }]);
    expect(handed('migrationDuck', {session:7,timeline:'t3',accept:true,path:'C:/secret',workspace:'C:/elsewhere'})).toEqual(['clavilux:migration-duck',{session:7,timeline:'t3',accept:true}]);
    expect(handed('missingMedia', 4)).toEqual(['clavilux:engine-missing-media', 4]);
    expect(handed('relinkMedia', { session: 4, ids: ['m1'], folder: true, language: 'ja', path: 'C:/secret.mov' }))
      .toEqual(['clavilux:engine-relink-media', { session: 4, ids: ['m1'], folder: true, language: 'ja' }]);
    expect(handed('importFiles', more)).toEqual(['clavilux:engine-import', { language: 'ja' }]);
    expect(handed('importFiles', { ...more, bin: 'b3', paths: ['secret.mp4'] }))
      .toEqual(['clavilux:engine-import', { language: 'ja', bin: 'b3' }]);
    expect(handed('importFiles')).toEqual(['clavilux:engine-import', { language: undefined }]);
    expect(handed('importStills', { language: 'zh-CN', album: 'a2', paths: ['C:/secret.png'] }, more))
      .toEqual(['clavilux:engine-still-import', { language: 'zh-CN', album: 'a2' }]);
    expect(handed('importStills', { language: 'en' })).toEqual(['clavilux:engine-still-import', { language: 'en' }]);
    // An import of photos takes its language and its switches, each true only where it is true, and no path.
    expect(handed('importAppleLibrary', { language: 'zh-CN', hidden: true, people: 'yes', library: 'C:/secret' }, more))
      .toEqual(['clavilux:engine-import-apple-library', { language: 'zh-CN', hidden: true, people: false }]);
    expect(handed('importPhotoFolder', { language: 'en', albums: false, folder: 'C:/secret' }))
      .toEqual(['clavilux:engine-import-photo-folder', { language: 'en', albums: false }]);
    expect(handed('importPhotoFolder', { language: 'ja' })).toEqual(['clavilux:engine-import-photo-folder', { language: 'ja', albums: true }]);
    expect(handed('cancelPhotoImport', more)).toEqual(['clavilux:engine-cancel-photo-import']);
    expect(handed('exportStills', { language: 'ja', stills: ['s1', 'ps2'], dir: 'C:/elsewhere' }, more))
      .toEqual(['clavilux:engine-still-export', { language: 'ja', stills: ['s1', 'ps2'] }]);
    // Presets of the Photo page: the file comes from the dialog of the system, or Save As, never from the page.
    expect(handed('importPhotoPresets', { language: 'en', path: 'C:/secret.json' }, more))
      .toEqual(['clavilux:engine-photo-presets-import', { language: 'en' }]);
    expect(handed('exportPhotoPresets', { language: 'ja', presets: ['pp1', 'builtin:film_warm'], name: 'Mine', path: 'C:/secret.json' }, more))
      .toEqual(['clavilux:engine-photo-presets-export', { language: 'ja', presets: ['pp1', 'builtin:film_warm'], name: 'Mine' }]);
    // The Deliver page: a folder is named as the shell named it, and a job is what an export may ask, the name of its file and its extension.
    expect(handed('chooseDeliverFolder', { language: 'zh-CN', path: 'C:/secret' }, more)).toEqual(['clavilux:engine-deliver-folder', { language: 'zh-CN' }]);
    expect(handed('addToQueue', { language: 'en', folder: 'folder-2', utc_offset: 480, path: 'C:/secret', jobs: [{
      options: { timeline: 't1', codec: 'hevc', quality: 'high', subtitle_tracks: ['S1'], path: 'C:/secret.mp4', replace: true, revision: 3,
        hdr: { light: 'measure', vivid: { enabled: true }, more: 1 }, size: { width: 1920, height: 1080, path: 'x' } },
      file: '{timeline}_{resolution}', extension: 'mp4', replace: true, name: 'Cut', preset: 'YouTube 1080p', path: 'C:/secret.mp4', settings: { path: 'C:/x' },
    }] }, more)).toEqual(['clavilux:engine-queue-add', { language: 'en', folder: 'folder-2', utc_offset: 480, jobs: [{
      options: { timeline: 't1', codec: 'hevc', quality: 'high', subtitle_tracks: ['S1'], range: undefined,
        hdr: { light: 'measure', vivid: { enabled: true } }, size: { width: 1920, height: 1080 } },
      file: '{timeline}_{resolution}', extension: 'mp4', replace: true, name: 'Cut', preset: 'YouTube 1080p',
    }] }]);
    // What is no list of jobs, and no job, goes over as it is, for the shell to refuse.
    expect(handed('addToQueue', { language: 'en', jobs: 'all' })).toEqual(['clavilux:engine-queue-add', { language: 'en', folder: undefined, utc_offset: undefined, jobs: 'all' }]);
    expect(handed('addToQueue', { language: 'en', jobs: [null] })).toEqual(['clavilux:engine-queue-add', { language: 'en', folder: undefined, utc_offset: undefined, jobs: [null] }]);
    expect(handed('changeQueueJob', { job: 'job-3', name: 'Final', path: 'C:/secret', settings: { path: 'C:/x' } }, more))
      .toEqual(['clavilux:engine-queue-change', { job: 'job-3', folder: undefined, name: 'Final' }]);
    expect(handed('changeQueueJob', { job: 'job-3', folder: 'folder-1', change: { options: { timeline: 't1', video: null, subtitle_tracks: [] }, file: 'mix', extension: 'wav', path: 'C:/x.wav' } }))
      .toEqual(['clavilux:engine-queue-change', { job: 'job-3', folder: 'folder-1', change: {
        options: { timeline: 't1', codec: undefined, quality: undefined, subtitle_tracks: [], range: undefined, video: null }, file: 'mix', extension: 'wav' } }]);
    // The name of a job beforehand: the job as one that is added, the folder by the name of the shell, the clock, and the job that is being changed; no path.
    expect(handed('nameQueueJob', { folder: 'folder-2', utc_offset: 480, editing: 'job-3', path: 'C:/secret', job: { options: { timeline: 't1', video: null, subtitle_tracks: [] }, file: '{timeline}', extension: 'wav', preset: 'Mine', path: 'C:/x.wav' } }))
      .toEqual(['clavilux:engine-queue-name', { folder: 'folder-2', utc_offset: 480, editing: 'job-3', job: {
        options: { timeline: 't1', codec: undefined, quality: undefined, subtitle_tracks: [], range: undefined, video: null }, file: '{timeline}', extension: 'wav', preset: 'Mine' } }]);
    expect(handed('nameQueueJob', { folder: null, job: null })).toEqual(['clavilux:engine-queue-name', { folder: null, utc_offset: undefined, job: null }]);
    expect(handed('nameQueueJob', undefined)).toEqual(['clavilux:engine-queue-name', { folder: undefined, utc_offset: undefined, job: undefined }]);
    expect(handed('revealQueueJob', 'job-3', more)).toEqual(['clavilux:engine-queue-reveal', { job: 'job-3' }]);
    expect(handed('importRenderPresets', { language: 'en', path: 'C:/secret.json' }, more)).toEqual(['clavilux:engine-render-presets-import', { language: 'en' }]);
    expect(handed('exportRenderPresets', { language: 'ja', presets: ['builtin:youtube_1080p', 'Mine'], name: 'Mine', path: 'C:/secret.json' }, more))
      .toEqual(['clavilux:engine-render-presets-export', { language: 'ja', presets: ['builtin:youtube_1080p', 'Mine'], name: 'Mine' }]);
    // An export of photos: what photo.export takes but the folder, which the shell asks for; no folder, no path.
    expect(handed('exportPhotos', {
      language: 'en', photos: ['p1', 'p2'], format: 'jpeg', quality: 80, bits: 8, space: 'srgb', size: { mode: 'fit', width: 10, height: 20, more: 1 },
      enlarge: true, strip_gps: false, name: '{name}', suffix: '-web', overwrite: true, folder: 'C:/secret', path: 'C:/secret.jpg',
    }, more)).toEqual(['clavilux:engine-photo-export', {
      language: 'en', photos: ['p1', 'p2'], format: 'jpeg', quality: 80, bits: 8, space: 'srgb',
      size: { mode: 'fit', pixels: undefined, width: 10, height: 20, percent: undefined },
      enlarge: true, strip_gps: false, name: '{name}', suffix: '-web', overwrite: true,
    }]);
    // Generate LUT: the grade, the size, the node and the frame, and the name Save As suggests; no path.
    expect(handed('exportLut', { language: 'zh-CN', grade: { level: 'clip', timeline: 't1', clip: 'c2' }, size: 33, name: 'Day', path: 'C:/secret.cube' }, more))
      .toEqual(['clavilux:engine-export-lut', { language: 'zh-CN', grade: { level: 'clip', timeline: 't1', clip: 'c2' }, size: 33, node: undefined, frame: undefined, name: 'Day' }]);
    // The exchange of a timeline: the language of the dialog; the word of the file that was chosen and what is asked of it; and
    // of an export the timeline, the format and what goes with it. No path, no folder and no leave to replace.
    expect(handed('chooseTimeline', { ...more, path: 'C:/secret.edl' })).toEqual(['clavilux:engine-choose-timeline', { language: 'ja' }]);
    expect(handed('importTimeline', { file: 'timeline-file-1', name: 'Reel 2', rate: { num: 25, den: 1, path: 'x' }, start: 90000, cdl: true, path: 'C:/secret.edl', format: 'otio', ...more }))
      .toEqual(['clavilux:engine-import-timeline', { file: 'timeline-file-1', name: 'Reel 2', rate: { num: 25, den: 1 }, start: 90000, cdl: true }]);
    expect(handed('importTimeline', { file: 'timeline-file-1' }))
      .toEqual(['clavilux:engine-import-timeline', { file: 'timeline-file-1', name: undefined, rate: undefined, start: undefined, cdl: undefined }]);
    expect(handed('exportTimeline', { language: 'zh-CN', timeline: 't1', format: 'edl', track: 'V1', cdl: 'comments', luts: true, name: 'Cut', path: 'C:/secret.edl', folder: 'C:/secret', replace: true }))
      .toEqual(['clavilux:engine-export-timeline', { language: 'zh-CN', timeline: 't1', format: 'edl', track: 'V1', cdl: 'comments', luts: true, name: 'Cut' }]);
    // Whether multicam clips are laid flat goes over too, for the main process to check.
    expect(handed('exportTimeline', { timeline: 't1', format: 'fcpxml', flatten: true, path: 'C:/secret.fcpxml' })![1])
      .toEqual({ language: undefined, timeline: 't1', format: 'fcpxml', track: undefined, cdl: undefined, luts: undefined, name: undefined, flatten: true });
    expect(handed('viewRect', { x: 1, y: 2, width: 3, height: 4, ...more }, 'timeline'))
      .toEqual(['clavilux:engine-view-rect', { monitor: 'timeline', x: 1, y: 2, width: 3, height: 4 }]);
    // Shown only where the page says so in so many words.
    expect(handed('viewShow', true, 'source')).toEqual(['clavilux:engine-view-show', { monitor: 'source', shown: true }]);
    for (const asked of ['true', 1, {}, undefined]) expect(handed('viewShow', asked, 'timeline')).toEqual(['clavilux:engine-view-show', { monitor: 'timeline', shown: false }]);
    expect(handed('render', { timeline: 't1', codec: 'prores', quality: 'high', subtitle_tracks: ['S2', 'S1'], subtitles: true, range: { from: 0, to: 25, path: 'secret' }, path: 'secret', replace: true, ...more }))
      .toEqual(['clavilux:engine-render', { timeline: 't1', codec: 'prores', quality: 'high', subtitle_tracks: ['S2', 'S1'], range: { from: 0, to: 25 }, language: 'ja' }]);
    // The sound alone and the sound of the export go over, the fields of the sound one by one.
    expect(handed('render', { timeline: 't1', video: null, subtitle_tracks: [], audio: { bus: 'B1', rate: 48000, codec: 'aac', bitrate: 192000, path: 'secret',
      normalize: { standard: 'ebu-r128', mode: 'normalize', target: -23, path: 'secret' } }, ...more }))
      .toEqual(['clavilux:engine-render', { timeline: 't1', codec: undefined, quality: undefined, subtitle_tracks: [], range: undefined, language: 'ja', name: undefined, video: null,
        audio: { bus: 'B1', rate: 48000, codec: 'aac', bitrate: 192000, normalize: { standard: 'ebu-r128', mode: 'normalize', target: -23 } } }]);
    const sound = handed('render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], audio: { rate: 44100 } })![1] as { audio: object };
    expect(Object.keys(sound)).not.toContain('video');
    expect(Object.keys(sound.audio)).toEqual(['rate']);
    // The buses of a film and a track for each channel go over too, the list copied.
    const buses = ['B1', 'B2'];
    const tracks = handed('render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], audio: { buses, split_channels: true, path: 'secret' } })![1] as { audio: { buses: string[] } };
    expect(tracks.audio).toEqual({ buses: ['B1', 'B2'], split_channels: true });
    expect(tracks.audio.buses).not.toBe(buses);
    // What is no sound is left for the main process to refuse.
    for (const audio of [null, 'aac', ['aac']]) expect((handed('render', { timeline: 't1', audio })![1] as { audio: unknown }).audio).toEqual(audio);
    expect((handed('render', { timeline: 't1', audio: { normalize: 'ebu-r128' } })![1] as { audio: unknown }).audio).toEqual({ normalize: 'ebu-r128' });
    // The name of the timeline goes over, for Save As to suggest a file named after it.
    expect(handed('render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], name: 'Main', ...more })![1]).toMatchObject({ name: 'Main' });
    // The extension that a preset of Quick Export prefers goes over where it is one, for Save As to offer first; else nothing of it.
    expect(handed('render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], extension: 'mov' })![1]).toMatchObject({ extension: 'mov' });
    for (const extension of [undefined, null, 7, ['mov']]) {
      expect(handed('render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], extension })![1]).not.toHaveProperty('extension');
    }
    // The settings of Deliver go over one by one, the lists copied, and nothing else that came with them or lies within them.
    const formats = ['burned', 'vtt'];
    const clipTracks = ['V1'];
    const deliver = handed('render', { timeline: 't1', codec: 'hevc', quality: 'high', subtitle_tracks: [], profile: 'main10', alpha: false,
      size: { width: 1920, height: 1080, scaling: 'fit', path: 'secret' }, bitrate: { average: 8000000, max: 12000000, path: 'secret' }, keyframe_interval: 48, b_frames: 2,
      encoder: 'hevc_nvenc', start_timecode: '01:00:00:00', rate: { num: 30000, den: 1001, path: 'secret' }, rate_conversion: 'blend', subtitle_formats: formats,
      burn_in: { watermark: { image: 'watermark-1', anchor: 'top', x: 0, y: 0.1, size: 0.2, opacity: 0.5, path: 'secret' },
        data: { timecode: true, source_timecode: true, clip_name: true, frame: true, text: 'Reel', background: false, anchor: 'bottom', path: 'secret' }, path: 'secret' },
      mode: 'clips', clips: { tracks: clipTracks, handles: 12, name: '{clip}', folder: 'secret' }, path: 'secret', replace: true })![1] as Record<string, any>;
    expect(deliver).toEqual({ timeline: 't1', codec: 'hevc', quality: 'high', subtitle_tracks: [], profile: 'main10', alpha: false,
      size: { width: 1920, height: 1080, scaling: 'fit' }, bitrate: { average: 8000000, max: 12000000 }, keyframe_interval: 48, b_frames: 2,
      encoder: 'hevc_nvenc', start_timecode: '01:00:00:00', rate: { num: 30000, den: 1001 }, rate_conversion: 'blend', subtitle_formats: ['burned', 'vtt'],
      burn_in: { watermark: { image: 'watermark-1', anchor: 'top', x: 0, y: 0.1, size: 0.2, opacity: 0.5 },
        data: { timecode: true, source_timecode: true, clip_name: true, frame: true, text: 'Reel', background: false, anchor: 'bottom' } },
      mode: 'clips', clips: { tracks: ['V1'], handles: 12, name: '{clip}' } });
    // Whether the export reads the render cache goes over as the page said it.
    expect(handed('render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [], use_render_cache: true })![1]).toMatchObject({ use_render_cache: true });
    expect(handed('render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [] })![1]).not.toHaveProperty('use_render_cache');
    expect(deliver.subtitle_formats).not.toBe(formats);
    expect(deliver.clips.tracks).not.toBe(clipTracks);
    // None of it asked: none of it goes over, not even as undefined.
    const plainly = handed('render', { timeline: 't1', codec: 'h264', quality: 'high', subtitle_tracks: [] })![1] as object;
    for (const field of ['profile', 'size', 'rate', 'subtitle_formats', 'burn_in', 'mode', 'clips']) expect(Object.keys(plainly)).not.toContain(field);
    // What is no such thing is left for the main process to refuse.
    for (const size of [null, 'hd', [1920, 1080]]) expect((handed('render', { timeline: 't1', size })![1] as { size: unknown }).size).toEqual(size);
    expect((handed('render', { timeline: 't1', burn_in: { watermark: 'DRAFT', data: null } })![1] as { burn_in: unknown }).burn_in).toEqual({ watermark: 'DRAFT', data: null });
    expect(handed('render', 'everything')![1]).toEqual({});
    // The picture of a watermark is chosen in the dialog of the shell: the page names its language, and no path.
    expect(handed('chooseWatermark', { language: 'ja', path: 'C:/secret.png' }, more)).toEqual(['clavilux:engine-watermark', { language: 'ja' }]);
    // The page names the job of an export to have its file shown, and no path.
    expect(handed('reveal', 'render-1', more)).toEqual(['clavilux:engine-reveal', { job: 'render-1' }]);
    // The page names a root of LUTs, and nothing else goes over.
    expect(handed('openLutFolder', 'C:\luts', more)).toEqual(['clavilux:engine-open-lut-folder', { path: 'C:\luts' }]);
    // The AI models: a model or a runtime by its id, and no file, no address and no folder.
    expect(handed('downloadModel', 'birefnet_lite', { url: 'https://example.com/x.onnx', ...more })).toEqual(['clavilux:models-download', { model: 'birefnet_lite' }]);
    // The device whose files are fetched goes over where it is named, and nothing else of the options.
    expect(handed('downloadModel', 'qwen3_asr_06b', { device: 'gpu', path: 'C:/secret', ...more })).toEqual(['clavilux:models-download', { model: 'qwen3_asr_06b', device: 'gpu' }]);
    // The text files of the AI tools: the kind and the language of a file read; the kind, the name offered and the text of one written;
    // never a path.
    expect(handed('chooseTextFile', { language: 'zh-CN', kind: 'script', path: 'C:/secret.txt' }, more))
      .toEqual(['clavilux:engine-choose-text-file', { language: 'zh-CN', kind: 'script' }]);
    expect(handed('saveTextFile', { language: 'ja', kind: 'subtitles', name: 'Interview.srt', text: '1\n00:00:01,000 --> 00:00:02,000\nHi\n', path: 'C:/secret.srt' }, more))
      .toEqual(['clavilux:engine-save-text-file', { language: 'ja', kind: 'subtitles', name: 'Interview.srt', text: '1\n00:00:01,000 --> 00:00:02,000\nHi\n' }]);
    expect(handed('saveTextFile')).toEqual(['clavilux:engine-save-text-file', { language: undefined, kind: undefined, name: undefined, text: undefined }]);
    expect(handed('cancelModelDownload', 'birefnet_lite', more)).toEqual(['clavilux:models-cancel', { model: 'birefnet_lite' }]);
    expect(handed('importModel', 'onnxruntime-directml', { path: 'C:/secret.dll', ...more })).toEqual(['clavilux:models-import', { model: 'onnxruntime-directml' }]);
    expect(handed('openModelLicence', 'migan', { path: 'C:/secret.txt' })).toEqual(['clavilux:models-licence', { model: 'migan' }]);
    expect(handed('close', more)).toEqual(['clavilux:engine-close']);
  });

  it('lets the page hear the engine, and stop hearing it', () => {
    const { exposed, listening } = bridgeOf('electron/preload.cjs');
    const engine = exposed.clavilux.engine as unknown as Record<string, Call>;
    const heard: unknown[] = [];
    const stop = engine.onEvent((event: unknown) => heard.push(event));
    for (const listener of listening.get('clavilux:engine-event')!) listener({ sender: 'the shell' }, { kind: 'exited', session: 1 });
    expect(heard).toEqual([{ kind: 'exited', session: 1 }]);
    stop();
    expect(listening.get('clavilux:engine-event')!.size).toBe(0);
  });

  it('hands the shell what the voice is asked, a clip by its media and a take by its word, and never a path', () => {
    const { exposed, invoked, listening } = bridgeOf('electron/preload.cjs');
    const voice = (exposed.clavilux.engine as unknown as Record<string, Record<string, Call>>).voice;
    const handed = (call: string, ...given: unknown[]) => {
      voice[call](...given);
      return invoked.at(-1);
    };
    expect(handed('status', { url: 'http://elsewhere.example' })).toEqual(['clavilux:voice-status']);
    expect(handed('settings', { idle_minutes: 9, url: 'http://127.0.0.1:9000', path: 'C:/secret', out: 'C:/x.wav' }))
      .toEqual(['clavilux:voice-settings', { idle_minutes: 9, url: 'http://127.0.0.1:9000' }]);
    expect(handed('install', { url: 'https://elsewhere.example' })).toEqual(['clavilux:voice-install']);
    expect(handed('say', {
      text: '你好[笑]', reference: { media: 'm1', start: 1, end: 4, transcript: '喂', path: 'C:/secret.wav' }, seed: 3, confirmed_clone: true,
      out: 'C:/elsewhere.wav',
    })).toEqual(['clavilux:voice-say', { text: '你好[笑]', reference: { media: 'm1', start: 1, end: 4, transcript: '喂' }, seed: 3, confirmed_clone: true }]);
    expect(handed('say', { text: 'Hello', instruction: 'A calm narrator' })).toEqual(['clavilux:voice-say', { text: 'Hello', instruction: 'A calm narrator' }]);
    expect(handed('saveVoice', { name: 'Narrator', instruction: 'A calm narrator', seed: 7, path: 'C:/secret.wav' }))
      .toEqual(['clavilux:voice-save', { name: 'Narrator', instruction: 'A calm narrator', seed: 7 }]);
    expect(handed('place', { take: 'take-1', timeline: 't1', track: null, at: 250, revision: 7, name: 'Voiceover', path: 'C:/secret.wav' }))
      .toEqual(['clavilux:voice-place', { take: 'take-1', timeline: 't1', track: null, at: 250, revision: 7, name: 'Voiceover' }]);
    expect(handed('cancel', 'install', { job: 'say' })).toEqual(['clavilux:voice-cancel', { job: 'install' }]);
    expect(handed('take', 'take-1', { path: 'C:/secret.wav' })).toEqual(['clavilux:voice-take', { take: 'take-1' }]);
    expect(handed('deleteVoice', 'Narrator')).toEqual(['clavilux:voice-delete', { name: 'Narrator' }]);
    expect(handed('openLicence', 'https://elsewhere.example')).toEqual(['clavilux:voice-licence']);
    const heard: unknown[] = [];
    const stop = voice.onEvent((event: unknown) => heard.push(event));
    for (const listener of listening.get('clavilux:voice-event')!) listener({ sender: 'the shell' }, { job: 'say', state: 'done' });
    expect(heard).toEqual([{ job: 'say', state: 'done' }]);
    stop();
    expect(listening.get('clavilux:voice-event')!.size).toBe(0);
  });

  it('names a file that was dropped by where Electron says it lies, and nothing that the page wrote', () => {
    const { exposed, invoked } = bridgeOf('electron/preload.cjs');
    exposed.clavilux.attachDropped([
      { name: 'notes.md', at: 'C:\\work\\notes.md' },
      // A file that the page made itself lies nowhere.
      { name: 'made-up.txt' },
      // A path that the page wrote is no file.
      'C:\\Users\\me\\.ssh\\id_rsa',
      { name: 'photo.png', at: '/Users/me/photo.png' },
    ]);
    expect(invoked.at(-1)).toEqual(['clavilux:attach-paths', ['C:\\work\\notes.md', '/Users/me/photo.png']]);
    exposed.clavilux.attachDropped(undefined);
    expect(invoked.at(-1)).toEqual(['clavilux:attach-paths', []]);
  });

  it('tells the page which system it runs on, and asks the shell nothing for that', () => {
    for (const platform of ['win32', 'darwin', 'linux']) {
      const { exposed, invoked, sent } = bridgeOf('electron/preload.cjs', platform);
      expect(exposed.clavilux.platform as unknown).toBe(platform);
      expect([...invoked, ...sent]).toEqual([]);
    }
  });

  it('gives the page the answer of the shell', async () => {
    const { exposed } = bridgeOf('electron/preload.cjs');
    await expect(exposed.clavilux.selectFolder({ language: 'en' })).resolves.toBe('what the shell answers');
  });

  it('lets the page listen to the shell, and stop listening', () => {
    const { exposed, listening } = bridgeOf('electron/preload.cjs');
    const heard: unknown[][] = [];
    const stop = exposed.clavilux.onLine((...given: unknown[]) => heard.push(given));
    const others = exposed.clavilux.onClose(() => heard.push(['closed']));
    for (const listener of listening.get('clavilux:line')!) listener({ sender: 'the shell' }, 'a line');
    // The page is given what was said, and not the event that Electron wraps it in.
    expect(heard).toEqual([['a line']]);
    stop();
    expect(listening.get('clavilux:line')!.size).toBe(0);
    expect(listening.get('clavilux:closed')!.size).toBe(1);
    others();
    expect(listening.get('clavilux:closed')!.size).toBe(0);
  });
});

describe('the bridge of the window for the key', () => {
  it('offers the calls that its page is told of, and no other', () => {
    const { exposed } = bridgeOf('electron/key-preload.cjs');
    expect(Object.keys(exposed)).toEqual(['claviluxKey']);
    expect(Object.keys(exposed.claviluxKey).sort()).toEqual(declared('src/key/bridge.d.ts', 'KeyBridge').sort());
  });

  it('asks the shell for everything that the shell answers to this window, and listens to nothing', () => {
    const { asked, said, heard } = reached('electron/key-preload.cjs', 'claviluxKey');
    expect([...asked].sort()).toEqual(answered.filter(channel => channel.startsWith('clavilux-key:')).sort());
    expect(said).toEqual([]);
    expect(heard).toEqual([]);
  });

  it('hands the shell what is to be stored as it is given', () => {
    // The shell cuts it down to what the program reads, and is tested for that.
    const { exposed, invoked } = bridgeOf('electron/key-preload.cjs');
    const document = { service: 'deepseek', model: 'deepseek-flash', api_key: 'made up' };
    exposed.claviluxKey.store(document);
    expect(invoked.at(-1)).toEqual(['clavilux-key:store', document]);
  });
});

describe('the bridge of the window for the app of Feishu', () => {
  it('offers the calls that its page is told of, and no other', () => {
    const { exposed } = bridgeOf('electron/feishu-preload.cjs');
    expect(Object.keys(exposed)).toEqual(['claviluxFeishu']);
    expect(Object.keys(exposed.claviluxFeishu).sort()).toEqual(declared('src/feishu/bridge.d.ts', 'FeishuBridge').sort());
  });

  it('asks the shell for everything that the shell answers to this window, and listens to nothing', () => {
    const { asked, said, heard } = reached('electron/feishu-preload.cjs', 'claviluxFeishu');
    expect([...asked].sort()).toEqual(answered.filter(channel => channel.startsWith('clavilux-feishu:')).sort());
    expect(said).toEqual([]);
    expect(heard).toEqual([]);
  });

  it('hands the shell what is to be stored as it is given', () => {
    // The shell cuts it down to what the program reads, and is tested for that.
    const { exposed, invoked } = bridgeOf('electron/feishu-preload.cjs');
    const document = { domain: 'feishu', app_id: 'cli_a1b2c3d4', app_secret: 'made up' };
    exposed.claviluxFeishu.store(document);
    expect(invoked.at(-1)).toEqual(['clavilux-feishu:store', document]);
  });
});

describe('the bridge of the window for the bot of WeCom', () => {
  it('offers the calls that its page is told of, and no other', () => {
    const { exposed } = bridgeOf('electron/wecom-preload.cjs');
    expect(Object.keys(exposed)).toEqual(['claviluxWecom']);
    expect(Object.keys(exposed.claviluxWecom).sort()).toEqual(declared('src/wecom/bridge.d.ts', 'WecomBridge').sort());
  });

  it('asks the shell for everything that the shell answers to this window, and listens to nothing', () => {
    const { asked, said, heard } = reached('electron/wecom-preload.cjs', 'claviluxWecom');
    expect([...asked].sort()).toEqual(answered.filter(channel => channel.startsWith('clavilux-wecom:')).sort());
    expect(said).toEqual([]);
    expect(heard).toEqual([]);
  });

  it('hands the shell what is to be stored as it is given', () => {
    const { exposed, invoked } = bridgeOf('electron/wecom-preload.cjs');
    const document = { bot_id: 'aibTestBot0123', secret: 'made up' };
    exposed.claviluxWecom.store(document);
    expect(invoked.at(-1)).toEqual(['clavilux-wecom:store', document]);
  });
});

describe('the bridge of the window for the bot of QQ', () => {
  it('offers the calls that its page is told of, and no other', () => {
    const { exposed } = bridgeOf('electron/qq-preload.cjs');
    expect(Object.keys(exposed)).toEqual(['claviluxQq']);
    expect(Object.keys(exposed.claviluxQq).sort()).toEqual(declared('src/qq/bridge.d.ts', 'QqBridge').sort());
  });

  it('asks the shell for everything that the shell answers to this window, and listens to nothing', () => {
    const { asked, said, heard } = reached('electron/qq-preload.cjs', 'claviluxQq');
    expect([...asked].sort()).toEqual(answered.filter(channel => channel.startsWith('clavilux-qq:')).sort());
    expect(said).toEqual([]);
    expect(heard).toEqual([]);
  });

  it('hands the shell what is to be stored as it is given', () => {
    const { exposed, invoked } = bridgeOf('electron/qq-preload.cjs');
    const document = { app_id: 'aibTestBot0123', secret: 'made up' };
    exposed.claviluxQq.store(document);
    expect(invoked.at(-1)).toEqual(['clavilux-qq:store', document]);
  });
});

describe('the bridge of the window of the pet', () => {
  it('offers the calls that the page is told of, and no other', () => {
    const { exposed } = bridgeOf('electron/pet-preload.cjs');
    expect(Object.keys(exposed)).toEqual(['claviluxPet']);
    expect(Object.keys(exposed.claviluxPet).sort()).toEqual(declared('src/pet/bridge.d.ts', 'PetBridge').sort());
  });

  it('asks the shell for what it answers to the pet, and hears what it tells the pet', () => {
    const { asked, said, heard } = reached('electron/pet-preload.cjs', 'claviluxPet');
    expect([...asked].sort()).toEqual(answered.filter(channel => channel.startsWith('clavilux-pet:')).sort());
    expect(said).toEqual(['clavilux-pet:pass-through']);
    expect([...heard].sort()).toEqual(['clavilux-pet:sheet', 'clavilux-pet:shown']);
    const told = [...shell.matchAll(/\btellPet\((['`])([^'`]+)\1/g)].map(found => found[2]);
    expect([...new Set(told)].sort()).toEqual(['clavilux-pet:sheet', 'clavilux-pet:shown']);
  });

  it('hands on the phase of a drag', () => {
    const pet = bridgeOf('electron/pet-preload.cjs');
    pet.exposed.claviluxPet.drag('move');
    expect(pet.invoked.at(-1)).toEqual(['clavilux-pet:drag', 'move']);
  });
});

describe('the seven bridges', () => {
  it('reach every call that the shell answers between them', () => {
    const main = reached('electron/preload.cjs', 'clavilux');
    const key = reached('electron/key-preload.cjs', 'claviluxKey');
    const feishu = reached('electron/feishu-preload.cjs', 'claviluxFeishu');
    const wecom = reached('electron/wecom-preload.cjs', 'claviluxWecom');
    const qq = reached('electron/qq-preload.cjs', 'claviluxQq');
    const pet = reached('electron/pet-preload.cjs', 'claviluxPet');
    const scopes = reached('electron/scopes-preload.cjs', 'claviluxScopes');
    const all = [main, key, feishu, wecom, qq, pet, scopes];
    expect(all.flatMap(bridge => bridge.asked).sort()).toEqual([...answered].sort());
    expect(all.flatMap(bridge => bridge.said).sort()).toEqual([...taken].sort());
    // No channel is asked by two of them.
    const asked = all.flatMap(bridge => [...new Set(bridge.asked)]);
    expect(asked.filter((channel, index) => asked.indexOf(channel) !== index)).toEqual([]);
  });
});

describe('the bridge of the window of the scopes', () => {
  it('asks for its own scopes, what it measures and to be closed, and hears its pictures and what it measures', () => {
    const { exposed, invoked, listening } = bridgeOf('electron/scopes-preload.cjs');
    const scopes = exposed.claviluxScopes;
    expect(Object.keys(scopes).sort()).toEqual(['call', 'close', 'context', 'onContext', 'onEvent', 'platform']);
    void scopes.call('scopes.subscribe', { view: 'timeline' }, { expectedSession: 3 });
    expect(invoked.at(-1)).toEqual(['clavilux-scopes:call', { method: 'scopes.subscribe', params: { view: 'timeline' } }]);
    void scopes.context('more');
    expect(invoked.at(-1)).toEqual(['clavilux-scopes:context']);
    void scopes.close('more');
    expect(invoked.at(-1)).toEqual(['clavilux-scopes:close']);
    const heard: unknown[] = [];
    const stop = scopes.onEvent((value: unknown) => heard.push(value)) as unknown as () => void;
    scopes.onContext((value: unknown) => heard.push(value));
    expect([...listening.keys()].sort()).toEqual(['clavilux-scopes:context', 'clavilux-scopes:event']);
    for (const listener of listening.get('clavilux-scopes:event')!) listener({}, { kind: 'notification' });
    expect(heard).toEqual([{ kind: 'notification' }]);
    stop();
    expect(listening.get('clavilux-scopes:event')!.size).toBe(0);
  });

  it('tells its page which system it runs on, as the main window is told, and asks the shell nothing for that', () => {
    for (const platform of ['win32', 'darwin', 'linux']) {
      const { exposed, invoked, sent } = bridgeOf('electron/scopes-preload.cjs', platform);
      expect(exposed.claviluxScopes.platform as unknown).toBe(platform);
      expect([...invoked, ...sent]).toEqual([]);
    }
  });

  it('is opened by the page with what it measures, its place where the page kept one, and nothing else', () => {
    const { exposed, invoked } = bridgeOf('electron/preload.cjs');
    const engine = exposed.clavilux.engine as unknown as Record<string, Call>;
    void engine.scopesWindow({ open: true, loaded: true, language: 'ja', bounds: { x: 1, y: 2, width: 300, height: 200, more: 1 }, then: 'more' });
    expect(invoked.at(-1)).toEqual(['clavilux:engine-scopes-window',
      { open: true, loaded: true, language: 'ja', bounds: { x: 1, y: 2, width: 300, height: 200 } }]);
    void engine.scopesWindow({ open: 'yes' });
    expect(invoked.at(-1)).toEqual(['clavilux:engine-scopes-window', { open: false, loaded: false, language: undefined, bounds: undefined }]);
  });
});
