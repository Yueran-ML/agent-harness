import { readdirSync, readFileSync } from 'node:fs';
import { join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import { messagesFor } from '../src/i18n';
import { splitDuration } from '../src/messages/duration';
import { en, type Messages } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import {
  classifyModelFailure, classifyTool, classifyTurnEnd, turnOutcome, type ActionKey,
} from '../src/outcomes';
import { projectEvents, type ToolItem } from '../src/state';
import { groupTurns, type Turn } from '../src/turns';
import {
  sayConfinement, sayModelFailure, sayPermissions, sayTool, sayTurn, type Saying,
} from '../src/words';
import {
  approvalPolicies, modelFailureCodes, sandboxModes, sandboxStrengths, toolCodes, turnEndReasons,
} from './appendix';
import { eventsOf, logs } from './logs';

const catalogues: [name: string, messages: Messages][] = [['English', en], ['Chinese', zhCN], ['Japanese', ja]];

// A sentence that takes numbers is a function. These are the numbers it is tried with:
// one and many, short and long. A count comes as short as its language writes it, which
// is 12.4K in English and 1.2万 in Chinese and Japanese.
const samples: Record<string, unknown[][]> = {
  'hint.studio.journalBackup': [['C:\\film\\project.journal.refused'], ['D:/项目/project.journal.schema']],
  'hint.stillCancelled': [[0], [1], [3]],
  'hint.keyError': [['not_a_key'], ['choice_unreadable'], ['keyring_refused'], ['setup_busy'], ['write_failed'], ['unknown']],
  'hint.setupFailure': [['REFUSED'], ['NOT_LONG'], ['UNREACHABLE'], ['TIMEOUT'], ['RUNNING'], ['STORE'], ['unknown']],
  'hint.studio.importWarning': [['audio_codec:ac3'], ['pixel_aspect:4/3'], ['heif_auxiliary'], ['still_icc'], ['interlaced']],
  'hint.studio.mediaProblem': [['not_found'], ['read'], ['unreadable'], ['not_media'], ['unsupported'], ['no_streams'], ['no_video'], ['decode'], ['needs_plugin'], ['plugin']],
  'hint.studio.softwareGrade': [[8, 7], [14, 13], [1, 0]],
  'duration': [[0.5], [1], [42], [60], [125], [3600], [3725]],
  'tool.exited': [[1], [137]],
  'tool.timedOut.command': [[0.5], [120]],
  'model.named.noKey': [['DeepSeek'], ['my-own']],
  'model.named.keyRefused': [['DeepSeek'], ['my-own']],
  'model.named.keyProblem': [['DeepSeek'], ['my-own']],
  'label.showAllLines': [[81], [1240]],
  'label.skillGiven': [['review'], [null]],
  'hint.moreSkills': [[1], [3], [12]],
  'turn.took': [[1, 1], [42, 3], [125, 12]],
  'turn.limit.steps': [[1], [30], [null]],
  'wait.retry': [[0, 3], [1, 1], [4, 2]],
  'wait.retried': [[0, 3], [1, 1], [4, 2]],
  'label.ago.minutes': [[1], [45]],
  'label.ago.hours': [[1], [23]],
  'label.ago.days': [[1], [30]],
  'label.context': [[0], [87]],
  'label.verb.other': [['fetch']],
  'hint.starting': [['F:\\work\\project']],
  'hint.keysIdle': [['Shift+Enter'], ['⇧Enter']],
  'hint.keysRunning': [['Ctrl+Enter'], ['⌘Enter']],
  'hint.studio.settings.applied': [['Alt'], ['⌥']],
  'hint.studio.fusionPage.planarRegion': [['Alt'], ['⌥']],
  'hint.studio.colorPage.gallery.empty': [['Ctrl+Alt+G'], ['⌥⌘G']],
  'hint.studio.colorPage.gallery.deleted': [['Ctrl+Z'], ['⌘Z']],
  'hint.studio.photoPage.keys': [['Alt', 'Ctrl+Shift+C', 'Ctrl+Shift+V', 'Ctrl+Shift+S', 'Ctrl+Shift+E'], ['⌥', '⇧⌘C', '⇧⌘V', '⇧⌘S', '⇧⌘E']],
  'hint.studio.photoPage.crop': [['Ctrl'], ['⌘']],
  'hint.pet.stateFile': [['C:\\Users\\me\\AppData\\Roaming\\Clavilux\\pet-state.json']],
  'hint.reading': [[0, 4200], [1500, 4200]],
  'hint.consentOther': [['fetch']],
  'hint.scope.anyCall': [['fetch']],
  'hint.scope.onTarget': [['peek', 'notes.txt']],
  'hint.contextOf': [['12.4K', '128K'], ['2670', '104.9万'], ['1.2万', '100万']],
  'hint.contextUnknown': [['950'], ['1.2万']],
  'hint.about': [['0.1.0', 1]],
  'label.effort.button': [['High'], ['最高']],
  'label.stats.turns': [[1], [6]],
  'label.stats.steps': [[1], [371]],
  'label.stats.speed': [['313'], ['1,024']],
  'label.stats.tokens': [['94.1M'], ['9410万']],
  'label.stats.cached': [['99.7'], ['0.0']],
  'label.trace.found': [[1, 1], [3, 17]],
  'label.trace.turn': [[1], [12]],
  'label.trace.onlyCalls': [[1], [3]],
  'label.trace.tokens': [['12K', '320'], ['1.2万', '4,096']],
  'hint.trace.step': [
    [{ turn: 1, step: 1, took: null, calls: 0, wrong: 0, failed: 0 }],
    [{ turn: 2, step: 3, took: '2.1 s', calls: 1, wrong: 0, failed: 1 }],
    [{ turn: 12, step: 40, took: '1 min 4 s', calls: 5, wrong: 2, failed: 3 }],
  ],
  'hint.stats': [
    [{ turns: 1, steps: 1, speed: null, tokens: '0', read: '0', cached: null, written: '0' }],
    [{ turns: 6, steps: 371, speed: '313', tokens: '94,123,456', read: '93,800,000', cached: '93,500,000', written: '323,456' }],
  ],
  'label.updates.told': [['0.1.3'], ['12.0.10']],
  'label.updates.toldInFull': [['0.1.3'], ['12.0.10']],
  'hint.updates.version': [['0.1.2'], ['0.1.2-dev']],
  'hint.updates.newer': [['0.1.3'], ['12.0.10']],
  // The name of a variable, which is written in capitals. A name with an underscore in it
  // would be taken for a code of the service by the test below.
  'hint.key.fromVariable': [['MYKEY']],
  'hint.key.done': [['openai', 'gpt-test']],
  'hint.key.reached': [['DeepSeek', 1], ['Ollama', 12]],
  'hint.key.noModels': [['LM Studio']],
  'hint.key.notListed': [['deepseek-old']],
  'hint.key.forgetAsk': [['OpenAI']],
  'hint.key.forgotten': [['OpenAI']],
  'hint.key.noneToForget': [['OpenAI']],
  'label.models.button': [['deepseek-flash'], ['qwen3:8b']],
  'label.models.use': [['deepseek-old']],
  'label.models.inUse': [['DeepSeek'], ['my-own']],
  'hint.models.switch': [['DeepSeek'], ['my-own']],
  'hint.models.asking': [['DeepSeek'], ['my-own']],
  'hint.models.none': [['LM Studio']],
  'label.attachments.remove': [['notes.md']],
  'label.talk.recent.forget': [['agent-harness'], ['宣传片']],
  'hint.talk.price.unpriced': [['my-model'], ['gpt-x, llama-3']],
  'hint.attachments.refused.gone': [['notes.md']],
  'hint.attachments.refused.notAFile': [['photos']],
  'hint.attachments.refused.tooBig': [['film.mp4']],
  'hint.attachments.refused.tooMany': [['data.csv']],
  'label.github.left': [['14:59'], ['0:07']],
  'hint.start.noKey': [['DeepSeek'], ['my-own']],
  'hint.github.signedIn': [['octocat']],
  'hint.github.moreRepositories': [[1], [3], [12]],
  'hint.github.signOutAsk': [['octocat']],
  'hint.feishu.forgetAsk': [['cli_a1b2c3d4']],
  'hint.feishu.done': [['cli_a1b2c3d4', 'Lark'], ['cli_a1b2c3d4', 'Feishu']],
  'hint.feishu.connecting': [['Lark'], ['Feishu']],
  'hint.feishu.reconnecting': [['Lark'], ['Feishu']],
  'hint.feishu.connected': [['Lark'], ['Feishu']],
  'hint.feishu.steps': [['Lark']],
  'hint.feishu.wrongPlatform': [['Feishu', 'Lark'], ['Lark', 'Feishu']],
  'label.feishu.pair': [['Lark'], ['Feishu']],
  'label.feishu.choose': [['Lark'], ['Feishu']],
  'hint.wecom.forgetAsk': [['aibTestBot0123']],
  'hint.wecom.done': [['aibTestBot0123']],
  'hint.wecom.connecting': [['WeCom'], ['企业微信']],
  'hint.wecom.reconnecting': [['WeCom'], ['企业微信']],
  'hint.wecom.connected': [['WeCom'], ['企业微信']],
  'label.wecom.pair': [['WeCom'], ['企业微信']],
  'hint.qq.forgetAsk': [['102030405']],
  'hint.qq.done': [['102030405']],
  'hint.qq.connecting': [['QQ']],
  'hint.qq.reconnecting': [['QQ']],
  'hint.qq.connected': [['QQ']],
  'label.qq.pair': [['QQ']],
  'hint.balance.amount': [['DeepSeek', '¥110.00', '¥100.00', '¥10.00'], ['My service', '12.5 EUR', '12.5 EUR', '0 EUR']],
  'hint.balance.none': [['DeepSeek']],
  'hint.balance.unsupported': [['OpenAI'], ['Claude']],
  'hint.balance.failed': [['DeepSeek']],
  'label.work.spent': [['$0.012'], ['¥0.10 + $1.20']],
  'hint.work.rewindAsk': [[1], [12]],
  'hint.work.scheduled': [['Daily news'], ['每日新闻']],
  'label.work.schedules.when.minutes': [[5], [30]],
  'label.work.schedules.when.hour': [['05'], ['30']],
  'label.work.schedules.when.day': [['09:00']],
  'label.work.schedules.when.week': [['mon', '09:00'], ['sun', '18:30']],
  'label.work.schedules.last': [['10/26/26, 9:00 AM', 'completed'], ['2026/10/26 09:00', 'passed over: its time was missed']],
  'hint.work.schedules.removeAsk': [['Morning report'], ['每日汇总']],
  'hint.work.schedules.editing': [['Morning report'], ['每日汇总']],
  'hint.work.worktrees.mergeAsk': [['fix-the-bug']],
  'hint.work.worktrees.removeAsk': [['fix-the-bug']],
  'label.work.groups.memory': [[0, 4000], [120, 4000]],
  'hint.work.groups.forgetAsk': [['家人群'], ['Home']],
  'label.studio.fps': [['25'], ['29.97'], ['23.976']],
  'label.studio.bits': [[8], [10]],
  'label.studio.proxy.making': [[0], [42], [100]],
  'label.studio.media.selected': [[1], [3], [1000]],
  'label.studio.timeline.items': [[1, 0], [375, 0], [8000, 12]],
  'label.studio.media.refreshed': [[0], [1], [3]],
  'label.studio.media.unreadable': [[0], [1], [3]],
  'label.studio.media.refreshFailed': [['clip.mov'], ['a.jpg, b.heic']],
  'label.studio.inspector.useLongest': [[1], [24]],
  'hint.studio.inspector.longest': [[1], [24]],
  'label.studio.render.frames': [[0, 250], [36, 250]],
  'label.studio.colorPage.missingLut': [['film.cube'], ['Kodak 2383.cube'], ['胶片.cube']],
  'label.studio.monitor.colorFailed': [['OCIO: no such space'], ['ColorSpace not found']],
  'label.studio.colorPage.keyPalette.mixerInput': [[1], [2]],
  'label.studio.colorPage.lutSize': [[17], [33], [65]],
  'hint.studio.colorPage.lutGenerated': [['C:/LUT/Day.cube', 0], ['C:/LUT/Day.cube', 1], ['D:/看片/日景.cube', 3]],
  'hint.studio.colorPage.lutFailed': [['Day.cube is there already.']],
  'hint.studio.migration.done': [[['film'], 1], [['film', 'trip', 'talk'], 3], [['旅行', '会议'], 2], [['film', 'trip', 'talk'], 12]],
  'hint.studio.migration.failed': [[1], [3]],
  'hint.studio.colorPage.shotMatch.done': [[1], [3]],
  'label.studio.colorPage.trackerPalette.crosshair': [[1], [12]],
  'hint.studio.colorPage.tracker.tracking': [[20, 9, 88], [0, 1, 1]],
  'hint.studio.colorPage.tracker.done': [[1], [240]],
  'hint.studio.framesMissing': [['clip_[000001-000240].dng', 1, '120'], ['clip_[000010-000400].dng', 4, '12-14, 20, …']],
  'label.themeEditor.copyOf': [['Moonveil'], ['樱花']],
  'hint.themeEditor.removeAsk': [['Sakura'], ['樱花']],
  'hint.themeEditor.removeAskMac': [['Sakura'], ['樱花']],
  'hint.themeEditor.imported': [['Sakura'], ['樱花']],
  'hint.themeEditor.unknownKeys': [['glow'], ['glow, Accent']],
  'hint.themeEditor.badValues': [['accent'], ['accent, ok']],
  'hint.themeEditor.contrast': [['Text', 'Window', null, '3.2', '7'], ['Warning', 'Warning wash', 'Sheets and cards', '4.4', '4.5']],
};

type Said = { path: string; text: string };

// What is written in every language as it is: the names of the platforms, and the names of the
// fields of an app or a bot, as their consoles write them.
const NAMES = new Set([
  'Feishu', 'Lark', 'WeCom', 'QQ', 'App ID', 'App Secret', 'Bot ID', 'Secret', 'AppID', 'AppSecret', 'Fairlight', 'Fusion',
  'Mitchell', 'Lanczos', 'UltraNR', 'Upright', 'Ultra', '2x', '3x', '4x',
  'EBU R128（−23 LUFS）', 'EBU R128 (−23 LUFS)', 'ATSC A/85 (−24 LUFS)', 'Alpha', 'ISO',
  'IntelliScript', 'IntelliTrack', 'IntelliCut', 'Ultracode',
]);
// What is written with the units of an editor, as editors write them in every language: 29.97 fps, 10 bit.
const UNITS = new Set(['label.studio.fps', 'label.studio.bits', 'label.studio.cameraRaw.tiers.half',
  'label.studio.cameraRaw.tiers.quarter', 'label.studio.cameraRaw.tiers.eighth']);
// What the Chinese one keeps in English, as the terms of the trade are said there: a label that is
// only such a term, Context, Skills, Worktrees, Proxy, or such a term and a name (Skill：review),
// is written so and has nothing Chinese in it.
const KEPT_IN_ENGLISH = new Set([
  'label.context', 'label.contextWindow', 'label.key.contextWindow', 'label.skills', 'label.skillGiven',
  'label.work.worktrees.title', 'label.studio.source.proxy',
]);
// The words of Windows in the tables that are keyed by their English, each with the words that a Mac says in their place.
// Elsewhere the words of a Mac are at a key that ends in Mac, beside the key of the words of Windows.
const MAC_SENTENCES: readonly (readonly [windows: string, mac: string])[] = [
  ['label.studio.multicam.Paused clicks switch the whole clip. Number keys cut here. Hold Alt to switch without cutting.', 'label.studio.multicam.Paused clicks switch the whole clip. Number keys cut here. Hold ⌥ to switch without cutting.'],
  ['label.workflows.Keep running in the tray', 'label.workflows.Keep running in the menu bar'],
  [
    'label.studio.fairlightPage.Ctrl or Shift-click channels to set their level together.',
    'label.studio.fairlightPage.⌘ or Shift-click channels to set their level together.',
  ],
  [
    'hint.studio.photoLayers.Drag a layer to move it, or hold Alt and press the up or down arrow. Double-click a name to rename it.',
    'hint.studio.photoLayers.Drag a layer to move it, or hold ⌥ and press the up or down arrow. Double-click a name to rename it.',
  ],
  [
    'hint.studio.fusionAi.Draw strokes over what to pick on the picture below. Blue strokes add to the mask and red ones take from it, as do strokes drawn with Alt held.',
    'hint.studio.fusionAi.Draw strokes over what to pick on the picture below. Blue strokes add to the mask and red ones take from it, as do strokes drawn with ⌥ held.',
  ],
];
// What names a key, a place or a part of Windows alone: its keys as it writes them, among them Backspace and the Delete key (Del),
// which a Mac writes ⌫ and ⌦, and the names of those two in Chinese and Japanese; its tray, its Recycle Bin, its File Explorer,
// its Control Panel and Task Manager, its programs, its encoder, and Windows itself. Delete is the name of a key where it is
// pressed or called a key, and elsewhere a word for what a button does.
const WINDOWS_ONLY = new RegExp([
  'Windows', 'Recycle Bin', 'Explorer', '\\btray\\b', 'Media Foundation', 'Alt\\b', 'Ctrl\\b', '\\bWin\\b', 'Shift\\+', 'Backspace', 'Control Panel',
  'Task Manager', '\\.exe\\b', '回收站', '资源管理器', '托盘', '控制面板', '任务管理器', 'ごみ箱', 'エクスプローラー', 'トレイ', 'コントロールパネル',
  'タスクマネージャー', '\\bDel\\b', '\\bDelete key\\b', 'Delete ?(?:キー|键)', '(?:\\b[Pp]ress|按) ?Delete\\b', '\\+Delete\\b', '退格键', '删除键',
  '削除キー', 'バックスペース',
].join('|'));
// The keys of a Mac, by the signs that it writes them with, and such a key joined to the next one by a plus, as Windows joins its
// keys: a Mac writes ⌘Enter and ⌥-click, and not ⌘+Enter or ⌥+click.
const MAC_KEYS = /[⌘⌥⇧⌃]/;
const JOINED_BY_PLUS = /[⌘⌥⇧⌃]\+/;

// Every string that a catalogue can say, with the place where it stands.
function everythingSaid(value: unknown, path = ''): Said[] {
  if (typeof value === 'string') return [{ path, text: value }];
  if (typeof value === 'function') {
    const tried = samples[path];
    if (!tried) throw new Error(`The tests have no numbers to try ${path} with.`);
    return tried.flatMap(given => everythingSaid((value as (...given: unknown[]) => unknown)(...given), path));
  }
  if (value !== null && typeof value === 'object') {
    return Object.entries(value).flatMap(([key, inner]) => everythingSaid(inner, path ? `${path}.${key}` : key));
  }
  throw new Error(`${path} is neither words nor a place for words.`);
}

// Every string that a catalogue says on a Mac, where a sentence that is given the name of a key is given it as a Mac writes it:
// of the numbers that such a sentence is tried with, those that name a key by its sign.
function everythingSaidOnMac(value: unknown, path = ''): Said[] {
  if (typeof value === 'function') {
    const tried = samples[path] ?? [];
    const onMac = tried.filter(given => given.some(each => typeof each === 'string' && MAC_KEYS.test(each)));
    return (onMac.length > 0 ? onMac : tried)
      .flatMap(given => everythingSaidOnMac((value as (...given: unknown[]) => unknown)(...given), path));
  }
  if (value !== null && typeof value === 'object') {
    return Object.entries(value).flatMap(([key, inner]) => everythingSaidOnMac(inner, path ? `${path}.${key}` : key));
  }
  return everythingSaid(value, path);
}

// What a catalogue is made of: its keys, and at each key words, a place for words, or a function.
function shapeOf(value: unknown, path = ''): unknown {
  if (typeof value === 'string') return 'words';
  if (typeof value === 'function') {
    const [given] = samples[path] ?? [[]];
    const made = (value as (...given: unknown[]) => unknown)(...given);
    return { takes: value.length, gives: shapeOf(made, path) };
  }
  return Object.fromEntries(
    Object.entries(value as object).map(([key, inner]) => [key, shapeOf(inner, path ? `${path}.${key}` : key)]),
  );
}

// The modules of the page, each with the name of its file and as it is written: every one in src but the catalogues, which hold
// the words and read none.
function modulesOfThePage(): { file: string; text: string }[] {
  const source = fileURLToPath(new URL('../src', import.meta.url));
  return readdirSync(source, { recursive: true, encoding: 'utf8' })
    .filter(file => /\.tsx?$/.test(file) && !file.startsWith(`messages${sep}`))
    .map(file => ({ file, text: readFileSync(join(source, file), 'utf8') }));
}

// A place in a catalogue where words of a Mac stand: the keys that hold it, its own key, which ends in Mac, and the keys within
// it where it holds more than one sentence.
type MacPlace = { holders: string[]; key: string; within: string[] };
function macPlaces(value: unknown, holders: string[] = []): MacPlace[] {
  if (value === null || typeof value !== 'object') return [];
  return Object.entries(value).flatMap(([key, inner]) => (/^[a-z]\w*Mac$/.test(key)
    ? [{ holders, key, within: inner !== null && typeof inner === 'object' ? Object.keys(inner) : [] }]
    : macPlaces(inner, [...holders, key])));
}

// The keys that lead from the catalogue to the words that an expression of a module stands for, or null where they cannot be
// told. A key that the module works out as it runs is null among them, as words.hint[kind] are the words of Feishu, WeCom or QQ.
// What a call gives, as useWords() does, is taken for the catalogue.
type Keys = (string | null)[];
function keysTo(node: ts.Expression): Keys | null {
  if (ts.isParenthesizedExpression(node) || ts.isNonNullExpression(node) || ts.isAsExpression(node)) return keysTo(node.expression);
  if (ts.isIdentifier(node)) return keysNamed(node);
  if (ts.isCallExpression(node)) return [];
  if (!ts.isPropertyAccessExpression(node) && !ts.isElementAccessExpression(node)) return null;
  const above = keysTo(node.expression);
  if (above === null) return null;
  if (ts.isPropertyAccessExpression(node)) return [...above, node.name.text];
  return [...above, ts.isStringLiteralLike(node.argumentExpression) ? node.argumentExpression.text : null];
}

// The names that a declaration or a parameter gives: its own, or those that it takes out of a value, as `{ hint, label }`.
const namesIn = (binding: ts.BindingName): string[] => (ts.isIdentifier(binding) ? [binding.text]
  : binding.elements.flatMap(each => (ts.isOmittedExpression(each) ? [] : namesIn(each.name))));

// The keys to the words that a name stands for where a module reads it. A name that the module declares above that place, in its
// scope or in one around it, stands for what it is given there, as `const said = words.hint.studio.photoPage` or
// `const { hint } = words`. A name that the module is given, as a parameter or an import, stands for the catalogue, or for the
// words within it that the type of the parameter names, as `said: Messages['hint']['studio']`.
function keysNamed(name: ts.Identifier): Keys | null {
  for (let scope: ts.Node | undefined = name.parent; scope !== undefined; scope = scope.parent) {
    const parameter = ts.isFunctionLike(scope) ? scope.parameters.find(each => namesIn(each.name).includes(name.text)) : undefined;
    if (parameter !== undefined) return parameter.type !== undefined && ts.isIdentifier(parameter.name) ? keysOfType(parameter.type) : [];
    if (!ts.isBlock(scope) && !ts.isSourceFile(scope)) continue;
    for (const statement of scope.statements) {
      if (!ts.isVariableStatement(statement) || statement.end > name.pos) continue;
      for (const { name: declared, initializer } of statement.declarationList.declarations) {
        if (!namesIn(declared).includes(name.text)) continue;
        const given = initializer === undefined ? null : keysTo(initializer);
        if (ts.isIdentifier(declared) || given === null) return given;
        const taken = ts.isObjectBindingPattern(declared)
          ? declared.elements.find(each => ts.isIdentifier(each.name) && each.name.text === name.text) : undefined;
        const key = taken?.propertyName ?? taken?.name;
        return key !== undefined && ts.isIdentifier(key) ? [...given, key.text] : null;
      }
    }
  }
  return [];
}

// The keys to the words that a type names, as Messages['hint']['studio'] names those at hint.studio, or null for a type that names
// none of the catalogue.
function keysOfType(type: ts.TypeNode): Keys | null {
  if (ts.isTypeReferenceNode(type)) return ts.isIdentifier(type.typeName) && type.typeName.text === 'Messages' ? [] : null;
  if (!ts.isIndexedAccessTypeNode(type)) return null;
  const above = keysOfType(type.objectType);
  const index = type.indexType;
  return above && [...above, ts.isLiteralTypeNode(index) && ts.isStringLiteral(index.literal) ? index.literal.text : null];
}

// Where a module reads words of a Mac: their key, which it writes after a dot or as an index, the keys to the words that hold
// them, and the keys within them that it names there.
type MacRead = { key: string; holders: Keys | null; within: string[] | 'every' };
function macReads(module: ts.SourceFile, keys: ReadonlySet<string>): MacRead[] {
  const found: MacRead[] = [];
  const visit = (node: ts.Node): void => {
    if (ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node)) {
      const key = ts.isPropertyAccessExpression(node) ? node.name.text
        : ts.isStringLiteralLike(node.argumentExpression) ? node.argumentExpression.text : '';
      if (keys.has(key)) found.push({ key, holders: keysTo(node.expression), within: namedWithin(node) });
    }
    ts.forEachChild(node, visit);
  };
  visit(module);
  return found;
}

