/**
 * The editor of a smart bin (spec of the video AI round, §3.4 and §17.6; Reference Manual 20, p. 413: "Audio Category and
 * Subcategory are available as Smart Bin filters"): its name, Match All or Match Any, and its rules, each a field of media, a test
 * and a value, one row a rule (1 to 32). A field is offered the tests that read it as it is (`people/rules.ts`), a kind of media
 * and a category of sound their values to choose from, a number a value that must be one. Create adds the smart bin at the end of
 * the project's, Save sets what changed of one, each as one step.
 */
import { useId, useState, type FormEvent } from 'react';
import { Minus, Plus } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import {
  PEOPLE_MEDIA_KINDS, PEOPLE_RULE_FIELDS, PEOPLE_RULE_TESTS, PEOPLE_SOUND_CATEGORIES, type PeopleLabel,
} from '../../messages/people';
import type { Rule, RuleField, RuleTest, SmartBin } from '../videoAiModel';
import {
  choicesOf, draftOf, draftProblem, FIELD_KINDS, LONGEST_BIN_NAME, LONGEST_VALUE, MOST_RULES, newRule, RULE_FIELDS, testsOf, withField,
  withTest, withValue, type BinDraft,
} from './rules';
import './people.css';

/** The words of the editor's labels. */
type Labels = Readonly<Record<PeopleLabel, string>>;

/** The fields read of the picture as it is held upright, or of the sound where there is no picture, which the editor says so of. */
const PICTURE_FIELDS: ReadonlySet<RuleField> = new Set<RuleField>(['codec', 'width', 'height']);
/** The fields of a list of names (the people, the subcategories), whose tests of not holding hold of media of none. */
const LIST_FIELDS: ReadonlySet<RuleField> = new Set<RuleField>(['people', 'sound_label']);

/** What a value of a field of a few values is called: a kind of media, or a category of sound. */
function choiceLabel(labels: Labels, field: RuleField, value: string): string {
  if (field === 'kind' && Object.hasOwn(PEOPLE_MEDIA_KINDS, value)) return labels[PEOPLE_MEDIA_KINDS[value as keyof typeof PEOPLE_MEDIA_KINDS]];
  if (field === 'sound_category' && Object.hasOwn(PEOPLE_SOUND_CATEGORIES, value)) {
    return labels[PEOPLE_SOUND_CATEGORIES[value as keyof typeof PEOPLE_SOUND_CATEGORIES]];
  }
  return value;
}

/** What the value of a rule of a number is counted in, as its field shows it before anything is typed; none for text. */
function unitOf(labels: Labels, field: RuleField): string | undefined {
  if (field === 'duration') return labels.Seconds;
  if (field === 'rate') return labels['Frames per second'];
  return field === 'width' || field === 'height' ? labels.Pixels : undefined;
}

/** A rule of the editor: its field, its test, its value, and what takes it away (not the last one). */
function RuleRow({ rule, labels, removable, onChange, onRemove }: {
  rule: Rule; labels: Labels; removable: boolean; onChange: (rule: Rule) => void; onRemove: () => void;
}) {
  const choices = choicesOf(rule.field);
  const number = FIELD_KINDS[rule.field] === 'number';
  return <div className="smart-bin-rule" data-field={rule.field} data-test="smart-bin-rule">
    <select className="field" aria-label={labels.Field} value={rule.field} onChange={event => onChange(withField(rule, event.target.value as RuleField))}
      data-test="rule-field">
      {RULE_FIELDS.map(field => <option key={field} value={field}>{labels[PEOPLE_RULE_FIELDS[field]]}</option>)}
    </select>
    <select className="field" aria-label={labels.Test} value={rule.test} onChange={event => onChange(withTest(rule, event.target.value as RuleTest))}
      data-test="rule-test">
      {testsOf(rule.field).map(test => <option key={test} value={test}>{labels[PEOPLE_RULE_TESTS[test]]}</option>)}
    </select>
    {choices === null
      ? <input className="field" aria-label={labels.Value} value={rule.value} maxLength={LONGEST_VALUE} inputMode={number ? 'decimal' : undefined}
        placeholder={unitOf(labels, rule.field)} autoComplete="off" spellCheck={false} onChange={event => onChange(withValue(rule, event.target.value))}
        data-test="rule-value" />
      : <select className="field" aria-label={labels.Value} value={rule.value} onChange={event => onChange(withValue(rule, event.target.value))}
        data-test="rule-value">
        {choices.map(value => <option key={value} value={value}>{choiceLabel(labels, rule.field, value)}</option>)}
      </select>}
    <button type="button" className="icon-btn" aria-label={labels['Remove Rule']} title={labels['Remove Rule']} disabled={!removable} onClick={onRemove}
      data-test="rule-remove"><Minus size={14} aria-hidden="true" /></button>
  </div>;
}

