import { colonAfter } from '../../messages/spacing';
import { automationDescription } from './words';
import { useAutomationTouch } from './AutomationTouch';
import { callEngine, type AutomationArm, type LanesOf } from '../engine';
import { useShowAutomation } from './ShowAutomationMenu';
import { laneValue } from './automation';
import { useState, type PointerEvent } from 'react';
import { contextClick } from '../clicks';
import { EffectWindow } from './EffectWindow';
import { useOverlay } from '../../app/overlay';
import { createPortal } from 'react-dom';
import { sameChannels, stripChannels, useMeterReading, type MeterSource } from './audioReadings';
import { NameField } from '../media/NameField';
import { Fader } from '../audio/Fader';
import { Meter } from '../audio/Meter';
import { ctrlHeld, faderReading, formatDb, type MixerStrip, type Modifiers } from '../audio/mixerModel';
import { shortcutOf } from '../../app/system';
import { useFailureText, useFairlightText } from './words';
import type { ProcessorProps } from '../audio/useProcessor';
import { defaultDynamics, defaultEq, ORDERINGS, processorWritable, type ProcessorModule } from '../audio/processorModel';
import { ProcessorThumbnail } from '../audio/ProcessorThumbnail';
import { PathSettings } from './PathSettings';
import { RouteButtons } from './RouteButtons';
import { PanControl } from '../audio/PanControl';
import { SendWindow } from './SendWindow';
import { VcaAssignment } from './VcaAssignment';
import { useVcaGain } from './VcaStrip';
import { GroupLabel } from './TrackGroups';

import { InsertSlots } from './InsertSlots';
import { PortalMenu } from '../audio/PortalMenu';
import { DuckerPanel } from '../audio/DuckerPanel';
import { StripCopy } from '../audio/StripCopy';
import { applyWith, useAiContext } from '../ai/context';
import { TrackAiFx } from './ai/TrackAiFx';