// The keys within words of a Mac that a module names where it reads them: one that it reads after a dot or at an index that it
// writes, and, where it works the index out, those that the conditions under which it reads the words find the index equal to,
// as in `kind === 'referenced' ? said.leftOutMac[kind] : …`. Where no such condition finds the index equal to any, or where the
// module hands the words on whole, it names every one.
function namedWithin(read: ts.Expression): string[] | 'every' {
  const around = read.parent;
  if (ts.isPropertyAccessExpression(around) && around.expression === read) return [around.name.text];
  if (!ts.isElementAccessExpression(around) || around.expression !== read) return 'every';
  const index = around.argumentExpression;
  if (ts.isStringLiteralLike(index)) return [index.text];
  const compared: string[] = [];
  for (let inner: ts.Node = around; !ts.isFunctionLike(inner) && inner.parent !== undefined; inner = inner.parent) {
    const outer = inner.parent;
    const condition = ts.isConditionalExpression(outer) && outer.whenTrue === inner ? outer.condition
      : ts.isIfStatement(outer) && outer.thenStatement === inner ? outer.expression
      : ts.isBinaryExpression(outer) && outer.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken && outer.right === inner
        ? outer.left : undefined;
    if (condition !== undefined) compared.push(...comparedWith(condition, index.getText()));
  }
  return compared.length > 0 ? compared : 'every';
}

