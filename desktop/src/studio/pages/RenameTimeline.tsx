import { useState } from 'react';
import { Pencil } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Timeline } from '../engine';
import { refusalText } from '../inspector/refusal';

export function RenameTimeline({ bridge, session, revision, timeline }: {
  bridge: Pick<EngineBridge, 'call'>; session: number; revision: number; timeline: Timeline;
}) {
  const words = useWords();
  const title = words.label.studio.studioRenameTimeline;
  const [name, setName] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const close = () => { if (!busy) setName(null); };
  const submit = async () => {
    if (busy || !name?.trim()) return;
    if (name.trim() === timeline.name) { close(); return; }
    setBusy(true);
    try {
      await callEngine(bridge, 'transaction.apply', { revision, ops: [{ op: 'set_timeline', id: timeline.id, name: name.trim() }] }, { expectedSession: session });
      setName(null);
    } catch (failure) { setError(refusalText(failure, words.hint.studio)); }
    finally { setBusy(false); }
  };
  return <>
    <button type="button" className="icon-btn" aria-label={title} title={title} onClick={() => { setName(timeline.name); setError(null); }}><Pencil size={14} /></button>
    {name !== null && <Sheet title={title} onClose={close} foot={<>
      <button type="button" className="btn" disabled={busy} onClick={close}>{words.label.cancel}</button>
      <button type="button" className="btn btn-main" disabled={busy || !name.trim()} onClick={() => void submit()}>{title}</button>
    </>}>
      <form onSubmit={event => { event.preventDefault(); void submit(); }}>
        <input data-first className="field" aria-label={title} value={name} disabled={busy} onFocus={event => event.target.select()} onChange={event => setName(event.currentTarget.value)} />
        {error && <p role="alert">{error}</p>}
      </form>
    </Sheet>}
  </>;
}
