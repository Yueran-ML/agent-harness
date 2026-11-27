/**
 * W3-11's part of the words of the AI of the Photo page (spec of 2026-11-27 §17.3, §17.4): the AI selections of the options bar
 * (the parts of people, the object and the sky by a click), Remove (AI), and Super Resolution in the photo menu with what it says
 * of a photo too large or of camera raw. W1-02 makes this table and W2-05 fills it with the AI models panel: at the merge these
 * entries go at the end of their `entries`, and the frame below is W1-02's as it is.
 */
const entries = {
  // W3-11: the parts of a person that Select People selects (§11 `people`).
  'Person': ['整个人物', '人物全体'],
  'Face skin': ['面部皮肤', '顔の肌'],
  'Body skin': ['身体皮肤', '体の肌'],
  'Hair': ['头发', '髪'],
  'Clothes': ['衣服', '衣服'],
  'Others': ['其他', 'その他'],
  'Background': ['背景', '背景'],
  // W3-11: the AI selections that bind the AI select tool, and AI remove of the selection.
  'Object by a click': ['点选对象', 'クリックでオブジェクトを選択'],
  'Sky by a click': ['点选天空', 'クリックで空を選択'],
  'Remove (AI)': ['移除（AI）', '削除（AI）'],
  // W3-11: Super Resolution in the photo menu, and what it says where the result would be too large or the photo is camera raw.
  'Super Resolution ×2': ['超分辨率 ×2', 'スーパー解像度 ×2'],
  'Super Resolution ×4': ['超分辨率 ×4', 'スーパー解像度 ×4'],
  'At most ×2 fits this photo.': ['这张照片最多只能放大到 2 倍。', 'この写真は 2 倍までしか拡大できません。'],
  'Neither ×2 nor ×4 fits this photo.': ['这张照片放大 2 倍或 4 倍都会超出尺寸上限。', 'この写真は 2 倍にも 4 倍にも拡大できません。'],
  'Highlights brighter than white are clipped in the enlarged photo.': [
    '放大后的照片会截去比白色更亮的高光。',
    '拡大した写真では、白より明るいハイライトがクリップされます。',
  ],
} as const;

export type PhotoAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoAiSentence = Extract<PhotoAiText, `${string}.`>;
export type PhotoAiLabel = Exclude<PhotoAiText, PhotoAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoAiLabel, string>;
const sentences = (language: Language): Record<PhotoAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoAiSentence, string>;

/** Its labels, as `label.studio.photoAi` of the catalogues has them. */
export const photoAiLabelsEn = labels('en');
export const photoAiLabelsZh = labels('zh');
export const photoAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoAi` of the catalogues has them. */
export const photoAiHintsEn = sentences('en');
export const photoAiHintsZh = sentences('zh');
export const photoAiHintsJa = sentences('ja');
