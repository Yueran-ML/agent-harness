import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  agoOf, anotherServiceChosen, argumentsOf, callSeconds, consentOf, contextPercent, countOf, folderName, goneWords, HISTORY_PAGE,
  joined, keyAtHand, objectOf, presetOf,
  presets, retryText, scopeOf, servicesToSwitchTo, servicesToTell, serviceTitle, skillLine, skillNamed, SKILLS_SHOWN, skillsOf, skillsToShow, standingOf,
  stepped,
  STILL_STARTING_MS, subagentKind, tail, taskTitle, TIME_WORTH_SAYING_MS, toolKind, verbOf, waitingWords,
} from '../src/app/tell';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { projectEvents, type ToolItem } from '../src/state';
import { groupTurns, type Turn } from '../src/turns';
import { permissionPresetFromCommand } from '../src/uiActions';
import { sayPermissions } from '../src/words';
import { loginItemOf } from '../src/app/system';
import { approvalPolicies, sandboxModes } from './appendix';

const minute = 60_000;
const hour = 60 * minute;
const day = 24 * hour;

// What the service says in the places that the interface reads word for word.
const permissions = readFileSync(new URL('../../src/columbina/permissions/__init__.py', import.meta.url), 'utf8');

describe('the name of a folder', () => {
  it('is the last part of a path, however the path is written', () => {
    expect(folderName('F:\\work\\project')).toBe('project');
    expect(folderName('/home/someone/project')).toBe('project');
    expect(folderName('F:\\work\\project\\')).toBe('project');
    expect(folderName('/home/someone/project/')).toBe('project');
    expect(folderName('F:\\mixed/separators\\here')).toBe('here');
  });

  it('is the path itself where the path has no parts', () => {
    expect(folderName('/')).toBe('/');
    expect(folderName('')).toBe('');
  });

  it('keeps blanks and characters of other scripts', () => {
    expect(folderName('F:\\my work\\我的 项目')).toBe('我的 项目');
  });
});

describe('how long ago', () => {
  const now = 1_800_000_000_000;

  it.each([
    [0, 'just now'],
    [59_999, 'just now'],
    [minute, '1 min ago'],
    [59 * minute + 59_999, '59 min ago'],
    [hour, '1 h ago'],
    [23 * hour + 59 * minute, '23 h ago'],
    [day, '1 d ago'],
    [45 * day, '45 d ago'],
  ])('%d ms is "%s"', (elapsed, said) => {
    expect(agoOf(en, now - elapsed, now)).toBe(said);
  });

  it('takes a moment that lies ahead for now', () => {
    // The log is written by another program, whose clock may be a little ahead.
    expect(agoOf(en, now + 5 * minute, now)).toBe('just now');
  });

  it('is said in the language of the catalogue', () => {
    expect(agoOf(zhCN, now - 3 * hour, now)).toBe('3 小时前');
  });
});

describe('what a task is called', () => {
  it('is the first line of what it began with', () => {
    expect(taskTitle(en, 'Fix the build.\nIt fails on Windows.')).toBe('Fix the build.');
    expect(taskTitle(en, 'One line')).toBe('One line');
  });

  it('skips blank lines and blanks at the ends', () => {
    expect(taskTitle(en, '\n\n  Fix the build.  \nmore')).toBe('Fix the build.');
    expect(taskTitle(en, 'Fix the build.   \r\nmore')).toBe('Fix the build.');
  });

  it('is the name of a new task where nothing was said yet', () => {
    expect(taskTitle(en, null)).toBe('New task');
    expect(taskTitle(en, '')).toBe('New task');
    expect(taskTitle(en, ' \n\t ')).toBe('New task');
    expect(taskTitle(zhCN, null)).toBe('新任务');
  });
});

describe('how full the context is', () => {
  it('is a whole number of percent', () => {
    expect(contextPercent(0, 1000)).toBe(0);
    expect(contextPercent(254, 1000)).toBe(25);
    expect(contextPercent(255, 1000)).toBe(26);
    expect(contextPercent(1000, 1000)).toBe(100);
  });

  it('is never more than all of it', () => {
    // A request may count more than the window that the service names.
    expect(contextPercent(1500, 1000)).toBe(100);
  });

  it('is not known where the size of the window is not', () => {
    expect(contextPercent(500, null)).toBeNull();
    expect(contextPercent(500, undefined)).toBeNull();
    expect(contextPercent(500, 0)).toBeNull();
    expect(contextPercent(500, -1)).toBeNull();
  });
});

describe('the name of the service that a model comes from', () => {
  const service = (name: string, title: string, own = false) => ({
    name, title, base_url: 'https://api.example.com/v1', own, model: null, context_window: null, key_env: null, key_page: null,
    key: 'none' as const,
  });
  // As `columbina setup --list` tells of them: of a service of the user's own, the title is its address.
  const listed = {
    use: 'deepseek',
    services: [service('deepseek', 'DeepSeek'), service('my-own', 'http://10.0.0.5:8000/v1', true)],
  };

  it('is the title that the list of services gives it', () => {
    expect(serviceTitle('deepseek', listed)).toBe('DeepSeek');
  });

  it('is the name that its user gave it, for a service of the user\'s own', () => {
    expect(serviceTitle('my-own', listed)).toBe('my-own');
  });

  it('is the name that the service process gives, where the list does not have it or is not there', () => {
    expect(serviceTitle('moonshot', listed)).toBe('moonshot');
    expect(serviceTitle('deepseek', null)).toBe('deepseek');
  });

  it('is not known where the service process names none', () => {
    expect(serviceTitle(null, listed)).toBeNull();
    expect(serviceTitle(undefined, listed)).toBeNull();
    expect(serviceTitle('', listed)).toBeNull();
  });
});

