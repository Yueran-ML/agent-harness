/**
 * The words of the panel of HDR Vivid, in English, Chinese and Japanese: each is said by its
 * English, as the catalogue of the Fairlight page is (`messages/fairlight.ts`). The names of the
 * parameters of the syntax (`m_p`, `K1`, `TH`, `Delta`, `MB`) are the standard's, and are never
 * translated.
 *
 * The name of the feature is fixed: "HDR Vivid metadata (uncertified)". The metadata was checked
 * as a bitstream alone, on no HDR Vivid display, and the panel says so; it shows no logo of
 * HDR Vivid, whose name and mark are the UHD World Association's.
 */
import { useCallback } from 'react';
import { useWords } from '../../../app/locale';
import { ja } from '../../../messages/ja';
import { zhCN } from '../../../messages/zh-CN';
import { refusalText } from '../../inspector/refusal';

const entries = {
  'HDR Vivid metadata (uncertified)': ['HDR Vivid 元数据（未经认证）', 'HDR Vivid メタデータ（未認証）'],
  'Only the bitstream is checked here: no HDR Vivid display was used.': [
    '这里只核对码流，没有在 HDR Vivid 显示设备上验证过。',
    'ここで確認しているのはビットストリームのみで、HDR Vivid 対応ディスプレイでは検証していません。',
  ],
  'Write HDR Vivid metadata': ['写入 HDR Vivid 元数据', 'HDR Vivid メタデータを書き込む'],
  'Statistics': ['统计量', '統計量'],
  'Per frame': ['逐帧', 'フレームごと'],
  'Per scene': ['按场景', 'シーンごと'],
  'Per scene draws the film once more before it is written.': ['按场景统计会在写入前先把全片多渲染一遍。', 'シーンごとの統計では、書き出しの前に全体をもう一度レンダリングします。'],
  'Curve': ['曲线', 'カーブ'],
  "Display's own": ['由显示设备决定', 'ディスプレイに任せる'],
  'Base': ['基础曲线', 'ベースカーブ'],
  'Custom': ['自定义', 'カスタム'],
  'Target displays': ['目标显示设备', 'ターゲットディスプレイ'],
  'Display': ['显示设备', 'ディスプレイ'],
  'Peak': ['峰值亮度', 'ピーク輝度'],
  'Add display': ['添加显示设备', 'ディスプレイを追加'],
  'Remove display': ['移除显示设备', 'ディスプレイを削除'],
  'Base curve': ['基础曲线', 'ベースカーブ'],
  'No base curve: the display makes its own.': ['未设置基础曲线：由显示设备自行生成。', 'ベースカーブなし：ディスプレイが自動で生成します。'],
  'Remove base curve': ['移除基础曲线', 'ベースカーブを削除'],
  'Reset to reference': ['重置为参考曲线', '基準カーブに戻す'],
  'Copy from the first set': ['从第一组复制', '最初のセットからコピー'],
  'Splines': ['三次样条', '3 次スプライン'],
  'Spline': ['样条', 'スプライン'],
  'Add spline': ['添加样条', 'スプラインを追加'],
  'Remove spline': ['移除样条', 'スプラインを削除'],
  'Mode': ['模式', 'モード'],
  'Adjustment mode': ['调整模式', '調整モード'],
  'Strength': ['强度', '強度'],
  'Slope': ['斜率', '傾き'],
  'Offset': ['偏移', 'オフセット'],
  'Maximum of the frame': ['本帧最大值', 'フレームの最大値'],
  'Saturation gains': ['饱和度增益', '彩度ゲイン'],
  'Gain': ['增益', 'ゲイン'],
  'Add gain': ['添加增益', 'ゲインを追加'],
  'Remove gain': ['移除增益', 'ゲインを削除'],
  'Code': ['码值', 'コード値'],
  'Tone mapping curves': ['色调映射曲线', 'トーンマッピングカーブ'],
  'Input': ['输入', '入力'],
  'Output': ['输出', '出力'],
  'Reference': ['参考', '基準'],
  'Minimum': ['最小', '最小'],
  'Average': ['平均', '平均'],
  'Maximum': ['最大', '最大'],
  'Variance': ['离散度', '分散'],
  'Frame light': ['本帧亮度', 'フレームの輝度'],
  'Scene': ['场景', 'シーン'],
  'Frames': ['帧', 'フレーム'],
  'Measured at': ['测量尺寸', '測定サイズ'],
  'Measuring': ['正在测量', '測定中'],
  'Only the base curve is drawn: the splines that a display adds are not.': [
    '图中只画基础曲线，不含显示设备叠加的样条部分。',
    '表示されるのはベースカーブのみで、ディスプレイが追加するスプラインは含まれません。',
  ],
  'A set for SDR is checked and not drawn.': ['SDR 参数组只做校验，不绘制曲线。', 'SDR 用のセットは検証のみ行い、カーブは描画しません。'],
  'The preview is not available.': ['预览不可用。', 'プレビューを利用できません。'],
} as const;

export type VividText = keyof typeof entries;

const catalogue = (language: 'en' | 'zh' | 'ja'): Record<VividText, string> => Object.fromEntries(Object.entries(entries).map(([key, value]) => [key,
  language === 'en' ? key : value[language === 'zh' ? 0 : 1]])) as Record<VividText, string>;
export const vividEn = catalogue('en');
export const vividZh = catalogue('zh');
export const vividJa = catalogue('ja');

/**
 * The words of the panel in the language in use. The panel stands by itself until the Deliver
 * page mounts it, so its words are not yet in the catalogues of the interface: the language is
 * told by which of those catalogues is in use.
 */
export function useVividText() {
  const words = useWords();
  const text = words === zhCN ? vividZh : words === ja ? vividJa : vividEn;
  return useCallback((key: VividText) => text[key], [text]);
}

/** A failure of the preview as it is shown: the sentence for the engine's refusal in the reader's language, never a bare `String(error)`. */
export function useVividFailure() {
  const words = useWords().hint.studio;
  return useCallback((error: unknown) => {
    console.warn('[hdr vivid]', error);
    return refusalText(error, words);
  }, [words]);
}
