const { app, BrowserWindow, Menu, Notification, Tray, dialog, ipcMain, nativeImage, powerSaveBlocker, screen, session, shell } = require('electron');
const { spawn } = require('node:child_process');
// JSON strings can contain U+2028 and U+2029. Only LF separates protocol messages.
function readDocuments(stream, receive) {
  const decoder = new StringDecoder('utf8');
  let rest = '';
  const read = chunk => {
    const parts = (rest + decoder.write(chunk)).split('\n');
    rest = parts.pop() ?? '';
    for (const line of parts) receive(line.endsWith('\r') ? line.slice(0, -1) : line);
  };
  const end = () => {
    stream.off('data', read);
    rest += decoder.end();
    if (rest) receive(rest);
    rest = '';
  };
  stream.on('data', read);
  stream.once('end', end);
  return () => {
    stream.off('end', end);
    stream.off('data', read);
    rest = '';
  };
}
const {
  appendFileSync, constants, copyFileSync, createWriteStream, existsSync, lstatSync, mkdirSync, readFileSync, realpathSync, renameSync,
  statSync, writeFileSync,
} = require('node:fs');
const { copyFile, mkdir, open, readFile, readdir, realpath, rename, rm, stat, writeFile } = require('node:fs/promises');
// The disk as it is. The `fs` of Electron takes an archive (`.asar`), which is a file, for a folder, and keeps to what it first
// found there.
const { realpathSync: realpathOnDisk, statSync: statOnDisk } = require('original-fs');
const path = require('node:path');
const { StringDecoder } = require('node:string_decoder');
const { pathToFileURL, fileURLToPath } = require('node:url');
const pets = require('./pets.cjs');
const engine = require('./engine.cjs');
const themeFiles = require('./themes.cjs');
const aiModels = require('./models.cjs');
const oldNames = require('./oldnames.cjs');
const voice = require('./voice.cjs');

// What the user set for Columbina holds for Clavilux: every `COLUMBINA_X` of the environment is copied to `CLAVILUX_X` where
// that is not set, before anything reads it, so that the service and the engine inherit it as well.
const carriedVariables = oldNames.carryEnvironment(process.env, process.platform);

let window;
let service = null;
let stopping = null;
let exiting = false;
let serviceOperation = Promise.resolve();
let pendingServiceOperations = 0;
let closeTimer;
const approvedDirectories = new Set();
const indexPath = path.resolve(__dirname, '../dist/index.html');
const indexUrl = pathToFileURL(indexPath).href;
// The page of the window that takes a key. It shows nothing that a model wrote.
const keyPath = path.resolve(__dirname, '../dist/key.html');
const keyUrl = pathToFileURL(keyPath).href;
// The page of the window of the pet, and the pets that come with the application.
const petPath = path.resolve(__dirname, '../dist/pet.html');
const petUrl = pathToFileURL(petPath).href;
const petsBuiltIn = path.resolve(__dirname, '../dist/pets');
// The page of the floating window of the video scopes of the Color page (T19): it reaches the
// engine for its own scopes alone.
const scopesPath = path.resolve(__dirname, '../dist/scopes.html');
const scopesUrl = pathToFileURL(scopesPath).href;
/** What the window of the scopes may call of the engine: its own scopes. */
const SCOPE_WINDOW_METHODS = new Set(['scopes.subscribe', 'scopes.set', 'scopes.unsubscribe']);
// The window of the pet while it shows, what it was told last of the task, how it keeps looking
// at the task, and where a drag of the pet began: the pointer and the window.
let petWindow = null;
let petShown = { state: 'idle', label: '', bubble: '' };
let petLooking = null;
let petDrag = null;
/** How often the pet looks at what the service process wrote of its task, in milliseconds. */
const PET_LOOK_MS = 1000;
/** How large the window of the pet is: room for the pet, and for its bubble above it. */
const PET_SIZE = { width: 220, height: 240 };
/**
 * An assistant in the chat of another platform that the application runs: a command of the program,
 * set up in a window of its own that shows nothing that a model wrote. It has the name of the
 * platform; what is set up there, as the window says it; the fields of the document that the window
 * hands to the program; the pages that the window may open, which are the consoles where that is
 * made, and what they are; and whether its owner may let its agent change the files of its folder.
 *
 * Of each, the application runs one at most, and keeps the stopping of it while that lasts. Another
 * program may run one, such as a terminal: the program allows one of each at a time on a computer,
 * and says whether one runs. The window is kept while it is open, with the language that it speaks,
 * whether something was stored from it, and the promise that says so when it has closed. Whether
 * something is being stored is kept too, as the window is not closed then. So is how the last
 * assistant that the application ran ended where it did not end well, or why it did not start.
 */
function assistantOf(kind, name, what, fields, pages, where, writable = true) {
  const page = path.resolve(__dirname, `../dist/${kind}.html`);
  return {
    kind, name, what, fields, pages, where, writable, page, url: pathToFileURL(page).href,
    child: null, stopping: null, storing: false, ended: null,
    window: null, asked: { language: 'en' }, changed: false, closed: null,
  };
}
const assistants = {
  feishu: assistantOf('feishu', 'Feishu', 'the app of Feishu', ['domain', 'app_id', 'app_secret'],
    ['https://open.feishu.cn/app', 'https://open.larksuite.com/app'], 'the console of Feishu or Lark'),
  wecom: assistantOf('wecom', 'WeCom', 'the bot of WeCom', ['bot_id', 'secret'],
    ['https://work.weixin.qq.com/wework_admin/frame'], 'the admin console of WeCom'),
  // Its agents change no file, whatever the user says.
  qq: assistantOf('qq', 'QQ', 'the bot of QQ', ['app_id', 'secret'], ['https://q.qq.com/'],
    'the open platform of QQ', false),
};
// The bar of the window in each theme: the furthest surface of `src/ui/tokens.css`, and its text.
const titleBarThemes = {
  moonveil: { color: '#17161a', symbolColor: '#eceae4', height: 40 },
  moonwhite: { color: '#f5f4f0', symbolColor: '#1b1c24', height: 40 },
};
// How long the folder of the themes is let settle after a change before the page is told.
const THEMES_SETTLE_MS = 200;
/** The name of the file of a theme of the user's own that a choice names, or null. */
function customThemeOf(choice) {
  if (typeof choice !== 'string' || !choice.startsWith('custom:')) return null;
  const id = choice.slice('custom:'.length);
  return /^[a-z0-9-]{1,64}$/.test(id) ? id : null;
}
/** Whether a choice of a theme is one that can be kept: one of the two, or one of the user's own by a name that a file can have. */
const isThemeChoice = (choice) => (typeof choice === 'string' && Object.hasOwn(titleBarThemes, choice)) || customThemeOf(choice) !== null;
/**
 * What a choice of a theme looks like, as the windows are told it: one of the two, or the base
 * and the colours of a theme of the user's own whose file can be used. Null for anything else.
 */
function lookOfChoice(choice) {
  if (typeof choice === 'string' && Object.hasOwn(titleBarThemes, choice)) return { base: choice, colors: {} };
  const id = customThemeOf(choice);
  if (id === null) return null;
  const found = themeFiles.readTheme(themesFolder(), id);
  return found?.usable ? { base: found.base, colors: { ...found.colors } } : null;
}
/** A colour in hex that lets nothing through, as the bar of a window takes it; null for anything else. */
function solidOf(colour) {
  const hex = themeFiles.hexOf(colour);
  return hex === null ? null : hex.slice(0, 7);
}
/** The bar of the window in a look: the surface and the text that it names, or those of its base. */
function barOf(look) {
  const bar = titleBarThemes[look.base];
  return { color: solidOf(look.colors['ink-0']) ?? bar.color, symbolColor: solidOf(look.colors['moon-0']) ?? bar.symbolColor, height: bar.height };
}

// How much is kept of what a service wrote for errors: so many lines, and of a line so many characters.
const TAIL_LINES = 30;
const TAIL_LINE_CHARS = 400;
// How many folders are kept as recent projects.
const RECENT_MOST = 8;
// How long `clavilux setup` may take. It waits up to 30 seconds for a keyring that is locked.
const SETUP_MS = 45_000;
// How much of what it writes is read, in characters. Its answer is one line.
const SETUP_OUTPUT_MOST = 512 * 1024;
const NO_SETUP = 'No service program is set up for this application, so its services cannot be set up from here.';
// How much of what `clavilux login --status` writes is read: its line may hold the picture of the user.
const ACCOUNT_OUTPUT_MOST = 2 * 1024 * 1024;
// How long the program that signs in to GitHub is given to end after its input was closed.
const SIGN_IN_STOP_MS = 3_000;
// How long an assistant is given to end after its input was closed. It takes a few seconds to stop
// showing that it writes an answer, or to say so in the answers that it writes. Where it has not
// ended then, it is ended, and given a few seconds more to be gone; otherwise it is said not to have stopped.
const ASSISTANT_STOP_MS = 6_000;
const ASSISTANT_KILL_MS = 5_000;
// How long a line may be that an assistant writes of how it is doing. Its lines are short.
const ASSISTANT_LINE_MOST = 64 * 1024;
// The languages in which an assistant can say things by itself, such as its help, and the one for
// the language of the page that starts it. For a page in another language, the assistant goes by
// what its platform speaks.
const ASSISTANT_LANGUAGES = ['zh', 'en'];
// How hard the model of an assistant may be asked to think.
const EFFORTS = ['default', 'off', 'low', 'high', 'max'];
const assistantLanguageOf = (language) => (language === 'zh-CN' ? 'zh' : language === 'en' ? 'en' : null);
// How long the login shell of the user may take on macOS to say what it has, and how much of what it writes is read.
const LOGIN_SHELL_MS = 5_000;
const LOGIN_SHELL_OUTPUT_MOST = 64 * 1024;
// What the PATH of an application opened from the Finder leaves out on macOS: the programs of Homebrew, and /usr/local.
const MAC_PROGRAMS = ['/opt/homebrew/bin', '/opt/homebrew/sbin', '/usr/local/bin', '/usr/local/sbin'];
// The variables of the proxy, each in the two cases that programs read it in. The login shell is
// asked for them with the PATH: a user who sets a proxy for a terminal sets it there.
const SHELL_PROXIES = [['HTTPS_PROXY', 'https_proxy'], ['HTTP_PROXY', 'http_proxy'], ['ALL_PROXY', 'all_proxy'], ['NO_PROXY', 'no_proxy']];
const SHELL_VARIABLES = ['PATH', ...SHELL_PROXIES.flat()];

/**
 * How the bar of the window is drawn. The page draws the bar itself and leaves room for the
 * buttons of the system: on Windows and Linux they lie over its right end, in the colours of
 * the theme, and on macOS they stand at its left end, in the middle of its height.
 */
function windowBar(theme) {
  if (process.platform === 'darwin') return { titleBarStyle: 'hidden', trafficLightPosition: { x: 16, y: 13 } };
  return { titleBarStyle: 'hidden', titleBarOverlay: theme };
}
// What the shell says by itself, in every language that the interface speaks, each under the
// name that a page gives it. Everything else that is said is said by a page.
const EN_PET_TOOLS = {
  write: 'writing a file', edit: 'editing a file', patch: 'applying a patch', shell: 'running a command',
  read: 'reading a file', python: 'running Python', apply_patch: 'applying a patch',
  github_repos: 'listing GitHub repositories',
  github_read: 'reading from GitHub',
  github_checks: 'checking GitHub status',
  github_clone: 'cloning a GitHub repository',
  github_push: 'pushing to GitHub',
  github_open_pull_request: 'opening a GitHub pull request',
  github_comment: 'commenting on GitHub',
  todo_write: 'updating the to-do list',
};
const JA_PET_TOOLS = {
  write: 'ファイルの書き込み', edit: 'ファイルの編集', patch: 'パッチの適用', shell: 'コマンドの実行',
  read: 'ファイルの読み取り', python: 'Python の実行', apply_patch: 'パッチの適用',
  github_repos: 'GitHub リポジトリ一覧の取得',
  github_read: 'GitHub の読み取り',
  github_checks: 'GitHub チェックの確認',
  github_clone: 'GitHub リポジトリのクローン',
  github_push: 'GitHub へのプッシュ',
  github_open_pull_request: 'GitHub での PR 作成',
  github_comment: 'GitHub へのコメント投稿',
  todo_write: 'TODO リストの更新',
};
const ZH_PET_TOOLS = {
  write: '写入文件', edit: '编辑文件', patch: '应用补丁', shell: '运行命令',
  read: '读取文件', python: '运行 Python', apply_patch: '应用补丁',
  github_repos: '列出 GitHub 仓库',
  github_read: '读取 GitHub 内容',
  github_checks: '查看 GitHub 检查',
  github_clone: '克隆 GitHub 仓库',
  github_push: '推送到 GitHub',
  github_open_pull_request: '在 GitHub 创建 PR',
  github_comment: '在 GitHub 发表评论',
  todo_write: '更新待办列表',
};
const jaPetSubject = (tool) => {
  const named = Object.hasOwn(JA_PET_TOOLS, tool) ? JA_PET_TOOLS[tool] : tool;
  return /[A-Za-z0-9]$/.test(named) ? `${named} ` : named;
};
const WORDS = {
  en: { chooseFolder: 'Choose a project folder', chooseFiles: 'Choose files to attach', open: 'Open Clavilux', quit: 'Quit Clavilux', hidePet: 'Hide the pet',
    petWaiting: (tool) => (tool ? `Waiting for your approval of ${Object.hasOwn(EN_PET_TOOLS, tool) ? EN_PET_TOOLS[tool] : tool}.` : 'Waiting for your approval.'), petDone: 'Done.', petFailed: 'Something went wrong.',
    chooseExport: 'Export timeline', chooseMedia: 'Choose media to import', media: 'Video, audio and pictures', allFiles: 'All files',
    importStills: 'Import Stills', exportStills: 'Export Stills', stills: 'Still images', generateLut: 'Generate LUT', cube: 'Cube LUT',
    importTheme: 'Import a theme', exportTheme: 'Export the theme', themeFiles: 'Themes',
    importAppleLibrary: 'Choose an Apple Photos library to import', importPhotoFolder: 'Choose a folder of photos to import', appleLibraries: 'Apple Photos libraries',
    importPresets: 'Import presets', exportPresets: 'Export presets', presets: 'Presets',
    exportPhotos: 'Choose a folder to export the photos into',
    chooseWatermark: 'Choose a picture for the watermark', replace: 'Replace', cancel: 'Cancel',
    chooseDeliverFolder: 'Choose a folder to render into',
    importModel: 'Choose the files of a model to import', modelFiles: 'Models and libraries',
    chooseScript: 'Choose the script for IntelliScript', chooseSubtitles: 'Choose subtitles to import', chooseSceneCuts: 'Choose the scene cuts to load',
    saveTranscript: 'Export the transcription', saveSubtitles: 'Export subtitles', saveSceneCuts: 'Save the scene cuts',
    textFiles: 'Text files', subtitleFiles: 'Subtitles (SRT, WebVTT)', sceneCutFiles: 'Scene cuts',
    replaceFilms: (there, all) => `${there} of the ${all} files of this export are there already. Replace them?`,
    frameRate: 'Frame rate', needsRate: 'This clip of CinemaDNG does not say its frame rate. At what rate was it shot?' },
  ja: { chooseFolder: 'プロジェクトフォルダーを選択', chooseFiles: '添付するファイルを選択', open: 'Clavilux を開く', quit: 'Clavilux を終了', hidePet: 'ペットをしまう',
    petWaiting: (tool) => (tool ? `${jaPetSubject(tool)}の承認を待っています。` : '承認を待っています。'), petDone: '終わりました。', petFailed: 'うまくいきませんでした。',
    chooseExport: 'タイムラインを書き出す', chooseMedia: '読み込むメディアを選択', media: '動画・音声・画像', allFiles: 'すべてのファイル',
    importStills: 'スチルを読み込む', exportStills: 'スチルを書き出す', stills: '静止画', generateLut: 'LUT を生成', cube: 'Cube LUT',
    importTheme: 'テーマを読み込む', exportTheme: 'テーマを書き出す', themeFiles: 'テーマ',
    importAppleLibrary: '読み込む Apple 写真ライブラリを選択', importPhotoFolder: '読み込む写真のフォルダーを選択', appleLibraries: 'Apple 写真ライブラリ',
    importPresets: 'プリセットを読み込む', exportPresets: 'プリセットを書き出す', presets: 'プリセット',
    exportPhotos: '写真を書き出すフォルダーを選択',
    chooseWatermark: '透かしにする画像を選択', replace: '置き換える', cancel: 'キャンセル',
    chooseDeliverFolder: 'レンダリング先のフォルダーを選択',
    importModel: '読み込むモデルのファイルを選択', modelFiles: 'モデルとライブラリ',
    chooseScript: 'IntelliScript の台本を選択', chooseSubtitles: '読み込む字幕を選択', chooseSceneCuts: '読み込むシーンカットを選択',
    saveTranscript: '文字起こしを書き出す', saveSubtitles: '字幕を書き出す', saveSceneCuts: 'シーンカットを保存',
    textFiles: 'テキストファイル', subtitleFiles: '字幕（SRT、WebVTT）', sceneCutFiles: 'シーンカット',
    replaceFilms: (there, all) => `この書き出しの ${all} 個のファイルのうち ${there} 個がすでにあります。置き換えますか？`,
    frameRate: 'フレームレート', needsRate: 'この CinemaDNG クリップにはフレームレートが記録されていません。何 fps で撮影しましたか？' },
  'zh-CN': { chooseFolder: '选择项目文件夹', chooseFiles: '选择要附上的文件', open: '打开 Clavilux', quit: '退出 Clavilux', hidePet: '收起桌宠',
    petWaiting: (tool) => (tool ? `等你点头：${Object.hasOwn(ZH_PET_TOOLS, tool) ? ZH_PET_TOOLS[tool] : tool}。` : '等你点头。'), petDone: '做完了。', petFailed: '遇到点难题。',
    chooseExport: '导出时间线', chooseMedia: '选择要导入的媒体', media: '视频、音频和图片', allFiles: '所有文件',
    importStills: '导入静帧', exportStills: '导出静帧', stills: '静帧图像', generateLut: '生成 LUT', cube: 'Cube LUT',
    importTheme: '导入主题', exportTheme: '导出主题', themeFiles: '主题',
    importAppleLibrary: '选择要导入的 Apple 照片图库', importPhotoFolder: '选择要导入的照片文件夹', appleLibraries: 'Apple 照片图库',
    importPresets: '导入预设', exportPresets: '导出预设', presets: '预设',
    exportPhotos: '选择导出照片的文件夹',
    chooseWatermark: '选择用作水印的图片', replace: '替换', cancel: '取消',
    chooseDeliverFolder: '选择渲染到的文件夹',
    importModel: '选择要导入的模型文件', modelFiles: '模型和库',
    chooseScript: '选择 IntelliScript 的剧本', chooseSubtitles: '选择要导入的字幕', chooseSceneCuts: '选择要载入的场景切点',
    saveTranscript: '导出转录文本', saveSubtitles: '导出字幕', saveSceneCuts: '保存场景切点',
    textFiles: '文本文件', subtitleFiles: '字幕（SRT、WebVTT）', sceneCutFiles: '场景切点',
    replaceFilms: (there, all) => `这次导出的 ${all} 个文件里已有 ${there} 个。要替换它们吗？`,
    frameRate: '帧率', needsRate: '这段 CinemaDNG 素材没有记录帧率。它是用多少帧每秒拍的？' },
};
// The words of the menu of the application on macOS (`applicationMenu`), in every language that the interface speaks, as
// macOS itself words each item in that language, the switch of the full screen as AVKit words it. The one item that macOS has
// no words for, the switch of the tools of the page, is said in its words for the tools of a developer and for a switch. The
// English ones are those that Electron gives the items itself. About, Hide and Quit name the application, set apart from the
// words beside it by a space, as in the tray, though macOS writes none there.
const MENU_WORDS = {
  en: { about: (name) => `About ${name}`, settings: 'Settings…', services: 'Services', hide: (name) => `Hide ${name}`, hideOthers: 'Hide Others', showAll: 'Show All',
    quit: (name) => `Quit ${name}`, file: 'File', closeWindow: 'Close Window',
    edit: 'Edit', undo: 'Undo', redo: 'Redo', cut: 'Cut', copy: 'Copy', paste: 'Paste', pasteAndMatchStyle: 'Paste and Match Style',
    delete: 'Delete', selectAll: 'Select All', substitutions: 'Substitutions', showSubstitutions: 'Show Substitutions',
    smartQuotes: 'Smart Quotes', smartDashes: 'Smart Dashes', textReplacement: 'Text Replacement',
    speech: 'Speech', startSpeaking: 'Start Speaking', stopSpeaking: 'Stop Speaking',
    view: 'View', actualSize: 'Actual Size', zoomIn: 'Zoom In', zoomOut: 'Zoom Out', fullScreen: 'Toggle Full Screen',
    developerTools: 'Toggle Developer Tools', window: 'Window', minimize: 'Minimize', zoom: 'Zoom', bringAllToFront: 'Bring All to Front' },
  ja: { about: (name) => `${name} について`, settings: '設定…', services: 'サービス', hide: (name) => `${name} を非表示`, hideOthers: 'ほかを非表示', showAll: 'すべてを表示',
    quit: (name) => `${name} を終了`, file: 'ファイル', closeWindow: 'ウインドウを閉じる',
    edit: '編集', undo: '取り消す', redo: 'やり直す', cut: 'カット', copy: 'コピー', paste: 'ペースト', pasteAndMatchStyle: 'ペーストしてスタイルを合わせる',
    delete: '削除', selectAll: 'すべてを選択', substitutions: '自動置換', showSubstitutions: '自動置換を表示',
    smartQuotes: 'スマート引用符', smartDashes: 'スマートダッシュ記号', textReplacement: 'テキストの置換',
    speech: 'スピーチ', startSpeaking: '読み上げを開始', stopSpeaking: '読み上げを停止',
    view: '表示', actualSize: '実際のサイズ', zoomIn: '拡大', zoomOut: '縮小', fullScreen: 'フルスクリーンを切り替える',
    developerTools: 'デベロッパツールを切り替える', window: 'ウインドウ', minimize: 'しまう', zoom: '拡大/縮小', bringAllToFront: 'すべてを手前に移動' },
  'zh-CN': { about: (name) => `关于 ${name}`, settings: '设置…', services: '服务', hide: (name) => `隐藏 ${name}`, hideOthers: '隐藏其他', showAll: '全部显示',
    quit: (name) => `退出 ${name}`, file: '文件', closeWindow: '关闭窗口',
    edit: '编辑', undo: '撤销', redo: '重做', cut: '剪切', copy: '拷贝', paste: '粘贴', pasteAndMatchStyle: '粘贴并匹配样式',
    delete: '删除', selectAll: '全选', substitutions: '替换', showSubstitutions: '显示替换',
    smartQuotes: '智能引号', smartDashes: '智能破折号', textReplacement: '文本替换',
    speech: '语音', startSpeaking: '开始朗读', stopSpeaking: '停止朗读',
    view: '显示', actualSize: '实际大小', zoomIn: '放大', zoomOut: '缩小', fullScreen: '切换全屏幕',
    developerTools: '切换开发者工具', window: '窗口', minimize: '最小化', zoom: '缩放', bringAllToFront: '前置全部窗口' },
};
/**
 * The methods of the engine that the page may call. The view is attached and detached by the
 * shell alone, which holds the handle of the window. Media is imported from files that the user
 * chose in the dialog of the system; a transaction of the page may name no file (see
 * `transactionOfThePage`), and undo and redo go through the history of the engine.
 */
const PAGE_METHODS = new Set([
  'project.get', 'transaction.apply', 'history.undo', 'history.redo', 'media.make_proxy',
  // The facts of media of the project read again from their files, which name no other file.
  'media.refresh',
  // What the EXIF of the file of a still of the project says, read from it and changing nothing.
  'media.metadata',
  // A photo of the project shown by the timeline monitor in place of its timeline, and the thumbnails of photos, named by their ids.
  'viewer.photo', 'photo.thumbnail',
  // What the file of a photo of the project says of its lens, and the profiles of the Lensfun database that correct it, by its id.
  'photo.lens',
  // The presets of the Photo page, this user's apart from every project, named by their ids, and thumbnails of a photo with them.
  // A file of presets is read or written only where the dialog of the system chose it (`engine-photo-presets-import`, `-export`).
  'photo_presets.list', 'photo_presets.save', 'photo_presets.duplicate', 'photo_presets.rename', 'photo_presets.delete',
  'photo_presets.apply', 'photo.preset_thumbnails',
  // The tools of the Photo page on the photo shown, its selections and the empty sets of its layers, its jobs, its analysis and
  // the thumbnails of its layers: photos, layers, sets of the pixel store and jobs by their ids, and no file (a job's result is
  // written where the engine says, inside the project). The AI models: what is installed, the device, a model removed or checked
  // again by its id; a model is imported from a file only where the dialog of the system chose it (`ai.import`, the shell's).
  'photo.tool', 'photo.tool.set', 'photo.tool.action', 'photo.select', 'photo.select.preview', 'photo.selection.copy', 'photo.empty', 'photo.job',
  'photo.job.cancel', 'photo.analysis', 'photo.layer_thumbnails', 'ai.import.cancel', 'ai.models', 'ai.configure', 'ai.remove', 'ai.verify',
  // The AI features of video (spec of the video AI round, §19): its jobs and the cache of AI, transcripts, subtitles, scene cuts,
  // people, smart bins, beats, the noise that UltraNR is set by, faces and the Dialogue Matcher. They name media, timelines, clips,
  // tracks, transitions and jobs by their ids, and no file: the text of a script, of subtitles or of cuts is read from a file chosen
  // in the dialog of the system and written where Save As says, by the shell alone (`engine-choose-text-file`, `-save-text-file`).
  'video.job', 'video.job.cancel', 'video.jobs', 'video.cache', 'video.cache.clear', 'video.series', 'media.transcript', 'transcript.edit',
  'transcript.export', 'transcript.import', 'timeline.transcript', 'timeline.text_edit', 'subtitles.import', 'subtitles.export',
  'scene.probabilities', 'scene.add_to_pool', 'people.list', 'people.face', 'people.assign', 'people.reset', 'smart_bins.members',
  'media.beats', 'video.nr_analyze', 'face.detect', 'sound.dialogue_profile', 'sound.match_dialogue', 'sound.measure.cancel', 'timeline.import.cancel', 'still.import.cancel',
  // The LUTs of the folders that a node's LUT is looked for in (names only, nothing outside them),
  // and Display HDR On Viewers If Available, which the page sends again at each connect.
  'luts.list', 'view.display', 'view.viewport',
  // The plugins that read camera raw, as the engine found them in this user's folder of plugins: the page names no folder and no
  // program, and may ask the engine to read that folder again or to start what is installed there.
  'plugins.list',
  // Camera raw: which media of the project is camera raw and whether its plugin is there, and what is set of the developing of
  // a clip. Both name media and clips by their ids, and no file. The switch of the sidecars names none either.
  'raw.status', 'raw.get', 'raw.configure',
  // A multicam clip made of media of the project, which names them by their ids and no file; the Multicam Viewer, which names
  // none; clips of a timeline aligned (Auto Align Clips), recordings synced with their pictures (Auto Sync Audio), and a sync by
  // sound cancelled, all by ids.
  'multicam.create', 'multicam.viewer', 'timeline.auto_align', 'media.auto_sync_audio', 'sync.cancel',
  // Work done unasked and the render cache (PROTOCOL.md, "Render cache"): whether the user is there, the pause, the room of the
  // caches and their cleaning, the bands under the ruler, and a render of the cache asked for. They name clips by their ids and
  // frames, and no file: the folder of the caches is the project's.
  'app.presence', 'background.pause', 'cache.status', 'cache.budget', 'cache.clean', 'cache.bands', 'cache.render', 'cache.cancel',
  'transport.load', 'transport.play', 'transport.pause', 'transport.seek', 'transport.step', 'transport.state', 'transport.proxies',
  'transport.scrub_audio', 'transport.loop', 'transport.play_range',
  'view.place', 'view.show', 'timeline.duration', 'media.thumbnail', 'media.waveform', 'render.cancel',
  // What the Sync Bin of the Cut page shows: the media in sync with the clip under the playhead of a timeline, named by ids.
  'timeline.sync_bin',
  // The render queue and the render presets of the Deliver page (plan of phase 5, T11), where they name jobs and presets by
  // their ids alone. What names a file is the shell's: a job is added or changed with the folder chosen in the dialog
  // (`engine-queue-add`, `-change`), its name is worked out beforehand in that folder (`engine-queue-name`), and a file of presets is
  // read or written where the dialog says (`engine-render-presets-import`, `-export`). A preset names no picture of a watermark and
  // no path (see `renderPresetOfThePage`).
  'render.queue.list', 'render.queue.remove', 'render.queue.reorder', 'render.queue.clear', 'render.queue.start', 'render.queue.stop', 'render.queue.retry',
  'render.presets.list', 'render.presets.get', 'render.presets.save', 'render.presets.rename', 'render.presets.remove', 'render.presets.apply',
  // The preview of HDR Vivid, for its panel of the Deliver page: a timeline, a frame and numbers, and no file (see `hdrPreviewOfThePage`).
  'render.hdr.preview', 'render.hdr.preview.cancel',
  // The figures of the frame shown, which the Primaries palette's Auto Color reads.
  'scopes.statistics',
  // The scopes of the Color page, each a subscription of this connection (see `keepScopes`).
  'scopes.subscribe', 'scopes.set', 'scopes.unsubscribe',
  // The colour of a point of the picture, and the pointer on a view, for the pickers of the Color
  // page, the line of a wipe and the windows; on macOS, what the pointer does over the viewer,
  // which the page tells the view while it takes the pointer (`useViewerPointer`).
  'view.sample', 'view.pointer', 'view.input', 'window.bind', 'window.input', 'window.unbind',
  // The lines and dots that a page has the view of the timeline monitor draw over its picture: the
  // motion path of a clip on the Edit page. They name places of the picture, and no file.
  'view.overlay',
  // The Gallery of the Color page and the comparisons of its viewer, which name stills and albums
  // by their ids only: a wipe names no file (see `comparisonOfThePage`), and stills are imported
  // from files chosen in the dialog and exported where Save As says (`engine-still-import`, `-export`).
  'viewer.wipe', 'viewer.split', 'still.grab', 'still.get', 'still.apply', 'still.label', 'still.delete', 'still.move',
  'still.restore', 'still.copy',
  'gallery.list', 'gallery.thumbnail', 'gallery.album.create', 'gallery.album.rename', 'gallery.album.delete', 'grade.append_node',
  // The Highlight modes and Bypass Color of the Color page's viewer, and its thumbnails as they are
  // graded. Generate LUT names a file, which Save As chooses (`engine-export-lut`).
  'viewer.highlight', 'viewer.bypass', 'timeline.thumbnail',
  // Window presets, a library of this user's apart from every project (RM20 pp. 3198–3199).
  'window_presets.list', 'window_presets.save', 'window_presets.update', 'window_presets.delete', 'window_presets.apply',
  // The LUT browser's thumbnails and its Live Preview on the viewer, of LUTs named in the folders of
  // LUTs alone (the engine refuses any other name), and the Color Viewer LUT on the Color page alone.
  'luts.preview', 'viewer.preview', 'viewer.lut',
  // The Fusion view of the timeline monitor: the node of the composition of a clip that the Fusion
  // page looks at. It names a clip and a node by their ids, and no file.
  'viewer.fusion',
  // Window tracking (RM20 pp. 3231–3238): a track of the selected window, its stop, and the edits
  // of its track data, which name the window by its grade, node and id alone.
  'track.start', 'track.stop', 'track.edit',
  // The analysis of the stabilizer of a clip (RM20 pp. 633–634, 1064–1065), which names the
  // timeline and the clip by their ids alone, and is stopped by `track.stop`.
  'track.stabilize',
  // The meters, the loudness meter and the analyses of sound (phase 3, T9b), which name timelines,
  // clips, tracks and buses by their ids alone.
  'audio.standards', 'audio.meters', 'audio.loudness', 'audio.analyze', 'audio.normalize', 'audio.level_match', 'audio.level_profile', 'audio.cancel', 'audio.audition',
  'audio.eq_response', 'audio.dynamics_curve', 'audio.fx_meters', 'audio.soft_clip_curve', 'audio.noise_learn',
  'audio.monitor',
  'audio_presets.list', 'audio_presets.save', 'audio_presets.update', 'audio_presets.delete',
  // The recording of automation of the Fairlight page (T16): on and off, a control touched as the
  // timeline plays, and Punch In; they name a timeline and a setting of its mix alone. All Read,
  // Join Mix, Fill/Glide Range and Copy of automation (T16b) name a timeline and its owners alone.
  'automation.playback', 'automation.parameters',
  'automation.record', 'automation.touch', 'automation.punch', 'automation.punch_out',
  'automation.all_read', 'automation.join', 'automation.fill', 'automation.copy', 'clips.copy',
]);
/** The points on an edge of the cubes that Generate LUT makes (Reference Manual 20, p. 3413). */
const LUT_SIZES = [17, 33, 65];
/** The endings of the pictures that the engine makes stills of (PNG, TIFF, OpenEXR; not JPEG, which is Y'CbCr). */
const STILL_ENDINGS = ['png', 'tif', 'tiff', 'exr'];
/** The most bytes of a text file that the AI tools read, and of a text that they write (spec of the video AI round, §17.1): 16 MiB. */
const TEXT_FILE_MOST = 16 * 1024 * 1024;
/**
 * The text files that the windows of the AI tools read, by their kind (spec of the video AI round, §17.1): the script of
 * IntelliScript, subtitles of SRT or WebVTT to import, and the cuts of the Scene Detect window; each with the title of its dialog
 * and the name of its files in `WORDS`, and its endings, the first offered first.
 */
const TEXT_OPENED = {
  script: { title: 'chooseScript', files: 'textFiles', endings: ['txt'] },
  subtitles: { title: 'chooseSubtitles', files: 'subtitleFiles', endings: ['srt', 'vtt'] },
  scene_cuts: { title: 'chooseSceneCuts', files: 'sceneCutFiles', endings: ['json'] },
};
/** And those that they write where Save As says: a transcription as text, subtitles, and the cuts of the Scene Detect window. */
const TEXT_SAVED = {
  transcript: { title: 'saveTranscript', files: 'textFiles', endings: ['txt'] },
  subtitles: { title: 'saveSubtitles', files: 'subtitleFiles', endings: ['srt', 'vtt'] },
  scene_cuts: { title: 'saveSceneCuts', files: 'sceneCutFiles', endings: ['json'] },
};
/** The endings of the files that the engine reads as media, offered first in the dialog. */
const MEDIA_ENDINGS = [
  'mp4', 'm4v', 'mov', 'mkv', 'webm', 'avi', 'ts', 'm2ts', 'm2t', 'mts', 'mpg', 'mpeg', 'vob', 'mxf', 'exr', 'braw',
  'wav', 'mp3', 'flac', 'ogg', 'oga', 'ogv', 'opus', 'aac', 'm4a', 'png', 'jpg', 'jpeg', 'webp',
  'tif', 'tiff', 'heic', 'heif', 'avif',
  // Camera raw that the engine reads with LibRaw: CinemaDNG (a DNG of a sequence), and the raw
  // files of cameras as stills.
  'dng', '3fr', 'arw', 'cr2', 'cr3', 'crw', 'dcr', 'erf', 'iiq', 'kdc', 'mef', 'mos', 'mrw', 'nef',
  'nrw', 'orf', 'pef', 'raf', 'raw', 'rw2', 'rwl', 'sr2', 'srf', 'srw',
];
/**
 * The rates that are offered for a clip of CinemaDNG whose frames say none (`needs_rate` of
 * `media.import`), as the engine writes a rate.
 */
const SEQUENCE_RATES = [
  { label: '23.976', rate: { num: 24000, den: 1001 } }, { label: '24', rate: { num: 24, den: 1 } },
  { label: '25', rate: { num: 25, den: 1 } }, { label: '29.97', rate: { num: 30000, den: 1001 } },
  { label: '30', rate: { num: 30, den: 1 } }, { label: '48', rate: { num: 48, den: 1 } },
  { label: '50', rate: { num: 50, den: 1 } }, { label: '59.94', rate: { num: 60000, den: 1001 } },
  { label: '60', rate: { num: 60, den: 1 } },
];
/** A rate as a page names it, where it is one: whole numbers above 0. */
function rateAsked(rate) {
  const whole = (value) => Number.isSafeInteger(value) && value > 0;
  return rate !== null && typeof rate === 'object' && whole(rate.num) && whole(rate.den) ? { num: rate.num, den: rate.den } : null;
}
/**
 * Ask the user the rate of a clip of CinemaDNG at `file` whose frames say none, in a box of the
 * system over `window`; the rate of the timeline that the page shows (`preferred`) is offered
 * first where it is one of them. Null where the user cancels.
 */
async function askSequenceRate(window, words, file, preferred) {
  const labels = SEQUENCE_RATES.map((one) => one.label);
  const at = preferred === null ? -1
    : SEQUENCE_RATES.findIndex((one) => one.rate.num * preferred.den === preferred.num * one.rate.den);
  const answer = await dialog.showMessageBox(window, {
    type: 'question', buttons: [...labels, words.cancel], defaultId: at >= 0 ? at : 1, cancelId: labels.length, noLink: true,
    title: words.frameRate, message: words.needsRate, ...(typeof file === 'string' ? { detail: file } : {}),
  });
  return SEQUENCE_RATES[answer?.response]?.rate ?? null;
}
/** Where the studio keeps its project in a project folder: in `.clavilux`, or `.columbina` where that could not be moved (`projectFolderName`). */
const STUDIO_FOLDER = ['.clavilux', 'studio'];
/** How long the migration of the old projects of a folder may take, and how much of what it writes is read. */
const MIGRATE_MS = 10 * 60_000;
const MIGRATE_OUTPUT_MOST = 1024 * 1024;
/** How many old projects the page is told of, how many lines of each, and how long a line is. */
const MIGRATIONS_TOLD_MOST = 200;
const MIGRATION_LINES_MOST = 50;
const MIGRATION_LINE_MOST = 2000;
/**
 * The folders whose old projects were looked at while the application runs, by their key: `running`,
 * `done` where nothing was left to do, `again` where something failed and is tried the next time.
 */
const migrations = new Map();
/**
 * How much of a line that an import of photos writes is read: its last line is what it did, the
 * first thousand of what it left out and of its notes. How many of each the page is told, and of what kinds.
 */
const PHOTO_IMPORT_LINE_MOST = 4 * 1024 * 1024;
const PHOTOS_TOLD_MOST = 1000;
const PHOTO_PHASES = ['scan', 'albums', 'photos', 'videos', 'order'];
const PHOTO_OMISSIONS = ['icloud', 'referenced', 'missing', 'unreadable', 'not_still', 'refused', 'apple'];
const NO_PHOTO_IMPORT = 'There is no program of the service here to import photos with.';
/** How far from the corner of the window a viewer may lie, and how large it may be, in pixels of the screen. */
const VIEW_PLACE_MOST = 32_768;
const VIEW_SIZE_MOST = 16_384;
// What the start at login gives the application, which then waits in the tray with its window put away.
const HIDDEN = '--hidden';
// The project that the service of the moment works in: the process, its folder, and whether it is a replay.
let serviceProject = null;
// The files that the user chose or dropped to go with a message, by the ids that the page knows
// them by. The page is told their names and sizes, and never where they lie.
const attachments = new Map();
let attachmentNumber = 0;
/**
 * How large a file that goes with a message may be, and how many go with one message. The page writes the size of a file as
 * the system counts it (`sizeOf` of `src/app/attachments.ts`), and says that a file larger than 25 MB is not taken: so a MB is
 * 1,000,000 bytes on macOS, as the Finder counts it, and 1,048,576 bytes elsewhere, as Windows counts it.
 */
const ATTACHMENT_MOST_BYTES = process.platform === 'darwin' ? 25_000_000 : 25 * 1024 * 1024;
const ATTACHMENTS_MOST = 10;
/** How many chosen files the shell holds at most, for all the messages that are being written. */
const ATTACHMENTS_HELD_MOST = 200;
/** Where the files that go with messages are kept in a project, from its folder: in `.clavilux`, or `.columbina` as above. */
const ATTACHMENTS_FOLDER = ['.clavilux', 'attachments'];
/** The kinds of picture that may be pasted, with the ending of the file that each is written to. */
const PASTED_KINDS = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/gif': 'gif', 'image/webp': 'webp' };
let pastedNumber = 0;
/** The folder of the shell's own that pasted pictures are written to. */
const pastedFolder = () => path.join(app.getPath('temp'), 'clavilux-pasted');
// The pictures that were pasted before are let go of when the application starts, for no message
// holds them any more: one application at a time. A picture is pasted only once this is done.
let clearingPasted = Promise.resolve();
// The files that are being copied into a project for a message just now, by their paths, with how
// many copies of each are under way: a pasted picture among them is removed only once they are done.
const keeping = new Map();
/** Remove a pasted picture that nothing holds or copies any longer; a file outside the folder of pasted pictures stays. */
async function dropPasted(file) {
  if (path.relative(pastedFolder(), path.dirname(file)) !== '') return;
  if (keeping.has(file) || [...attachments.values()].some((held) => held.path === file)) return;
  await rm(file, { force: true }).catch(() => undefined);
}
// Where a package asks which version of the application is the newest: the releases of its
// repository on GitHub. The page of a release is named here as well, so that the page is never
// told an address of GitHub's answer to open.
const RELEASES = 'https://api.github.com/repos/Yueran-ML/agent-harness/releases?per_page=30';
const RELEASE_PAGE = 'https://github.com/Yueran-ML/agent-harness/releases/tag/desktop-v';
/** How long GitHub is given to answer, and how long an answer is taken as it is before GitHub is asked again. */
const UPDATE_MS = 15_000;
const UPDATE_KEPT_MS = 60 * 60_000;
/** How much of the answer is read, in characters. A list of thirty releases is far less. */
const UPDATE_OUTPUT_MOST = 4 * 1024 * 1024;
// What GitHub said last, and when, and the question that is under way.
let updateKnown = null;
let updateAsking = null;
// The session that asks GitHub: one of its own, kept in memory only. The session of the window
// lets nothing out but the files of the application, and stays so.
const RELEASES_PARTITION = 'clavilux-releases';
let releasesSession = null;
/**
 * The height of a window that opens over the main one: as it is asked for, or that of the work area
 * of the screen that the main window is on, where that is less.
 */
const heightOnScreen = (asked) => Math.min(asked, screen.getDisplayMatching(window.getBounds()).workArea.height);
/** The language that a page names, if the shell speaks it, and English if not. */
const spoken = (language) => (typeof language === 'string' && Object.hasOwn(WORDS, language) ? language : 'en');
/**
 * What a dialog of the system for files and folders is given. On macOS it comes down from the window as a sheet, which has no
 * title bar to show its title in: what it asks for is said in its message there, which only macOS shows.
 */
function dialogOptions(options) {
  return process.platform === 'darwin' && typeof options.title === 'string' ? { ...options, message: options.title } : options;
}
/**
 * The properties of a dialog of the system that chooses media or stills to import. macOS takes the folders of AVCHD and BDMV in
 * which a camera keeps its clips (`PRIVATE/AVCHD/BDMV/STREAM` on a card) for packages, as it takes the libraries of Final Cut Pro
 * and iMovie, and its dialog shows a package as one file, which it does not go into. There the dialog opens packages as folders,
 * as that of Windows opens those folders: no package is media that the engine reads. Elsewhere the properties are as they are given.
 */
function intoPackages(properties) {
  return process.platform === 'darwin' ? [...properties, 'treatPackageAsDirectory'] : properties;
}
// The window for the key while it is open, what it was opened for, whether something was
// stored or deleted from it, and the promise that says so when it has closed.
let keyWindow = null;
// The floating window of the video scopes while it is open, and what the page said last of what it
// measures: whether the timeline viewer has something loaded, and the language it speaks in.
let scopesWindow = null;
let scopesAsked = { loaded: false, language: 'en' };
// Counted each time the window of the scopes lets its scopes go, so that a scope it asked for
// before is let go as it is answered (see `clavilux-scopes:call`).
let windowScopesRound = 0;
let keyAsked = { service: null, language: 'en' };
let keyChanged = false;
let keyClosed = null;
// How many stores and deletions of the window for the key are under way: it is not closed meanwhile,
// so that whoever waits for it hears what was stored.
let keyStoring = 0;
// The services that the window for the key was told of last, and the pages on which their keys are made.
let keyListed = { names: [], pages: [] };
// The services that the main window was told of last, by name. A model is listed and kept for one of them.
let mainListed = [];
// What the service of the moment wrote last for errors. It is told of when the service has ended.
let lastWords = { lines: [], rest: '' };
// What is kept from one start to the next. Read when the application is ready.
let preferences = {
  theme: 'moonveil', recent: [], githubSkipped: false, feishuOn: false, feishuLanguage: null,
  wecomOn: false, wecomLanguage: null, qqOn: false, qqLanguage: null, language: null,
  petOn: false, pet: 'builtin/moon', petAt: null, videoTools: false, dxc: null, zoom: 1, version: null,
};
// What the windows wear, as the theme that was chosen looks: its base and the colours of a theme
// of the user's own. And the watch over the folder of the themes, once the page has listed them.
let themeLook = { base: 'moonveil', colors: {} };
let themesWatch = null;
// The icon in the tray, once the window was put away there, and whether the user asked from there to quit.
let tray = null;
let quitting = false;
// Whether the window was asked for before it was there: by a second start while the first one began.
let wanted = false;
let reopenOnQuit = false;
let flashing = false;
// The notification that shows, held so that it is not cleared away while it does.
let shown = null;
// On macOS, what the login shell of the user said of its variables, and the asking for it while it lasts.
let loginShell = null;
let askingLoginShell = null;
// The program that signs in to GitHub while it waits for the user. There is one at most.
let signingIn = null;
// The engine of the studio while a project is open in it: its number, which every event to the
// page carries, the directory of its project, and the session with it. Opened and closed one
// after the other.
let studio = null;
let studioNumber = 0;
let studioOperation = Promise.resolve();
// The viewer of the studio: where the page keeps it, in pixels of the screen from the corner of
// the client area; whether the page wants it shown; whether it is blank, hidden because the page
// is being loaded again until it says where the viewer is; whether the engine shows it now; how
// the view of the engine stands there: `none`, `attaching`, `attached`, `unsupported` (a system
// that has nothing to show it with, or an engine without a window) or `failed`; the number of the
// view that was made last, and what the page was told of it last; and, on macOS, what the engine
// told last of whether the view takes the pointer (`view.pointer_taken`), which the page tells the
// view where it does.
const MONITORS = ['source', 'timeline'];
const viewers = Object.fromEntries(MONITORS.map(monitor => [monitor, { rect: null, shown: true, blank: false, sent: true, state: 'none', generation: 0, told: null, taken: null }]));

app.setName('Clavilux');
if (process.platform === 'win32') app.setAppUserModelId('dev.clavilux.desktop');
// The user data of Columbina becomes that of Clavilux before anything reads it: the lock of one application at a time lies
// there too. Where it cannot be moved, as while Columbina runs over it, it is used where it is for this run.
const userDataMoved = oldNames.moveUserData(app.getPath('appData'), app.getPath('userData'), process.platform, alive);
if (path.resolve(userDataMoved.folder) !== path.resolve(app.getPath('userData'))) app.setPath('userData', userDataMoved.folder);

const logPath = () => path.join(app.getPath('logs'), 'clavilux-service.log');
const engineLogPath = () => path.join(app.getPath('logs'), 'clavilux-engine.log');
const assistantLogPath = (one) => path.join(app.getPath('logs'), `clavilux-${one.kind}.log`);
/** Whether the application runs an assistant: in Feishu, in WeCom, or in both. */
const anyAssistant = () => Object.values(assistants).some((one) => one.child !== null);
const preferencesPath = () => path.join(app.getPath('userData'), 'preferences.json');
/** The folder of the themes of the user's own. */
const themesFolder = () => path.join(app.getPath('userData'), 'themes');

/** Write a line of what was moved from the old name, or could not be, to the log of the service, which the user can show. */
function noteRename(line) {
  try {
    mkdirSync(path.dirname(logPath()), { recursive: true });
    appendFileSync(logPath(), `[clavilux] ${line}\n`, 'utf8');
  } catch { /* The log cannot be written: the application works all the same. */ }
}
/** Say in the log how a folder of the old name was moved, or why it is used where it is for this run. */
function noteMoved(what, from, moved) {
  if (moved.moved) noteRename(`${what}: ${from} was moved to ${moved.folder}.`);
  else if (moved.error) noteRename(`${what}: ${from} could not be moved (${moved.error.message}), and is used where it is for this run.`);
}
/** The folder beside the home of the program where the chat works, once it was settled at the start: `Clavilux`, or `Columbina`. */
let besideFolder = null;
/**
 * The home of the program: the folder that `CLAVILUX_HOME` names, else `.clavilux` in the user's folder, as the service finds
 * it. Where `~/.columbina` could not be moved there at the start, `CLAVILUX_HOME` names it for this run.
 */
function programHome() {
  return oldNames.homeOf(process.env, app.getPath('home')).folder;
}
/**
 * Move what Columbina kept in the user's folder to the names of Clavilux, once, as the service does where it starts first:
 * `~/.columbina` to `~/.clavilux` where the environment names no home, `Columbina` beside the home to `Clavilux`, and on
 * Windows the folder of the AI models in the local application data. What cannot be moved is used where it is for this run,
 * and the processes that are started from here are told so through their environment.
 */
function settleOldFolders() {
  for (const name of carriedVariables) noteRename(`${name} is taken from ${oldNames.OLD.variable}${name.slice(oldNames.NEW.variable.length)}.`);
  const userHome = app.getPath('home');
  const home = oldNames.moveHome(process.env, userHome);
  noteMoved('The home of the program', path.join(userHome, oldNames.OLD.dot), home);
  if (home.error) process.env.CLAVILUX_HOME = home.folder;
  const beside = oldNames.moveBeside(home.folder);
  noteMoved('The folder of the assistants and the chat', path.join(path.dirname(home.folder), oldNames.OLD.name), beside);
  besideFolder = beside.folder;
  const ai = oldNames.moveAiRoot(process.env, process.platform);
  if (ai !== null) {
    noteMoved('The folder of the AI models', path.join(process.env.LOCALAPPDATA, oldNames.OLD.name), ai);
    if (ai.error) process.env.CLAVILUX_AI_HOME = ai.folder;
  }
  noteMoved('The user data of the application', path.join(app.getPath('appData'), oldNames.OLD.name), userDataMoved);
}
/** The folders of projects whose `.columbina` could not be moved, which the log has told of already. */
const projectsUnmoved = new Set();
/**
 * The name of the folder of the program in a project folder: `.clavilux`, moved from `.columbina` there the first time it is
 * needed, as the service does. The worktrees that Clavilux made in it are repaired then, since git names them by their paths.
 * Where it cannot be moved, `.columbina` is used for this run.
 */
function projectFolderName(cwd) {
  const moved = oldNames.moveProjectFolder(cwd);
  if (moved.moved) {
    noteMoved('The folder of the project', path.join(cwd, oldNames.OLD.dot), moved);
    void repairWorktrees(cwd, moved.folder);
  } else if (moved.error && !projectsUnmoved.has(directoryKey(cwd))) {
    projectsUnmoved.add(directoryKey(cwd));
    noteMoved('The folder of the project', path.join(cwd, oldNames.OLD.dot), moved);
  }
  return moved.name;
}
/**
 * Tell git where the worktrees of a project folder lie now that the folder of the program that holds them was renamed
 * (`git worktree repair`). Where git is not there or fails, the user can run it.
 */
async function repairWorktrees(cwd, folder) {
  const root = path.join(folder, 'worktrees');
  const names = await readdir(root).catch(() => []);
  const trees = names.map((name) => path.join(root, name)).filter(isFolder);
  if (trees.length === 0) return;
  await new Promise((resolve) => {
    let child;
    try {
      const env = bundledEnvironment();
      const rootPath = realpathSync(cwd);
      const git = (env.PATH ?? env.Path ?? '').split(path.delimiter)
        .filter(dir => path.isAbsolute(dir))
        .map(dir => path.join(dir, process.platform === 'win32' ? 'git.exe' : 'git'))
        .find(file => {
          try {
            const relative = path.relative(rootPath, realpathSync(file));
            return (path.isAbsolute(relative) || relative.startsWith('..' + path.sep)) && statSync(file).isFile();
          } catch { return false; }
        });
      if (!git) throw new Error('Git was not found outside the project.');
      child = spawn(git, ['worktree', 'repair', ...trees], { cwd, env, windowsHide: true, stdio: 'ignore' });
    } catch (error) {
      noteRename(`git worktree repair could not run in ${cwd}: ${error.message}`);
      resolve();
      return;
    }
    child.on('error', (error) => { noteRename(`git worktree repair could not run in ${cwd}: ${error.message}`); resolve(); });
    child.on('close', (code) => {
      if (code !== 0) noteRename(`git worktree repair ended with ${code} in ${cwd}: run it there for ${trees.join(', ')}.`);
      resolve();
    });
  });
}

/** Text as it may be shown: on one line, without what steers a terminal. */
function plain(text) {
  return text
    .replace(/\u001b\[[0-9;?]*[ -/]*[@-~]/g, '')
    .replace(/[\u0000-\u001f\u007f]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}
/** The beginning of a text that is longer than it may be, marked as cut. */
function short(text, most) {
  const characters = Array.from(text);
  return characters.length > most ? `${characters.slice(0, most).join('')}…` : text;
}
/** Keep the last lines that a service writes for errors, and return where they are kept. */
function listenForErrors(child) {
  const words = { lines: [], rest: '' };
  const decoder = new StringDecoder('utf8');
  child.stderr.on('data', (chunk) => {
    // What ends a line on Windows beside the line feed is taken out with whatever else steers a terminal.
    const parts = (words.rest + decoder.write(chunk)).split('\n');
    // A line without an end is not held without bound either.
    words.rest = parts.pop().slice(0, 4 * TAIL_LINE_CHARS);
    for (const part of parts) {
      const line = plain(part);
      if (line) words.lines.push(short(line, TAIL_LINE_CHARS));
    }
    if (words.lines.length > TAIL_LINES) words.lines.splice(0, words.lines.length - TAIL_LINES);
  });
  return words;
}
/** What was kept at the last start, as far as it can be used. Anything else is left out. */
let preferencesWritable = true;
function readPreferences() {
  let kept = null;
  const source = preferencesPath();
  try {
    kept = JSON.parse(readFileSync(source, 'utf8'));
    if (!kept || typeof kept !== 'object' || Array.isArray(kept)) throw new Error('Expected a preferences object');
  } catch (problem) {
    if (problem.code !== 'ENOENT') {
      const backup = source + '.unreadable-' + Date.now();
      try {
        copyFileSync(source, backup, constants.COPYFILE_EXCL);
        noteRename(`Unreadable preferences saved at ${backup}: ${problem.message}`);
      } catch (error) {
        preferencesWritable = false;
        noteRename(`Could not preserve preferences. Writes disabled: ${error.message}`);
      }
    }
    kept = null;
  }
  // Whatever the file holds, only a theme that there can be and folders that can be folders are taken from it.
  const given = kept ?? {};
  const theme = isThemeChoice(given.theme) ? given.theme : 'moonveil';
  const recent = [];
  // The key of each folder is worked out once, as on macOS the disk is asked for it.
  const keys = new Set();
  for (const folder of Array.isArray(given.recent) ? given.recent : []) {
    if (typeof folder !== 'string' || !path.isAbsolute(folder)) continue;
    const key = directoryKey(folder);
    if (keys.has(key)) continue;
    keys.add(key);
    recent.push(folder);
    if (recent.length === RECENT_MOST) break;
  }
  // Whether the user said on the first page that GitHub can wait, whether each assistant ran when
  // the user last started or stopped it, in which language it said things by itself, and the
  // language of the page, in which the menu of the tray speaks before the page has said it.
  const known = (language) => (ASSISTANT_LANGUAGES.includes(language) ? language : null);
  return {
    scopeBounds: scopesBounds(given.scopeBounds),
    mainBounds: scopesBounds(given.mainBounds), maximized: given.maximized === true,
    theme, recent, githubSkipped: given.githubSkipped === true,
    feishuOn: given.feishuOn === true, feishuLanguage: known(given.feishuLanguage),
    wecomOn: given.wecomOn === true, wecomLanguage: known(given.wecomLanguage),
    qqOn: given.qqOn === true, qqLanguage: known(given.qqLanguage),
    language: typeof given.language === 'string' && Object.hasOwn(WORDS, given.language) ? given.language : null,
    // Whether the pet shows, which one, and where it stood.
    petOn: given.petOn === true,
    pet: typeof given.pet === 'string' && /^(builtin|user)\/[^\\/]{1,128}$/.test(given.pet) ? given.pet : 'builtin/moon',
    petAt: Number.isInteger(given.petAt?.x) && Number.isInteger(given.petAt?.y) ? { x: given.petAt.x, y: given.petAt.y } : null,
    // Whether the agent of a project is given the tools of video and photo (CLAVILUX_VIDEO). Off unless the user turned it on.
    videoTools: given.videoTools === true,
    // Whether the user accepted the terms of the DirectX Shader Compiler that the engine brings, or declined them; null where
    // they were not asked yet (see `dxcEnvironment`).
    dxc: given.dxc === 'accepted' || given.dxc === 'declined' ? given.dxc : null,
    // The step of zoom that the user chose last, one of ZOOM_STEPS (100 % where none or another was kept).
    zoom: ZOOM_STEPS.includes(given.zoom) ? given.zoom : 1,
    // The version of the application that writes the file: one of 0.1.10 or before wrote none (see `backUpOlderPreferences`).
    version: app.getVersion(),
  };
}
/** The copy of the preferences that the first start of this version keeps of those of an older one. */
const OLDER_PREFERENCES = 'preferences.0.1.10.json';
/**
 * Keep a copy of the preferences of a version of the application that wrote no version into them (0.1.10 and before), once, as
 * that version wrote them, beside them: going back to it can begin from the copy. That version reads the file of this one all
 * the same, as it takes the keys that it knows and leaves out the others. A copy that is there already is never written over.
 */
function backUpOlderPreferences() {
  const file = preferencesPath();
  let kept = null;
  try { kept = JSON.parse(readFileSync(file, 'utf8')); } catch { return; }
  if (kept === null || typeof kept !== 'object' || Array.isArray(kept) || typeof kept.version === 'string') return;
  try { copyFileSync(file, path.join(path.dirname(file), OLDER_PREFERENCES), constants.COPYFILE_EXCL); } catch { /* It is there already, or cannot be made. */ }
}
/** Write down what is kept. It is written beside its place and moved there, so that a start never finds half of it. */
function keepPreferences() {
  if (!preferencesWritable) return;
  const file = preferencesPath();
  try {
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(`${file}.tmp`, `${JSON.stringify(preferences, null, 2)}\n`, 'utf8');
    renameSync(`${file}.tmp`, file);
  } catch { /* What cannot be kept is chosen again at the next start. */ }
}
/**
 * Put a folder that the user chose first among the recent projects. Its key is given where it was worked out already, as on
 * macOS the disk is asked for it.
 */
function remember(cwd, key = directoryKey(cwd)) {
  const others = preferences.recent.filter((known) => directoryKey(known) !== key);
  preferences.recent = [cwd, ...others].slice(0, RECENT_MOST);
  keepPreferences();
}
/** Whether a folder is there: on the disk itself, where an archive (`.asar`) is a file. */
function isFolder(folder) {
  try { return statOnDisk(folder).isDirectory(); } catch { return false; }
}
/**
 * The packages of macOS by their extensions: folders that the Finder shows as a file, and opens as a double click does. An
 * application (`.app`) is started; what the system loads, such as a pane of the settings or a screen saver, is installed; and a
 * document is opened in its application. A bundle of another extension is known by what it holds (`packageOnMac`).
 */
const MAC_PACKAGES = new Set([
  'app', 'appex', 'xpc', 'bundle', 'plugin', 'framework', 'kext', 'dext', 'systemextension', 'prefpane', 'saver', 'slidesaver',
  'qlgenerator', 'mdimporter', 'component', 'colorpicker', 'osax', 'service', 'wdgt', 'workflow', 'action', 'scptd', 'mpkg', 'pkg',
  'xctest', 'rtfd', 'photoslibrary', 'photolibrary', 'aplibrary', 'fcpbundle', 'imovielibrary', 'theater', 'logicx', 'band', 'key',
  'pages', 'numbers', 'xcodeproj', 'xcworkspace', 'playground', 'xcarchive', 'sparsebundle', 'download', 'pvm', 'vmwarevm', 'utm',
]);
/**
 * Whether the Finder of macOS may take a folder for a package, which it opens as a file. Which folders those are the system alone
 * knows, by the extensions that it and the applications claim and by a mark that a folder may bear. So a folder is taken for one
 * here by its extension, or where it holds what a bundle holds (`Contents/Info.plist`), whatever its name: an application does.
 */
function packageOnMac(own) {
  if (process.platform !== 'darwin') return false;
  if (MAC_PACKAGES.has(path.extname(own).slice(1).toLowerCase())) return true;
  try {
    statOnDisk(path.join(own, 'Contents', 'Info.plist'));
    return true;
  } catch {
    return false;
  }
}
/**
 * The folder that this path leads to, by its own path, for `shell.openPath` to open; undefined where there is none to open.
 * Anything else it opens as a double click does, which runs a program or a script. It does not follow a link that a path ends in:
 * one made for a file is a file to it, though it may lead to a folder. So the links are followed here. And no name in the path of
 * the folder may end in a dot or a blank: Windows leaves those out, and may find a file by a path by which Node finds a folder.
 * On macOS a package is no folder to open either: the Finder opens it as a file, and an application that it is is started.
 */
function folderToOpen(folder) {
  let own;
  try { own = realpathOnDisk(folder); } catch { return undefined; }
  return isFolder(own) && !/[. ](?:[\\/]|$)/.test(own) && !packageOnMac(own) ? own : undefined;
}

function checkSender(event) {
  if (!window || event.sender !== window.webContents || event.senderFrame !== window.webContents.mainFrame || event.senderFrame.url !== indexUrl) {
    throw new Error('IPC sender is not the application window.');
  }
}
function checkScopesSender(event) {
  if (!scopesWindow || event.sender !== scopesWindow.webContents || event.senderFrame !== scopesWindow.webContents.mainFrame
    || event.senderFrame.url !== scopesUrl) {
    throw new Error('IPC sender is not the window of the scopes.');
  }
}
function checkKeySender(event) {
  if (!keyWindow || event.sender !== keyWindow.webContents || event.senderFrame !== keyWindow.webContents.mainFrame || event.senderFrame.url !== keyUrl) {
    throw new Error('IPC sender is not the window for the key.');
  }
}
function checkAssistantSender(event, one) {
  const opened = one.window;
  if (!opened || event.sender !== opened.webContents || event.senderFrame !== opened.webContents.mainFrame || event.senderFrame.url !== one.url) {
    throw new Error(`IPC sender is not the window for ${one.what}.`);
  }
}
function checkPetSender(event) {
  if (!petWindow || event.sender !== petWindow.webContents || event.senderFrame !== petWindow.webContents.mainFrame || event.senderFrame.url !== petUrl) {
    throw new Error('IPC sender is not the window of the pet.');
  }
}
/** A window opens no other window, goes to no other page and holds no page inside its own. */
function closeToTheWorld(opened) {
  if (process.platform !== 'darwin' && opened !== window) opened.removeMenu?.();
  opened.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  opened.webContents.on('will-navigate', (event) => event.preventDefault());
  opened.webContents.on('will-attach-webview', (event) => event.preventDefault());
}
function tell(channel, value) {
  if (window && !window.isDestroyed() && !window.webContents.isDestroyed()) window.webContents.send(channel, value);
}
/** Draw the bar of the main window, and what lies behind the page, in the colours of a theme. */
function showBar(bar) {
  if (process.platform === 'win32' || process.platform === 'linux') window.setTitleBarOverlay({ ...bar, height: Math.round(bar.height * zoomWanted()) });
  window.setBackgroundColor(bar.color);
}
/**
 * Watch the folder of the themes, made where it is not there, and tell the page once a change has
 * settled. A theme of the user's own that is chosen is read again for the windows that open later.
 */
function watchThemesFolder() {
  if (themesWatch?.watching()) return;
  try { themeFiles.makeFolder(themesFolder()); } catch { /* It is watched once it can be made. */ }
  themesWatch = themeFiles.watchThemes(themesFolder(), () => {
    const look = customThemeOf(preferences.theme) === null ? null : lookOfChoice(preferences.theme);
    if (look !== null) { themeLook = look; tellScopesContext(); }
    tell('clavilux:themes');
  }, THEMES_SETTLE_MS);
}
/**
 * A path with the names on it that the disk holds spelled as the disk spells them, as `spelled` of `src/clavilux/spelling.py`
 * gives it. Nothing on the way is followed: the names are spelled as far as the first link, or the first name that is not there,
 * and from there on the path is kept as it is written, so that it leads where the path leads, through the same entries. The
 * realpath of the system spells them, as it asks the disk for the name of every entry on the way, and it is asked of that
 * part alone, which has no link to follow. A path that is not whole is given back as it is, and so is one that the disk says
 * nothing of, or of which it gives more names or fewer, as of a way that was changed after it was looked at.
 */
function spelledOnDisk(written) {
  if (!path.isAbsolute(written)) return written;
  const { root } = path.parse(written);
  const names = written.slice(root.length).split(path.sep).filter((name) => name !== '' && name !== '.');
  // A name is put after the path before it as it is, and not joined, which would take a `..` after a link for a step back.
  const after = (before, name) => (before.endsWith(path.sep) ? `${before}${name}` : `${before}${path.sep}${name}`);
  let reached = root;
  let held = 0;
  for (const name of names) {
    const here = after(reached, name);
    try {
      if (lstatSync(here).isSymbolicLink()) break;
    } catch {
      break;
    }
    reached = here;
    held += 1;
  }
  let answer;
  try { answer = realpathSync.native(reached); } catch { return written; }
  const spelled = answer.slice(path.parse(answer).root.length).split(path.sep).filter((name) => name !== '');
  if (spelled.length !== held) return written;
  return names.slice(held).reduce(after, answer);
}
/**
 * A folder as the file system of the system compares its path. Windows takes two names that differ in the case of their
 * letters for one. So does macOS, unless the volume was formatted to tell the cases apart, and it takes the composed and the
 * decomposed forms of a letter for one too: there a folder is known by its path as the disk spells it (`spelledOnDisk`), so
 * that a folder that the user chose, or one that a task at set times names as it was typed, is that folder whatever the case
 * of its letters and the form of its accents, and only where its volume takes them for one. Node's `realpathSync` gives a
 * path in the case and the form that it was asked in, and not as the disk keeps it. No link is followed for the key: a path
 * that leads elsewhere through a link than when it was chosen has a key of its own.
 */
function directoryKey(directory) {
  if (process.platform === 'darwin') return spelledOnDisk(directory);
  return process.platform === 'win32' ? directory.toLowerCase() : directory;
}
function approvedDirectory(options, purpose = 'starting the service') {
  if (typeof options?.cwd !== 'string' || !options.cwd || !path.isAbsolute(options.cwd)) {
    throw new Error(`Choose a project folder before ${purpose}.`);
  }
  let cwd;
  try { cwd = realpathSync(options.cwd); }
  catch (error) {
    if (error.code !== 'ENOENT') throw error;
    const missing = { en: 'Project folder not found. Choose the folder again.', ja: 'プロジェクトフォルダーが見つかりません。選択し直してください。', 'zh-CN': '项目文件夹不存在，请重新选择。' };
    throw new Error(missing[shellLanguage()] ?? missing.en);
  }
  if (!approvedDirectories.has(directoryKey(cwd))) {
    throw new Error('The working directory must be selected in the native folder dialog.');
  }
  if (!statSync(cwd).isDirectory()) throw new Error('The working directory is not a folder.');
  return cwd;
}
function enqueueService(operation) {
  pendingServiceOperations += 1;
  const result = serviceOperation.then(operation);
  serviceOperation = result.catch(() => {}).finally(() => { pendingServiceOperations -= 1; });
  return result;
}
function killTree(child) {
  if (!child.pid) return;
  if (process.platform === 'win32') {
    const killer = spawn('taskkill.exe', ['/pid', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' });
    killer.on('error', () => { try { child.kill(); } catch {} });
  } else {
    try { process.kill(-child.pid, 'SIGKILL'); } catch { try { child.kill('SIGKILL'); } catch {} }
  }
}
async function stopService() {
  if (stopping) return stopping;
  const child = service;
  if (!child) return;
  stopping = new Promise((resolve) => {
    let done = false;
    let timer;
    const finish = () => {
      if (done) return;
      done = true; clearTimeout(timer);
      if (service === child) { service = null; releaseServicePower(); }
      resolve();
    };
    child.once('close', finish);
    // EOF is the protocol's graceful shutdown fallback if the renderer has gone away.
    child.stdin.end();
    timer = setTimeout(() => { killTree(child); setTimeout(finish, 500); }, 2500);
    if (child.exitCode !== null || child.signalCode !== null) finish();
  });
  try { await stopping; } finally { stopping = null; }
}
/**
 * The folder of a conversation that belongs to no project. It lies beside the home of the program,
 * as the folder of the assistant in Feishu does: ~/Clavilux/chat where the home is ~/.clavilux.
 */
function chatFolder() {
  return path.join(besideFolder ?? path.join(path.dirname(programHome()), oldNames.NEW.name), 'chat');
}
/**
 * Start the service process once the one that runs has stopped. `where` names the folder that it
 * works in when the turn of this start has come, and `words` follow `serve` in the command of the
 * program, such as a profile. A replay takes none.
 */
async function startServiceIn(where, words, project = false) {
  if (exiting) throw new Error('The application is closing.');
  const cwd = where();
  await stopService();
  if (askingLoginShell) await askingLoginShell;
  if (exiting) throw new Error('The application is closing.');
  const config = serviceCommand();
  // The folder of the program in a project is moved from the old name before the service works there, as it would move it.
  if (project && config.mode === 'service') projectFolderName(cwd);
  const args = config.mode === 'service' && config.args.includes('serve') ? [...config.args, ...words] : config.args;
  // Taken as the start is made: a change after it counts from the next start.
  const video = project && preferences.videoTools;
  mkdirSync(path.dirname(logPath()), { recursive: true });
  const log = createWriteStream(logPath(), { flags: 'a' });
  log.on('error', () => {});
  const child = spawn(config.executable, args, {
    // The service writes what its task does to the file that the pet reads, as the plugin
    // clavilux.pets does where it is named.
    // Its agent reaches the studio's project through the same engine as the window.
    // The agent of a project has the tools of video and photo where the user let it, as it reads CLAVILUX_VIDEO when it starts.
    cwd, env: { ...config.env, CLAVILUX_PET_STATE: petStateFile(), ...engineOfTheService(), ...(video ? { CLAVILUX_VIDEO: '1' } : {}) },
    windowsHide: true, detached: process.platform !== 'win32', stdio: ['pipe', 'pipe', 'pipe'],
  });
  service = child;
  serviceProject = { child, cwd, mode: config.mode, video: project ? video : null };
  lastWords = listenForErrors(child);
  readDocuments(child.stdout, (line) => {
    if (service !== child) return;
    tell('clavilux:line', line);
    if (/"(?:session\.status|schedule\.(?:started|done)|workflow\.(?:update|done))"/.test(line)) {
      try { servicePower(JSON.parse(line)); } catch { /* The RPC client handles malformed messages. */ }
    }
  });
  child.stderr.pipe(log);
  child.stdin.on('error', (error) => {
    if (service === child) tell('clavilux:closed', `The service input closed: ${error.message}`);
  });
  child.on('error', (error) => {
    if (service === child) tell('clavilux:closed', `The service could not start: ${error.message}`);
  });
  child.on('close', (code, signal) => {
    log.end();
    if (service === child) {
      service = null;
      releaseServicePower();
      tell('clavilux:closed', code === 0 ? 'The service has shut down.' : `The service process exited (${signal || code}).`);
    }
  });
  await new Promise((resolve, reject) => { child.once('spawn', resolve); child.once('error', reject); });
  return { mode: config.mode, cwd };
}
/**
 * Ask the login shell of the user, the way a terminal starts it, what its PATH is and which proxy
 * it sets. The answer holds what it said of each variable, which is empty for one that it does not
 * set, and is null where it says nothing in time.
 *
 * An application that is opened from the Finder or the Dock on macOS is given only
 * `/usr/bin:/bin:/usr/sbin:/sbin` and no proxy. The commands that an agent runs would not find
 * what the user has installed, such as Homebrew, Node or Docker, nor reach what the user reaches
 * through the proxy. Each variable is marked at both ends by its own name, so that what the files
 * of the shell print by themselves is left out.
 */
function askLoginShell() {
  const program = process.env.SHELL && path.isAbsolute(process.env.SHELL) ? process.env.SHELL : '/bin/zsh';
  const markOf = (name) => `_CLAVILUX_${name}_`;
  const script = SHELL_VARIABLES.map((name) => `printf '${markOf(name)}%s${markOf(name)}' "$${name}"`).join('; ');
  return new Promise((resolve) => {
    let child = null;
    let written = '';
    const timer = setTimeout(() => {
      try { child?.kill(); } catch { /* It has ended. */ }
      resolve(null);
    }, LOGIN_SHELL_MS);
    const answer = (found) => { clearTimeout(timer); resolve(found); };
    try {
      child = spawn(program, ['-ilc', script], {
        // Oh My Zsh would ask first whether it may update itself.
        env: { ...process.env, DISABLE_AUTO_UPDATE: 'true' }, stdio: ['ignore', 'pipe', 'ignore'],
      });
    } catch {
      answer(null);
      return;
    }
    child.stdout.on('data', (chunk) => { if (written.length < LOGIN_SHELL_OUTPUT_MOST) written += chunk; });
    child.on('error', () => answer(null));
    child.on('close', () => {
      const said = {};
      for (const name of SHELL_VARIABLES) {
        const parts = written.split(markOf(name));
        if (parts.length >= 3) said[name] = parts[1].trim();
      }
      answer(said);
    });
  });
}
/** The PATH of the commands of the service on macOS: the one of the login shell, or the usual places added to the one there is. */
function macPath() {
  if (loginShell?.PATH) return loginShell.PATH;
  const places = (process.env.PATH ?? '').split(':').filter(Boolean);
  return [...places, ...MAC_PROGRAMS.filter((place) => !places.includes(place))].join(':');
}
/**
 * The folder of the licences and notices of a package (`resources/licenses`, which
 * scripts/package-licences.mjs fills), or null in development.
 */
function licencesFolder() {
  return app.isPackaged ? path.join(process.resourcesPath, 'licenses') : null;
}
/**
 * What the package brings, as the credits.json of its folder of licences says: the licence of the
 * FFmpeg of its engine, and whether DXC, the database of Lensfun and ONNX Runtime are in it. Null
 * in development, or where it says nothing that can be read.
 */
function packageCredits() {
  const folder = licencesFolder();
  if (folder === null) return null;
  try {
    const said = JSON.parse(readFileSync(path.join(folder, 'credits.json'), 'utf8'));
    if (typeof said?.ffmpeg !== 'string' || !/^[A-Za-z0-9.+-]{1,40}$/.test(said.ffmpeg)) return null;
    return { ffmpeg: said.ffmpeg, dxc: said.dxc === true, lensfun: said.lensfun === true, onnxruntime: said.onnxruntime === true };
  } catch {
    return null;
  }
}
/**
 * The Python that a package brings, with Clavilux in it, or null in development.
 * It lies in `resources/python`, the way the packaging puts it there.
 */
function bundledPython() {
  if (!app.isPackaged) return null;
  const root = path.join(process.resourcesPath, 'python');
  return process.platform === 'win32' ? path.join(root, 'python.exe') : path.join(root, 'bin', 'python3');
}
/**
 * The environment of the service of a package: that of the application, with the PATH and the
 * proxy of the user on macOS. Nothing in it is meant for the Python of the package, since the
 * commands of the agent inherit it: that Python keeps to itself through the flags that it is
 * started with.
 */
function bundledEnvironment() {
  const env = { ...process.env };
  if (process.platform === 'darwin') {
    env.PATH = macPath();
    // A proxy that the application was given goes first, in whichever case it is written.
    for (const names of SHELL_PROXIES) {
      if (names.some((name) => env[name])) continue;
      for (const name of names) if (loginShell?.[name]) env[name] = loginShell[name];
    }
  }
  return env;
}
/**
 * The program of the service: the one that CLAVILUX_SERVICE_EXECUTABLE names, else the Python
 * of the package, else, in development only, the replay. A package never replays: what it shows
 * is a real service, or that there is none.
 */
function serviceCommand() {
  const executable = process.env.CLAVILUX_SERVICE_EXECUTABLE;
  if (!executable) {
    const python = bundledPython();
    if (python === null) return { executable: process.execPath, args: [path.join(__dirname, 'mock-service.mjs')], mode: 'mock', env: { ...process.env, ELECTRON_RUN_AS_NODE: '1' } };
    if (!existsSync(python)) throw new Error('This package has no service of its own. Download it again from the releases of Clavilux.');
    // -I reads no PYTHON variable and no site of the user, and puts no folder of the project before
    // the packages of the package. -B writes nothing into the package, whose files are all compiled.
    return { executable: python, args: ['-I', '-B', '-m', 'clavilux', 'serve'], mode: 'service', env: bundledEnvironment() };
  }
  if (!path.isAbsolute(executable)) throw new Error('CLAVILUX_SERVICE_EXECUTABLE must be an absolute executable path.');
  const args = process.env.CLAVILUX_SERVICE_ARGS ? JSON.parse(process.env.CLAVILUX_SERVICE_ARGS) : ['-m', 'clavilux', 'serve'];
  if (!Array.isArray(args) || args.some((value) => typeof value !== 'string')) throw new Error('CLAVILUX_SERVICE_ARGS must be a JSON array of strings.');
  return { executable, args, mode: 'service', env: { ...process.env } };
}
/**
 * The program of the engine of the studio, or null where there is none: in a package the one
 * that it brings in `resources/engine`; in development the one that CLAVILUX_ENGINE names by
 * its whole path, else the newest build of `engine/` of the repository.
 */
function engineProgram() {
  const name = process.platform === 'win32' ? 'clavilux-engine.exe' : 'clavilux-engine';
  if (app.isPackaged) {
    const brought = path.join(process.resourcesPath, 'engine', name);
    return existsSync(brought) ? brought : null;
  }
  const named = process.env.CLAVILUX_ENGINE;
  if (named) return path.isAbsolute(named) ? named : null;
  const built = ['release', 'debug']
    .map((kind) => path.resolve(__dirname, '../../engine/target', kind, name))
    .filter((file) => existsSync(file))
    .map((file) => {
      let at = 0;
      try { at = statSync(file).mtimeMs ?? 0; } catch { /* It is gone. */ }
      return { file, at };
    });
  // The newest; of two as new, the release.
  built.sort((one, other) => other.at - one.at);
  return built[0]?.file ?? null;
}
/**
 * The folder of the libraries of FFmpeg that the engine reads media with on Windows, where it is not beside it in a package;
 * in development it holds the programs of that build too. A build for macOS keeps its libraries in its lib.
 */
function engineLibraries(program) {
  if (app.isPackaged) return path.dirname(program);
  return process.env.FFMPEG_DIR ? path.join(process.env.FFMPEG_DIR, 'bin') : null;
}
/**
 * The environment of the engine: that of the application, with the folder of its libraries first
 * on the PATH, where Windows looks for them, so that no other build of libav that lies earlier on it
 * is loaded. macOS never looks there: it loads each library by the path that the engine was linked
 * with, beside it in a package (@loader_path) and in the build of FFmpeg that it was built against in
 * development. In development, the `ffmpeg` of that build makes the proxies, where nothing else is
 * named: a release build of the engine looks for one only beside itself.
 */
function engineEnvironment(program) {
  const env = process.platform === 'darwin' && app.isPackaged ? bundledEnvironment() : { ...process.env };
  const libraries = engineLibraries(program);
  if (libraries) {
    // Windows writes it Path, and reads it in any case.
    const key = Object.keys(env).find((name) => name.toUpperCase() === 'PATH') ?? 'PATH';
    env[key] = env[key] ? `${libraries}${path.delimiter}${env[key]}` : libraries;
    if (!app.isPackaged && !env.CLAVILUX_PROXY_FFMPEG) {
      env.CLAVILUX_PROXY_FFMPEG = path.join(libraries, process.platform === 'win32' ? 'ffmpeg.exe' : 'ffmpeg');
    }
  }
  // The database of Lensfun: a package's engine reads the one that it brings (resources/lensfun) and
  // the user's, and is told of no other. In development the engine has none beside it: it reads the
  // folders that CLAVILUX_LENSFUN names where the environment of development sets it, else the
  // data/db of the checkout of Lensfun that CLAVILUX_LENSFUN_DB names for the packaging. No folder
  // is taken by default.
  if (app.isPackaged) {
    delete env.CLAVILUX_LENSFUN;
  } else if (!env.CLAVILUX_LENSFUN && env.CLAVILUX_LENSFUN_DB && env.CLAVILUX_LENSFUN_DB.toLowerCase() !== 'none') {
    const database = path.resolve(env.CLAVILUX_LENSFUN_DB, 'data', 'db');
    if (existsSync(database)) env.CLAVILUX_LENSFUN = database;
  }
  return { ...env, ...dxcEnvironment(program) };
}
/** The files of the DirectX Shader Compiler that a package for Windows brings beside its engine. */
const DXC_FILES = ['dxcompiler.dll', 'dxil.dll'];
/**
 * Whether the engine finds the DirectX Shader Compiler beside itself, as a package for Windows brings it, both of its files: the
 * engine then compiles its shaders with it, once the user has accepted its terms (`preferences.dxc`).
 */
function dxcBrought(program = engineProgram()) {
  return process.platform === 'win32' && typeof program === 'string'
    && DXC_FILES.every((name) => existsSync(path.join(path.dirname(program), name)));
}
/**
 * What an engine is started with where it would find the DirectX Shader Compiler and the user has not accepted its terms, not yet
 * or not at all: it compiles its shaders with FXC, which is part of Windows, and does not load the files of that compiler. The
 * engine reads it as it starts, so a choice counts from the next start of an engine, the agent's too.
 */
function dxcEnvironment(program) {
  return dxcBrought(program) && preferences.dxc !== 'accepted' ? { CLAVILUX_DX12_COMPILER: 'fxc' } : {};
}
/**
 * The terms of the DirectX Shader Compiler as the application shows them before they are accepted: those of THIRD_PARTY_DXC.md,
 * which the notices of the engine bring too, without its note for maintainers and its heading. Null where it cannot be read.
 */
function dxcTerms() {
  try {
    const text = readFileSync(path.join(__dirname, '..', 'THIRD_PARTY_DXC.md'), 'utf8');
    return text.replace(/<!--[\s\S]*?-->/g, '').replace(/^\s*## DirectX Shader Compiler[^\n]*\n/, '').trim() || null;
  } catch {
    return null;
  }
}
/** What the service is told of the engine: the program of the window's, and in development the FFmpeg it is built with. */
function engineOfTheService() {
  const program = engineProgram();
  const told = program ? { CLAVILUX_ENGINE: program, ...dxcEnvironment(program) } : {};
  if (!app.isPackaged && process.env.FFMPEG_DIR) told.FFMPEG_DIR = process.env.FFMPEG_DIR;
  // The agent runs the ffmpeg and the ffprobe that a package brings beside its engine, before any on the PATH.
  if (app.isPackaged && program) told.CLAVILUX_FFMPEG_DIR = path.dirname(program);
  return told;
}
/**
 * Whether the editing studio runs here: on Windows and on macOS, whose packages bring the engine. On
 * macOS its view is shown by the host of native/view-host, which scripts/build-view-host.mjs builds
 * (the package builds it too).
 */
function studioHere() {
  return process.platform === 'win32' || process.platform === 'darwin';
}
/** Elsewhere the shell starts no engine for the window, and every request for one is refused so. */
function refuseStudioElsewhere() {
  if (!studioHere()) throw new Error('The editing studio runs only on Windows and macOS.');
}
/** Do something with the engine of the studio once all that was asked before is done. */
function inStudioTurn(operation) {
  const turn = studioOperation.then(operation);
  studioOperation = turn.then(() => undefined, () => undefined);
  return turn;
}
/** Tell the page of the engine of a session: only of the one that is open, or of its end. */
function tellStudio(number, what) {
  tell('clavilux:engine-event', { ...what, session: number });
}
/**
 * Open a project folder in the studio: its project is `.clavilux/studio` there, made where it
 * is not. The engine of a project that is open already is kept; one of another is closed first.
 * Answers the session: its number, its project, whether this application started its engine,
 * the process of the engine, and the revision that the engine said hello with.
 */
async function openStudio(cwd) {
  refuseStudioElsewhere();
  if (exiting) throw new Error('The application is closing.');
  const project = path.join(cwd, projectFolderName(cwd), STUDIO_FOLDER[1]);
  if (studio?.session.alive && directoryKey(studio.project) === directoryKey(project)) {
    // A page that was loaded again finds its engine as it was, and fetches the project anew; it
    // is told how the view stands, which it knew before it was loaded again.
    tellStudio(studio.number, { kind: 'opened', ...studio.opened });
    for (const viewer of Object.values(viewers)) {
      if (viewer.told) tellStudio(studio.number, viewer.told);
      if (viewer.taken) tellStudio(studio.number, viewer.taken);
    }
    return studio.opened;
  }
  await closeStudio();
  if (exiting) throw new Error('The application is closing.');
  const named = process.env.CLAVILUX_ENGINE;
  if (!app.isPackaged && named && !path.isAbsolute(named)) {
    throw new Error(`CLAVILUX_ENGINE names the engine program by a path that is not whole, which is not taken: ${named}`);
  }
  const program = engineProgram();
  if (!program) {
    throw new Error(app.isPackaged
      ? 'This package has no engine of its own. Download it again from the releases of Clavilux.'
      : 'There is no engine program. Build engine/ of the repository, or name the program with CLAVILUX_ENGINE by its whole path.');
  }
  mkdirSync(project, { recursive: true });
  keepOutOfHistory(project);
  studioNumber += 1;
  const number = studioNumber;
  let session;
  try {
    const env = engineEnvironment(program);
    delete env.CLAVILUX_ALLOWED_MEDIA_SHARES;
    const start = () => engine.openEngine({
      program, project, env, logFile: engineLogPath(), kill: killTree, version: app.getVersion(),
      confirmYield: async () => {
        const lang = shellLanguage();
        const message = lang === 'zh-CN' ? '打开工作室会中止智能体正在执行的导出、转写或其他后台任务，并清空撤销历史。仍要打开？'
          : lang === 'ja' ? 'スタジオを開くと書き出しや文字起こしなどの処理が中断され、元に戻す履歴が失われます。開きますか？'
          : 'Opening Studio interrupts the agent’s export, transcription or other background jobs and clears the undo history. Open Studio?';
        const buttons = lang === 'zh-CN' ? ['继续运行', '停止并打开'] : lang === 'ja' ? ['処理を続ける', '中断して開く'] : ['Keep running', 'Stop and open'];
        const answer = await dialog.showMessageBox(window, { type: 'warning', message, buttons, defaultId: 0, cancelId: 0 });
        return answer.response === 1;
      },
      onEvent: (what) => {
        if (what.kind === 'exited' && studio?.number === number) {
          releaseRenderPower();
          stopMigration(studio);
          stopPhotoImport(studio);
          studio = null;
          forgetView();
          tellScopesContext();
        }
        // The pictures of a scope of the window of the scopes go to it alone.
        if (what.kind === 'notification' && what.method === 'scopes.frame' && studio?.number === number
          && studio.windowScopes.has(what.params?.scope_id)) {
          tellScopes('clavilux-scopes:event', { ...what, session: number });
          return;
        }
        if (what.kind === 'notification' && studio?.number === number) {
          if (/^(photo|video)\.job\.(progress|finished)$/.test(what.method)) {
            renderPower('ai:' + what.params.job, what.method.endsWith('.progress'));
          } else if (what.method === 'render.progress') {
            heardRender(studio, what.params);
            renderPower(what.params.job, what.params.state === 'running');
          } else if (what.method === 'render.queue.changed') renderPower('queue', what.params.running);
        if (what.method === 'render.progress' || what.method === 'render.queue.progress') {
          const { job, frame, frames, state } = what.params;
          if (state === 'running') exportProgress.set(job, frames > 0 ? Math.min(1, frame / frames) : 2);
          else exportProgress.delete(job);
          if (window && !window.isDestroyed()) window.setProgressBar?.(Math.max(-1, ...exportProgress.values()));
        }
        }
        // Whether a view takes the pointer, which a page that is loaded again is told anew.
        if (what.kind === 'notification' && what.method === 'view.pointer_taken' && studio?.number === number
          && MONITORS.includes(what.params?.monitor)) {
          viewers[what.params.monitor].taken = what.params.on === true ? what : null;
        }
        tellStudio(number, what);
      },
    });
    try {
      session = await start();
    } catch (error) {
      const prefix = 'Media share permission required: ';
      if (!error.message?.startsWith(prefix)) throw error;
      const shares = JSON.parse(error.message.slice(prefix.length));
      if (!Array.isArray(shares) || !shares.length || shares.some(share =>
        typeof share !== 'string' || /[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/u.test(share))) throw error;
      const [message, cancel, allow] = {
        en: ['Read media from these network shares? Connecting can send your Windows account credentials to the servers.', 'Cancel', 'Allow for this session'],
        ja: ['次の共有から素材を読み込みますか？接続時に Windows の認証情報がサーバーに送られる場合があります。', 'キャンセル', '今回のみ許可'],
        'zh-CN': ['要读取以下网络共享中的素材吗？连接时 Windows 可能向这些服务器发送身份验证信息。', '取消', '本次打开允许'],
      }[shellLanguage()];
      const choice = await dialog.showMessageBox(window, {
        type: 'warning', message, detail: shares.join('\n'), buttons: [cancel, allow], defaultId: 0, cancelId: 0,
      });
      if (choice.response !== 1 || exiting) throw error;
      env.CLAVILUX_ALLOWED_MEDIA_SHARES = JSON.stringify(shares);
      session = await start();
    }
  } catch (error) {
    tellStudio(number, { kind: 'error', message: error.message });
    throw error;
  }
  if (exiting) {
    session.abandon();
    throw new Error('The application is closing.');
  }
  const opened = { session: number, project, owned: session.owned, pid: session.pid, revision: session.hello.revision };
  // `jobs`: the exports that the window started, by their job, with the file that each writes; the
  // page may cancel those, and no other (an agent's), and have the file of one shown in its folder.
  // `migration`: the run of `video migrate` for the folder, while it runs.
  // `photoImport`: the run of `video import-photos` that the page asked for, while it runs: one at a time.
  // `scopes`: the ids of the scopes that the page subscribed (see `keepScopes`).
  // `previewed`: whether the page asked for a Live Preview since one was last ended (see `endPreview`).
  // `fused`: whether the page has the Fusion view of the timeline monitor on (see `endFusion`).
  studio = { number, project, workspace: cwd, session, opened, jobs: new Map(), migration: null, photoImport: null, duckAnswers: new Map(), scopes: new Set(), windowScopes: new Set(), previewed: false, fused: false };
  tellStudio(number, { kind: 'opened', ...opened });
  tellScopesContext();
  // A view is made anew for every engine, where the page has said where the viewer is.
  forgetView();
  for (const monitor of MONITORS) void attachView(monitor);
  migrateIn(cwd, studio);
  return opened;
}
/** Keep where an export of the window writes its film: the engine says so as it goes, and where it fell back to ProRes. */
function heardRender(open, params) {
  // A progress report gives permission to stop this job only, never to
  // reveal a path that was not chosen through a desktop save dialog.
  if (typeof params?.job === 'string' && params.kind !== 'photos') {
    if (params.state === 'running') open.activeRender = params.job;
    else if (open.activeRender === params.job) open.activeRender = null;
  }
  const job = open.jobs.get(params?.job);
  if (job && typeof params.path === 'string' && path.isAbsolute(params.path)) job.path = params.path;
}
/**
 * Turn the old projects of the folder into timelines of its studio, once its engine is open, as
 * the agent does the first time its tools work there: `video migrate` of the program of the service
 * reaches this engine through the lock of the project, and makes each a transaction of its own,
 * which the page sees as it is done. It runs beside the studio and holds up nothing, and whatever
 * fails is only said. The page is told what became of the old projects where there were any, or
 * why they could not be looked at. A folder where nothing was left to do is not looked at again
 * while the application runs: the command would do nothing there, and it takes a start of Python
 * to find that out.
 */
function migrateIn(cwd, open) {
  if (!studioHere()) return;
  const key = directoryKey(cwd);
  if (migrations.get(key) === 'done' || migrations.get(key) === 'running') return;
  let command = null;
  // Without a service there is nothing to run it with: a replay, or a package that lost its Python.
  try { command = programCommand(['video', 'migrate', '--workspace', cwd, '--json']); } catch { command = null; }
  if (!command) return;
  migrations.set(key, 'running');
  let child;
  try {
    // In the folder, as the service works in it: the program of the engine is never looked for there.
    child = spawn(command.executable, command.args, {
      cwd, env: { ...command.env, ...engineOfTheService() }, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
    });
  } catch (error) {
    migrations.set(key, 'again');
    tellStudio(open.number, { kind: 'migrated', migrations: [], error: `The old projects could not be looked at: ${error.message}` });
    return;
  }
  open.migration = child;
  const decoder = new StringDecoder('utf8');
  let written = '';
  let over = false;
  let said = '';
  let done = false;
  let timer = null;
  const finish = (document, failure) => {
    if (done) return;
    done = true;
    clearTimeout(timer);
    if (open.migration === child) open.migration = null;
    const reports = Array.isArray(document?.migrations) ? document.migrations.slice(0, MIGRATIONS_TOLD_MOST).map(migrationOf) : [];
    const error = failure ?? (typeof document?.error === 'string' ? short(document.error, MIGRATION_LINE_MOST) : null);
    // Where something could not be migrated, it is tried again the next time the studio is opened.
    migrations.set(key, error === null && reports.every((report) => report.error === undefined && report.duck_pending !== true) ? 'done' : 'again');
    if (studio === open && (reports.length > 0 || error !== null)) tellStudio(open.number, { kind: 'migrated', migrations: reports, error });
  };
  timer = setTimeout(() => {
    killTree(child);
    finish(null, 'Looking at the old projects did not end in time.');
  }, MIGRATE_MS);
  child.stdout.on('data', (chunk) => {
    if (over) return;
    written += decoder.write(chunk);
    if (written.length > MIGRATE_OUTPUT_MOST) {
      over = true;
      written = '';
    }
  });
  // What it says besides its answer is told only where it gives none.
  child.stderr.on('data', (chunk) => { said = `${said}${chunk}`.slice(-MIGRATION_LINE_MOST); });
  child.on('error', (error) => finish(null, `The old projects could not be looked at: ${error.message}`));
  child.on('close', () => {
    // A migration that was stopped with its studio is told of no more.
    if (open.migration !== child && !done) {
      done = true;
      clearTimeout(timer);
      migrations.set(key, 'again');
      return;
    }
    if (over) {
      finish(null, 'The migration of the old projects said more than is read.');
      return;
    }
    let document = null;
    try { document = JSON.parse((written + decoder.end()).trim().split('\n').at(-1)); } catch { /* It wrote no document. */ }
    if (document === null || typeof document !== 'object' || Array.isArray(document)) {
      const last = said.trim().split('\n').at(-1)?.trim();
      finish(null, last ? short(last, MIGRATION_LINE_MOST) : 'The migration of the old projects ended without saying what it did.');
    } else finish(document, null);
  });
}
/** Stop the migration of a studio that is closed: what the engine took of it is found again by its notes the next time. */
function stopMigration(open) {
  for (const controller of open?.duckAnswers?.values() ?? []) controller.abort();
  open?.duckAnswers?.clear();
  const child = open?.migration;
  if (!child) return;
  open.migration = null;
  killTree(child);
}
/**
 * Import photos into the project of a studio by `video import-photos` of the program of the
 * service, which reaches its engine through the lock of the project as `video migrate` does: each
 * batch is a transaction, which the page sees as it is done. Each line that says how far it has
 * come is told to the page as a `photo-import` event of the engine; its last line is what it did,
 * which is the answer. It runs beside the studio for as long as it takes, and is stopped with it or
 * by `stopPhotoImport`: what it did stays, and a run again goes on from there.
 */
function importPhotosIn(open, words) {
  const command = programCommand(['video', 'import-photos', '--workspace', open.workspace, ...words, '--json']);
  if (!command) return Promise.reject(new Error(NO_PHOTO_IMPORT));
  return new Promise((resolve, reject) => {
    let child;
    try {
      // In the folder, as the service works in it: the program of the engine is never looked for there.
      child = spawn(command.executable, command.args, {
        cwd: open.workspace, env: { ...command.env, ...engineOfTheService() }, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
      });
    } catch (error) {
      reject(new Error(`The photos could not be imported: ${error.message}`));
      return;
    }
    const run = { child, stopped: false };
    open.photoImport = run;
    const decoder = new StringDecoder('utf8');
    let pending = '';
    let over = false;
    let last = null;
    let said = '';
    let done = false;
    const heard = (line) => {
      let document = null;
      try { document = JSON.parse(line.trim()); } catch { return; }
      if (document === null || typeof document !== 'object' || Array.isArray(document)) return;
      const progress = photoProgressOf(document.progress);
      if (progress !== null) {
        if (studio === open) tellStudio(open.number, { kind: 'photo-import', ...progress });
      } else last = document;
    };
    const finish = (act, value) => {
      if (done) return;
      done = true;
      if (open.photoImport === run) open.photoImport = null;
      act(value);
    };
    child.stdout.on('data', (chunk) => {
      if (over) return;
      pending += decoder.write(chunk);
      const lines = pending.split('\n');
      pending = lines.pop();
      for (const line of lines) heard(line);
      if (pending.length > PHOTO_IMPORT_LINE_MOST) {
        over = true;
        pending = '';
      }
    });
    // What it says besides its answer is told only where it gives none.
    child.stderr.on('data', (chunk) => { said = `${said}${chunk}`.slice(-MIGRATION_LINE_MOST); });
    child.on('error', (error) => finish(reject, new Error(`The photos could not be imported: ${error.message}`)));
    child.on('close', () => {
      if (run.stopped) {
        finish(resolve, { cancelled: true });
        return;
      }
      if (over) {
        finish(reject, new Error('The import of the photos said more than is read.'));
        return;
      }
      heard(pending + decoder.end());
      if (typeof last?.error === 'string') finish(reject, new Error(short(last.error, MIGRATION_LINE_MOST)));
      else if (last?.imported !== null && typeof last?.imported === 'object' && !Array.isArray(last.imported)) finish(resolve, photosImportedOf(last.imported));
      else {
        const line = said.trim().split('\n').at(-1)?.trim();
        finish(reject, new Error(line ? short(line, MIGRATION_LINE_MOST) : 'The import of the photos ended without saying what it did.'));
      }
    });
  });
}
/** Stop the import of photos of a studio, where one runs: the batches that it took in stay. */
function stopPhotoImport(open) {
  const run = open?.photoImport;
  if (!run) return false;
  open.photoImport = null;
  run.stopped = true;
  killTree(run.child);
  return true;
}
/** How far an import says that it has come, or null where it says nothing of the kind. */
function photoProgressOf(value) {
  if (value === null || typeof value !== 'object' || !PHOTO_PHASES.includes(value.phase)) return null;
  const { done, total } = value;
  if (!Number.isSafeInteger(done) || !Number.isSafeInteger(total) || done < 0 || (value.phase !== 'scan' && total < done) || total < 0) return null;
  return { phase: value.phase, done, total };
}
/** What the page is told an import did: counts, and what it left out and noted, each a known field. */
function photosImportedOf(report) {
  const count = (value) => (Number.isSafeInteger(value) && value >= 0 ? value : 0);
  const text = (value) => (typeof value === 'string' ? short(value, MIGRATION_LINE_MOST) : null);
  const leftOut = (Array.isArray(report.left_out) ? report.left_out : []).slice(0, PHOTOS_TOLD_MOST)
    .filter((one) => one !== null && typeof one === 'object' && text(one.name) !== null && text(one.reason) !== null && PHOTO_OMISSIONS.includes(one.kind))
    .map((one) => ({ name: text(one.name), reason: text(one.reason), kind: one.kind }));
  const notes = (Array.isArray(report.notes) ? report.notes : []).slice(0, PHOTOS_TOLD_MOST).map(text).filter((one) => one !== null);
  return {
    photos: count(report.photos), already: count(report.already), videos: count(report.videos), albums: count(report.albums), steps: count(report.steps),
    left_out: leftOut, left_out_count: Math.max(count(report.left_out_count), leftOut.length),
    notes, notes_count: Math.max(count(report.notes_count), notes.length),
  };
}
/** What an import of photos is asked: the language of its dialog, and the switches named, each true or false. */
function photoImportAsked(asked, switches) {
  if (asked === null || typeof asked !== 'object' || Array.isArray(asked)) throw new Error('An import of photos is asked with an object.');
  for (const [key, value] of Object.entries(asked)) {
    if (key === 'language') continue;
    if (!switches.includes(key) || typeof value !== 'boolean') throw new Error(`An import of photos takes only the language and ${switches.join(' and ')}, each true or false.`);
  }
}
/** What the page is told of one old project: its folder, the timeline it became and what was left out, or why it was not migrated. */
function migrationOf(report) {
  const text = (value) => (typeof value === 'string' ? short(value, MIGRATION_LINE_MOST) : null);
  const lines = (value) => (Array.isArray(value) ? value.map(text).filter((line) => line !== null).slice(0, MIGRATION_LINES_MOST) : []);
  const told = { source: text(report?.source) ?? '' };
  if (text(report?.error) !== null) {
    told.error = text(report.error);
    return told;
  }
  if (text(report?.timeline) !== null) told.timeline = text(report.timeline);
  told.dropped = lines(report?.dropped);
  told.warnings = lines(report?.warnings);
  for (const flag of ['duck_pending', 'duck_prompted', 'existing']) if (report?.[flag] === true) told[flag] = true;
  return told;
}
/**
 * Write a file into the project of the studio that keeps what the engine makes there of its own,
 * its proxies and its lock, out of the history of the folder, where there is none. The project
 * itself is kept.
 */
function keepOutOfHistory(project) {
  try {
    writeFileSync(path.join(project, '.gitignore'), 'cache/\nengine.lock\n', { flag: 'wx' });
  } catch { /* There is one, which is the user's, or none can be written: the studio works all the same. */ }
}
/** Close the engine of the studio, if one is open: the engine of the application ends with it. */
const activeExports = new Set();
const activeWork = new Set();
function servicePower({ method, params }) {
  if (!params) return;
  const track = (key, running) => {
    if (running) activeWork.add(key);
    else activeWork.delete(key);
    updatePower();
  };
  if (method === 'session.status') track('session:' + params.session_id, params.status === 'running');
  else if (method === 'schedule.started' || method === 'schedule.done') track('schedule:' + params.id, method === 'schedule.started');
  else if (method === 'workflow.update' && params.run) {
    track('workflow:' + params.run.run_id, params.run.here && ['starting', 'running', 'stopping'].includes(params.run.status));
  } else if (method === 'workflow.done') track('workflow:' + params.run_id, false);
}
function releaseServicePower() {
  activeWork.clear();
  updatePower();
}
let powerBlock = null;
function renderPower(job, running) {
  if (running) activeExports.add(job);
  else activeExports.delete(job);
  updatePower();
}
const exportProgress = new Map();
function releaseRenderPower() {
  exportProgress.clear();
  if (window && !window.isDestroyed()) window.setProgressBar?.(-1);
  activeExports.clear();
  updatePower();
}
function updatePower() {
  if (!powerSaveBlocker) return;
  if (activeExports.size || activeWork.size) {
    if (powerBlock === null) powerBlock = powerSaveBlocker.start('prevent-app-suspension');
  } else if (powerBlock !== null) {
    powerSaveBlocker.stop(powerBlock);
    powerBlock = null;
  }
}
async function closeStudio() {
  releaseRenderPower();
  const open = studio;
  if (!open) return;
  stopMigration(open);
  stopPhotoImport(open);
  studio = null;
  forgetView();
  tellScopesContext();
  await open.session.close();
}
/**
 * Subscribe a scope for the page, or let one go, keeping the ids of those it holds. The engine
 * sends a scope's pictures to the connection, which is the shell's and outlives a page loaded
 * again: the new page knows nothing of the old one's scopes, so `dropScopes` lets them go.
 */
async function keepScopes(open, method, params) {
  const result = await open.session.call(method, params);
  if (method === 'scopes.subscribe' && typeof result?.scope_id === 'string') open.scopes.add(result.scope_id);
  if (method === 'scopes.unsubscribe') open.scopes.delete(params?.scope_id);
  return result;
}
/** What another window is told to wear: the base of the theme, and the colours of a theme of the user's own. */
function lookToTell() {
  return { base: themeLook.base, colors: { ...themeLook.colors } };
}
/** Tell the window of the scopes something, where it is open. */
function tellScopes(channel, value) {
  if (scopesWindow && !scopesWindow.isDestroyed() && !scopesWindow.webContents.isDestroyed()) scopesWindow.webContents.send(channel, value);
}
/** What the window of the scopes measures and speaks: the engine open, whether its viewer has something loaded, the language and theme. */
function scopesContext() {
  return { session: studio?.number ?? null, loaded: scopesAsked.loaded, language: scopesAsked.language, theme: lookToTell() };
}
function tellScopesContext() { tellScopes('clavilux-scopes:context', scopesContext()); }
/** Let go the scopes of the window of the scopes, which is closed or loaded again. */
function dropWindowScopes() {
  windowScopesRound += 1;
  const open = studio;
  if (!open?.session.alive || !open.windowScopes?.size) { open?.windowScopes?.clear(); return; }
  for (const id of open.windowScopes) void open.session.call('scopes.unsubscribe', { scope_id: id }).catch(() => {});
  open.windowScopes.clear();
}
/** Where the window of the scopes was last, as its page kept it: whole numbers of a size it can be, on a display that is there. */
function scopesBounds(bounds) {
  const whole = (value, least, most) => (Number.isInteger(value) && value >= least && value <= most ? value : null);
  const width = whole(bounds?.width, 240, 8192);
  const height = whole(bounds?.height, 180, 8192);
  if (width === null || height === null) return {};
  const x = whole(bounds?.x, -32768, 32768);
  const y = whole(bounds?.y, -32768, 32768);
  if (x === null || y === null) return { width, height };
  let seen = true;
  try {
    const displays = screen.getAllDisplays?.() ?? [];
    seen = displays.length === 0 || displays.some(({ workArea: area }) => x < area.x + area.width && x + width > area.x && y < area.y + area.height && y + 32 > area.y);
  } catch { /* Where the displays cannot be read, the window goes where it was. */ }
  return seen ? { x, y, width, height } : { width, height };
}
/**
 * The floating window of the video scopes of the Color page (Reference Manual 20, pp. 3007–3008,
 * 3018–3019: Workspace › Video Scopes, Ctrl+Shift+W): a window of its own, over the main one, which
 * the engine's view of the viewer does not cover and which may go to another display. Its page
 * reaches the engine for its own scopes alone; their pictures go to it alone. It is closed with the
 * main window, and as the main page is loaded again.
 */
function openScopesWindow(asked) {
  scopesAsked = { loaded: asked?.loaded === true, language: spoken(asked?.language) };
  if (scopesWindow) { tellScopesContext(); return; }
  const opened = new BrowserWindow({
    parent: window, width: 640, height: 420, minWidth: 240, minHeight: 180, ...scopesBounds(asked?.bounds), ...scopesBounds(preferences.scopeBounds),
    show: false, backgroundColor: barOf(themeLook).color, title: 'Clavilux', icon: path.join(__dirname, 'icon.ico'),
    webPreferences: { preload: path.join(__dirname, 'scopes-preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true },
  });
  scopesWindow = opened;
  function rememberScopeBounds() {
    if (opened.isDestroyed() || opened.isMinimized() || opened.isMaximized()) return;
    preferences.scopeBounds = scopesBounds(opened.getBounds());
    keepPreferences();
  }
  opened.on('moved', rememberScopeBounds);
  opened.on('resized', rememberScopeBounds);
  opened.on('close', rememberScopeBounds);
  opened.webContents.on('before-input-event', (event, key) => {
    if (key.type !== 'keyDown' || key.isComposing || key.alt || !studio) return;
    const command = key.control || key.meta;
    const playback = !command && ['Space', 'KeyJ', 'KeyK', 'KeyL', 'ArrowLeft', 'ArrowRight'].includes(key.code);
    if (!playback && !(command && ['KeyZ', 'KeyY'].includes(key.code))) return;
    event.preventDefault();
    tell('clavilux:studio-key', { code: key.code, key: key.key, ctrlKey: key.control, metaKey: key.meta, shiftKey: key.shift, repeat: key.isAutoRepeat });
  });
  opened.setMenuBarVisibility(false);
  closeToTheWorld(opened);
  opened.once('ready-to-show', () => opened.show());
  opened.webContents.on('render-process-gone', dropWindowScopes);
  opened.webContents.on('did-start-navigation', (details, _url, inPlace, mainFrame) => {
    const main = details?.isMainFrame ?? mainFrame;
    const same = details?.isSameDocument ?? inPlace;
    if (main === true && same !== true) dropWindowScopes();
  });
  opened.once('closed', () => {
    if (scopesWindow !== opened) return;
    scopesWindow = null;
    dropWindowScopes();
    // The page shows its scopes docked again.
    tellStudio(studio?.number ?? null, { kind: 'scopes-window', open: false });
  });
  void opened.loadFile(scopesPath);
}
function closeScopesWindow() {
  const opened = scopesWindow;
  if (opened && !opened.isDestroyed()) opened.close();
}
/** Let go the scopes of a page that is loaded again or gone, whose pictures would go to no one. */
function dropScopes() {
  const open = studio;
  if (!open?.session.alive || !open.scopes?.size) return;
  for (const id of open.scopes) void open.session.call('scopes.unsubscribe', { scope_id: id }).catch(() => {});
  open.scopes.clear();
}
/**
 * End the Live Preview of a page that is loaded again or gone (`viewer.preview`, p. 3411): the
 * engine keeps it for the connection, which is the shell's, and the new page knows nothing of it.
 */
function endPreview() {
  const open = studio;
  if (!open?.session.alive || !open.previewed) return;
  open.previewed = false;
  void open.session.call('viewer.preview', { on: false }).catch(() => {});
}
/**
 * Turn off the Fusion view of a page that is loaded again or gone (`viewer.fusion`): the engine
 * keeps it for the monitor, and the new page, which opens on another page, would show the picture
 * of a node in place of the timeline.
 */
function endFusion() {
  const open = studio;
  if (!open?.session.alive || !open.fused) return;
  open.fused = false;
  void open.session.call('viewer.fusion', { clip: null }).catch(() => {});
}
/** Forget the view of an engine that is gone: one is made anew for the next. */
function forgetView() {
  unhostViews();
  for (const viewer of Object.values(viewers)) {
    viewer.state = 'none';
    viewer.told = null;
    viewer.taken = null;
    viewer.sent = true;
    viewer.generation += 1;
  }
}
/** Tell the page how the view stands, and remember it for a page that is loaded again. */
function tellView(open, monitor, what) {
  const event = { ...what, monitor };
  viewers[monitor].told = event;
  tellStudio(open.number, event);
}
/** The handle of the window as the engine reads it: a number written in decimal. */
function windowHandle() {
  const handle = window.getNativeWindowHandle();
  return (handle.length >= 8 ? handle.readBigUInt64LE(0) : BigInt(handle.readUInt32LE(0))).toString();
}
/**
 * The host of the views on macOS (native/view-host), loaded once a view is first shown: there the
 * engine draws into a layer of its own, which this process lays over the page by the number of
 * its context (`ca_context` of `view.attach`, "The view" in engine/PROTOCOL.md).
 */
let viewHostModule = null;
/** Where the host of the views lies: built by scripts/build-view-host.mjs, and brought by the package. */
const VIEW_HOST = path.join(__dirname, '..', 'build', 'view-host', 'view_host.node');
/** Show the engine's layer of `monitor` over the page, by the number of its context. */
function hostView(monitor, context) {
  if (!Number.isSafeInteger(context) || context <= 0) throw new Error('The engine named no context to show its view by.');
  if (viewHostModule === null) {
    // Without it the view cannot be seen: the page says why, in place of a missing module.
    if (!existsSync(VIEW_HOST)) {
      throw new Error(app.isPackaged
        ? 'the host of the view is missing from this installation; install Clavilux again'
        : 'the host of the view is not built; run `node scripts/build-view-host.mjs` in desktop');
    }
    viewHostModule = require(VIEW_HOST);
  }
  viewHostModule.host(window.getNativeWindowHandle(), monitor, context);
}
/** Show none of the engine's layers any more: its views are gone with it. */
function unhostViews() {
  if (!viewHostModule || !window || window.isDestroyed()) return;
  for (const monitor of MONITORS) viewHostModule.unhost(window.getNativeWindowHandle(), monitor);
}
/** How often the screen of the window is looked at while a view is shown on macOS. */
const SCREEN_LOOK_MS = 1000;
/** The looking at the screen, while it goes on. */
let screenLooking = null;
/**
 * What the screen of the window says of its extended dynamic range, as the host of the views
 * reads it: `{current, potential, reference}`, multiples of its white of SDR (rounded to a
 * hundredth), or null where the window is on no screen; undefined where it cannot be read.
 */
function screenOfWindow() {
  if (!viewHostModule || typeof viewHostModule.screen !== 'function' || !window || window.isDestroyed()) return undefined;
  let said;
  try {
    said = viewHostModule.screen(window.getNativeWindowHandle());
  } catch {
    return undefined;
  }
  if (said === null) return null;
  const hundredths = (value) => (Number.isFinite(value) && value >= 0 ? Math.round(value * 100) / 100 : 0);
  return { current: hundredths(said?.current), potential: hundredths(said?.potential), reference: hundredths(said?.reference) };
}
/**
 * Tell the engine of `open` what the screen of the window says of its extended dynamic range
 * (`view.screen`), where that changed since it was last told: on macOS the engine, which runs no
 * AppKit, cannot read it, and its views take their monitor from it (engine/PROTOCOL.md, The view).
 */
function tellScreen(open) {
  const edr = screenOfWindow();
  if (edr === undefined || !open.session.alive) return;
  const written = JSON.stringify(edr);
  if (open.screenTold === written) return;
  open.screenTold = written;
  // Told again at the next look, where it did not reach the engine.
  open.session.view('view.screen', { edr }).catch(() => {
    if (open.screenTold === written) open.screenTold = undefined;
  });
}
/**
 * Look at the screen of the window once a second while a view of the studio is shown on macOS:
 * the window moved to another screen, its brightness or its reference mode changed, or a layer on
 * it asked for EDR. It ends by itself once no view is shown.
 */
function lookAtScreen() {
  if (screenLooking !== null) return;
  screenLooking = setInterval(() => {
    const open = studio;
    if (!open?.session.alive || !MONITORS.some(monitor => viewers[monitor].state === 'attached') || !window || window.isDestroyed()) {
      clearInterval(screenLooking);
      screenLooking = null;
      return;
    }
    tellScreen(open);
  }, SCREEN_LOOK_MS);
}
/**
 * What the page is told of a view that could not be made, or moved: none on this system, or why
 * not. `generation` is the number of the view that the request was about.
 */
function viewRefused(open, monitor, error, generation) {
  const viewer = viewers[monitor];
  if (studio !== open || generation !== viewer.generation) return;
  const reason = error?.data?.reason;
  if ((error?.code === -32003 && reason === 'unsupported') || error?.code === -32601) {
    viewer.state = 'unsupported';
    // An engine without a window, such as an agent's that had the project open, has no view.
    tellView(open, monitor, { kind: 'unsupported', reason: error.code === -32601 ? 'headless' : 'unsupported', message: error.message });
  } else if (error?.code === -32003 && (reason === 'gone' || reason === 'no_view')) {
    // The view was let go with the window it was in, or never made: it is made again. What is
    // said late of a view that was made before the last one is of no view that there is.
    if (generation !== viewer.generation || viewer.state !== 'attached') return;
    viewer.state = 'none';
    void attachView(monitor);
  } else {
    viewer.state = 'failed';
    tellView(open, monitor, { kind: 'error', message: error?.message ?? String(error), code: error?.code ?? null, data: error?.data });
  }
}
/**
 * Make the view of the engine in the window, over the viewer, where the page has said where it is.
 * Only the shell sends this: it holds the handle of the window. A view is made shown, so none is
 * made while the page wants it hidden (something lies over the viewer, or the studio is left):
 * it is made once the page wants it shown.
 */
async function attachView(monitor) {
  const viewer = viewers[monitor];
  const open = studio;
  if (!open || viewer.rect === null || viewer.state !== 'none' || !viewer.shown || viewer.blank || !window || window.isDestroyed()) return;
  viewer.state = 'attaching';
  viewer.generation += 1;
  const generation = viewer.generation;
  const rect = viewer.rect;
  let attached;
  try {
    attached = await open.session.view('view.attach', { monitor, parent: windowHandle(), ...rect });
  } catch (error) {
    viewRefused(open, monitor, error, generation);
    return;
  }
  if (studio !== open) return;
  // On macOS the engine's layer is shown over the page by this process, which tells the engine
  // what the screen of the window says of its extended dynamic range.
  if (process.platform === 'darwin') {
    try {
      hostView(monitor, attached?.ca_context);
    } catch (error) {
      viewer.state = 'failed';
      tellView(open, monitor, { kind: 'error', message: `The view could not be shown in the window: ${error?.message ?? error}`, code: null, data: null });
      return;
    }
    tellScreen(open);
    lookAtScreen();
  }
  viewer.state = 'attached';
  // A view is made shown. What the page said while it was being made is done at once, before
  // anything else: hidden, if something came to lie over the viewer meanwhile.
  viewer.sent = true;
  showView(monitor);
  if (viewer.rect !== rect) placeView(monitor);
  tellView(open, monitor, { kind: 'attached', adapter: attached?.adapter ?? null, backend: attached?.backend ?? null });
  // Made while the page was being loaded again: hidden above, and made anew for the new page, as every view is.
  if (viewer.blank) remakeView(monitor);
}
/** Move the view where the page keeps the viewer now. */
function placeView(monitor) {
  const viewer = viewers[monitor];
  const open = studio;
  if (!open || viewer.state !== 'attached') return;
  const { generation } = viewer;
  open.session.view('view.place', { monitor, ...viewer.rect }).catch((error) => viewRefused(open, monitor, error, generation));
}
/**
 * Show the view, or hide it: while something of the page lies over the viewer, and while the page
 * is loaded again, until it says where the viewer is.
 */
function showView(monitor) {
  const viewer = viewers[monitor];
  const open = studio;
  const shown = viewer.shown && !viewer.blank;
  if (!open || viewer.state !== 'attached' || viewer.sent === shown) return;
  viewer.sent = shown;
  const { generation } = viewer;
  open.session.view('view.show', { monitor, shown }).catch((error) => viewRefused(open, monitor, error, generation));
}
/**
 * Hide the view while the page is gone or being loaded again: the native window would stay over
 * whatever the page shows meanwhile. The new page wants it shown once it says where the viewer is,
 * and has it made anew then, as the first page had it made: a view that was kept hidden while the
 * page was loaded again and shown again stayed black on the real machine, also as frames were
 * stepped, until another page showed it at another size first.
 */
function blankView() {
  for (const monitor of MONITORS) {
    viewers[monitor].blank = true;
    viewers[monitor].shown = true;
    showView(monitor);
    if (viewers[monitor].state === 'attached') remakeView(monitor);
  }
}
/**
 * Have the view of a monitor made anew the next time the page wants it shown where it says: the
 * view there is stays as it is, hidden, until `view.attach` replaces it, and what is said late of
 * it is passed over.
 */
function remakeView(monitor) {
  const viewer = viewers[monitor];
  viewer.state = 'none';
  viewer.generation += 1;
}
function monitorOf(monitor) {
  if (!MONITORS.includes(monitor)) throw new Error('A monitor is source or timeline.');
  return monitor;
}
/** A rectangle of the viewer as the page gives it: whole pixels of the screen, from the corner of the client area. */
function viewRectOf(given) {
  const whole = (value, most) => Number.isSafeInteger(value) && value >= 0 && value <= most;
  if (given === null || typeof given !== 'object' || !whole(given.x, VIEW_PLACE_MOST) || !whole(given.y, VIEW_PLACE_MOST)
    || !whole(given.width, VIEW_SIZE_MOST) || !whole(given.height, VIEW_SIZE_MOST)) {
    throw new Error('The viewer lies at whole pixels of the screen, from the corner of the window, and is at most 16384 pixels wide and high.');
  }
  const scale = given.scale;
  if (scale !== undefined && (!Number.isFinite(scale) || scale <= 0)) throw new Error('Invalid viewer scale.');
  return { x: given.x, y: given.y, width: given.width, height: given.height, ...(scale !== undefined ? { scale } : {}) };
}
/** Take where the page keeps the viewer now: the view is made there, or moved there. */
function takeViewRect(given) {
  const rect = viewRectOf(given);
  const monitor = monitorOf(given?.monitor);
  const viewer = viewers[monitor];
  viewer.rect = rect;
  viewer.blank = false;
  if (viewer.state === 'none') void attachView(monitor);
  else {
    placeView(monitor);
    showView(monitor);
  }
}
/** Take whether the view is to be shown. */
function takeViewShown(given) {
  const shown = given?.shown;
  if (typeof shown !== 'boolean') throw new Error('The view is shown or not.');
  const monitor = monitorOf(given?.monitor);
  const viewer = viewers[monitor];
  viewer.shown = shown;
  if (viewer.state === 'none') void attachView(monitor);
  else showView(monitor);
}
/** The most subtitle tracks that an export may save as SRT. */
const MOST_SUBTITLE_TRACKS = 64;
/** The codecs of the picture of an export (PROTOCOL.md, Rendering a timeline). */
const RENDER_CODECS = ['h264', 'hevc', 'prores', 'av1', 'dnxhr'];
/**
 * Export settings contain no paths. The engine validates timeline, range and subtitle tracks
 * against its snapshot. `subtitle_tracks` names the subtitle tracks saved beside the film as SRT
 * (none where it is left out): ids, each once. `video` given as `null` asks for the sound alone,
 * which takes no codec or quality of picture; `audio` is the sound of the export (see
 * `renderAudioOf`), the engine's own where it is left out. The sound alone is one track, and a
 * picture with a sound that no file holds both of is refused here, before Save As opens.
 */
function renderOptionsOf(given) {
  if (!given || typeof given.timeline !== 'string' || given.timeline.length === 0) throw new Error('Name a timeline, codec and quality for export.');
  if (given.video !== undefined && given.video !== null) throw new Error('The picture of an export is left out, or null for the sound alone.');
  const soundAlone = given.video === null;
  if (soundAlone ? given.codec !== undefined || given.quality !== undefined
    : !RENDER_CODECS.includes(given.codec) || !['high', 'medium', 'small'].includes(given.quality)) {
    throw new Error(soundAlone ? 'The sound alone takes no codec or quality of picture.' : 'Name a timeline, codec and quality for export.');
  }
  const tracks = given.subtitle_tracks ?? [];
  if (!Array.isArray(tracks) || tracks.length > MOST_SUBTITLE_TRACKS
    || !tracks.every((id) => typeof id === 'string' && id.length > 0 && id.length <= 256)) {
    throw new Error('Subtitle tracks for export are a list of track ids.');
  }
  const options = soundAlone ? { timeline: given.timeline, video: null, subtitle_tracks: [...new Set(tracks)] }
    : { timeline: given.timeline, codec: given.codec, quality: given.quality, subtitle_tracks: [...new Set(tracks)] };
  // The name of the timeline is only what the dialog suggests to name the file after.
  if (given.range !== undefined) {
    const { from, to } = given.range ?? {};
    if (!Number.isSafeInteger(from) || from < 0 || !Number.isSafeInteger(to) || to <= from) throw new Error('An export range is a nonempty interval of whole frames.');
    options.range = { from, to };
  }
  if (given.audio !== undefined) options.audio = renderAudioOf(given.audio);
  if (soundAlone && ((options.audio?.buses?.length ?? 0) > 1 || options.audio?.split_channels === true)) {
    throw new Error('The sound alone is one track: several buses, or a track for each channel, are of a film.');
  }
  // Phase 5 (Deliver): what else is asked of the picture, how the subtitles are written, what is
  // burned in, and each clip as a file of its own; each only where it is given.
  Object.assign(options, renderDeliverOf(given, soundAlone, options.subtitle_tracks));
  if (renderExtensionsOf(options).length === 0) throw new Error('No file holds that picture with that sound.');
  return options;
}
/** The most photos that the page exports at once: more than any album holds, and few enough to be named in one request. */
const MOST_PHOTOS_EXPORTED = 100000;
/** The fields of an export of photos that the page gives, each of its type; the folder is the shell's, never the page's. */
const PHOTO_EXPORT_FIELDS = {
  format: 'string', quality: 'number', bits: 'number', space: 'string', enlarge: 'boolean', strip_gps: 'boolean', name: 'string', suffix: 'string',
  overwrite: 'boolean', retouched_flag: 'boolean',
};
/**
 * What `photo.export` is asked of what the page gave: the photos, by their ids, each a string; the fields that it takes, each of its
 * type (the engine checks their values), and the size by its mode and its numbers. Whatever else the page gave, such as a folder,
 * is no part of it.
 */
function photoExportOf(given) {
  const photos = given?.photos;
  if (!Array.isArray(photos) || photos.length === 0 || photos.length > MOST_PHOTOS_EXPORTED
    || !photos.every((id) => typeof id === 'string' && id.length > 0 && id.length <= 256)) {
    throw new Error('Name the photos to export by their ids.');
  }
  if (typeof given.format !== 'string') throw new Error('Name the format of the photos to export.');
  const params = { photos: [...photos] };
  for (const [field, type] of Object.entries(PHOTO_EXPORT_FIELDS)) {
    if (given[field] === undefined) continue;
    if (typeof given[field] !== type) throw new Error(`The ${field} of an export of photos is a ${type}.`);
    params[field] = given[field];
  }
  if (given.size !== undefined) {
    const size = given.size;
    if (size === null || typeof size !== 'object' || typeof size.mode !== 'string') throw new Error('The size of an export of photos has a mode.');
    params.size = { mode: size.mode };
    for (const key of ['pixels', 'width', 'height', 'percent']) {
      if (size[key] === undefined) continue;
      if (typeof size[key] !== 'number') throw new Error('The size of an export of photos is in numbers.');
      params.size[key] = size[key];
    }
  }
  return params;
}
/** The profiles of the picture of an export, the ways its timeline is made the size of the file, and the encoders that may be named (PROTOCOL.md, The picture of an export). */
const RENDER_PROFILES = ['proxy', 'lt', '422', 'hq', '4444', '4444xq', 'baseline', 'main', 'high', 'main10', 'dnxhr_lb', 'dnxhr_sq', 'dnxhr_hq', 'dnxhr_hqx', 'dnxhr_444'];
const RENDER_SCALINGS = ['fit', 'fill', 'stretch'];
const RENDER_ENCODERS = ['h264_nvenc', 'h264_qsv', 'h264_amf', 'hevc_nvenc', 'hevc_qsv', 'hevc_amf', 'prores_ks', 'av1_nvenc', 'av1_qsv', 'av1_amf', 'libsvtav1', 'dnxhd',
  'h264_mf', 'hevc_mf', 'h264_videotoolbox', 'hevc_videotoolbox'];
/** The ways the subtitles of an export are written, how a film of another rate is made, the places of what is burned in, and the most tracks whose clips are each a film. */
const RENDER_SUBTITLE_FORMATS = ['srt', 'vtt', 'embedded', 'burned'];
const RENDER_RATE_CONVERSIONS = ['nearest', 'blend', 'flow'];
const RENDER_ANCHORS = ['top_left', 'top', 'top_right', 'left', 'center', 'right', 'bottom_left', 'bottom', 'bottom_right'];
const MOST_CLIP_TRACKS = 64;
/** What an object of the page is, and whether it has only the fields named (one that is undefined is not there). */
const plainOf = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
const onlyOf = (value, fields) => Object.keys(value).every((field) => fields.includes(field) || value[field] === undefined);
/** A whole number from `least` to `most`, and a number from `least` to `most`. */
const wholeOf = (value, least, most) => Number.isSafeInteger(value) && value >= least && value <= most;
const shareOf = (value, least, most) => typeof value === 'number' && Number.isFinite(value) && value >= least && value <= most;
/** The fields of `value` named that are there, in that order. */
const givenOf = (value, fields) => Object.fromEntries(fields.filter((field) => value[field] !== undefined).map((field) => [field, value[field]]));
/**
 * What `render.start` takes beside the codec, the quality and the sound (PROTOCOL.md, The picture
 * of an export; Each clip as a file of its own; What is burned into the picture), as the page asks
 * for it: only the fields that the engine takes, each of the kind and within the bounds that it
 * takes it, and what is left out left to the engine. What depends on the project or the machine
 * (which profile a codec has, whether an encoder opens, which tracks there are) the engine decides.
 * The sound alone takes nothing of a picture, and no subtitles held by a film or burned into one.
 * `tracks` are the subtitle tracks of the export.
 */
function renderDeliverOf(given, soundAlone, tracks) {
  const deliver = {};
  const picture = ['profile', 'alpha', 'size', 'bitrate', 'keyframe_interval', 'b_frames', 'encoder', 'start_timecode', 'use_render_cache', 'rate', 'rate_conversion', 'burn_in', 'mode', 'clips', 'hdr'];
  if (soundAlone && picture.some((field) => given[field] !== undefined)) throw new Error('The sound alone takes nothing of a picture.');
  if (given.profile !== undefined) {
    if (!RENDER_PROFILES.includes(given.profile)) throw new Error('The profile of an export is one of ProRes, H.264, HEVC or DNxHR.');
    deliver.profile = given.profile;
  }
  if (given.alpha !== undefined) {
    if (typeof given.alpha !== 'boolean') throw new Error('Whether an export has alpha is true or false.');
    deliver.alpha = given.alpha;
  }
  if (given.size !== undefined) {
    const { width, height, scaling } = plainOf(given.size) ? given.size : {};
    const side = (value) => wholeOf(value, 2, 16384) && value % 2 === 0;
    if (!plainOf(given.size) || !onlyOf(given.size, ['width', 'height', 'scaling']) || !side(width) || !side(height)
      || (scaling !== undefined && !RENDER_SCALINGS.includes(scaling))) {
      throw new Error('The size of an export is a width and a height, each even, from 2 to 16384, scaled to fit, fill or stretch.');
    }
    deliver.size = scaling === undefined ? { width, height } : { width, height, scaling };
  }
  if (given.bitrate !== undefined) {
    const { average, max } = plainOf(given.bitrate) ? given.bitrate : {};
    if (!plainOf(given.bitrate) || !onlyOf(given.bitrate, ['average', 'max']) || !wholeOf(average, 100000, 800000000)
      || (max !== undefined && !wholeOf(max, average, 1600000000))) {
      throw new Error('The bitrate of an export is an average of 100000 to 800000000 bits a second, and maybe a most, no less, to 1600000000.');
    }
    deliver.bitrate = max === undefined ? { average } : { average, max };
  }
  if (given.keyframe_interval !== undefined) {
    if (!wholeOf(given.keyframe_interval, 1, 6000)) throw new Error('The key frames of an export are 1 to 6000 frames apart.');
    deliver.keyframe_interval = given.keyframe_interval;
  }
  if (given.b_frames !== undefined) {
    if (!wholeOf(given.b_frames, 0, 7)) throw new Error('An export has 0 to 7 B-frames between two frames that are not.');
    deliver.b_frames = given.b_frames;
  }
  if (given.encoder !== undefined) {
    if (!RENDER_ENCODERS.includes(given.encoder)) throw new Error('The encoder of an export is one that the engine names.');
    deliver.encoder = given.encoder;
  }
  if (given.start_timecode !== undefined) {
    if (typeof given.start_timecode !== 'string' || !/^\d\d:\d\d:\d\d[:;]\d\d$/.test(given.start_timecode)) throw new Error('The start timecode of an export is HH:MM:SS:FF, or HH:MM:SS;FF to drop frames.');
    deliver.start_timecode = given.start_timecode;
  }
  if (given.use_render_cache !== undefined) {
    if (typeof given.use_render_cache !== 'boolean') throw new Error('Whether an export reads the render cache is true or false.');
    if (given.use_render_cache) deliver.use_render_cache = true;
  }
  if (given.rate !== undefined) {
    const { num, den } = plainOf(given.rate) ? given.rate : {};
    if (!plainOf(given.rate) || !onlyOf(given.rate, ['num', 'den']) || !wholeOf(num, 1, 4294967295) || !wholeOf(den, 1, 4294967295) || num < den || num > 240 * den) {
      throw new Error('The rate of an export is num frames in den seconds, from 1 to 240 frames a second.');
    }
    deliver.rate = { num, den };
  }
  if (given.rate_conversion !== undefined) {
    if (!RENDER_RATE_CONVERSIONS.includes(given.rate_conversion) || given.rate === undefined) throw new Error('A film of another rate is made by nearest, blend or flow, and that goes with its rate.');
    deliver.rate_conversion = given.rate_conversion;
  }
  if (given.subtitle_formats !== undefined) {
    const formats = given.subtitle_formats;
    if (!Array.isArray(formats) || formats.length === 0 || !formats.every((format) => RENDER_SUBTITLE_FORMATS.includes(format)) || new Set(formats).size !== formats.length
      || (soundAlone && formats.some((format) => format === 'embedded' || format === 'burned'))) {
      throw new Error('The subtitles of an export are written as srt, vtt, embedded or burned, each once; the sound alone holds none and shows none.');
    }
    deliver.subtitle_formats = [...formats];
  }
  if (given.burn_in !== undefined) deliver.burn_in = renderBurnInOf(given.burn_in);
  if (given.mode !== undefined) {
    if (given.mode !== 'single' && given.mode !== 'clips') throw new Error('An export is rendered as a single film, or as its clips, each a file of its own.');
    deliver.mode = given.mode;
  }
  if (given.clips !== undefined) {
    if (given.mode !== 'clips') throw new Error('Which clips are exported goes with the mode clips.');
    deliver.clips = renderClipsOf(given.clips);
  }
  if (given.mode === 'clips' && tracks.length > 0) throw new Error('An export of each clip as a file of its own has no subtitles.');
  if (given.hdr !== undefined) deliver.hdr = renderHdrOf(given.hdr);
  return deliver;
}
/**
 * The `hdr` of an export (PROTOCOL.md, The HDR of an export), as the page asks for it: the light of
 * its content, measured first or given in nits, and the metadata of HDR Vivid, each field of the
 * kind and within the bounds that the engine takes it, and nothing else. Whether the output of the
 * project is of PQ, and whether its codec and its file carry the metadata, the engine decides.
 */
function renderHdrOf(given) {
  if (!plainOf(given) || !onlyOf(given, ['light', 'vivid'])) throw new Error('The HDR of an export is its light and its HDR Vivid metadata.');
  const hdr = {};
  if (given.light !== undefined) {
    const light = given.light;
    if (light === 'measure') hdr.light = 'measure';
    else {
      if (!plainOf(light) || !onlyOf(light, ['max_cll', 'max_fall']) || !wholeOf(light.max_cll, 1, 10000) || !wholeOf(light.max_fall, 1, light.max_cll)) {
        throw new Error('The light of an export is measured first, or given: its greatest of 1 to 10000 nits, and the greatest mean of a frame, no more.');
      }
      hdr.light = { max_cll: light.max_cll, max_fall: light.max_fall };
    }
  }
  if (given.vivid !== undefined) {
    const vivid = given.vivid;
    const wrong = () => new Error('The HDR Vivid metadata of an export is on or off, with its statistics, its curve, and the displays or the sets of its curve.');
    if (!plainOf(vivid) || !onlyOf(vivid, ['enabled', 'statistics', 'curve', 'targets', 'sets', 'saturation']) || typeof vivid.enabled !== 'boolean'
      || (vivid.statistics !== undefined && !['frame', 'scene'].includes(vivid.statistics))
      || (vivid.curve !== undefined && !['display', 'base', 'given'].includes(vivid.curve))) throw wrong();
    const made = givenOf(vivid, ['enabled', 'statistics', 'curve']);
    const curve = vivid.curve ?? 'display';
    // The displays of a base curve go with it, and the sets of a curve that is given with that.
    if ((vivid.targets !== undefined) !== (curve === 'base') || (vivid.sets !== undefined) !== (curve === 'given')) throw wrong();
    if (vivid.targets !== undefined) {
      const targets = vivid.targets;
      if (!Array.isArray(targets) || targets.length === 0 || targets.length > 2 || new Set(targets).size !== targets.length
        || !targets.every((nits) => typeof nits === 'number' && Number.isFinite(nits) && nits > 100 && nits <= 10000)) throw wrong();
      made.targets = [...targets];
    }
    if (vivid.sets !== undefined) {
      const sets = vivid.sets;
      if (!Array.isArray(sets) || sets.length === 0 || sets.length > 2) throw wrong();
      made.sets = sets.map((set) => {
        if (!plainOf(set) || !onlyOf(set, ['target', 'base', 'splines']) || !wholeOf(set.target, 0, 4095)) throw wrong();
        const one = { target: set.target };
        if (set.base !== undefined) {
          const base = set.base;
          const fields = ['m_p', 'm_m', 'm_a', 'm_b', 'm_n', 'k1', 'k2', 'k3', 'delta_mode', 'delta'];
          if (!plainOf(base) || !onlyOf(base, fields) || !wholeOf(base.m_p, 0, 16383) || !wholeOf(base.m_m, 0, 63) || !wholeOf(base.m_a, 0, 1023)
            || !wholeOf(base.m_b, 0, 1023) || !wholeOf(base.m_n, 0, 63) || !wholeOf(base.k1, 0, 1) || !wholeOf(base.k2, 0, 1) || !wholeOf(base.k3, 1, 2)
            || (base.delta_mode !== undefined && !wholeOf(base.delta_mode, 0, 7)) || (base.delta !== undefined && !wholeOf(base.delta, 0, 127))) throw wrong();
          one.base = givenOf(base, fields);
        }
        if (set.splines !== undefined) {
          const splines = set.splines;
          const fields = ['mode', 'mb', 'th', 'delta1', 'delta2', 'strength'];
          if (!Array.isArray(splines) || splines.length > 2 || !splines.every((spline) => plainOf(spline) && onlyOf(spline, fields)
            && wholeOf(spline.mode, 0, 3) && (spline.mb === undefined || (wholeOf(spline.mb, 0, 255) && (spline.mode === 0 || spline.mode === 2)))
            && wholeOf(spline.th, 0, 4095) && wholeOf(spline.delta1, 0, 1023) && wholeOf(spline.delta2, 0, 1023) && wholeOf(spline.strength, 0, 255))) throw wrong();
          one.splines = splines.map((spline) => givenOf(spline, fields));
        }
        return one;
      });
    }
    if (vivid.saturation !== undefined) {
      const gains = vivid.saturation;
      if (!Array.isArray(gains) || gains.length > 7 || !gains.every((gain) => wholeOf(gain, 0, 255))) throw wrong();
      made.saturation = [...gains];
    }
    hdr.vivid = made;
  }
  return hdr;
}
/**
 * The `burn_in` of an export: a watermark and a line of data, each with where it is put. The
 * picture of a watermark is named as the shell named it when the user chose it in the dialog
 * (`engine-watermark`), never by a path: `engine-render` puts the file in its place.
 */
function renderBurnInOf(given) {
  if (!plainOf(given) || !onlyOf(given, ['watermark', 'data'])) throw new Error('What is burned into an export is a watermark and a line of data.');
  // One line of 1 to 256 characters, as the engine counts them.
  const line = (value) => typeof value === 'string' && value.length > 0 && Array.from(value).length <= 256 && !/[\u0000-\u001f\u007f-\u009f]/.test(value);
  const place = ['anchor', 'x', 'y', 'size', 'opacity'];
  const placed = (value, sizes) => (value.anchor === undefined || RENDER_ANCHORS.includes(value.anchor))
    && (value.x === undefined || shareOf(value.x, -1, 1)) && (value.y === undefined || shareOf(value.y, -1, 1))
    && (value.size === undefined || shareOf(value.size, sizes[0], sizes[1]))
    && (value.opacity === undefined || (shareOf(value.opacity, 0, 1) && value.opacity > 0));
  const burn = {};
  if (given.watermark !== undefined) {
    const mark = given.watermark;
    const pictured = plainOf(mark) && mark.image !== undefined;
    if (!plainOf(mark) || !onlyOf(mark, ['image', 'text', ...place]) || (mark.image === undefined) === (mark.text === undefined)
      || (pictured ? typeof mark.image !== 'string' || !/^watermark-\d{1,9}$/.test(mark.image) : !line(mark.text))
      || !placed(mark, pictured ? [0.01, 1] : [0.01, 0.5])) {
      throw new Error('A watermark is a picture chosen in the dialog or a line of text, with its anchor, x and y from -1 to 1, its size and its opacity.');
    }
    burn.watermark = givenOf(mark, ['image', 'text', ...place]);
  }
  if (given.data !== undefined) {
    const data = given.data;
    const parts = ['timecode', 'source_timecode', 'clip_name', 'frame'];
    if (!plainOf(data) || !onlyOf(data, [...parts, 'text', 'background', ...place])
      || ![...parts, 'background'].every((field) => data[field] === undefined || typeof data[field] === 'boolean')
      || (data.text !== undefined && !line(data.text))
      || !(parts.some((field) => data[field] === true) || data.text !== undefined)
      || !placed(data, [0.01, 0.5])) {
      throw new Error('The data burned into an export are its timecode, source timecode, clip name, frame or a line of text, one at the least, with a background, an anchor, x and y from -1 to 1, a size and an opacity.');
    }
    burn.data = givenOf(data, [...parts, 'text', 'background', ...place]);
  }
  return burn;
}
/** The `clips` of an export of each clip as a file of its own: the tracks whose clips are rendered, their handles, and the pattern of the names of the files, which names no folder. */
function renderClipsOf(given) {
  if (!plainOf(given) || !onlyOf(given, ['tracks', 'handles', 'name'])) throw new Error('The clips of an export are their tracks, their handles and the name of their files.');
  const clips = {};
  if (given.tracks !== undefined) {
    const tracks = given.tracks;
    if (!Array.isArray(tracks) || tracks.length === 0 || tracks.length > MOST_CLIP_TRACKS || new Set(tracks).size !== tracks.length
      || !tracks.every((id) => typeof id === 'string' && id.length > 0 && id.length <= 256)) {
      throw new Error('The tracks whose clips are exported are ids of tracks, each once.');
    }
    clips.tracks = [...tracks];
  }
  if (given.handles !== undefined) {
    if (!wholeOf(given.handles, 0, 1000)) throw new Error('The handles of the clips of an export are 0 to 1000 frames.');
    clips.handles = given.handles;
  }
  if (given.name !== undefined) {
    if (typeof given.name !== 'string' || given.name.length === 0 || given.name.length > 200 || /[\\/\u0000-\u001f]/.test(given.name)) {
      throw new Error('The name of the files of the clips of an export is a pattern of a name, and names no folder.');
    }
    clips.name = given.name;
  }
  return clips;
}
/** The codecs of the sound of an export, and the rates of bits of AAC, MP3 and Opus (PROTOCOL.md, The sound of an export). */
const RENDER_AUDIO_CODECS = ['aac', 'pcm_s24le', 'pcm_f32le', 'flac', 'mp3', 'opus'];
const RENDER_AUDIO_BITRATES = [128000, 192000, 256000, 320000];
/** The most buses that an export writes, each as a track of sound of the film. */
const MOST_RENDER_BUSES = 16;
/** The extensions of the films that hold each codec of sound, and of the file that holds it alone. */
const RENDER_SOUND_FILMS = { aac: ['mp4', 'mov'], pcm_s24le: ['mov', 'mxf'], pcm_f32le: ['mov'], flac: ['mp4'], mp3: ['mp4', 'mov'], opus: ['mp4'] };
const RENDER_SOUND_ALONE = { aac: ['m4a'], pcm_s24le: ['wav'], pcm_f32le: ['wav'], flac: ['flac'], mp3: ['mp3'], opus: ['opus'] };
/**
 * The `audio` of an export, as the page asks for it: only the fields that `render.start` takes,
 * each of the kind and within the bounds that the engine takes it (which buses and standards
 * there are, and which rates AAC takes, the engine decides against its snapshot). What is left
 * out is left to the engine.
 */
function renderAudioOf(given) {
  const plain = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
  const only = (value, fields) => Object.keys(value).every((field) => fields.includes(field) || value[field] === undefined);
  if (!plain(given) || !only(given, ['bus', 'buses', 'split_channels', 'rate', 'codec', 'bitrate', 'normalize'])) {
    throw new Error('The sound of an export is its bus or buses, whether each channel is a track, its rate, codec, bitrate and normalization.');
  }
  const audio = {};
  if (given.bus !== undefined) {
    if (typeof given.bus !== 'string' || given.bus.length === 0 || given.bus.length > 256) throw new Error('The bus of an export is the id of a bus.');
    audio.bus = given.bus;
  }
  if (given.buses !== undefined) {
    const buses = given.buses;
    if (!Array.isArray(buses) || buses.length === 0 || buses.length > MOST_RENDER_BUSES || given.bus !== undefined
      || !buses.every((bus) => typeof bus === 'string' && bus.length > 0 && bus.length <= 256) || new Set(buses).size !== buses.length) {
      throw new Error('The buses of an export are 1 to 16 ids of buses, each once, in the place of its bus.');
    }
    audio.buses = [...buses];
  }
  if (given.split_channels !== undefined) {
    if (typeof given.split_channels !== 'boolean') throw new Error('Whether each channel of an export is a track of its own is true or false.');
    audio.split_channels = given.split_channels;
  }
  if (given.rate !== undefined) {
    if (!Number.isSafeInteger(given.rate) || given.rate < 7350 || given.rate > 192000) throw new Error('The sound of an export has 7350 to 192000 samples a second.');
    audio.rate = given.rate;
  }
  if (given.codec !== undefined) {
    if (!RENDER_AUDIO_CODECS.includes(given.codec)) throw new Error('The sound of an export is aac, pcm_s24le, pcm_f32le, flac, mp3 or opus.');
    audio.codec = given.codec;
  }
  if (given.bitrate !== undefined) {
    if (!RENDER_AUDIO_BITRATES.includes(given.bitrate)) throw new Error('AAC, MP3 and Opus are exported at 128000, 192000, 256000 or 320000 bits a second.');
    audio.bitrate = given.bitrate;
  }
  if (given.normalize !== undefined) {
    const { standard, target, mode } = plain(given.normalize) ? given.normalize : {};
    if (!plain(given.normalize) || !only(given.normalize, ['standard', 'target', 'mode'])
      || typeof standard !== 'string' || standard.length === 0 || standard.length > 64 || !['normalize', 'optimize'].includes(mode)
      || (target !== undefined && (typeof target !== 'number' || !Number.isFinite(target) || target < -60 || target > 0))) {
      throw new Error('Audio Normalization of an export names a standard, a mode and maybe a target from -60 to 0 LUFS.');
    }
    audio.normalize = target === undefined ? { standard, mode } : { standard, target, mode };
  }
  return audio;
}
/**
 * The extensions that Save As offers for an export, the first the one that the file is named with
 * at first: those of the files that hold both its picture and its sound. The sound alone is in the
 * file of its codec (`.wav` of PCM, `.m4a` of AAC, `.flac`, `.mp3`, `.opus`), any of them where no
 * codec is asked for. A film is a `.mov` where its picture is ProRes, an `.mp4` where it is AV1, a
 * `.mov` or an `.mxf` where it is DNxHR, else an `.mp4` or a `.mov`; and of those, the ones that
 * hold its sound where a codec is asked for: PCM is not held by MP4, nor FLAC and Opus by
 * QuickTime, and MXF holds PCM of 24 bits alone. None where no file holds both.
 */
function renderExtensionsOf(options) {
  const codec = options.audio?.codec;
  if (options.video === null) return codec === undefined ? ['wav', 'm4a', 'flac', 'mp3', 'opus'] : RENDER_SOUND_ALONE[codec];
  const held = options.codec === 'prores' ? ['mov'] : options.codec === 'av1' ? ['mp4'] : options.codec === 'dnxhr' ? ['mov', 'mxf'] : ['mp4', 'mov'];
  return codec === undefined ? held : held.filter((extension) => RENDER_SOUND_FILMS[codec].includes(extension));
}
/** `extensions` with `preferred` first, where it is one of them: what Save As offers, and the one that it names the file by. */
function preferredFirst(extensions, preferred) {
  return typeof preferred === 'string' && extensions.includes(preferred) ? [preferred, ...extensions.filter((extension) => extension !== preferred)] : extensions;
}
/** A name of a file made from the name of a timeline: without what Windows refuses in a name. */
function fileNameOf(name) {
  const cleaned = (typeof name === 'string' ? name : '').replace(/[<>:"/\\|?*\u0000-\u001f]/g, '_').replace(/[. ]+$/, '').trim().slice(0, 120);
  // A name that Windows keeps for a device is no name of a file.
  return !cleaned ? 'export' : /^(con|prn|aux|nul|com\d|lpt\d)$/i.test(cleaned) ? `_${cleaned}` : cleaned;
}
/** The text files of the AI tools of a kind that the page names, among those of `kinds` (`TEXT_OPENED`, `TEXT_SAVED`). */
function textKindOf(kind, kinds) {
  if (typeof kind !== 'string' || !Object.hasOwn(kinds, kind)) throw new Error('Name a kind of text file of the AI tools.');
  return kinds[kind];
}
/** How many files were written whole, so that the file of its own of the next is named as none before it. */
let wholeWrites = 0;
/**
 * Write `text` to `file` whole: into a new file of its own beside it, flushed to the disk, which is then renamed
 * over it. So nothing reads half of it, and where the writing fails (a full disk, a program that stops) a file
 * that was there stays as it was. The file of its own is removed where it was made and could not be put in place;
 * one of that name that was there already is not touched.
 */
async function writeTextWhole(file, text) {
  wholeWrites += 1;
  const temporary = path.join(path.dirname(file), `.${path.basename(file)}.${process.pid}-${wholeWrites}.part`);
  try {
    await writeFile(temporary, text, { encoding: 'utf8', flag: 'wx', flush: true });
  } catch (error) {
    if (error?.code !== 'EEXIST') await rm(temporary, { force: true }).catch(() => undefined);
    throw error;
  }
  try {
    await rename(temporary, file);
  } catch (error) {
    await rm(temporary, { force: true }).catch(() => undefined);
    throw error;
  }
}
/*
 * The settings of workflows of the user: `workflows.yml` in the home of the program, which the service reads once, when it
 * starts (`settled` of `src/clavilux/workflows/config.py`). They are written here as JSON, which YAML reads as it is, after a
 * line that says what wrote them. A file that is not of that kind, as one that the user wrote by hand, is shown as such and
 * never written over. What is written is checked at least as strictly as the service checks it, so that the service never
 * refuses to load over a file that was written here.
 */
const WORKFLOW_KEYS = [
  'enabled', 'keyword', 'heavy', 'quiet_hours', 'caps', 'task_caps', 'fallback_tokens', 'allowed_services', 'guideline', 'concurrent',
];
const WORKFLOW_FILE_BYTES = 64 * 1024;
const WORKFLOW_HEAD = '# The settings of workflows, as the settings of Clavilux wrote them. They count from the next start.';
/** The line that the settings of Columbina wrote first, which marks a file that was written there as one written here. */
const WORKFLOW_OLD_HEAD = WORKFLOW_HEAD.replace(oldNames.NEW.name, oldNames.OLD.name);
const WORKFLOW_QUIET = /^([01][0-9]|2[0-3]):([0-5][0-9])-([01][0-9]|2[0-3]):([0-5][0-9])$/;
// What `str.isprintable` of Python takes, and a space: letters, marks, numbers, punctuation and symbols.
const WORKFLOW_PRINTABLE = /^[\p{L}\p{M}\p{N}\p{P}\p{S} ]+$/u;
const WORKFLOW_CURRENCY = /^[A-Za-z][A-Za-z0-9_]{0,15}$/;
const WORKFLOW_SERVICE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
/** The file of the settings of workflows, in the home of the program as the service finds it. */
function workflowsFile() {
  return path.join(programHome(), 'workflows.yml');
}
/** How many bytes a text takes in UTF-8, as the service counts the file. */
function utf8Bytes(text) {
  let bytes = 0;
  for (const letter of text) {
    const point = letter.codePointAt(0);
    bytes += point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
  }
  return bytes;
}
/** Whether a value is a mapping of names to values, as JSON and the page give one, and nothing else. */
function isMapping(value) {
  return Object.prototype.toString.call(value) === '[object Object]';
}
/** Whether a value is a whole number from `low` to `high`. */
function wholeWithin(value, low, high) {
  return Number.isSafeInteger(value) && value >= low && value <= high;
}
/** A list of texts of a setting, each as `fits` takes it, or an error. */
function workflowTexts(value, key, most, fits) {
  if (!Array.isArray(value) || value.length > most || !value.every((each) => typeof each === 'string')) {
    throw new Error(`${key} is a list of at most ${most} texts.`);
  }
  return value.map((each) => {
    const kept = each.trim();
    if (!fits(kept)) throw new Error(`${key} holds a text that cannot be used.`);
    return kept;
  });
}
/** The amounts of a cap, by their currencies, or an error. An amount is written without an exponent, which YAML reads as text. */
function workflowAmounts(value, key) {
  if (!isMapping(value) || Object.keys(value).length > 16) throw new Error(`${key} is a mapping of at most 16 currencies to amounts.`);
  const kept = {};
  for (const [currency, amount] of Object.entries(value)) {
    if (!WORKFLOW_CURRENCY.test(currency)) throw new Error(`${key} names a currency by its code, such as USD.`);
    if (typeof amount !== 'number' || !Number.isFinite(amount) || amount < 0 || amount > 1e9 || /e/i.test(String(amount))) {
      throw new Error(`${key} gives each currency an amount from 0 to 1000000000.`);
    }
    kept[currency] = amount;
  }
  return kept;
}
/**
 * The settings of workflows that a page or a file gave, checked: only the keys of `WORKFLOW_KEYS`, each of its kind and within
 * its bounds, in the order of that list. Anything else is an error, and nothing of it is kept.
 */
function workflowSettingsOf(given) {
  if (!isMapping(given)) throw new Error('The settings of workflows are a mapping.');
  const unknown = Object.keys(given).filter((key) => !WORKFLOW_KEYS.includes(key));
  if (unknown.length > 0) throw new Error(`The settings of workflows hold only ${WORKFLOW_KEYS.join(', ')}.`);
  const kept = {};
  for (const key of WORKFLOW_KEYS) {
    if (!Object.hasOwn(given, key)) continue;
    const value = given[key];
    if (key === 'enabled' || key === 'keyword') {
      if (typeof value !== 'boolean') throw new Error(`${key} is true or false.`);
      kept[key] = value;
    } else if (key === 'heavy') {
      kept[key] = workflowTexts(value, key, 64, (text) => text.length >= 1 && text.length <= 200 && WORKFLOW_PRINTABLE.test(text));
    } else if (key === 'allowed_services') {
      kept[key] = workflowTexts(value, key, 64, (text) => WORKFLOW_SERVICE.test(text));
    } else if (key === 'quiet_hours') {
      const found = typeof value === 'string' ? WORKFLOW_QUIET.exec(value) : null;
      if (value !== null && (found === null || (found[1] === found[3] && found[2] === found[4]))) {
        throw new Error('quiet_hours are written HH:MM-HH:MM, and end at another time than they begin.');
      }
      kept[key] = value;
    } else if (key === 'caps' || key === 'task_caps') {
      kept[key] = workflowAmounts(value, key);
    } else if (key === 'fallback_tokens') {
      if (!wholeWithin(value, 1, 1e9)) throw new Error('fallback_tokens is a whole number from 1 to 1000000000.');
      kept[key] = value;
    } else if (key === 'guideline') {
      if (!wholeWithin(value, 1, 1000)) throw new Error('guideline is a whole number from 1 to 1000.');
      kept[key] = value;
    } else {
      if (value !== null && !wholeWithin(value, 1, 1000)) throw new Error('concurrent is a whole number from 1 to 1000, or null.');
      kept[key] = value;
    }
  }
  return kept;
}
/**
 * The settings of workflows as the file holds them: none where there is no file, those that were written here, or `other` for a
 * file that cannot be read or was not written as they are written here, which is not shown and not written over. A file was
 * written here where it is empty, or where its first line is `WORKFLOW_HEAD` (or that of Columbina) and only settings follow; one of comments of the
 * user alone is of another kind.
 */
function readWorkflowSettings() {
  const file = workflowsFile();
  let text;
  try {
    text = String(readFileSync(file, 'utf8'));
  } catch (error) {
    return error?.code === 'ENOENT' ? { state: 'none', file, settings: {} } : { state: 'other', file };
  }
  if (utf8Bytes(text) > WORKFLOW_FILE_BYTES) return { state: 'other', file };
  if (text.trim() === '') return { state: 'kept', file, settings: {} };
  const [first, ...rest] = text.split('\n');
  // The line is still the one written here where an editor ended it as Windows ends lines.
  if (![WORKFLOW_HEAD, WORKFLOW_OLD_HEAD].includes(first.replace(/\r$/, ''))) return { state: 'other', file };
  const body = rest.join('\n').trim();
  if (body === '') return { state: 'kept', file, settings: {} };
  try {
    return { state: 'kept', file, settings: workflowSettingsOf(JSON.parse(body)) };
  } catch {
    return { state: 'other', file };
  }
}
/** Write the settings of workflows whole, where the file is not one of another kind, and answer as `readWorkflowSettings`. */
async function writeWorkflowSettings(given) {
  const settings = workflowSettingsOf(given);
  if (readWorkflowSettings().state === 'other') {
    throw new Error('The file of the settings of workflows was not written here, so it is not written over.');
  }
  const file = workflowsFile();
  const text = `${WORKFLOW_HEAD}\n${JSON.stringify(settings, null, 2)}\n`;
  if (utf8Bytes(text) > WORKFLOW_FILE_BYTES) throw new Error('The settings of workflows are larger than the service reads.');
  await mkdir(path.dirname(file), { recursive: true });
  await writeTextWhole(file, text);
  return { state: 'kept', file, settings };
}
/**
 * The name that Save As offers for a text file of the AI tools: the name that the page gave, made a name of a file, with its own
 * ending where that is one of `endings` and else with the first of them; and the endings, that one first.
 */
function textFileName(name, endings) {
  const cleaned = fileNameOf(name);
  const own = path.extname(cleaned).slice(1).toLowerCase();
  const ending = endings.includes(own) ? own : endings[0];
  return { file: ending === own ? cleaned : `${cleaned}.${ending}`, endings: preferredFirst(endings, ending) };
}
/** Bytes of UTF-16 in big-endian order, turned pair by pair into little-endian order. */
function turnedPairs(bytes) {
  const turned = new Uint8Array(bytes.length);
  for (let at = 0; at + 1 < bytes.length; at += 2) {
    turned[at] = bytes[at + 1];
    turned[at + 1] = bytes[at];
  }
  return turned;
}
/** How many replacement characters (U+FFFD) bytes of UTF-8 hold as such: EF BF BD. */
function encodedReplacements(bytes) {
  let count = 0;
  for (let at = 0; at + 2 < bytes.length; at += 1) {
    if (bytes[at] === 0xef && bytes[at + 1] === 0xbf && bytes[at + 2] === 0xbd) count += 1;
  }
  return count;
}
/**
 * The text that the bytes of a text file of the AI tools hold: UTF-16 where they begin with its byte order mark (little or big
 * endian), else UTF-8 without its mark. Null where they are not text of what they are read as: UTF-16 of an odd count of bytes,
 * or bytes that are no UTF-8 (the decoder puts a replacement character in for each, which the file did not hold itself).
 */
function textOfBytes(bytes) {
  const marked = (...mark) => bytes.length >= mark.length && mark.every((byte, at) => bytes[at] === byte);
  if (marked(0xff, 0xfe) || marked(0xfe, 0xff)) {
    const body = bytes.subarray(2);
    if (body.length % 2 !== 0) return null;
    return new StringDecoder('utf16le').end(marked(0xff, 0xfe) ? body : turnedPairs(body));
  }
  const body = marked(0xef, 0xbb, 0xbf) ? bytes.subarray(3) : bytes;
  const text = new StringDecoder('utf8').end(body);
  return text.split(String.fromCharCode(0xfffd)).length - 1 === encodedReplacements(body) ? text : null;
}
/** An error with a reason of the shell's, which `answered` hands to the page with its data. */
const refusedText = (message, reason) => Object.assign(new Error(message), { data: { reason } });
/**
 * Read a text file of the AI tools that the dialog of the system chose: a file of at most `TEXT_FILE_MOST` bytes, of UTF-8 or of
 * UTF-16 with its mark. Refused as `not_file`, `too_large` or `not_text` where it is not.
 */
async function readTextFile(file) {
  let handle;
  try {
    handle = await open(file, 'r');
    const details = await handle.stat();
    if (!details.isFile()) throw refusedText('What was chosen is not a file.', 'not_file');
    if (details.size > TEXT_FILE_MOST) throw refusedText('The file is larger than 16 MiB.', 'too_large');
    const bytes = await handle.readFile();
    // A file that grew after it was measured is held to the same bound.
    if (bytes.length > TEXT_FILE_MOST) throw refusedText('The file is larger than 16 MiB.', 'too_large');
    const text = textOfBytes(bytes);
    if (text === null) throw refusedText('The file is not text of UTF-8 or of UTF-16.', 'not_text');
    return text;
  } finally {
    await handle?.close();
  }
}
/**
 * The names of the SRT files that an export of `timeline` to a film named `stem` writes for the
 * subtitle tracks `chosen`, as the engine names them (`srt.rs`): in the order of the tracks, one is
 * `<stem>.srt`, more are `<stem>.<language, else name>.srt`, made safe and told apart by `-2`, `-3`.
 */
function srtNamesOf(timeline, chosen, stem) {
  const tracks = (Array.isArray(timeline?.tracks) ? timeline.tracks : [])
    .filter((track) => track?.kind === 'subtitle' && chosen.includes(track.id));
  if (tracks.length === 1) return [`${stem}.srt`];
  const safe = (label) => {
    const name = Array.from(String(label)).slice(0, 80)
      .map((ch) => (/[\u0000-\u001f\u007f-\u009f]/.test(ch) || '<>:"/\\|?*'.includes(ch) ? '_' : ch)).join('')
      .replace(/^[. ]+|[. ]+$/g, '');
    return name || 'subtitles';
  };
  const taken = new Set();
  return tracks.map((track) => {
    const label = safe(typeof track.language === 'string' && track.language ? track.language : track.name ?? '');
    let name = label;
    for (let suffix = 2; taken.has(name.toLowerCase()); suffix += 1) name = `${label}-${suffix}`;
    taken.add(name.toLowerCase());
    return `${stem}.${name}.srt`;
  });
}
/**
 * The endings of the files of subtitles that an export writes beside its film: `srt` where nothing
 * is asked of their format, as it always was; `srt` and `vtt` as `subtitle_formats` names them, and
 * none for subtitles that the film holds itself or that are burned into it.
 */
const sidecarEndingsOf = (options) => (options.subtitle_formats ?? ['srt']).filter((format) => format === 'srt' || format === 'vtt');
/**
 * The SRT and WebVTT files an export to `chosen` writes, by the timeline in the project of the engine (`names`;
 * null where the engine does not tell it, and then every `<stem>.*.srt` is taken to be one), and the
 * revision of the project that they were worked out at (`revision`, null where none was read), which
 * render.start is held to.
 */
async function srtFilesOf(open, chosen, options) {
  const endings = sidecarEndingsOf(options);
  if (options.subtitle_tracks.length === 0 || endings.length === 0) return { names: [], revision: null };
  try {
    const got = await open.session.call('project.get');
    const timeline = got?.project?.timelines?.find?.((each) => each?.id === options.timeline);
    const revision = Number.isSafeInteger(got?.revision) && got.revision >= 0 ? got.revision : null;
    return timeline
      // WebVTT is named as SRT is, but `.vtt` (`srt.rs`).
      ? { names: endings.flatMap((ending) => srtNamesOf(timeline, options.subtitle_tracks, path.parse(chosen).name).map((name) => `${name.slice(0, -'srt'.length)}${ending}`)), revision }
      : { names: null, revision: null };
  } catch {
    return { names: null, revision: null };
  }
}
/** How many times an export whose SRT names went stale before the engine took it is prepared again. */
const RENDER_TRIES = 3;
/**
 * The files in the folder of `chosen`, read without holding up the main process, where `chosen` is
 * there (Save As asked whether to replace it); null where it is not, or the folder cannot be read,
 * and then nothing is replaced.
 */
async function besideOf(chosen) {
  if (!existsSync(chosen)) return null;
  try { return (await readdir(path.dirname(chosen))).map(String); } catch { return null; }
}
/**
 * A name of a file as the file system of the system compares it: the volumes of Windows, and those
 * of macOS unless they were formatted otherwise, take two names that differ in the case of their
 * letters for one file, and those of macOS take the composed and the decomposed forms of a letter
 * (`é`, `e` and its accent) for one too.
 */
function sameName(text) {
  if (process.platform === 'darwin') return text.normalize('NFC').toLowerCase();
  return process.platform === 'win32' ? text.toLowerCase() : text;
}
/**
 * Whether an export to `chosen` may replace what is there, given the files of its folder (`there`,
 * see `besideOf`). Save As asked the user whether to replace the file that they chose (Windows asks
 * it of a file that is there), so a file that is there was confirmed. What the export would write
 * beside it was not asked of: an SRT of a subtitle track chosen (`srts`, the names that it writes;
 * null where they are not known, and any SRT of the film's name counts), the .mov of a ProRes
 * fallback, or a partial file. Where any of those is there, nothing is replaced, and `blocking` is
 * that file, which the export is refused for, as the engine refuses it without the dialog.
 */
function replacing(chosen, options, there, srts = null) {
  if (there === null) return { replace: false, blocking: null };
  const { dir, name, ext } = path.parse(chosen);
  const same = sameName;
  const stem = same(name);
  const beside = (file) => file === same(`${name}${ext}.part`)
    || (srts === null
      ? options.subtitle_tracks.length > 0 && file.startsWith(`${stem}.`)
        && sidecarEndingsOf(options).some((ending) => file.endsWith(`.${ending}`) || file.endsWith(`.${ending}.part`))
      : srts.some((srt) => file === same(srt) || file === same(`${srt}.part`)))
    || (options.codec !== 'prores' && same(ext) === '.mp4' && (file === `${stem}.mov` || file === `${stem}.mov.part`));
  const found = there.find((file) => beside(same(file)));
  return found === undefined ? { replace: true, blocking: null } : { replace: false, blocking: path.join(dir, found) };
}
/**
 * The pictures of watermarks that the user chose in the dialog for the project open in the studio
 * (`engine-watermark`), each under the name that the page was given for it: the page names a
 * picture by that name, and `engine-render` alone puts the file in its place.
 */
const WATERMARKS = new WeakMap();
let watermarkNumber = 0;
function keepWatermark(open, file) {
  const kept = WATERMARKS.get(open) ?? new Map();
  WATERMARKS.set(open, kept);
  watermarkNumber += 1;
  kept.set(`watermark-${watermarkNumber}`, file);
  return `watermark-${watermarkNumber}`;
}
/** The options of an export, the picture of its watermark the file that the user chose under the name that the page gives. */
function withWatermark(open, options) {
  const name = options.burn_in?.watermark?.image;
  if (name === undefined) return options;
  const file = WATERMARKS.get(open)?.get(name);
  if (file === undefined) throw new Error('Choose the picture of the watermark in the dialog.');
  return { ...options, burn_in: { ...options.burn_in, watermark: { ...options.burn_in.watermark, image: file } } };
}
/**
 * An export of each clip as a file of its own (`mode: "clips"`) to the folder of `chosen`: the file
 * chosen in Save As names the films and is not written itself, so Save As asked of none of them.
 * The engine says the files that the export would write (`render.files`), at a revision of the
 * project that render.start is held to. Where any of them is in the folder already, or a partial
 * file of one, the user is asked whether to replace them, told how many of how many: nothing is
 * replaced without that yes, and without it nothing is exported.
 */
async function renderClips(open, options, chosen, words) {
  const closed = { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
  const same = sameName;
  const folder = same(path.dirname(chosen));
  for (let tries = 1; ; tries += 1) {
    const said = await answered(open.session.call('render.files', { ...options, path: chosen }));
    if (studio !== open) return closed;
    if (!said.ok) return said;
    const files = Array.isArray(said.result?.files) ? said.result.files.filter((file) => typeof file === 'string' && path.isAbsolute(file)) : [];
    const revision = Number.isSafeInteger(said.result?.revision) && said.result.revision >= 0 ? said.result.revision : null;
    let listing = [];
    try { listing = (await readdir(path.dirname(chosen))).map((file) => same(String(file))); } catch { listing = []; }
    if (studio !== open) return closed;
    const there = files.filter((file) => same(path.dirname(file)) === folder
      && (listing.includes(same(path.basename(file))) || listing.includes(same(`${path.basename(file)}.part`))));
    if (there.length > 0) {
      const leaves = there.map((file) => path.basename(file));
      const answer = await dialog.showMessageBox(window, {
        type: 'warning', buttons: [words.replace, words.cancel], defaultId: 1, cancelId: 1, noLink: true,
        message: words.replaceFilms(there.length, files.length),
        detail: [...leaves.slice(0, 8), ...(leaves.length > 8 ? ['…'] : [])].join('\n'),
      });
      if (studio !== open) return closed;
      if (answer?.response !== 0) return { ok: true, result: { cancelled: true } };
    }
    const started = await answered(open.session.call('render.start', { ...options, path: chosen, replace: there.length > 0, ...(revision === null ? {} : { revision }) }));
    if (!started.ok && started.error.data?.reason === 'stale_revision' && revision !== null && tries < RENDER_TRIES && studio === open) continue;
    // The file that is shown for the export is the film that it is writing (`heardRender`), the first until then.
    if (started.ok && typeof started.result?.job === 'string' && !open.jobs.has(started.result.job)) open.jobs.set(started.result.job, { path: files[0] ?? chosen });
    return started;
  }
}
// --- The Deliver page (plan of phase 5, T11): the render queue and the render presets, where they name files. ---
/**
 * The folders that the user chose in the dialog for the films of the Deliver page, for the project
 * open in the studio, each under the name that the page was given for it (`folder-<n>`): the page
 * names a folder by that name, and is shown its path to read, which it cannot give back as one.
 */
const DELIVER_FOLDERS = new WeakMap();
let deliverFolderNumber = 0;
function keepDeliverFolder(open, folder) {
  const kept = DELIVER_FOLDERS.get(open) ?? new Map();
  DELIVER_FOLDERS.set(open, kept);
  for (const [name, one] of kept) if (one === folder) return name;
  deliverFolderNumber += 1;
  kept.set(`folder-${deliverFolderNumber}`, folder);
  return `folder-${deliverFolderNumber}`;
}
/**
 * The folder that jobs of the Deliver page render into: the one that the page names as the shell
 * named it, else one chosen now in the dialog of the system, which opens where the last was chosen
 * and else in the folder of the project. Null where the dialog was cancelled.
 */
async function deliverFolderOf(open, asked) {
  const named = typeof asked?.folder === 'string' ? DELIVER_FOLDERS.get(open)?.get(asked.folder) : undefined;
  if (named !== undefined) return { folder: asked.folder, path: named };
  // A name that the shell does not know (of another project, or of before the page was loaded again) names nothing: the dialog asks.
  const words = WORDS[spoken(asked?.language)];
  const result = await dialog.showOpenDialog(window, dialogOptions({
    title: words.chooseDeliverFolder, defaultPath: open.deliverFolder ?? path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..')),
    properties: ['openDirectory', 'createDirectory'],
  }));
  const chosen = result.canceled ? undefined : result.filePaths.find((one) => typeof one === 'string' && path.isAbsolute(one));
  if (chosen === undefined) return null;
  open.deliverFolder = chosen;
  return { folder: keepDeliverFolder(open, chosen), path: chosen };
}
/** The most characters of the name of a job of the queue, of the preset that it names, and of the name of its file before it is filled. */
const MOST_JOB_NAME = 200;
/**
 * A job of the render queue as the Deliver page asks for it: `options`, what `engine-render` takes
 * of an export and no more (`renderOptionsOf`, so that the page can ask nothing more of the queue
 * than of an export), `file`, the name of its file without its folder and its extension, which may
 * hold the variables of the queue (`{timeline}`), `extension`, one of those of the files that hold
 * its picture and its sound, whether it may replace a file that is there (`replace`, which the user
 * says of each job in the form), and its `name` and the name of its `preset`, to read. The folder
 * is the shell's: `leaf` is put into it.
 */
function deliverJobOf(open, given) {
  if (!plainOf(given) || !onlyOf(given, ['options', 'file', 'extension', 'replace', 'name', 'preset'])) throw new Error('A job of the render queue is its settings, the name of its file and its extension.');
  const options = withWatermark(open, renderOptionsOf(given.options));
  const file = given.file;
  // The name of a file, not a place: nothing that parts folders, no control, and neither `.` nor `..`.
  if (typeof file !== 'string' || file.trim().length === 0 || file.length > MOST_JOB_NAME || /[/\\\u0000-\u001f]/.test(file) || /^\.+$/.test(file.trim())) {
    throw new Error('The name of the file of a job is a name, of 1 to 200 characters, in no folder.');
  }
  if (typeof given.extension !== 'string' || !renderExtensionsOf(options).includes(given.extension)) throw new Error('No file of that kind holds this picture with this sound.');
  if (given.replace !== undefined && typeof given.replace !== 'boolean') throw new Error('Whether a job replaces a file that is there is true or false.');
  const read = (value, what) => {
    if (value === undefined) return {};
    if (typeof value !== 'string' || value.length === 0 || value.length > MOST_JOB_NAME) throw new Error(`The ${what} of a job is of 1 to 200 characters.`);
    return { [what]: value };
  };
  return {
    settings: given.replace === true ? { ...options, replace: true } : options,
    leaf: `${file}.${given.extension}`,
    said: { ...read(given.name, 'name'), ...read(given.preset, 'preset') },
  };
}
/**
 * A preset that the page saves: its settings hold no path, and of what is burned in no picture of
 * a watermark. A preset is of no one export and of no one computer (PROTOCOL.md, Render presets):
 * it may keep a line of data and a watermark of text, but the picture of a watermark is a file,
 * which the page names only as the shell named it for one export (`watermark-<n>`), and that name
 * is worth nothing in a preset. Everything else of the settings is the engine's to check.
 */
function renderPresetOfThePage(params) {
  const settings = params?.settings;
  if (settings === undefined) return;
  if (!plainOf(settings) || settings.path !== undefined) throw new Error('A preset of the page holds no path and no picture of a watermark.');
  const burn = settings.burn_in;
  if (burn === undefined) return;
  const mark = plainOf(burn) ? burn.watermark : null;
  if (mark === null || (mark !== undefined && (!plainOf(mark) || Object.hasOwn(mark, 'image')))) {
    throw new Error('A preset of the page holds no path and no picture of a watermark.');
  }
}
/** The words that the `hdr` of the preview of HDR Vivid may hold: the choices of its light, its statistics and its curve. */
const HDR_CHOICES = ['measure', 'frame', 'scene', 'display', 'base', 'given'];
/**
 * `render.hdr.preview` as the page asks for it: a timeline and a frame, how the frame is drawn,
 * and the `hdr` whose `vivid` is looked at. It names no file, and nothing in it can: only the
 * fields that the method takes, and within `hdr` only numbers, truths, the words of its choices,
 * and lists and objects of them, 400 values at the most. Whether a number of a set is one that its
 * field holds is the engine's to say: it tells it wrong at its field, which is what the panel
 * shows, so none is refused here for its range.
 */
function hdrPreviewOfThePage(params) {
  const wrong = () => new Error('The preview of HDR Vivid takes a timeline, a frame, and numbers and choices of HDR.');
  if (!plainOf(params) || !onlyOf(params, ['timeline', 'frame', 'height', 'scene', 'targets', 'points', 'hdr'])) throw wrong();
  if (typeof params.timeline !== 'string' || params.timeline.length === 0 || params.timeline.length > 200) throw wrong();
  if (!wholeOf(params.frame, 0, Number.MAX_SAFE_INTEGER)) throw wrong();
  if (params.height !== undefined && !wholeOf(params.height, 16, 2160)) throw wrong();
  if (params.points !== undefined && !wholeOf(params.points, 2, 257)) throw wrong();
  if (params.scene !== undefined && typeof params.scene !== 'boolean') throw wrong();
  if (params.targets !== undefined && !(Array.isArray(params.targets) && params.targets.length <= 4 && params.targets.every((nits) => typeof nits === 'number' && Number.isFinite(nits)))) throw wrong();
  if (params.hdr === undefined) return;
  if (!plainOf(params.hdr) || !onlyOf(params.hdr, ['light', 'vivid'])) throw wrong();
  let values = 0;
  const look = (value, depth) => {
    values += 1;
    if (values > 400 || depth > 6) throw wrong();
    if (value === undefined || typeof value === 'boolean' || (typeof value === 'number' && Number.isFinite(value)) || HDR_CHOICES.includes(value)) return;
    if (Array.isArray(value)) { for (const each of value) look(each, depth + 1); return; }
    if (plainOf(value)) { for (const each of Object.values(value)) look(each, depth + 1); return; }
    throw wrong();
  };
  look(params.hdr, 0);
}
/**
 * Look through a transaction of the page: it may name no file. Media is added only from files that
 * the user chose in the dialog (`media.import`), and a proxy is set only by the engine, which makes
 * it: the engine opens the file that a path names, and deletes a proxy that it cannot read.
 */
function transactionOfThePage(params) {
  const ops = params?.ops;
  if (!Array.isArray(ops)) throw new Error('A transaction of the page is a list of operations.');
  for (const op of ops) {
    if (op === null || typeof op !== 'object' || Array.isArray(op)) throw new Error('An operation is an object.');
    if (op.op === 'relink_media') throw new Error('Relink media only through the file dialog.');
    if (op.op === 'add_media') throw new Error('The page adds no media itself: media is imported from files that are chosen in the dialog.');
    // Whether media is a still picture is a fact of its file, which the engine found as it imported
    // it (or a project made before told); the page does not change it.
    if (op.op === 'set_media' && op.still !== undefined) throw new Error('The page does not say whether media is a still picture: the engine knows it from the file.');
    // Its size, turn and mirror too: the engine reads them again from the file when asked (media.refresh).
    if (op.op === 'set_media' && ['width', 'height', 'rotation', 'mirror'].some(field => op[field] !== undefined)) {
      throw new Error('The page does not set the size, turn or mirror of the picture of media: the engine reads them from the file.');
    }
    if (op.op === 'set_proxy' && op.proxy !== null && op.proxy !== undefined) {
      throw new Error('The page sets no proxy: the engine makes them. It may only take one away.');
    }
    // Nor the file that Super Scale made of media, which names a file (spec of the video AI round, §4.2): the engine makes it too.
    if (op.op === 'set_media_ai' && op.scaled !== null && op.scaled !== undefined) {
      throw new Error('The page sets no file of Super Scale: the engine makes them. It may only take one away.');
    }
  }
}
/**
 * A comparison of the viewer that the page asks for: its references name stills by their ids and
 * the timeline by its clips and frames, never a file, which the engine would read.
 */
function comparisonOfThePage(params) {
  const references = [params?.reference, ...(Array.isArray(params?.items) ? params.items : [])];
  for (const reference of references) {
    if (reference !== null && typeof reference === 'object' && Object.hasOwn(reference, 'path')) {
      throw new Error('The page names a still of the Gallery by its id, not a file.');
    }
  }
}
/**
 * What the page is answered of a request to the engine: the result, or the error as the engine
 * gave it, with its code and data, which an error thrown to the page would lose.
 */
function answered(asking) {
  return asking.then(
    (result) => ({ ok: true, result }),
    (error) => ({ ok: false, error: { code: error?.code ?? null, message: error?.message ?? String(error), data: error?.data ?? null } }),
  );
}
/**
 * Another command of the program, such as `setup --list`, made from the command of the service
 * process. Null where there is none to make it from: in a replay, or where the command does not serve.
 */
function programCommand(words) {
  const config = serviceCommand();
  const serves = config.args.indexOf('serve');
  if (config.mode !== 'service' || serves < 0) return null;
  // What follows `serve` was meant for serving, such as a profile.
  return { executable: config.executable, args: [...config.args.slice(0, serves), ...words], env: config.env };
}
// What is written through the setup program, one write after the other.
let writing = Promise.resolve();
let voiceWriting = Promise.resolve();
function writeVoice(write) {
  const turn = voiceWriting.then(write);
  voiceWriting = turn.then(() => undefined, () => undefined);
  return turn;
}
/**
 * Have the setup program write something once all that was asked to be written before is
 * written. A write reads all that is stored and writes it back, so two at once would lose what
 * one of them wrote. A write that fails holds up none after it.
 */
function inTurn(write) {
  const turn = writing.then(write);
  writing = turn.then(() => undefined, () => undefined);
  return turn;
}
/**
 * Run a command of the program in a form that asks nothing, such as `setup --list`, and return
 * the document that it answers with.
 *
 * What it is given goes to its standard input and nowhere else: not to its command line, not
 * into its environment, not into a file. That is how a key reaches it. Of what it writes, so
 * many characters are read at most.
 */
async function runProgram(words, input = '', most = SETUP_OUTPUT_MOST, options = {}) {
  if (askingLoginShell) await askingLoginShell;
  if (options.signal?.aborted) throw new Error('The Studio project was closed.');
  const command = programCommand(words);
  if (!command) throw new Error(NO_SETUP);
  return new Promise((resolve, reject) => {
    const child = spawn(command.executable, command.args, {
      cwd: options.cwd ?? app.getPath('home'), env: { ...command.env, ...options.env }, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'],
    });
    const decoder = new StringDecoder('utf8');
    let written = '';
    let over = false;
    let done = false;
    const settle = (act, value) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      options.signal?.removeEventListener('abort', abort);
      act(value);
    };
    const abort = () => { killTree(child); settle(reject, new Error('The Studio project was closed.')); };
    const timer = options.timeout === null ? null : setTimeout(() => {
      killTree(child);
      settle(reject, new Error(options.timeout ? 'The program did not end in time.' : 'The setup program did not end in time.'));
    }, options.timeout ?? SETUP_MS);
    options.signal?.addEventListener('abort', abort, { once: true });
    child.stdout.on('data', (chunk) => {
      if (over) return;
      written += decoder.write(chunk);
      if (written.length > most) {
        over = true;
        written = '';
      }
    });
    // What a person would be shown. It is taken so that the program is not held up, and kept nowhere.
    child.stderr.on('data', () => {});
    // A program that ended before it read is told of by how it ended.
    child.stdin.on('error', () => {});
    child.on('error', (error) => settle(reject, new Error(`The setup program could not be started: ${error.message}`)));
    child.on('close', () => {
      if (over) {
        settle(reject, new Error('The setup program wrote more than is read.'));
        return;
      }
      let document = null;
      try { document = JSON.parse((written + decoder.end()).trim().split('\n').at(-1)); } catch { /* It wrote no document. */ }
      if (document === null || typeof document !== 'object' || Array.isArray(document)) {
        settle(reject, new Error('The setup program did not answer with a document.'));
      } else {
        settle(resolve, document);
      }
    });
    // Its input is closed after what it is given, so that it waits for nothing more.
    child.stdin.end(input);
  });
}
/** The folder of the project that the service of the moment works in, or null where none runs or it replays. */
function projectOfTheService() {
  // The service of the project is gone once there is another service, or none.
  return serviceProject?.child === service && serviceProject.mode === 'service' ? serviceProject.cwd : null;
}
/**
 * Hold files that the user chose or dropped, each where it is a file and not too large. Returns
 * what the page is told: the files that are held, by id, name and size, and the names of the
 * others with why they are not. How many go with one message, the page sees to.
 */
async function attach(paths) {
  const attached = [];
  const refused = [];
  for (const chosen of paths) {
    const name = path.basename(chosen);
    let found;
    try {
      found = await stat(chosen);
    } catch {
      refused.push({ name, why: 'gone' });
      continue;
    }
    if (!found.isFile()) refused.push({ name, why: 'notAFile' });
    else if (found.size > ATTACHMENT_MOST_BYTES) refused.push({ name, why: 'tooBig' });
    else if (attachments.size >= ATTACHMENTS_HELD_MOST) refused.push({ name, why: 'tooMany' });
    else {
      const id = `attachment-${++attachmentNumber}`;
      attachments.set(id, { path: chosen, name, size: found.size });
      attached.push({ id, name, size: found.size });
    }
  }
  return { attached, refused };
}
/** The kinds of picture that the page is shown, by the ending of the file, and how large one may be to be shown. */
const SHOWN_PICTURES = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', bmp: 'image/bmp', avif: 'image/avif' };
const PICTURE_SHOWN_MOST = 8 * 1024 * 1024;
/**
 * A picture as an address of its own data, for the page is shown nothing from a file. Null where
 * it is of no kind that is shown, too large, or not there.
 */
async function pictureOf(file) {
  const kind = SHOWN_PICTURES[path.extname(file).slice(1).toLowerCase()];
  if (kind === undefined) return null;
  let handle;
  try {
    handle = await open(file, 'r');
    const details = await handle.stat();
    if (!details.isFile() || details.size > PICTURE_SHOWN_MOST) return null;
    const bytes = await handle.readFile();
    // A file that grew after it was measured is held to the same bound.
    if (bytes.length > PICTURE_SHOWN_MOST) return null;
    // Decode only the bytes read from the approved handle. Keep the original for unsupported formats.
    try {
      const picture = nativeImage.createFromBuffer(bytes);
      const { width, height } = picture.getSize();
      if (Math.max(width, height) > 320) {
        const small = picture.resize(width >= height ? { width: 320 } : { height: 320 });
        if (!small.isEmpty()) return small.toDataURL();
      }
    } catch { /* The renderer may support more image formats. */ }
    return `data:${kind};base64,${bytes.toString('base64')}`;
  } catch {
    return null;
  } finally {
    await handle?.close().catch(() => undefined);
  }
}
/** The name of the folder that the files of one message are kept in: when they were sent, to the second. */
function sentAt(date) {
  const two = (number) => String(number).padStart(2, '0');
  return `${date.getFullYear()}${two(date.getMonth() + 1)}${two(date.getDate())}-`
    + `${two(date.getHours())}${two(date.getMinutes())}${two(date.getSeconds())}`;
}
/**
 * Copy a file into a folder under its name, or under the name with a number where one of that name
 * is there already. What cannot be seen, such as the end of a line, is no part of the name: the
 * message names each file on a line of its own. Returns the name that it has there.
 */
async function copiedInto(folder, file) {
  const name = file.name.replace(/[\u0000-\u001f\u007f]/g, '_');
  const dot = name.lastIndexOf('.');
  const [stem, ending] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ''];
  for (let number = 1; number <= ATTACHMENTS_HELD_MOST; number += 1) {
    const taken = number === 1 ? name : `${stem} (${number})${ending}`;
    try {
      await copyFile(file.path, path.join(folder, taken), constants.COPYFILE_EXCL);
      return taken;
    } catch (error) {
      if (error?.code !== 'EEXIST') throw error;
    }
  }
  throw new Error(`There is no name left for ${file.name}.`);
}
/**
 * Where the shell asks which version is the newest: GitHub, in a package. From source it asks
 * only where the environment names another address, which the walks through the window use,
 * and nowhere otherwise.
 */
function releasesFeed() {
  if (app.isPackaged) return RELEASES;
  const named = process.env.CLAVILUX_UPDATE_FEED;
  return typeof named === 'string' && /^https?:\/\/\S+$/.test(named) ? named : null;
}
/** The numbers of a version as a release names it, with what goes before them, or null for no such version. */
function versionOf(text, before = '') {
  const found = typeof text === 'string' ? new RegExp(`^${before}(\\d{1,6})\\.(\\d{1,6})\\.(\\d{1,6})$`).exec(text) : null;
  return found ? found.slice(1).map(Number) : null;
}
/** Whether one version comes after another. */
function later(one, other) {
  for (let at = 0; at < 3; at += 1) if (one[at] !== other[at]) return one[at] > other[at];
  return false;
}
/**
 * Ask GitHub which release of the desktop application is the newest. Returns what the page is
 * told: the version that comes after the one that runs, with the page of its release, or none,
 * or why it is not known. A release of the program alone, a draft, one that is tried before it
 * is released and a tag of any other shape are not releases of the application.
 */
async function newerRelease(feed) {
  const none = { newer: null, page: null, failure: null };
  const failed = (failure) => ({ ...none, failure });
  let response;
  let text;
  try {
    releasesSession ??= session.fromPartition(RELEASES_PARTITION);
    response = await releasesSession.fetch(feed, {
      headers: { Accept: 'application/vnd.github+json', 'User-Agent': `Clavilux/${app.getVersion()}` },
      signal: AbortSignal.timeout(UPDATE_MS),
    });
    // GitHub turns away who asks too often, for an hour at most.
    if (response.status === 403 || response.status === 429) return failed('busy');
    if (!response.ok) return failed('unreadable');
    text = await response.text();
  } catch {
    return failed('network');
  }
  let releases = null;
  try { releases = text.length > UPDATE_OUTPUT_MOST ? null : JSON.parse(text); } catch { /* No list, as below. */ }
  if (!Array.isArray(releases)) return failed('unreadable');
  let newest = null;
  for (const release of releases) {
    if (release === null || typeof release !== 'object' || release.draft !== false || release.prerelease !== false) continue;
    const version = versionOf(release.tag_name, 'desktop-v');
    if (version !== null && (newest === null || later(version, newest))) newest = version;
  }
  const running = versionOf(app.getVersion());
  if (newest === null || running === null || !later(newest, running)) return none;
  const newer = newest.join('.');
  return { newer, page: `${RELEASE_PAGE}${newer}`, failure: null };
}
/** The names of the services in what `setup --list` answered, and the pages on which their keys are made. */
function namesAndPages(list) {
  const services = Array.isArray(list?.services) ? list.services : [];
  const text = (value) => (typeof value === 'string' && value ? [value] : []);
  return {
    names: services.flatMap((service) => text(service?.name)),
    pages: services.flatMap((service) => text(service?.key_page)),
  };
}
/** Where the user keeps pets of their own, and the file in which the service process tells what its task does. */
const userPets = () => path.join(app.getPath('userData'), 'pets');
const petStateFile = () => path.join(app.getPath('userData'), 'pet-state.json');
/** The pets that can be chosen: those that come with the application, and those of the user. */
function petList(rejected) {
  return pets.listPets([{ folder: petsBuiltIn, origin: 'builtin' }, { folder: userPets(), origin: 'user' }], rejected);
}
/** The pet that was chosen, or the first one where that one is gone, or none. */
function chosenPet() {
  const all = petList();
  return all.find((one) => one.key === preferences.pet) ?? all[0] ?? null;
}
/** What the window of the pet is given of a pet: its picture and the rows that its package names. */
function petSheet() {
  const pet = chosenPet();
  if (!pet) return null;
  try {
    return { sheet: pets.sheetOf(pet), animations: pet.animations, name: pet.name };
  } catch {
    return null;
  }
}
function tellPet(channel, value) {
  if (petWindow && !petWindow.isDestroyed() && !petWindow.webContents.isDestroyed()) petWindow.webContents.send(channel, value);
}
/** Show the pet, where it stood last, over the other windows. */
function visiblePetPosition(at) {
  if (!at) return {};
  const displays = screen.getAllDisplays?.() ?? [];
  const visible = displays.some(({ workArea: a }) => at.x + PET_SIZE.width / 2 >= a.x &&
    at.x + PET_SIZE.width / 2 < a.x + a.width && at.y + PET_SIZE.height / 2 >= a.y &&
    at.y + PET_SIZE.height / 2 < a.y + a.height);
  return visible || !displays.length ? at : {};
}
function openPet() {
  if (petWindow) return;
  const opened = new BrowserWindow({
    ...PET_SIZE, ...visiblePetPosition(preferences.petAt), transparent: true, frame: false, resizable: false, minimizable: false,
    maximizable: false, fullscreenable: false, skipTaskbar: true, alwaysOnTop: true, hasShadow: false, show: false,
    backgroundColor: '#00000000', title: 'Clavilux',
    webPreferences: { preload: path.join(__dirname, 'pet-preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true },
  });
  petWindow = opened;
  opened.setMenuBarVisibility(false);
  if (process.platform === 'darwin') {
    // On macOS a window kept on top stays on the desktop where it opened, and a window in full screen, such as the main one,
    // has a desktop of its own: the pet is on each, over that window too, as on Windows it stays over a window in full screen.
    // The Dock is not hidden for it, which Electron does unless it is told not to. And the menu Window does not list it
    // beside the main window, whose title it bears.
    opened.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true, skipTransformProcessType: true });
    opened.excludedFromShownWindowsMenu = true;
  }
  closeToTheWorld(opened);
  opened.once('ready-to-show', () => opened.showInactive());
  opened.once('closed', () => { if (petWindow === opened) stopLooking(); });
  void opened.loadFile(petPath);
  lookAtTask();
  petLooking = setInterval(lookAtTask, PET_LOOK_MS);
}
function stopLooking() {
  petWindow = null;
  petDrag = null;
  clearInterval(petLooking);
  petLooking = null;
}
function closePet() {
  const opened = petWindow;
  stopLooking();
  if (opened && !opened.isDestroyed()) opened.destroy();
}
/** Whether a process is there: one that is somebody else's is there too. */
function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error?.code === 'EPERM';
  }
}
/**
 * Look at what the service process wrote of its task, and tell the pet where that changed, with
 * what it says in its bubble in the language of the page. That the task is done is said where the
 * window is not looked at.
 */
function lookAtTask() {
  let text = null;
  try { text = readFileSync(petStateFile(), 'utf8'); } catch { /* No task has been told of yet. */ }
  const told = pets.stateOf(text, alive);
  if (!told) return;
  const words = trayWords();
  const bubble = told.state === 'waiting' ? words.petWaiting(told.label)
    : told.state === 'failed' ? words.petFailed
      : told.state === 'done' && !window?.isFocused() ? words.petDone : '';
  if (told.state === petShown.state && told.label === petShown.label && bubble === petShown.bubble) return;
  petShown = { ...told, bubble };
  tellPet('clavilux-pet:shown', petShown);
}
function installHandlers() {
  ipcMain.handle('clavilux:select-folder', async (event, asked) => {
    checkSender(event);
    // The page names its language and nothing more: the words of the dialog are the shell's own.
    const title = WORDS[spoken(asked?.language)].chooseFolder;
    // A folder can be made there for a new project: the dialog of macOS lets one be made only where it is asked to, and that
    // of Windows always does.
    const result = await dialog.showOpenDialog(window, dialogOptions({ title, properties: ['openDirectory', 'createDirectory'] }));
    if (result.canceled || !result.filePaths[0]) return null;
    const cwd = realpathSync(result.filePaths[0]);
    if (!statSync(cwd).isDirectory()) throw new Error('The selected path is not a folder.');
    const key = directoryKey(cwd);
    approvedDirectories.add(key);
    remember(cwd, key);
    return cwd;
  });
  ipcMain.handle('clavilux:recent-projects', (event) => {
    checkSender(event);
    return preferences.recent.filter(isFolder).map((folder) => ({ path: folder, name: path.basename(folder) }));
  });
  ipcMain.handle('clavilux:open-recent', (event, asked) => {
    checkSender(event);
    // Only a folder that the user chose in the dialog at an earlier time, and that the shell wrote down then.
    const wanted = typeof asked === 'string' ? directoryKey(asked) : null;
    const kept = wanted === null ? undefined : preferences.recent.find((known) => directoryKey(known) === wanted);
    if (kept === undefined) throw new Error('That folder is not among the recent projects.');
    const cwd = realpathSync(kept);
    // The key of the folder that was kept is the one that was asked for.
    const key = directoryKey(cwd);
    if (key !== wanted) throw new Error('That folder leads somewhere else than when it was chosen.');
    if (!statSync(cwd).isDirectory()) throw new Error('The selected path is not a folder.');
    approvedDirectories.add(key);
    remember(cwd, key);
    return cwd;
  });
  ipcMain.handle('clavilux:forget-recent', (event, asked) => {
    checkSender(event);
    // The folder is only taken off the list: nothing of it is touched, and it can be chosen again.
    if (typeof asked !== 'string') return;
    const wanted = directoryKey(asked);
    const left = preferences.recent.filter((known) => directoryKey(known) !== wanted);
    if (left.length === preferences.recent.length) return;
    preferences.recent = left;
    keepPreferences();
  });
  ipcMain.handle('clavilux:same-folder', (event, one, other) => {
    checkSender(event);
    // Whether two paths name one folder, as the shell takes them (`directoryKey`). On macOS the disk says it, which the page
    // cannot ask: a volume takes two names that differ in the case of their letters for one, unless it tells the cases apart.
    if (typeof one !== 'string' || typeof other !== 'string') throw new Error('Those are no two folders to compare.');
    return directoryKey(one) === directoryKey(other);
  });
  ipcMain.handle('clavilux:start', async (event, options) => {
    checkSender(event);
    // Validate before queueing so an unapproved request cannot stop a running project.
    approvedDirectory(options);
    return enqueueService(() => startServiceIn(() => approvedDirectory(options), [], true));
  });
  ipcMain.handle('clavilux:start-chat', async (event) => {
    checkSender(event);
    // A conversation that belongs to no project, in the folder that the shell names for it. Its
    // agent changes nothing there: the profile chat gives it no tool for that.
    return enqueueService(() => startServiceIn(() => {
      const folder = chatFolder();
      mkdirSync(folder, { recursive: true });
      return folder;
    }, ['--profile', 'chat']));
  });
  ipcMain.on('clavilux:send', (event, line) => {
    try {
      checkSender(event);
      if (typeof line !== 'string' || /[\r\n]/.test(line)) throw new Error('Each protocol message must occupy one line.');
      if (!service?.stdin.writable) throw new Error('Service is not connected.');
      service.stdin.write(`${line}\n`, 'utf8');
    } catch (error) { tell('clavilux:closed', error.message); }
  });
  ipcMain.handle('clavilux:stop', async (event) => {
    checkSender(event);
    await enqueueService(stopService);
    if (exiting) finishWindowClose();
  });
  ipcMain.handle('clavilux:keep-open', (event) => {
    checkSender(event);
    clearTimeout(closeTimer);
    exiting = false;
    reopenOnQuit = false;
    quitting = false;
    showWindow();
  });
  ipcMain.handle('clavilux:close-after-runs', (event) => {
    checkSender(event);
    quitting = true;
    requestWindowClose();
  });
  // Closing was called off for workflows that go on in the tray: nothing is closing any more,
  // and a later close, from the window or from the tray, asks the page again.
  ipcMain.handle('clavilux:to-tray', (event) => {
    checkSender(event);
    clearTimeout(closeTimer);
    exiting = false;
    reopenOnQuit = false;
    quitting = false;
    toTray();
  });
  ipcMain.handle('clavilux:local-music', async (event) => {
    checkSender(event);
    const musicPath = path.join(realpathSync(app.getPath('userData')), 'music', 'somnias-a-luna.m4a');
    let file;
    try {
      if (directoryKey(await realpath(musicPath)) !== directoryKey(musicPath)) {
        throw new Error('The default music file must stay in the application music folder.');
      }
      file = await open(musicPath, 'r');
      const details = await file.stat();
      if (!details.isFile() || details.size > 64 * 1024 * 1024) throw new Error('The default music file is too large or is not a file.');
      const bytes = await file.readFile();
      return { name: 'Somnias a Luna', mimeType: 'audio/mp4', bytes: bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) };
    } catch (error) {
      if (error.code === 'ENOENT') return null;
      throw error;
    } finally { await file?.close(); }
  });
  ipcMain.on('clavilux:edit-native', (event, method) => {
    checkSender(event);
    if (['cut', 'copy', 'paste', 'delete', 'selectAll', 'undo', 'redo'].includes(method)) event.sender[method]();
  });
  ipcMain.handle('clavilux:zoom', (event, change) => {
    checkSender(event);
    if ([-1, 0, 1].includes(change)) stepZoom(change);
    return { chosen: preferences.zoom, actual: zoomWanted() };
  });
  ipcMain.handle('clavilux:set-theme', (event, theme) => {
    checkSender(event);
    // One of the two, or a theme of the user's own whose file can be used now.
    const look = lookOfChoice(theme);
    if (look === null) throw new Error('Unknown application theme.');
    showBar(barOf(look));
    themeLook = look;
    tellScopesContext();
    // The next start opens in this theme, before the page has read anything.
    if (preferences.theme !== theme) {
      preferences.theme = theme;
      keepPreferences();
    }
  });
  ipcMain.handle('clavilux:themes', (event) => {
    checkSender(event);
    watchThemesFolder();
    return { folder: themesFolder(), themes: themeFiles.listThemes(themesFolder()) };
  });
  // The bar of the window while a theme is being made: what the page shows of it, in hex, and nothing else.
  ipcMain.handle('clavilux:theme-preview', (event, asked) => {
    checkSender(event);
    const color = solidOf(asked?.color);
    const symbolColor = solidOf(asked?.symbolColor);
    if (color === null || symbolColor === null) throw new Error('The bar of the window takes colours in hex.');
    showBar({ color, symbolColor, height: titleBarThemes.moonveil.height });
  });
  ipcMain.handle('clavilux:theme-save', (event, asked) => {
    checkSender(event);
    const theme = themeFiles.checkedTheme(asked);
    const folder = themesFolder();
    // A theme that is new is given a file of its own; one that was edited keeps its file.
    const id = asked.id === null || asked.id === undefined ? themeFiles.newId(folder, theme.name) : asked.id;
    themeFiles.writeTheme(folder, id, theme);
    return { id, usable: true, ...theme, problems: [] };
  });
  // A theme that is deleted goes to the trash of the system, from where it can be taken back.
  ipcMain.handle('clavilux:theme-delete', async (event, id) => {
    checkSender(event);
    await shell.trashItem(themeFiles.fileOf(themesFolder(), id));
  });
  // A file that the user chose is read as a theme, and kept in the folder as the application writes a theme.
  ipcMain.handle('clavilux:theme-import', async (event, asked) => {
    checkSender(event);
    const words = WORDS[spoken(asked?.language)];
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words.importTheme, properties: ['openFile'],
      filters: [{ name: words.themeFiles, extensions: ['json'] }, { name: words.allFiles, extensions: ['*'] }],
    }));
    const chosen = result.canceled ? undefined : result.filePaths.find((file) => typeof file === 'string' && path.isAbsolute(file));
    if (chosen === undefined) return null;
    const read = themeFiles.readThemeAt(chosen) ?? { usable: false, why: 'unreadable' };
    if (!read.usable) return { imported: false, why: read.why };
    const folder = themesFolder();
    const id = themeFiles.newId(folder, read.name);
    themeFiles.writeTheme(folder, id, read);
    return { imported: true, id, name: read.name, problems: read.problems };
  });
  // A theme of the folder is written where Save As says, as the application writes a theme.
  ipcMain.handle('clavilux:theme-export', async (event, asked) => {
    checkSender(event);
    const found = themeFiles.readTheme(themesFolder(), asked?.id);
    if (!found?.usable) throw new Error('That theme cannot be used, and is not exported.');
    const words = WORDS[spoken(asked?.language)];
    const chosen = await dialog.showSaveDialog(window, dialogOptions({
      title: words.exportTheme, defaultPath: `${found.id}.json`,
      filters: [{ name: words.themeFiles, extensions: ['json'] }],
      properties: ['showOverwriteConfirmation'],
    }));
    if (chosen.canceled) return false;
    if (typeof chosen.filePath !== 'string' || !path.isAbsolute(chosen.filePath)) throw new Error('Choose a whole path in Save As.');
    themeFiles.writeThemeAt(chosen.filePath, found);
    return true;
  });
  ipcMain.handle('clavilux:theme-folder', async (event) => {
    checkSender(event);
    themeFiles.makeFolder(themesFolder());
    const failed = await shell.openPath(themesFolder());
    if (failed) throw new Error(failed);
  });
  ipcMain.handle('clavilux:pets', (event) => {
    checkSender(event);
    const chosen = chosenPet();
    const rejected = [];
    return {
      rejected, on: preferences.petOn, chosen: chosen?.key ?? null,
      pets: petList(rejected).map(({ key, name, description, origin }) => ({ key, name, description, origin })),
      folder: userPets(), stateFile: petStateFile(),
    };
  });
  ipcMain.handle('clavilux:set-pet', (event, asked) => {
    checkSender(event);
    if (typeof asked?.on === 'boolean') preferences.petOn = asked.on;
    if (typeof asked?.chosen === 'string' && petList().some((one) => one.key === asked.chosen)) {
      preferences.pet = asked.chosen;
      tellPet('clavilux-pet:sheet', petSheet());
    }
    keepPreferences();
    if (preferences.petOn) openPet();
    else closePet();
  });
  // Whether the agent of a project may use the tools of video and photo, and whether the service of a project that runs now
  // was started with them (null where none runs, or a chat does): a change counts from the next start of the service.
  const videoTools = () => ({
    on: preferences.videoTools,
    now: serviceProject?.child === service && service !== null && serviceProject.video !== null ? serviceProject.video : null,
  });
  ipcMain.handle('clavilux:video-tools', (event) => {
    checkSender(event);
    return videoTools();
  });
  ipcMain.handle('clavilux:set-video-tools', (event, on) => {
    checkSender(event);
    // Only a yes is a yes.
    const wanted = on === true;
    if (preferences.videoTools !== wanted) {
      preferences.videoTools = wanted;
      keepPreferences();
    }
    return videoTools();
  });
  // Whether the engine brings the DirectX Shader Compiler, what the user chose of its terms (null: not asked yet), and the terms
  // to show where it brings it. Until they are accepted, engines compile their shaders with FXC; a choice counts from the next
  // start of an engine.
  const dxcState = () => {
    const brought = dxcBrought();
    return { brought, choice: preferences.dxc, terms: brought ? dxcTerms() : null };
  };
  ipcMain.handle('clavilux:dxc', (event) => {
    checkSender(event);
    return dxcState();
  });
  ipcMain.handle('clavilux:set-dxc', (event, choice) => {
    checkSender(event);
    if (choice !== 'accepted' && choice !== 'declined') throw new Error('The terms of the DirectX Shader Compiler can only be accepted or declined.');
    if (preferences.dxc !== choice) {
      preferences.dxc = choice;
      keepPreferences();
    }
    return dxcState();
  });
  ipcMain.handle('clavilux:open-pets-folder', async (event) => {
    checkSender(event);
    mkdirSync(userPets(), { recursive: true });
    const failed = await shell.openPath(userPets());
    if (failed) throw new Error(failed);
  });
  // The settings of workflows, which the service reads when it starts. The page names no file.
  ipcMain.handle('clavilux:workflow-settings', async (event) => {
    checkSender(event);
    return readWorkflowSettings();
  });
  ipcMain.handle('clavilux:set-workflow-settings', async (event, settings) => {
    checkSender(event);
    return writeWorkflowSettings(settings);
  });
  ipcMain.handle('clavilux-pet:ready', (event) => {
    checkPetSender(event);
    return { pet: petSheet(), shown: petShown };
  });
  ipcMain.on('clavilux-pet:pass-through', (event, ignore) => {
    checkPetSender(event);
    if (petWindow && !petWindow.isDestroyed() && !petDrag) {
      petWindow.setIgnoreMouseEvents(ignore === true, { forward: true });
    }
  });
  ipcMain.handle('clavilux-pet:click', (event) => {
    checkPetSender(event);
    showWindow();
  });
  ipcMain.handle('clavilux-pet:drag', (event, phase) => {
    checkPetSender(event);
    if (phase === 'start') {
      petDrag = { cursor: screen.getCursorScreenPoint(), at: petWindow.getPosition() };
      return;
    }
    if (!petDrag || (phase !== 'move' && phase !== 'end')) return;
    const cursor = screen.getCursorScreenPoint();
    const x = petDrag.at[0] + cursor.x - petDrag.cursor.x;
    const y = petDrag.at[1] + cursor.y - petDrag.cursor.y;
    petWindow.setPosition(x, y);
    if (phase === 'end') {
      petDrag = null;
      preferences.petAt = { x, y };
      keepPreferences();
    }
  });
  ipcMain.handle('clavilux-pet:menu', (event) => {
    checkPetSender(event);
    const words = trayWords();
    Menu.buildFromTemplate([
      { label: words.open, click: showWindow },
      { label: words.hidePet, click: () => { preferences.petOn = false; keepPreferences(); closePet(); tell('clavilux:pet', { on: false }); } },
    ]).popup({ window: petWindow });
  });
  ipcMain.handle('clavilux:set-language', (event, language) => {
    checkSender(event);
    if (typeof language !== 'string' || !Object.hasOwn(WORDS, language)) throw new Error('Unknown language of the page.');
    // The menu of the tray speaks it, and on macOS the menu of the application, also at the next start before the page has said it.
    const assistantLanguage = assistantLanguageOf(language);
    let changed = preferences.language !== language;
    for (const assistant of Object.values(assistants)) {
      const field = `${assistant.kind}Language`;
      if (preferences[field] !== assistantLanguage) changed = true;
      preferences[field] = assistantLanguage;
    }
    preferences.language = language;
    if (changed) keepPreferences();
    if (tray) trayMenu();
    if (process.platform === 'darwin') applicationMenu();
  });
  ipcMain.handle('clavilux:login-item', (event) => {
    checkSender(event);
    return loginItem();
  });
  ipcMain.handle('clavilux:set-login-item', (event, on) => {
    checkSender(event);
    if (typeof on !== 'boolean') throw new Error('Starting with the system is on or off.');
    if (!loginItemOffered()) throw new Error('This application does not start with the system.');
    app.setLoginItemSettings({ openAtLogin: on, ...loginItemPlace() });
    return loginItem();
  });
  ipcMain.handle('clavilux:service-tail', (event) => {
    checkSender(event);
    // A line that is still being written is told of as far as it has come.
    const rest = plain(lastWords.rest);
    return rest ? [...lastWords.lines.slice(1 - TAIL_LINES), short(rest, TAIL_LINE_CHARS)] : [...lastWords.lines];
  });
  ipcMain.handle('clavilux:show-log', (event) => {
    checkSender(event);
    shell.showItemInFolder(logPath());
  });
  ipcMain.handle('clavilux:notify', (event, message) => {
    checkSender(event);
    // What is shown may hold what a model wrote, such as a command: one line, and not a long one.
    const said = (value, most) => (typeof value === 'string' ? short(plain(value), most) : '');
    const title = said(message?.title, 80);
    if (!title) throw new Error('A notification needs a title.');
    // Whoever looks at the window sees it there.
    if (window.isFocused()) return false;
    window.flashFrame(true);
    if (!flashing) {
      flashing = true;
      window.once('focus', () => { flashing = false; window.flashFrame(false); });
    }
    if (Notification.isSupported()) {
      shown = new Notification({ title, body: said(message?.body, 240) });
      const target = message?.target;
      const origin = service;
      shown.on('click', () => {
        showWindow();
        if (origin && origin === service && ['conversation', 'workflows', 'schedules'].includes(target)) {
          tell('clavilux:notice-open', { target, id: message?.id });
        }
      });
      shown.show();
    }
    return true;
  });
  ipcMain.handle('clavilux:services', async (event) => {
    checkSender(event);
    if (!programCommand([])) return null;
    // The document says which services there are and where their keys come from. It holds no key.
    const document = await runProgram(['setup', '--list']);
    if (typeof document.error === 'string') throw new Error(document.error);
    mainListed = namesAndPages(document).names;
    return document;
  });
  ipcMain.handle('clavilux:models', async (event, name) => {
    checkSender(event);
    // Only a service that the window was told of. The document has no key: the program asks with
    // the one that a session would send, so no key comes this way.
    if (typeof name !== 'string' || !mainListed.includes(name)) throw new Error('That service is not among those that are set up.');
    return runProgram(['setup', '--check'], JSON.stringify({ service: name }));
  });
  ipcMain.handle('clavilux:read-reasoning', async event => {
    checkSender(event);
    if (!programCommand([])) return null;
    const { language } = await runProgram(['reasoning-language', '--json']);
    return ['zh', 'en', 'ja'].includes(language) ? language : null;
  });
  ipcMain.handle('clavilux:reasoning-language', async (event, language) => {
    checkSender(event);
    if (!['zh', 'en', 'ja', 'none'].includes(language)) throw new Error('Unknown language of reasoning.');
    // A preference that the page keeps in step by itself: without a program (a replay, or
    // development without a service), there is nothing to tell, and nothing went wrong. The page
    // tells it again once there is a program.
    if (!programCommand([])) return { skipped: true };
    const said = await runProgram(['reasoning-language', language, '--json']);
    if (typeof said.error === 'string') throw new Error(said.error);
    return said;
  });
  ipcMain.handle('clavilux:balance', async (event, name) => {
    checkSender(event);
    // As for the models: a service that the window was told of, asked with its own key.
    if (typeof name !== 'string' || !mainListed.includes(name)) throw new Error('That service is not among those that are set up.');
    return runProgram(['balance', '--json', '--service', name]);
  });
  ipcMain.handle('clavilux:choose-model', async (event, asked) => {
    checkSender(event);
    const name = asked?.service;
    const model = asked?.model;
    if (typeof name !== 'string' || !mainListed.includes(name)) throw new Error('That service is not among those that are set up.');
    // A name as a service gives one: of one piece, and not long. What looks like a key is none:
    // a model is kept as it is written, and not in the keyring. The program checks the rest.
    if (typeof model !== 'string' || !/^\S{1,200}$/.test(model) || /[\x00-\x1f\x7f]/.test(model)
      || /^sk-/i.test(model) || /^[A-Za-z0-9_]{40,}$/.test(model)) throw new Error('That is no name of a model.');
    // Without a key, the key that is stored for the service stays as it is.
    return inTurn(() => runProgram(['setup', '--from-stdin'], JSON.stringify({ service: name, model })));
  });
  ipcMain.handle('clavilux:choose-effort', async (event, asked) => {
    checkSender(event);
    const name = asked?.service;
    const effort = asked?.effort;
    if (typeof name !== 'string' || !mainListed.includes(name)) throw new Error('That service is not among those that are set up.');
    // A level that is kept for the next start. Ultra holds for one run, and is not kept.
    if (!['default', 'off', 'low', 'high', 'max'].includes(effort)) throw new Error('That is no level of thinking that is kept.');
    // A document of the service and the level alone changes the level, and nothing else.
    return inTurn(() => runProgram(['setup', '--from-stdin'], JSON.stringify({ service: name, effort })));
  });
  ipcMain.handle('clavilux:choose-attachments', async (event, asked) => {
    checkSender(event);
    const title = WORDS[spoken(asked?.language)].chooseFiles;
    const result = await dialog.showOpenDialog(window, dialogOptions({ title, properties: ['openFile', 'multiSelections'] }));
    if (result.canceled) return null;
    return attach(result.filePaths);
  });
  ipcMain.handle('clavilux:attach-paths', async (event, paths) => {
    checkSender(event);
    // The paths of files that were dropped on the window, as the preload has them from the files
    // themselves. The page has no way of its own to name a path here.
    if (!Array.isArray(paths) || paths.length > ATTACHMENTS_HELD_MOST
      || paths.some((each) => typeof each !== 'string' || !path.isAbsolute(each))) throw new Error('Those are no files that were dropped.');
    return attach(paths);
  });
  ipcMain.handle('clavilux:forget-attachments', async (event, ids) => {
    checkSender(event);
    const forgotten = [];
    for (const id of Array.isArray(ids) ? ids : []) {
      const held = attachments.get(id);
      attachments.delete(id);
      if (held !== undefined) forgotten.push(held.path);
    }
    // A picture that was pasted has no file of the user's: it is removed once nothing holds it.
    for (const file of forgotten) await dropPasted(file);
  });
  ipcMain.handle('clavilux:keep-attachments', async (event, ids) => {
    checkSender(event);
    if (!Array.isArray(ids) || ids.length === 0 || ids.length > ATTACHMENTS_MOST) throw new Error('That is no set of files for a message.');
    const chosen = ids.map((id) => (typeof id === 'string' ? attachments.get(id) : undefined));
    if (chosen.includes(undefined)) throw new Error('A file that is to go with the message was not chosen.');
    // While they are copied, a pasted picture that the page lets go of stays, and is removed after.
    for (const file of chosen) keeping.set(file.path, (keeping.get(file.path) ?? 0) + 1);
    try {
      return await keptInProject(chosen);
    } finally {
      for (const file of chosen) {
        const left = keeping.get(file.path) - 1;
        if (left > 0) keeping.set(file.path, left);
        else {
          keeping.delete(file.path);
          await dropPasted(file.path);
        }
      }
    }
  });
  /** Copy the files that go with a message into the project, each as it was chosen, or none. */
  const keptInProject = async (chosen) => {
    const project = projectOfTheService();
    if (project === null) throw new Error('No project is open, so the files have nowhere to be kept.');
    // Each file is as it was chosen, or none is copied.
    for (const file of chosen) {
      const found = await stat(file.path).catch(() => null);
      if (found === null) throw new Error(`${file.name} is not there any more.`);
      if (!found.isFile() || found.size > ATTACHMENT_MOST_BYTES) throw new Error(`${file.name} is no longer a file that can go with a message.`);
    }
    const own = projectFolderName(project);
    const root = path.join(project, own, ATTACHMENTS_FOLDER[1]);
    const folder = path.join(root, sentAt(new Date()));
    await mkdir(folder, { recursive: true });
    // What is kept for the messages stays out of the history of the project.
    await writeFile(path.join(root, '.gitignore'), '*\n', { flag: 'wx' }).catch((error) => {
      if (error?.code !== 'EEXIST') throw error;
    });
    const kept = [];
    for (const file of chosen) kept.push([own, ATTACHMENTS_FOLDER[1], path.basename(folder), await copiedInto(folder, file)].join('/'));
    // The files are still held until the page lets go of them: a message that does not go is sent
    // again with them.
    return { kept };
  };
  ipcMain.handle('clavilux:attach-pasted', async (event, pasted) => {
    checkSender(event);
    // Pictures that were pasted have no file. Each is written into a folder of the shell's own,
    // and held from there as a chosen file is.
    if (!Array.isArray(pasted) || pasted.length === 0 || pasted.length > ATTACHMENTS_MOST) throw new Error('Those are no pictures that were pasted.');
    await clearingPasted;
    const folder = pastedFolder();
    await mkdir(folder, { recursive: true });
    const paths = [];
    for (const one of pasted) {
      const ending = PASTED_KINDS[one?.type];
      const bytes = one?.bytes;
      // Bytes that came over a channel are an ArrayBuffer of another realm, which instanceof does not know.
      const buffer = Object.prototype.toString.call(bytes) === '[object ArrayBuffer]' ? bytes : null;
      if (ending === undefined || buffer === null || buffer.byteLength === 0
        || buffer.byteLength > ATTACHMENT_MOST_BYTES) throw new Error('A pasted picture is of no kind that is taken, or of no size that is.');
      const written = path.join(folder, `pasted-${sentAt(new Date())}-${++pastedNumber}.${ending}`);
      await writeFile(written, new Uint8Array(buffer));
      paths.push(written);
    }
    return attach(paths);
  });
  ipcMain.handle('clavilux:attachment-picture', async (event, id) => {
    checkSender(event);
    // A picture that is held for a message, by the id that the page knows it by.
    const held = typeof id === 'string' ? attachments.get(id) : undefined;
    return held === undefined ? null : pictureOf(held.path);
  });
  ipcMain.handle('clavilux:kept-picture', async (event, where) => {
    checkSender(event);
    // A picture that went with a message, where the message names it: `.clavilux/attachments/<when>/<name>`
    // in the project of the service, or `.columbina/...` as Columbina named it, which lies in `.clavilux` once that folder was
    // moved. Nothing else of the project is read.
    const project = projectOfTheService();
    if (project === null || typeof where !== 'string') return null;
    const parts = where.split('/');
    if (parts.length !== 4 || !oldNames.isProjectFolderName(parts[0]) || parts[1] !== ATTACHMENTS_FOLDER[1]
      || parts.slice(2).some((part) => part === '' || part === '.' || part === '..' || /[\x5c:\u0000-\u001f]/.test(part))) return null;
    const root = path.join(project, projectFolderName(project), ATTACHMENTS_FOLDER[1]);
    const file = path.join(root, parts[2], parts[3]);
    // A link there that leads out of the folder is not followed.
    const [realRoot, realFile] = await Promise.all([realpath(root).catch(() => null), realpath(file).catch(() => null)]);
    if (realRoot === null || realFile === null) return null;
    const inside = path.relative(realRoot, realFile);
    if (inside === '' || inside.startsWith('..') || path.isAbsolute(inside)) return null;
    return pictureOf(realFile);
  });
  ipcMain.handle('clavilux:schedules', async (event, asked) => {
    checkSender(event);
    const what = asked?.what;
    const words = ['schedules'];
    const known = typeof asked?.id === 'string' && /^[0-9a-z][\w-]{0,63}$/i.test(asked.id);
    if (what === 'list') words.push('list');
    else if (what === 'add' || (what === 'edit' && known)) {
      // An edit names the task first, and then every value of the form again, as an addition does.
      if (what === 'edit') words.push('edit', asked.id);
      else words.push('add');
      const task = asked?.task ?? {};
      // A task runs in a folder that the user chose in the dialog, as a project does.
      const cwd = approvedDirectory({ cwd: task.cwd });
      const line = (value) => (typeof value === 'string' && value.trim() !== '' && !/[\u0000-\u0008\u000b-\u001f]/.test(value) ? value : null);
      const name = line(task.name);
      const prompt = line(task.prompt);
      if (name === null || prompt === null || !['minutes', 'hour', 'day', 'week'].includes(task.every)) throw new Error('That is no task that can run at set times.');
      // Every value is given with its option in one word, so that none is read as an option itself.
      words.push(`--name=${name}`, `--cwd=${cwd}`, `--prompt=${prompt}`, `--every=${task.every}`);
      if (Number.isInteger(task.minutes)) words.push(`--minutes=${task.minutes}`);
      if (typeof task.at === 'string' && /^\d{0,2}:\d{2}$/.test(task.at)) words.push(`--at=${task.at}`);
      if (['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'].includes(task.weekday)) words.push(`--weekday=${task.weekday}`);
      if (['run', 'skip'].includes(task.missed)) words.push(`--missed=${task.missed}`);
    } else if (['remove', 'enable', 'disable'].includes(what) && known) {
      words.push(what, asked.id);
    } else throw new Error('That is nothing that can be done with the tasks that run at set times.');
    const said = await runProgram([...words, '--json']);
    if (typeof said.error === 'string') throw new Error(said.error);
    // A task runs in a folder that the user chose, which may be opened as a project, at the conversation that a run had there;
    // and the task may be changed to run there again.
    if (what === 'list') {
      // A folder that several tasks run in is looked at once.
      const seen = new Set();
      for (const one of Array.isArray(said.schedules) ? said.schedules : []) {
        if (typeof one?.cwd !== 'string' || !path.isAbsolute(one.cwd) || seen.has(one.cwd)) continue;
        seen.add(one.cwd);
        try { approvedDirectories.add(directoryKey(realpathSync(one.cwd))); } catch { /* It is gone. */ }
      }
    }
    return said;
  });
  ipcMain.handle('clavilux:worktrees', async (event, asked) => {
    checkSender(event);
    const cwd = approvedDirectory({ cwd: asked?.cwd });
    const what = asked?.what;
    const words = ['worktrees', what, `--cwd=${cwd}`, '--json'];
    if (!['list', 'add', 'merge', 'remove'].includes(what)) throw new Error('That is nothing that can be done with worktrees.');
    if (what !== 'list') {
      const name = typeof asked?.name === 'string' ? asked.name.trim() : '';
      if (name === '' || name.length > 100 || /[\u0000-\u001f]/.test(name)) throw new Error('That is no name of a task.');
      if (what === 'remove' && asked?.force === true) words.push('--force');
      words.push('--', name);
    }
    // Each Git operation has its own deadline. Killing a sequence halfway can leave a partial merge.
    const said = await runProgram(words, '', SETUP_OUTPUT_MOST, { timeout: null });
    if (typeof said.error === 'string') throw new Error(said.error);
    // A worktree lies in a project that the user chose, and may be opened as one.
    const made = what === 'list' ? (Array.isArray(said.worktrees) ? said.worktrees : []) : what === 'add' ? [said] : [];
    for (const one of made) {
      if (typeof one?.path !== 'string') continue;
      try { approvedDirectories.add(directoryKey(realpathSync(one.path))); } catch { /* It is gone already. */ }
    }
    return said;
  });
  ipcMain.handle('clavilux:qq-groups', async (event, asked) => {
    checkSender(event);
    const what = asked?.what;
    // An id begins with a letter or a digit, so that it is never read as an option.
    const group = typeof asked?.id === 'string' && /^[0-9a-z][\w-]{0,127}$/i.test(asked.id) ? asked.id : null;
    let words;
    if (what === 'list') words = ['qq', '--groups'];
    else if (group === null) throw new Error('That is no group of QQ.');
    else if (what === 'name') {
      const name = typeof asked?.name === 'string' && !/[\u0000-\u001f]/.test(asked.name) ? asked.name.trim() : null;
      // A name that begins with a dash would be read as an option. No name is a blank, which takes it away.
      if (name === null || name.length > 60 || name.startsWith('-')) throw new Error('That is no name of a group.');
      words = ['qq', '--name-group', group, name === '' ? ' ' : name];
    } else if (what === 'memory') words = ['qq', `--memory=${group}`];
    else if (what === 'forget') words = ['qq', `--forget-memory=${group}`];
    else throw new Error('That is nothing that can be done with the groups of QQ.');
    const said = await runProgram([...words, '--json']);
    if (typeof said.error === 'string') throw new Error(said.error);
    return said;
  });
  ipcMain.handle('clavilux:set-up-service', async (event, asked) => {
    checkSender(event);
    if (!programCommand([])) throw new Error(NO_SETUP);
    if (keyWindow) {
      keyWindow.focus();
      return keyClosed;
    }
    keyAsked = {
      service: typeof asked?.service === 'string' && asked.service ? asked.service : null,
      language: spoken(asked?.language),
    };
    keyChanged = false;
    keyListed = { names: [], pages: [] };
    // A window of its own, so that the key is never in the window that shows what a model wrote.
    const opened = new BrowserWindow({
      parent: window, modal: true, width: 540, height: heightOnScreen(680), resizable: false, minimizable: false, maximizable: false,
      show: false, backgroundColor: barOf(themeLook).color, title: 'Clavilux',
      icon: path.join(__dirname, 'icon.ico'),
      webPreferences: { preload: path.join(__dirname, 'key-preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true },
    });
    keyWindow = opened;
    opened.setMenuBarVisibility(false);
    closeToTheWorld(opened);
    opened.on('close', (closing) => { if (keyStoring > 0) closing.preventDefault(); });
    opened.once('ready-to-show', () => opened.show());
    keyClosed = new Promise((resolve) => {
      opened.once('closed', () => {
        if (keyWindow === opened) keyWindow = null;
        // The main window is told that something was stored, and nothing of what.
        resolve({ changed: keyChanged });
      });
    });
    void opened.loadFile(keyPath);
    return keyClosed;
  });
  ipcMain.handle('clavilux-key:context', async (event) => {
    checkKeySender(event);
    const list = await runProgram(['setup', '--list']);
    keyListed = namesAndPages(list);
    return { ...keyAsked, theme: lookToTell(), list };
  });
  ipcMain.handle('clavilux-key:check', async (event, given) => {
    checkKeySender(event);
    // What the program reads to check a service, each of its kind. A model and a size are not checked.
    const document = {};
    for (const name of ['service', 'base_url', 'api_key']) {
      if (typeof given?.[name] === 'string') document[name] = given[name];
    }
    return runProgram(['setup', '--check'], JSON.stringify(document));
  });
  ipcMain.handle('clavilux-key:forget', async (event, name) => {
    checkKeySender(event);
    // Only a service that the window was told of: the name goes on a command line.
    if (typeof name !== 'string' || !keyListed.names.includes(name)) throw new Error('That service is not among those that are set up.');
    keyStoring += 1;
    try {
      const answer = await inTurn(() => runProgram(['setup', '--forget', name, '--key-only', '--json']));
      if (answer.forgotten) keyChanged = true;
      return answer;
    } finally {
      keyStoring -= 1;
    }
  });
  ipcMain.handle('clavilux-key:open-page', async (event, address) => {
    checkKeySender(event);
    // Only a page that a service links to, as the program names it, and over https.
    if (typeof address !== 'string' || !keyListed.pages.includes(address)) throw new Error('That page is none that a service links to.');
    const url = new URL(address);
    if (url.protocol !== 'https:') throw new Error('Only pages over https are opened.');
    await shell.openExternal(url.href);
  });
  ipcMain.handle('clavilux-key:store', async (event, given) => {
    checkKeySender(event);
    // The five things that the program reads, each of its kind. The program checks the rest.
    const document = {};
    for (const name of ['service', 'base_url', 'model', 'api_key']) {
      if (typeof given?.[name] === 'string') document[name] = given[name];
    }
    if (given?.context_window === null || Number.isInteger(given?.context_window)) document.context_window = given.context_window;
    keyStoring += 1;
    try {
      const answer = await inTurn(() => runProgram(['setup', '--from-stdin'], JSON.stringify(document)));
      if (answer.stored) keyChanged = true;
      return answer;
    } finally {
      keyStoring -= 1;
    }
  });
  ipcMain.handle('clavilux-key:close', (event) => {
    checkKeySender(event);
    keyWindow.close();
  });
  ipcMain.handle('clavilux:open-external', async (event, address) => {
    checkSender(event);
    if (typeof address !== 'string') throw new Error('The link address must be a string.');
    const url = new URL(address);
    if (url.protocol !== 'https:' && url.protocol !== 'http:') throw new Error('Only http and https links can be opened.');
    await shell.openExternal(url.href);
  });
  ipcMain.handle('clavilux:about', (event) => {
    checkSender(event);
    // The version that runs, whether this application asks for newer ones at all, the folder of its
    // licences and what the package brings (none of either in development).
    return { version: app.getVersion(), checks: releasesFeed() !== null, licences: licencesFolder(), bundled: packageCredits() };
  });
  let lastGeneratedLut = null;
  ipcMain.handle('clavilux:reveal-export', async (event, file) => {
    checkSender(event);
    // Only a LUT written through this window's Save As dialog can be revealed here.
    if (lastGeneratedLut && file === lastGeneratedLut && (await stat(file)).isFile()) {
      shell.showItemInFolder(file);
      return;
    }
    const folder = path.join(programHome(), 'exports');
    if (typeof file !== 'string' || !path.isAbsolute(file) || !/\.(md|html)$/i.test(file)
      || path.dirname(path.resolve(file)) !== path.resolve(folder)) throw new Error('Invalid export path.');
    const target = await realpath(file);
    if (path.dirname(target) !== await realpath(folder) || !(await stat(target)).isFile()) throw new Error('Export unavailable.');
    shell.showItemInFolder(target);
  });
  ipcMain.handle('clavilux:open-licences', async (event) => {
    checkSender(event);
    const folder = licencesFolder();
    if (folder === null) throw new Error('This application runs from its checkout, and has no folder of licences.');
    const failed = await shell.openPath(folder);
    if (failed) throw new Error(failed);
  });
  ipcMain.handle('clavilux:updates', async (event, asked) => {
    checkSender(event);
    const feed = releasesFeed();
    if (feed === null) throw new Error('This application does not look for newer versions.');
    // An answer is taken as it is for an hour, so that a page that is loaded again does not ask
    // again. Asked now, GitHub is asked now. One question is under way at a time.
    if (asked?.now !== true && updateKnown !== null && Date.now() - updateKnown.at < UPDATE_KEPT_MS) return updateKnown.answer;
    updateAsking ??= newerRelease(feed).then((answer) => {
      // What failed is asked again the next time.
      updateKnown = answer.failure === null ? { at: Date.now(), answer } : null;
      return answer;
    }).finally(() => { updateAsking = null; });
    return updateAsking;
  });
  ipcMain.handle('clavilux:github-status', async (event) => {
    checkSender(event);
    if (!programCommand([])) return null;
    // Who is signed in, the picture as an address of data, and what Clavilux may reach. No token.
    const answer = await runProgram(['login', '--status', '--json'], '', ACCOUNT_OUTPUT_MOST);
    return { ...answer, skipped: preferences.githubSkipped };
  });
  ipcMain.handle('clavilux:github-sign-in', async (event) => {
    checkSender(event);
    if (askingLoginShell) await askingLoginShell;
    const command = programCommand(['login', 'github', '--json']);
    if (!command) throw new Error(NO_SETUP);
    // One sign-in at a time, and the page hears the one that runs. One that is begun takes the
    // place of one that runs: nobody waits for that one any more, as after the page was loaded again.
    stopSigningIn();
    const child = spawn(command.executable, command.args, {
      cwd: app.getPath('home'), env: command.env, windowsHide: true,
      detached: process.platform !== 'win32', stdio: ['pipe', 'pipe', 'pipe'],
    });
    signingIn = child;
    const stopReading = readDocuments(child.stdout, (line) => {
      // Each line is a document of JSON: the code first, how the sign-in ended last. No line holds a token.
      if (signingIn !== child || line.length > ACCOUNT_OUTPUT_MOST) return;
      let said = null;
      try { said = JSON.parse(line); } catch { return; }
      if (said !== null && typeof said === 'object' && !Array.isArray(said)) tell('clavilux:github', said);
    });
    // What a person would be shown. It is taken so that the program is not held up, and kept nowhere.
    child.stderr.on('data', () => {});
    child.stdin.on('error', () => {});
    child.on('close', () => {
      stopReading();
      if (signingIn !== child) return;
      signingIn = null;
      tell('clavilux:github', { ended: true });
    });
    let started = false;
    await new Promise((resolve, reject) => {
      child.once('spawn', () => { started = true; resolve(); });
      child.on('error', (error) => {
        // A program that started ends by itself, and its end is told of. One that did not never will.
        if (started) return;
        if (signingIn === child) signingIn = null;
        reject(new Error(`The sign-in could not be started: ${error.message}`));
      });
    });
  });
  ipcMain.handle('clavilux:github-cancel', (event) => {
    checkSender(event);
    stopSigningIn();
  });
  ipcMain.handle('clavilux:github-sign-out', async (event) => {
    checkSender(event);
    return runProgram(['logout', 'github', '--json']);
  });
  ipcMain.handle('clavilux:skip-github', (event, skipped) => {
    checkSender(event);
    preferences.githubSkipped = skipped === true;
    keepPreferences();
  });
  ipcMain.handle('clavilux:engine-open', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    // A project of the studio lies in a folder that the user chose in the dialog, as a project does.
    // Checked before its turn, so that a request that is refused closes nothing that is open.
    approvedDirectory(asked, 'opening it in the studio');
    return inStudioTurn(() => openStudio(approvedDirectory(asked, 'opening it in the studio')));
  });
  ipcMain.handle('clavilux:migration-duck', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    if (!asked || Object.keys(asked).some(key => !['session', 'timeline', 'accept'].includes(key))
      || !Number.isSafeInteger(asked.session) || typeof asked.timeline !== 'string' || !/^t[0-9]+$/.test(asked.timeline)
      || typeof asked.accept !== 'boolean') throw new Error('A migration answer needs only session, timeline and a boolean choice.');
    const open = studio;
    if (!open || !open.session.alive || asked.session !== open.number) throw new Error('The project of this request is no longer open in the studio.');
    if (open.duckAnswers.has(asked.timeline)) throw new Error('This timeline already has a pending answer.');
    const controller = new AbortController(); open.duckAnswers.set(asked.timeline, controller);
    try {
      return await answered((async () => {
        const result = await runProgram(['video', 'migration-duck', '--workspace', open.workspace, '--timeline', asked.timeline,
          '--answer', asked.accept ? 'yes' : 'no', '--json'], '', MIGRATE_OUTPUT_MOST,
          { cwd: open.workspace, env: engineOfTheService(), signal: controller.signal, timeout: MIGRATE_MS });
        if (studio !== open) throw new Error('The project of this request is no longer open in the studio.');
        if (typeof result.error === 'string') throw new Error(result.error);
        if (result.timeline !== asked.timeline || result.duck_prompted !== true) throw new Error('Ducking was not completed; try again.');
        return result;
      })());
    } finally { if (open.duckAnswers.get(asked.timeline) === controller) open.duckAnswers.delete(asked.timeline); }
  });
  ipcMain.handle('clavilux:engine-call', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const method = asked?.method;
    if (typeof method !== 'string' || !PAGE_METHODS.has(method)) throw new Error('That is no method of the engine that the page may call.');
    const params = asked?.params ?? null;
    if (params !== null && (typeof params !== 'object' || Array.isArray(params))) throw new Error('What a method of the engine is given is an object.');
    if (method === 'transaction.apply') transactionOfThePage(params);
    if (method === 'viewer.wipe' || method === 'viewer.split') comparisonOfThePage(params);
    if (method === 'render.cancel' && !(typeof params?.job === 'string' && studio?.jobs.has(params.job))) {
      const current = studio;
      if (!current || typeof params?.job !== 'string' || current.activeRender !== params.job) {
        throw new Error('This export is not active.');
      }
      const [message, keep, stop] = {
        en: ['Stop the export started by another client?', 'Keep exporting', 'Stop export'],
        ja: ['ほかのクライアントによる書き出しを停止しますか？', '続ける', '停止する'],
        'zh-CN': ['停止由其他客户端发起的导出？', '继续导出', '停止导出'],
      }[shellLanguage()];
      const choice = await dialog.showMessageBox(window, {
        type: 'question', message, buttons: [keep, stop], cancelId: 0, defaultId: 0,
      });
      if (choice.response !== 1 || studio !== current || current.activeRender !== params.job) {
        return { ok: false, error: { code: null, message: keep, data: null } };
      }
    }
    if (method === 'render.presets.save') renderPresetOfThePage(params);
    if (method === 'render.hdr.preview') hdrPreviewOfThePage(params);
    if (method.startsWith('transport.')) monitorOf(params?.monitor);
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    if (asked?.expectedSession !== undefined && asked.expectedSession !== open.number) {
      return { ok: false, error: { code: null, message: 'The project of this request is no longer open in the studio.', data: { reason: 'stale_session' } } };
    }
    // The viewer goes through the shell, which remembers it for the next view that it makes.
    if (method === 'view.place') return answered(Promise.resolve().then(() => { takeViewRect(params); return {}; }));
    if (method === 'view.show') return answered(Promise.resolve().then(() => { takeViewShown(params); return {}; }));
    if (method === 'scopes.subscribe' || method === 'scopes.unsubscribe') return answered(keepScopes(open, method, params));
    if (method === 'viewer.preview' && params?.on !== false) open.previewed = true;
    if (method === 'viewer.fusion') open.fused = typeof params?.clip === 'string';
    // Statistics can compile and draw for longer than the engine's gesture idle timeout.
    // Keep the main connection free for edits/gesture keep-alives while that draw runs. Other
    // requests of the view connection wait behind the draw; both connections belong to `open`.
    if (method === 'scopes.statistics') return answered(open.session.view(method, params));
    // What the pointer does over the viewer (macOS) goes on the connection of the view, so that a
    // drag follows the hand while the main connection answers a long request.
    if (method === 'view.input') return answered(open.session.view(method, params));
    return answered(open.session.call(method, params));
  });
  // The floating window of the scopes, which the page opens, tells what it measures, and closes.
  ipcMain.handle('clavilux:engine-scopes-window', (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    if (asked?.open === true) openScopesWindow(asked); else closeScopesWindow();
    return { open: scopesWindow !== null };
  });
  ipcMain.handle('clavilux-scopes:context', (event) => {
    checkScopesSender(event);
    return scopesContext();
  });
  ipcMain.handle('clavilux-scopes:call', async (event, asked) => {
    checkScopesSender(event);
    const method = asked?.method;
    if (typeof method !== 'string' || !SCOPE_WINDOW_METHODS.has(method)) throw new Error('That is no method of the engine that the window of the scopes may call.');
    const params = asked?.params ?? null;
    if (params === null || typeof params !== 'object' || Array.isArray(params)) throw new Error('What a method of the engine is given is an object.');
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    // Its own scopes alone: another page's are not its to set or let go.
    if (method !== 'scopes.subscribe' && !open.windowScopes.has(params.scope_id)) {
      return { ok: false, error: { code: null, message: 'That scope is not one of this window.', data: null } };
    }
    const asker = scopesWindow;
    const round = windowScopesRound;
    return answered(open.session.call(method, params).then((result) => {
      if (method === 'scopes.subscribe' && typeof result?.scope_id === 'string') {
        // A window that was closed or loaded again meanwhile let its scopes go: this one goes too,
        // or its pictures would go to no one and the next window would hold it.
        if (scopesWindow !== asker || !asker || asker.isDestroyed() || windowScopesRound !== round || studio !== open) {
          if (open.session.alive) void open.session.call('scopes.unsubscribe', { scope_id: result.scope_id }).catch(() => {});
        } else open.windowScopes.add(result.scope_id);
      }
      if (method === 'scopes.unsubscribe') open.windowScopes.delete(params.scope_id);
      return result;
    }));
  });
  ipcMain.handle('clavilux-scopes:close', (event) => {
    checkScopesSender(event);
    closeScopesWindow();
  });
  const missingFiles = async media => {
    const missing = [];
    // Bound simultaneous filesystem work even for a project on an unavailable network drive.
    for (let at = 0; at < media.length; at += 16) {
      await Promise.all(media.slice(at, at + 16).map(async item => {
        try { await stat(item.path); } catch { missing.push(item.id); }
      }));
    }
    return missing;
  };
  ipcMain.handle('clavilux:engine-missing-media', async (event, number) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open || open.number !== number) return [];
    const got = await open.session.call('project.get');
    return missingFiles(got.project.media);
  });
  ipcMain.handle('clavilux:engine-relink-media', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    const folder = asked?.folder === true;
    const ids = asked?.ids;
    if (!open || open.number !== asked?.session || !Array.isArray(ids) || (!folder && ids.length !== 1)) {
      throw new Error('Choose media in the open project.');
    }
    const words = WORDS[spoken(asked.language)];
    const choice = await dialog.showOpenDialog(window, dialogOptions({
      title: words.chooseMedia, properties: folder ? ['openDirectory'] : intoPackages(['openFile']),
    }));
    const chosen = choice.filePaths[0];
    if (choice.canceled || !chosen || studio !== open) return { ok: true, result: null };
    return answered((async () => {
      const got = await open.session.call('project.get');
      const originals = got.project.media;
      const wanted = new Set(folder ? await missingFiles(originals) : ids);
      const ops = [];
      const failed = [];
      const names = folder ? new Set((await readdir(chosen, { withFileTypes: true })).filter(item => item.isFile()).map(item => item.name)) : null;
      for (const item of originals) {
        if (!wanted.has(item.id)) continue;
        if (studio !== open) return null;
        const name = path.basename(item.path);
        if (names && !names.has(name)) { failed.push(item.id); continue; }
        const file = folder ? path.join(chosen, name) : chosen;
        if (item.path === file) continue;
        const read = await answered(open.session.call('media.inspect', {
          paths: [file], ...(item.facts.video?.still ? { stills: true } : {}),
        }));
        const media = read.ok ? read.result.media[0] : null;
        if (!media || media.identity.size !== item.identity.size || media.identity.digest !== item.identity.digest) {
          failed.push(item.id);
          continue;
        }
        ops.push({ op: 'relink_media', id: item.id, media });
      }
      if (studio !== open) return null;
      if (ops.length) await open.session.call('transaction.apply', { ops, revision: got.revision });
      return { linked: ops.map(op => op.id), failed };
    })());
  });
  ipcMain.handle('clavilux:engine-import-cancel', async (event, number) => {
    checkSender(event);
    const open = studio;
    if (open?.number !== number || !open?.importingMedia) return;
    open.cancelImport = true;
    await open.session.call('media.import.cancel', {}).catch(() => {});
  });
  ipcMain.handle('clavilux:engine-import', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    if (open.importingMedia) return { ok: true, result: null };
    open.importingMedia = true;
    open.cancelImport = false;
    try {
      const bin = asked?.bin;
      if (bin !== undefined && (typeof bin !== 'string' || !bin)) throw new Error('Name a bin by its id.');
      // The Photo page takes raw files in as stills, never as frames of CinemaDNG.
      const stills = asked?.stills === true;
      // The native picker or Files resolved by the isolated preload from a system drop.
      if (asked?.dropped !== undefined && (asked.session !== open.number || !Array.isArray(asked.dropped)
          || !asked.dropped.length || asked.dropped.some(file => typeof file !== 'string' || !path.isAbsolute(file)))) {
        throw new Error('Drop files from the file manager into the open project.');
      }
      const words = WORDS[spoken(asked?.language)];
      const result = asked?.dropped ? { canceled: false, filePaths: asked.dropped } : await dialog.showOpenDialog(window, dialogOptions({
      title: words.chooseMedia,
      ...(asked?.folder === true ? { properties: ['openDirectory'] } : {
        properties: intoPackages(['openFile', 'multiSelections']),
        filters: [{ name: words.media, extensions: MEDIA_ENDINGS }, { name: words.allFiles, extensions: ['*'] }],
      }),
    }));
    const chosen = result.canceled ? [] : result.filePaths.filter(file => typeof file === 'string' && path.isAbsolute(file));
    if (!chosen.length) return { ok: true, result: null };
    const closed = { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    const skipped = [];
    const paths = [];
    const folders = [];
    for (const file of chosen) {
      if (asked?.folder || (asked?.dropped && await stat(file).then(info => info.isDirectory(), () => false))) folders.push(file);
      else paths.push(file);
    }
    // Dirents keep symlinks and junctions out of recursive folder imports.
    for (const folder of folders) {
      if (studio !== open) return closed;
      if (open.cancelImport) return { ok: true, result: null };
      try {
        const entries = await readdir(folder, { withFileTypes: true });
        for (const entry of entries) {
          const file = path.join(folder, entry.name);
          if (entry.isDirectory()) folders.push(file);
          else if (entry.isFile() && MEDIA_ENDINGS.includes(path.extname(file).slice(1).toLowerCase())) paths.push(file);
        }
      } catch { skipped.push(folder); }
    }
    if (!paths.length) return { ok: false, error: { code: null, message: (skipped.length ? skipped : chosen).join(', '), data: null } };
    const params = { paths: [...new Set(paths)], ...(bin === undefined ? {} : { bin }), ...(stills ? { stills: true } : {}) };
    // The engine's batch is atomic. Retry only an identified read failure, leaving the remaining files in a single undo step.
    for (;;) {
      if (studio !== open) return closed;
      if (open.cancelImport) return { ok: true, result: null };
      const said = await answered(open.session.call('media.import', params));
      if (!said.ok && open.cancelImport) return { ok: true, result: null };
      if (said.ok) return skipped.length ? { ...said, result: { ...said.result, skipped } } : said;
      const data = said.error.data;
      if (data?.reason === 'needs_rate' && !params.rate) {
        const rate = await askSequenceRate(window, words, data.path, rateAsked(asked?.rate ?? null));
        if (rate === null) return { ok: true, result: null };
        params.rate = rate;
        continue;
      }
      if (!data?.path || !params.paths.includes(data.path) || data.reason === 'needs_rate') return said;
      skipped.push(data.path);
      params.paths = params.paths.filter(file => file !== data.path);
      if (!params.paths.length) return { ...said, error: { ...said.error, message: skipped.join(', ') + ' · ' + said.error.message } };
    }
    } finally { open.importingMedia = false; }
  });
  ipcMain.handle('clavilux:engine-still-import', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const album = asked?.album;
    if (album !== undefined && (typeof album !== 'string' || !album)) throw new Error('Name an album by its id.');
    // Import (Reference Manual 20, p. 3270): the engine is given only pictures that the user chose in the dialog.
    const words = WORDS[spoken(asked?.language)];
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words.importStills, properties: intoPackages(['openFile', 'multiSelections']),
      filters: [{ name: words.stills, extensions: STILL_ENDINGS }, { name: words.allFiles, extensions: ['*'] }],
    }));
    const paths = result.canceled ? [] : result.filePaths.filter((chosen) => typeof chosen === 'string' && path.isAbsolute(chosen));
    if (paths.length === 0) return { ok: true, result: null };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    return answered(open.session.call('still.import', { paths, ...(album === undefined ? {} : { album }) }));
  });
  // An import of photos: a library of Apple Photos or a folder, chosen in the dialog of the system,
  // taken in by `video import-photos` (see `importPhotosIn`), one at a time.
  const importPhotosAsked = async (event, asked, switches, title, words) => {
    checkSender(event);
    refuseStudioElsewhere();
    photoImportAsked(asked, switches);
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    if (open.photoImport) throw new Error('Photos are being imported into this project already.');
    const said = WORDS[spoken(asked.language)];
    // On macOS a library of Apple Photos is a package, which the dialog there shows as a file and does not let be chosen as a
    // folder: it is chosen as a file of its kind, from the Pictures folder, where Photos keeps its own.
    const library = title === 'importAppleLibrary' && process.platform === 'darwin';
    const result = await dialog.showOpenDialog(window, dialogOptions(library ? {
      title: said[title], defaultPath: app.getPath('pictures'), properties: ['openFile'],
      filters: [{ name: said.appleLibraries, extensions: ['photoslibrary'] }],
    } : { title: said[title], properties: ['openDirectory'] }));
    const chosen = result.canceled ? undefined : result.filePaths.find((one) => typeof one === 'string' && path.isAbsolute(one));
    if (chosen === undefined) return { ok: true, result: null };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    if (open.photoImport) throw new Error('Photos are being imported into this project already.');
    tellStudio(open.number, { kind: 'photo-import', phase: 'scan', done: 0, total: 0 });
    const language = ['en', 'ja', 'zh-CN'].includes(asked.language) ? asked.language : 'en';
    return answered(importPhotosIn(open, [...words(chosen), '--language', language]));
  };
  ipcMain.handle('clavilux:engine-import-apple-library', (event, asked) => importPhotosAsked(
    event, asked, ['hidden', 'people'], 'importAppleLibrary',
    (chosen) => ['--library', chosen, ...(asked?.hidden === true ? ['--hidden'] : []), ...(asked?.people === true ? ['--people'] : [])],
  ));
  ipcMain.handle('clavilux:engine-import-photo-folder', (event, asked) => importPhotosAsked(
    event, asked, ['albums'], 'importPhotoFolder',
    (chosen) => ['--folder', chosen, ...(asked?.albums === false ? ['--no-albums'] : [])],
  ));
  ipcMain.handle('clavilux:engine-cancel-photo-import', (event) => {
    checkSender(event);
    refuseStudioElsewhere();
    return stopPhotoImport(studio);
  });
  ipcMain.handle('clavilux:engine-still-export', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const stills = asked?.stills;
    if (!Array.isArray(stills) || stills.length === 0 || !stills.every(still => typeof still === 'string' && still)) {
      throw new Error('Name the stills to export by their ids.');
    }
    // Export (p. 3271): a place is chosen and a name typed in Save As; each still is written there
    // as that name, an underscore and its number. Files that are there are not replaced.
    const words = WORDS[spoken(asked?.language)];
    const folder = path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..'));
    const chosen = await dialog.showSaveDialog(window, dialogOptions({
      title: words.exportStills, defaultPath: path.join(folder, 'Still'),
      filters: [{ name: words.stills, extensions: ['png', 'exr'] }],
    }));
    if (chosen.canceled) return { ok: true, result: null };
    if (typeof chosen.filePath !== 'string' || !path.isAbsolute(chosen.filePath)) throw new Error('Choose a whole path in Save As.');
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    const prefix = path.basename(chosen.filePath, path.extname(chosen.filePath));
    return answered(open.session.call('still.export', { stills: [...stills], dir: path.dirname(chosen.filePath), ...(prefix ? { prefix } : {}) }));
  });
  // Presets of the Photo page: a file of them is read where the dialog of the system chose it, and written where Save As says.
  ipcMain.handle('clavilux:engine-photo-presets-import', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const words = WORDS[spoken(asked?.language)];
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words.importPresets, properties: ['openFile'],
      filters: [{ name: words.presets, extensions: ['json'] }, { name: words.allFiles, extensions: ['*'] }],
    }));
    const chosen = result.canceled ? undefined : result.filePaths.find(one => typeof one === 'string' && path.isAbsolute(one));
    if (chosen === undefined) return { ok: true, result: null };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    return answered(open.session.call('photo_presets.import', { path: chosen }));
  });
  ipcMain.handle('clavilux:engine-photo-presets-export', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const presets = asked?.presets;
    if (!Array.isArray(presets) || presets.length === 0 || presets.length > 200 || !presets.every(one => typeof one === 'string' && one)) {
      throw new Error('Name the presets to export by their ids.');
    }
    const words = WORDS[spoken(asked?.language)];
    const folder = path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..'));
    const chosen = await dialog.showSaveDialog(window, dialogOptions({
      title: words.exportPresets, defaultPath: path.join(folder, `${fileNameOf(asked?.name)}.json`),
      filters: [{ name: words.presets, extensions: ['json'] }],
      // Windows and macOS ask before a file is replaced; Linux only where it is told to.
      properties: ['showOverwriteConfirmation'],
    }));
    if (chosen.canceled) return { ok: true, result: null };
    if (typeof chosen.filePath !== 'string' || !path.isAbsolute(chosen.filePath)) throw new Error('Choose a whole path in Save As.');
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    // Save As asked before a file there is replaced; the engine replaces only a file.
    return answered(open.session.call('photo_presets.export', { presets: [...presets], path: chosen.filePath, overwrite: true }));
  });
  ipcMain.handle('clavilux:engine-export-lut', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    // Generate LUT (Reference Manual 20, p. 3413): a grade the page names by its target, baked
    // into a cube of 17, 33 or 65 points, written where Save As says and nowhere else.
    const grade = asked?.grade;
    const keys = ['level', 'timeline', 'clip', 'group'];
    if (typeof grade !== 'object' || grade === null || Array.isArray(grade) || typeof grade.level !== 'string'
      || !Object.entries(grade).every(([key, value]) => keys.includes(key) && typeof value === 'string' && value)) {
      throw new Error('Name the grade by its level and where it is.');
    }
    if (!LUT_SIZES.includes(asked?.size)) throw new Error('A cube is of 17, 33 or 65 points.');
    const node = asked?.node;
    if (node !== undefined && (typeof node !== 'string' || !node)) throw new Error('Name a node by its id.');
    const frame = asked?.frame;
    if (frame !== undefined && !Number.isSafeInteger(frame)) throw new Error('A frame is a whole number.');
    const words = WORDS[spoken(asked?.language)];
    // Save As opens in the library of LUTs, as DaVinci Resolve's opens in its LUT folder, so that
    // the cube saved there is listed and can be put on a node (p. 3413); else in the project's folder.
    const listed = await answered(open.session.call('luts.list', null));
    const roots = listed.ok && Array.isArray(listed.result?.roots) ? listed.result.roots : [];
    const library = roots.find(each => each?.place === 'library' && each.exists === true && typeof each.path === 'string' && path.isAbsolute(each.path));
    const folder = library ? library.path : path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..'));
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    const chosen = await dialog.showSaveDialog(window, dialogOptions({
      title: words.generateLut, defaultPath: path.join(folder, `${fileNameOf(asked?.name)}.cube`),
      filters: [{ name: words.cube, extensions: ['cube'] }],
      // Windows and macOS ask before a file is replaced; Linux only where it is told to.
      properties: ['showOverwriteConfirmation'],
    }));
    if (chosen.canceled) return { ok: true, result: null };
    if (typeof chosen.filePath !== 'string' || !path.isAbsolute(chosen.filePath)) throw new Error('Choose a whole path in Save As.');
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    // Save As asked before a file there is replaced; the engine replaces only a file.
    const exported = await answered(open.session.call('grade.export_lut', {
      grade: { ...grade }, size: asked.size, path: chosen.filePath, replace: true,
      ...(node === undefined ? {} : { node }), ...(frame === undefined ? {} : { frame }),
    }));
    if (exported.ok) lastGeneratedLut = chosen.filePath;
    return exported;
  });
  // The exchange of a timeline with other editors (PROTOCOL.md, "Exchanging a timeline with other
  // editors"): a timeline is written where Save As says, and one is read from a file that the user
  // chose in the dialog of the system. The page names no path either way: of an import it is given
  // a name for the file that was chosen, which is worth nothing but here, until another is chosen.
  const EXCHANGE_WORDS = {
    en: { offline: 'Offline clips will leave gaps. Restore the files or add the matching media to the media pool first.', gaps: 'Import with gaps', cancelled: 'Timeline import cancelled.', importTimeline: 'Import Timeline', exportTimeline: 'Export Timeline', exportMarkers: 'Export Markers', timelines: 'Timelines',
      markerList: 'Marker list', chooseLuts: 'Choose a folder for the LUTs of the clips',
      replaceLuts: (there, all) => `${there} of the ${all} LUTs of this export are there already. Replace them?` },
    ja: { offline: 'オフラインのクリップはギャップになります。先にファイルを復元するか、対応する素材をメディアプールに追加してください。', gaps: 'ギャップを残して読み込む', cancelled: 'タイムラインの読み込みをキャンセルしました。', importTimeline: 'タイムラインを読み込む', exportTimeline: 'タイムラインを書き出す', exportMarkers: 'マーカーを書き出す', timelines: 'タイムライン',
      markerList: 'マーカーリスト', chooseLuts: 'クリップの LUT を書き出すフォルダーを選択',
      replaceLuts: (there, all) => `この書き出しの ${all} 個の LUT のうち ${there} 個がすでにあります。置き換えますか？` },
    'zh-CN': { offline: '离线片段会留下空隙。可以先恢复文件，或将匹配的素材导入媒体池。', gaps: '保留空隙并导入', cancelled: '已取消导入时间线。', importTimeline: '导入时间线', exportTimeline: '导出时间线', exportMarkers: '导出标记', timelines: '时间线',
      markerList: '标记列表', chooseLuts: '选择存放片段 LUT 的文件夹',
      replaceLuts: (there, all) => `这次导出的 ${all} 个 LUT 里已有 ${there} 个。要替换它们吗？` },
  };
  // What a timeline is read from, by what the name of its file ends with: an `.xml` is taken as the
  // FCPXML that Final Cut Pro once named so, and an `.fcpxmld` is a folder with one in it.
  const TIMELINE_ENDINGS = { otio: 'otio', otioz: 'otioz', edl: 'edl', fcpxml: 'fcpxml', fcpxmld: 'fcpxml', xml: 'fcpxml' };
  // What a timeline is written as, each with what the name of its file ends with and what Save As calls it.
  const EXCHANGE_FORMATS = {
    otio: { ending: 'otio', name: 'OpenTimelineIO' }, fcpxml: { ending: 'fcpxml', name: 'FCPXML 1.10' }, edl: { ending: 'edl', name: 'CMX 3600 EDL' },
    marker_edl: { ending: 'edl', name: 'CMX 3600 EDL' }, marker_csv: { ending: 'csv', name: 'CSV' },
    cdl: { ending: 'cdl', name: 'ASC CDL' }, ccc: { ending: 'ccc', name: 'ASC CDL' },
  };
  const LONGEST_TIMELINE_NAME = 200;
  // The file that was chosen last to import a timeline from: the name that the page has for it, where it is, and the
  // project that it was chosen for.
  let timelineChosen = null;
  let timelinesChosen = 0;
  ipcMain.handle('clavilux:engine-choose-timeline', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    // Import Timeline (Reference Manual 20, p. 1191, "File > Import AAF, EDL, XML" and "Timelines > Import"): the engine is given only a file that the
    // user chose in the dialog of the system. On macOS an `.fcpxmld` is chosen as a file is.
    const words = EXCHANGE_WORDS[spoken(asked?.language)];
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words.importTimeline, properties: ['openFile'],
      filters: [{ name: words.timelines, extensions: Object.keys(TIMELINE_ENDINGS) }, { name: WORDS[spoken(asked?.language)].allFiles, extensions: ['*'] }],
    }));
    const chosen = result.canceled ? undefined : result.filePaths.find((one) => typeof one === 'string' && path.isAbsolute(one));
    if (chosen === undefined) return { ok: true, result: null };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    const ending = path.extname(chosen).slice(1).toLowerCase();
    timelinesChosen += 1;
    timelineChosen = { file: `timeline-file-${timelinesChosen}`, path: chosen, open, language: spoken(asked?.language), format: Object.hasOwn(TIMELINE_ENDINGS, ending) ? TIMELINE_ENDINGS[ending] : null };
    // The page is told the name of the file, to suggest it as the name of the timeline, and what the file is, to ask
    // what an EDL does not say; never where it is.
    return { ok: true, result: { file: timelineChosen.file, name: path.basename(chosen, path.extname(chosen)), format: timelineChosen.format } };
  });
  ipcMain.handle('clavilux:engine-import-timeline', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const chosen = timelineChosen;
    if (!chosen || chosen.open !== open || typeof asked?.file !== 'string' || asked.file !== chosen.file) throw new Error('Choose the file of a timeline to import first.');
    const name = asked.name;
    if (name !== undefined && (typeof name !== 'string' || !name.trim() || name.length > LONGEST_TIMELINE_NAME)) {
      throw new Error(`The name of a timeline is a text of up to ${LONGEST_TIMELINE_NAME} characters.`);
    }
    const rate = asked.rate;
    if (rate !== undefined && (typeof rate !== 'object' || rate === null || ![rate.num, rate.den].every(each => Number.isSafeInteger(each) && each > 0))) {
      throw new Error('A frame rate is two whole numbers above 0.');
    }
    const start = asked.start;
    if (start !== undefined && (!Number.isSafeInteger(start) || start < 0)) throw new Error('A timeline starts at a whole number of frames.');
    const cdl = asked.cdl;
    if (cdl !== undefined && typeof cdl !== 'boolean') throw new Error('Whether the CDLs are put as nodes is yes or no.');
    // The file is that which was chosen; what it is is said where the engine does not read it from its name (an `.xml`).
    const named = path.extname(chosen.path).slice(1).toLowerCase();
    const params = {
      path: chosen.path,
      ...(chosen.format !== null && chosen.format !== named ? { format: chosen.format } : {}),
      ...(name === undefined ? {} : { name: name.trim() }),
      ...(rate === undefined ? {} : { rate: { num: rate.num, den: rate.den } }),
      ...(start === undefined ? {} : { start }),
      ...(cdl === true ? { cdl: 'apply' } : {}),
    };
    const first = await answered(open.session.call('timeline.import', { ...params, approved_offline: [] }));
    if (first.ok || first.error.data?.reason !== 'offline_media') return first;
    const { offline, revision } = first.error.data;
    if (!Array.isArray(offline) || !offline.length || !Number.isSafeInteger(revision)) return first;
    const words = EXCHANGE_WORDS[chosen.language];
    const cancelled = { ok: false, error: { code: null, message: words.cancelled, data: null } };
    if (studio !== open || timelineChosen !== chosen) return cancelled;
    const choice = await dialog.showMessageBox(window, {
      type: 'warning', buttons: [WORDS[chosen.language].cancel, words.gaps], defaultId: 0, cancelId: 0, noLink: true,
      message: words.offline,
      detail: [String(offline.length), ...offline.slice(0, 12).map(item => item.path || item.name || item.id),
        ...(offline.length > 12 ? ['…'] : [])].join('\n'),
    });
    if (choice?.response !== 1 || studio !== open || timelineChosen !== chosen) return cancelled;
    return answered(open.session.call('timeline.import', { ...params, revision, approved_offline: offline }));
  });
  ipcMain.handle('clavilux:engine-export-timeline', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    // Export Timeline (Reference Manual 20, p. 4091, "File > Export > Timeline"; the lists of markers, p. 878): the timeline that the page names
    // by its id, as the format that it names, written where Save As says and nowhere else.
    const timeline = asked?.timeline;
    if (typeof timeline !== 'string' || !timeline) throw new Error('Name the timeline to export by its id.');
    const format = typeof asked.format === 'string' && Object.hasOwn(EXCHANGE_FORMATS, asked.format) ? EXCHANGE_FORMATS[asked.format] : undefined;
    if (!format) throw new Error('A timeline is exported as OTIO, FCPXML, an EDL, a list of its markers, or CDLs.');
    const track = asked.track;
    if (track !== undefined && (typeof track !== 'string' || !track)) throw new Error('Name a track by its id.');
    const cdl = asked.cdl;
    if (cdl !== undefined && (asked.format !== 'edl' || (cdl !== 'comments' && cdl !== 'reference'))) {
      throw new Error('The CDLs of an EDL are written as comments or by reference.');
    }
    const luts = asked.luts;
    if (luts !== undefined && typeof luts !== 'boolean') throw new Error('Whether a LUT is written for each clip is yes or no.');
    // FCPXML writes multicam clips as such unless it is told to lay them flat, as every other format does.
    const flatten = asked.flatten;
    if (flatten !== undefined && typeof flatten !== 'boolean') throw new Error('Whether multicam clips are laid flat is yes or no.');
    const words = EXCHANGE_WORDS[spoken(asked.language)];
    const marked = asked.format === 'marker_edl' || asked.format === 'marker_csv';
    const folder = path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..'));
    const chosen = await dialog.showSaveDialog(window, dialogOptions({
      title: marked ? words.exportMarkers : words.exportTimeline,
      defaultPath: path.join(folder, `${fileNameOf(asked.name)}.${format.ending}`),
      filters: [{ name: asked.format === 'marker_edl' ? (spoken(asked.language) === 'en' ? `${words.markerList} (EDL)` : `${words.markerList}（EDL）`) : format.name, extensions: [format.ending] }],
      // Windows and macOS ask before a file is replaced; Linux only where it is told to.
      properties: ['showOverwriteConfirmation'],
    }));
    if (chosen.canceled) return { ok: true, result: null };
    if (typeof chosen.filePath !== 'string' || !path.isAbsolute(chosen.filePath)) throw new Error('Choose a whole path in Save As.');
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    // A LUT for each graded clip goes into a folder that is chosen after the file, beside which it opens: where
    // none is chosen, nothing is exported at all.
    let lutFolder;
    if (luts === true) {
      const into = await dialog.showOpenDialog(window, dialogOptions({
        title: words.chooseLuts, defaultPath: path.dirname(chosen.filePath), properties: ['openDirectory', 'createDirectory'],
      }));
      lutFolder = into.canceled ? undefined : into.filePaths.find((one) => typeof one === 'string' && path.isAbsolute(one));
      if (lutFolder === undefined) return { ok: true, result: null };
      if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    }
    // Save As asked before a file there is replaced; the engine replaces only a file. A LUT that is there is
    // replaced only on a yes to the question that names it, asked once: the engine refuses the export, writing
    // nothing, and names the LUTs that are there (`luts_exist`); without the yes nothing is exported.
    const params = (replaceLuts) => ({
      timeline, format: asked.format, path: chosen.filePath, replace: true,
      ...(track === undefined ? {} : { track }), ...(cdl === undefined ? {} : { cdl }),
      ...(lutFolder === undefined ? {} : { luts: replaceLuts ? { folder: lutFolder, replace: true } : { folder: lutFolder } }),
      ...(flatten === true && asked.format === 'fcpxml' ? { flatten: true } : {}),
    });
    const first = await answered(open.session.call('timeline.export', params(false)));
    const said = first.ok || lutFolder === undefined ? null : first.error.data;
    const there = said?.reason === 'luts_exist' && Array.isArray(said.files)
      ? said.files.filter((file) => typeof file === 'string' && path.isAbsolute(file)) : [];
    if (there.length === 0) return first;
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    const all = Number.isSafeInteger(said.of) && said.of >= there.length ? said.of : there.length;
    const leaves = there.map((file) => path.basename(file));
    const shared = WORDS[spoken(asked.language)];
    const answer = await dialog.showMessageBox(window, {
      type: 'warning', buttons: [shared.replace, shared.cancel], defaultId: 1, cancelId: 1, noLink: true,
      message: words.replaceLuts(there.length, all),
      detail: [...leaves.slice(0, 8), ...(leaves.length > 8 ? ['…'] : [])].join('\n'),
    });
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    if (answer?.response !== 0) return { ok: true, result: null };
    return answered(open.session.call('timeline.export', params(true)));
  });
  ipcMain.handle('clavilux:engine-render', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    // The picture of a watermark is the file that the user chose in the dialog, under the name that the page gives.
    const options = withWatermark(open, renderOptionsOf(asked));
    // The extension that the page prefers (that of a preset of Quick Export) is offered first, where a file of it holds the export.
    const extensions = preferredFirst(renderExtensionsOf(options), asked?.extension);
    const words = WORDS[spoken(asked?.language)];
    // The dialog opens in the folder of the project, with the file named after the timeline.
    const folder = path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..'));
    const chosen = await dialog.showSaveDialog(window, dialogOptions({
      title: words.chooseExport, defaultPath: path.join(folder, `${fileNameOf(asked?.name)}.${extensions[0]}`),
      filters: [{ name: extensions.map((extension) => extension.toUpperCase()).join(' / '), extensions }],
    }));
    if (chosen.canceled) return { ok: true, result: { cancelled: true } };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    if (typeof chosen.filePath !== 'string' || !path.isAbsolute(chosen.filePath)) throw new Error('Choose a whole output path in Save As.');
    // Each clip as a file of its own: the file chosen names the films, and the user is asked of those that are there.
    if (options.mode === 'clips') return renderClips(open, options, chosen.filePath, words);
    // The engine checks its output paths (including fallback MOV and SRT) and refuses an existing
    // one, unless it may replace them. Only the shell decides that, from what the user confirmed
    // in Save As (see `replacing`); the page never can.
    const closed = { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    for (let tries = 1; ; tries += 1) {
      const there = await besideOf(chosen.filePath);
      if (studio !== open) return closed;
      // The names of the SRT files are asked for last, at a revision of the project that render.start
      // is held to: where another client renamed a subtitle track meanwhile, the engine refuses it as
      // stale_revision before it writes or replaces anything, and the export is prepared again.
      const { names: srts, revision } = there === null ? { names: [], revision: null } : await srtFilesOf(open, chosen.filePath, options);
      if (studio !== open) return closed;
      const conflicts = replacing(chosen.filePath, options, there, srts);
      let { replace, blocking } = conflicts;
      if (blocking && there && srts?.length) {
        const names = new Set(srts.map(sameName));
        const existing = there.filter(file => names.has(sameName(file)));
        const other = replacing(chosen.filePath, options, there.filter(file => !names.has(sameName(file))), srts);
        // Confirm exactly the sidecars of this revision, never a partial or fallback film.
        if (existing.length && other.blocking === null) {
          const answer = await dialog.showMessageBox(window, {
            type: 'warning', buttons: [words.replace, words.cancel], defaultId: 1, cancelId: 1, noLink: true,
            message: words.replaceFilms(existing.length, srts.length), detail: existing.join('\n'),
          });
          if (studio !== open) return closed;
          if (answer?.response !== 0) return { ok: true, result: { cancelled: true } };
          replace = true;
          blocking = null;
        } else if (other.blocking) blocking = other.blocking;
      }
      // A file beside the film that Save As did not ask of: refused naming that file, not the film
      // that the user just confirmed, as the engine would refuse it.
      if (blocking !== null) {
        const reason = blocking.toLowerCase().endsWith('.part') ? 'part_exists' : 'exists';
        return { ok: false, error: { code: -32001, message: `${blocking} is there already.`, data: { reason, path: blocking } } };
      }
      const started = await answered(open.session.call('render.start', { ...options, path: chosen.filePath, replace, ...(revision === null ? {} : { revision }) }));
      if (!started.ok && started.error.data?.reason === 'stale_revision' && revision !== null && tries < RENDER_TRIES && studio === open) continue;
      if (started.ok && typeof started.result?.job === 'string' && !open.jobs.has(started.result.job)) open.jobs.set(started.result.job, { path: chosen.filePath });
      return started;
    }
  });
  // Photos (PROTOCOL.md, "Exporting photos"): written into a folder that the user chose in the dialog of the system, as a job of the
  // queue of exports, which the page follows by `render.progress` and cancels as it cancels the export of a timeline. The dialog
  // opens where the last export of photos went, else in the folder of the project.
  ipcMain.handle('clavilux:engine-photo-export', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const params = photoExportOf(asked);
    const words = WORDS[spoken(asked?.language)];
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words.exportPhotos, defaultPath: open.photoFolder ?? path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..')),
      properties: ['openDirectory', 'createDirectory'],
    }));
    const chosen = result.canceled ? undefined : result.filePaths.find(one => typeof one === 'string' && path.isAbsolute(one));
    if (chosen === undefined) return { ok: true, result: null };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    open.photoFolder = chosen;
    const started = await answered(open.session.call('photo.export', { ...params, folder: chosen }));
    // The page cancels it, and shows its folder, as an export that it started.
    if (started.ok && typeof started.result?.job === 'string' && !open.jobs.has(started.result.job)) {
      open.jobs.set(started.result.job, { path: chosen, folder: true });
    }
    return started;
  });
  // The picture of a watermark of an export: chosen in the dialog of the system, and named to the
  // page by a name of the shell's own, which `engine-render` alone takes back. The page names no path.
  ipcMain.handle('clavilux:engine-watermark', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const words = WORDS[spoken(asked?.language)];
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words.chooseWatermark, properties: ['openFile'],
      filters: [{ name: words.stills, extensions: STILL_ENDINGS }, { name: words.allFiles, extensions: ['*'] }],
    }));
    const chosen = result.canceled ? undefined : result.filePaths.find((one) => typeof one === 'string' && path.isAbsolute(one));
    if (chosen === undefined) return { ok: true, result: null };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    return { ok: true, result: { image: keepWatermark(open, chosen), name: path.basename(chosen) } };
  });
  ipcMain.handle('clavilux:engine-reveal', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    // Only the file of an export that this window started, where the engine said it wrote it, or the folder that an export of
    // photos wrote into: the page names no path. What is no folder by then is shown where it lies, and not opened.
    const job = typeof asked?.job === 'string' ? studio?.jobs.get(asked.job) : undefined;
    if (!job || !existsSync(job.path)) return false;
    const folder = job.folder ? folderToOpen(job.path) : undefined;
    if (folder !== undefined) return (await shell.openPath(folder)) === '';
    shell.showItemInFolder(job.path);
    return true;
  });
  // --- The Deliver page (plan of phase 5, T11). ---
  // The folder that its jobs render into: chosen in the dialog of the system, and named to the page by a name of the shell's
  // own, with its path to read. The page names no folder.
  ipcMain.handle('clavilux:engine-deliver-folder', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const chosen = await deliverFolderOf(open, { language: asked?.language });
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    return { ok: true, result: chosen };
  });
  // Jobs added to the render queue (`render.queue.add`): 1 to 64, each what an export of the window may ask and no more, into
  // the folder that the page names as the shell named it, or one chosen now. Every job is looked through before the dialog
  // opens. The engine refuses a file that is there unless its job says `replace`, which the user says of each job in the form;
  // the answer says the folder too, for the page to keep.
  ipcMain.handle('clavilux:engine-queue-add', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const jobs = asked?.jobs;
    if (!Array.isArray(jobs) || jobs.length === 0 || jobs.length > 64) throw new Error('Name 1 to 64 jobs to add to the render queue.');
    const made = jobs.map((job) => deliverJobOf(open, job));
    const offset = asked?.utc_offset;
    if (offset !== undefined && !wholeOf(offset, -720, 840)) throw new Error('The clock of a job is -720 to 840 minutes ahead of UTC.');
    const folder = await deliverFolderOf(open, asked);
    if (folder === null) return { ok: true, result: null };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    const added = await answered(open.session.call('render.queue.add', {
      jobs: made.map((job) => ({ settings: { ...job.settings, path: path.join(folder.path, job.leaf) }, ...job.said })),
      ...(offset === undefined ? {} : { utc_offset: offset }),
    }));
    return added.ok ? { ok: true, result: { jobs: Array.isArray(added.result?.jobs) ? added.result.jobs : [], folder } } : added;
  });
  // A job that waits, changed (`render.queue.change`): its name and the name of its preset, and with `change` its settings whole,
  // as a job that is added gives them. Its folder is the one that the page names as the shell named it, else the folder that the
  // job has in the queue of the engine: never one that the page says.
  ipcMain.handle('clavilux:engine-queue-change', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const id = asked?.job;
    if (typeof id !== 'string' || !/^job-\d{1,12}$/.test(id)) throw new Error('Name the job of the render queue to change.');
    const said = (what) => {
      const value = asked?.[what];
      if (value === undefined) return {};
      if (typeof value !== 'string' || value.length === 0 || value.length > MOST_JOB_NAME) throw new Error(`The ${what} of a job is of 1 to 200 characters.`);
      return { [what]: value };
    };
    const params = { job: id, ...said('name'), ...said('preset') };
    if (asked?.change !== undefined) {
      const made = deliverJobOf(open, asked.change);
      let folder = typeof asked?.folder === 'string' ? DELIVER_FOLDERS.get(open)?.get(asked.folder) : undefined;
      if (folder === undefined) {
        const listed = await answered(open.session.call('render.queue.list', {}));
        if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
        if (!listed.ok) return listed;
        const file = (Array.isArray(listed.result?.jobs) ? listed.result.jobs : []).find((job) => job?.id === id)?.settings?.path;
        if (typeof file !== 'string' || !path.isAbsolute(file)) return { ok: false, error: { code: -32602, message: 'That job is not in the render queue.', data: { reason: 'missing', job: id } } };
        folder = path.dirname(file);
      }
      params.settings = { ...made.settings, path: path.join(folder, made.leaf) };
      Object.assign(params, made.said);
    }
    return answered(open.session.call('render.queue.change', params));
  });
  // What a job of the Render Settings would write, were it added now (`render.queue.name`), for the page to show as the name is
  // typed: the job is looked through and its file put into its folder exactly as `engine-queue-add` does it. The folder is the one
  // that the page names as the shell named it; else, of a job that is being changed (`editing`, which is then not in its own way),
  // the one that the job has in the queue of the engine. With neither, no folder is chosen yet (it is asked for as the job is
  // added): the name is worked out as of the folder of the project, and nothing is said of what would be in its way (`placed` is
  // false). The page is answered the name, the names of the files without their folders, which of them are there, and the job
  // that writes one of them: no path.
  ipcMain.handle('clavilux:engine-queue-name', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const made = deliverJobOf(open, asked?.job);
    const offset = asked?.utc_offset;
    if (offset !== undefined && !wholeOf(offset, -720, 840)) throw new Error('The clock of a job is -720 to 840 minutes ahead of UTC.');
    const editing = asked?.editing;
    if (editing !== undefined && (typeof editing !== 'string' || !/^job-\d{1,12}$/.test(editing))) throw new Error('Name the job of the render queue that is being changed.');
    let folder = typeof asked?.folder === 'string' ? DELIVER_FOLDERS.get(open)?.get(asked.folder) : undefined;
    if (folder === undefined && editing !== undefined) {
      const listed = await answered(open.session.call('render.queue.list', {}));
      if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
      if (!listed.ok) return listed;
      const file = (Array.isArray(listed.result?.jobs) ? listed.result.jobs : []).find((job) => job?.id === editing)?.settings?.path;
      if (typeof file === 'string' && path.isAbsolute(file)) folder = path.dirname(file);
    }
    const placed = folder !== undefined;
    if (!placed) folder = path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..'));
    const named = await answered(open.session.call('render.queue.name', {
      settings: { ...made.settings, path: path.join(folder, made.leaf) },
      ...(made.said.preset === undefined ? {} : { preset: made.said.preset }),
      ...(offset === undefined ? {} : { utc_offset: offset }),
      ...(editing === undefined ? {} : { job: editing }),
    }));
    if (!named.ok) return named;
    const said = plainOf(named.result) ? named.result : {};
    const leaves = (files) => (Array.isArray(files) ? files.filter((file) => typeof file === 'string').map((file) => path.basename(file)) : []);
    return {
      ok: true,
      result: {
        name: typeof said.name === 'string' ? said.name : null,
        ...(Number.isFinite(said.estimated_bytes) ? { estimated_bytes: said.estimated_bytes } : {}),
        ...(placed && Number.isFinite(said.available_bytes) ? { available_bytes: said.available_bytes } : {}),
        files: leaves(said.files),
        exists: placed ? leaves(said.exists) : [],
        duplicate: placed && typeof said.duplicate === 'string' ? said.duplicate : null,
        variables: Array.isArray(said.variables) ? said.variables.filter((variable) => typeof variable === 'string') : [],
        ...(typeof said.clips_name === 'string' ? { clips_name: said.clips_name } : {}),
        placed,
      },
    };
  });
  // The file of a job of the queue shown in its folder (of photos and of a job of clips, their folder opened): the job is named by
  // its id, and the file is the one that the queue of the engine says it wrote, or writes. The page names no path.
  ipcMain.handle('clavilux:engine-queue-reveal', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open || typeof asked?.job !== 'string') return false;
    const listed = await answered(open.session.call('render.queue.list', {}));
    if (studio !== open || !listed.ok) return false;
    const job = (Array.isArray(listed.result?.jobs) ? listed.result.jobs : []).find((one) => one?.id === asked.job);
    const there = (one) => typeof one === 'string' && !/^[\\/]{2}/.test(one) && path.isAbsolute(one) && existsSync(one);
    // The queue is kept in `renders.json`, beside the project, which may come from anyone: only a folder is opened.
    // A job of clips writes a film of each clip into a folder, which is its `output`: the folder is opened, or that of a film that
    // it wrote where it says none.
    if (job?.kind !== 'photos' && job?.settings?.mode === 'clips') {
      const written = Array.isArray(job.result?.written) ? job.result.written.find(there) : undefined;
      const folder = [job.output, written === undefined ? undefined : path.dirname(written)]
        .filter(there).map(folderToOpen).find((one) => one !== undefined);
      return folder === undefined ? false : (await shell.openPath(folder)) === '';
    }
    const file = [job?.result?.path, job?.output].find(there);
    if (file === undefined) return false;
    const folder = job.kind === 'photos' ? folderToOpen(file) : undefined;
    if (folder !== undefined) return (await shell.openPath(folder)) === '';
    shell.showItemInFolder(file);
    return true;
  });
  // Render presets: a file of them is read where the dialog of the system chose it, and written where Save As says.
  ipcMain.handle('clavilux:engine-render-presets-import', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const words = WORDS[spoken(asked?.language)];
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words.importPresets, properties: ['openFile'],
      filters: [{ name: words.presets, extensions: ['json'] }, { name: words.allFiles, extensions: ['*'] }],
    }));
    const chosen = result.canceled ? undefined : result.filePaths.find((one) => typeof one === 'string' && path.isAbsolute(one));
    if (chosen === undefined) return { ok: true, result: null };
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    return answered(open.session.call('render.presets.import', { path: chosen }));
  });
  ipcMain.handle('clavilux:engine-render-presets-export', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const presets = asked?.presets;
    if (!Array.isArray(presets) || presets.length === 0 || presets.length > 200 || !presets.every((one) => typeof one === 'string' && one) || new Set(presets).size !== presets.length) {
      throw new Error('Name the presets to export by their ids, each once.');
    }
    const words = WORDS[spoken(asked?.language)];
    const folder = path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..'));
    const chosen = await dialog.showSaveDialog(window, dialogOptions({
      title: words.exportPresets, defaultPath: path.join(folder, `${fileNameOf(asked?.name)}.json`),
      filters: [{ name: words.presets, extensions: ['json'] }],
      // Windows and macOS ask before a file is replaced; Linux only where it is told to.
      properties: ['showOverwriteConfirmation'],
    }));
    if (chosen.canceled) return { ok: true, result: null };
    if (typeof chosen.filePath !== 'string' || !path.isAbsolute(chosen.filePath)) throw new Error('Choose a whole path in Save As.');
    if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
    // Save As asked before a file there is replaced; the engine replaces only a file.
    return answered(open.session.call('render.presets.export', { presets: [...presets], path: chosen.filePath, overwrite: true }));
  });
  // --- The end of the Deliver page. ---
  ipcMain.handle('clavilux:engine-open-plugin-folder', async event => {
    checkSender(event);
    const open = studio;
    if (!open) return false;
    const { folder } = await open.session.call('plugins.list', {});
    if (open !== studio || typeof folder !== 'string' || !path.isAbsolute(folder) || /^[\\/]{2}/.test(folder)) return false;
    mkdirSync(folder, { recursive: true });
    return (await shell.openPath(folder)) === '';
  });
  ipcMain.handle('clavilux:engine-open-lut-folder', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    // Open LUT Folder (Reference Manual 20, p. 3409): only a folder that the engine lists as a root
    // of LUTs now (`luts.list`), the one the page names among them, never another path.
    const open = studio;
    const named = asked?.path;
    if (!open || typeof named !== 'string' || !path.isAbsolute(named)) return false;
    const listed = await answered(open.session.call('luts.list', null));
    const roots = listed.ok && Array.isArray(listed.result?.roots) ? listed.result.roots : [];
    const root = roots.find(each => typeof each?.path === 'string' && path.isAbsolute(each.path) && each.path === named);
    if (!root || studio !== open) return false;
    // The folder by its own path, as that of an export is: a root may be a link that the project holds, and lead to a file or
    // to a package of macOS, which would be run.
    const folder = folderToOpen(root.path);
    if (folder === undefined) return false;
    const failed = await shell.openPath(folder);
    if (failed) throw new Error(failed);
    return true;
  });
  // The page says how much room the studio has, or that none is shown: the window is zoomed out where it has too little.
  ipcMain.on('clavilux:studio-room', (event, asked) => {
    checkSender(event);
    const size = (value) => typeof value === 'number' && Number.isFinite(value) && value > 0 && value < 100000;
    const measured = asked === null ? null
      : size(asked?.width) && size(asked?.height) && size(asked?.studioWidth) && size(asked?.studioHeight)
        ? { width: asked.width, height: asked.height, studioWidth: asked.studioWidth, studioHeight: asked.studioHeight } : undefined;
    if (measured === undefined) return;
    const fit = fitOf(measured);
    // A change of less than a percent is the page measured again at the zoom that it was given: it is not followed, so that
    // the zoom does not go to and fro.
    if (fit !== null && zoomFit !== null && Math.abs(fit - zoomFit) < 0.01) return;
    zoomFit = fit;
    applyZoom();
  });
  ipcMain.handle('clavilux:left-key', (event, asked) => {
    checkSender(event);
    // macOS keeps its menu, to which a key that the page did not take goes on by itself (`viewMenu`): none is handed back.
    if (process.platform === 'darwin') return false;
    return pageLeftKey(asked);
  });
  ipcMain.handle('clavilux:engine-view-rect', (event, rect) => {
    checkSender(event);
    refuseStudioElsewhere();
    takeViewRect(rect);
  });
  ipcMain.handle('clavilux:engine-view-show', (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    takeViewShown(asked);
  });
  ipcMain.handle('clavilux:engine-close', async (event) => {
    checkSender(event);
    await inStudioTurn(closeStudio);
  });
  // --- The text files of the AI tools (spec of the video AI round, §17.1): the script of IntelliScript, subtitles to import and the
  // cuts of the Scene Detect window are read where the dialog of the system chose them, and a transcription, subtitles and cuts are
  // written where Save As says. The page is told the name and the text of a file that it read, never where it lies; the engine is
  // given the text alone.
  ipcMain.handle('clavilux:engine-choose-text-file', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const kind = textKindOf(asked?.kind, TEXT_OPENED);
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const words = WORDS[spoken(asked?.language)];
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words[kind.title], defaultPath: path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..')), properties: ['openFile'],
      filters: [{ name: words[kind.files], extensions: kind.endings }, { name: words.allFiles, extensions: ['*'] }],
    }));
    const chosen = result.canceled ? undefined : result.filePaths.find((one) => typeof one === 'string' && path.isAbsolute(one));
    if (chosen === undefined) return { ok: true, result: null };
    return answered(readTextFile(chosen).then((text) => ({ name: path.basename(chosen), text })));
  });
  ipcMain.handle('clavilux:engine-save-text-file', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const kind = textKindOf(asked?.kind, TEXT_SAVED);
    const text = asked?.text;
    if (typeof text !== 'string') throw new Error('Give the text to write.');
    if (text.length > TEXT_FILE_MOST) throw new Error('The text is larger than 16 MiB.');
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    const words = WORDS[spoken(asked?.language)];
    const named = textFileName(asked?.name, kind.endings);
    const chosen = await dialog.showSaveDialog(window, dialogOptions({
      title: words[kind.title], defaultPath: path.join(path.resolve(open.project, ...STUDIO_FOLDER.map(() => '..')), named.file),
      filters: [{ name: words[kind.files], extensions: named.endings }],
      // Windows and macOS ask before a file is replaced; Linux only where it is told to.
      properties: ['showOverwriteConfirmation'],
    }));
    if (chosen.canceled) return { ok: true, result: null };
    if (typeof chosen.filePath !== 'string' || !path.isAbsolute(chosen.filePath)) throw new Error('Choose a whole path in Save As.');
    // Written beside the file and then put in its place: a file that Save As replaces stays as it was if that fails.
    return answered(writeTextWhole(chosen.filePath, text).then(() => ({ path: chosen.filePath })));
  });
  // --- The AI models (spec of the photo tiers, §12.7). The page names a model or a runtime by its id, and no file, no address and no
  // folder: the engine says what an entry is and where its files go (`ai.models`), and the shell fetches them from the hosts that may
  // be fetched into the folder of AI alone (`models.cjs`), takes in a file only where the dialog of the system chose it (`ai.import`),
  // and opens a licence only where it lies in that folder. How a download goes is told among the events of the engine
  // (`model-download`), of whatever project is open: the models are this computer's, and not a project's.
  ipcMain.handle('clavilux:models-active', event => {
    checkSender(event);
    return aiModels.activeDownloads();
  });
  ipcMain.handle('clavilux:models-download', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const model = aiModels.modelOf(asked);
    // The files of the device named, with those of none (spec of the video AI round, §8.5); all of them where none is named.
    const device = asked?.device;
    if (device !== undefined && device !== 'cpu' && device !== 'gpu') throw new Error('A model is downloaded for the processor (cpu) or the graphics card (gpu).');
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    return answered(aiModels.downloadModel(model, {
      root: aiModels.aiRoot(process.env, process.platform),
      listed: () => open.session.call('ai.models', {}),
      // Checked by the engine that is open once the files are in place, which may be another than the one that listed them.
      verify: () => (studio?.session.alive ? studio.session.call('ai.verify', { model }) : Promise.resolve(null)),
      tell: (what) => tellStudio(studio?.number ?? null, { kind: 'model-download', model, ...what }),
      ...(device === undefined ? {} : { device }),
    }));
  });
  ipcMain.handle('clavilux:models-cancel', (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    return aiModels.cancelDownload(aiModels.modelOf(asked));
  });
  // The files of a model or a runtime chosen in the dialog of the system, each taken in by the engine as the file of its name
  // (`ai.import`), one after the other: the first that the engine refuses is answered. The dialog speaks the language that the page
  // said last, as the menu of the tray does.
  ipcMain.handle('clavilux:models-import', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const model = aiModels.modelOf(asked);
    const open = studio;
    if (!open) return { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    // A file is taken in through the part that a download writes: not while one runs.
    const busy = { ok: false, error: { code: null, message: `${model} is being downloaded.`, data: { reason: 'running' } } };
    if (aiModels.downloading(model)) return busy;
    const words = trayWords();
    const result = await dialog.showOpenDialog(window, dialogOptions({
      title: words.importModel, properties: ['openFile', 'multiSelections'],
      filters: [{ name: words.modelFiles, extensions: aiModels.importedEndings(process.platform) }, { name: words.allFiles, extensions: ['*'] }],
    }));
    const chosen = result.canceled ? [] : result.filePaths.filter((one) => typeof one === 'string' && path.isAbsolute(one));
    if (chosen.length === 0) return { ok: true, result: null };
    let stood = { ok: true, result: null };
    for (const file of chosen) {
      if (studio !== open) return { ok: false, error: { code: null, message: 'The project of the studio was closed meanwhile.', data: null } };
      if (aiModels.downloading(model)) return busy;
      stood = await answered(open.session.call('ai.import', { model, path: file }));
      if (!stood.ok) return stood;
    }
    return stood;
  });
  // The licence that came with a model or a runtime, opened with the viewer of the system: the first of its licence files that the
  // engine says is in place, and only where it lies in the folder of AI. False where there is none.
  ipcMain.handle('clavilux:models-licence', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const model = aiModels.modelOf(asked);
    const open = studio;
    if (!open) return false;
    const listed = await answered(open.session.call('ai.models', {}));
    if (studio !== open || !listed.ok) return false;
    const file = aiModels.licenceOf(listed.result, model, aiModels.aiRoot(process.env, process.platform));
    if (file === null || !existsSync(file)) return false;
    // A licence is text. An extensionless LICENSE has no default viewer on Windows.
    if ((await stat(file)).size > 2 * 1024 * 1024) {
      shell.showItemInFolder(file);
    } else {
      await dialog.showMessageBox(window, {
        type: 'info', message: model + ' · ' + path.basename(file),
        detail: await readFile(file, 'utf8'), noLink: true,
      });
    }
    return true;
  });
  installVoice();
  for (const one of Object.values(assistants)) installAssistant(one);
}
// --- The voice of Breeze TTS 2 (`voice.cjs`): the commands `clavilux voice …` of the program, which owns Breeze. ---
/** The jobs of the voice that run: an install, a start, a take. How each goes is told to the main window. */
const voiceJobs = voice.voiceJobs({ spawn, kill: killTree, tell: (what) => tell('clavilux:voice-event', what) });
/** The takes that `say` wrote, by the word that names each to the page: its file, and the folder of the project that it is of. */
const voiceTakes = new Map();
let voiceTakesMade = 0;
const voiceRefused = (code, message) => ({ ok: false, error: { code, message } });
/** Run a short command of the voice as `setup` is run, and answer as the program did: with its result, or with its error. */
async function runVoice(words, input = '', timeout = voice.TIMEOUTS.status) {
  try {
    return voice.answerOf(await runProgram(['voice', ...words, '--json'], input, SETUP_OUTPUT_MOST, { timeout }));
  } catch (error) {
    return voiceRefused('program', error?.message ?? String(error));
  }
}
/** Run a job of the voice (`install`, `start`, `say`), in the home folder unless another is named, for as long as it may take. */
async function runVoiceJob(job, input = '', cwd = null) {
  if (askingLoginShell) await askingLoginShell;
  const command = programCommand(['voice', job, '--json']);
  if (!command) return voiceRefused('program', NO_SETUP);
  return voiceJobs.run(job, command, input, { cwd: cwd ?? app.getPath('home'), timeout: voice.TIMEOUTS[job] });
}
/** The file of media of the project of a studio, by its id, as the engine has it; null where it has no such media. */
async function voiceMediaFile(open, media) {
  try {
    const got = await open.session.call('project.get');
    const found = Array.isArray(got?.project?.media) ? got.project.media.find((each) => each?.id === media) : undefined;
    return typeof found?.path === 'string' && path.isAbsolute(found.path) ? found.path : null;
  } catch {
    return null;
  }
}
/**
 * The document that a command reads of what the page asked (`sayAskedOf`, `saveAskedOf`): with the file of the media of its
 * recording, where it names one, or the refusal to answer where the project has no such media.
 */
async function voiceInputOf(asked) {
  if (asked.reference === undefined) return { input: { ...asked } };
  const open = studio;
  if (!open) return { refused: voiceRefused('project', 'No project is open in the studio.') };
  const file = await voiceMediaFile(open, asked.reference.media);
  if (file === null) return { refused: voiceRefused('media', 'The clip is no longer in the project.') };
  return { input: voice.withFile(asked, file) };
}
/**
 * Answer the main window about the voice: its status and settings, its install (with the licence that the user accepts first),
 * start, stop and removal, the saved voices, and takes. A take is written into the folder `Voiceover` beside the project of the
 * studio, named to the page by a word, played to it by its bytes, and placed at a frame of a timeline as one step: its file taken
 * in as media of the project (`media.inspect`, `add_media`) and laid over a track of sound, or a new one, in one transaction.
 */
function installVoice() {
  ipcMain.handle('clavilux:voice-status', (event) => {
    checkSender(event);
    return runVoice(['status']);
  });
  // A change of the settings is written in turn with the others that the program writes.
  ipcMain.handle('clavilux:voice-settings', (event, asked) => {
    checkSender(event);
    const settings = voice.settingsOf(asked);
    return writeVoice(() => runVoice(['settings'], JSON.stringify(settings), voice.TIMEOUTS.settings));
  });
  ipcMain.handle('clavilux:voice-install', (event) => {
    checkSender(event);
    return runVoiceJob('install');
  });
  ipcMain.handle('clavilux:voice-start', (event) => {
    checkSender(event);
    return runVoiceJob('start');
  });
  ipcMain.handle('clavilux:voice-stop', (event) => {
    checkSender(event);
    return runVoice(['stop'], '', voice.TIMEOUTS.stop);
  });
  // Not while an install, a start or a take runs, which would write into what is being removed.
  ipcMain.handle('clavilux:voice-uninstall', (event) => {
    checkSender(event);
    if (voiceJobs.jobs().length > 0) return voiceRefused('voice_busy', 'Wait until what runs of the voice ends, or cancel it.');
    return writeVoice(() => runVoice(['uninstall'], '', voice.TIMEOUTS.uninstall));
  });
  ipcMain.handle('clavilux:voice-voices', (event) => {
    checkSender(event);
    return runVoice(['voices'], '', voice.TIMEOUTS.voices);
  });
  ipcMain.handle('clavilux:voice-save', async (event, asked) => {
    checkSender(event);
    const { input, refused } = await voiceInputOf(voice.saveAskedOf(asked));
    if (refused) return refused;
    return writeVoice(() => runVoice(['voices', '--save'], JSON.stringify(input), voice.TIMEOUTS.save));
  });
  ipcMain.handle('clavilux:voice-delete', (event, asked) => {
    checkSender(event);
    const name = voice.voiceNameOf(asked?.name);
    return writeVoice(() => runVoice(['voices', '--delete', name], '', voice.TIMEOUTS.delete));
  });
  // A take of the project of the studio, into its folder `Voiceover`.
  ipcMain.handle('clavilux:voice-say', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const said = voice.sayAskedOf(asked);
    const open = studio;
    if (!open) return voiceRefused('project', 'No project is open in the studio.');
    const { input, refused } = await voiceInputOf(said);
    if (refused) return refused;
    const out = voice.takePath(open.workspace, new Date(), existsSync);
    try {
      await mkdir(path.dirname(out), { recursive: true });
    } catch (error) {
      return voiceRefused('folder', `The folder of the voiceovers could not be made: ${error.message}`);
    }
    const answer = await runVoiceJob('say', JSON.stringify({ ...input, out }), open.workspace);
    if (!answer.ok) return answer;
    const seconds = answer.result?.seconds;
    voiceTakesMade += 1;
    const take = `take-${voiceTakesMade}`;
    voiceTakes.set(take, { file: out, workspace: open.workspace });
    return {
      ok: true,
      result: { take, name: path.basename(out), seconds: typeof seconds === 'number' && Number.isFinite(seconds) && seconds >= 0 ? seconds : null },
    };
  });
  ipcMain.handle('clavilux:voice-cancel', (event, asked) => {
    checkSender(event);
    if (!voice.JOBS.includes(asked?.job)) throw new Error('A job of the voice is an install, a start or a take.');
    return voiceJobs.cancel(asked.job);
  });
  ipcMain.handle('clavilux:voice-jobs', (event) => {
    checkSender(event);
    return voiceJobs.jobs();
  });
  // The bytes of a take, to be listened to in the page; null where it is gone or too large.
  ipcMain.handle('clavilux:voice-take', async (event, asked) => {
    checkSender(event);
    const kept = typeof asked?.take === 'string' ? voiceTakes.get(asked.take) : undefined;
    if (kept === undefined) return null;
    try {
      const found = await stat(kept.file);
      if (!found.isFile() || found.size > voice.TAKE_MOST) return null;
      return new Uint8Array(await readFile(kept.file));
    } catch {
      return null;
    }
  });
  ipcMain.handle('clavilux:voice-place', async (event, asked) => {
    checkSender(event);
    refuseStudioElsewhere();
    const kept = typeof asked?.take === 'string' ? voiceTakes.get(asked.take) : undefined;
    if (kept === undefined) throw new Error('That take is none that was made here.');
    const { timeline, track = null, at, revision, name = 'Voiceover' } = asked;
    const id = (value) => typeof value === 'string' && value !== '' && value.length <= 64;
    if (!id(timeline)) throw new Error('A timeline is named by its id.');
    if (track !== null && !id(track)) throw new Error('A track is named by its id, or null for a new one.');
    if (!Number.isSafeInteger(at) || at < 0) throw new Error('A take is placed at a frame of the timeline.');
    if (revision !== undefined && (!Number.isSafeInteger(revision) || revision < 0)) throw new Error('A revision is a whole number.');
    if (typeof name !== 'string' || name.trim() === '' || name.length > 64) throw new Error('A new track is named by 1 to 64 characters.');
    const open = studio;
    const closed = { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } };
    if (!open) return closed;
    if (directoryKey(kept.workspace) !== directoryKey(open.workspace)) {
      return { ok: false, error: { code: null, message: 'The take was made for another project.', data: null } };
    }
    const inspected = await answered(open.session.call('media.inspect', { paths: [kept.file] }));
    if (!inspected.ok) return inspected;
    const media = Array.isArray(inspected.result?.media) ? inspected.result.media[0] : undefined;
    if (media === null || typeof media !== 'object' || Array.isArray(media)) {
      return { ok: false, error: { code: null, message: 'The engine did not read the take.', data: null } };
    }
    if (studio !== open) return closed;
    // The media, the new track where none is named, and the take laid over the track from the frame: one step to undo.
    const ops = [
      { op: 'add_media', media: { ...media, id: '$voiceover' } },
      ...(track === null ? [{
        op: 'add_track', timeline, track: { id: '$track', kind: 'audio', name, enabled: true, locked: false, clips: [], transitions: [] },
      }] : []),
      { edit: 'overwrite', timeline, source: { kind: 'media', media: '$voiceover' }, at, video_track: null, audio_track: track ?? '$track' },
    ];
    return answered(open.session.call('transaction.apply', { ops, ...(revision === undefined ? {} : { revision }) }));
  });
  // The licence of the weights, at the one address that the shell knows.
  ipcMain.handle('clavilux:voice-licence', async (event) => {
    checkSender(event);
    await shell.openExternal(voice.LICENCE_URL);
  });
}
/** Answer the main window about an assistant, and the window in which it is set up. */
function installAssistant(one) {
  const { kind } = one;
  ipcMain.handle(`clavilux:${kind}-status`, async (event) => {
    checkSender(event);
    if (!programCommand([])) return null;
    // What is set up and how its assistant is doing, without the secret; whether this application
    // runs the assistant and starts it with itself; and how the last one ended badly.
    const answer = await runProgram([kind, '--status', '--json']);
    return { ...answer, own: one.child !== null, on: preferences[`${kind}On`], ended: one.ended };
  });
  ipcMain.handle(`clavilux:${kind}-start`, async (event, asked) => {
    checkSender(event);
    // It speaks the language of the page, also when it starts again with the application.
    keepAssistantLanguage(one, assistantLanguageOf(asked?.language));
    await startAssistant(one);
    // It runs again when the application is started again, until the user stops it.
    keepAssistantOn(one, true);
  });
  ipcMain.handle(`clavilux:${kind}-stop`, async (event) => {
    checkSender(event);
    keepAssistantOn(one, false);
    await stopAssistant(one);
  });
  ipcMain.handle(`clavilux:${kind}-forget`, async (event) => {
    checkSender(event);
    // An assistant goes on with what it read when it started, so it is stopped first.
    keepAssistantOn(one, false);
    await stopAssistant(one);
    return inTurn(() => runProgram([kind, '--forget', '--json']));
  });
  ipcMain.handle(`clavilux:${kind}-log`, (event) => {
    checkSender(event);
    shell.showItemInFolder(assistantLogPath(one));
  });
  if (one.writable) ipcMain.handle(`clavilux:${kind}-writable`, async (event, writable) => {
    checkSender(event);
    if (typeof writable !== 'boolean') throw new Error('Whether the assistant may change files is true or false.');
    // The program changes it only while no assistant runs. One that the application runs is
    // stopped first and started again after, with what was changed.
    const ran = one.child !== null;
    if (ran) await stopAssistant(one);
    let answer;
    try {
      answer = await inTurn(() => runProgram([kind, '--from-stdin'], JSON.stringify({ writable })));
    } finally {
      if (ran && !exiting) await startAssistant(one).catch(() => {});
    }
    return answer;
  });
  ipcMain.handle(`clavilux:${kind}-thinking`, async (event, asked) => {
    checkSender(event);
    const model = asked?.model ?? null;
    const effort = asked?.effort ?? null;
    if (model !== null && (typeof model !== 'string' || !model.trim() || model.length > 200)) {
      throw new Error('A model is named by its id, as the service lists it.');
    }
    if (effort !== null && !EFFORTS.includes(effort)) throw new Error('How hard the model thinks is one of default, off, low, high and max.');
    // As for whether it may change files: the program changes it only while no assistant runs.
    const ran = one.child !== null;
    if (ran) await stopAssistant(one);
    let answer;
    try {
      const chosen = JSON.stringify({ model: model === null ? null : model.trim(), effort });
      answer = await inTurn(() => runProgram([kind, '--from-stdin'], chosen));
    } finally {
      if (ran && !exiting) await startAssistant(one).catch(() => {});
    }
    return answer;
  });
  ipcMain.handle(`clavilux:${kind}-folder`, async (event) => {
    checkSender(event);
    // The folder that the program names, and no other: the page names none.
    const folder = (await runProgram([kind, '--status', '--json']))?.folder;
    if (typeof folder !== 'string' || !path.isAbsolute(folder)) throw new Error('The program named no folder of the assistant.');
    mkdirSync(folder, { recursive: true });
    const failed = await shell.openPath(folder);
    if (failed) throw new Error(failed);
  });
  ipcMain.handle(`clavilux:set-up-${kind}`, async (event, asked) => {
    checkSender(event);
    if (!programCommand([])) throw new Error(NO_SETUP);
    if (one.window) {
      one.window.focus();
      return one.closed;
    }
    one.asked = { language: spoken(asked?.language) };
    one.changed = false;
    // A window of its own, so that the secret is never in the window that shows what a model wrote.
    const opened = new BrowserWindow({
      parent: window, modal: true, width: 560, height: heightOnScreen(720), resizable: false, minimizable: false, maximizable: false,
      show: false, backgroundColor: barOf(themeLook).color, title: 'Clavilux',
      icon: path.join(__dirname, 'icon.ico'),
      webPreferences: { preload: path.join(__dirname, `${kind}-preload.cjs`), contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true },
    });
    one.window = opened;
    opened.setMenuBarVisibility(false);
    closeToTheWorld(opened);
    opened.on('close', (closing) => { if (one.storing) closing.preventDefault(); });
    opened.once('ready-to-show', () => opened.show());
    one.closed = new Promise((resolve) => {
      opened.once('closed', () => {
        if (one.window === opened) one.window = null;
        // The main window is told that something was stored, and nothing of it.
        resolve({ changed: one.changed });
      });
    });
    void opened.loadFile(one.page);
    return one.closed;
  });
  ipcMain.handle(`clavilux-${kind}:context`, async (event) => {
    checkAssistantSender(event, one);
    const status = await runProgram([kind, '--status', '--json']);
    return { ...one.asked, theme: lookToTell(), status };
  });
  ipcMain.handle(`clavilux-${kind}:store`, async (event, given) => {
    checkAssistantSender(event, one);
    // The things that the program reads, each of its kind. The program checks the rest.
    const document = {};
    for (const name of one.fields) {
      if (typeof given?.[name] === 'string') document[name] = given[name];
    }
    // An assistant that runs here goes on with what it read when it started. It is stopped while
    // that is stored, and started again with what is stored then. The window is not closed
    // meanwhile, so that whoever waits for it hears what was stored.
    const running = one.child !== null;
    one.storing = true;
    try {
      await stopAssistant(one);
      const answer = await inTurn(() => runProgram([kind, '--from-stdin'], JSON.stringify(document)));
      if (answer.stored) one.changed = true;
      return answer;
    } finally {
      one.storing = false;
      if (running && !exiting) void startAssistant(one).catch(() => {});
    }
  });
  ipcMain.handle(`clavilux-${kind}:open-page`, async (event, address) => {
    checkAssistantSender(event, one);
    // Only a console where what the assistant answers through is made.
    if (typeof address !== 'string' || !one.pages.includes(address)) throw new Error(`That page is not ${one.where}.`);
    await shell.openExternal(address);
  });
  ipcMain.handle(`clavilux-${kind}:close`, (event) => {
    checkAssistantSender(event, one);
    one.window.close();
  });
}
/**
 * Stop the sign-in to GitHub, if one runs. What it writes from now on, and its end, are told of
 * to nobody. Its input is closed, which the program takes for a stop, and the program and what
 * it started are ended where it has not ended a few seconds later.
 */
function stopSigningIn() {
  const child = signingIn;
  if (!child) return;
  signingIn = null;
  child.stdin.end();
  const timer = setTimeout(() => killTree(child), SIGN_IN_STOP_MS);
  child.once('close', () => clearTimeout(timer));
}
/** The last line that a program wrote for errors, as far as it has come, without the name that the program puts before it. */
function lastSaid(words) {
  const line = plain(words.rest) || words.lines.at(-1) || '';
  return short(line.replace(/^clavilux: /, ''), TAIL_LINE_CHARS);
}
/**
 * Start an assistant, unless the application runs it already. What it says of how it is doing
 * comes to the page a document at a time on `clavilux:` and the name of its command, and so does
 * its end: `{ ended: true, code, said }`, with how it ended and the last line that it wrote for
 * errors. What it writes for errors is kept in a log of its own.
 */
async function startAssistant(one) {
  if (askingLoginShell) await askingLoginShell;
  // A stop that is under way ends first: the program allows one assistant of a kind at a time.
  if (one.stopping) await one.stopping;
  // An application that is closing meanwhile starts nothing any more.
  if (one.child || exiting) return;
  const speaks = preferences[`${one.kind}Language`];
  const command = programCommand([one.kind, '--json', ...(speaks ? ['--language', speaks] : [])]);
  if (!command) throw new Error(NO_SETUP);
  mkdirSync(path.dirname(assistantLogPath(one)), { recursive: true });
  const log = createWriteStream(assistantLogPath(one), { flags: 'a' });
  log.on('error', () => {});
  const child = spawn(command.executable, command.args, {
    cwd: app.getPath('home'), env: command.env, windowsHide: true,
    detached: process.platform !== 'win32', stdio: ['pipe', 'pipe', 'pipe'],
  });
  one.child = child;
  one.ended = null;
  const words = listenForErrors(child);
  child.stderr.pipe(log);
  readDocuments(child.stdout, (line) => {
    // Each line is a document of JSON: how the assistant is doing. No line holds a secret.
    if (one.child !== child || line.length > ASSISTANT_LINE_MOST) return;
    let said = null;
    try { said = JSON.parse(line); } catch { return; }
    if (said !== null && typeof said === 'object' && !Array.isArray(said)) tell(`clavilux:${one.kind}`, said);
  });
  // An assistant that ended before it read is told of by how it ended.
  child.stdin.on('error', () => {});
  child.on('close', (code, signal) => {
    log.end();
    if (one.child !== child) return;
    one.child = null;
    const ended = { code: code ?? signal ?? null, said: lastSaid(words) };
    if (ended.code !== 0) one.ended = ended;
    if (!one.stopping && !exiting) assistantStopped(one);
    tell(`clavilux:${one.kind}`, { ended: true, ...ended });
  });
  let started = false;
  await new Promise((resolve, reject) => {
    child.once('spawn', () => { started = true; resolve(); });
    child.on('error', (error) => {
      // An assistant that started ends by itself, and its end is told of. One that did not never will.
      if (started) return;
      if (one.child === child) one.child = null;
      log.end();
      one.ended = { code: null, said: error.message };
      reject(new Error(`The assistant in ${one.name} could not be started: ${error.message}`));
    });
  });
}
/**
 * Stop an assistant that the application runs, if it runs. Its input is closed, which it takes for
 * a stop, and it and what it started are ended where it has not ended a few seconds later. The
 * promise is kept once it has ended, and broken where it is still there after that.
 */
function stopAssistant(one) {
  if (one.stopping) return one.stopping;
  const child = one.child;
  if (!child) return Promise.resolve();
  one.stopping = new Promise((resolve, reject) => {
    let timer = null;
    const done = () => { clearTimeout(timer); resolve(); };
    child.once('close', done);
    timer = setTimeout(() => {
      killTree(child);
      timer = setTimeout(() => {
        child.removeListener('close', done);
        reject(new Error(`The assistant in ${one.name} did not end.`));
      }, ASSISTANT_KILL_MS);
    }, ASSISTANT_STOP_MS);
    child.stdin.end();
  }).finally(() => { one.stopping = null; });
  return one.stopping;
}
/** Stop every assistant that the application runs. */
const stopAssistants = () => Promise.allSettled(Object.values(assistants).map(stopAssistant));
/** Remember whether an assistant is to run when the application starts. */
function keepAssistantOn(one, on) {
  if (preferences[`${one.kind}On`] === on) return;
  preferences[`${one.kind}On`] = on;
  keepPreferences();
}
/** Remember the language that an assistant says things in by itself, or none. */
function keepAssistantLanguage(one, language) {
  if (preferences[`${one.kind}Language`] === language) return;
  preferences[`${one.kind}Language`] = language;
  keepPreferences();
}
/** Whether the application can start with the system: a package on Windows and on macOS. */
function loginItemOffered() {
  return app.isPackaged && (process.platform === 'win32' || process.platform === 'darwin');
}
/**
 * What the system keeps of the start with the system beside whether it is on. On Windows it is
 * the program with HIDDEN, which is how it knows to wait in the tray. On macOS the application
 * itself is the item (the main service of SMAppService on macOS 13 and later), opened with no
 * arguments; it learns that it was opened at login from the system (`openedAtLogin`).
 */
function loginItemPlace() {
  return process.platform === 'win32' ? { path: process.execPath, args: [HIDDEN] } : {};
}
/**
 * Whether the application starts with the system, in the tray, where it can. On macOS the item can
 * be there and wait for the user to allow it, in the System Settings under Login Items, before the
 * system opens it: it is on, and waits for their approval.
 */
function loginItem() {
  if (!loginItemOffered()) return { offered: false, on: false, approval: false };
  const settings = app.getLoginItemSettings(loginItemPlace());
  const approval = process.platform === 'darwin' && settings.status === 'requires-approval';
  return { offered: true, on: settings.openAtLogin === true || approval, approval };
}
/** On Windows, the name of the value under which Columbina kept its start with the system: its AppUserModelId. */
const OLD_LOGIN_ITEM = 'dev.columbina.desktop';
/**
 * On Windows, where Columbina started with the system, Clavilux starts with it in its place: the item of Columbina, which
 * names a program that the update took away, is taken off. One that the user turned off in the Task Manager is taken off
 * without turning that of Clavilux on. On macOS the system keeps the item by the application itself.
 */
function carryLoginItem() {
  if (!loginItemOffered() || process.platform !== 'win32') return;
  try {
    const previous = place => app.getLoginItemSettings(place).launchItems?.find(item => item?.name === OLD_LOGIN_ITEM);
    let old = previous(loginItemPlace());
    if (!old && process.env.SystemRoot) {
      // Electron can filter launchItems by executable. Recover the previous path,
      // then let Electron verify the item and its Task Manager enabled state.
      const reg = path.win32.join(process.env.SystemRoot, 'System32', 'reg.exe');
      const query = require('node:child_process').spawnSync(reg, [
        'query', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run', '/v', OLD_LOGIN_ITEM,
      ], { windowsHide: true, timeout: 1500, encoding: 'utf8' });
      const entry = query.status === 0 && query.stdout?.match(/^\s*dev\.columbina\.desktop\s+REG_SZ\s+(?:"([^"\r\n]+)"|([^\r\n]+?\.exe))\s+--hidden\s*$/im);
      if (entry) {
        const oldPath = entry[1] || entry[2];
        if (path.win32.isAbsolute(oldPath) && path.win32.basename(oldPath).toLowerCase() === 'columbina.exe') {
          old = previous({ path: oldPath, args: [HIDDEN] });
        }
      }
    }
    if (old === undefined) return;
    if (old.enabled !== false) app.setLoginItemSettings({ openAtLogin: true, ...loginItemPlace() });
    app.setLoginItemSettings({ openAtLogin: false, name: OLD_LOGIN_ITEM, path: old.path, args: old.args ?? [] });
    noteRename(`The start with the system of ${old.path} was taken over by ${process.execPath}.`);
  } catch { /* The system keeps the item of Columbina; the user can turn that of Clavilux on in the settings. */ }
}
/** Whether the application was started at login: with HIDDEN on Windows, as the system says on macOS. */
function openedAtLogin() {
  if (process.argv.includes(HIDDEN)) return true;
  return process.platform === 'darwin' && app.isPackaged && app.getLoginItemSettings().wasOpenedAtLogin === true;
}
/** The language of the tray and of the menu of macOS: that of the page, as it said last, or that of the system. */
function shellLanguage() {
  const system = String(app.getLocale());
  return preferences.language ?? (system.startsWith('zh') ? 'zh-CN' : system.startsWith('ja') ? 'ja' : 'en');
}
/** The words of the tray: in the language of the page, as it said last, or of the system. */
function trayWords() {
  return WORDS[shellLanguage()];
}
/** The menu of the tray, in the words of the moment. */
function assistantStopped(one) {
  if (!window || window.isDestroyed() || window.isFocused()) return;
  const text = { 'zh-CN': '助手已停止，请在设置中查看详情', ja: 'アシスタントが停止しました。設定を確認してください', en: 'Assistant stopped. Open Settings for details.' };
  const title = one.name + ' · ' + text[shellLanguage()];
  tray?.setToolTip(title);
  if (Notification.isSupported()) {
    const notice = new Notification({ title });
    notice.on('click', showWindow);
    notice.show();
  }
}
function trayMenu() {
  const words = trayWords();
  tray.setContextMenu(Menu.buildFromTemplate([
    { label: words.open, click: showWindow },
    { type: 'separator' },
    { label: words.quit, click: quitFromTray },
  ]));
}
/**
 * The picture of the tray outside Windows (the menu bar of macOS): the icon of the application at
 * 16 points, drawn at 1× and at 2×, so that a display of Retina shows it sharp.
 */
function trayPicture() {
  const icon = nativeImage.createFromPath(path.resolve(__dirname, '../dist/clavilux-icon.png'));
  const picture = icon.resize({ width: 16, height: 16, quality: 'best' });
  picture.addRepresentation({ scaleFactor: 2, width: 32, height: 32, buffer: icon.resize({ width: 32, height: 32, quality: 'best' }).toPNG() });
  return picture;
}
/**
 * Put the window away, with an icon in the tray that brings it back. What runs goes on, the
 * assistants in Feishu and in WeCom among it, and what plays in the page, such as the music, is not heard.
 */
let pendingTrayHide = null;
function toTray() {
  if (!tray) {
    const image = process.platform === 'win32' ? path.join(__dirname, 'icon.ico') : trayPicture();
    tray = new Tray(image);
    tray.setToolTip('Clavilux');
    if (process.platform !== 'darwin') tray.on('click', showWindow);
    trayMenu();
  }
  if (studio) void studio.session.call('transport.pause', {}).catch(() => {});
  window.webContents.setAudioMuted(true);
  if (process.platform === 'darwin' && window.isFullScreen()) {
    if (!pendingTrayHide) {
      const closing = window;
      pendingTrayHide = () => {
        pendingTrayHide = null;
        if (window === closing && !closing.isDestroyed() && !quitting) closing.hide();
      };
      closing.once('leave-full-screen', pendingTrayHide);
      closing.setFullScreen(false);
    }
  } else window.hide();
  // The floating scopes, a child of the window, would stay over nothing and measure for no one.
  closeScopesWindow();
}
/** Show the window: from the tray, or where the application was started again while it ran. */
function showWindow() {
  if (!window || window.isDestroyed()) {
    wanted = true;
    return;
  }
  if (pendingTrayHide) {
    window.removeListener('leave-full-screen', pendingTrayHide);
    pendingTrayHide = null;
  }
  window.webContents.setAudioMuted(false);
  if (window.isMinimized()) window.restore();
  window.show();
  window.focus();
}
/** Quit from the tray: the window closes as it does where nothing keeps it, and the assistant stops. */
function quitFromTray() {
  quitting = true;
  window.close();
}
/**
 * The steps of zoom of the window, as a browser has them: Ctrl with plus or minus goes to the next one, Ctrl with 0 back to
 * 100 %. Each is a whole number of percent, where the levels of Electron, 1.2 to the power of the level, gave 109.5 %, 120 %,
 * 131.4 % and so on.
 */
const ZOOM_STEPS = [0.67, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];
/** The least that the window is zoomed to, whatever room the studio asks for. */
const LEAST_ZOOM = 0.5;
/**
 * The least room in which the studio is laid out, in pixels of the page. Where the window gives it less at the step that the
 * user chose, the whole window is zoomed out until it has this, as a smaller window of a fixed layout would look: the panels
 * of a page are not pressed into each other, and the pointer and the viewer of the engine stay where the page has them, since
 * the zoom of the window is the one that the page and the engine already measure by.
 */
const STUDIO_LEAST = { width: 960, height: 600 };
// The zoom at which the studio has its least room, as last measured by the page, or null where no studio is shown.
let zoomFit = null;
/** The zoom that the window has: the step that the user chose, or less where the studio would have too little room. */
function zoomWanted() {
  return Math.max(LEAST_ZOOM, Math.min(preferences.zoom, zoomFit ?? Infinity));
}
/** Zoom the window as is wanted, and have the page measure its viewer again where that changed. */
function applyZoom() {
  if (!window || window.isDestroyed()) return;
  const page = window.webContents;
  const factor = zoomWanted();
  if (Math.abs(page.getZoomFactor() - factor) < 0.005) return;
  page.setZoomFactor(factor);
  if (process.platform === 'win32' || process.platform === 'linux') {
    window.setTitleBarOverlay({ height: Math.round(titleBarThemes.moonveil.height * factor) });
  }
  // The pixels of the screen that the viewer covers change with the zoom: the page measures it again.
  tell('clavilux:engine-event', { kind: 'measure', session: studio?.number ?? null });
}
/** Go one step of zoom in (1) or out (-1), or back to 100 % (0), and keep it for the next start. */
function stepZoom(direction) {
  const visible = zoomWanted();
  if (direction > 0 && zoomFit !== null && visible >= zoomFit) return;
  const at = direction < 0 ? ZOOM_STEPS.findIndex(step => step >= visible) : ZOOM_STEPS.indexOf(preferences.zoom);
  preferences.zoom = direction === 0 ? 1 : ZOOM_STEPS[Math.max(0, Math.min(ZOOM_STEPS.length - 1, at + direction))];
  keepPreferences();
  applyZoom();
}
/**
 * The zoom at which the studio has its least room. What is not the studio (the tasks, the conversation, the head of the
 * window) keeps its size in pixels of the page at any zoom, as the page measured it; the window has so many pixels of the screen
 * whatever its zoom, as the shell reads them. Measured from the size of the window and not from the zoom that the page had when
 * it measured, which may have changed since. Null where nothing was measured: no studio is shown.
 */
function fitOf(measured) {
  if (measured === null) return null;
  const { width, height } = window.getContentBounds();
  return Math.min(width / (STUDIO_LEAST.width + measured.width - measured.studioWidth), height / (STUDIO_LEAST.height + measured.height - measured.studioHeight));
}
/**
 * What a key did through the menu that the window no longer has, where it is such a key: Ctrl with
 * plus, minus or 0 zooms the page, F11 puts the window in full screen and out of it; and from source,
 * Ctrl+R loads the page again and Ctrl+Shift+I or F12 shows its tools. Null for any other key.
 * F10, which brings a menu to a window of Windows that has one, is no such key: this window has
 * none, and F10 comes to the page with the keys after it, as a real key pressed on Windows showed.
 */
function menuAction(input) {
  if (input?.type !== 'keyDown' || input.alt || input.meta) return null;
  const key = input.key;
  const code = input.code;
  if (input.control && !input.shift && (key === '0' || code === 'Digit0' || code === 'Numpad0')) return 'zoom-reset';
  if (input.control && (key === '+' || key === '=' || code === 'NumpadAdd')) return 'zoom-in';
  if (input.control && !input.shift && (key === '-' || code === 'NumpadSubtract')) return 'zoom-out';
  if (!input.control && !input.shift && key === 'F11') return 'full-screen';
  if (app.isPackaged) return null;
  if (input.control && !input.shift && (key === 'r' || key === 'R')) return 'reload';
  if (input.control && input.shift && (key === 'i' || key === 'I')) return 'tools';
  if (!input.control && !input.shift && key === 'F12') return 'tools';
  return null;
}
/**
 * The keys that the page may want for itself: the studio zooms its timeline with Ctrl and plus or
 * minus, and F11 and F12 replace and place on top, as DaVinci Resolve has them. These are left to
 * the page, which asks for what the menu did only where it did not take the key (`pageLeftKey`).
 * Ctrl+R and Ctrl+Shift+I are taken here at once: the page has no use for them, and they must work
 * where the page itself does not.
 */
const PAGE_FIRST = new Set(['zoom-reset', 'zoom-in', 'zoom-out', 'full-screen']);
const pageFirst = (action, input) => PAGE_FIRST.has(action) || (action === 'tools' && input.key === 'F12');
/** Do what the menu did for a key. */
function doMenuAction(action) {
  const page = window.webContents;
  if (action === 'zoom-reset') stepZoom(0);
  else if (action === 'zoom-in') stepZoom(1);
  else if (action === 'zoom-out') stepZoom(-1);
  else if (action === 'full-screen') window.setFullScreen(!window.isFullScreen());
  else if (action === 'reload') page.reload();
  else if (action === 'tools') page.toggleDevTools();
}
/** A key that comes to the window: whether it was taken here, before the page. */
function pressed(input) {
  const action = menuAction(input);
  if (action === 'full-screen' && window.isFullScreen()) {
    window.setFullScreen(false);
    return true;
  }
  if (action === null || pageFirst(action, input)) return false;
  doMenuAction(action);
  return true;
}
/**
 * The page did not take a key that it was left: what the menu did for it is done now. Only such a
 * key is taken, described as `before-input-event` describes it.
 */
function pageLeftKey(asked) {
  const input = {
    type: 'keyDown', key: typeof asked?.key === 'string' ? asked.key : '', code: typeof asked?.code === 'string' ? asked.code : '',
    control: asked?.control === true, shift: asked?.shift === true, alt: asked?.alt === true, meta: asked?.meta === true,
  };
  const action = menuAction(input);
  if (action === null || !pageFirst(action, input)) return false;
  doMenuAction(action);
  return true;
}
/**
 * The menu View of macOS, where the window keeps the menu of the application: it does there what the keys of the menu that
 * the window has no more do on Windows (`menuAction`), and as there only where the window is the one in front. ⌘ with plus
 * or =, minus or 0 zooms the page, which measures its viewer again (`doMenuAction`); ⌃⌘F puts the window in full screen
 * and out of it; and from source ⌥⌘I shows the tools of the page. Nothing in it loads the page again. It speaks in the words
 * that it is given, those of `MENU_WORDS` in one language.
 */
function viewMenu(words) {
  const act = (action) => (_item, focused) => { if (window && focused === window && !window.isDestroyed()) doMenuAction(action); };
  return {
    label: words.view,
    submenu: [
      { label: words.actualSize, accelerator: 'CommandOrControl+0', click: act('zoom-reset') },
      { label: words.zoomIn, accelerator: 'CommandOrControl+Plus', click: act('zoom-in') },
      // The plus takes Shift on most keyboards: ⌘= zooms in as well, as Ctrl with = does on Windows, and is not shown twice.
      { label: words.zoomIn, accelerator: 'CommandOrControl+=', click: act('zoom-in'), visible: false, acceleratorWorksWhenHidden: true },
      { label: words.zoomOut, accelerator: 'CommandOrControl+-', click: act('zoom-out') },
      { type: 'separator' },
      { role: 'togglefullscreen', label: words.fullScreen },
      ...(app.isPackaged ? [] : [
        { type: 'separator' }, { label: words.developerTools, accelerator: 'Alt+CommandOrControl+I', click: act('tools') },
      ]),
    ],
  };
}
/**
 * Give macOS the menu of the application, which stands at the top of the screen, in the language of the tray: the keys that
 * copy and paste, close the window or leave, zoom the page or put the window in full screen go through it, and it is all the
 * menu that the application has there. Its menus hold every item, separator and key of those that Electron makes for the
 * roles `appMenu`, `fileMenu`, `editMenu` and `windowMenu`. Each item keeps its role, which gives it its key and what it does,
 * and is given its label in the words of macOS, which Electron shows there in the place of its own English. The menu Window
 * keeps its role too, so that macOS lists the windows in it, and Services is the menu of the services of macOS. A language
 * that the tray speaks and `MENU_WORDS` has no words for gives the menu in English, so that the window still opens.
 */
function editMenuItem(label, method, key) {
  return {
    label, accelerator: key === 'Delete' ? 'Backspace' : 'Command+' + key,
    registerAccelerator: false,
    click: () => {
      const front = BrowserWindow.getFocusedWindow();
      if (!front || front.isDestroyed()) return;
      if (front === window && studio) tell('clavilux:edit-menu', method);
      else front.webContents[method]();
    },
  };
}
function applicationMenu() {
  const words = MENU_WORDS[shellLanguage()] ?? MENU_WORDS.en;
  const name = app.name;
  Menu.setApplicationMenu(Menu.buildFromTemplate([
    {
      role: 'appMenu', label: name,
      submenu: [
        { role: 'about', label: words.about(name) }, { type: 'separator' },
        { label: words.settings, accelerator: 'Command+,', click: () => {
          if (!window || window.isDestroyed()) return;
          window.show();
          window.focus();
          tell('clavilux:open-settings');
        } }, { type: 'separator' },
        { role: 'services', label: words.services }, { type: 'separator' },
        { role: 'hide', label: words.hide(name) }, { role: 'hideOthers', label: words.hideOthers }, { role: 'unhide', label: words.showAll },
        { type: 'separator' }, { role: 'quit', label: words.quit(name) },
      ],
    },
    { role: 'fileMenu', label: words.file, submenu: [{ role: 'close', label: words.closeWindow }] },
    {
      role: 'editMenu', label: words.edit,
      submenu: [
        editMenuItem(words.undo, 'undo', 'Z'), editMenuItem(words.redo, 'redo', 'Shift+Z'), { type: 'separator' },
        editMenuItem(words.cut, 'cut', 'X'), editMenuItem(words.copy, 'copy', 'C'), editMenuItem(words.paste, 'paste', 'V'),
        { role: 'pasteAndMatchStyle', label: words.pasteAndMatchStyle }, editMenuItem(words.delete, 'delete', 'Delete'),
        editMenuItem(words.selectAll, 'selectAll', 'A'), { type: 'separator' },
        {
          label: words.substitutions,
          submenu: [
            { role: 'showSubstitutions', label: words.showSubstitutions }, { type: 'separator' },
            { role: 'toggleSmartQuotes', label: words.smartQuotes }, { role: 'toggleSmartDashes', label: words.smartDashes },
            { role: 'toggleTextReplacement', label: words.textReplacement },
          ],
        },
        { label: words.speech, submenu: [{ role: 'startSpeaking', label: words.startSpeaking }, { role: 'stopSpeaking', label: words.stopSpeaking }] },
      ],
    },
    viewMenu(words),
    {
      role: 'windowMenu', label: words.window,
      submenu: [
        { role: 'minimize', label: words.minimize }, { role: 'zoom', label: words.zoom }, { type: 'separator' },
        { role: 'front', label: words.bringAllToFront },
      ],
    },
  ]));
}
/** Stop what runs and quit, without the page: the window has gone, or the system ends the session. */
function endAll() {
  exiting = true;
  stopSigningIn();
  void Promise.allSettled([enqueueService(stopService), stopAssistants(), inStudioTurn(closeStudio)]).then(() => app.quit());
}
function finishWindowClose() {
  clearTimeout(closeTimer);
  if (window && !window.isDestroyed()) window.destroy();
  // An assistant is given its time to stop showing that it writes an answer, and the engine its
  // time to save the project.
  if (!anyAssistant() && !studio) { app.quit(); return; }
  let ended = false;
  const limit = setTimeout(() => {
    ended = true;
    studio?.session.abandon();
    app.quit();
  }, 20000);
  void Promise.allSettled([stopAssistants(), inStudioTurn(closeStudio)]).then(() => {
    clearTimeout(limit);
    if (!ended) app.quit();
  });
}
function requestWindowClose() {
  if (exiting) return;
  exiting = true;
  tell('clavilux:shutdown');
  // A responsive renderer finishes immediately through the stop handler. This
  // timer only covers a missing renderer or an unanswered shutdown request.
  closeTimer = setTimeout(() => { void enqueueService(stopService).finally(finishWindowClose); }, 1800);
}
// One application at a time. Another start shows the window of the first, also from the tray, and ends.
const alone = app.requestSingleInstanceLock();
if (alone) app.on('second-instance', () => {
  if (exiting) {
    reopenOnQuit = true;
    return;
  }
  showWindow();
});
else {
  if (userDataMoved.error && path.basename(userDataMoved.folder) === oldNames.OLD.name) {
    dialog.showErrorBox('Clavilux', '请先从系统托盘退出 Columbina，再启动 Clavilux。\nQuit Columbina from the system tray before starting Clavilux.\nシステムトレイから Columbina を終了してから Clavilux を起動してください。');
  }
  app.quit();
}
app.whenReady().then(() => {
  if (!alone) return;
  if (!existsSync(indexPath)) throw new Error('Build the desktop client before starting Electron: npm run build');
  // One application at a time moves what Columbina kept, before any service is started.
  settleOldFolders();
  carryLoginItem();
  installHandlers();
  clearingPasted = rm(pastedFolder(), { recursive: true, force: true }).catch(() => undefined);
  backUpOlderPreferences();
  preferences = readPreferences();
  // The window opens in the theme that was chosen last, so that it does not begin in another one.
  // A theme of the user's own whose file is gone, or cannot be used, gives way to its base.
  const chosen = lookOfChoice(preferences.theme);
  if (chosen === null) {
    const id = customThemeOf(preferences.theme);
    preferences.theme = (id === null ? null : themeFiles.baseOf(themesFolder(), id)) ?? 'moonveil';
    keepPreferences();
  }
  themeLook = chosen ?? { base: preferences.theme, colors: {} };
  const theme = barOf(themeLook);
  if (process.platform === 'darwin') {
    // On macOS the menu of the application stands at the top of the screen, in the language of the tray, which the page
    // said last or the system speaks; the page changes it with its own (`clavilux:set-language`).
    applicationMenu();
    if (app.isPackaged) {
      // A package is opened from the Finder, with a short PATH and no proxy. The login shell is asked while the window opens.
      askingLoginShell = askLoginShell().then((found) => { loginShell = found; askingLoginShell = null; });
    } else {
      // A package has its icon in itself. In development the Dock would show that of Electron.
      app.dock?.setIcon(path.resolve(__dirname, '../dist/clavilux-icon.png'));
    }
  }
  // Started at login, the application waits in the tray, and its window shows when it is asked for.
  const hidden = openedAtLogin();
  window = new BrowserWindow({
    width: 1380, height: 920, ...preferences.mainBounds, minWidth: 760, minHeight: 640, backgroundColor: theme.color, title: 'Clavilux', show: !hidden,
    icon: path.join(__dirname, 'icon.ico'),
    ...windowBar(theme),
    webPreferences: { preload: path.join(__dirname, 'preload.cjs'), contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true, autoplayPolicy: 'no-user-gesture-required' },
  });
  if (preferences.maximized) window.maximize();
  let boundsTimer;
  const saveBounds = () => {
    clearTimeout(boundsTimer);
    if (window.isDestroyed() || window.isFullScreen() || !window.getNormalBounds) return;
    preferences.mainBounds = window.getNormalBounds();
    preferences.maximized = window.isMaximized();
    keepPreferences();
  };
  for (const change of ['resize', 'move', 'maximize', 'unmaximize']) {
    window.on(change, () => {
      clearTimeout(boundsTimer);
      boundsTimer = setTimeout(saveBounds, 350);
    });
  }
  window.on('close', saveBounds);
  window.setMenuBarVisibility(false);
  // The engine draws the viewer in a window of its own at the rectangle that the page gives, from
  // the corner of the client area. A menu, which Alt would bring back, would take the top of it.
  // On macOS the menu is the application's, at the top of the screen, and stays.
  if (process.platform !== 'darwin') {
    window.removeMenu();
    // What the menu gave by its keys, given again without it.
    window.webContents.on('before-input-event', (event, input) => { if (pressed(input)) event.preventDefault(); });
  }
  if (process.platform === 'darwin') {
    // A sheet, such as the dialog for a folder or the window for the key, comes down from under the
    // bar that the page draws, and not over it.
    window.setSheetOffset(theme.height);
    // In full screen the buttons of the window are hidden, and the page gives their room back.
    window.on('enter-full-screen', () => tell('clavilux:full-screen', true));
    window.on('leave-full-screen', () => tell('clavilux:full-screen', false));
  }
  // The production window only loads bundled assets. Vite's development CSP
  // can permit its local HMR socket; the desktop window has no network channel.
  window.webContents.session.webRequest.onBeforeRequest((details, callback) => {
    // User-selected music is stored locally and played through an object URL.
    if (details.url.startsWith('blob:') && details.resourceType === 'media') {
      callback({ cancel: false }); return;
    }
    try {
      const relative = path.relative(path.dirname(indexPath), fileURLToPath(details.url));
      callback({ cancel: relative.startsWith('..') || path.isAbsolute(relative) });
    } catch { callback({ cancel: true }); }
  });
  window.webContents.session.webRequest.onHeadersReceived((details, callback) => callback({
    responseHeaders: {
      ...details.responseHeaders,
      'Content-Security-Policy': ["default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; media-src 'self' blob:; font-src 'self'; connect-src 'none'; object-src 'none'; base-uri 'self'; form-action 'none'; frame-src 'none'"],
    },
  }));
  closeToTheWorld(window);
  window.on('close', (event) => {
    if (exiting) return;
    // While an assistant runs, the window is put away in the tray and the assistant goes on.
    // Quitting from the tray ends them all.
    if (process.platform === 'darwin' && !quitting) {
      event.preventDefault();
      if (studio) void studio.session.call('transport.pause', {}).catch(() => {});
      window.webContents.setAudioMuted(true);
      window.hide();
      closeScopesWindow();
      return;
    }
    if (anyAssistant() && !quitting) {
      event.preventDefault();
      toTray();
      return;
    }
    if (service || studio || anyAssistant() || pendingServiceOperations) {
      event.preventDefault();
      requestWindowClose();
    }
  });
  // Windows ends the session: what runs is stopped without waiting for the page.
  window.on('session-end', endAll);
  // The pet goes with the window: the application is not kept open by the pet alone.
  window.on('closed', closePet);
  // The view of the engine went with the window: the engine of the studio is closed with it.
  window.on('closed', () => { void inStudioTurn(closeStudio); });
  if (preferences.petOn) openPet();
  if (hidden && wanted) showWindow();
  else if (hidden) toTray();
  window.webContents.on('render-process-gone', async () => {
    blankView(); dropScopes(); endPreview(); endFusion(); closeScopesWindow(); stopSigningIn();
    await enqueueService(stopService);
    if (exiting || !window || window.isDestroyed()) return;
    const [message, reload, quit] = {
      'zh-CN': ['界面进程意外退出，正在运行的对话已中断。重新加载窗口？', '重新加载', '退出'],
      ja: ['画面が予期せず終了し、会話が中断しました。再読み込みしますか？', '再読み込み', '終了'],
      en: ['The window crashed and interrupted the conversation. Reload the window?', 'Reload', 'Quit'],
    }[shellLanguage()];
    showWindow();
    const answer = await dialog.showMessageBox(window, {
      type: 'error', title: 'Clavilux', message, buttons: [reload, quit], defaultId: 0, cancelId: 0,
    });
    if (exiting || !window || window.isDestroyed()) return;
    if (answer.response === 0) await window.loadFile(indexPath);
    else endAll();
  });
  // The view of the engine is hidden once another page is loaded in the window (it was loaded
  // again), and made anew once the new page says where the viewer is. A navigation that only starts
  // loads none: the window goes to no other page (`closeToTheWorld`), so one that the page asks for,
  // `location.reload()` among them, is stopped and leaves the page as it was, its viewer told, which
  // would not tell it again. Hidden at the start of one such, the view stayed black on the real machine.
  window.webContents.on('did-navigate', () => { blankView(); dropScopes(); endPreview(); endFusion(); closeScopesWindow(); });
  // The step of zoom that the user chose last; the page says afterwards whether its studio needs less.
  window.webContents.on('did-finish-load', applyZoom);
  void window.loadFile(indexPath);
  // An assistant runs again where it ran when the application was left.
  for (const one of Object.values(assistants)) {
    if (preferences[`${one.kind}On`]) void startAssistant(one).catch(() => assistantStopped(one));
  }
});
app.on('will-quit', () => { if (reopenOnQuit) app.relaunch(); });
app.on('before-quit', (event) => { quitting = true; if ((service || studio || anyAssistant() || pendingServiceOperations) && !exiting) { event.preventDefault(); requestWindowClose(); } });
app.on('window-all-closed', endAll);
// However the application ends, the stdin of its engine is closed, so that the engine saves the
// project and ends rather than be left behind.
app.on('will-quit', () => { stopMigration(studio); stopPhotoImport(studio); voiceJobs.stopAll(); studio?.session.abandon(); });
// On macOS a click on the icon in the Dock shows the window that was put away.
app.on('activate', showWindow);
