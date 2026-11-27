/**
 * The words of the Transcription window in the language of the page: its own labels and sentences (`messages/transcript.ts`, under
 * `label.studio.transcript` and `hint.studio.transcript` of the catalogues), and the few that every window says (Close, Cancel).
 */
import { useWords } from '../../app/locale';
import type { Messages } from '../../messages/en';

/** A label of the window, and a sentence of it. */
export type TranscriptLabel = keyof Messages['label']['studio']['transcript'];
export type TranscriptHint = keyof Messages['hint']['studio']['transcript'];

/** What the window says, as one thing. */
export interface TranscriptWords {
  labels: Messages['label']['studio']['transcript'];
  hints: Messages['hint']['studio']['transcript'];
  close: string;
  cancel: string;
}

/** The words of the window in the language of the page. */
export function useTranscriptWords(): TranscriptWords {
  const words = useWords();
  return { labels: words.label.studio.transcript, hints: words.hint.studio.transcript, close: words.label.close, cancel: words.label.cancel };
}

/** The language that the dialogs of the system are titled in: the one the page is written in (`<html lang>`). */
export function pageLanguage(): string {
  return typeof document === 'undefined' || document.documentElement.lang === '' ? 'en' : document.documentElement.lang;
}