// The words that a condition finds an index equal to, as 'icloud' and 'referenced' in `kind === 'icloud' || kind === 'referenced'`.
function comparedWith(condition: ts.Node, index: string): string[] {
  const equal: ts.SyntaxKind[] = [ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.EqualsEqualsToken];
  if (ts.isBinaryExpression(condition) && equal.includes(condition.operatorToken.kind)) {
    const { left, right } = condition;
    if (left.getText() === index && ts.isStringLiteralLike(right)) return [right.text];
    if (right.getText() === index && ts.isStringLiteralLike(left)) return [left.text];
  }
  const found: string[] = [];
  ts.forEachChild(condition, inner => { found.push(...comparedWith(inner, index)); });
  return found;
}

const call = (given: Partial<ToolItem> = {}): ToolItem => ({
  id: 'event-1', seq: 1, time: 0, turn: 1, type: 'tool', callId: 'a', name: 'bash', arguments: '{}',
  result: 'ok', error: null, beganAt: 0, durationMs: 10, trimmed: false, interrupted: false, approval: null,
  ...given,
});
const failedWith = (code: string, given: Partial<ToolItem> = {}): ToolItem =>
  call({ result: 'What the model reads.', error: { code, reason: 'What the service says of it.' }, ...given });

const hasWords = (saying: Saying) => {
  expect(saying.what.trim()).not.toBe('');
  if ('why' in saying) expect(saying.why?.trim()).not.toBe('');
};