describe('a choice of service that the service process has not taken up', () => {
  const listed = (use: string | null) => ({ use, services: [] });

  it('is one of another service than the process talks to', () => {
    expect(anotherServiceChosen(listed('my-own'), 'deepseek')).toBe(true);
    expect(anotherServiceChosen(listed('deepseek'), 'deepseek')).toBe(false);
  });

  it('is none where nothing was chosen: the process goes by its profile, as it does', () => {
    expect(anotherServiceChosen(listed(null), 'deepseek')).toBe(false);
    expect(anotherServiceChosen(listed(''), 'deepseek')).toBe(false);
    expect(anotherServiceChosen(null, 'deepseek')).toBe(false);
  });

  it('is not known where no process says which service it talks to', () => {
    for (const provider of [null, undefined, '']) expect(anotherServiceChosen(listed('my-own'), provider)).toBe(false);
  });
});

describe('a key that is at hand for the next request', () => {
  const service = (name: string, key: string, key_env: string | null = 'A_KEY', own = false) => ({
    name, title: name, base_url: 'https://api.example.com/v1', own, model: null, context_window: null, key_env, key,
    key_page: null,
  });
  const listed = {
    use: 'deepseek',
    services: [
      service('deepseek', 'none'), service('openai', 'stored'), service('moonshot', 'environment'),
      service('zhipu', 'stored-for-another-address'), service('ollama', 'none', null),
      service('my-own', 'none', 'COLUMBINA_API_KEY', true), service('my-other', 'stored-for-another-address', 'COLUMBINA_API_KEY', true),
    ],
  };

  it('is there where the service has one, stored or in its variable', () => {
    expect(keyAtHand('openai', listed)).toBe(true);
    expect(keyAtHand('moonshot', listed)).toBe(true);
  });

  it('is not there where none is, or one that was typed in for another address', () => {
    expect(keyAtHand('deepseek', listed)).toBe(false);
    // A key is sent only to the place that it was typed in for.
    expect(keyAtHand('zhipu', listed)).toBe(false);
  });

  it('is not needed where the service asks for none', () => {
    expect(keyAtHand('ollama', listed)).toBe(true);
  });

  it('is not known to be needed by a service that the user added', () => {
    // Such a service is asked without a key where none is stored for it. It may answer.
    expect(keyAtHand('my-own', listed)).toBe(true);
    expect(keyAtHand('my-other', listed)).toBe(true);
  });

  it('is not known to be there where the window has no list, or knows of no service', () => {
    expect(keyAtHand('openai', null)).toBe(false);
    for (const provider of [null, undefined, '']) expect(keyAtHand(provider, listed)).toBe(false);
  });

  it('is left to the user to try where the list does not have the service', () => {
    // A profile may name a service of its own, which the window knows nothing of.
    expect(keyAtHand('in-house', listed)).toBe(true);
    // Not one whose name only begins alike.
    expect(keyAtHand('deep', listed)).toBe(true);
    expect(keyAtHand('deep', { use: null, services: [service('deepseek', 'none')] })).toBe(true);
  });
});

describe('the services that the settings tell of', () => {
  const service = (name: string, key = 'none', own = false) => ({
    name, title: name.toUpperCase(), base_url: 'https://api.example.com/v1', own, model: null, context_window: null,
    key_env: 'A_KEY', key, key_page: null,
  });
  const all = [
    service('deepseek'), service('openai', 'stored'), service('moonshot', 'environment'),
    service('zhipu', 'stored-for-another-address'), service('ollama'), service('my-own', 'none', true),
  ];
  const names = (told: { known: { name: string }[] }) => told.known.map(known => known.name);

  it('are the one in use, those that the user added and those that a key is there for', () => {
    const told = servicesToTell({ use: 'ollama', services: all }, 'ollama');
    expect(told.inUse).toBe('ollama');
    // In the order of the list. `deepseek` has nothing to do with this user.
    expect(names(told)).toEqual(['openai', 'moonshot', 'zhipu', 'ollama', 'my-own']);
  });

  it('take the service that was chosen for the one in use, whatever runs at the moment', () => {
    // Another service was chosen in the window for the key, and the service process is not started again yet.
    const told = servicesToTell({ use: 'ollama', services: all }, 'deepseek');
    expect(told.inUse).toBe('ollama');
    expect(names(told)).not.toContain('deepseek');
  });

  it('take the service that the service process names where none was chosen', () => {
    // A first start: nothing is chosen, nothing is stored, and the program goes by its profile.
    const fresh = all.map(one => ({ ...one, key: 'none', own: false }));
    expect(servicesToTell({ use: null, services: fresh }, 'deepseek')).toEqual({ inUse: 'deepseek', known: [fresh[0]] });
    expect(servicesToTell({ use: '', services: fresh }, 'deepseek').inUse).toBe('deepseek');
    // No service process, or one that names no service: nothing is in use that the window knows of.
    for (const provider of [null, undefined, '']) {
      expect(servicesToTell({ use: null, services: fresh }, provider)).toEqual({ inUse: null, known: [] });
    }
  });

  it('are none where the window has no list, though it knows what is in use', () => {
    expect(servicesToTell(null, 'deepseek')).toEqual({ inUse: 'deepseek', known: [] });
    expect(servicesToTell(null, null)).toEqual({ inUse: null, known: [] });
  });

  it('do not hold a service in use that the list does not have', () => {
    // The profile names a service of its own. It is in use, and the list has nothing to say of it.
    expect(servicesToTell({ use: null, services: [service('deepseek')] }, 'in-house')).toEqual({ inUse: 'in-house', known: [] });
  });
});

