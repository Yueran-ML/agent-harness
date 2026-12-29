/**
 * The smart bins of the media pool as the page edits them (spec of the video AI round, §3.4 and §13.3; PROTOCOL.md, "Smart bins,
 * sound classes and beats"): a smart bin is a name, Match All or Match Any, and 1 to 32 rules of a field, a test and a value, which
 * the engine works out (`smart_bins.members`). The editor offers each field the tests that read it as it is: a text (the name, the
 * slate, the people, the subcategories of sound, the transcript, the codec) is, is not, contains, does not contain or starts with
 * the value; a number (the frame rate in frames a second, the duration in seconds, the width and the height in pixels) is, is not,
 * is greater or less than the value; a kind of media and a category of sound are or are not one of theirs.
 */
import type { Op } from '../engine';
import type { Rule, RuleField, RuleTest, SmartBin } from '../videoAiModel';
import { SOUND_CATEGORIES } from './sound';

/** The most characters of the name of a smart bin, the most rules of one, and the most characters of the value of a rule. */
export const LONGEST_BIN_NAME = 100;
export const MOST_RULES = 32;
export const LONGEST_VALUE = 200;

/** The fields that a rule may read, in the order that the editor offers them. */
export const RULE_FIELDS: readonly RuleField[] = [
  'name', 'camera', 'angle', 'scene', 'shot', 'take', 'people', 'sound_category', 'sound_label', 'transcript', 'codec', 'rate',
  'duration', 'width', 'height', 'kind',
];

/** How a field is read: as text, as a number, or as one of a few values. */
export type FieldKind = 'text' | 'number' | 'choice';

/** How each field is read. */
export const FIELD_KINDS: Readonly<Record<RuleField, FieldKind>> = {
  name: 'text', camera: 'text', angle: 'text', scene: 'text', shot: 'text', take: 'text', people: 'text', sound_category: 'choice',
  sound_label: 'text', transcript: 'text', codec: 'text', rate: 'number', duration: 'number', width: 'number', height: 'number',
  kind: 'choice',
};

/** The tests that the editor offers a field of each kind, the first the one that a new rule of it takes. */
export const TESTS_OF: Readonly<Record<FieldKind, readonly RuleTest[]>> = {
  text: ['contains', 'is', 'is_not', 'excludes', 'starts_with'],
  number: ['above', 'below', 'is', 'is_not'],
  choice: ['is', 'is_not'],
};

/** The kinds of media that a rule of `kind` takes, as the engine reads them. */
export const MEDIA_KIND_VALUES = ['video', 'audio', 'still'] as const;

/** The values that a field of a few values takes, in the order offered; none for a field of text or of a number. */
export function choicesOf(field: RuleField): readonly string[] | null {
  if (field === 'kind') return MEDIA_KIND_VALUES;
  return field === 'sound_category' ? SOUND_CATEGORIES : null;
}

/** The tests that the editor offers a field. */
export function testsOf(field: RuleField): readonly RuleTest[] {
  return TESTS_OF[FIELD_KINDS[field]];
}

/** A new rule of a field: its first test, and the first of its values where it has a few, else nothing. */
export function newRule(field: RuleField = 'name'): Rule {
  return { field, test: testsOf(field)[0], value: choicesOf(field)?.[0] ?? '' };
}

/** A rule given another field: its test and its value kept where the field takes them, else those of a new rule of the field. */
export function withField(rule: Rule, field: RuleField): Rule {
  if (field === rule.field) return rule;
  const fresh = newRule(field);
  const choices = choicesOf(field);
  const test = testsOf(field).includes(rule.test) ? rule.test : fresh.test;
  const keeps = choices === null ? FIELD_KINDS[field] === FIELD_KINDS[rule.field] : choices.includes(rule.value);
  return { field, test, value: keeps ? rule.value : fresh.value };
}

/** A rule given another test, where its field takes it. */
export function withTest(rule: Rule, test: RuleTest): Rule {
  return testsOf(rule.field).includes(test) ? { ...rule, test } : rule;
}

/** A rule given another value: no longer than a value may be. */
export function withValue(rule: Rule, value: string): Rule {
  return { ...rule, value: [...value].slice(0, LONGEST_VALUE).join('') };
}

/** A smart bin as the editor holds it: its name as typed, Match All or Match Any, and its rules. */
export interface BinDraft { name: string; all: boolean; rules: Rule[] }

/** A smart bin as the editor first holds it: the one edited, or a new one of a name and one rule of the clip's name. */
export function draftOf(bin: SmartBin | null, name: string): BinDraft {
  if (bin === null) return { name, all: true, rules: [newRule()] };
  return { name: bin.name, all: bin.all !== false, rules: bin.rules.map(rule => ({ ...rule })) };
}

/** Why the editor cannot save a smart bin: no name or no rule, or a rule of a number whose value is none. */
export type DraftProblem = 'name' | 'number' | 'text' | null;

/** Whether the value of a rule is a number, as the engine reads one (`smart_bin::matches`): its blanks at the ends left out. */
export function isNumber(value: string): boolean {
  const trimmed = value.trim();
  return trimmed !== '' && Number.isFinite(Number(trimmed));
}

/** What keeps the editor from saving a smart bin, or null. */
export function draftProblem(draft: BinDraft): DraftProblem {
  const name = draft.name.trim();
  if (name === '' || [...name].length > LONGEST_BIN_NAME || draft.rules.length === 0 || draft.rules.length > MOST_RULES) return 'name';
  if (draft.rules.some(rule => FIELD_KINDS[rule.field] === 'text' && !rule.value.trim())) return 'text';
  return draft.rules.some(rule => FIELD_KINDS[rule.field] === 'number' && !isNumber(rule.value)) ? 'number' : null;
}

/** The rules of a draft as they are saved: each value without the blanks at its ends. */
function savedRules(draft: BinDraft): Rule[] {
  return draft.rules.map(rule => ({ field: rule.field, test: rule.test, value: rule.value.trim() }));
}

/** The operation that adds the smart bin of a draft at the end of the project's (the engine gives it its id, `f` and a number). */
export function addBinOp(draft: BinDraft): Op {
  const bin: SmartBin = { id: '', name: draft.name.trim(), rules: savedRules(draft), ...(draft.all ? {} : { all: false }) };
  return { op: 'add_smart_bin', bin };
}

/** Whether two lists of rules are the same, rule by rule. */
function sameRules(one: readonly Rule[], other: readonly Rule[]): boolean {
  return one.length === other.length && one.every((rule, at) => rule.field === other[at].field && rule.test === other[at].test
    && rule.value === other[at].value);
}

/** The operation that sets a smart bin as a draft has it, with only what changed; none where nothing did. */
export function setBinOps(bin: SmartBin, draft: BinDraft): Op[] {
  const name = draft.name.trim();
  const rules = savedRules(draft);
  const all = bin.all !== false;
  const changed = {
    ...(name === bin.name ? {} : { name }),
    ...(draft.all === all ? {} : { all: draft.all }),
    ...(sameRules(rules, bin.rules) ? {} : { rules }),
  };
  return Object.keys(changed).length === 0 ? [] : [{ op: 'set_smart_bin', id: bin.id, ...changed }];
}

/** The name of a new smart bin: the first of `Smart Bin {n}` (the words of the page) that no smart bin of the project has. */
export function newBinName(bins: readonly SmartBin[], pattern: string): string {
  const taken = new Set(bins.map(bin => bin.name));
  for (let count = 1; ; count += 1) {
    const name = pattern.replace('{n}', String(count));
    if (!taken.has(name)) return name;
  }
}
