/**
 * W3-11's part of the words of the tools of the Photo page (spec of 2026-11-27 §17.3, §17.4): the options bar beyond what W1-14
 * named, the Select menu with its Modify and Color Range dialogs. W1-14 makes this table (its tools, options, keys and the
 * missing-pixels hint): at the merge these entries go at the end of W1-14's `entries`, and the frame below is W1-14's as it is.
 */
const entries = {
  // W3-11: the options bar (what a brush paints into, the ratio of a marquee, the source of a healing brush or a clone stamp).
  'Paint into': ['绘制到', '描画先'],
  'Width': ['宽度', '幅'],
  'Height': ['高度', '高さ'],
  'Clear source': ['清除源', 'ソースをクリア'],
  // W3-11: the Select menu of the Photo page's bar, as Photoshop names its items.
  'Select': ['选择', '選択範囲'],
  'All': ['全部', 'すべてを選択'],
  'Deselect': ['取消选择', '選択を解除'],
  'Inverse': ['反选', '選択範囲を反転'],
  'Modify': ['修改', '選択範囲を変更'],
  'Expand': ['扩展', '拡張'],
  'Contract': ['收缩', '縮小'],
  'Color Range': ['色彩范围', '色域指定'],
  'Load Selection from Layer': ['从图层载入选区', 'レイヤーから選択範囲を読み込む'],
  'Transparency': ['透明度', '透明部分'],
  'Layer via Copy': ['通过拷贝的图层', 'コピーしたレイヤー'],
  'Layer via Cut': ['通过剪切的图层', 'カットしたレイヤー'],
  'Copy Merged': ['合并拷贝', '結合部分をコピー'],
  // W3-11: the dialogs of Modify, each titled by what it does, with the pixels it is asked.
  'Expand Selection': ['扩展选区', '選択範囲を拡張'],
  'Contract Selection': ['收缩选区', '選択範囲を縮小'],
  'Feather Selection': ['羽化选区', '選択範囲をぼかす'],
  'Smooth Selection': ['平滑选区', '選択範囲を滑らかに'],
  'Expand by': ['扩展量', '拡張量'],
  'Contract by': ['收缩量', '縮小量'],
  'Feather radius': ['羽化半径', 'ぼかしの半径'],
  'Sample radius': ['取样半径', 'サンプル半径'],
  'pixels': ['像素', 'ピクセル'],
  // W3-11: what the Color Range dialog says of its picker.
  'Click or drag on the photo to take the colors to select.': [
    '在照片上单击或拖动，取样要选择的颜色。',
    '写真をクリックまたはドラッグして、選択する色を取得します。',
  ],
} as const;

export type PhotoToolsText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoToolsSentence = Extract<PhotoToolsText, `${string}.`>;
export type PhotoToolsLabel = Exclude<PhotoToolsText, PhotoToolsSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoToolsLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoToolsLabel, string>;
const sentences = (language: Language): Record<PhotoToolsSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoToolsSentence, string>;

/** Its labels, as `label.studio.photoTools` of the catalogues has them. */
export const photoToolsLabelsEn = labels('en');
export const photoToolsLabelsZh = labels('zh');
export const photoToolsLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoTools` of the catalogues has them. */
export const photoToolsHintsEn = sentences('en');
export const photoToolsHintsZh = sentences('zh');
export const photoToolsHintsJa = sentences('ja');