describe('the start with the system, as the shell says it', () => {
  it('is offered and on only where the shell says so in so many words', () => {
    expect(loginItemOf({ offered: true, on: true })).toEqual({ offered: true, on: true, approval: false });
    expect(loginItemOf({ offered: true, on: false })).toEqual({ offered: true, on: false, approval: false });
    for (const answer of [{ offered: 'yes', on: 1 }, { offered: 1, on: 'true' }, { offered: false, on: true, approval: true }, null, 'on', undefined]) {
      expect(loginItemOf(answer)).toEqual({ offered: false, on: false, approval: false });
    }
  });

  it('waits for the approval of the user only where the shell says so, and is on while it waits', () => {
    expect(loginItemOf({ offered: true, on: true, approval: true })).toEqual({ offered: true, on: true, approval: true });
    expect(loginItemOf({ offered: true, on: false, approval: true })).toEqual({ offered: true, on: true, approval: true });
    expect(loginItemOf({ offered: true, on: true, approval: 'yes' })).toEqual({ offered: true, on: true, approval: false });
  });
});

describe('the services that the list of models offers to switch to', () => {
  const service = (name: string, given: { key?: string; own?: boolean; key_env?: string | null; model?: string | null } = {}) => ({
    name, title: name.toUpperCase(), base_url: 'https://api.example.com/v1', own: given.own ?? false,
    model: given.model === undefined ? 'a-model' : given.model, context_window: null,
    key_env: given.key_env === undefined ? 'A_KEY' : given.key_env, key: given.key ?? 'none', key_page: null,
  });
  const all = [
    service('deepseek'), service('openai', { key: 'stored' }), service('moonshot', { key: 'environment' }),
    service('zhipu', { key: 'stored-for-another-address' }), service('ollama', { key_env: null }),
    service('lmstudio', { key_env: null, model: null }), service('my-own', { own: true }),
  ];
  const names = (given: { name: string }[]) => given.map(each => each.name);

  it('are the one in use and those that are set up, in the order of the list', () => {
    // A key that is stored for another address is not sent, and a service that asks for no key is
    // set up once a model is said for it.
    expect(names(servicesToSwitchTo({ use: 'deepseek', services: all }, 'deepseek'))).toEqual([
      'deepseek', 'openai', 'moonshot', 'ollama', 'my-own',
    ]);
    expect(names(servicesToSwitchTo({ use: 'lmstudio', services: all }, 'lmstudio'))).toEqual([
      'openai', 'moonshot', 'ollama', 'lmstudio', 'my-own',
    ]);
  });

  it('are none where the window has no list', () => {
    expect(servicesToSwitchTo(null, 'deepseek')).toEqual([]);
  });
});

describe('the skills of a task', () => {
  const skill = (name: string, user_invocable = true, model_invocable = true) => ({
    name, description: `What ${name} is for.`, user_invocable, model_invocable,
  });

  it('are read as the service process lists them', () => {
    const listed = { skills: [skill('release', true, false), skill('review'), skill('style', false)] };
    expect(skillsOf(listed)).toEqual(listed.skills);
  });

  it('are none where the answer is no list of skills', () => {
    for (const given of [null, undefined, 'review', 7, [], {}, { skills: 'review' }, { skills: null }, { error: 'no such method' }]) {
      expect(skillsOf(given)).toEqual([]);
    }
  });

  it('hold only what is a skill with a name, and take of each what is of its kind', () => {
    expect(skillsOf({ skills: [null, 'review', 3, {}, { name: '' }, { name: 7 }, { name: 'mine' }] }))
      .toEqual([{ name: 'mine', description: '', user_invocable: true, model_invocable: true }]);
    expect(skillsOf({ skills: [{ name: 'mine', description: 7, user_invocable: 'no', model_invocable: 0 }] }))
      .toEqual([{ name: 'mine', description: '', user_invocable: true, model_invocable: true }]);
    // Only a plain no keeps somebody from loading a skill.
    expect(skillsOf({ skills: [{ name: 'mine', user_invocable: false, model_invocable: false }] }))
      .toEqual([{ name: 'mine', description: '', user_invocable: false, model_invocable: false }]);
  });

  it('are named on the page of a new task, those first that a person can hand over', () => {
    const all = [skill('a', false), skill('b'), skill('c', false), skill('d'), skill('e')];
    expect(skillsToShow(all)).toEqual({ shown: [all[1], all[3], all[4], all[0], all[2]], more: 0 });
    expect(skillsToShow([])).toEqual({ shown: [], more: 0 });
    // What was handed over is left as it was.
    expect(all.map(one => one.name)).toEqual(['a', 'b', 'c', 'd', 'e']);
  });

  it('are named up to a number, and the page says how many more there are', () => {
    expect(SKILLS_SHOWN).toBe(6);
    const many = Array.from({ length: 9 }, (_one, index) => skill(`skill-${index}`, index !== 0));
    const told = skillsToShow(many);
    expect(told.shown.map(one => one.name)).toEqual(['skill-1', 'skill-2', 'skill-3', 'skill-4', 'skill-5', 'skill-6']);
    expect(told.more).toBe(3);
    expect(skillsToShow(many.slice(0, 6))).toEqual({ shown: [...many.slice(1, 6), many[0]], more: 0 });
    expect(skillsToShow(many, 2)).toEqual({ shown: [many[1], many[2]], more: 7 });
  });

  it('are handed over by a command that the field is given, ready for the task', () => {
    expect(skillLine('review')).toBe('/skill review ');
    // The line is a command for the shell that takes commands: it begins with a slash and names the skill whole.
    expect(permissionPresetFromCommand(skillLine('review'))).toBeNull();
    expect(skillLine('house-style').trim().split(' ')).toEqual(['/skill', 'house-style']);
  });

  it('are known by name where one was handed to the agent', () => {
    // As the service process writes it: a sentence, the name on a line of its own, where it lies, and its text.
    const handed = 'The user wants you to go by this skill.\n\nSkill: house-style\nDirectory of the skill: F:\\work\\.columbina\\skills\\house-style\n\nName things as they are.';
    expect(skillNamed(handed)).toBe('house-style');
    expect(skillNamed('Skill: review')).toBe('review');
    expect(skillNamed('Skill:   review  \nmore')).toBe('review');
    // A line that only speaks of a skill names none.
    expect(skillNamed('The Skill: review is good')).toBeNull();
    expect(skillNamed('Skill review')).toBeNull();
    expect(skillNamed('Skill: ')).toBeNull();
    expect(skillNamed('')).toBeNull();
    // The first such line is the name: the text of a skill may hold another.
    expect(skillNamed('Skill: first\n\nSkill: second')).toBe('first');
    expect(en.label.skillGiven('review')).toBe('Skill: review');
    expect(en.label.skillGiven(null)).toBe('A skill');
    expect(zhCN.label.skillGiven('review')).toBe('Skill：review');
    expect(ja.label.skillGiven('review')).toBe('スキル：review');
  });

  it('are said in each language where there are more than the page names', () => {
    expect(en.hint.moreSkills(1)).toBe('And 1 more. /skills lists them all.');
    expect(en.hint.moreSkills(3)).toBe('And 3 more. /skills lists them all.');
    expect(zhCN.hint.moreSkills(3)).toBe('还有 3 个，用 /skills 可以全部列出。');
    expect(ja.hint.moreSkills(3)).toBe('ほかに 3 件あります。/skills ですべて表示できます。');
  });
});

