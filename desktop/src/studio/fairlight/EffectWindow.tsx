import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { useWindowFocus } from './windowFocus';
import { useFloating } from '../floating';
import { useFairlightText } from './words';
const raise = () => {
  const windows = [...document.querySelectorAll<HTMLElement>('.insert-effect-window')];
  windows.sort((a, b) => Number(a.style.zIndex) - Number(b.style.zIndex));
  windows.forEach((node, at) => { node.style.zIndex = String(90 + at); });
  return 90 + windows.length;
};
export function EffectWindow({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  const panel = useRef<HTMLElement>(null);
  useFloating(panel);
  useWindowFocus(panel);
  useLayoutEffect(() => { if (panel.current) panel.current.style.zIndex = String(raise()); }, []); const t = useFairlightText();
  const [position, setPosition] = useState({left:Math.min(180,innerWidth/4),top:100});
  const drag=useRef<{x:number;y:number;left:number;top:number}|null>(null);
  return createPortal(<aside ref={panel} tabIndex={-1} data-studio-portal="" className="insert-effect-window" role="dialog" aria-label={title} style={position} onPointerDown={event => { event.currentTarget.style.zIndex = String(raise()); }} onKeyDown={event=>{if(event.nativeEvent.isComposing||event.keyCode===229)return;if(event.key==='Escape'){event.stopPropagation();close();}}}>
    <header onPointerDown={event=>{if(event.button!==0 || (event.target as HTMLElement).closest('button'))return;drag.current={x:event.clientX,y:event.clientY,...position};event.currentTarget.setPointerCapture?.(event.pointerId);}}
      onPointerMove={event=>{const d=drag.current;if(d)setPosition({left:Math.max(0,Math.min(innerWidth-80,d.left+event.clientX-d.x)),top:Math.max(0,Math.min(innerHeight-40,d.top+event.clientY-d.y))});}}
      onPointerUp={()=>{drag.current=null;}} onPointerCancel={()=>{drag.current=null;}}><strong>{title}</strong><button type="button" aria-label={t('Close processor')} title={t('Close processor')} onClick={close}>×</button></header>{children}
  </aside>,document.body);
}
