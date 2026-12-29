import { useEffect, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import { callEngine, type MonitorOutput } from '../engine';
import { useFailureText, useFairlightText } from './words';

export function MonitorWarning({ bridge, session, visible }: {
  bridge: Pick<EngineBridge, 'call'>; session: number; visible: boolean;
}) {
  const t = useFairlightText(), describe = useFailureText();
  const [current, setCurrent] = useState<MonitorOutput>();
  const [problem, setProblem] = useState('');
  useEffect(() => {
    let idle = true;
    const changed = (event: Event) => {
      const detail = (event as CustomEvent<{ session: number; next: MonitorOutput }>).detail;
      if (detail.session === session) { idle = false; setCurrent(detail.next); setProblem(''); }
    };
    window.addEventListener('fairlight-monitor', changed);
    void callEngine(bridge, 'audio.monitor', {}, { expectedSession: session }).then(value => {
      if (idle) setCurrent(value);
    }).catch(() => { /* No audio monitor on this platform. */ });
    return () => { idle = false; window.removeEventListener('fairlight-monitor', changed); };
  }, [bridge, session]);
  if (!visible || !current || (!current.mute && !current.dim && current.level === 0)) return null;
  return <div className="studio-problem" role="status">
    {t('Monitoring affects every page')} · {current.mute && t('Monitor mute')} {current.dim && 'DIM'} {current.level ?? '−∞'} dB
    <button type="button" className="btn" onClick={() => {
      void callEngine(bridge, 'audio.monitor', { mute: false, dim: false, level: 0 }, { expectedSession: session })
        .then(setCurrent).catch(error => setProblem(describe(error)));
    }}>{t('Reset monitoring')}</button>
    {problem && <span role="alert">{problem}</span>}
  </div>;
}
