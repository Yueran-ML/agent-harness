import { useEffect, useRef, useState, type RefObject } from 'react';
import { Download, FileText, KeyRound, Scale, TriangleAlert } from 'lucide-react';
import { MusicSettings, type BackgroundMusic } from '../BackgroundMusic';
import type { VideoTools, WorkflowSettings, WorkflowSettingsRead } from '../bridge';
import { called, changedBeyondKey } from '../key/form';
import type { Hello } from '../protocol';
import { sizes, type SizeId } from '../size';
import type { ThemeChoice, ThemeLook } from '../themes';
import type { GitHub } from '../useGitHub';
import type { ServiceModels } from '../useModels';
import type { Updates } from '../useUpdates';
import type { Workspace } from '../useWorkspace';
import { sayConfinement, sayPermissions } from '../words';
import { EffortPicker } from './EffortPicker';
import { AssistantPanel, type OnUnsaved } from './AssistantPanel';
import { BalanceLine } from './BalanceLine';
import { CLAVILUX_COPYRIGHT, Credits } from './Credits';
import { GitHubAccount } from './GitHubSignIn';
import { ModelPicker } from './ModelPicker';
import { PetSettings } from './PetSettings';
import { QqGroups } from './QqGroups';
import { Schedules } from './Schedules';
import { ThemeSettings } from './ThemeEditor';
import type { ThemeLibrary } from './themeLibrary';
import { effortOf, type Effort } from './effort';
import { Sheet } from './Sheet';
import { languages, useWords, type LanguageChoice } from './locale';
import { reasoningChoices, type ReasoningChoice } from './reasoning';
import { loginItemOf, onMac, type LoginItem } from './system';
import { anotherServiceChosen, presetOf, presets, servicesToSwitchTo, servicesToTell, serviceTitle } from './tell';
import { videoToolsWaiting } from './videoTools';
import { DxcSettings } from './Dxc';

/** The part of the settings that a way into them leads to. */
export type SettingsPart = 'appearance' | 'model' | 'account' | 'permissions' | 'schedules';

/** What the keyboard can be at in a part of the settings. */
const FIRST_CONTROL = 'button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])';
/** How far below the top of the sheet the head of a part may stand and still be the part that is read. */
const IN_VIEW_PX = 64;

/** A part of the settings, as the list at their side names it: its section, and the words of its head. */
interface Section {
  element: HTMLElement;
  title: string;
}

/**
 * The parts that the settings show, in their order, as they come and go (some are there only where the shell says
 * something), and the one that is read now: the last whose head has gone past the top of the sheet, or the last of all
 * once the sheet is scrolled to its end. `go` brings a part to the top, and gives the keyboard to its first control
 * where `focus` says so.
 */
function useSections(box: RefObject<HTMLDivElement | null>) {
  const [sections, setSections] = useState<Section[]>([]);
  const [current, setCurrent] = useState(0);
  // The part that was chosen in the list: it stays the one that is read while it is in view, though the sheet may not
  // scroll far enough to bring it to the top.
  const chosen = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const parts = box.current;
    if (!parts) return undefined;
    const find = () => {
      const found: Section[] = [];
      for (const child of parts.children) {
        if (!(child instanceof HTMLElement) || !child.matches('section.setting')) continue;
        const title = child.querySelector(':scope > h3')?.textContent?.trim() ?? '';
        if (title !== '') found.push({ element: child, title });
      }
      setSections(old => (old.length === found.length && old.every((one, at) => one.element === found[at].element && one.title === found[at].title)
        ? old : found));
    };
    find();
    const watch = new MutationObserver(find);
    watch.observe(parts, { childList: true, subtree: true, characterData: true });
    return () => watch.disconnect();
  }, [box]);
  useEffect(() => {
    const scroller = box.current?.closest<HTMLElement>('.sheet-body');
    if (!scroller || sections.length === 0) return undefined;
    const spy = () => {
      const { top, bottom } = scroller.getBoundingClientRect();
      let at = 0;
      // A part that is not laid out (hidden, or before any layout) has no height, and is not read.
      sections.forEach((section, index) => {
        const head = section.element.getBoundingClientRect();
        if (head.height > 0 && head.top - top <= IN_VIEW_PX) at = index;
      });
      if (scroller.scrollHeight > scroller.clientHeight && scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2) {
        at = sections.length - 1;
      }
      const pinned = chosen.current === null ? -1 : sections.findIndex(section => section.element === chosen.current);
      if (pinned >= 0) {
        const head = sections[pinned].element.getBoundingClientRect().top;
        if (head >= top - 1 && head < bottom) at = pinned;
        else chosen.current = null;
      }
      setCurrent(at);
    };
    spy();
    scroller.addEventListener('scroll', spy, { passive: true });
    return () => scroller.removeEventListener('scroll', spy);
  }, [box, sections]);
  const go = (at: number, focus: boolean) => {
    const section = sections[at];
    if (!section) return;
    chosen.current = section.element;
    setCurrent(at);
    section.element.scrollIntoView({ block: 'start' });
    if (focus) section.element.querySelector<HTMLElement>(FIRST_CONTROL)?.focus({ preventScroll: true });
  };
  return { sections, current: Math.min(current, Math.max(0, sections.length - 1)), go };
}