/**
 * The editor of a smart bin: `bin` the one edited, or null for a new one named `name`. `onSave` sends the draft (whether the
 * engine took it); the editor closes once it did, and says that it could not where it did not.
 */
export function SmartBinEditor({ bin, name, onSave, onClose }: {
  bin: SmartBin | null;
  name: string;
  onSave: (draft: BinDraft) => Promise<boolean>;
  onClose: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio.people;
  const hints = words.hint.studio.people;
  const ids = useId();
  const [draft, setDraft] = useState<BinDraft>(() => draftOf(bin, name));
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const problem = draftProblem(draft);
  const setRule = (at: number, rule: Rule) => setDraft(old => ({ ...old, rules: old.rules.map((each, place) => (place === at ? rule : each)) }));
  const addRule = () => setDraft(old => (old.rules.length >= MOST_RULES ? old : { ...old, rules: [...old.rules, newRule()] }));
  const removeRule = (at: number) => setDraft(old => (old.rules.length <= 1 ? old : { ...old, rules: old.rules.filter((_, place) => place !== at) }));
  const save = async (event?: FormEvent) => {
    event?.preventDefault();
    if (problem !== null || saving) return;
    setSaving(true);
    setFailed(false);
    const done = await onSave(draft);
    setSaving(false);
    if (done) onClose();
    else setFailed(true);
  };
  return <Sheet title={bin === null ? labels['New Smart Bin'] : labels['Edit Smart Bin']} wide onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose} data-test="smart-bin-cancel">{labels.Cancel}</button>
    <button type="button" className="btn btn-main" disabled={problem !== null || saving} onClick={() => void save()} data-test="smart-bin-save">
      {bin === null ? labels.Create : labels.Save}
    </button>
  </>}>
    <form className="smart-bin-editor" onKeyDown={event => {
      if (event.target instanceof HTMLInputElement && event.key === 'Enter' && !event.nativeEvent.isComposing && !event.repeat) {
        event.preventDefault();
        void save();
      }
    }} onSubmit={event => void save(event)} data-test="smart-bin-editor">
      <div className="smart-bin-head">
        <label className="setting-name" htmlFor={`${ids}-name`}>{labels.Name}</label>
        <input id={`${ids}-name`} className="field" value={draft.name} maxLength={LONGEST_BIN_NAME} data-first autoComplete="off" spellCheck={false}
          onChange={event => setDraft(old => ({ ...old, name: event.target.value }))} data-test="smart-bin-name" />
        <label className="setting-name" htmlFor={`${ids}-match`}>{labels.Match}</label>
        <select id={`${ids}-match`} className="field" value={draft.all ? 'all' : 'any'}
          onChange={event => setDraft(old => ({ ...old, all: event.target.value === 'all' }))} data-test="smart-bin-match">
          <option value="all">{labels['Match All']}</option>
          <option value="any">{labels['Match Any']}</option>
        </select>
      </div>
      <fieldset className="smart-bin-rules" data-test="smart-bin-rules">
        <legend className="setting-name">{labels.Rules}</legend>
        {draft.rules.map((rule, at) => <RuleRow key={at} rule={rule} labels={labels} removable={draft.rules.length > 1}
          onChange={changed => setRule(at, changed)} onRemove={() => removeRule(at)} />)}
      </fieldset>
      <button type="button" className="btn btn-quiet" disabled={draft.rules.length >= MOST_RULES} onClick={addRule} data-test="smart-bin-add-rule">
        <Plus size={14} aria-hidden="true" />{labels['Add Rule']}
      </button>
      {draft.rules.some(rule => PICTURE_FIELDS.has(rule.field)) && <p className="caption" data-test="smart-bin-picture">
        {hints['A rule of the codec reads the codec of the picture, else of the sound; the width and the height are those of the picture held upright.']}
      </p>}
      {draft.rules.some(rule => LIST_FIELDS.has(rule.field) && (rule.test === 'is_not' || rule.test === 'excludes')) && <p className="caption"
        data-test="smart-bin-none">{hints['Is Not and Does Not Contain hold of media that names no one or has no subcategories.']}</p>}
      {problem === 'name' && <p className="caption" data-test="smart-bin-problem">{hints['A smart bin needs a name and at least one rule.']}</p>}
      {problem === 'text' && <p className="caption" data-test="smart-bin-problem">{words.label.studio.ruleTextRequired}</p>}
      {problem === 'number' && <p className="caption" data-test="smart-bin-problem">{hints['A rule of a number needs a number as its value.']}</p>}
      {failed && <p className="people-problem" role="alert" data-test="smart-bin-failed">{hints['The smart bin could not be saved.']}</p>}
      <p className="caption">{hints['Smart bins collect the media whose fields match their rules.']}</p>
    </form>
  </Sheet>;
}
