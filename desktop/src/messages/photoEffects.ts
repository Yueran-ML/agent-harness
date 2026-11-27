/**
 * The words of the Effects tab of the Photo page (PROTOCOL.md, "Effects of photos"): Lightroom's Detail panel (sharpening and
 * noise reduction) and its Effects panel (the vignetting after the crop and the grain), in English, Chinese and Japanese, as
 * Lightroom names them in each; each is said by its English, as the lens corrections are (`messages/lens.ts`).
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoEffects`, and what is a sentence (which ends with one) under
 * `hint.studio.photoEffects`. The tab reads both as one.
 */
const entries = {
  'Effects': ['效果', '効果'],
  'Sharpening': ['锐化', 'シャープ'],
  'Noise Reduction': ['减少杂色', 'ノイズ軽減'],
  'Post-Crop Vignetting': ['裁剪后暗角', '切り抜き後の周辺光量補正'],
  'Grain': ['颗粒', '粒子'],
  'Amount': ['数量', '適用量'],
  'Radius': ['半径', '半径'],
  'Detail': ['细节', 'ディテール'],
  'Masking': ['蒙版', 'マスク'],
  'Reset effects': ['重置效果', '効果をリセット'],
  'Sharpening and noise reduction are done before the grade, and the vignette and the grain after it.': [
    '锐化和减少杂色在调色之前进行，暗角和颗粒在调色之后进行。',
    'シャープとノイズ軽減はグレードの前に、周辺光量補正と粒子はグレードの後に適用されます。',
  ],
} as const;

export type PhotoEffectsText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoEffectsSentence = Extract<PhotoEffectsText, `${string}.`>;
export type PhotoEffectsLabel = Exclude<PhotoEffectsText, PhotoEffectsSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoEffectsLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoEffectsLabel, string>;
const sentences = (language: Language): Record<PhotoEffectsSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoEffectsSentence, string>;

/** Its labels, as `label.studio.photoEffects` of the catalogues has them. */
export const photoEffectsLabelsEn = labels('en');
export const photoEffectsLabelsZh = labels('zh');
export const photoEffectsLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoEffects` of the catalogues has them. */
export const photoEffectsHintsEn = sentences('en');
export const photoEffectsHintsZh = sentences('zh');
export const photoEffectsHintsJa = sentences('ja');
