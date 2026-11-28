/**
 * The words of the AI tools of editing (PROTOCOL.md, "Smart Reframe and SmartSwitch"; "Smart bins, sound classes and beats"), in
 * English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): Smart Reframe, the
 * dialog of SmartSwitch, and the lines of the beats of a clip.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.editAi`, and its sentences (which end with one)
 * under `hint.studio.editAi`.
 */
const entries = {
  'Smart Reframe': ['智能重新构图', 'スマートリフレーム'],
  'Choose a clip of picture to reframe.': ['请选择要重新构图的画面片段。', 'リフレームするビデオクリップを選んでください。'],
} as const;

export type EditAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type EditAiSentence = Extract<EditAiText, `${string}.`>;
export type EditAiLabel = Exclude<EditAiText, EditAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<EditAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<EditAiLabel, string>;
const sentences = (language: Language): Record<EditAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<EditAiSentence, string>;

/** Its labels, as `label.studio.editAi` of the catalogues has them. */
export const editAiLabelsEn = labels('en');
export const editAiLabelsZh = labels('zh');
export const editAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.editAi` of the catalogues has them. */
export const editAiHintsEn = sentences('en');
export const editAiHintsZh = sentences('zh');
export const editAiHintsJa = sentences('ja');
