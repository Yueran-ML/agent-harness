import { useEffect, useLayoutEffect, useMemo, useState } from 'react';
import type { OnUnsaved } from './AssistantPanel';
import { Copy, FileDown, FileUp, FolderOpen, Pencil, Plus, Trash2, TriangleAlert } from 'lucide-react';
import type { ThemeEntry, ThemeLeftOut } from '../bridge';
import type { Messages } from '../messages/en';
import {
  colorsOf, contrastProblems, derivedTokens, isThemeId, normalHex, resolveTheme, sayContrast, themes,
  type ContrastProblem, type ThemeChoice, type ThemeColors, type ThemeId, type ThemeLook, type ThemeToken,
} from '../themes';
import { useWords } from './locale';
import { onMac } from './system';
import { themeShelf, type ThemeLibrary } from './themeLibrary';

/** A theme while it is made: the file that it is kept in where it has one, its name, its base and the colours that it names. */
export interface ThemeDraft {
  id: string | null;
  name: string;
  base: ThemeId;
  colors: ThemeColors;
}

type UsableTheme = Extract<ThemeEntry, { usable: true }>;
const isUsable = (entry: ThemeEntry): entry is UsableTheme => entry.usable;

/** The colours of a theme in groups, as the editor lists them. */
const groups: { name: keyof Messages['label']['themeEditor']['groups']; tokens: ThemeToken[] }[] = [
  { name: 'surfaces', tokens: ['ink-0', 'ink-1', 'ink-2', 'ink-3', 'ink-4'] },
  { name: 'text', tokens: ['moon-0', 'moon-1', 'moon-2', 'moon-3', 'line', 'line-strong'] },
  { name: 'accent', tokens: ['accent', 'accent-strong', 'accent-ink', 'accent-wash', 'focus'] },
  { name: 'states', tokens: ['ok', 'ok-wash', 'warn', 'warn-wash', 'bad', 'bad-wash'] },
  { name: 'buttons', tokens: ['button', 'button-ink', 'button-hover'] },
  { name: 'scrim', tokens: ['scrim'] },
];

/** The longest name that a theme may have, in characters as they are seen. */
const NAME_MOST = 60;
/** A name that a theme may have, without the blanks at its ends; null where it may not. */
function nameOf(name: string): string | null {
  const trimmed = name.trim();
  const length = Array.from(trimmed).length;
  return length >= 1 && length <= NAME_MOST ? trimmed : null;
}
/** A name cut to the length that a theme may have. */
const cut = (name: string) => Array.from(name).slice(0, NAME_MOST).join('').trim();
/** What went wrong, in the words of what failed. */
const saidOf = (problem: unknown) => (problem instanceof Error ? problem.message : String(problem));
/** The swatch of a theme: its side panel and its accent. Both are in hex, as `resolveTheme` gives every colour. */
const swatchOf = (look: ThemeLook) => {
  const palette = resolveTheme(look.base, look.colors);
  return { background: `linear-gradient(135deg, ${palette['ink-1']} 50%, ${palette.accent} 50%)` };
};

/** What a theme of the user's own says of the colours of its file that were left out. */
function leftOutOf(words: Messages, problems: readonly ThemeLeftOut[]): string[] {
  const unknown = problems.filter(problem => problem.why === 'unknown').map(problem => problem.key);
  const values = problems.filter(problem => problem.why === 'value').map(problem => problem.key);
  return [
    ...(unknown.length > 0 ? [words.hint.themeEditor.unknownKeys(unknown.join(', '))] : []),
    ...(values.length > 0 ? [words.hint.themeEditor.badValues(values.join(', '))] : []),
  ];
}

/** A pair of colours that stands out too little, as it is said. */
function sayProblem(words: Messages, problem: ContrastProblem): string {
  const named = words.label.themeEditor.tokens;
  const { rule } = problem;
  return words.hint.themeEditor.contrast(
    named[rule.text], named[rule.on], rule.over ? named[rule.over] : null, sayContrast(problem.contrast), String(rule.least),
  );
}