describe('how the task that is open stands', () => {
  const resting = { status: 'idle', cancelling: false, loading: false, greeted: true, connected: true };
  const said = (at: Partial<Omit<typeof resting, 'status'>> & { status?: string | null }) => standingOf(en, { ...resting, ...at });

  it('is at rest where nothing runs and the service is there', () => {
    expect(said({})).toEqual({ words: 'At rest', tone: 'rest' });
  });

  it('is at work while a turn runs, and stopping once the user has asked for that', () => {
    expect(said({ status: 'running' })).toEqual({ words: 'At work', tone: 'live' });
    // It is still at work until the service says otherwise.
    expect(said({ status: 'running', cancelling: true })).toEqual({ words: 'Stopping', tone: 'live' });
  });

  it('is of no use where its agent has stopped for good', () => {
    expect(said({ status: 'stopped' })).toEqual({ words: 'Stopped', tone: 'off' });
    // Whatever else holds: an agent that has stopped is not brought back by a list that is being read.
    expect(said({ status: 'stopped', loading: true })).toEqual({ words: 'Stopped', tone: 'off' });
  });

  it('is starting before the service has answered, and opening once it has', () => {
    expect(said({ status: null, loading: true, greeted: false, connected: false })).toEqual({ words: 'Starting', tone: 'rest' });
    expect(said({ status: null, loading: true, greeted: true })).toEqual({ words: 'Opening', tone: 'rest' });
    expect(said({ status: undefined, loading: true, greeted: true })).toEqual({ words: 'Opening', tone: 'rest' });
  });

  it('is not connected where the service is gone and nothing is under way to bring it back', () => {
    expect(said({ status: 'idle', connected: false })).toEqual({ words: 'Not connected', tone: 'off' });
    expect(said({ status: null, connected: false, greeted: false })).toEqual({ words: 'Not connected', tone: 'off' });
    // A start that is under way is no failure yet.
    expect(said({ status: null, connected: false, loading: true, greeted: false }).tone).toBe('rest');
  });

  it('is said in the language of the page', () => {
    expect(standingOf(zhCN, resting).words).toBe(zhCN.label.status.ready);
    expect(standingOf(ja, { ...resting, status: 'running' }).words).toBe(ja.label.status.working);
  });
});

describe('what is said while the page waits for the service', () => {
  const nothing = { answered: false, folder: null, reading: null };

  it('is that the service is being started in the folder, until it answers', () => {
    expect(waitingWords(en, { ...nothing, folder: 'F:/work' })).toBe('Starting Columbina in F:/work.');
    expect(waitingWords(zhCN, { ...nothing, folder: 'F:/work' })).toBe(zhCN.hint.starting('F:/work'));
  });

  it('is that the task is being opened, once the service has answered or where no folder is named', () => {
    expect(waitingWords(en, { ...nothing, answered: true, folder: 'F:/work' })).toBe('Opening the task.');
    expect(waitingWords(en, nothing)).toBe('Opening the task.');
  });

  it('is how far a long log is read, whatever else holds', () => {
    const reading = { read: 1500, of: 4200 };
    expect(waitingWords(en, { answered: true, folder: 'F:/work', reading })).toBe('Read 1500 of 4200 events.');
    expect(waitingWords(en, { ...nothing, reading: { read: 0, of: 501 } })).toBe('Read 0 of 501 events.');
    expect(waitingWords(zhCN, { ...nothing, reading })).toBe('已读取 1500 / 4200 条。');
    expect(waitingWords(ja, { ...nothing, reading })).toBe('4200 件のうち 1500 件を読み込みました。');
  });

  it('says more of a start after three seconds, as the design has it', () => {
    expect(STILL_STARTING_MS).toBe(3000);
    expect(en.hint.stillStarting).toBe('It is still starting.');
  });

  it('takes a log of more than one page for a long one', () => {
    expect(HISTORY_PAGE).toBe(500);
  });
});

