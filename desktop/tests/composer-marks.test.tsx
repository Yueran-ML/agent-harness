// @vitest-environment jsdom
import { useState } from 'react';
import { cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Composer } from '../src/app/Composer';
import { Words } from '../src/app/locale';
import { marksOf, taskText } from '../src/app/workflows/marks';
import { messagesFor } from '../src/i18n';
import type { Hello, InboxEntry } from '../src/protocol';
import { projectEvents } from '../src/state';
import type { Workspace } from '../src/useWorkspace';
import { likeABrowser, modelsWith, statusOf, workspaceWith } from './mounted';

beforeEach(likeABrowser);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  for (const left of document.querySelectorAll('dialog, textarea')) left.remove();
});

/** What the service reads in a text, as the words that it reads: in the order in which they stand. */
const read = (text: string) => marksOf(text).map(mark => mark.text);

// The examples of tests/workflows/test_directives.py, each with the words that the service reads
// in it. Where the Python test expects a number or a cap, they are marked; where it expects none,
// nothing is.
const tokenExamples: [string, string[]][] = [
  ['+500k', ['+500k']],
  ['+2m tokens', ['+2m tokens']],
  ['+1.5M', ['+1.5M']],
  ['+50万', ['+50万']],
  ['+3千', ['+3千']],
  ['+5千万', ['+5千万']],
  ['+500 tokens', ['+500 tokens']],
  ['+2百万', ['+2百万']],
  ['+1亿', ['+1亿']],
  ['花+500k做', ['+500k']],
  ['+1.999 token', ['+1.999 token']],
  ['+0.001k', ['+0.001k']],
  ['+1k +2k', ['+1k', '+2k']],
  ['+0 tokens', ['+0 tokens']],
  ['+5', []],
  ['a+500k', []],
  ['+500kb', []],
  ['x.+500k', []],
  ['++500k', []],
  ['_+2k', []],
  ['+5ktokens_more', []],
  ['+1.5mores', []],
  ['+123456789012345678901234567890.999 tokens', ['+123456789012345678901234567890.999 tokens']],
  ['', []],
];
const moneyExamples: [string, string[]][] = [
  ['+¥30', ['+¥30']],
  ['+￥30', ['+￥30']],
  ['+30元', ['+30元']],
  ['+30 CNY', ['+30 CNY']],
  ['+$5', ['+$5']],
  ['+5 USD', ['+5 USD']],
  ['+5美元', ['+5美元']],
  ['+US$2.50', ['+US$2.50']],
  ['+€2', ['+€2']],
  ['+2 eur', ['+2 eur']],
  ['+4 rMb', ['+4 rMb']],
  ['+€2 +$3 +¥4 +$5 +€6', ['+€2', '+$3', '+¥4', '+$5', '+€6']],
  ['a+$5 ++5USD +5usd_extra', []],
];
const keywordExamples: [string, string[]][] = [
  ['ultracode', ['ultracode']],
  ['能不能加ultracode的功能', ['ultracode']],
  ['用ULTRACODE做', ['ULTRACODE']],
  ['.ultracode.', ['ultracode']],
  ['ultracodes', []],
  ['my_ultracode', []],
  ['ultracode1', []],
  ['xultracode', []],
  ['ordinary', []],
];
// Where Python's `re` reads text otherwise than JavaScript's would: what `re` of Python 3.11.9 found
// in these, recorded 2026-12-04 from the patterns of directives.py.
const unicodeExamples: [string, string[]][] = [
  // With IGNORECASE, the Kelvin sign, the long s, İ and ı stand in [A-Za-z].
  ['\u212Aultracode', []],
  ['\u017Fultracode', []],
  ['\u0130ultracode', []],
  ['\u0131ultracode', []],
  ['ultracode\u212A', []],
  ['\u212A+5k', []],
  ['+5k\u0131', []],
  // Other letters and digits are no boundary.
  ['\u00E9ultracode', ['ultracode']],
  ['\u0663ultracode', ['ultracode']],
  // And they fold into k and s.
  ['+5\u212A', ['+5\u212A']],
  ['+5 to\u212Aen\u017F', ['+5 to\u212Aen\u017F']],
  ['+U\u017F$5', ['+U\u017F$5']],
  // \d is any decimal digit.
  ['+\uFF15\uFF10\uFF10k', ['+\uFF15\uFF10\uFF10k']],
  ['+1.\uFF15m', ['+1.\uFF15m']],
  // \s is the white space of str.isspace, which holds U+0085 and U+3000 and not U+FEFF or U+200B.
  ['+5\u3000tokens', ['+5\u3000tokens']],
  ['+5\u0085k', ['+5\u0085k']],
  ['+5\uFEFFtokens', []],
  ['+5\u200Bk', []],
  // The boundary after a directive is ASCII too.
  ['+5 RMB元', ['+5 RMB']],
];