export function Settings({
  workspace, part, theme, onTheme, themeLibrary, onThemePreview, size, onSize, language, onLanguage, shownLanguage, reasoning, onReasoning,
  playOpening, onPlayOpening, onPlayNow,
  tellMe, onTellMe, music, github, models, updates, checkingUpdates, onCheckingUpdates, skipped, onSkip, onOpen, onChooseModel,
  onSwitchService, onChooseEffort, onCommand, notKept, videoTools, onOpenScheduled, onClose,
}: {
  workspace: Workspace;
  part: SettingsPart;
  theme: ThemeChoice;
  onTheme: (theme: ThemeChoice) => void;
  /** The themes of the user's own. */
  themeLibrary: ThemeLibrary;
  /** Show a theme that is being made on the whole window, or stop showing it with null. */
  onThemePreview: (look: ThemeLook | null) => void;
  size: SizeId;
  onSize: (size: SizeId) => void;
  language: LanguageChoice;
  onLanguage: (language: LanguageChoice) => void;
  /** The language of the words that are shown, as a page names it. */
  shownLanguage: string;
  /** The language that the model reasons in, as the user chose it. */
  reasoning: ReasoningChoice;
  onReasoning: (reasoning: ReasoningChoice) => void;
  playOpening: boolean;
  onPlayOpening: (play: boolean) => void;
  onPlayNow: () => void;
  tellMe: boolean;
  onTellMe: (tell: boolean) => void;
  music: BackgroundMusic;
  github: GitHub;
  /** The models of the services, as the page knows them. */
  models: ServiceModels;
  /** Newer versions of the application, as the page knows them. */
  updates: Updates;
  /** Whether the application looks for a newer version by itself. */
  checkingUpdates: boolean;
  onCheckingUpdates: (checking: boolean) => void;
  /** The version that the user said not to be told of. */
  skipped: string | null;
  onSkip: (version: string) => void;
  /** Open a page of the web in the browser of the system. */
  onOpen: (url: string) => void;
  /** Have the service process ask another model. */
  onChooseModel: (model: string) => void;
  /** Have Clavilux go on with a model of another service that is set up. Without it only the models of the service in use are offered. */
  onSwitchService?: (service: string, model: string) => void;
  /** Have the model think as hard as another level says. */
  onChooseEffort: (effort: Effort) => void;
  /** Give a command to the service. A change that widens what the task may do is confirmed first. */
  onCommand: (line: string) => void;
  /** What is said of a model or a level that was chosen and is in use, and could not be kept. */
  notKept: string | null;
  /**
   * Whether the agent of a project may use the tools of video and photo, as the shell keeps it, and what changes it. Without
   * it, as where the shell does not say, the part is not there.
   */
  videoTools?: VideoTools & { onChoose: (on: boolean) => void };
  /** Open the conversation of the last run of a task that runs at set times, in the folder of the task. */
  onOpenScheduled?: (session: string, cwd: string) => void;
  onClose: () => void;
}) {
  const words = useWords();
  const { status, hello } = workspace;
  const running = status?.status === 'running';
  const commands = hello?.commands ?? [];
  const off = running || workspace.loading || !workspace.connected || workspace.sending || status?.status === 'stopped';
  const canModel = commands.some(command => command.name === 'model');
  const canPermissions = commands.some(command => command.name === 'permissions');
  // The list of models can be looked at while Clavilux is at work. A model is chosen at rest.
  const modelChoice = workspace.loading || !workspace.connected || status?.status === 'stopped' || !canModel ? 'off'
    : running || workspace.sending ? 'busy' : 'free';
  // How hard the model thinks, where the program tells of the levels and takes the command.
  const thinking = workspace.mode === 'mock' || !commands.some(command => command.name === 'effort') ? null
    : effortOf(status?.model);
  const effortChoice = workspace.loading || !workspace.connected || status?.status === 'stopped' ? 'off'
    : running || workspace.sending ? 'busy' : 'free';
  const services = workspace.services;
  // The greeting of the service process that ran when something was stored that it does not
  // know of: another address, model or window for its service. One that is started later does.
  // A key alone is no such thing: the process looks for the key with every request.
  const [storedUnder, setStoredUnder] = useState<Hello | null | undefined>(undefined);
  // What was stored is in use once the service process is started again: it talks to another
  // service than the one that is chosen, or more than a key was stored for its own.
  const stored = (storedUnder !== undefined && storedUnder === hello)
    || anotherServiceChosen(services, status?.model.provider);
  const [settingUp, setSettingUp] = useState(false);
  // What the page knows when the window of the key is closed, which is later than when it was opened.
  const latest = useRef(workspace);
  latest.current = workspace;
  const setUp = async (service: string | null) => {
    setSettingUp(true);
    try {
      const before = services;
      const after = await workspace.setUpService(service, shownLanguage);
      if (after === null || !changedBeyondKey(before, after.listed, inUse)) return;
      // The service process reads what was stored when it starts. Without a project none runs,
      // and the next one reads it.
      const now = latest.current;
      if (!now.hasProject) return;
      // Where nothing is under way, it is started again at once, at the task that is open. A
      // turn is not cut off: the note offers the new start for when it has ended.
      if (now.status?.status === 'running' || now.loading || now.sending || now.approval !== null) setStoredUnder(hello);
      else void now.reconnect();
    } finally {
      setSettingUp(false);
    }
  };
  const { inUse, known } = servicesToTell(services, status?.model.provider);
  const keyFrom = (service: { key: string; key_env: string | null }) => (service.key_env === null ? words.label.key.from.notNeeded
    : service.key === 'environment' ? words.label.key.from.environment
      : service.key === 'stored' ? words.label.key.from.stored
        : service.key === 'stored-for-another-address' ? words.label.key.from.storedElsewhere
          : words.label.key.from.none);

  // The settings open at the part that was asked for, and the keyboard begins there too: not at the
  // top of the sheet, where the dialog put it, which Tab would go on from.
  const start = useRef<HTMLElement>(null);
  useEffect(() => {
    start.current?.scrollIntoView({ block: 'start' });
    if (part !== 'appearance') start.current?.querySelector<HTMLElement>(FIRST_CONTROL)?.focus({ preventScroll: true });
    const parts = partsBox.current;
    if (!parts || !start.current || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => start.current?.scrollIntoView({ block: 'start' }));
    const watch = () => { for (const section of parts.children) observer.observe(section); };
    watch();
    const additions = new MutationObserver(watch);
    additions.observe(parts, { childList: true });
    const stop = () => {
      observer.disconnect();
      additions.disconnect();
      for (const type of ['pointerdown', 'wheel', 'keydown']) document.removeEventListener(type, stop, true);
    };
    for (const type of ['pointerdown', 'wheel', 'keydown']) document.addEventListener(type, stop, true);
    return stop;
  }, []);
  const at = (name: SettingsPart) => (part === name ? start : undefined);
  // The list of the parts, at their side, or above them as a list to choose from where the sheet is narrow.
  const partsBox = useRef<HTMLDivElement>(null);
  const { sections, current: reading, go } = useSections(partsBox);

  const { about, found } = updates;
  // Whether the application starts with the system, where the shell can say. Where it cannot, as
  // in a replay, nothing is offered.
  const [zoom, setZoom] = useState<{ chosen: number; actual: number } | null>(null);
  const adjustZoom = (change?: -1 | 0 | 1) => {
    void window.clavilux?.zoom?.(change).then(setZoom).catch(workspace.fail);
  };
  useEffect(() => {
    const update = () => adjustZoom();
    update();
    window.addEventListener('resize', update);
    return () => window.removeEventListener('resize', update);
  }, []);
  const [loginItem, setLoginItem] = useState<LoginItem | null>(null);
  useEffect(() => {
    void (async () => {
      try {
        setLoginItem(loginItemOf(await window.clavilux!.loginItem()));
      } catch { /* The shell says nothing of it, and nothing is offered. */ }
    })();
  }, []);
  const startWithSystem = async (on: boolean) => {
    try {
      setLoginItem(loginItemOf(await window.clavilux!.setLoginItem(on)));
    } catch (problem) {
      workspace.fail(problem);
    }
  };
  const mode = status?.sandbox?.mode ?? null;
  const policy = status?.approval ?? null;
  const current = presetOf(mode, policy);
  const confinement = status?.sandbox ? sayConfinement(words, status.sandbox.strength) : null;

  // The forms that save only by their button and have changes that are not saved, by name, each with
  // what saves them. Done, Esc and the cross ask about them before the settings are closed.
  const unsaved = useRef(new Map<string, () => Promise<boolean>>());
  const unsavedIn = (name: string): OnUnsaved => (save) => {
    if (save === null) unsaved.current.delete(name);
    else unsaved.current.set(name, save);
  };
  const [leaving, setLeaving] = useState<'asking' | 'saving' | null>(null);
  const destination = useRef(onClose);
  const leave = (next: () => void) => {
    destination.current = next;
    if (unsaved.current.size > 0) setLeaving('asking');
    else next();
  };
  const close = () => leave(onClose);
  // Each form is saved. Where one is not, the settings stay open, at what it says of it.
  const saveAndClose = async () => {
    setLeaving('saving');
    let failed: string | undefined;
    for (const [name, save] of [...unsaved.current]) {
      try {
        if (!await save()) failed ??= name;
      } catch (problem) {
        workspace.fail(problem);
        failed ??= name;
      }
    }
    if (!failed) return destination.current();
    setLeaving(null);
    const target = failed === 'groupNames' ? 'qq' : failed === 'workflows' ? 'workflow-settings' : failed;
    requestAnimationFrame(() => {
      const index = sections.findIndex(part => part.element.dataset.test === target);
      if (index >= 0) go(index, true);
    });
  };

  return <><Sheet
    title={words.label.settings}
    onClose={close}
    wide={920}
    navigation={<div className="settings-nav-narrow">
        {/* Choosing with the arrows of a list that is closed changes it at once: the keyboard stays in it. */}
        <select
          className="field"
          aria-label={words.label.settingsSections}
          value={sections.length > 0 ? reading : ''}
          onChange={event => go(Number(event.target.value), false)}
          data-test="settings-nav-select"
        >
          {sections.map((section, index) => <option key={index} value={index}>{section.title}</option>)}
        </select>
      </div>}
    foot={<button type="button" className="btn btn-main" onClick={close} data-test="settings-done">{words.label.done}</button>}
  >
    <div className="settings-layout"><div className="settings-grid">
    <nav className="settings-nav" aria-label={words.label.settingsSections} data-test="settings-nav">
      <ul>
        {sections.map((section, index) => <li key={index}>
          <button
            type="button"
            aria-current={index === reading ? 'true' : undefined}
            onClick={() => go(index, true)}
            data-test="settings-nav-item"
          >
            {section.title}
          </button>
        </li>)}
      </ul>
    </nav>
    <div className="settings-parts" ref={partsBox}>
    {workspace.error && <p className="caption" style={{ position: 'sticky', top: 0, zIndex: 2, background: 'Canvas', color: 'CanvasText' }} role="alert" data-tone="warn">{words.hint.requestFailed} {workspace.error}</p>}
    {(workspace.approval || workspace.runQuestions.length > 0) && <button role="alert" type="button" className="btn"
      style={{ position: 'sticky', top: 0, zIndex: 1 }} onClick={close}>{words.label.notice.consent}</button>}
    <section className="setting" ref={at('appearance')} data-test="theme">
      <h3>{words.label.appearance}</h3>
      {zoom && <div className="setting-row">
        <span>{words.hint.zoomWindow} {Math.round(zoom.actual * 100)}%
          {zoom.actual !== zoom.chosen && ' (' + Math.round(zoom.chosen * 100) + '%)'}</span>
        <button className="btn" type="button" onClick={() => adjustZoom(-1)}>−</button>
        <button className="btn" type="button" onClick={() => adjustZoom(0)}>100%</button>
        <button className="btn" type="button" onClick={() => adjustZoom(1)}>+</button>
      </div>}
      <ThemeSettings onUnsaved={unsavedIn('theme')} theme={theme} onTheme={onTheme} library={themeLibrary} onPreview={onThemePreview} language={shownLanguage} />
      <div className="setting-row">
        <label className="setting-name" htmlFor="setting-language">{words.label.language}</label>
        <select
          id="setting-language"
          className="field"
          value={language}
          onChange={event => onLanguage(event.target.value as LanguageChoice)}
          data-test="language"
        >
          <option value="system">{words.label.languageSystem}</option>
          {languages.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
        </select>
      </div>
      <div className="setting-row">
        <span className="setting-name" id="setting-size">{words.label.typeSize}</span>
        <div className="segments" role="group" aria-labelledby="setting-size">
          {sizes.map(id => <button
            type="button"
            key={id}
            aria-pressed={size === id}
            onClick={() => onSize(id)}
            data-test={`size-${id}`}
          >
            {words.label.typeSizes[id]}
          </button>)}
        </div>
      </div>
    </section>

    <section className="setting" ref={at('model')}>
      <h3>{words.label.model}</h3>
      {running && <p className="caption">{words.hint.settingsWhenIdle}</p>}
      {status?.model.provider && status.model.model && <ModelPicker
        provider={status.model.provider}
        model={status.model.model}
        services={services}
        models={models.of(status.model.provider)}
        choice={modelChoice}
        replay={workspace.mode === 'mock'}
        placement="down"
        onOpen={() => models.freshen(status.model.provider)}
        onAsk={() => void models.ask(status.model.provider)}
        onChoose={onChooseModel}
        switching={onSwitchService && {
          services: servicesToSwitchTo(services, status.model.provider),
          models: models.of,
          onShow: models.freshen,
          onAsk: service => void models.ask(service),
          onSwitch: onSwitchService,
        }}
      />}
      {thinking && <EffortPicker
        effort={thinking.effort}
        efforts={thinking.efforts}
        choice={effortChoice}
        placement="down"
        onChoose={onChooseEffort}
      />}
      {status && <p className="caption" data-test="model-service">{serviceTitle(status.model.provider, services)}</p>}
      <div className="setting-row">
        <div className="setting-grow">
          <label className="setting-name" htmlFor="setting-reasoning-language">{words.label.reasoningLanguage}</label>
          <p className="caption">{words.hint.reasoningLanguage}</p>
        </div>
        <select
          id="setting-reasoning-language"
          className="field"
          value={reasoning}
          onChange={event => onReasoning(event.target.value as ReasoningChoice)}
          data-test="reasoning-language"
        >
          {reasoningChoices.map(choice => <option key={choice} value={choice}>{words.label.reasoningLanguages[choice]}</option>)}
        </select>
      </div>
      {notKept && <div className="callout" data-tone="bad" role="alert" data-test="model-not-kept">
        <TriangleAlert size={15} aria-hidden="true" />
        <div className="callout-words"><p>{notKept}</p></div>
      </div>}

      <div className="overline services-title">{words.label.key.title}</div>
      {known.length > 0 && <ul className="services" data-test="services">
        {known.map(service => <li key={service.name}>
          <span className="service-name">{called(service)}</span>
          {service.name === inUse && <span className="count">{words.label.key.inUse}</span>}
          {/* A service of the user's own is known by its name, so where it is stands beside it. */}
          {service.own && <span className="caption mono service-at" title={service.base_url}>{service.base_url}</span>}
          <span className="caption service-key" data-key={service.key}>{keyFrom(service)}</span>
        </li>)}
      </ul>}
      {services === null && <p className="caption">{workspace.mode === 'mock' ? words.hint.key.unavailable
        : workspace.checkingServices ? words.hint.work.loadingServices : words.hint.work.servicesFailed}
        {workspace.mode !== 'mock' && !workspace.checkingServices && <button className="btn" type="button"
          onClick={() => void workspace.refreshServices()}>{words.actions.retry}</button>}
      </p>}
      {inUse !== null && workspace.mode !== 'mock' && <BalanceLine key={inUse} service={inUse} />}
      <div className="setting-row">
        <button
          type="button"
          className="btn"
          disabled={services === null} aria-disabled={settingUp || services === null}
          onClick={() => { if (!settingUp) void setUp(inUse); }}
          data-test="set-up-service"
        >
          <KeyRound size={14} aria-hidden="true" />{words.label.key.setUp}
        </button>
      </div>
      {stored && <div className="setting-row" data-test="stored-note">
        <p className="caption setting-grow">{words.hint.key.restart}</p>
        <button type="button" className="btn" disabled={workspace.serviceBusy || running || workspace.loading || !!workspace.approval} onClick={() => void workspace.reconnect()}>
          {words.label.restart}
        </button>
      </div>}
    </section>

    <section className="setting" ref={at('account')} data-test="account">
      <h3>{words.label.account}</h3>
      <GitHubAccount github={github} onOpen={onOpen} />
    </section>

    <section className="setting" data-test="feishu">
      <h3>{words.label.feishu.title}</h3>
      <AssistantPanel kind="feishu" language={shownLanguage} onOpen={onOpen} onUnsaved={unsavedIn('feishu')} />
    </section>

    <section className="setting" data-test="wecom">
      <h3>{words.label.wecom.title}</h3>
      <AssistantPanel kind="wecom" language={shownLanguage} onOpen={onOpen} onUnsaved={unsavedIn('wecom')} />
    </section>

    <section className="setting" data-test="qq">
      <h3>{words.label.qq.title}</h3>
      <AssistantPanel kind="qq" language={shownLanguage} onOpen={onOpen} onUnsaved={unsavedIn('qq')} />
      <QqGroups onUnsaved={unsavedIn('groupNames')} />
    </section>

    <Schedules workspace={workspace} language={shownLanguage} sectionRef={at('schedules')} onUnsaved={unsavedIn('schedules')}
      onOpenRun={onOpenScheduled && ((session, cwd) => leave(() => onOpenScheduled(session, cwd)))} />

    <PetSettings />

    <WorkflowSettingsPart workspace={workspace} onUnsaved={unsavedIn('workflows')} />

    {videoTools && <section className="setting" data-test="video-tools-setting">
      <h3>{words.label.work.videoTools.title}</h3>
      <div className="setting-row">
        <label className="check">
          <input
            type="checkbox"
            checked={videoTools.on}
            disabled={workspace.serviceBusy || running || workspace.loading || !!workspace.approval}
            onChange={event => videoTools.onChoose(event.target.checked)}
            data-test="video-tools-on"
          />
          {words.label.work.videoTools.allow}
        </label>
      </div>
      <p className="caption">{words.hint.work.videoTools.about} {words.hint.work.videoContext}
        {(workspace.serviceBusy || running) && ' ' + words.hint.settingsWhenIdle}</p>
      {/* The service of the project that runs was started otherwise. It is started again at once where nothing is under way. */}
      {videoToolsWaiting(videoTools) && <div className="setting-row" data-test="video-tools-restart">
        <p className="caption setting-grow">{words.hint.work.videoTools.restart}</p>
        <button type="button" className="btn" disabled={workspace.serviceBusy || running || workspace.loading || !!workspace.approval} onClick={() => void workspace.reconnect()}>
          {words.label.restart}
        </button>
      </div>}
    </section>}

    <section className="setting"><h3>MCP</h3><p className="caption">{words.hint.configureMcp}</p></section>
    <DxcSettings onLink={onOpen} />

    <section className="setting" ref={at('permissions')}>
      <h3>{words.label.permissions}</h3>
      {workspace.chat ? <p className="caption">{words.hint.justChat}</p> : <>
      <p className="caption">{words.hint.accessScope}</p>
      {!!status?.grants?.length && <div>
        <strong>{words.hint.taskGrants}</strong>
        <ul>{status.grants.map((grant, i) => <li key={i}><code>{grant.tool} {grant.target}</code></li>)}</ul>
        <button className="btn" type="button" disabled={running}
          onClick={() => void workspace.revokeGrants().catch(workspace.fail)}>{words.hint.revokeGrants}</button>
      </div>}
      <p className="caption">{words.hint.permissionScope} {!workspace.hasProject && words.hint.openForPermissions}</p>
      {running && <p className="caption">{words.hint.settingsWhenIdle}</p>}
      {/* What holds now, also where it is none of the three below. */}
      {status && !current && <p className="setting-now">{sayPermissions(words, mode, policy)}</p>}
      <div className="choices" role="group" aria-label={words.label.permissions}>
        {presets.map(preset => <button
          type="button"
          key={preset.id}
          className="choice"
          aria-pressed={current === preset.id}
          disabled={off || !canPermissions}
          data-tone={preset.id === 'full-access' ? 'warn' : undefined}
          onClick={() => { if (current !== preset.id) onCommand(`/permissions ${preset.id}`); }}
          data-test={`preset-${preset.id}`}
        >
          <span className="choice-mark" aria-hidden="true" />
          <span className="choice-words">
            <strong>{words.label.presets[preset.name]}</strong>
            <span>{sayPermissions(words, preset.mode, preset.policy)}</span>
          </span>
        </button>)}
      </div>
      {confinement && <p className="caption">{confinement}</p>}
      </>}
    </section>

    <section className="setting">
      <h3>{words.label.openingAndMusic}</h3>
      <div className="setting-row">
        <label className="check">
          <input type="checkbox" checked={playOpening} onChange={event => onPlayOpening(event.target.checked)} data-test="play-opening" />
          {words.label.playOpening}
        </label>
        <button type="button" className="btn" disabled={running || workspace.loading || workspace.approval !== null} onClick={() => leave(onPlayNow)}>
          {words.label.playOpeningNow}
        </button>
      </div>
      <MusicSettings music={music} />
    </section>

    <section className="setting">
      <h3>{words.label.notices}</h3>
      <div className="setting-row">
        <label className="check">
          <input type="checkbox" checked={tellMe} onChange={event => onTellMe(event.target.checked)} data-test="tell-me" />
          {words.label.tellMe}
        </label>
      </div>
      <p className="caption">{words.hint.tellMe}</p>
    </section>

    {loginItem?.offered && <section className="setting" data-test="login-item">
      <h3>{words.label.startup}</h3>
      <div className="setting-row">
        <label className="check">
          <input type="checkbox" checked={loginItem.on} onChange={event => void startWithSystem(event.target.checked)} data-test="login-item-on" />
          {onMac() ? words.label.loginItemMac : words.label.loginItem}
        </label>
      </div>
      <p className="caption">{onMac() ? words.hint.loginItemMac : words.hint.loginItem}</p>
      {loginItem.approval && <p className="caption" data-tone="warn" role="status" data-test="login-item-approval">
        {words.hint.loginItemApproval}
      </p>}
    </section>}

    <section className="setting" data-test="updates">
      <h3>{words.label.updates.title}</h3>
      {about && <p className="setting-now" data-test="desktop-version">{words.hint.updates.version(about.version)}</p>}
      {about && !about.checks && <p className="caption">{words.hint.updates.fromSource}</p>}
      {about?.checks && <>
        <div className="setting-row">
          <p className="caption setting-grow" role="status" data-test="update-state">
            {updates.asking ? words.hint.updates.asking
              : found === null ? ''
                : found.newer ? words.hint.updates.newer(found.newer.version)
                  : found.failure ? words.hint.updates.failed[found.failure] : words.hint.updates.newest}
          </p>
          {!updates.asking && found?.newer && <>
            <button type="button" className="btn btn-main" onClick={() => onOpen(found.newer!.page)} data-test="update-open">
              <Download size={14} aria-hidden="true" />{words.label.updates.open}
            </button>
            {found.newer.version !== skipped && <button
              type="button"
              className="btn btn-quiet"
              onClick={() => onSkip(found.newer!.version)}
              data-test="update-skip"
            >
              {words.label.updates.skip}
            </button>}
          </>}
        </div>
        {/* A version that was found stays offered. That the last look failed is said beneath it. */}
        {!updates.asking && found?.newer && found.failure && <p className="caption" data-test="update-failed">
          {words.hint.updates.failed[found.failure]}
        </p>}
        <div className="setting-row">
          <label className="check setting-grow">
            <input type="checkbox" checked={checkingUpdates} onChange={event => onCheckingUpdates(event.target.checked)} data-test="check-updates" />
            {words.label.updates.checking}
          </label>
          <button type="button" className="btn" disabled={updates.asking} onClick={updates.checkNow} data-test="check-now">
            {words.label.updates.now}
          </button>
        </div>
        <p className="caption">{words.hint.updates.sent}</p>
      </>}
    </section>

    <section className="setting" data-test="about">
      <h3>{words.label.about}</h3>
      {hello && <p className="setting-now">{words.hint.about(hello.server.version, hello.protocol)}</p>}
      <p className="caption">
        {!workspace.connected ? words.hint.serviceEnded
          : workspace.mode === 'mock' ? words.hint.replay : words.hint.connectedService}
      </p>
      {hello && <p className="caption mono setting-path">{hello.cwd}</p>}
      <div className="setting-row">
        <button type="button" className="btn" disabled={workspace.serviceBusy || running || workspace.loading || !!workspace.approval} onClick={() => void workspace.reconnect()}>
          {words.label.restart}
        </button>
        {/* Where the service process writes what goes wrong. The shell shows the file in its folder. */}
        {window.clavilux && <button type="button" className="btn btn-quiet" onClick={workspace.showLog} data-test="about-log">
          <FileText size={14} aria-hidden="true" />{words.label.showLog}
        </button>}
      </div>
      {window.clavilux && <p className="caption">{words.hint.logKept}</p>}
      {/* Clavilux's own licence, and in a package the folder of the licences of all that it brings, which the shell opens. */}
      <p className="caption" data-test="about-licence">{`${CLAVILUX_COPYRIGHT}. `}{words.hint.ownLicence}</p>
      {window.clavilux && about?.licences && <>
        <p className="caption mono setting-path" data-test="about-licences-folder">{about.licences}</p>
        <div className="setting-row">
          <button
            type="button"
            className="btn btn-quiet"
            onClick={() => void window.clavilux!.openLicences().catch(workspace.fail)}
            data-test="about-licences"
          >
            <Scale size={14} aria-hidden="true" />{words.label.openLicences}
          </button>
        </div>
        <p className="caption">{words.hint.licencesKept}</p>
      </>}
    </section>

    {/* What the application is made with, after what it is: what the package says it brings. */}
    <Credits onOpen={onOpen} bundled={about?.bundled ?? null} />
    </div>
    </div></div>
  </Sheet>
  {leaving !== null && <Sheet
    title={words.label.unsavedSettings.title}
    onClose={() => { if (leaving === 'asking') setLeaving(null); }}
    foot={<>
      <button type="button" className="btn" data-first disabled={leaving === 'saving'} onClick={() => setLeaving(null)} data-test="unsaved-keep">
        {words.label.unsavedSettings.keepEditing}
      </button>
      <button type="button" className="btn btn-bad" disabled={leaving === 'saving'} onClick={() => destination.current()} data-test="unsaved-discard">
        {words.label.unsavedSettings.discard}
      </button>
      <button type="button" className="btn btn-main" disabled={leaving === 'saving'} onClick={() => void saveAndClose()} data-test="unsaved-save">
        {words.label.unsavedSettings.save}
      </button>
    </>}
  >
    <p role="status" data-test="unsaved-ask">{leaving === 'saving' ? words.hint.key.saving : words.hint.unsavedSettings}</p>
  </Sheet>}
  </>;
}

/** The fields of the settings of workflows as the page edits them: what the user wrote, and the two switches. */
interface WorkflowForm {
  enabled: boolean;
  keyword: boolean;
  heavy: string;
  quiet: string;
  caps: string;
  taskCaps: string;
  tokens: string;
  services: string;
  guideline: string;
  concurrent: string;
}
type WorkflowField = Exclude<keyof WorkflowForm, 'enabled' | 'keyword'>;

const QUIET_HOURS = /^([01][0-9]|2[0-3]):([0-5][0-9])-([01][0-9]|2[0-3]):([0-5][0-9])$/;
const PRINTABLE = /^[\p{L}\p{M}\p{N}\p{P}\p{S} ]+$/u;
// An amount with as many places after the point as the shell and the service take, such as 0.125 from a file written by hand.
const AMOUNT_LINE = /^([A-Za-z][A-Za-z0-9_]{0,15})\s+([0-9]{1,10}(?:\.[0-9]+)?)$/;
const SERVICE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
/** The lines of a field that say something, without the blanks around them. */
const linesOf = (text: string) => text.split('\n').map(line => line.trim()).filter(line => line !== '');
const amountsText = (amounts: Record<string, number> | undefined) =>
  Object.entries(amounts ?? {}).map(([currency, amount]) => `${currency} ${amount}`).join('\n');

/** The fields for settings as the file holds them. A setting that it leaves out is an empty field: the program's own. */
function workflowFormOf(settings: WorkflowSettings): WorkflowForm {
  return {
    enabled: settings.enabled ?? true,
    keyword: settings.keyword ?? true,
    heavy: (settings.heavy ?? []).join('\n'),
    quiet: settings.quiet_hours ?? '',
    caps: amountsText(settings.caps),
    taskCaps: amountsText(settings.task_caps),
    tokens: settings.fallback_tokens?.toString() ?? '',
    services: (settings.allowed_services ?? []).join('\n'),
    guideline: settings.guideline?.toString() ?? '',
    concurrent: settings.concurrent?.toString() ?? '',
  };
}

/**
 * The settings that the fields say, checked as the shell checks them, or the fields whose values cannot be used. An empty field
 * leaves its setting out, so that the program's own applies.
 */
function workflowSettingsOf(form: WorkflowForm): { settings: WorkflowSettings | null; wrong: Set<WorkflowField> } {
  const wrong = new Set<WorkflowField>();
  const settings: WorkflowSettings = { enabled: form.enabled, keyword: form.keyword };
  const heavy = linesOf(form.heavy);
  if (heavy.length > 64 || heavy.some(line => line.length > 200 || !PRINTABLE.test(line))) wrong.add('heavy');
  else if (heavy.length > 0) settings.heavy = heavy;
  const quiet = form.quiet.trim();
  const hours = QUIET_HOURS.exec(quiet);
  if (quiet !== '' && (hours === null || (hours[1] === hours[3] && hours[2] === hours[4]))) wrong.add('quiet');
  else if (quiet !== '') settings.quiet_hours = quiet;
  const amounts = (field: 'caps' | 'taskCaps'): Record<string, number> | undefined => {
    const lines = linesOf(form[field]);
    const found: Record<string, number> = {};
    for (const line of lines) {
      const parts = AMOUNT_LINE.exec(line);
      const amount = parts === null ? Number.NaN : Number(parts[2]);
      // An amount so small that it is written with an exponent is one that YAML reads as text, which the shell refuses.
      if (parts === null || Object.hasOwn(found, parts[1]) || !(amount <= 1e9) || /e/i.test(String(amount)) || lines.length > 16) {
        wrong.add(field);
        return undefined;
      }
      found[parts[1]] = amount;
    }
    return lines.length > 0 ? found : undefined;
  };
  const caps = amounts('caps');
  if (caps !== undefined) settings.caps = caps;
  const taskCaps = amounts('taskCaps');
  if (taskCaps !== undefined) settings.task_caps = taskCaps;
  const services = linesOf(form.services);
  if (services.length > 64 || services.some(line => !SERVICE.test(line))) wrong.add('services');
  else if (services.length > 0) settings.allowed_services = services;
  const whole = (field: 'tokens' | 'guideline' | 'concurrent', most: number): number | undefined => {
    const text = form[field].trim();
    if (text === '') return undefined;
    const value = /^[0-9]{1,10}$/.test(text) ? Number(text) : Number.NaN;
    if (!(value >= 1 && value <= most)) wrong.add(field);
    return value;
  };
  const tokens = whole('tokens', 1e9);
  if (tokens !== undefined) settings.fallback_tokens = tokens;
  const guideline = whole('guideline', 1000);
  if (guideline !== undefined) settings.guideline = guideline;
  const concurrent = whole('concurrent', 1000);
  if (concurrent !== undefined) settings.concurrent = concurrent;
  return { settings: wrong.size > 0 ? null : settings, wrong };
}

/**
 * The part of the settings for workflows. They are kept in a file of the home of the program, which the service reads when
 * it starts: what is saved here counts from the next start. A file that was not written here is not shown or written over.
 * Without the shell, as in a replay, there is no part for them.
 */
export function WorkflowSettingsPart({ workspace, onUnsaved }: {
  workspace: Workspace;
  /** Told whether the fields were changed and not saved. */
  onUnsaved?: OnUnsaved;
}) {
  const words = useWords();
  const said = words.label.workflows;
  const told = words.hint.workflows;
  const bridge = window.clavilux?.workflowSettings ? window.clavilux : undefined;
  const [read, setRead] = useState<WorkflowSettingsRead | null>(null);
  const [form, setForm] = useState<WorkflowForm | null>(null);
  const [wrong, setWrong] = useState<ReadonlySet<WorkflowField>>(new Set());
  const [saved, setSaved] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  // Whether the fields were changed since they were read or saved, and what saves them as they are now.
  const [edited, setEdited] = useState(false);
  const saving = useRef<() => Promise<boolean>>(async () => false);
  useEffect(() => {
    if (!onUnsaved || !edited) return undefined;
    onUnsaved(() => saving.current());
    return () => onUnsaved(null);
  });
  useEffect(() => {
    if (!bridge) return;
    void bridge.workflowSettings().then((found) => {
      setRead(found);
      if (found.state !== 'other') setForm(workflowFormOf(found.settings));
    }).catch((problem: unknown) => setFailed(problem instanceof Error ? problem.message : String(problem)));
  }, [bridge]);
  if (!bridge || (read === null && failed === null)) return null;

  const change = <K extends keyof WorkflowForm>(name: K, value: WorkflowForm[K]) => {
    setForm(now => (now === null ? now : { ...now, [name]: value }));
    setSaved(false);
    setEdited(true);
  };
  /** Save the fields as they are. Says whether they were saved. */
  const save = async (): Promise<boolean> => {
    if (form === null) return false;
    const { settings, wrong: found } = workflowSettingsOf(form);
    setWrong(found);
    setFailed(null);
    setSaved(false);
    if (settings === null) return false;
    try {
      const after = await bridge.setWorkflowSettings(settings);
      setRead(after);
      setForm(workflowFormOf(after.settings));
      setSaved(true);
      setEdited(false);
      return true;
    } catch (problem) {
      setFailed(problem instanceof Error ? problem.message : String(problem));
      return false;
    }
  };
  saving.current = save;
  const text = (name: WorkflowField, label: string, options: { lines?: boolean; placeholder?: string; hint?: string }) => <>
    <label className="setting-name" htmlFor={`workflow-${name}`}>{label}</label>
    {options.lines
      ? <textarea
        id={`workflow-${name}`} className="field work-prompt" rows={3} value={form?.[name] ?? ''} placeholder={options.placeholder}
        aria-invalid={wrong.has(name) || undefined} onChange={event => change(name, event.target.value)} data-test={`workflow-${name}`}
      />
      : <input
        id={`workflow-${name}`} className="field" value={form?.[name] ?? ''} placeholder={options.placeholder}
        aria-invalid={wrong.has(name) || undefined} onChange={event => change(name, event.target.value)} data-test={`workflow-${name}`}
      />}
    {options.hint && <p className="caption">{options.hint}</p>}
  </>;

  return <section className="setting" data-test="workflow-settings">
    <h3>{said.Workflows}</h3>
    <p className="caption">{told['Clavilux reads these settings when it starts, so a change counts from the next start.']}</p>
    {read?.state === 'other' && <>
      <p className="caption" data-tone="warn" data-test="workflow-other">
        {told['This file was not written by these settings, or cannot be read, so it is not changed here. Change it in a text editor, or delete it to use these settings.']}
      </p>
      <p className="mono caption">{read.file}</p>
    </>}
    {form !== null && <div className="work-form" data-test="workflow-form">
      <div className="setting-row">
        <label className="check">
          <input type="checkbox" checked={form.enabled} onChange={event => change('enabled', event.target.checked)} data-test="workflow-enabled" />
          {said['Use workflows']}
        </label>
        <label className="check">
          <input type="checkbox" checked={form.keyword} onChange={event => change('keyword', event.target.checked)} data-test="workflow-keyword" />
          {said['Ultracode by its keyword']}
        </label>
      </div>
      <p className="caption">{told['Writing ultracode in a task turns Ultracode on for that task.']}</p>
      {text('heavy', said['Heavy commands'], {
        lines: true, placeholder: 'make *',
        hint: told['One pattern a line, written as in a rule of the shell, such as make *. Workflow agents run such commands one at a time.'],
      })}
      {text('quiet', said['Quiet hours'], {
        placeholder: '23:00-08:00',
        hint: told['Written as 23:00-08:00 in local time. No workflow agent begins in these hours, and those at work go on.'],
      })}
      {text('caps', said['Spend cap'], { lines: true, placeholder: 'USD 20' })}
      {text('taskCaps', said['Task spend cap'], {
        lines: true, placeholder: 'USD 20', hint: told["One currency and amount a line, such as USD 20. Left empty, the program's own applies."],
      })}
      <p className="caption">{words.hint.workflowLimits}</p>
      {text('tokens', said['Token ceiling'], { placeholder: '1000000' })}
      {text('services', said['Allowed services'], {
        lines: true, hint: told['One service a line. Besides the service of the conversation, a script may give its agents these.'],
      })}
      {text('guideline', said['Usual number of agents'], { placeholder: '10' })}
      {text('concurrent', said['Agents at once in a run'], {})}
      {read !== null && read.state !== 'other' && <p className="mono caption" data-test="workflow-file">{read.file}</p>}
      <div className="setting-row">
        <button type="button" className="btn" onClick={() => void save()} data-test="workflow-save">{said.Save}</button>
      </div>
    </div>}
    {wrong.size > 0 && <p className="caption" data-tone="warn" role="alert" data-test="workflow-wrong">{told['The marked values cannot be used.']}</p>}
    {failed && <p className="caption" data-tone="warn" role="alert" data-test="workflow-failed">{words.hint.requestFailed} {failed}</p>}
    {saved && <div className="setting-row" data-test="workflow-saved">
      <p className="caption setting-grow">{told['The settings were saved. They count from the next start of Clavilux.']}</p>
      {workspace.hasProject && <button
        type="button" className="btn" disabled={workspace.status?.status === 'running' || workspace.loading}
        onClick={() => void workspace.reconnect()} data-test="workflow-restart"
      >
        {words.label.restart}
      </button>}
    </div>}
  </section>;
}
