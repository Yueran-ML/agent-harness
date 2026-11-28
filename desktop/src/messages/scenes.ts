/**
 * The words of the Scene Detect window and of Detect Scene Cuts (PROTOCOL.md, "Scene cuts"), in English, Chinese and Japanese, each
 * said by its English as the jobs of photos are (`messages/photoJobs.ts`).
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.scenes`, and its sentences (which end with one)
 * under `hint.studio.scenes`.
 */
const entries = {
  'Scene Detect': ['场景检测', 'シーン検出'],
  'No cuts were found in this media.': ['这个媒体里没有找到剪切点。', 'このメディアにカットは見つかりませんでした。'],
} as const;

export type ScenesText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type ScenesSentence = Extract<ScenesText, `${string}.`>;
export type ScenesLabel = Exclude<ScenesText, ScenesSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<ScenesLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<ScenesLabel, string>;
const sentences = (language: Language): Record<ScenesSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<ScenesSentence, string>;

/** Its labels, as `label.studio.scenes` of the catalogues has them. */
export const scenesLabelsEn = labels('en');
export const scenesLabelsZh = labels('zh');
export const scenesLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.scenes` of the catalogues has them. */
export const scenesHintsEn = sentences('en');
export const scenesHintsZh = sentences('zh');
export const scenesHintsJa = sentences('ja');
