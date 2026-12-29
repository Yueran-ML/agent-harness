import { readFileSync, readdirSync } from 'node:fs';
import { expect, it } from 'vitest';
import {
  JA_BUILTIN_WORKFLOWS, JA_COMMAND_SUMMARIES, ZH_BUILTIN_WORKFLOWS, ZH_COMMAND_SUMMARIES, localizeApprovalReason,
} from '../src/messages/serviceText';

it('translates command summaries registered by the desktop service and its command modules', () => {
  const commands = '../src/clavilux/commands';
  const files = readdirSync(commands).filter(name => name.endsWith('.py')).map(name => commands + '/' + name);
  files.push('../src/clavilux/apps/serve/__init__.py');
  const messages = files.flatMap(path => [...readFileSync(path, 'utf8')
    .matchAll(/\bCommand\(\s*[\w.]+,\s*"([^"\n]+)"/g)].map(match => match[1]));
  expect(messages).toContain('Show the model, or name another.');
  expect(messages).toContain('Show how hard the model thinks, or choose a level.');
  for (const catalogue of [JA_COMMAND_SUMMARIES, ZH_COMMAND_SUMMARIES]) {
    for (const message of messages) expect(catalogue[message], message).toBeTruthy();
  }
  expect(Object.keys(JA_COMMAND_SUMMARIES).sort()).toEqual(Object.keys(ZH_COMMAND_SUMMARIES).sort());
  expect(Object.keys(JA_BUILTIN_WORKFLOWS).sort()).toEqual(Object.keys(ZH_BUILTIN_WORKFLOWS).sort());
});

it('keeps the approval rule name in either translation', () => {
  const reason = 'The rule example wants somebody to be asked first.';
  for (const language of ['zh', 'ja'] as const) {
    const translated = localizeApprovalReason(reason, language);
    expect(translated).not.toBe(reason);
    expect(translated).toContain('example');
    expect(localizeApprovalReason('Unknown provider message', language)).toBe('Unknown provider message');
  }
});
