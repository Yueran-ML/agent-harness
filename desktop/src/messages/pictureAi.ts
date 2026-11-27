/**
 * The words of the pictures that models make (PROTOCOL.md, "Speed Warp and Smooth Cut", "Super Scale and UltraNR"), in English,
 * Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): motion estimation, Smooth Cut,
 * Super Scale, the Master settings, the Motion Effects palette, the bands of what is made and the cache of AI.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.pictureAi`, and its sentences (which end with one)
 * under `hint.studio.pictureAi`.
 */
const entries = {
  'Motion Estimation': ['运动估计', 'モーション推定'],
  'On the processor this takes minutes for each second of the clip.': [
    '在处理器上，片段的每一秒都要花几分钟。', 'プロセッサーでは、クリップの 1 秒ごとに数分かかります。',
  ],
} as const;

export type PictureAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PictureAiSentence = Extract<PictureAiText, `${string}.`>;
export type PictureAiLabel = Exclude<PictureAiText, PictureAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PictureAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PictureAiLabel, string>;
const sentences = (language: Language): Record<PictureAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PictureAiSentence, string>;

/** Its labels, as `label.studio.pictureAi` of the catalogues has them. */
export const pictureAiLabelsEn = labels('en');
export const pictureAiLabelsZh = labels('zh');
export const pictureAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.pictureAi` of the catalogues has them. */
export const pictureAiHintsEn = sentences('en');
export const pictureAiHintsZh = sentences('zh');
export const pictureAiHintsJa = sentences('ja');