/** The strip's meter: the only part of a strip drawn again at each reading. */
function StripMeter({ strip, source, prefader, shadow }: {
  strip: MixerStrip; source: MeterSource; prefader: boolean; shadow: boolean;
}) {
  const owner = strip.kind === 'track' ? { track: strip.id } : { bus: strip.id };
  const values = useMeterReading(source, meters => stripChannels(meters, owner, prefader), sameChannels);
  return <Meter label={strip.name} channels={strip.channels} values={values} disabled={!strip.enabled}
    shadow={shadow} />;
}
export function ChannelStrip({ strip, seconds, value, selected, meters, prefader = false, shadow, onSelect, onRename, onStart, onChange, onEnd, onCancel, onCommit, isActive, onToggle, onSweep, onEnter, onArm, processorContext, onProcessor, onStripSetting, onReorder, selectedKeys = [], compact = false }: {
  onReorder?: (keys: string[], before: string) => void; selectedKeys?: readonly string[];
  strip: MixerStrip; seconds: number; value?: number; selected: boolean; meters?: MeterSource; prefader?: boolean; shadow: boolean;
  onSelect: (modifiers: Modifiers) => void; onRename: (name: string) => Promise<boolean>;
  onStart: (modifiers: Modifiers) => boolean; onChange: (value: number) => void; onEnd: () => void; onCancel: () => void;
  onCommit: (value: number, modifiers?: Modifiers) => void;
  isActive: () => boolean;
  onToggle: (field: 'mute' | 'solo' | 'solo_safe', modifiers: Modifiers) => void;
  onSweep: (field: 'mute' | 'solo' | 'solo_safe', event: PointerEvent<HTMLButtonElement>) => void;
  onArm?: (arm: AutomationArm, modifiers: Modifiers) => void;
  onEnter: (field: 'mute' | 'solo', event: PointerEvent<HTMLButtonElement>) => void;
  processorContext: ProcessorProps; onProcessor: (module: ProcessorModule) => void;
  /** `pasted`: a clipboard paste, which is written as automation only under Write on Paste. */
  onStripSetting: (path: string, value: unknown, modifiers: Modifiers, pasted?: boolean) => void;
  compact?: boolean;
}) {
  const t = useFairlightText(); const [renaming, setRenaming] = useState(false), [pathOpen, setPathOpen] = useState<{ x: number; y: number } | null>(null);
  const automation=useAutomationTouch(); const of={ [strip.kind]:strip.id } as LanesOf; const target={of,path:'fader_db'};
  const recording=Boolean(automation?.enabled&&automation.recording), trim=Boolean(recording&&automation?.trim&&strip.arm!=='safe'&&strip.arm!=='off'&&(strip.arm===true||processorContext.timeline.audio?.record?.touch!=='off'));
  const [menu, setMenu] = useState<{ kind: 'arm' | 'fader'; x: number; y: number } | null>(null);
  const [sendsOpen, setSendsOpen] = useState(false);
  const reading = faderReading(strip, seconds, automation?.enabled??true), model = strip.strip;
  const inheritedGain = useVcaGain(processorContext.timeline, model?.vcas ?? [], seconds);
  const baseFader=trim?0:reading.automated?reading.value:value??reading.value;
  const faderValue=automation?.reading(target,baseFader)??baseFader;
  const baseMute=(automation?.enabled??true)&&strip.arm!=='off'?laneValue(strip.lanes?.mute,seconds,strip.mute?1:0)>=.5:strip.mute;
  const muted=(automation?.reading({of,path:'mute'},Number(baseMute),{kind:'switch',scale:'linear'})??Number(baseMute))>=.5;
  const muteStatus = automation?.status({ of, path: 'mute' });
  const muteRead = !recording && automation?.enabled !== false && strip.arm !== 'off' && !!strip.lanes?.mute;
  const instantMute=()=>automation?.instant({of,path:'mute'},muted?0:1);
  const [duckerOpen, setDuckerOpen] = useState(false);
  useOverlay(duckerOpen);
  const showMenu = useShowAutomation(), failure = useFailureText(), [autoProblem, setAutoProblem] = useState<string | null>(null);
  // The strip's Auto button (p. 3908): every enabled parameter of the strip into Preview, each at
  // the value it plays now.
  const previewAll = async () => {
    if (!automation)
      return;
    const { bridge, session, timeline } = processorContext;
    try {
      const result = await callEngine(bridge, 'automation.parameters', { timeline: timeline.id, of }, { expectedSession: session });
      setAutoProblem(null);
      automation.previewBatch(result.parameters.map(parameter => {
        const path = parameter.path, lane = strip.arm !== 'off' ? strip.lanes?.[path] : undefined;
        const baseline = automation.trim && path === 'fader_db' ? 0 : laneValue(lane, seconds, parameter.value);
        return { target: { of, path }, value: automation.reading({ of, path }, baseline, parameter) };
      }));
    }
    catch (error) {
      setAutoProblem(failure(error));
    }
  };
  const automationState = automation?.status(target);
  // The Track FX of models of a audio track, beside the Ducker (spec of the video AI round, §17.1): none without an AI context.
  const ai = useAiContext();
  const aiTrack = ai === null || strip.kind !== 'track' ? undefined : processorContext.timeline.tracks.find(each => each.id === strip.id);
  const trackFx = ai === null || aiTrack === undefined || aiTrack.kind !== 'audio' ? null : <TrackAiFx bridge={ai.bridge} session={ai.session}
    revision={processorContext.revision} timeline={processorContext.timeline} track={aiTrack}
    onApply={ops => applyWith(ai.bridge, ai.session, processorContext.revision, ops, ai.onProblem)} onProblem={ai.onProblem} />;
  return <article className="mixer-strip" data-mixer-strip={strip.key} data-selected={selected || undefined} data-disabled={!strip.enabled || undefined}
    data-recording={automationState==='write'||undefined} data-preview={automationState==='preview'||undefined}
    data-automated={automationState==='read'||undefined} data-trim={trim||undefined} aria-label={strip.name} onClick={event => { if (event.target === event.currentTarget) onSelect(event); }}
    data-studio-drop="" onDragOver={event => { if (event.dataTransfer.types.includes('application/x-clavilux-mixer-order')) event.preventDefault(); }}
    onDrop={event => { const raw = event.dataTransfer.getData('application/x-clavilux-mixer-order'); if (!raw) return; event.preventDefault(); try { const keys: unknown = JSON.parse(raw); if (Array.isArray(keys) && keys.every(k => typeof k === 'string')) onReorder?.(keys, strip.key); } catch { /* Ignore unrelated drags. */ } }}>
    <div className="mixer-strip-color" style={{ background: strip.color }}><StripCopy context={processorContext}>{strip.kind === 'track' ? 'A' : 'B'}{strip.number}</StripCopy></div>
    <dl className="mixer-summary">
      <div data-core data-section="input"><dt>{t('Input')}</dt><dd><button type="button" aria-label={`${t('Path Settings')} ${strip.name}`} title={`${t('Path Settings')} ${strip.name}`} onClick={event => {
        const rect = event.currentTarget.getBoundingClientRect(); setPathOpen(pathOpen ? null : { x: Math.max(8, Math.min(window.innerWidth - 220, rect.left)), y: Math.max(8, Math.min(window.innerHeight - 240, rect.bottom)) });
      }}>{t('Audio')}</button></dd></div>
      {strip.kind === 'track' && <div data-section="trackfx"><dt>{t('Track FX')}</dt><dd><button type="button" onClick={() => setDuckerOpen(true)}>{t('Ducker')}</button>{trackFx}</dd></div>}
      <div data-core data-section="order"><dt>{t('Order')}</dt><dd><select aria-label={`${t('Order')} ${strip.name}`} title={`${t('Order')} ${strip.name}`} disabled={strip.locked} value={(model?.order ?? ORDERINGS[0]).join(',')}
        onChange={event => onStripSetting('order', event.target.value.split(','), {})}>{ORDERINGS.map(order => <option key={order.join(',')} value={order.join(',')}>{order.map(s => s === 'fx' ? 'FX' : s === 'eq' ? 'EQ' : 'DY').join(' › ')}</option>)}</select></dd></div>
      <div data-core data-insert-slots data-section="effects"><dt>{t('Effects')}</dt><dd><InsertSlots {...processorContext} /></dd></div>
      <div data-core data-section="effectsIn"><dt>{t('Effects In')}</dt><dd><button type="button" className="effects-in" aria-label={`${t('Effects In')} ${strip.name}`} title={`${t('Effects In')} ${strip.name}`} aria-pressed={model?.inserts_on !== false}
        disabled={recording||strip.locked||(automation?.enabled!==false&&!processorWritable(strip, 'inserts_on'))} onClick={event => onStripSetting('inserts_on', model?.inserts_on === false, event)}>{t(model?.inserts_on === false ? 'Off' : 'On')}</button></dd></div>
      <div data-core data-section="dynamics"><dt>{t('Dynamics')}</dt><dd><ProcessorThumbnail name={strip.name} module="dynamics" openOnClick={compact} on={model?.dynamics?.on ?? false} disabled={strip.locked||(!recording&&automation?.enabled!==false&&!processorWritable(strip, 'dynamics'))}
        settings={model?.dynamics ?? defaultDynamics()} onPaste={(settings, modifiers) => onStripSetting('dynamics', settings, modifiers, true)}
        context={processorContext} showCurve={Boolean(model?.dynamics)} onToggle={modifiers => onStripSetting('dynamics', { on: !model?.dynamics?.on }, modifiers)} onOpen={() => onProcessor('dynamics')} /></dd></div>
      <div data-core data-section="eq"><dt>EQ</dt><dd><ProcessorThumbnail name={strip.name} module="eq" openOnClick={compact} on={model?.eq?.on ?? false} disabled={strip.locked||(!recording&&automation?.enabled!==false&&!processorWritable(strip, 'eq'))}
        settings={model?.eq ?? defaultEq()} onPaste={(settings, modifiers) => onStripSetting('eq', settings, modifiers, true)}
        context={processorContext} showCurve={Boolean(model?.eq)} onToggle={modifiers => onStripSetting('eq', { on: !model?.eq?.on }, modifiers)} onOpen={() => onProcessor('eq')} /></dd></div>
      <div data-section="sends"><dt>{t('Sends')}</dt><dd><RouteButtons context={processorContext} strip={strip} field="sends" onOpen={() => setSendsOpen(true)} /></dd></div>
      <div data-section="pan"><dt>{t('Pan')}</dt><dd><PanControl context={processorContext} stripKey={strip.key} /></dd></div>
      <div data-section="outputs"><dt>{t('Outputs')}</dt><dd><RouteButtons context={processorContext} strip={strip} field="outputs" onOpen={() => {}} /></dd></div>
      <div data-section="vca"><dt>VCA</dt><dd><VcaAssignment context={processorContext} of={of} selected={processorContext.selected} /></dd></div>
    </dl>
    {strip.kind==='track'&&<GroupLabel track={strip.id}/>}
    {pathOpen && createPortal(<PathSettings context={processorContext} stripKey={strip.key} anchor={pathOpen} onClose={() => setPathOpen(null)} />, document.body)}
    {sendsOpen && <SendWindow context={processorContext} stripKey={strip.key} onClose={() => setSendsOpen(false)} />}
    {duckerOpen && <EffectWindow title={t('Ducker') + ' · ' + strip.name} close={() => setDuckerOpen(false)}><DuckerPanel {...processorContext} /></EffectWindow>}
    {renaming ? <NameField name={strip.name} onCancel={() => setRenaming(false)} onCommit={onRename} />
      : <button type="button" className="mixer-name" draggable onDragStart={event => event.dataTransfer.setData('application/x-clavilux-mixer-order', JSON.stringify(selectedKeys.includes(strip.key) ? selectedKeys : [strip.key]))} onClick={event => onSelect(event)} onDoubleClick={() => { if (!strip.locked) setRenaming(true); }}>{strip.name}</button>}
    {automation?.enabled&&<div className="mixer-arm"><button disabled={strip.locked} aria-pressed={strip.arm===true}
      data-writing={automation.writing(of) ?? undefined}
      onClick={e=>onArm?.(strip.arm!==true,e)} onContextMenu={e=>{e.preventDefault();setMenu({ kind: 'arm', x: e.clientX, y: e.clientY });}}>{t('Arm')}</button>
      <button type="button" aria-label={`${t('Auto')} ${strip.name}`} title={t('Put every enabled parameter of this strip into Preview')}
        disabled={strip.locked || !recording || !automation.preview} onClick={() => void previewAll()}>{t('Auto')}</button>
      {autoProblem && <small role="alert">{autoProblem}</small>}
      {menu?.kind === 'arm' && <PortalMenu anchor={menu} label={`${t('Arm')} ${strip.name}`}
        onClose={() => setMenu(null)}>
        {(['safe', 'off'] as const).map(arm => <button key={arm} type="button" role="menuitem"
          onClick={e => { onArm?.(arm, e); setMenu(null); }}>{t(arm === 'safe' ? 'Safe' : 'Bypass')}</button>)}
        <button type="button" role="menuitem" onClick={() => setMenu(null)}>{t('Cancel')}</button>
      </PortalMenu>}</div>}
    <div className="mixer-switches">{(['solo', 'mute'] as const).map(field => <button key={field} type="button" disabled={strip.locked || (field === 'mute' && muteRead)}
      aria-label={`${t(field)} ${strip.name}`} aria-pressed={field==='mute'?muted:strip[field]} data-safe={field === 'solo' && strip.safe || undefined}
      aria-description={field === 'mute' ? automationDescription(t, muteStatus) : undefined}
      data-automation-state={field === 'mute' ? muteStatus ?? undefined : undefined}
      onContextMenu={field === 'mute' ? showMenu.open({ of, path: 'mute' }) : undefined}
      title={field === 'solo' ? `${t('Solo Safe')}: ${shortcutOf('Ctrl+Shift')}` : muteRead ? t('Mute is controlled by automation.') : t('mute')}
      onPointerDown={event => {if(event.button!==0 || contextClick(event) || (field==='mute'&&muteRead))return;if(field==='mute'&&recording){event.preventDefault();instantMute();}else onSweep(field === 'solo' && ctrlHeld(event) && event.shiftKey ? 'solo_safe' : field, event);}}
      onPointerEnter={event => {if(!recording && (field!=='mute' || !muteRead))onEnter(field, event);}}
      onClick={event => { if(event.detail===0&&field==='mute'&&recording){instantMute();return;} if (event.detail === 0) onToggle(field === 'solo' && ctrlHeld(event) && event.shiftKey ? 'solo_safe' : field, event); }}>{field === 'solo' ? strip.safe ? 'S·' : 'S' : 'M'}</button>)}
      {showMenu.menu}</div>
    <div className="mixer-fader-meter" onContextMenu={event => {
      if (automation) { event.preventDefault(); setMenu({ kind: 'fader', x: event.clientX, y: event.clientY }); }
    }}>
      {menu?.kind === 'fader' && <PortalMenu anchor={menu} label={`${t('Fader')} ${strip.name}`}
        onClose={() => setMenu(null)}>
        <button type="button" role="menuitem" onClick={() => { automation?.show(target); setMenu(null); }}>
          {t('Show automation in timeline')}
        </button>
        <button type="button" role="menuitem" onClick={() => setMenu(null)}>{t('Cancel')}</button>
      </PortalMenu>}
      <Fader label={`${t('Fader')} ${strip.name}`} valueLabel={`${t('Fader value')} ${strip.name}`} value={faderValue} displayOffset={trim ? 0 : inheritedGain}
        disabled={strip.locked} readOnly={reading.automated&&!recording} hasLane={reading.hasLane} onStart={m=>recording?automation!.start(target,faderValue):onStart(m)}
        onChange={v=>{if(recording)automation!.changeBatch([{target,value:v}]);else onChange(v);}}
        onEnd={()=>{if(recording){if(automation!.active(target))automation!.end();}else onEnd();}}
        onCancel={()=>{if(automation?.active(target))automation.end();onCancel();}}
        onCommit={(v,m)=>{if(recording)automation!.instant(target,v);else onCommit(v,m);}} isActive={()=>recording?automation!.active(target):isActive()} />
      <StripMeter strip={strip} source={meters} prefader={prefader} shadow={shadow} />
    </div>
    {reading.automated && <small className="mixer-automation" title={t('Automation controls playback. Static settings do not replace the lane.')}>{t('Automation controls playback')}<br />{colonAfter(t('Base value'))}{formatDb(strip.db)} dB</small>}
  </article>;
}