describe('the catalogues', () => {
  it('have the same shape', () => {
    expect(shapeOf(zhCN)).toEqual(shapeOf(en));
    expect(shapeOf(ja)).toEqual(shapeOf(en));
  });

  it('are tried with numbers wherever a sentence takes some', () => {
    const functions = (value: unknown, path = ''): string[] => {
      if (typeof value === 'function') return [path];
      if (typeof value !== 'object' || value === null) return [];
      return Object.entries(value).flatMap(([key, inner]) => functions(inner, path ? `${path}.${key}` : key));
    };
    expect(functions(en).sort()).toEqual(Object.keys(samples).sort());
  });

  describe.each(catalogues)('in %s', (_name, messages) => {
    const said = everythingSaid(messages);

    it('say something at every place', () => {
      expect(said.filter(({ text }) => text.trim() === '')).toEqual([]);
      expect(said.length).toBeGreaterThan(80);
    });

    it('hold no code of the service', () => {
      // A code is written in capitals. Most have an underscore, and the others are listed.
      const withUnderscore = /[A-Z][A-Z0-9]*_[A-Z0-9_]+/;
      const listed = new RegExp(`\\b(${[...modelFailureCodes, ...toolCodes].join('|')})\\b`);
      expect(said.filter(({ text }) => withUnderscore.test(text.replace(/\bCLAVILUX_HOME\b/g, '')) || listed.test(text))).toEqual([]);
    });

    it('hold no value of the protocol and no name of an event', () => {
      const values = [
        ...sandboxModes, 'full-access', 'allowed-once', 'max-tokens', 'tool-calls', 'next-turn', 'next-step',
        'in_progress', 'aborted', 'disposed',
      ];
      // An event is named with a slash, as in `turn/end`. An address of the web has slashes
      // of its own and names no event, and neither does the unit of how fast a model writes.
      const event = /[a-z]+\/[a-z]+/;
      const address = /https?:\/\/[^\s，。]+/g;
      const found = said.filter(({ text }) => event.test(text.replace(address, '').replace(/\b(?:tok|kb)\/s\b/g, '')
        .replace(/~\/\.clavilux\/config\.yml|engine\/licenses|huggingface\.co\/Xenova\/modnet/g, ''))
        || values.some(value => text.includes(value)));
      expect(found).toEqual([]);
    });

    it('stay calm', () => {
      const loud = /[!！]|oops|successfully/i;
      expect(said.filter(({ text }) => loud.test(text))).toEqual([]);
    });

    it('have no blanks at their ends and none doubled', () => {
      expect(said.filter(({ text }) => text !== text.trim() || /\s{2,}/.test(text))).toEqual([]);
    });
  });

  it('name nothing of Windows in what they say on a Mac alone', () => {
    // The words of a Mac are at keys that end in Mac, or within them, as the other words of the same thing are without it. In the
    // tables that are keyed by their English, they are the sentences that stand in the list beside those of Windows.
    const macSentences = MAC_SENTENCES.map(([, mac]) => mac);
    for (const [, messages] of catalogues) {
      const onMac = everythingSaid(messages).filter(({ path }) => /Mac(\.|$)/.test(path) || macSentences.includes(path));
      expect(onMac.map(({ path }) => path)).toEqual(expect.arrayContaining([
        'label.themeEditor.moveToTrashMac', 'hint.themeEditor.removeAskMac', 'hint.studio.render.fallbackSystemMac',
        'hint.studio.photoPage.leftOutMac.referenced', 'label.studio.render.revealMac', 'label.studio.photoPage.export.revealMac',
        'hint.studio.colorPage.windowControls.selectedPointsMac', ...macSentences,
      ]));
      expect(onMac.filter(({ text }) => WINDOWS_ONLY.test(text) || JOINED_BY_PLUS.test(text))).toEqual([]);
    }
  });

  it('name nothing of Windows in what they say on both systems', () => {
    // What has words of a Mac beside it is said on Windows alone. Of the rest, one names both systems, and one names the windows
    // of a grade, which are shapes and not the system. A sentence that is given the name of a key is tried with the keys of a Mac.
    // The credit of the DirectX Shader Compiler is shown only where the package brings it, which is on Windows alone.
    const kept = new Set([
      // These descriptions identify the platforms on which the runtime or voice feature is available.
      'hint.vcRuntime', 'hint.app.credits.Voice generation. Installed on request on Windows and Linux.',
      'hint.studio.notHere', 'label.studio.colorPage.windowControls.list',
      'hint.app.credits.It comes from the Windows SDK of Microsoft, whose terms for it are in the notices of the engine.',
    ]);
    for (const [, messages] of catalogues) {
      const paths = new Set(everythingSaid(messages).map(({ path }) => path));
      const hasMacWords = (path: string) => path.split('.').some((_part, at, parts) =>
        paths.has(parts.map((part, each) => each === at ? `${part}Mac` : part).join('.')));
      const onBoth = everythingSaidOnMac(messages).filter(({ path }) => !/Mac(\.|$)/.test(path)
        && !MAC_SENTENCES.some(pair => pair.includes(path)) && !hasMacWords(path) && !kept.has(path));
      expect(onBoth.length).toBeGreaterThan(1000);
      expect(onBoth.filter(({ text }) => WINDOWS_ONLY.test(text) || JOINED_BY_PLUS.test(text))).toEqual([]);
    }
  });

  it('have the words of a Mac read by the page', () => {
    // Words of a Mac that no module of the page reads are never said, and the words of Windows are said on a Mac in their place.
    // A module reads words of a Mac where it reads their key in the words that hold them, and those words are followed from the
    // catalogue through the names that the module gives to words. So hint.loginItemMac is not read where label.loginItemMac alone
    // is, and the button that shows photos does not read the revealMac of the one that shows a film. Where the words of a Mac hold
    // more than one sentence, the page names each of them: after a dot, or as a value that it finds an index equal to before it
    // reads the words at that index. A sentence of a Mac in the tables that are keyed by their English is read by its English.
    // What a module does with the words once it has read them is not seen here. Nor is a condition that is written apart from
    // where the words are read, as in a function of its own or in a case of a switch, nor one that finds the index only unequal
    // to a value: the page is then taken to name every sentence within them. The tests of the pages try what is shown on a Mac,
    // as page-shell.test.tsx does for the start at login and photo-page.test.tsx does for what an import of photos leaves out.
    const modules = modulesOfThePage();
    const places = macPlaces(en);
    expect(places.length).toBeGreaterThan(10);
    const keys = new Set(places.map(({ key }) => key));
    const reads = modules.filter(({ text }) => [...keys].some(key => text.includes(key)))
      .flatMap(({ file, text }) => macReads(ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true), keys));
    const unread = places.flatMap(({ holders, key, within }) => {
      const place = [...holders, key].join('.');
      const found = reads.filter(read => read.key === key && read.holders?.length === holders.length
        && read.holders.every((each, at) => each === null || each === holders[at]));
      const named = new Set(found.flatMap(read => (read.within === 'every' ? within : read.within)));
      return found.length === 0 ? [place] : within.filter(inner => !named.has(inner)).map(inner => `${place}.${inner}`);
    });
    const sentences = MAC_SENTENCES.map(([, mac]) => mac.replace(/^(?:[A-Za-z]\w*\.)+/, ''));
    expect([...unread, ...sentences.filter(sentence => !modules.some(({ text }) => text.includes(sentence)))]).toEqual([]);
  });

  it('end a sentence with a full stop, and a line that is no sentence without one', () => {
    // In the row of a call, `what` is a few words. The name of an action is the
    // face of a button, and so is a label. A duration and the time that a turn took
    // are parts of a line.
    // Fairlight shares labels and hints in one catalogue; its sentence keys are full English sentences.
    // Action captions, status fragments and field labels live under hint as well.
    const fragments = new Set([
      'work.incomplete', 'work.tokenLimit', 'work.servicesFailed', 'work.loadingServices', 'work.runSaved',
      'saveEdit', 'cancelEdit', 'zoomWindow', 'exportDone', 'exportFailed', 'invalidWorkflow',
      'localOllama', 'localLmStudio', 'invalidPet', 'showExport', 'undoFiles', 'compacted', 'notCompacted',
      'omittedMessages', 'videoOn', 'videoOff', 'taskGrants', 'revokeGrants', 'concurrent', 'risks.delete',
      'risks.network', 'risks.outside_workspace', 'resumeInTask', 'key.overrides', 'key.saving',
      'studio.edit.finishing', 'studio.edit.silent_audio', 'studio.edit.mix_failed', 'studio.edit.angle_failed',
      'studio.edit.scope_failed', 'studio.edit.no_picture', 'studio.edit.window_read_failed', 'studio.edit.fair_no_copy',
      'studio.edit.fair_eq_bands', 'studio.edit.fair_fx_copied', 'studio.edit.match_color_lighting',
      'studio.colorPage.ignoredLutKeywords', 'studio.transportFeedback.preparing', 'studio.transportFeedback.dropping',
      'studio.transportFeedback.buffering', 'studio.transportFeedback.decode', 'studio.externalRender',
      'studio.measurePass.audio', 'studio.measurePass.light',
    ].map(key => 'hint.' + key));
    // Full instructions and warnings shared by Studio panels with their field labels.
    const instructions = new Set([
      'inspector.lockZoomLimit', 'historyEmpty', 'nestedSoundTools', 'addPixelsFirst', 'ruleTextRequired',
      'isolatedAngles', 'audioDropBlocked', 'trackLocked', 'autoPause', 'wipeChoose', 'wipeClip', 'gradeNothing',
      'invalidStudioNumber', 'invalidStudioStart', 'studioNumberReset', 'studioPowerRemove', 'studioApplyEffect',
      'studioNoEffectTarget', 'studioDeleteVertex', 'studioDeleteVertexMac', 'studioNoClipMatch',
      'studioPasteRange', 'studioEmptyExport', 'studioVoiceReady', 'studioVoiceText', 'studioVoiceSource',
      'studioVoiceConfirm', 'studioVoiceSeed', 'studioNeedAudioTarget', 'studioCaptureVoice', 'syncBeforeMulti',
      'angleGradeHint', 'dragAgent', 'normalizeCount', 'noteEdlGap', 'noteDip', 'noteSpeed', 'noteSourceCode',
      'noteEdlTrack', 'noteNoMarkers', 'noteCrop', 'noteCropSoft', 'notePan', 'noteSpeedLinear', 'noteColorGap',
      'noteChapter', 'noteMarkerColor', 'noteMusic', 'noteSilence', 'noteAnchor', 'noteAgain', 'noteTranscript',
      'noteCommitted', 'syncBinStart', 'syncReadError', 'automaticSaveNote', 'clipboardUnsent', 'cancelNotSent',
      'voiceAtStart', 'panSeekFail', 'audioExited', 'nodeMoved', 'queueUnavailable', 'standardsUnavailable',
      'scienceHint', 'drtHint', 'rolloffHint', 'rateControlHint', 'profileHint', 'busUsedBy', 'curveWheels',
      'curveWheelsMac', 'sceneThresholdRange', 'fusionNoControls', 'fusionDisconnected', 'fusionLoop',
      'clipPanStereoOnly', 'soundUnderrun', 'soundShort', 'viewerOutputError', 'viewerStalled', 'immediatePanel',
    ].map(key => 'label.studio.' + key));
    const isSentence = (path: string, text: string) => instructions.has(path) || path.endsWith('.why')
      // English uses preset notes supplied by the engine. The other two catalogues hold translated sentences.
      || (/^label\.studio\.deliver\..+ (upload|master) settings$/.test(path) && text !== path.slice('label.studio.deliver.'.length))
      || (path.startsWith('label.studio.') && path.endsWith('.')) || !(
      fragments.has(path) || (path === 'hint.studio.importWarning' && text.includes(' · '))
      || path.startsWith('tool.') || path.startsWith('actions.') || path.startsWith('label.')
      || path === 'duration' || path === 'turn.took'
    );
    for (const [, messages] of catalogues) {
      const stop = messages === en ? '.' : '。';
      const said = everythingSaid(messages);
      expect(said.filter(({ path, text }) => isSentence(path, text) && !text.endsWith(stop) && !text.endsWith(messages === en ? '?' : '？'))).toEqual([]);
      expect(said.filter(({ path, text }) => !isSentence(path, text) && /[.。]$/.test(text))).toEqual([]);
    }
  });

  it('keep the short line of a call short', () => {
    const lines = (messages: Messages): string[] => {
      const found: string[] = [];
      const visit = (value: unknown, path: string) => {
        if (typeof value === 'function') {
          for (const given of samples[path]) visit((value as (...given: unknown[]) => unknown)(...given), path);
        } else if (typeof value === 'object' && value !== null) {
          if ('what' in value) found.push((value as Saying).what);
          else for (const [key, inner] of Object.entries(value)) visit(inner, `${path}.${key}`);
        }
      };
      visit(messages.tool, 'tool');
      return found;
    };
    expect(lines(en).filter(line => line.length > 30)).toEqual([]);
    expect(lines(zhCN).filter(line => line.length > 14)).toEqual([]);
    // A word of Japanese that is written in katakana is long.
    expect(lines(ja).filter(line => line.length > 12)).toEqual([]);
  });

  it('are written as Chinese is written, in the Chinese one', () => {
    const said = everythingSaid(zhCN);
    const chinese = '[\\u4e00-\\u9fff]';
    // No blank between two Chinese characters, and no punctuation of half width beside one.
    const blank = new RegExp(`${chinese}\\s+${chinese}`);
    const halfWidth = new RegExp(`${chinese}\\s*[,;:?()]|[,;:?()]\\s*${chinese}|${chinese}\\.(\\s|$)`);
    expect(said.filter(({ text }) => blank.test(text))).toEqual([]);
    expect(said.filter(({ text }) => halfWidth.test(text))).toEqual([]);
    // A blank between Chinese and a number or a word in Latin letters. A count that is
    // written with 万 is one number, and has none inside.
    const touching = new RegExp(`${chinese}[A-Za-z0-9]|[A-Za-z0-9%](?![万亿])${chinese}`);
    expect(said.filter(({ text }) => touching.test(text))).toEqual([]);
    // The user is addressed as 你.
    expect(said.filter(({ text }) => text.includes('您'))).toEqual([]);
    // Every sentence is in Chinese: none was left as it is in English.
    const english = new Set(everythingSaid(en).map(({ text }) => text));
    const translated = said.filter(({ path, text }) => !NAMES.has(text) && !UNITS.has(path) && !KEPT_IN_ENGLISH.has(path));
    expect(translated.filter(({ text }) => english.has(text))).toEqual([]);
    expect(translated.filter(({ text }) => !new RegExp(chinese).test(text))).toEqual([]);
  });

  it('are written as Japanese is written, in the Japanese one', () => {
    const said = everythingSaid(ja);
    const kana = '[\\u3040-\\u30ff]';
    const japanese = '[\\u3005\\u3040-\\u30ff\\u4e00-\\u9fff]';
    // No blank between two Japanese characters, and no punctuation of half width beside one.
    const blank = new RegExp(`${japanese}\\s+${japanese}`);
    const halfWidth = new RegExp(`${japanese}\\s*[,;:?()]|[,;:?()]\\s*${japanese}|${japanese}\\.(\\s|$)`);
    expect(said.filter(({ text }) => blank.test(text))).toEqual([]);
    expect(said.filter(({ text }) => halfWidth.test(text))).toEqual([]);
    // A blank between Japanese and a number or a word in Latin letters. A count that is
    // written with 万 is one number, and has none inside.
    const touching = new RegExp(`${japanese}[A-Za-z0-9]|[A-Za-z0-9%](?![万億兆])${japanese}`);
    expect(said.filter(({ text }) => touching.test(text))).toEqual([]);
    // Every line is in Japanese: none was left as it is in English.
    const english = new Set(everythingSaid(en).map(({ text }) => text));
    const translated = said.filter(({ path, text }) => !NAMES.has(text) && !UNITS.has(path));
    expect(translated.filter(({ text }) => english.has(text))).toEqual([]);
    expect(translated.filter(({ text }) => !new RegExp(japanese).test(text))).toEqual([]);
    // And none was left as it is in Chinese, which has no kana. A sentence of Japanese has some.
    expect(said.filter(({ text }) => text.endsWith('。') && !new RegExp(kana).test(text))).toEqual([]);
    // A sentence is in the polite form. Those that name a version are no sentences but lines with a stop.
    const polite = /(です|ます|ました|ません|でした|ください)(（[^（）]*）)?$/;
    const versions = ['hint.about', 'hint.updates.version'];
    const sentences = said.filter(({ path, text }) => text.endsWith('。') && !versions.includes(path))
      .flatMap(({ path, text }) => text.split('。').filter(Boolean).map(sentence => ({ path, sentence })));
    expect(sentences.length).toBeGreaterThan(150);
    expect(sentences.filter(({ sentence }) => !polite.test(sentence))).toEqual([]);
    // A word from English that ends in a long vowel keeps its long mark.
    const clipped = /(フォルダ|ブラウザ|コンピュータ|フィルタ|サーバ|ユーザ|プロバイダ|メモリ|プロセッサ)(?!ー)/;
    expect(said.filter(({ text }) => clipped.test(text))).toEqual([]);
  });
});