describe('a service that is gone', () => {
  it('has ended if it ever answered, and could not be started if it never did', () => {
    expect(goneWords(en, true)).toBe('The service process has ended.');
    expect(goneWords(en, false)).toBe('The service process could not be started.');
    for (const words of [en, zhCN, ja]) {
      expect(goneWords(words, true)).toBe(words.hint.serviceEnded);
      expect(goneWords(words, false)).toBe(words.hint.serviceNotStarted);
      expect(goneWords(words, true)).not.toBe(goneWords(words, false));
    }
  });
});

describe('a count of tokens', () => {
  it('is as short as the language writes it', () => {
    expect([950, 2670, 12_400, 128_000, 1_048_576].map(count => countOf(count, 'en')))
      .toEqual(['950', '2.7K', '12.4K', '128K', '1M']);
    // Chinese counts in ten thousands, and names them with a character of its own.
    expect([950, 2670, 12_400, 128_000, 1_048_576].map(count => countOf(count, 'zh-CN')))
      .toEqual(['950', '2670', '1.2万', '12.8万', '104.9万']);
  });

  it('stands in a sentence of Chinese with a blank after a digit, and with none after a character', () => {
    const said = (used: number, window: number) => zhCN.hint.contextOf(countOf(used, 'zh-CN'), countOf(window, 'zh-CN'));
    expect(said(2670, 1_048_576)).toBe('最近一次请求用了 2670 个 token，上限是 104.9万。');
    expect(said(12_400, 1_048_576)).toBe('最近一次请求用了 1.2万个 token，上限是 104.9万。');
    expect(zhCN.hint.contextUnknown(countOf(950, 'zh-CN'))).toBe('最近一次请求用了 950 个 token。');
    expect(zhCN.hint.contextUnknown(countOf(12_400, 'zh-CN'))).toBe('最近一次请求用了 1.2万个 token。');
  });

  it('stands in a sentence of Japanese in the same way', () => {
    expect([950, 2670, 12_400, 128_000, 1_048_576].map(count => countOf(count, 'ja')))
      .toEqual(['950', '2670', '1.2万', '12.8万', '104.9万']);
    const said = (used: number, window: number) => ja.hint.contextOf(countOf(used, 'ja'), countOf(window, 'ja'));
    expect(said(2670, 8192)).toBe('直近のリクエストで、8192 トークンのうち 2670 を使いました。');
    expect(said(2670, 1_048_576)).toBe('直近のリクエストで、104.9万トークンのうち 2670 を使いました。');
    expect(said(12_400, 128_000)).toBe('直近のリクエストで、12.8万トークンのうち 1.2万を使いました。');
    expect(ja.hint.contextUnknown(countOf(950, 'ja'))).toBe('直近のリクエストで 950 トークンを使いました。');
    expect(ja.hint.contextUnknown(countOf(12_400, 'ja'))).toBe('直近のリクエストで 1.2万トークンを使いました。');
  });

  it('stands in a sentence of English as it is', () => {
    expect(en.hint.contextOf(countOf(2670, 'en'), countOf(1_048_576, 'en'))).toBe('2.7K of 1M tokens in the last request.');
    expect(en.hint.contextUnknown(countOf(950, 'en'))).toBe('950 tokens in the last request.');
  });
});

describe('what a longer yes covers', () => {
  const asked = (tool: string, target: string | null, standing: string | null) => ({ tool, target, standing });

  it('is nothing where the service offers none', () => {
    expect(scopeOf(en, asked('powershell', 'git push', null))).toBeNull();
  });

  it('is said in the words of the interface for each of the three ways of the service', () => {
    expect(scopeOf(en, asked('powershell', 'git status', 'this command, word for word'))).toBe(en.hint.scope.thisCommand);
    expect(scopeOf(en, asked('fetch', null, 'any call of fetch'))).toBe(en.hint.scope.anyCall('fetch'));
    expect(scopeOf(en, asked('write', 'notes.txt', 'write on notes.txt'))).toBe(en.hint.scope.onTarget('write', 'notes.txt'));
  });

  it('names the tool and what it acts on', () => {
    expect(en.hint.scope.anyCall('fetch')).toContain('fetch');
    expect(en.hint.scope.onTarget('write', 'notes.txt')).toContain('write on notes.txt');
    expect(zhCN.hint.scope.onTarget('write', 'notes.txt')).toContain('notes.txt');
  });

  it('is said in general words for a way that is not known, and never as it came', () => {
    for (const standing of ['every command of this kind', 'any call of another', 'write on other.txt', '']) {
      const said = scopeOf(en, asked('write', 'notes.txt', standing));
      expect(said).toBe(en.hint.scope.other);
      if (standing) expect(said).not.toContain(standing);
    }
    // "tool on target" without a target is no way that the service has.
    expect(scopeOf(en, asked('write', null, 'write on null'))).toBe(en.hint.scope.other);
  });

  it('says how far such a yes reaches: this task, and until the project is closed', () => {
    // The service keeps it for one task, in memory, and its process ends with the project
    // (`Server._granted` in the sources of the service). Words that promised more would be false.
    const said = (words: typeof en) => [
      words.hint.scope.thisCommand, words.hint.scope.anyCall('fetch'),
      words.hint.scope.onTarget('write', 'notes.txt'), words.hint.scope.other,
    ];
    for (const sentence of said(en)) {
      expect(sentence).toContain('in this task');
      expect(sentence).toContain('until the project is closed');
    }
    for (const sentence of said(zhCN)) {
      expect(sentence).toContain('这个任务');
      expect(sentence).toContain('到项目关闭为止');
    }
  });

  it('knows the ways of the service as its sources have them', () => {
    // Should one of these be worded anew there, the interface falls back to general
    // words, and this test says where to look.
    expect(permissions).toContain('return "this command, word for word"');
    expect(permissions).toContain('return f"any call of {tool}" if target is None else f"{tool} on {target}"');
  });
});