/**
 * The themes in the settings: the two of the application and those of the user's own, which can be
 * made, edited, duplicated, imported, exported and deleted here. While one is made, the whole window
 * and its bar show it; it is given up with the settings unless it is saved.
 */
export function ThemeSettings({ theme, onTheme, library, onPreview, language, onUnsaved }: {
  onUnsaved?: OnUnsaved;
  theme: ThemeChoice;
  onTheme: (theme: ThemeChoice) => void;
  library: ThemeLibrary;
  /** Show a theme that is being made on the whole window, or stop showing it with null. */
  onPreview: (look: ThemeLook | null) => void;
  /** The language of the words that are shown, in which the shell titles its dialogs. */
  language: string;
}) {
  const words = useWords();
  const said = words.label.themeEditor;
  // Without the shell, as in a browser, the themes are kept in memory, and no file is reached.
  const shell = window.clavilux?.themes !== undefined;
  // A theme that is deleted goes to the Recycle Bin of Windows, or to the Trash of a Mac: some languages have a name for each.
  const mac = onMac();
  const [editing, setEditing] = useState<ThemeDraft | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [told, setTold] = useState<string[]>([]);
  const [failed, setFailed] = useState<string | null>(null);
  // A theme that is being made is given up with the settings.
  useEffect(() => () => onPreview(null), [onPreview]);

  const own = library.themes ?? [];
  const chosen = own.filter(isUsable).find(entry => `custom:${entry.id}` === theme);
  const current: ThemeLook = isThemeId(theme) ? { base: theme, colors: {} } : chosen ? { base: chosen.base, colors: chosen.colors } : { base: 'moonveil', colors: {} };
  const currentName = isThemeId(theme) ? words.label.themeNames[theme] : chosen?.name ?? words.label.themeNames[current.base];

  const act = async (work: () => Promise<unknown>) => {
    setFailed(null);
    try {
      await work();
    } catch (problem) {
      setFailed(saidOf(problem));
    }
  };
  const edit = (draft: ThemeDraft) => {
    setTold([]);
    setFailed(null);
    setRemoving(null);
    setEditing(draft);
  };
  const giveUp = () => {
    setEditing(null);
    onPreview(null);
  };
  const save = async (draft: ThemeDraft) => {
    const entry = await themeShelf().save(draft);
    library.put(entry);
    setEditing(null);
    onPreview(null);
    onTheme(`custom:${entry.id}`);
  };
  const importOne = () => act(async () => {
    const result = await themeShelf().importFile({ language });
    if (result === null) return;
    if (!result.imported) {
      setTold([words.hint.themeEditor.notATheme, words.hint.themeEditor.faults[result.why]]);
      return;
    }
    setTold([words.hint.themeEditor.imported(result.name), ...leftOutOf(words, result.problems)]);
    library.reload();
  });
  const remove = (id: string) => act(async () => {
    await themeShelf().remove(id);
    setRemoving(null);
    library.reload();
  });

  if (editing) {
    return <ThemeEditor key={editing.id ?? 'new'} draft={editing} onPreview={onPreview} onUnsaved={onUnsaved} onCancel={giveUp} onSave={save} />;
  }
  return <>
    <div className="setting-row setting-themes">
      <span className="setting-name" id="setting-theme">{words.label.theme}</span>
      {/* Buttons that are pressed or not: they need no keys beyond those of a button. */}
      <div className="segments segments-wrap" role="group" aria-labelledby="setting-theme">
        {themes.map(id => <button
          type="button"
          key={id}
          aria-pressed={theme === id}
          onClick={() => onTheme(id)}
          data-test={`theme-${id}`}
        >
          <span className="swatch" data-swatch={id} aria-hidden="true" />{words.label.themeNames[id]}
        </button>)}
        {own.map(entry => (isUsable(entry)
          ? <button
            type="button"
            key={entry.id}
            aria-pressed={theme === `custom:${entry.id}`}
            onClick={() => onTheme(`custom:${entry.id}`)}
            data-test={`theme-custom-${entry.id}`}
          >
            <span className="swatch" style={swatchOf(entry)} aria-hidden="true" />{entry.name}
            {contrastProblems(resolveTheme(entry.base, entry.colors)).length > 0
              && <span className="theme-mark" role="img" aria-label={said.contrastMark} title={said.contrastMark}>
                <TriangleAlert size={13} aria-hidden="true" />
              </span>}
          </button>
          : <button
            type="button"
            key={entry.id}
            disabled
            title={words.hint.themeEditor.faults[entry.why]}
            aria-describedby={`theme-fault-${entry.id}`}
            data-test={`theme-custom-${entry.id}`}
          >
            <span className="swatch" data-swatch="none" aria-hidden="true" />{entry.id}
          </button>))}
      </div>
    </div>
    <div className="setting-row theme-actions">
      <button
        type="button"
        className="btn"
        onClick={() => edit({ id: null, name: cut(said.copyOf(currentName)), base: current.base, colors: { ...current.colors } })}
        data-test="theme-new"
      >
        <Plus size={14} aria-hidden="true" />{said.newTheme}
      </button>
      {shell && <button type="button" className="btn" onClick={() => void importOne()} data-test="theme-import">
        <FileDown size={14} aria-hidden="true" />{said.importTheme}
      </button>}
      {shell && <button type="button" className="btn btn-quiet" onClick={() => void act(() => themeShelf().openFolder())} data-test="theme-folder">
        <FolderOpen size={14} aria-hidden="true" />{said.openFolder}
      </button>}
    </div>
    {own.length > 0 && <ul className="theme-list" data-test="theme-list">
      {own.map(entry => <li key={entry.id} data-test={`theme-row-${entry.id}`}>
        <div className="theme-row">
          <span className="theme-row-name">{isUsable(entry) ? entry.name : entry.id}</span>
          {!isUsable(entry) && <span className="count">{said.unusable}</span>}
          <span className="theme-row-actions">
            {isUsable(entry) && <>
              <button
                type="button"
                className="btn btn-quiet"
                onClick={() => edit({ id: entry.id, name: entry.name, base: entry.base, colors: { ...entry.colors } })}
                data-test={`theme-edit-${entry.id}`}
              >
                <Pencil size={14} aria-hidden="true" />{said.edit}
              </button>
              <button
                type="button"
                className="btn btn-quiet"
                onClick={() => edit({ id: null, name: cut(said.copyOf(entry.name)), base: entry.base, colors: { ...entry.colors } })}
                data-test={`theme-duplicate-${entry.id}`}
              >
                <Copy size={14} aria-hidden="true" />{said.duplicate}
              </button>
              {shell && <button
                type="button"
                className="btn btn-quiet"
                onClick={() => void act(() => themeShelf().exportFile({ id: entry.id, language }))}
                data-test={`theme-export-${entry.id}`}
              >
                <FileUp size={14} aria-hidden="true" />{said.exportTheme}
              </button>}
            </>}
            <button
              type="button"
              className="btn btn-quiet"
              disabled={!isUsable(entry) && entry.why === 'filename'}
              aria-expanded={removing === entry.id}
              onClick={() => setRemoving(removing === entry.id ? null : entry.id)}
              data-test={`theme-delete-${entry.id}`}
            >
              <Trash2 size={14} aria-hidden="true" />{said.remove}
            </button>
          </span>
        </div>
        {!isUsable(entry) && <p className="caption" data-tone="warn" id={`theme-fault-${entry.id}`}>
          {words.hint.themeEditor.faults[entry.why]}
        </p>}
        {isUsable(entry) && leftOutOf(words, entry.problems).map(line => <p key={line} className="caption">{line}</p>)}
        {removing === entry.id && <div className="callout" data-tone="warn" role="alert" data-test="theme-delete-ask">
          <TriangleAlert size={15} aria-hidden="true" />
          <div className="callout-words">
            <p>{(mac ? words.hint.themeEditor.removeAskMac : words.hint.themeEditor.removeAsk)(isUsable(entry) ? entry.name : entry.id)}</p>
            <div className="callout-actions">
              <button type="button" className="btn" onClick={() => void remove(entry.id)} data-test="theme-delete-yes">
                <Trash2 size={14} aria-hidden="true" />{mac ? said.moveToTrashMac : said.moveToTrash}
              </button>
              <button type="button" className="btn btn-quiet" onClick={() => setRemoving(null)} data-test="theme-delete-no">
                {words.label.cancel}
              </button>
            </div>
          </div>
        </div>}
      </li>)}
    </ul>}
    <p className="caption">{words.hint.themeEditor.about}</p>
    {told.length > 0 && <div role="status" data-test="theme-told">
      {told.map(line => <p key={line} className="caption">{line}</p>)}
    </div>}
    {failed && <p className="caption" data-tone="warn" role="alert" data-test="theme-failed">{words.hint.requestFailed} {failed}</p>}
  </>;
}

