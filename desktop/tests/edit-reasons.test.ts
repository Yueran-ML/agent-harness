import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';

it('gives every model operation refusal a localized sentence', () => {
  const source = readFileSync(new URL('../../engine/crates/model/src/ops.rs', import.meta.url), 'utf8');
  const fields = /enum Fields \{([\s\S]*?)\r?\n\}/.exec(source)?.[1] ?? '';
  const reasons = [...fields.matchAll(/^    ([A-Z]\w*)(?:,| \{)/gm)].map(([, variant]) =>
    variant!.replace(/([A-Z])/g, '_$1').slice(1).toLowerCase());
  expect(reasons).toContain('channel_count');
  for (const words of [en, ja, zhCN])
    for (const reason of reasons) expect(words.hint.studio.edit).toHaveProperty(reason, expect.any(String));
});
