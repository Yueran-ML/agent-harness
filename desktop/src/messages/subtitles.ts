/**
 * The words of the subtitles made from the sound and of their styles (PROTOCOL.md, "Subtitles from audio", "Animated subtitles"), in
 * English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): the dialogs of Create
 * Subtitles from Audio and Import Subtitles, the settings of Subtitles and Transcription, and the styles of captions.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.subtitles`, and its sentences (which end with
 * one) under `hint.studio.subtitles`.
 */
const entries = {
  'Subtitles': ['字幕', '字幕'],
  'The subtitles are made from the transcript of the sound.': ['字幕根据声音的转录生成。', '字幕はサウンドの文字起こしから作成されます。'],
} as const;

export type SubtitlesText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type SubtitlesSentence = Extract<SubtitlesText, `${string}.`>;
export type SubtitlesLabel = Exclude<SubtitlesText, SubtitlesSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<SubtitlesLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<SubtitlesLabel, string>;
const sentences = (language: Language): Record<SubtitlesSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<SubtitlesSentence, string>;

/** Its labels, as `label.studio.subtitles` of the catalogues has them. */
export const subtitlesLabelsEn = labels('en');
export const subtitlesLabelsZh = labels('zh');
export const subtitlesLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.subtitles` of the catalogues has them. */
export const subtitlesHintsEn = sentences('en');
export const subtitlesHintsZh = sentences('zh');
export const subtitlesHintsJa = sentences('ja');