/**
 * The editor of a theme of the user's own: its name, its base, and its colours by groups, each
 * with a picker and a field in hex, where an eight-digit one says how much it lets through. A colour
 * that goes with another is worked out until it is named. What it does to the contrast of text is
 * said beneath, as the whole window shows the theme.
 */
function ThemeEditor({ draft, onPreview, onCancel, onSave, onUnsaved }: {
  onUnsaved?: OnUnsaved;
  draft: ThemeDraft;
  onPreview: (look: ThemeLook) => void;
  onCancel: () => void;
  onSave: (draft: ThemeDraft) => Promise<void>;
}) {
  const words = useWords();
  const said = words.label.themeEditor;
  const [name, setName] = useState(draft.name);
  const [base, setBase] = useState<ThemeId>(draft.base);
  const [colors, setColors] = useState<ThemeColors>(() => colorsOf(draft.colors));
  // What is typed in a field in hex until it is left: kept as it is typed, used once it is a colour.
  const [typed, setTyped] = useState<Partial<Record<ThemeToken, string>>>({});
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const palette = useMemo(() => resolveTheme(base, colors), [base, colors]);
  const problems = useMemo(() => contrastProblems(palette), [palette]);
  const named = nameOf(name);

  // The whole window shows the theme as it is made.
  useEffect(() => { onPreview({ base, colors }); }, [base, colors, onPreview]);

  const setColour = (token: ThemeToken, hex: string) => setColors(now => ({ ...now, [token]: hex }));
  const reset = (token: ThemeToken) => {
    setColors((now) => {
      const next = { ...now };
      delete next[token];
      return next;
    });
    setTyped((now) => {
      const next = { ...now };
      delete next[token];
      return next;
    });
  };
  const dirty = name !== draft.name || base !== draft.base || Object.keys(typed).length > 0
    || JSON.stringify(colors) !== JSON.stringify(colorsOf(draft.colors));
  const save = async () => {
    if (saving || named === null || Object.values(typed).some(value => normalHex(value) === null)) return false;
    setSaving(true);
    setFailed(null);
    try {
      await onSave({ id: draft.id, name: named, base, colors });
      return true;
    } catch (problem) {
      setFailed(saidOf(problem));
      setSaving(false);
      return false;
    }
  };
  useLayoutEffect(() => {
    onUnsaved?.(dirty || saving ? save : null);
    return () => onUnsaved?.(null);
  });

  return <div className="theme-editor" role="group" aria-labelledby="theme-editor-title" data-test="theme-editor">
    <h4 id="theme-editor-title" className="overline">{said.title}</h4>
    <div className="setting-row">
      <label className="setting-name" htmlFor="theme-name">{said.name}</label>
      <input
        id="theme-name"
        className="field"
        value={name}
        onChange={event => setName(event.target.value)}
        aria-invalid={named === null}
        aria-describedby={named === null ? 'theme-name-rule' : undefined}
        data-test="theme-name"
      />
    </div>
    {named === null && <p className="caption" data-tone="warn" id="theme-name-rule">{words.hint.themeEditor.nameRule}</p>}
    <div className="setting-row">
      <span className="setting-name" id="theme-base">{said.base}</span>
      <div className="segments" role="group" aria-labelledby="theme-base">
        {themes.map(id => <button type="button" key={id} aria-pressed={base === id} onClick={() => setBase(id)} data-test={`theme-base-${id}`}>
          <span className="swatch" data-swatch={id} aria-hidden="true" />{words.label.themeNames[id]}
        </button>)}
      </div>
    </div>
    {groups.map(group => <fieldset className="theme-group" key={group.name}>
      <legend className="overline">{said.groups[group.name]}</legend>
      {group.tokens.map((token) => {
        const written = Object.hasOwn(colors, token);
        const value = palette[token];
        const text = typed[token] ?? value;
        const good = normalHex(text) !== null;
        return <div className="theme-color" key={token} data-test={`theme-color-${token}`}>
          <span className="theme-color-name">
            {said.tokens[token]}
            <span className="caption mono">{token}</span>
          </span>
          <input
            type="color"
            value={value.slice(0, 7)}
            // A colour that lets something through keeps how much it does.
            onChange={event => setColour(token, `${event.target.value.toLowerCase()}${value.slice(7)}`)}
            aria-label={`${said.tokens[token]} · ${said.picker}`}
            data-test={`theme-pick-${token}`}
          />
          <input
            className="field mono"
            value={text}
            spellCheck={false}
            onChange={(event) => {
              const now = event.target.value;
              setTyped(before => ({ ...before, [token]: now }));
              const hex = normalHex(now);
              if (hex !== null) setColour(token, hex);
            }}
            onBlur={() => setTyped((before) => {
              const next = { ...before };
              delete next[token];
              return next;
            })}
            aria-label={`${said.tokens[token]} · ${said.hex}`}
            aria-invalid={!good}
            aria-describedby={good ? undefined : `theme-hex-rule-${token}`}
            data-test={`theme-hex-${token}`}
          />
          {written
            ? <button type="button" className="btn btn-quiet" onClick={() => reset(token)} data-test={`theme-reset-${token}`}>
              {derivedTokens.includes(token) ? said.backToAuto : said.backToBase}
            </button>
            : derivedTokens.includes(token) ? <span className="count" data-test={`theme-auto-${token}`}>{said.auto}</span> : <span />}
          {!good && <p className="caption theme-color-rule" data-tone="warn" id={`theme-hex-rule-${token}`}>{words.hint.themeEditor.hexOnly}</p>}
        </div>;
      })}
    </fieldset>)}
    <section className="theme-contrast" aria-labelledby="theme-contrast-title" data-test="theme-contrast">
      <h4 id="theme-contrast-title" className="overline">{said.contrast}</h4>
      {problems.length === 0
        ? <p className="caption">{words.hint.themeEditor.contrastFine}</p>
        : <>
          <ul className="theme-problems">
            {problems.map(problem => <li key={`${problem.rule.text} ${problem.rule.on} ${problem.rule.over ?? ''}`} className="caption" data-tone="warn">
              {sayProblem(words, problem)}
            </li>)}
          </ul>
          <p className="caption">{words.hint.themeEditor.contrastNote}</p>
        </>}
    </section>
    {failed && <p className="caption" data-tone="warn" role="alert">{words.hint.requestFailed} {failed}</p>}
    <div className="setting-row theme-editor-foot">
      <button type="button" className="btn btn-quiet" onClick={onCancel} data-test="theme-cancel">{words.label.cancel}</button>
      <button type="button" className="btn btn-main" disabled={named === null || saving} onClick={() => void save()} data-test="theme-save">
        {said.save}
      </button>
    </div>
  </div>;
}