describe('the keyword and the directives, as the service reads them', () => {
  it.each(tokenExamples)('reads the target of tokens in %j as %j', (text, words) => {
    expect(read(text)).toEqual(words);
    for (const mark of marksOf(text)) expect(mark.kind).toBe('budget');
  });

  it.each(moneyExamples)('reads the cap of spending in %j as %j', (text, words) => {
    expect(read(text)).toEqual(words);
    for (const mark of marksOf(text)) expect(mark.kind).toBe('budget');
  });

  it.each(keywordExamples)('reads the keyword in %j as %j, beside Chinese too', (text, words) => {
    expect(read(text)).toEqual(words);
    for (const mark of marksOf(text)) expect(mark.kind).toBe('ultracode');
  });

  it.each(unicodeExamples)('reads %j as Python reads it: %j', (text, words) => {
    expect(read(text)).toEqual(words);
  });

  it('gives each mark its kind and its place, in the order in which they stand', () => {
    expect(marksOf('用ultracode做 +500k +$3 ultracode')).toEqual([
      { kind: 'ultracode', at: 1, text: 'ultracode' },
      { kind: 'budget', at: 12, text: '+500k' },
      { kind: 'budget', at: 18, text: '+$3' },
      { kind: 'ultracode', at: 22, text: 'ultracode' },
    ]);
  });

  it('reads the same text twice alike, holding nothing from the reading before', () => {
    expect(read('ultracode +1k')).toEqual(['ultracode', '+1k']);
    expect(read('ultracode +1k')).toEqual(['ultracode', '+1k']);
  });

  it('reads a message with its blocks of text a line apart, as the service joins them', () => {
    expect(taskText([{ type: 'text', text: 'ultra' }, { type: 'text', text: 'code +1k' }])).toBe('ultra\ncode +1k');
    expect(read(taskText([{ type: 'text', text: 'ultra' }, { type: 'text', text: 'code +1k' }]))).toEqual(['+1k']);
    expect(taskText([{ type: 'image' }, { type: 'text', text: 'ultracode' }, { type: 'text' }])).toBe('ultracode\n');
  });
});

const offering: Hello = { protocol: 1, server: { name: 'columbina', version: '0.1.0' }, cwd: 'F:\\work', commands: [], features: ['workflows'] };
const atWork = statusOf({ status: 'running' });
const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found, ...more] = marked(name);
  if (!found || more.length > 0) throw new Error(`There is not exactly one "${name}" on the page.`);
  return found;
};

/** The field with what is written in it kept by whoever shows it, as the page does, in a language. */
function Held({ workspace, language = 'en' }: { workspace: Workspace; language?: string }) {
  const [draft, setDraft] = useState('');
  const [field] = useState(() => ({ current: null as HTMLTextAreaElement | null }));
  return <Words.Provider value={messagesFor(language)}><Composer
    workspace={workspace} draft={draft} onDraft={setDraft} onSend={vi.fn(async () => true)} field={field}
    returned={false} declined={false} commandsAsked={0}
    models={modelsWith()} onChooseModel={vi.fn()} onModelSettings={vi.fn()}
    attachments={[]} refused={[]} onRemoveAttachment={vi.fn()}
  /></Words.Provider>;
}
const write = (text: string) => { fireEvent.change(one('composer'), { target: { value: text } }); };
/** The marks inside an element, each as its words, its kind and its title. */
const marksIn = (where: ParentNode) => [...where.querySelectorAll<HTMLElement>('[data-test="composer-mark"]')]
  .map(mark => [mark.querySelector('.attachment-name')?.textContent, mark.dataset.kind, mark.title]);

