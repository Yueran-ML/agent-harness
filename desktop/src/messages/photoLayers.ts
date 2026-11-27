/**
 * The words of the layers of the Photo page (PROTOCOL.md, "Layers of photos"): its Layers panel, the kinds of layers, their masks,
 * and the names that a tool or a job gives a layer that it makes, in English, Chinese and Japanese; each is said by its English, as
 * the lens corrections are (`messages/lens.ts`).
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoLayers`, and what is a sentence (which ends with one) under
 * `hint.studio.photoLayers`. The panel reads both as one.
 */
const entries = {
  'Layers': ['图层', 'レイヤー'],
  // The kinds of layers, as the panel names them.
  'Grade': ['调色', 'グレード'],
  'Pixel layer': ['像素图层', 'ピクセルレイヤー'],
  'Adjustment layer': ['调整图层', '調整レイヤー'],
  'Smoothing layer': ['磨皮图层', 'スムージングレイヤー'],
  'Liquify layer': ['液化图层', 'ゆがみレイヤー'],
  'Beauty layer': ['美颜图层', '美顔レイヤー'],
  'Reshape layer': ['塑形图层', 'リシェイプレイヤー'],
  'Mask': ['蒙版', 'マスク'],
  // The names that a tool or a job gives a layer that it makes.
  'Layer': ['图层', 'レイヤー'],
  'Retouch': ['修饰', 'レタッチ'],
  'Liquify': ['液化', 'ゆがみ'],
  'Flattened': ['拼合', '統合'],
  'The grade layer is where the grade of this version is done: the layers below it are graded, and those above it are not.': [
    '调色图层是这个版本调色的位置：它下面的图层会被调色，上面的图层不会。',
    'グレードレイヤーは、このバージョンのグレードが行われる位置です。その下のレイヤーはグレードされ、上のレイヤーはグレードされません。',
  ],
} as const;

export type PhotoLayersText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoLayersSentence = Extract<PhotoLayersText, `${string}.`>;
export type PhotoLayersLabel = Exclude<PhotoLayersText, PhotoLayersSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoLayersLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoLayersLabel, string>;
const sentences = (language: Language): Record<PhotoLayersSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoLayersSentence, string>;

/** Its labels, as `label.studio.photoLayers` of the catalogues has them. */
export const photoLayersLabelsEn = labels('en');
export const photoLayersLabelsZh = labels('zh');
export const photoLayersLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoLayers` of the catalogues has them. */
export const photoLayersHintsEn = sentences('en');
export const photoLayersHintsZh = sentences('zh');
export const photoLayersHintsJa = sentences('ja');
