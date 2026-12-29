import { useRef, type ChangeEvent, type KeyboardEvent } from 'react';

/** A range input may continue sending change events after Escape until the pointer is released. */
export function useRangeDrag(start: () => void, move: (value: number) => void, end: () => void, cancel: () => void) {
  const state = useRef<'idle' | 'pointer' | 'cancelled'>('idle');
  const stop = () => {
    if (state.current === 'cancelled') return;
    if (state.current === 'pointer') state.current = 'cancelled';
    cancel();
  };
  const finish = () => {
    if (state.current !== 'cancelled') end();
    state.current = 'idle';
  };
  return {
    onPointerDown: () => { state.current = 'pointer'; start(); },
    onPointerCancel: stop,
    onPointerUp: finish,
    onBlur: finish,
    onChange: (event: ChangeEvent<HTMLInputElement>) => {
      if (state.current !== 'cancelled') move(Number(event.target.value));
    },
    onKeyDown: (event: KeyboardEvent<HTMLInputElement>) => {
      if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); stop(); }
      else if (state.current === 'cancelled') state.current = 'idle';
    },
    onKeyUp: (event: KeyboardEvent<HTMLInputElement>) => {
      if (state.current === 'idle' && event.key !== 'Escape') end();
    },
  };
}
