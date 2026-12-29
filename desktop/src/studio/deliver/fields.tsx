import { useId, useState, type ReactNode } from 'react';
import { useWords } from '../../app/locale';
import type { DeliverText } from '../../messages/deliver';

/** The words of the Deliver page, each said by its English. */
export function useDeliverText() {
  const text = useWords().label.studio.deliver;
  return (key: DeliverText) => text[key];
}

/** A setting of the form: its name, and beside it what sets it. */
export function Row({ label, htmlFor, children, wide = false }: { label: string; htmlFor?: string; children: ReactNode; wide?: boolean }) {
  return <div className="deliver-row" data-wide={wide || undefined}>
    {htmlFor === undefined ? <span className="deliver-label">{label}</span> : <label className="deliver-label" htmlFor={htmlFor}>{label}</label>}
    <div className="deliver-value">{children}</div>
  </div>;
}

/** A choice of one among several, as a list. */
export function Pick<T extends string>({ label, hint, value, options, onChange, disabled = false, test }: {
  label: string; hint?: string; value: T; options: readonly { value: T; label: string; disabled?: boolean }[]; onChange: (value: T) => void; disabled?: boolean; test?: string;
}) {
  const id = useId();
  return <Row label={label} htmlFor={id}>
    <select id={id} className="field" title={hint} value={value} disabled={disabled} onChange={event => onChange(event.target.value as T)} data-test={test}>
      {options.map(option => <option key={option.value} value={option.value} disabled={option.disabled}>{option.label}</option>)}
    </select>
  </Row>;
}

/** Something that is on or off, with its name beside its box. */
export function Tick({ label, checked, onChange, disabled = false, test, note }: {
  label: string; checked: boolean; onChange: (on: boolean) => void; disabled?: boolean; test?: string;
  /** What is said after the name, smaller. */
  note?: string;
}) {
  return <label className="deliver-tick" data-disabled={disabled || undefined}>
    <input type="checkbox" checked={checked} disabled={disabled} onChange={event => onChange(event.target.checked)} data-test={test} />
    <span>{label}{note !== undefined && <span className="caption"> {note}</span>}</span>
  </label>;
}

/**
 * A number, typed: what is typed is shown as it is typed, and taken once it is a number within its bounds; left, the field
 * shows the number that the form has.
 */
export function Count({ label, value, min, max, step = 1, onChange, disabled = false, unit, test }: {
  label: string; value: number; min: number; max: number; step?: number; onChange: (value: number) => void; disabled?: boolean; unit?: string; test?: string;
}) {
  const id = useId();
  const [draft, setDraft] = useState<string | null>(null);
  const whole = Number.isInteger(step);
  return <Row label={label} htmlFor={id}>
    <input id={id} className="field deliver-number" type="number" inputMode={whole ? 'numeric' : 'decimal'} value={draft ?? String(value)} min={min} max={max} step={step} disabled={disabled}
      aria-invalid={draft !== null && !(draft !== '' && Number(draft) >= min && Number(draft) <= max) ? true : undefined}
      onChange={event => setDraft(event.target.value)}
      onKeyDown={event => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === 'Enter') { event.preventDefault(); event.currentTarget.blur(); }
        if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setDraft(null); }
      }}
      onBlur={() => {
        if (draft !== null && draft.trim() && Number.isFinite(Number(draft))) {
          const kept = Math.min(max, Math.max(min, Number(draft)));
          if (kept !== value) onChange(whole ? Math.round(kept) : kept);
        }
        setDraft(null);
      }} data-test={test} />
    {draft !== null && (draft === '' || Number(draft) < min || Number(draft) > max) &&
      <span className="caption" role="alert">{min} – {max}</span>}
    {unit !== undefined && <span className="caption deliver-unit">{unit}</span>}
  </Row>;
}

/** A line of text. */
export function Line({ label, value, onChange, placeholder, mono = false, invalid = false, disabled = false, longest, test, children }: {
  label: string; value: string; onChange: (value: string) => void; placeholder?: string; mono?: boolean; invalid?: boolean; disabled?: boolean; longest?: number;
  test?: string;
  /** What stands beside the line: a button, a menu. */
  children?: ReactNode;
}) {
  const id = useId();
  return <Row label={label} htmlFor={id}>
    <input id={id} className={mono ? 'field mono' : 'field'} value={value} placeholder={placeholder} disabled={disabled} maxLength={longest} autoComplete="off" spellCheck={false}
      aria-invalid={invalid || undefined} onChange={event => onChange(event.target.value)} data-test={test} />
    {children}
  </Row>;
}
