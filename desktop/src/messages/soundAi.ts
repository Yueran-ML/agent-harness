/**
 * The words of the sound by models (PROTOCOL.md, "Stems", "Dialogue Leveler and Dialogue Matcher", "Audio Assistant and Music Editor"),
 * in English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): the Track FX of a
 * strip, the sound of a clip, and the AI Audio Assistant, the Dialogue Matcher and the Music Editor.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.soundAi`, and its sentences (which end with one)
 * under `hint.studio.soundAi`.
 */
const entries = {
  'Voice Isolation': ['人声隔离', 'ボイスアイソレーション'],
  'The sound is analysed before it plays this way.': ['声音要先分析，之后才会这样播放。', 'この再生のために、サウンドを先に分析します。'],
} as const;

export type SoundAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type SoundAiSentence = Extract<SoundAiText, `${string}.`>;
export type SoundAiLabel = Exclude<SoundAiText, SoundAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<SoundAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<SoundAiLabel, string>;
const sentences = (language: Language): Record<SoundAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<SoundAiSentence, string>;

/** Its labels, as `label.studio.soundAi` of the catalogues has them. */
export const soundAiLabelsEn = labels('en');
export const soundAiLabelsZh = labels('zh');
export const soundAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.soundAi` of the catalogues has them. */
export const soundAiHintsEn = sentences('en');
export const soundAiHintsZh = sentences('zh');
export const soundAiHintsJa = sentences('ja');
