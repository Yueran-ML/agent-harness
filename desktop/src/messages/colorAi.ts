/**
 * The words of the Effects palette of the Color page (PROTOCOL.md, "Depth Map and Relight", "Object Removal", "Face Refinement"), in
 * English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): its Effects Library and
 * the panels of the effect of a node.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.colorAi`, and its sentences (which end with one)
 * under `hint.studio.colorAi`.
 */
const entries = {
  'Effects Library': ['效果库', 'エフェクトライブラリ'],
  'A node holds one effect.': ['一个节点只放一个效果。', '1 つのノードには 1 つのエフェクトを入れられます。'],
} as const;

export type ColorAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type ColorAiSentence = Extract<ColorAiText, `${string}.`>;
export type ColorAiLabel = Exclude<ColorAiText, ColorAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<ColorAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<ColorAiLabel, string>;
const sentences = (language: Language): Record<ColorAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<ColorAiSentence, string>;

/** Its labels, as `label.studio.colorAi` of the catalogues has them. */
export const colorAiLabelsEn = labels('en');
export const colorAiLabelsZh = labels('zh');
export const colorAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.colorAi` of the catalogues has them. */
export const colorAiHintsEn = sentences('en');
export const colorAiHintsZh = sentences('zh');
export const colorAiHintsJa = sentences('ja');
