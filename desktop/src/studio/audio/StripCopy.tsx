import { useWords } from '../../app/locale';
import { PortalMenu } from './PortalMenu';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { stripClipboard } from './audioClipboard';
import type { ProcessorProps } from './useProcessor';
import { copyStripSettings } from './effectModel';
import { mixerStrips } from './mixerModel';
import { useAudioGesture } from '../timeline/useAudioGesture';
import { targetKey } from './processorModel';
import { useFailureText, useFairlightText } from '../fairlight/words';

export function StripCopy({ context, children }: { context: ProcessorProps; children?: ReactNode }) {
  const t = useFairlightText(), [open, setOpen] = useState(false), [problem, setProblem] = useState<string | null>(null);
  const failure = useFailureText();
  const copiedLabel = useWords().label.studio.stripCopied;
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1800);
    return () => clearTimeout(timer);
  }, [copied]);
  const gesture = useAudioGesture({ ...context, identity: `${context.timeline.id}/${targetKey(context.target)}/copy`, locked: Boolean(context.automation?.recording), onFailure: error => setProblem(failure(error)) });
  const trigger = useRef<HTMLButtonElement>(null);
  const clipboard=stripClipboard.use();
  const source = clipboard?.bridge === context.bridge && clipboard?.session === context.session && clipboard.timeline === context.timeline.id ? clipboard.target : null;
  const changes = source && !('clip' in context.target) ? copyStripSettings(context.timeline, source, context.target, clipboard?.snapshot) : [];
  const strip = mixerStrips(context.timeline).find(item => item.key === targetKey(context.target));
  return <span onContextMenu={event => { event.preventDefault(); setOpen(true); }}>{children}{copied && <small role="status">{copiedLabel}</small>}<button type="button" ref={trigger} aria-expanded={open} aria-label={t('Strip settings')} title={t('Strip settings')} onClick={() => setOpen(old => !old)}>…</button>{problem && <small role="alert">{problem}</small>}{open && <PortalMenu anchor={trigger} label={t('Strip settings')} onClose={() => setOpen(false)} className="mixer-layout-menu">
    <button type="button" disabled={!strip} onClick={() => {
      if (!strip || 'clip' in context.target) return;
      stripClipboard.set({ bridge:context.bridge, session: context.session, timeline: context.timeline.id, target: context.target, snapshot: structuredClone(strip) });
      setCopied(true); setOpen(false);
    }}>{t('Copy strip settings')}</button>
    <button type="button" title={source ? clipboard?.snapshot.name : undefined} disabled={!changes.length || context.automation?.recording} onClick={() => { gesture.commit(changes); setOpen(false); }}>{t('Paste strip settings')}</button>
  </PortalMenu>}</span>;
}