describe('a sentence that names a key', () => {
  // The keys are given as the system writes them. On Windows the sentences read as they did when they named the keys themselves.
  const sentences = (messages: Messages, newLine: string, sendNow: string, held: string) => [
    messages.hint.keysIdle(newLine), messages.hint.keysRunning(sendNow),
    messages.hint.studio.settings.applied(held), messages.hint.studio.fusionPage.planarRegion(held),
  ];

  it('names the keys of Windows as it did before', () => {
    expect(sentences(en, 'Shift+Enter', 'Ctrl+Enter', 'Alt')).toEqual([
      'Enter sends. Shift+Enter starts a new line. A slash opens the commands.',
      'What you send with Ctrl+Enter is read as soon as running commands finish, and with Enter at the next step. Esc, pressed twice, stops the turn.',
      'Changes are made when you click Save, as one step that can be undone. Alt+click Save to keep this window open.',
      'Drag the points of the region in the viewer. Click a side of it to add a point there, and Alt+click a point to remove it.',
    ]);
    expect(sentences(zhCN, 'Shift+Enter', 'Ctrl+Enter', 'Alt')).toEqual([
      '回车发送，Shift+回车换行，输入斜杠打开命令。',
      'Ctrl+回车发送的内容会尽快生效，正在运行的命令会先做完，回车发送的在下一步生效。连按两次 Esc 停止本轮回复。',
      '点击“保存”后改动才会生效，并作为一步撤销。按住 Alt 点击“保存”可以不关闭此窗口。',
      '在检视器里拖动区域的点。点击区域的一条边，会在那里添加一个点；按住 Alt 点击一个点，会把它移除。',
    ]);
    expect(sentences(ja, 'Shift+Enter', 'Ctrl+Enter', 'Alt')).toEqual([
      'Enter で送信、Shift+Enter で改行、スラッシュでコマンドを開きます。',
      'Ctrl+Enter で送った内容は実行中のコマンドが終わり次第、Enter で送った内容は次のステップで読まれます。Esc を 2 回押すと、ターンが止まります。',
      '変更は「保存」をクリックしたときに反映され、1 ステップで取り消せます。Alt キーを押しながら「保存」をクリックすると、このウィンドウは開いたままになります。',
      'ビューアで領域のポイントをドラッグします。辺をクリックするとそこにポイントが加わり、Alt キーを押しながらポイントをクリックすると削除されます。',
    ]);
  });

  it('names the keys of a Mac by their signs, with no plus between them and a hyphen before a click', () => {
    expect(sentences(en, '⇧Enter', '⌘Enter', '⌥')).toEqual([
      'Enter sends. ⇧Enter starts a new line. A slash opens the commands.',
      'What you send with ⌘Enter is read as soon as running commands finish, and with Enter at the next step. Esc, pressed twice, stops the turn.',
      'Changes are made when you click Save, as one step that can be undone. ⌥-click Save to keep this window open.',
      'Drag the points of the region in the viewer. Click a side of it to add a point there, and ⌥-click a point to remove it.',
    ]);
    expect(sentences(zhCN, '⇧Enter', '⌘Enter', '⌥')).toEqual([
      '回车发送，⇧回车换行，输入斜杠打开命令。',
      '⌘回车发送的内容会尽快生效，正在运行的命令会先做完，回车发送的在下一步生效。连按两次 Esc 停止本轮回复。',
      '点击“保存”后改动才会生效，并作为一步撤销。按住 ⌥ 点击“保存”可以不关闭此窗口。',
      '在检视器里拖动区域的点。点击区域的一条边，会在那里添加一个点；按住 ⌥ 点击一个点，会把它移除。',
    ]);
    expect(sentences(ja, '⇧Enter', '⌘Enter', '⌥')).toEqual([
      'Enter で送信、⇧Enter で改行、スラッシュでコマンドを開きます。',
      '⌘Enter で送った内容は実行中のコマンドが終わり次第、Enter で送った内容は次のステップで読まれます。Esc を 2 回押すと、ターンが止まります。',
      '変更は「保存」をクリックしたときに反映され、1 ステップで取り消せます。⌥ キーを押しながら「保存」をクリックすると、このウィンドウは開いたままになります。',
      'ビューアで領域のポイントをドラッグします。辺をクリックするとそこにポイントが加わり、⌥ キーを押しながらポイントをクリックすると削除されます。',
    ]);
  });
});