describe('the marks in the field', () => {
  it.each(['en', 'zh', 'ja'])('marks the keyword beside Chinese and the budget in what is typed, titled in %s', language => {
    const labels = messagesFor(language).label.workflows;
    const ultracode = labels['Ultracode for this task'];
    const budget = labels['Budget of this task'];
    if (language !== 'en') {
      expect(ultracode).not.toBe(messagesFor('en').label.workflows['Ultracode for this task']);
      expect(budget).not.toBe(messagesFor('en').label.workflows['Budget of this task']);
    }
    render(<Held workspace={workspaceWith({ hello: offering })} language={language} />);
    expect(marked('composer-marks')).toEqual([]);
    write('用ultracode做，花+500k和+$3');
    expect(marksIn(one('composer-marks'))).toEqual([
      ['ultracode', 'ultracode', ultracode], ['+500k', 'budget', budget], ['+$3', 'budget', budget],
    ]);
    // Whoever cannot see the title hears it.
    expect(one('composer-marks').querySelector('.sr-only')?.textContent).toBe(ultracode);
    // What no longer reads as a choice is no longer marked.
    write('ultracodes, my_ultracode, +500kb');
    expect(marked('composer-marks')).toEqual([]);
    write('ULTRACODE');
    expect(marksIn(one('composer-marks'))).toEqual([['ULTRACODE', 'ultracode', ultracode]]);
  });

  it('marks nothing where the service offers no workflows', () => {
    render(<Held workspace={workspaceWith()} />);
    write('ultracode +500k +$3');
    expect(marked('composer-marks')).toEqual([]);
  });

  it('marks nothing while a turn runs, where what is written steers that turn and begins no task', () => {
    render(<Held workspace={workspaceWith({ hello: offering, status: atWork })} />);
    write('ultracode +500k');
    expect(marked('composer-marks')).toEqual([]);
  });

  it('marks nothing in a command, which is no message', () => {
    render(<Held workspace={workspaceWith({ hello: offering })} />);
    write('/effort ultracode');
    expect(marked('composer-marks')).toEqual([]);
    write('  /model +500k');
    expect(marked('composer-marks')).toEqual([]);
  });
});

describe('the marks of what waits', () => {
  const entry = (source: string, ...texts: string[]): InboxEntry =>
    ({ source, message: { role: 'user', content: texts.map(text => ({ type: 'text', text })) } });
  const waiting = (hello: Hello | null) => workspaceWith({
    hello, status: atWork,
    projection: {
      ...projectEvents([], false),
      queues: {
        'next-turn': [entry('user', '然后用ultracode重写 +2m tokens'), entry('plugin', 'ultracode'), entry('user', 'ultra', 'code +1k')],
        'next-step': [entry('steer', 'ultracode now, +$5')],
      },
    },
  });

  it.each(['en', 'zh', 'ja'])('marks each task that waits for its turn, and not what steers the turn that runs, in %s', language => {
    const labels = messagesFor(language).label.workflows;
    render(<Held workspace={waiting(offering)} language={language} />);
    const rows = [...one('queue').querySelectorAll('li')];
    expect(rows.map(row => row.querySelector('.queue-text')?.textContent))
      .toEqual(['然后用ultracode重写 +2m tokens', 'ultracode +1k', 'ultracode now, +$5']);
    expect(marksIn(rows[0])).toEqual([
      ['ultracode', 'ultracode', labels['Ultracode for this task']], ['+2m tokens', 'budget', labels['Budget of this task']],
    ]);
    // Its blocks are read a line apart, as the service reads them: "ultra" and "code" make no keyword.
    expect(marksIn(rows[1])).toEqual([['+1k', 'budget', labels['Budget of this task']]]);
    expect(marksIn(rows[2])).toEqual([]);
    expect(marked('queue-marks')).toHaveLength(2);
    // The field marks nothing while the turn runs.
    write('ultracode');
    expect(marked('composer-marks')).toEqual([]);
  });

  it('marks nothing that waits where the service offers no workflows', () => {
    render(<Held workspace={waiting(null)} />);
    expect(one('queue').querySelectorAll('li')).toHaveLength(3);
    expect(marked('queue-marks')).toEqual([]);
    expect(marked('composer-mark')).toEqual([]);
  });
});
