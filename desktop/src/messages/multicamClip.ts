/**
 * The words of a multicam clip on the timeline, in English, Chinese and Japanese: each is said by its
 * English, as the words of making one are (`multicam.ts`). They are labels: none ends with a full
 * stop. They are named as DaVinci Resolve names the items of a clip's right-click menu and the
 * modes of the Multicam Viewer (Reference Manual 20, pp. 885, 896–899).
 */
const entries = {
  // The badge of a multicam clip, and the panel of the Inspector.
  'Multicam Clip': ['多机位片段', 'マルチカムクリップ'],
  'Video Angle': ['视频机位', 'ビデオアングル'],
  'Audio Angle': ['音频机位', 'オーディオアングル'],
  // The items of the right-click menu of a multicam clip (p. 899).
  'Switch Multicam Clip Angle': ['切换多机位片段机位', 'マルチカムクリップのアングルを切り替え'],
  'Video and Audio': ['视频和音频', 'ビデオとオーディオ'],
  'Video Only': ['仅视频', 'ビデオのみ'],
  'Audio Only': ['仅音频', 'オーディオのみ'],
  'Flatten Multicam Clip': ['展平多机位片段', 'マルチカムクリップをフラット化'],
  'Match Frame': ['匹配帧', 'マッチフレーム'],
} as const;

export type MulticamClipText = keyof typeof entries;
const catalogue = (language: 'en' | 'zh' | 'ja'): Record<MulticamClipText, string> => Object.fromEntries(Object.entries(entries).map(([key, value]) => [key,
  language === 'en' ? key : value[language === 'zh' ? 0 : 1]])) as Record<MulticamClipText, string>;
export const multicamClipEn = catalogue('en');
export const multicamClipZh = catalogue('zh');
export const multicamClipJa = catalogue('ja');