describe('the bin of the system, in Japanese', () => {
  it('is the ごみ箱 of Windows and the ゴミ箱 of a Mac', () => {
    expect(ja.label.themeEditor.moveToTrash).toBe('ごみ箱に移動');
    expect(ja.hint.themeEditor.removeAsk('Dusk')).toBe('「Dusk」をごみ箱に移動します。あとでごみ箱から元に戻せます。');
    expect(ja.label.themeEditor.moveToTrashMac).toBe('ゴミ箱に移動');
    expect(ja.hint.themeEditor.removeAskMac('Dusk')).toBe('「Dusk」をゴミ箱に移動します。あとでゴミ箱から元に戻せます。');
  });
});

describe('the files that a library keeps outside itself, left out of an import on a Mac', () => {
  it('are said to be not where the library says or in a folder that cannot be read, with what to do of each', () => {
    // Such a file is imported where it lies. It is left out where it is not there, as on a disk that is not connected, and where
    // a folder on the way to it cannot be read, as one of another user.
    expect(en.hint.studio.photoPage.leftOutMac.referenced).toBe('These files are kept outside the library, and are not where it says '
      + 'they are or are in a folder that cannot be read. Connect the disk that holds them or get permission to read that folder, '
      + 'then import the library again, or locate them and import their folder.');
    expect(zhCN.hint.studio.photoPage.leftOutMac.referenced).toBe('这些文件放在图库之外，不在图库记下的位置，或者在无法读取的文件夹里。'
      + '先接上存放它们的磁盘，或者取得读取那个文件夹的权限，再重新导入图库；也可以找到它们，再导入它们所在的文件夹。');
    expect(ja.hint.studio.photoPage.leftOutMac.referenced).toBe('これらのファイルはライブラリの外に置かれていて、ライブラリに記録された場所に'
      + 'ないか、アクセス権のないフォルダーにあります。先にファイルのあるディスクを接続するか、そのフォルダーのアクセス権を得て、ライブラリを'
      + 'もう一度読み込んでください。または、ファイルを探して、そのフォルダーを読み込んでください。');
  });
});

