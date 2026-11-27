/**
 * The words of the AI of the Photo page (PROTOCOL.md, "Inference"): the panel of its models, where they run, and the actions that
 * select or remove with them, in English, Chinese and Japanese; each is said by its English, as the lens corrections are
 * (`messages/lens.ts`). The names of the models and of their licences are not translated.
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoAi`, and what is a sentence (which ends with one) under `hint.studio.photoAi`.
 */
const entries = {
  'AI models': ['AI 模型', 'AI モデル'],
  'Device': ['设备', 'デバイス'],
  'Installed': ['已安装', 'インストール済み'],
  'Not installed': ['未安装', '未インストール'],
  'Download': ['下载', 'ダウンロード'],
  'Import': ['导入', 'インポート'],
  'Remove model': ['移除模型', 'モデルを削除'],
  'Licence': ['许可证', 'ライセンス'],
  'This model is not installed: download it, or import its files.': [
    '这个模型还没有安装：可以下载，或者导入它的文件。',
    'このモデルはインストールされていません。ダウンロードするか、ファイルをインポートしてください。',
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