describe('the presets of the permissions', () => {
  it('are those that the command of the service takes', () => {
    for (const preset of presets) {
      expect(permissionPresetFromCommand(`/permissions ${preset.id}`)).toBe(preset.id);
    }
    expect(presets.map(preset => preset.id)).toEqual(['read-only', 'workspace-write', 'full-access']);
  });

  it('set what the sources of the service say they set', () => {
    for (const preset of presets) {
      expect(permissions).toContain(`"${preset.id}": ("${preset.mode}", "${preset.policy}"),`);
    }
  });

  it('have a sentence each, and no two the same', () => {
    const said = presets.map(preset => sayPermissions(en, preset.mode, preset.policy));
    expect(new Set(said).size).toBe(presets.length);
    expect(said).not.toContain(en.permissions.unknown);
  });

  it('are found again from what holds', () => {
    for (const preset of presets) expect(presetOf(preset.mode, preset.policy)).toBe(preset.id);
  });

  it('are none where what holds is none of them', () => {
    expect(presetOf('read-only', 'never')).toBeNull();
    expect(presetOf('workspace-write', 'never')).toBeNull();
    expect(presetOf(null, null)).toBeNull();
    expect(presetOf('read-only', null)).toBeNull();
    expect(presetOf('something-new', 'ask')).toBeNull();
  });

  it('take full access for full access whatever the policy is', () => {
    for (const policy of [...approvalPolicies, null]) {
      expect(presetOf('danger-full-access', policy)).toBe('full-access');
      // The sentence of the interface says the same of both.
      expect(sayPermissions(en, 'danger-full-access', policy)).toBe(en.permissions.fullAccess);
    }
  });

  it('cover every mode that the service has', () => {
    expect(presets.map(preset => preset.mode).sort()).toEqual([...sandboxModes].sort());
  });
});

