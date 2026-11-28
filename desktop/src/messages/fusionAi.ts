/**
 * The words of the nodes of the Fusion page whose planes models make (PROTOCOL.md, "Fusion's AI nodes"), in English, Chinese and
 * Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): the inspectors of Magic Mask, Depth Map,
 * Relight and Object Removal.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.fusionAi`, and its sentences (which end with one)
 * under `hint.studio.fusionAi`.
 */
const entries = {
  'Nodes of models': ['模型节点', 'モデルのノード'],
  "The node works on the picture of the clip's source.": ['这个节点作用于片段源的画面。', 'このノードはクリップのソースの画像に働きます。'],
} as const;

export type FusionAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type FusionAiSentence = Extract<FusionAiText, `${string}.`>;
export type FusionAiLabel = Exclude<FusionAiText, FusionAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<FusionAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<FusionAiLabel, string>;
const sentences = (language: Language): Record<FusionAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<FusionAiSentence, string>;

/** Its labels, as `label.studio.fusionAi` of the catalogues has them. */
export const fusionAiLabelsEn = labels('en');
export const fusionAiLabelsZh = labels('zh');
export const fusionAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.fusionAi` of the catalogues has them. */
export const fusionAiHintsEn = sentences('en');
export const fusionAiHintsZh = sentences('zh');
export const fusionAiHintsJa = sentences('ja');
