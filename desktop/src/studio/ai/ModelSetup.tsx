import { useEffect, useState } from 'react';
import { useWords } from '../../app/locale';
import { callEngine } from '../engine';
import type { AiModels } from '../photoEngine';
import { useAiContext } from './context';

/** A settings link for each missing model. Only the settings panel actually downloads files. */
export function ModelSetup({ ids, listed, open, test }: {
  ids: readonly string[]; listed?: Pick<AiModels, 'models'> | null; open: (id?: string) => void; test?: string;
}) {
  const words = useWords();
  const ctx = useAiContext();
  const bridge = ctx?.bridge;
  const session = ctx?.session;
  const [registry, setRegistry] = useState<AiModels | null>(null);
  useEffect(() => {
    if (listed !== undefined || !bridge || session === undefined) return;
    let current = true;
    void callEngine(bridge, 'ai.models', {}, { expectedSession: session }).then(result => {
      if (current) setRegistry(result);
    }, () => {});
    return () => { current = false; };
  }, [listed, bridge, session]);
  const models = (listed ?? registry)?.models ?? [];
  const missing = [...new Set(ids)].map(id => ({ id, entry: models.find(item => item.id === id) }))
    .filter(({ entry }) => entry?.state !== 'installed' && entry?.state !== 'imported');
  if (ids.length && !missing.length) return null;
  const unpublished = missing.some(({ entry }) => entry?.state === 'unpinned');
  const labels = words.label.studio.photoAi;
  return <span className="model-setup">
    {unpublished && <span className="caption">{words.hint.studio.photoAi['Its files are not published yet, so it cannot be downloaded: import its files instead.']} </span>}
    {missing.map(({ id, entry }, index) => <button type="button" key={id} className="btn btn-quiet" data-model={id}
      data-test={index === 0 ? test : undefined} onClick={() => open(id)}>
      {entry?.state === 'unpinned' ? labels.Import : labels['AI models…']} · {entry?.title ?? id}
    </button>)}
    {!ids.length && <button type="button" className="btn btn-quiet" data-test={test} onClick={() => open()}>{labels['AI models…']}</button>}
  </span>;
}
