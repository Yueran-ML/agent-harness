/**
 * The words of the beauty of the Photo page (PROTOCOL.md, "Beauty of photos"): its Beauty tab, the styles of one-click beauty, its
 * items and the reshaping of faces and bodies, in English, Chinese and Japanese; each is said by its English, as the lens
 * corrections are (`messages/lens.ts`).
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoBeauty`, and what is a sentence (which ends with one) under
 * `hint.studio.photoBeauty`. The tab reads both as one.
 */
const entries = {
  'Beauty': ['美颜', '美顔'],
  'Natural': ['自然', 'ナチュラル'],
  'Refined': ['精致', 'リファイン'],
  'Strength': ['强度', '強さ'],
  'Deformation': ['变形', '変形'],
  'Deformation is copied with the settings of a photo only where it is ticked.': [
    '只有勾选时，复制照片的设置才会带上变形。',
    '写真の設定をコピーするとき、変形はチェックしたときだけ含まれます。',
  ],
} as const;

export type PhotoBeautyText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoBeautySentence = Extract<PhotoBeautyText, `${string}.`>;
export type PhotoBeautyLabel = Exclude<PhotoBeautyText, PhotoBeautySentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoBeautyLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoBeautyLabel, string>;
const sentences = (language: Language): Record<PhotoBeautySentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoBeautySentence, string>;

/** Its labels, as `label.studio.photoBeauty` of the catalogues has them. */
export const photoBeautyLabelsEn = labels('en');
export const photoBeautyLabelsZh = labels('zh');
export const photoBeautyLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoBeauty` of the catalogues has them. */
export const photoBeautyHintsEn = sentences('en');
export const photoBeautyHintsZh = sentences('zh');
export const photoBeautyHintsJa = sentences('ja');
