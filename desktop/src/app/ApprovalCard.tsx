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
function localizeApprovalReason(reason: string, whyLabel: string): string {
  const isZh = whyLabel === '为什么要问';
  const isJa = whyLabel === '確認する理由';
  if (!isZh && !isJa) return reason;
  if (reason === 'No rule allows this command, and nothing holds it here.') {
    return isZh
      ? '没有放行该命令的权限规则，且当前未启用命令隔离。'
      : 'このコマンドを許可するルールがなく、サンドボックスによる隔離も有効になっていません。';
  }
  if (reason === 'No rule allows calls of this tool.') {
    return isZh ? '没有放行该工具调用的权限规则。' : 'このツールの呼び出しを許可するルールがありません。';
  }
  if (reason === 'No rule can allow this command: it is not of the plain shape that can be taken apart with certainty.') {
    return isZh
      ? '该命令包含复杂语法结构，无法被权限规则自动拆解核验。'
      : 'コマンドの構文が複雑なため、ルールで安全に分解・検証できません。';
  }
  if (reason === 'A workflow starts agents that may read and change files and spend money.') {
    return isZh
      ? '工作流会启动多个 Agent，可能读写文件并产生调用费用。'
      : 'ワークフローは複数のエージェントを起動し、ファイルの読み書きや API 費用が発生する場合があります。';
  }
  if (reason === 'A hook wants somebody asked about this call.') {
    return isZh ? '自定义 Hook 要求在执行此调用前先征得确认。' : 'フックにより、この呼び出しの前に確認が求められています。';
  }
  const ruleMatch = /^The rule (.+) wants somebody to be asked first\.$/.exec(reason);
  if (ruleMatch) {
    return isZh
      ? `权限规则 ${ruleMatch[1]} 要求在执行前先征得确认。`
      : `ルール ${ruleMatch[1]} により、実行前の確認が求められています。`;
  }
  return reason;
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
      if (!isYes(keyOf(event)) || document.querySelector('dialog[open]')) return;
      event.preventDefault();
      answer('allowed-once');
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  const scope = approval.run_id ? null : scopeOf(words, approval);
  const sentence = consentOf(words, approval.tool);
  const text = approval.target ?? approval.summary;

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
    <pre className="block consent-target" tabIndex={0} data-test="consent-target">{text}</pre>
    {approval.reason && <details className="aside">
      <summary><ChevronRight size={13} aria-hidden="true" />{words.label.whyItAsks}</summary>
      <p className="consent-why">{localizeApprovalReason(approval.reason, words.label.whyItAsks)}</p>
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
