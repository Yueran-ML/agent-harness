/**
 * The words of the Transcription window (PROTOCOL.md, "Transcripts"), in English, Chinese and Japanese, each said by its English as the
 * jobs of photos are (`messages/photoJobs.ts`): the window, its words, its speakers and what it says of a clip with no transcript.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.transcript`, and its sentences (which end with
 * one) under `hint.studio.transcript`.
 */
const entries = {
  'Transcription': ['转录', '文字起こし'],
  'Transcription Pending': ['等待转录', '文字起こし待ち'],
  'This clip has no transcript yet.': ['这个片段还没有转录。', 'このクリップにはまだ文字起こしがありません。'],
} as const;

export type TranscriptText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type TranscriptSentence = Extract<TranscriptText, `${string}.`>;
export type TranscriptLabel = Exclude<TranscriptText, TranscriptSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<TranscriptLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<TranscriptLabel, string>;
const sentences = (language: Language): Record<TranscriptSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<TranscriptSentence, string>;

/** Its labels, as `label.studio.transcript` of the catalogues has them. */
export const transcriptLabelsEn = labels('en');
export const transcriptLabelsZh = labels('zh');
export const transcriptLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.transcript` of the catalogues has them. */
export const transcriptHintsEn = sentences('en');
export const transcriptHintsZh = sentences('zh');
export const transcriptHintsJa = sentences('ja');