describe('picking a catalogue', () => {
  it.each(['zh-CN', 'zh', 'zh_CN', 'ZH-cn', 'zh-Hans', 'zh-Hans-CN', 'zh-SG', 'zh-TW'])(
    'gives the Chinese one for %s', (locale) => {
      expect(messagesFor(locale)).toBe(zhCN);
    },
  );

  it.each(['ja', 'ja-JP', 'ja_JP', 'JA-jp', 'ja-Jpan-JP'])(
    'gives the Japanese one for %s', (locale) => {
      expect(messagesFor(locale)).toBe(ja);
    },
  );

  it.each(['en', 'en-US', 'en_GB', 'ko', 'ko-KR', 'fr-FR', 'zhuang', 'jam', 'jv-ID', '', 'C'])(
    'gives the English one for %s', (locale) => {
      expect(messagesFor(locale)).toBe(en);
    },
  );
});

describe('the parts of a duration', () => {
  it('are hours, minutes and seconds', () => {
    expect(splitDuration(42)).toEqual({ hours: 0, minutes: 0, seconds: 42 });
    expect(splitDuration(125)).toEqual({ hours: 0, minutes: 2, seconds: 5 });
    expect(splitDuration(3725)).toEqual({ hours: 1, minutes: 2, seconds: 5 });
  });

  it('keep a tenth of a second below ten seconds, and whole seconds above', () => {
    expect(splitDuration(0.52).seconds).toBe(0.5);
    expect(splitDuration(9.96).seconds).toBe(10);
    expect(splitDuration(41.6).seconds).toBe(42);
    // Rounding does not make sixty seconds of fifty-nine and a half.
    expect(splitDuration(59.6)).toEqual({ hours: 0, minutes: 1, seconds: 0 });
  });

  it('are nothing for a time that is no time', () => {
    expect(splitDuration(-3)).toEqual({ hours: 0, minutes: 0, seconds: 0 });
    expect(splitDuration(Number.NaN)).toEqual({ hours: 0, minutes: 0, seconds: 0 });
  });

  it('are said in words', () => {
    expect([0.5, 1, 42, 60, 125, 3600, 3725].map(en.duration)).toEqual([
      '0.5 s', '1 s', '42 s', '1 min', '2 min 5 s', '1 h', '1 h 2 min',
    ]);
    expect([0.5, 1, 42, 60, 125, 3600, 3725].map(zhCN.duration)).toEqual([
      '0.5 秒', '1 秒', '42 秒', '1 分钟', '2 分 5 秒', '1 小时', '1 小时 2 分',
    ]);
    expect([0.5, 1, 42, 60, 125, 3600, 3725].map(ja.duration)).toEqual([
      '0.5 秒', '1 秒', '42 秒', '1 分', '2 分 5 秒', '1 時間', '1 時間 2 分',
    ]);
  });
});

describe.each(catalogues)('what is said in %s', (_name, messages) => {
  it.each(modelFailureCodes)('has words for the failure %s of a request', (code) => {
    for (const status of [undefined, null, 401]) {
      hasWords(sayModelFailure(messages, classifyModelFailure({ code, status })));
    }
  });

  // The three things that can be wrong with a key, each by the status that tells it apart.
  const ofAKey = [['noKey', null], ['keyRefused', 401], ['keyProblem', undefined]] as const;

  it.each(ofAKey)('says of %s which service is meant, where that is known', (kind, status) => {
    const failure = classifyModelFailure({ code: 'AUTH', message: 'what the service wrote', status });
    expect(failure.kind).toBe(kind);
    expect(sayModelFailure(messages, failure)).toBe(messages.model[kind]);
    expect(sayModelFailure(messages, failure, null)).toBe(messages.model[kind]);
    expect(sayModelFailure(messages, failure, '')).toBe(messages.model[kind]);
    const named = sayModelFailure(messages, failure, 'DeepSeek');
    expect(named).toEqual(messages.model.named[kind]('DeepSeek'));
    expect(named.what).toContain('DeepSeek');
    const unnamed: Saying = messages.model[kind];
    expect(named.what).not.toBe(unnamed.what);
    // What can be done about it is said as it is said without the name.
    expect(named.why).toBe(unnamed.why);
    // A turn that ended with that failure says the same.
    const ended = classifyTurnEnd('error', 'AUTH: what the service wrote', { code: 'AUTH', message: 'what the service wrote', status });
    expect(sayTurn(messages, ended, 'DeepSeek')).toEqual(messages.model.named[kind]('DeepSeek'));
    expect(sayTurn(messages, ended)).toBe(messages.model[kind]);
  });

  it('has nothing to say of a service where a turn did not end with the failure of a request', () => {
    expect(sayTurn(messages, classifyTurnEnd('aborted', 'user'), 'DeepSeek')).toEqual(sayTurn(messages, classifyTurnEnd('aborted', 'user')));
  });

  it('names the service only where something is wrong with a key', () => {
    for (const code of modelFailureCodes.filter(code => code !== 'AUTH')) {
      for (const status of [undefined, null, 401]) {
        const failure = classifyModelFailure({ code, status });
        expect(sayModelFailure(messages, failure, 'DeepSeek'), `${code} ${status}`).toBe(messages.model[failure.kind]);
      }
    }
    // Every kind that is said with a name is one that is said without, too.
    expect(Object.keys(messages.model.named).sort()).toEqual(['keyProblem', 'keyRefused', 'noKey']);
  });

  it('has words for a failure that it does not know', () => {
    expect(sayModelFailure(messages, classifyModelFailure({ code: 'HTTP_418' }))).toBe(messages.model.unknown);
  });

  it.each(toolCodes)('has words for the code %s of a call', (code) => {
    hasWords(sayTool(messages, classifyTool(failedWith(code))));
  });

  it('has words for a call that was not allowed, whoever did not allow it', () => {
    const said = (policy: string | null) =>
      sayTool(messages, classifyTool(failedWith('APPROVAL_REJECTED', { approval: { outcome: 'rejected', policy } })));
    expect(said('ask')).toBe(messages.tool.declined);
    expect(said('never')).toBe(messages.tool.refused.policy);
    expect(said(null)).toBe(messages.tool.refused.approval);
  });

  it.each([
    'HOOK_BLOCKED', 'APPROVAL_UNAVAILABLE', 'APPROVAL_CANCELLED', 'OUTSIDE_WORKING_DIRECTORY', 'NOT_WRITABLE',
    'RULES_UNREADABLE', 'RULES_NOT_READ', 'WORKING_DIRECTORY_MOVED', 'TOOL_NOT_STARTED', 'TOOL_OUTCOME_UNKNOWN',
    'A_CODE_OF_TOMORROW',
  ])('has words for the code %s, which the design does not list', (code) => {
    hasWords(sayTool(messages, classifyTool(failedWith(code))));
  });

  it('has words for a call that has not ended, and for one that went well', () => {
    expect(sayTool(messages, classifyTool(call({ result: null })))).toBe(messages.tool.running);
    const waiting = call({ result: null, approval: { outcome: null, policy: 'ask' } });
    expect(sayTool(messages, classifyTool(waiting))).toBe(messages.tool.waitingForApproval);
    expect(sayTool(messages, classifyTool(call({ result: null, interrupted: true })))).toBe(messages.tool.noResult);
    expect(sayTool(messages, classifyTool(call()))).toBe(messages.tool.done);
  });

  it('names the exit code of a command, and the time after which one was stopped', () => {
    const exited = sayTool(messages, classifyTool(call({ result: 'no\n[exit code 3]' })));
    expect(exited).toEqual(messages.tool.exited(3));
    expect(exited.what).toContain('3');
    const stopped = sayTool(messages, classifyTool(call({ result: '[the command was stopped after 120 seconds]' })));
    expect(stopped).toEqual(messages.tool.timedOut.command(120));
    expect(stopped.why).toContain(messages.duration(120));
  });

  it.each(turnEndReasons)('has words for a turn that ended as %s', (reason) => {
    const said = sayTurn(messages, classifyTurnEnd(reason, null));
    // A turn that completed did not go wrong. The line about it says how long it took.
    if (reason === 'completed') expect(said).toBeNull();
    else hasWords(said!);
  });

  it.each([
    ['aborted', 'user'], ['aborted', 'parent'], ['aborted', 'hook'], ['aborted', 'budget'], ['aborted', 'disposed'],
    ['blocked', 'the turn has taken its 30 steps'],
    ['blocked', 'the turn has used 200341 tokens, and it has 200000'],
    ['blocked', 'the turn has run for 601 seconds, and it has 600'],
    ['blocked', 'a hook stopped the input: not on a Friday'],
    ['error', 'RATE_LIMIT: Too many requests.'],
    ['error', 'KeyError: 3'],
    ['paused', null],
  ])('has words for a turn that ended as %s with the detail %s', (reason, detail) => {
    const outcome = classifyTurnEnd(reason, detail);
    const said = sayTurn(messages, outcome)!;
    hasWords(said);
    // A sentence of the service is for a view of the details. No sentence of the interface repeats it.
    if (detail?.includes(' ')) expect(`${said.what} ${said.why ?? ''}`).not.toContain(detail);
  });

  it('says of a turn that the model failed what it says of the failure', () => {
    const outcome = classifyTurnEnd('error', 'SERVER: down');
    expect(sayTurn(messages, outcome)).toBe(messages.model.server);
  });

  it('names the limit of steps that a turn reached', () => {
    const said = sayTurn(messages, classifyTurnEnd('blocked', 'the turn has taken its 30 steps'))!;
    expect(said.what).toContain('30');
  });

  it('says that a turn reached its limit of steps where the log does not say how many they were', () => {
    const counted = sayTurn(messages, classifyTurnEnd('blocked', 'the turn has taken its 30 steps', null, 'STEP_BUDGET'))!;
    const uncounted = sayTurn(messages, classifyTurnEnd('blocked', 'no step is left', null, 'STEP_BUDGET'))!;
    hasWords(uncounted);
    // It makes up no number, and it says the same of what the user can do next.
    expect(uncounted.what).not.toMatch(/\d|null|NaN/);
    expect(uncounted.what).not.toBe(counted.what);
    expect(uncounted.why).toBe(counted.why);
  });

  it.each(sandboxModes.flatMap(mode => approvalPolicies.map(policy => [mode, policy])))(
    'says what a session may do in the mode %s with the policy %s', (mode, policy) => {
      const said = sayPermissions(messages, mode, policy);
      expect(said.trim()).not.toBe('');
      expect(said).not.toBe(messages.permissions.unknown);
    },
  );

  it('does not say what a session may do where the status does not tell', () => {
    expect(sayPermissions(messages, null, 'ask')).toBe(messages.permissions.unknown);
    expect(sayPermissions(messages, 'workspace-write', null)).toBe(messages.permissions.unknown);
    expect(sayPermissions(messages, 'a mode of tomorrow', 'ask')).toBe(messages.permissions.unknown);
    // With full access no command waits for a yes, whatever the policy.
    expect(sayPermissions(messages, 'danger-full-access', null)).toBe(messages.permissions.fullAccess);
  });

  it.each(sandboxStrengths)('says how well commands are held where the strength is %s', (strength) => {
    expect(sayConfinement(messages, strength)?.trim()).toBeTruthy();
  });

  it('says nothing of a strength that it does not know', () => {
    expect(sayConfinement(messages, null)).toBeNull();
    expect(sayConfinement(messages, 'airtight')).toBeNull();
  });

  it('names every action that can come next', () => {
    const actions: Exclude<ActionKey, 'none'>[] = ['retry', 'openModelSettings', 'openPermissions', 'compact'];
    for (const action of actions) expect(messages.actions[action].trim()).not.toBe('');
    expect(Object.keys(messages.actions).sort()).toEqual([...actions].sort());
  });

  it.each(logs)('has words for everything that happened in %s', (name) => {
    const projection = projectEvents(eventsOf(name));
    for (const item of projection.items) {
      if (item.type === 'tool') hasWords(sayTool(messages, classifyTool(item)));
      if (item.type === 'notice' && item.cause.kind === 'attempt') {
        hasWords(sayModelFailure(messages, classifyModelFailure(item.cause.failure)));
      }
      if (item.type === 'notice' && item.cause.kind === 'retry') {
        expect(messages.wait.retry(item.cause.delayMs / 1000, item.cause.attempt).trim()).not.toBe('');
      }
    }
    for (const entry of groupTurns(projection)) {
      if (entry.kind !== 'turn') continue;
      const outcome = turnOutcome(entry);
      expect(outcome).not.toBeNull();
      if (outcome!.kind !== 'completed') hasWords(sayTurn(messages, outcome!)!);
    }
  });
});

