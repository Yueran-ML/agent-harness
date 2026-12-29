/**
 * The words of the Scene Detect window and of the dialog of Detect Scene Cuts in the language of the page: their own labels and
 * sentences (`messages/scenes.ts`, under `label.studio.scenes` and `hint.studio.scenes` of the catalogues), those of the video jobs
 * that they show (`messages/videoAi.ts`), and the few that every window says (Close, Cancel, Download).
 */
import { useWords } from '../../app/locale';
import type { Messages } from '../../messages/en';
import type { ScenesLabel, ScenesSentence } from '../../messages/scenes';

/** What the window and the dialog say, as one thing. */
export interface SceneWords {
  labels: Readonly<Record<ScenesLabel, string>>;
  hints: Readonly<Record<ScenesSentence, string>>;
  /** The words of the video jobs: their kinds, stages and outcomes, and the sentence of each reason. */
  jobLabels: Messages['label']['studio']['videoAi'];
  jobHints: Messages['hint']['studio']['videoAi'];
  close: string;
  cancel: string;
  download: string;
}

/** The words of the window and the dialog in the language of a catalogue. */
export function sceneWordsOf(words: Messages): SceneWords {
  return {
    labels: words.label.studio.scenes, hints: words.hint.studio.scenes, jobLabels: words.label.studio.videoAi,
    jobHints: words.hint.studio.videoAi, close: words.label.close, cancel: words.label.cancel, download: words.label.studio.photoAi.Download,
  };
}

/** The words of the window and the dialog in the language of the page. */
export function useSceneWords(): SceneWords {
  return sceneWordsOf(useWords());
}

/** Words that take a count, with the count in the place of `{n}`. */
export function counted(text: string, count: number): string {
  if (count === 1) {
    if (text === '{n} cuts') return '1 cut';
    if (text === '{n} cuts were made.') return '1 cut was made.';
    if (text === '{n} clips were added to the media pool.') return '1 clip was added to the media pool.';
  }
  return text.replace('{n}', String(count));
}

/** The language that the dialogs of the system are titled in: the one the page is written in (`<html lang>`). */
export function pageLanguage(): string {
  return typeof document === 'undefined' || document.documentElement.lang === '' ? 'en' : document.documentElement.lang;
}
