/**
 * The words of the Magic Mask palette of the Color page (PROTOCOL.md, "Magic Mask"), in English, Chinese and Japanese, each said by its
 * English as the jobs of photos are (`messages/photoJobs.ts`): its objects, its tools, its tracking and its Matte Finesse.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.magicMask`, and its sentences (which end with one)
 * under `hint.studio.magicMask`.
 */
const entries = {
  'Magic Mask': ['魔法遮罩', 'マジックマスク'],
  'Click on the viewer to add an object.': ['在检视器上单击以添加对象。', 'ビューアをクリックしてオブジェクトを追加してください。'],
} as const;

export type MagicMaskText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type MagicMaskSentence = Extract<MagicMaskText, `${string}.`>;
export type MagicMaskLabel = Exclude<MagicMaskText, MagicMaskSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<MagicMaskLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<MagicMaskLabel, string>;
const sentences = (language: Language): Record<MagicMaskSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<MagicMaskSentence, string>;

/** Its labels, as `label.studio.magicMask` of the catalogues has them. */
export const magicMaskLabelsEn = labels('en');
export const magicMaskLabelsZh = labels('zh');
export const magicMaskLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.magicMask` of the catalogues has them. */
export const magicMaskHintsEn = sentences('en');
export const magicMaskHintsZh = sentences('zh');
export const magicMaskHintsJa = sentences('ja');