describe('the words of the design', () => {
  const turnsOf = (name: 'tour'): Turn[] =>
    groupTurns(projectEvents(eventsOf(name))).filter((entry): entry is Turn => entry.kind === 'turn');

  it('are said as the design says them', () => {
    // Section 5.3: a turn that the user stopped, and one that came to its end.
    const [first, second] = turnsOf('tour');
    expect(sayTurn(zhCN, turnOutcome(second)!)).toEqual({ what: '你停止了本轮回复。' });
    expect(zhCN.turn.took(42, 3)).toBe('用了 42 秒，3 步');
    expect(zhCN.turn.took((first.end!.time - first.startedAt) / 1000, first.rounds)).toBe('用了 14 秒，5 步');
    // Section 5.3: the wait before a request is made again.
    expect(zhCN.wait.retry(4, 2)).toBe('4 秒后第 2 次重试。');
    // Section 5.4: what a call says once the question about it is answered.
    expect(zhCN.tool.allowedByYou).toBe('你同意了');
    expect(zhCN.tool.declined.what).toBe('你没有同意');
    // Section 5.6: the permissions in a sentence.
    expect(sayPermissions(zhCN, 'workspace-write', 'ask')).toBe('可以修改这个项目里的文件，运行命令之前会问。');
  });

  it('are said in Japanese too', () => {
    const [first, second] = turnsOf('tour');
    expect(sayTurn(ja, turnOutcome(second)!)).toEqual({ what: 'このターンを停止しました。' });
    expect(ja.turn.took((first.end!.time - first.startedAt) / 1000, first.rounds)).toBe('14 秒、5 ステップで完了');
    expect(ja.wait.retry(4, 2)).toBe('4 秒後に再試行します（2 回目）。');
    expect(ja.wait.retry(0, 3)).toBe('再試行しています（3 回目）。');
    expect(ja.tool.allowedByYou).toBe('承認済み');
    expect(ja.tool.declined.what).toBe('却下');
    expect(ja.tool.exited(1).what).toBe('終了コード 1');
    expect(ja.turn.limit.steps(30).what).toBe('このターンは、上限の 30 ステップに達しました。');
    expect(ja.turn.limit.steps(null).what).toBe('このターンは、ステップ数の上限に達しました。');
    expect(sayPermissions(ja, 'workspace-write', 'ask'))
      .toBe('このプロジェクトのファイルを変更できます。コマンドを実行する前に確認します。');
  });

  it('name the service that a key is missing for, or that did not accept one', () => {
    expect(en.model.named.noKey('DeepSeek')).toEqual({ what: 'No API key is set up for DeepSeek.' });
    expect(zhCN.model.named.noKey('DeepSeek')).toEqual({ what: '还没有配置 DeepSeek 的 API 密钥。' });
    expect(ja.model.named.noKey('DeepSeek')).toEqual({ what: 'DeepSeek の API キーが設定されていません。' });
    expect(en.model.named.keyRefused('my-own').what).toBe('my-own did not accept the API key.');
    expect(zhCN.model.named.keyRefused('my-own').what).toBe('my-own 没有接受这个 API 密钥。');
    expect(ja.model.named.keyRefused('my-own').what).toBe('my-own が API キーを受け付けませんでした。');
    expect(en.model.named.keyProblem('DeepSeek').what).toBe('DeepSeek cannot be used with the API key as it is.');
    expect(zhCN.model.named.keyProblem('DeepSeek').what).toBe('现在的 API 密钥用不了 DeepSeek。');
    expect(ja.model.named.keyProblem('DeepSeek').what).toBe('現在の API キーでは、DeepSeek を利用できません。');
  });

  it('are said in English too', () => {
    const [first, second] = turnsOf('tour');
    expect(sayTurn(en, turnOutcome(second)!)).toEqual({ what: 'You stopped this turn.' });
    expect(en.turn.took((first.end!.time - first.startedAt) / 1000, first.rounds)).toBe('Took 14 s, 5 steps');
    expect(en.turn.took(1, 1)).toBe('Took 1 s, 1 step');
    expect(en.wait.retry(4, 2)).toBe('Trying again in 4 s (retry 2).');
    expect(en.wait.retry(0, 3)).toBe('Trying again now (retry 3).');
    expect(en.tool.exited(1).what).toBe('Exit code 1');
    expect(en.turn.limit.steps(1).what).toBe('This turn reached its limit of 1 step.');
    expect(en.turn.limit.steps(null).what).toBe('This turn reached its limit of steps.');
  });
});
