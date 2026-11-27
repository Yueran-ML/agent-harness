/**
 * The words of Audio Panning to Video on the viewer of the Fairlight page (PROTOCOL.md, "Audio Panning to Video"), in English, Chinese
 * and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): its Tracker Controls and its Tracker
 * Object.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.panAi`, and its sentences (which end with one)
 * under `hint.studio.panAi`.
 */
const entries = {
  'Tracker Controls': ['跟踪器控件', 'トラッカーコントロール'],
  'Choose a track of sound to write its pan.': ['请选择要写入声像的音频轨道。', 'パンを書き込むオーディオトラックを選んでください。'],
} as const;

export type PanAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PanAiSentence = Extract<PanAiText, `${string}.`>;
export type PanAiLabel = Exclude<PanAiText, PanAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PanAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PanAiLabel, string>;
const sentences = (language: Language): Record<PanAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PanAiSentence, string>;

/** Its labels, as `label.studio.panAi` of the catalogues has them. */
export const panAiLabelsEn = labels('en');
export const panAiLabelsZh = labels('zh');
export const panAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.panAi` of the catalogues has them. */
export const panAiHintsEn = sentences('en');
export const panAiHintsZh = sentences('zh');
export const panAiHintsJa = sentences('ja');
