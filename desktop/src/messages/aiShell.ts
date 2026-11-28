/**
 * The few words of the frame of the AI tools of video that no table of the video AI round holds (spec of 2026-11-28 §17.4: a work
 * package that needs a word of a table that another fills puts it in its own): the names of two panels of the Project Settings, the
 * item of the Fairlight viewer's tools menu that shows the controls of Audio Panning to Video, and why Scene Cut Detector waits. In
 * English, Chinese and Japanese, each said by its English, as the jobs of video are (`messages/videoAi.ts`).
 *
 * The catalogues do not hold this table yet (their sub-tables are wired by the round's package of words alone): the page reads it
 * through `studio/ai/shellWords.ts`, in the language of the catalogue in use, until it is wired under `label.studio.aiShell` and
 * `hint.studio.aiShell` beside `videoAi`.
 */
const entries = {
  // The panels of the Project Settings that the AI tools of video add (Reference Manual 20, pp. 139, 161).
  'Master Settings': ['主设置', 'マスター設定'],
  'Subtitles and Transcription': ['字幕和转录', '字幕と文字起こし'],
  // The tools menu of the Fairlight viewer (p. 3900).
  'Show Tracker Controls': ['显示跟踪器控件', 'トラッカーコントロールを表示'],
  'Load a clip in the viewer to find its scene cuts.': [
    '先在检视器里载入一个片段，才能检测它的场景剪切点。', 'シーンカットを検出するには、ビューアにクリップを読み込んでください。',
  ],
} as const;

export type AiShellText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type AiShellSentence = Extract<AiShellText, `${string}.`>;
export type AiShellLabel = Exclude<AiShellText, AiShellSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<AiShellLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<AiShellLabel, string>;
const sentences = (language: Language): Record<AiShellSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<AiShellSentence, string>;

/** Its labels, as `label.studio.aiShell` of the catalogues will have them. */
export const aiShellLabelsEn = labels('en');
export const aiShellLabelsZh = labels('zh');
export const aiShellLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.aiShell` of the catalogues will have them. */
export const aiShellHintsEn = sentences('en');
export const aiShellHintsZh = sentences('zh');
export const aiShellHintsJa = sentences('ja');
