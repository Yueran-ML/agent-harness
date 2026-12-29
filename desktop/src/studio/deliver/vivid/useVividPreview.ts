import { useEffect, useRef, useState } from 'react';
import type { EngineBridge } from '../../../bridge';
import { callEngine, type HdrPreview } from '../../engine';
import { useVividFailure } from './words';

/** How long what is asked must stand still before the engine is asked: the playhead moves a frame at a time, and each asking draws a frame. */
export const PREVIEW_DELAY_MS = 150;

export interface VividPreviewState {
  /** The last that the engine answered; kept while the next is asked for, so that the plot does not blink. */
  preview: HdrPreview | null;
  /** Why the last asking failed, in the reader's language. */
  problem: string | null;
  /** Whether what is shown is older than what is asked. */
  pending: boolean;
}

/**
 * `render.hdr.preview` of what the panel shows, following the playhead: asked once what is asked
 * has stood still for `PREVIEW_DELAY_MS`, one request at a time (what is asked while one is on
 * its way is asked when it comes back, the latest alone), and an answer to what is no longer
 * asked is dropped. `params` is `null` where nothing is asked (the panel is disabled).
 */
export function useVividPreview(
  bridge: Pick<EngineBridge, 'call'>,
  params: Record<string, unknown> | null,
  context: { session?: number; revision?: number } = {},
): VividPreviewState {
  const [state, setState] = useState<{ key: string; preview: HdrPreview | null; problem: string | null }>({ key: '', preview: null, problem: null });
  // The revision is part of what is asked: a project that changed is measured again.
  const key = params === null ? '' : JSON.stringify([params, context.revision ?? null]);
  const wanted = useRef<{ key: string; params: Record<string, unknown> | null }>({ key, params });
  wanted.current = { key, params };
  const flying = useRef(false);
  const again = useRef(false);
  const live = useRef(true);
  const failure = useVividFailure(), failed = useRef(failure);
  failed.current = failure;
  const session = useRef(context.session);
  session.current = context.session;
  const bridged = useRef(bridge);
  bridged.current = bridge;

  const ask = useRef<() => void>(() => {});
  ask.current = () => {
    const sent = wanted.current;
    if (sent.params === null) return;
    if (flying.current) { again.current = true; return; }
    flying.current = true;
    const answered = (preview: HdrPreview | null, problem: string | null) => {
      flying.current = false;
      if (!live.current) return;
      // Only what is still asked is shown; what was asked meanwhile is asked now.
      if (wanted.current.key === sent.key) setState({ key: sent.key, preview, problem });
      if (again.current) { again.current = false; ask.current(); }
    };
    const request = sent.params;
    const measure = (params: Record<string, unknown>) => session.current === undefined
      ? callEngine(bridged.current, 'render.hdr.preview', params)
      : callEngine(bridged.current, 'render.hdr.preview', params, { expectedSession: session.current });
    const call = request.scene === true ? measure({ ...request, scene: false }).then(preview => {
      if (!live.current || wanted.current.key !== sent.key) return preview;
      setState({ key: '', preview, problem: null });
      return measure(request);
    }) : measure(request);
    call.then(preview => answered(preview, null), error => answered(null, failed.current(error)));
  };

  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);

  useEffect(() => {
    if (key === '') return undefined;
    const timer = setTimeout(() => ask.current(), PREVIEW_DELAY_MS);
    return () => {
      clearTimeout(timer);
      if (flying.current) {
        const options = session.current === undefined ? undefined : { expectedSession: session.current };
        void callEngine(bridged.current, 'render.hdr.preview.cancel', {}, options).catch(() => {});
      }
    };
  }, [key]);

  if (params === null) return { preview: null, problem: null, pending: false };
  return {
    // A failure shows no older curve: what is drawn is always what the engine said last.
    preview: state.preview,
    problem: state.key === key ? state.problem : null,
    pending: state.key !== key,
  };
}
