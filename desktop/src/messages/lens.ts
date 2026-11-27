/**
 * The words of the lens corrections of the Photo tab (photo plan P10), in English, Chinese and
 * Japanese: each is said by its English, as the panel of HDR Vivid is (`messages/vivid.ts`). The
 * names of Lensfun and of DNG, and the names of the profiles of the database, are not translated.
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names
 * something (a label, which ends without a full stop) under `label.studio.lens`, and what is a
 * sentence (which ends with one) under `hint.studio.lens`. The section reads both as one.
 */
const entries = {
  'Lens corrections': ['镜头校正', 'レンズ補正'],
  'Lens profile': ['镜头配置文件', 'レンズプロファイル'],
  'Automatic': ['自动', '自動'],
  'None': ['无', 'なし'],
  'Profile found': ['找到的配置文件', '見つかったプロファイル'],
  'Profile corrections': ['配置文件校正', 'プロファイル補正'],
  'Distortion': ['畸变', 'ゆがみ'],
  'Chromatic aberration': ['色差', '色収差'],
  'Vignetting': ['暗角', '周辺光量'],
  'Manual': ['手动', '手動'],
  'Transform': ['变换', '変形'],
  'Vertical': ['垂直', '垂直方向'],
  'Horizontal': ['水平', '水平方向'],
  'Rotate': ['旋转', '回転'],
  'Aspect': ['长宽比', '縦横比'],
  'Scale': ['缩放', '拡大・縮小'],
  'Reset lens corrections': ['重置镜头校正', 'レンズ補正をリセット'],
  // Constrain Crop and Upright, under the Transform; what the settings of the photo copy of the lens.
  'Constrain crop': ['限制裁剪', '切り抜きを制限'],
  'Upright': ['Upright 校正', 'Upright 補正'],
  'Off': ['关闭', 'オフ'],
  'Auto': ['自动', '自動'],
  'Level': ['水平', '水平方向'],
  'Full': ['完全', 'フル'],
  'Profile, manual corrections and Transform': ['配置文件、手动校正和变换', 'プロファイル、手動補正、変形'],
  // What a change of the lens, or a turn of the crop tool, does to the painted layers of a version.
  'Painted layers, masks and the selection stay where they are while the picture under them moves.': [
    '绘制的图层、蒙版和选区会留在原处，而它们下方的画面会移动。',
    '描画したレイヤー、マスク、選択範囲はその場所に残り、その下の画像だけが移動します。',
  ],
  // What the file of the photo says, which finds the profile.
  'From the file': ['文件信息', 'ファイルの情報'],
  'Camera': ['相机', 'カメラ'],
  'Lens': ['镜头', 'レンズ'],
  'Focal length': ['焦距', '焦点距離'],
  'Aperture': ['光圈', '絞り値'],
  'Focus distance': ['对焦距离', '撮影距離'],
  'Not in the file': ['文件中没有', 'ファイルに記載なし'],
  // What the profile in use is, said under the choice of profile.
  'No lens profile database is installed, so no profile can be found.': [
    '没有安装镜头配置文件数据库，因此找不到配置文件。',
    'レンズプロファイルのデータベースがインストールされていないため、プロファイルは見つかりません。',
  ],
  'No profile was found for this lens.': ['没有找到这支镜头的配置文件。', 'このレンズのプロファイルは見つかりませんでした。'],
  'The corrections that the DNG file holds are used.': ['使用 DNG 文件自带的校正。', 'DNG ファイルに含まれる補正を使用します。'],
  'What the file says of the lens could not be read.': ['无法读取文件中的镜头信息。', 'ファイルのレンズ情報を読み取れませんでした。'],
  'Drag a slider, with Shift held for finer steps, or use the arrow keys. Double-click a slider or its name to set it back to where it starts.': [
    '拖动滑块（按住 Shift 可微调），或使用方向键。双击滑块或其名称可恢复初始值。',
    'スライダーをドラッグするか（Shift キーを押すと細かく調整できます）、矢印キーを使ってください。スライダーまたはその名前をダブルクリックすると初期値に戻ります。',
  ],
} as const;

export type LensText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type LensSentence = Extract<LensText, `${string}.`>;
export type LensLabel = Exclude<LensText, LensSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<LensLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<LensLabel, string>;
const sentences = (language: Language): Record<LensSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<LensSentence, string>;

/** Its labels, as `label.studio.lens` of the catalogues has them. */
export const lensLabelsEn = labels('en');
export const lensLabelsZh = labels('zh');
export const lensLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.lens` of the catalogues has them. */
export const lensHintsEn = sentences('en');
export const lensHintsZh = sentences('zh');
export const lensHintsJa = sentences('ja');
