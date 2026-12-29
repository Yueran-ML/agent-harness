/**
 * The terms of the DirectX Shader Compiler that the engine brings on Windows. Microsoft's terms for it ask that whoever uses it
 * agree to terms that protect it, so the application asks once, before the first engine starts, while no choice was made; the
 * choice can be changed in the settings. Until the terms are accepted, engines compile their shaders with FXC, which is part of
 * the system. The shell reads the choice as it starts an engine, so a change counts from the next start of one.
 */
import { useCallback, useEffect, useState } from 'react';
import type { DxcChoice, DxcTerms } from '../bridge';
import { useWords } from './locale';
import { Markdown } from './Markdown';
import { Sheet } from './Sheet';

/** What went wrong, in the words of what failed. */
const saidOf = (problem: unknown) => (problem instanceof Error ? problem.message : String(problem));

/** What the shell answers, as far as it says it. Null where it says nothing that can be read. */
export function dxcOf(answer: unknown): DxcTerms | null {
  if (answer === null || typeof answer !== 'object') return null;
  const { brought, choice, terms } = answer as Record<string, unknown>;
  if (typeof brought !== 'boolean') return null;
  return {
    brought,
    choice: choice === 'accepted' || choice === 'declined' ? choice : null,
    terms: typeof terms === 'string' && terms.trim() !== '' ? terms : null,
  };
}

/** Whether the terms are asked for now: the engine brings the compiler, its terms can be shown, and nothing was chosen yet. */
export function dxcToAsk(dxc: DxcTerms | null): boolean {
  return dxc !== null && dxc.brought && dxc.choice === null && dxc.terms !== null;
}

/** The choice as the shell keeps it, and a way to change it. Without the shell, as in a replay, there is none. */
export function useDxc(): { dxc: DxcTerms | null; choose: (choice: DxcChoice) => Promise<void> } {
  const [dxc, setDxc] = useState<DxcTerms | null>(null);
  useEffect(() => {
    const bridge = window.clavilux;
    if (!bridge?.dxc) return undefined;
    let gone = false;
    void bridge.dxc().then((answer) => { if (!gone) setDxc(dxcOf(answer)); }).catch(() => {});
    return () => { gone = true; };
  }, []);
  const choose = useCallback(async (choice: DxcChoice) => {
    const bridge = window.clavilux;
    if (!bridge?.setDxc) return;
    const told = dxcOf(await bridge.setDxc(choice));
    if (told !== null) setDxc(told);
  }, []);
  return { dxc, choose };
}

/**
 * The sheet that asks for the terms where nothing was chosen yet. Declining changes nothing of how the engine works now, so the
 * keyboard begins there. Closed without an answer, it is asked again at the next start, and engines go on with FXC meanwhile.
 */
export function DxcPrompt({ onLink }: { onLink: (url: string) => void }) {
  const words = useWords();
  const { dxc, choose } = useDxc();
  const [later, setLater] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const terms = dxc?.terms;
  if (later || !dxcToAsk(dxc) || !terms) return null;
  const answer = (choice: DxcChoice) => {
    setFailed(null);
    void choose(choice).catch((problem: unknown) => setFailed(saidOf(problem)));
  };
  return <Sheet
    title={words.label.dxc.title}
    wide
    onClose={() => setLater(true)}
    foot={<>
      <button type="button" className="btn" data-first onClick={() => answer('declined')} data-test="dxc-decline">
        {words.label.dxc.decline}
      </button>
      <button type="button" className="btn btn-main" onClick={() => answer('accepted')} data-test="dxc-accept">
        {words.label.dxc.accept}
      </button>
    </>}
  >
    <p>{words.hint.dxc.ask}</p>
    <div className="dxc-terms" data-test="dxc-terms"><Markdown text={terms} onLink={onLink} /></div>
    {failed && <p className="caption" data-tone="warn" role="alert">{words.hint.requestFailed} {failed}</p>}
  </Sheet>;
}

/** The part of the settings for the terms, where the engine brings the compiler. */
export function DxcSettings({ onLink }: { onLink: (url: string) => void }) {
  const words = useWords();
  const { dxc, choose } = useDxc();
  const [failed, setFailed] = useState<string | null>(null);
  if (!dxc?.brought) return null;
  const change = (accepted: boolean) => {
    setFailed(null);
    void choose(accepted ? 'accepted' : 'declined').catch((problem: unknown) => setFailed(saidOf(problem)));
  };
  return <section className="setting" data-test="dxc-setting">
    <h3>{words.label.dxc.title}</h3>
    <div className="setting-row">
      <label className="check">
        <input
          type="checkbox"
          checked={dxc.choice === 'accepted'}
          // Terms that cannot be shown cannot be accepted; accepted ones can still be declined.
          disabled={dxc.terms === null && dxc.choice !== 'accepted'}
          onChange={event => change(event.target.checked)}
          data-test="dxc-on"
        />
        {words.label.dxc.use}
      </label>
    </div>
    <p className="caption">{words.hint.dxc.about}</p>
    {dxc.terms === null
      ? <p className="caption" data-tone="warn" data-test="dxc-unreadable">{words.hint.dxc.unreadable}</p>
      : <details className="dxc-terms" data-test="dxc-terms">
        <summary>{words.label.dxc.terms}</summary>
        <Markdown text={dxc.terms} onLink={onLink} />
      </details>}
    <p className="caption" data-test="dxc-restart">{words.hint.dxc.restart}</p>
    {failed && <p className="caption" data-tone="warn" role="alert">{words.hint.requestFailed} {failed}</p>}
  </section>;
}
