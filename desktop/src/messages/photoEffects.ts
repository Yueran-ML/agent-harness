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
  // The sliders of the tab, as Lightroom's Detail and Effects panels name them, and what the settings of the photo copy of them.
  'Luminance': ['明亮度', '輝度'],
  'Contrast': ['对比度', 'コントラスト'],
  'Color': ['颜色', 'カラー'],
  'Smoothness': ['平滑度', '滑らかさ'],
  'Style': ['样式', 'スタイル'],
  'Highlight Priority': ['高光优先', 'ハイライト優先'],
  'Color Priority': ['颜色优先', 'カラー優先'],
  'Paint Overlay': ['绘画叠加', 'ペイントオーバーレイ'],
  'Midpoint': ['中点', '中心点'],
  'Roundness': ['圆度', '丸み'],
  'Feather': ['羽化', 'ぼかし'],
  'Highlights': ['高光', 'ハイライト'],
  'Size': ['大小', 'サイズ'],
  'Roughness': ['粗糙度', '粗さ'],
  'Not set': ['未设置', '未設定'],
  'Sharpening, noise reduction, vignetting and grain': ['锐化、减少杂色、暗角和颗粒', 'シャープ、ノイズ軽減、周辺光量補正、粒子'],
  'A group that is not set shows the values that it starts from, and the first change of one of its sliders sets it.': [
    '未设置的组显示它的初始值，第一次调整其中的滑块时才会设置它。',
    '設定されていないグループには初期値が表示され、そのスライダーを初めて動かしたときに設定されます。',
  ],
  'Drag a slider, with Shift held for finer steps, or use the arrow keys. Double-click a slider or its name to set it back to where it starts.': [
    '拖动滑块（按住 Shift 可微调），或使用方向键。双击滑块或其名称可恢复初始值。',
    'スライダーをドラッグするか（Shift キーを押すと細かく調整できます）、矢印キーを使ってください。スライダーまたはその名前をダブルクリックすると初期値に戻ります。',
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
