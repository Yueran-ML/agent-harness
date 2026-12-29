import { serviceLanguage, localizeApprovalReason } from '../messages/serviceText';
import { useEffect, useId, useRef, useState } from 'react';
import { ChevronRight, ShieldQuestion } from 'lucide-react';
import type { PendingApproval } from '../useWorkspace';
import { isYes, keyOf, settled, SETTLE_MS } from './keys';
import { useWords } from './locale';
import { modifier } from './system';
import { consentOf, scopeOf } from './tell';

/**
 * A question of the agent: may it do this.
 *
 * It stands above the field, and the conversation stays where it can be read.
 * It does not take the keyboard away from whoever is writing. Ctrl+Enter, or
 * ⌘Enter, says yes for this once, and Enter alone says yes to nothing.
 *
 * Every question has a card of its own: the caller gives each a key. So what
 * a card remembers, such as that it was answered, is never taken for the
 * next question. In its first moment nothing answers a card, neither a key
 * nor a click, because either may have been on its way to something else.
 */
function visibleControls(text: string): string {
  return text.replace(/[\p{Cf}\u0000-\u0008\u000b-\u001f\u007f-\u009f\u2028\u2029]/gu,
    character => '\\u{' + character.codePointAt(0)!.toString(16).toUpperCase().padStart(4, '0') + '}');
}

function detailsOf(approval: PendingApproval): string {
  if (approval.arguments && (approval.tool === 'edit' || approval.tool === 'write')) {
    return [approval.target, approval.arguments].filter(Boolean).join('\n\n');
  }
  const text = approval.target || approval.arguments || approval.summary;
  if (approval.tool !== 'workflow') return text;
  return text.replace(/<workflow-preview>\n([\s\S]+?)\n<\/workflow-preview>/g, (original, json) => {
    try {
      const { script, ...settings } = JSON.parse(json);
      if (typeof script !== 'string') return original;
      return JSON.stringify(settings, null, 2) + '\n\n' + script;
    } catch { return original; }
  });
}

export function ApprovalCard({ approval, cancelling, onAnswer, onStop, about, onForRun, keys = true }: {
  approval: PendingApproval;
  cancelling: boolean;
  onAnswer: (outcome: 'allowed-once' | 'rejected', remember?: boolean) => void;
  onStop?: () => void;
  about?: string;
  onForRun?: () => void;
  keys?: boolean;
}) {
  const words = useWords();
  const id = useId();
  const [answered, setAnswered] = useState(false);
  const shownAt = useRef(Date.now());
  // The buttons can be seen to wait out the first moment, so that a click in it is not lost without a sign.
  const [ready, setReady] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setReady(true), SETTLE_MS);
    return () => clearTimeout(timer);
  }, []);

  const answer = (outcome: 'allowed-once' | 'rejected', remember = false) => {
    if (answered || !settled(shownAt.current, Date.now())) return;
    setAnswered(true);
    onAnswer(outcome, remember);
  };

  useEffect(() => {
    if (!keys) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !isYes(keyOf(event)) || document.querySelector('dialog[open]')) return;
      const focus = document.activeElement;
      if (focus && focus !== document.body && focus.id !== 'composer' && !focus.closest('.consent')) return;
      event.preventDefault();
      answer('allowed-once');
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  const scope = approval.run_id ? null : scopeOf(words, approval);
  const merge = approval.tool === 'workflow' && approval.target?.startsWith('merge the worktree ');
  const clone = approval.reason?.includes('This clones a voice from a recording.');
  const sentence = merge ? words.hint.mergeWorktree : consentOf(words, approval.tool);
  const text = visibleControls(detailsOf(approval));

  const forRun = () => {
    if (answered || !settled(shownAt.current, Date.now())) return;
    setAnswered(true);
    onForRun?.();
  };

  return <section className="consent" data-test="consent" aria-labelledby={`${id}-title`}>
    <header className="consent-head">
      <ShieldQuestion size={17} aria-hidden="true" />
      <h2 id={`${id}-title`}>{words.label.consentTitle}</h2>
      <span className="caption" role="status">{answered ? words.hint.consentSent : words.hint.consentWaiting}</span>
    </header>
    {/* Said once to whoever cannot see the card appear. */}
    <p className="sr-only" role="alert"><span>{words.label.consentTitle}</span> <span>{sentence}</span></p>

    {about && <p className="consent-about">{about}</p>}
    <p className="consent-what">{sentence}</p>
    {!!approval.risks?.length && <p role="alert" data-tone="warn">
      {approval.risks.map(risk => words.hint.risks[risk]).join(' · ')}
    </p>}
    <pre className="block consent-target" tabIndex={0} data-test="consent-target">{text}</pre>
    {approval.reason && <details className="aside" open={!!(merge || clone || approval.risks?.length)}>
      <summary><ChevronRight size={13} aria-hidden="true" />{words.label.whyItAsks}</summary>
      <p className="consent-why">{clone ? words.hint.clonePermission : visibleControls(localizeApprovalReason(approval.reason, serviceLanguage(words)))}</p>
    </details>}

    <div className="consent-actions">
      {onStop && <button type="button" className="btn btn-quiet" disabled={cancelling} onClick={onStop} data-test="consent-stop">
        {cancelling ? words.label.stopping : words.label.stopTurn}
      </button>}
      <span className="consent-gap" />
      <button type="button" className="btn" disabled={answered || !ready} onClick={() => answer('rejected')} data-test="consent-reject">
        {words.label.reject}
      </button>
      {scope !== null && <button
        type="button"
        className="btn"
        disabled={answered || !ready}
        aria-describedby={`${id}-scope`}
        onClick={() => answer('allowed-once', true)}
        data-test="consent-always"
      >
        {words.label.allowAlways}
      </button>}
      {onForRun && <button type="button" className="btn" disabled={answered || !ready}
        onClick={forRun} aria-describedby={`${id}-run-scope`} data-test="consent-run">
        {words.label.workflows['Allow for this run']}
      </button>}
      <button type="button" className="btn btn-main" disabled={answered || !ready} onClick={() => answer('allowed-once')} data-test="consent-once">
        {words.label.allowOnce}
        {keys && <><kbd>{modifier()}</kbd><kbd>Enter</kbd></>}
      </button>
    </div>
    {scope !== null && <p className="caption consent-scope" id={`${id}-scope`}>{scope}</p>}
    {onForRun && <p className="caption consent-scope" id={`${id}-run-scope`}>
      {words.hint.workflows['Allowing it for this run allows the same call for every agent of the run.']}
    </p>}
  </section>;
}
