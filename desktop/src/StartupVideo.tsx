import { useCallback, useEffect, useRef, useState, type MouseEvent } from 'react';
import { ArrowRight, Play, RotateCcw, Volume2, VolumeX } from 'lucide-react';
import { keyOf } from './app/keys';
import { useWords } from './app/locale';
import { openingKey } from './app/opening';
import { drawOpening, OPENING_SECONDS, REVEAL_SECONDS } from './app/opening-scene';
import { useOverlay } from './app/overlay';
import './StartupVideo.css';

/**
 * Where the opening stands: waiting to be played, playing, still playing with the name come up,
 * at its last frame, or unable to draw.
 */
type Playback = 'waiting' | 'playing' | 'revealing' | 'finished' | 'failed';

/** The longest step a frame takes the scene forward: a window that was put away does not skip it. */
const LONGEST_STEP = 0.25;

/**
 * The opening: a scene drawn as it plays (app/opening-scene.ts), then the name of the application,
 * which is the way in. Any key or a click leaves it; with less motion asked for, it shows its last
 * frame and does not move.
 */
export function StartupVideo({ onComplete, hasBackgroundMusic, muted, onMutedChange }: {
  onComplete: () => void;
  hasBackgroundMusic: boolean;
  muted: boolean;
  onMutedChange: (muted: boolean) => void;
}) {
  const words = useWords();
  // The opening lies over the whole window.
  useOverlay();
  const sound = muted ? words.label.unmute : words.label.mute;
  const container = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const entryButton = useRef<HTMLButtonElement>(null);
  const completed = useRef(false);
  // Where the scene is, in seconds.
  const time = useRef(0);
  const [reducedMotion, setReducedMotion] = useState(() => matchMedia('(prefers-reduced-motion: reduce)').matches);
  const [playback, setPlayback] = useState<Playback>(() => reducedMotion ? 'finished' : document.visibilityState === 'hidden' ? 'waiting' : 'playing');
  const showEntry = playback === 'revealing' || playback === 'finished' || playback === 'failed';
  const running = playback === 'playing' || playback === 'revealing';

  /** Draw the scene where it is; false, and the opening is given up, where the canvas cannot be drawn on. */
  const draw = useCallback(() => {
    const element = canvas.current;
    if (!element) return false;
    const context = element.getContext('2d');
    if (!context) {
      setPlayback('failed');
      return false;
    }
    const scale = Math.min(window.devicePixelRatio || 1, 2);
    const [width, height] = [element.clientWidth || window.innerWidth, element.clientHeight || window.innerHeight];
    const [pixelsWide, pixelsHigh] = [Math.round(width * scale), Math.round(height * scale)];
    if (element.width !== pixelsWide) element.width = pixelsWide;
    if (element.height !== pixelsHigh) element.height = pixelsHigh;
    drawOpening(context, width, height, time.current, scale);
    return true;
  }, []);

  const finish = useCallback(() => {
    time.current = OPENING_SECONDS;
    setPlayback(current => current === 'failed' ? current : 'finished');
    draw();
  }, [draw]);

  const complete = useCallback(() => {
    if (completed.current) return;
    completed.current = true;
    onComplete();
  }, [onComplete]);

  const play = useCallback(() => {
    if (completed.current) return;
    time.current = 0;
    container.current?.focus();
    setPlayback(current => current === 'failed' ? current : 'playing');
  }, []);

  useEffect(() => {
    container.current?.focus();
    const preference = matchMedia('(prefers-reduced-motion: reduce)');
    const changed = () => setReducedMotion(preference.matches);
    preference.addEventListener('change', changed);
    return () => preference.removeEventListener('change', changed);
  }, []);

  // It plays at once, unless less motion is asked for, or the window is not on the screen: then it
  // waits, and plays when the window comes, or when it is asked to.
  useEffect(() => {
    if (reducedMotion) {
      finish();
      return;
    }
    if (document.visibilityState !== 'hidden') {
      play();
      return;
    }
    draw();
    const shown = () => {
      if (document.visibilityState !== 'hidden') setPlayback(current => {
        if (current !== 'waiting') return current;
        time.current = 0;
        return 'playing';
      });
    };
    document.addEventListener('visibilitychange', shown);
    return () => document.removeEventListener('visibilitychange', shown);
  }, [draw, finish, play, reducedMotion]);

  // The scene goes forward frame by frame while it plays.
  useEffect(() => {
    if (!running) return;
    let last: number | null = null;
    let frame = requestAnimationFrame(function step(now) {
      const elapsed = last === null ? 0 : Math.min((now - last) / 1000, LONGEST_STEP);
      last = now;
      time.current = Math.min(time.current + elapsed, OPENING_SECONDS);
      if (!draw()) return;
      if (time.current >= OPENING_SECONDS) {
        setPlayback(current => current === 'failed' ? current : 'finished');
        return;
      }
      if (time.current >= REVEAL_SECONDS) setPlayback(current => current === 'playing' ? 'revealing' : current);
      frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  }, [draw, running]);

  // Standing still, it is drawn again when the window changes its size.
  useEffect(() => {
    if (running) return;
    window.addEventListener('resize', draw);
    return () => window.removeEventListener('resize', draw);
  }, [draw, running]);

  useEffect(() => {
    if (playback === 'finished' || playback === 'failed') entryButton.current?.focus();
  }, [playback]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      const place = showEntry ? 'end' : playback === 'waiting' ? 'waiting' : 'film';
      const action = openingKey(keyOf(event), place, event.target instanceof HTMLButtonElement);
      if (action !== null) {
        event.preventDefault();
        event.stopPropagation();
        if (action === 'play') play();
        else complete();
      } else if (event.key === 'Tab') {
        const buttons = [
          ...document.querySelectorAll<HTMLButtonElement>('[data-startup-control] button:not(:disabled)'),
          ...(container.current?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? []),
        ];
        if (!buttons.length) return;
        event.preventDefault();
        const current = buttons.indexOf(document.activeElement as HTMLButtonElement);
        const next = current < 0 ? (event.shiftKey ? buttons.length - 1 : 0)
          : (current + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length;
        buttons[next].focus();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [complete, play, playback, showEntry]);

  // A click leaves the opening as a key does, unless it is a click on one of its controls.
  const onClick = (event: MouseEvent<HTMLDivElement>) => {
    if (!(event.target as Element).closest('button')) complete();
  };

  return <div ref={container} className={`startup-video${showEntry ? ' startup-video-finished' : ''}`}
    role="dialog" aria-label={words.label.opening.name} tabIndex={-1} onClick={onClick} data-playback={playback}>
    <canvas ref={canvas} className="startup-video-scene" aria-hidden="true" />
    {showEntry ? <div className="startup-video-entry">
      {playback === 'failed' && <p className="startup-video-error" role="status">{words.hint.openingUnavailable}</p>}
      <button ref={entryButton} className="startup-video-enter" onClick={complete}>Clavilux</button>
      <span className="startup-entry-rule" aria-hidden="true" />
      <div className="startup-entry-actions">
        <span className="startup-entry-hint">{words.label.opening.begin}</span>
        {playback !== 'failed' && <button className="startup-video-replay" onClick={play}>
          <RotateCcw size={12} />{words.label.opening.again}
        </button>}
        {hasBackgroundMusic && <button className="startup-video-entry-sound" aria-label={sound} title={sound} onClick={() => onMutedChange(!muted)}>
          {muted ? <VolumeX size={15} /> : <Volume2 size={15} />}
        </button>}
      </div>
    </div> : playback === 'waiting' && <div className="startup-video-center">
      <button className="startup-video-play" onClick={play}><Play size={20} fill="currentColor" />{words.label.opening.play}<kbd>Enter</kbd></button>
    </div>}
    {!showEntry && <div className="startup-video-controls">
      {hasBackgroundMusic && <button className="startup-video-sound" aria-label={sound}
        onClick={() => onMutedChange(!muted)}>
        {muted ? <VolumeX size={18} /> : <Volume2 size={18} />}<span>{muted ? words.label.soundOff : words.label.soundOn}</span>
      </button>}
      <span className="startup-video-hint">{words.label.opening.anyKey}</span>
      <button className="startup-video-skip" onClick={complete}>{words.label.opening.skip} <ArrowRight size={16} /></button>
    </div>}
  </div>;
}