describe('a call of a tool', () => {
  const call = (name: string, args: string, given: Partial<ToolItem> = {}): ToolItem => ({
    id: 'event-1', seq: 1, time: 0, turn: 1, type: 'tool', callId: 'a', name, arguments: args,
    result: null, error: null, beganAt: 0, durationMs: null, trimmed: false, interrupted: false, approval: null,
    ...given,
  });

  it('says how long it ran once it is through, from a second on', () => {
    expect(TIME_WORTH_SAYING_MS).toBe(1000);
    const ran = (durationMs: number) => callSeconds(call('bash', '{}', { result: 'ok', durationMs }), false, 999_999);
    expect(ran(0)).toBeNull();
    expect(ran(999)).toBeNull();
    expect(ran(1000)).toBe(1);
    // To the part of a second that it took. The catalogue rounds it for the eye.
    expect(ran(1234)).toBe(1.234);
    expect(ran(30_412)).toBe(30.412);
    // What the clock says does not count for a call that is through, running or not.
    expect(callSeconds(call('bash', '{}', { result: 'ok', durationMs: 2000, beganAt: 5000 }), true, 60_000)).toBe(2);
  });

  it('says how long it has run so far while it runs, in whole seconds and from a second on', () => {
    const runs = call('bash', '{}', { beganAt: 10_000 });
    expect(callSeconds(runs, true, 10_000)).toBeNull();
    expect(callSeconds(runs, true, 10_999)).toBeNull();
    expect(callSeconds(runs, true, 11_000)).toBe(1);
    expect(callSeconds(runs, true, 11_999)).toBe(1);
    expect(callSeconds(runs, true, 12_000)).toBe(2);
    expect(callSeconds(runs, true, 100_500)).toBe(90);
    // A clock that is behind the log says nothing rather than a time before the beginning.
    expect(callSeconds(runs, true, 4000)).toBeNull();
  });

  it('says no time for a call that neither runs nor is through', () => {
    // It waits for an answer, or its turn was cut short: it began, and has no time to tell of.
    const waits = call('bash', '{}', { beganAt: 10_000, approval: { outcome: null, policy: 'ask' } });
    expect(callSeconds(waits, false, 70_000)).toBeNull();
    expect(callSeconds(call('bash', '{}', { beganAt: 10_000, interrupted: true }), false, 70_000)).toBeNull();
  });

  it('names the kind of subagent that a task is handed to', () => {
    expect(subagentKind('subagent', { description: 'Read the change', prompt: '...', type: 'reviewer' })).toBe('reviewer');
    expect(subagentKind('subagent', { type: '  reviewer ' })).toBe('reviewer');
    // No kind is named: the task goes to a subagent like the agent itself.
    expect(subagentKind('subagent', { description: 'Read the change', prompt: '...' })).toBeNull();
    for (const kind of [null, '', '   ', 7, ['reviewer'], { name: 'reviewer' }]) {
      expect(subagentKind('subagent', { type: kind })).toBeNull();
    }
    expect(subagentKind('subagent', null)).toBeNull();
    // Another tool may have an argument of that name. It hands nothing over.
    expect(subagentKind('read', { type: 'reviewer' })).toBeNull();
    expect(subagentKind('mcp__files__open', { type: 'text' })).toBeNull();
  });

  it('has its arguments read as an object, and as nothing where they are none', () => {
    expect(argumentsOf(call('read', '{"path":"a.txt"}'))).toEqual({ path: 'a.txt' });
    expect(argumentsOf(call('read', '{"path":"a.t'))).toBeNull();
    expect(argumentsOf(call('read', '["a.txt"]'))).toBeNull();
    expect(argumentsOf(call('read', 'null'))).toBeNull();
    expect(argumentsOf(call('read', '"a.txt"'))).toBeNull();
    expect(argumentsOf(call('read', ''))).toBeNull();
  });

  it.each([
    ['read', 'read'], ['write', 'write'], ['edit', 'edit'], ['glob', 'list'], ['grep', 'search'],
    ['bash', 'run'], ['powershell', 'run'], ['todo_write', 'todo'], ['skill', 'skill'],
    ['subagent', 'subagent'], ['mcp__files__fetch', 'other'], ['Read', 'other'], ['', 'other'],
    ['github_repos', 'githubRepos'], ['github_read', 'githubRead'], ['github_checks', 'githubChecks'],
    ['github_clone', 'githubClone'], ['github_push', 'githubPush'], ['github_open_pull_request', 'githubPullRequest'],
    ['github_comment', 'githubComment'], ['github_merge', 'other'],
  ] as const)('of %s is of the kind %s', (name, kind) => {
    expect(toolKind(name)).toBe(kind);
  });

  it('has a word for what it does, and for a tool that is not known the name of the tool', () => {
    expect(verbOf(en, 'grep')).toBe('Search');
    expect(verbOf(en, 'powershell')).toBe('Run');
    expect(verbOf(zhCN, 'edit')).toBe('修改');
    expect(verbOf(en, 'mcp__files__fetch')).toBe('Call mcp__files__fetch');
  });

  it('says what a tool of GitHub does, and not its name', () => {
    expect(verbOf(en, 'github_repos')).toBe('List the repositories on GitHub');
    expect(verbOf(en, 'github_read')).toBe('Read on GitHub');
    expect(verbOf(en, 'github_checks')).toBe('See the checks of');
    expect(verbOf(en, 'github_clone')).toBe('Clone');
    expect(verbOf(en, 'github_push')).toBe('Push');
    expect(verbOf(en, 'github_open_pull_request')).toBe('Open a pull request');
    expect(verbOf(en, 'github_comment')).toBe('Comment on');
    expect(verbOf(zhCN, 'github_open_pull_request')).toBe('开 PR');
  });

  it('acts on GitHub on what the tool names there', () => {
    const ref = { ref: 'octocat/hello#12', path: 'x', page: 2 };
    expect(objectOf(ref, 'github_read')).toBe('octocat/hello#12');
    expect(objectOf(ref, 'github_checks')).toBe('octocat/hello#12');
    expect(objectOf({ ref: 'octocat/hello#12', body: 'Looks good.' }, 'github_comment')).toBe('octocat/hello#12');
    expect(objectOf({ repo: 'octocat/hello', path: 'hello' }, 'github_clone')).toBe('octocat/hello');
    // A push names its branch, and the folder of the repository where it names no branch.
    expect(objectOf({ path: 'hello', branch: 'fix-parser' }, 'github_push')).toBe('fix-parser');
    expect(objectOf({ path: 'hello' }, 'github_push')).toBe('hello');
    expect(objectOf({ repo: 'octocat/hello', head: 'fix-parser', title: 'Fix the parser', body: '' }, 'github_open_pull_request'))
      .toBe('Fix the parser');
    expect(objectOf({}, 'github_repos')).toBe('');
    // A tool of another name goes by the arguments that say what on, whatever it is called.
    expect(objectOf({ ref: 'octocat/hello#12', path: 'x' }, 'toString')).toBe('x');
  });

  it('says in a sentence what it wants to do, on the card that asks whether it may', () => {
    expect(consentOf(en, 'bash')).toBe('Columbina wants to run this command.');
    expect(consentOf(en, 'edit')).toBe('Columbina wants to change this file.');
    expect(consentOf(en, 'github_clone')).toBe('Columbina wants to clone a repository from GitHub.');
    expect(consentOf(en, 'github_push')).toBe('Columbina wants to push a branch to GitHub.');
    expect(consentOf(en, 'github_open_pull_request')).toBe('Columbina wants to open a pull request on GitHub.');
    expect(consentOf(en, 'github_comment')).toBe('Columbina wants to write a comment on GitHub.');
    expect(consentOf(en, 'github_read')).toBe('Columbina wants to use github_read.');
    expect(consentOf(zhCN, 'github_comment')).toBe('Columbina 想在 GitHub 上发一条评论。');
  });

  it('acts on the first of the arguments that say what on', () => {
    expect(objectOf({ command: 'git status', path: 'x' })).toBe('git status');
    expect(objectOf({ path: 'src/a.py', pattern: '*.py' })).toBe('src/a.py');
    expect(objectOf({ pattern: 'TODO', description: 'x' })).toBe('TODO');
    expect(objectOf({ description: 'look around', name: 'x' })).toBe('look around');
    expect(objectOf({ name: 'review' })).toBe('review');
  });

  it('acts on nothing that can be named where no such argument is text', () => {
    expect(objectOf(null)).toBe('');
    expect(objectOf({})).toBe('');
    expect(objectOf({ path: 3, command: ['git'] })).toBe('');
    expect(objectOf({ url: 'https://example.com' })).toBe('');
  });

  it('skips an argument that is blank', () => {
    expect(objectOf({ command: '   ', path: 'a.txt' })).toBe('a.txt');
    expect(objectOf({ command: '' })).toBe('');
  });
});

