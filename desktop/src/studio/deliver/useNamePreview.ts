import { useEffect, useRef, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import type { QueueNameAsked, QueueNamed } from '../render/queue';

/** How long what is asked must stand still before the engine is asked: the name is asked as it is typed. */
export const NAME_DELAY_MS = 250;

/** What the Render Settings show under the name of the file. */
export interface NamePreview {
  /** What the engine last made of the name; kept while the next is asked for, so that the line does not blink. Null where it refused, or has not answered. */
  answer: QueueNamed | null;
  /** Why the engine refuses the name as it is now, in the reader's words. */
  refused: string | null;
  /** Whether what is shown is older than what is asked. */
  pending: boolean;
  /** The name of the job of the queue that writes the same file, where the page knows it. */
  duplicateName?: string | null;
}

/**
 * What a job of the Render Settings would write, were it added now (`nameQueueJob` of the bridge, which the shell answers by
 * `render.queue.name` once it has put the name into the folder): asked once what is asked has stood still for `NAME_DELAY_MS`,
 * one request at a time (what is asked while one is on its way is asked when it comes back, the latest alone), and an answer to
 * what is no longer asked is dropped. `asked` is null where nothing is asked (no timeline, a form that the page itself finds
 * wrong); `stamp` is asked with it and never sent: what changes whenever the answer may (the serial of the queue, the revision
 * of the project). `say` puts a refusal into the reader's words.
 */
export function useNamePreview(
  bridge: Pick<EngineBridge, 'nameQueueJob'>,
  asked: QueueNameAsked | null,
  stamp: string,
  say: (failure: unknown) => string,
): NamePreview {
  const [state, setState] = useState<{ key: string; answer: QueueNamed | null; refused: string | null }>({ key: '', answer: null, refused: null });
  const key = asked === null || !bridge.nameQueueJob ? '' : JSON.stringify([asked, stamp]);
  const wanted = useRef({ key, asked });
  wanted.current = { key, asked };
  const flying = useRef(false);
  const again = useRef(false);
  const live = useRef(true);
  const said = useRef(say);
  said.current = say;
  const bridged = useRef(bridge);
  bridged.current = bridge;

  const ask = useRef<() => void>(() => {});
  ask.current = () => {
    const sent = wanted.current;
    const call = bridged.current.nameQueueJob;
    if (sent.asked === null || sent.key === '' || !call) return;
    if (flying.current) { again.current = true; return; }
    flying.current = true;
    const answered = (answer: QueueNamed | null, refused: string | null) => {
      flying.current = false;
      if (!live.current) return;
      // Only what is still asked is shown; what was asked meanwhile is asked now.
      if (wanted.current.key === sent.key) setState({ key: sent.key, answer, refused });
      if (again.current) { again.current = false; ask.current(); }
    };
    call(sent.asked).then(
      reply => (reply.ok ? answered(reply.result, null) : answered(null, said.current(reply.error))),
      (failure: unknown) => answered(null, said.current(failure)),
    );
  };

  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);

  useEffect(() => {
    if (key === '') return undefined;
    const timer = setTimeout(() => ask.current(), NAME_DELAY_MS);
    return () => clearTimeout(timer);
  }, [key]);

  if (key === '') return { answer: null, refused: null, pending: false };
  const current = state.key === key;
  return { answer: state.answer, refused: current ? state.refused : null, pending: !current };
}