describe('the last lines of a text', () => {
  it('are all of it where it is short', () => {
    expect(tail('one\ntwo', 2)).toEqual({ shown: 'one\ntwo', cut: 0 });
    expect(tail('', 2)).toEqual({ shown: '', cut: 0 });
  });

  it('leave out what comes before them, and say how much', () => {
    expect(tail('one\ntwo\nthree\nfour', 2)).toEqual({ shown: 'three\nfour', cut: 2 });
  });

  it('do not count the end of the last line as a line', () => {
    expect(tail('one\ntwo\n', 2)).toEqual({ shown: 'one\ntwo', cut: 0 });
    expect(tail('one\ntwo\nthree\n', 2)).toEqual({ shown: 'two\nthree', cut: 1 });
    // An empty line before the end is a line.
    expect(tail('one\n\n', 2)).toEqual({ shown: 'one\n', cut: 0 });
  });

  it('are all the lines where all are asked for', () => {
    const long = Array.from({ length: 300 }, (_line, index) => `line ${index}`).join('\n');
    expect(tail(long, 80)).toEqual({ shown: long.split('\n').slice(220).join('\n'), cut: 220 });
    expect(tail(long, null)).toEqual({ shown: long, cut: 0 });
    // The end of the last line is no line then either.
    expect(tail(`${long}\n`, null)).toEqual({ shown: long, cut: 0 });
    expect(tail('', null)).toEqual({ shown: '', cut: 0 });
  });

  it('say with what is left out how many lines there are in all', () => {
    // The button that shows everything names that number.
    const cut = tail('a\nb\nc\nd\ne', 2);
    expect(cut.cut + 2).toBe(5);
  });
});

describe('several texts as one', () => {
  it('stand on lines of their own, in their order', () => {
    expect(joined(['first', 'second', 'third'])).toBe('first\nsecond\nthird');
    expect(joined(['only'])).toBe('only');
  });

  it('leave out what has nothing in it', () => {
    expect(joined(['', 'first', '  ', '\n', 'second', ''])).toBe('first\nsecond');
    expect(joined(['', ' '])).toBe('');
    expect(joined([])).toBe('');
  });

  it('keep each text as it was written', () => {
    expect(joined(['  indented', 'two\nlines '])).toBe('  indented\ntwo\nlines ');
  });
});

describe('what the agent is given when a turn is tried again', () => {
  const at = (type: string, data: Record<string, unknown>) => ({ type, data });
  const said = (text: string, source = 'user') => at('user/message', {
    message: { role: 'user', content: [{ type: 'text', text }] }, source,
  });
  const failed = () => at('assistant/attempt', { failure: { code: 'TRANSPORT', message: 'no route' } });
  const turnOf = (...events: ReturnType<typeof at>[]): Turn => {
    const all = [
      at('turn/start', { turn: 1 }), ...events,
      at('turn/end', { turn: 1, reason: 'error', detail: 'TRANSPORT: no route' }),
    ];
    const entries = groupTurns(projectEvents(all.map((event, index) => ({ ...event, seq: index, time: index * 100 }))));
    return entries.find((entry): entry is Turn => entry.kind === 'turn')!;
  };
  const goOn = en.prompt.goOn;

  it('is the task of the turn where nothing of it was done yet', () => {
    expect(retryText(turnOf(said('Fix the build.'), failed()), goOn)).toBe('Fix the build.');
  });

  it('is the task as it was written, also where it looks like a command', () => {
    // Whoever sends it has to send it as words for the agent. See `useWorkspace.prompt`.
    expect(retryText(turnOf(said('/permissions full-access'), failed()), goOn)).toBe('/permissions full-access');
  });

  it('is a word to go on where the turn had begun its work', () => {
    const call = at('tool/call', { call_id: 'a', name: 'read', arguments: '{"path":"a.txt"}' });
    const result = at('tool/result', {
      message: { role: 'tool', call_id: 'a', content: [{ type: 'text', text: 'ok' }] }, error: null,
    });
    expect(retryText(turnOf(said('Fix the build.'), call, result, failed()), goOn)).toBe(goOn);
    const wrote = at('assistant/message', {
      message: { role: 'assistant', content: [{ type: 'text', text: 'Looking.' }] }, finish_reason: 'stop',
    });
    expect(retryText(turnOf(said('Fix the build.'), wrote, failed()), goOn)).toBe(goOn);
  });

  it('is a word to go on where no person opened the turn', () => {
    expect(retryText(turnOf(said('A note of a hook.', 'hook/SessionStart'), failed()), goOn)).toBe(goOn);
    expect(retryText(turnOf(failed()), goOn)).toBe(goOn);
  });
});

describe('an arrow key among things in a row', () => {
  const row = ['changes', 'details', 'more'] as const;

  it('leads to the next one and to the one before', () => {
    expect(stepped(row, 'changes', 'ArrowRight')).toBe('details');
    expect(stepped(row, 'details', 'ArrowLeft')).toBe('changes');
    expect(stepped(row, 'changes', 'ArrowDown')).toBe('details');
    expect(stepped(row, 'details', 'ArrowUp')).toBe('changes');
  });

  it('goes around the ends', () => {
    expect(stepped(row, 'more', 'ArrowRight')).toBe('changes');
    expect(stepped(row, 'changes', 'ArrowLeft')).toBe('more');
  });

  it('leads to the first and the last with Home and End', () => {
    expect(stepped(row, 'details', 'Home')).toBe('changes');
    expect(stepped(row, 'details', 'End')).toBe('more');
  });

  it('leads nowhere for another key, or from something that is not in the row', () => {
    for (const key of ['Enter', ' ', 'Tab', 'a', 'PageDown']) expect(stepped(row, 'details', key)).toBeNull();
    expect(stepped(row, 'elsewhere' as typeof row[number], 'ArrowRight')).toBeNull();
    expect(stepped([] as string[], 'x', 'Home')).toBeNull();
  });

  it('stays where it is in a row of one', () => {
    expect(stepped(['only'], 'only', 'ArrowRight')).toBe('only');
    expect(stepped(['only'], 'only', 'ArrowLeft')).toBe('only');
  });
});
