/**
 * The words of the tools of the Photo page (the photo tiers, spec of 2026-11-27 §17.3), in English, Chinese and Japanese: the
 * names of the tools and of their options, the tabs that the layers and the beauty items have on the page, the keys of the tools,
 * and what the viewer says of pixels that cannot be read. Each is said by its English, as the lens corrections are
 * (`messages/lens.ts`); the names of the keys (Ctrl, Shift, Esc, Enter) are not translated.
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoTools`, and what is a sentence (which ends with one) under
 * `hint.studio.photoTools`.
 */
const entries = {
  // The tools, as Photoshop names them (spec §7.7).
  'Brush': ['画笔', 'ブラシ'],
  'Eraser': ['橡皮擦', '消しゴム'],
  'Fill': ['填充', '塗りつぶし'],
  'Gradient': ['渐变', 'グラデーション'],
  'Move': ['移动', '移動'],
  'Free transform': ['自由变换', '自由変形'],
  'Marquee': ['选框', '選択枠'],
  'Lasso': ['套索', 'なげなわ'],
  'Magic wand': ['魔棒', '自動選択'],
  'Healing brush': ['修复画笔', '修復ブラシ'],
  'Spot healing brush': ['污点修复画笔', 'スポット修復ブラシ'],
  'Clone stamp': ['仿制图章', 'コピースタンプ'],
  'Patch': ['修补', 'パッチ'],
  'Red eye': ['红眼', '赤目'],
  'Remove': ['移除', '削除'],
  'Liquify': ['液化', 'ゆがみ'],
  'Blemish removal': ['祛斑', 'シミ除去'],
  'AI select': ['AI 选择', 'AI 選択'],
  'Faces': ['人脸', '顔'],
  // Where the tools and their options are, the side panel of the layers and the tab of the beauty items; the names of the layers
  // that a tool makes (the Retouch layer, a Liquify layer, the beauty layer: `Liquify` and `Beauty` above); what a brush paints into.
  'Tools': ['工具', 'ツール'],
  'Tool options': ['工具选项', 'ツールオプション'],
  'Layers': ['图层', 'レイヤー'],
  'Beauty': ['美颜', 'ビューティー'],
  'Retouch': ['修饰', 'レタッチ'],
  'Pixels': ['像素', 'ピクセル'],
  'Mask': ['蒙版', 'マスク'],
  // The options of the tools, and their choices.
  'Size': ['大小', 'サイズ'],
  'Hardness': ['硬度', '硬さ'],
  'Opacity': ['不透明度', '不透明度'],
  'Flow': ['流量', '流量'],
  'Spacing': ['间距', '間隔'],
  'Pressure for size': ['压力控制大小', '筆圧でサイズを調整'],
  'Pressure for opacity': ['压力控制不透明度', '筆圧で不透明度を調整'],
  'Color': ['颜色', 'カラー'],
  'Smoothing': ['平滑度', 'スムージング'],
  'Tolerance': ['容差', '許容値'],
  'Contiguous': ['连续', '隣接'],
  'Sample all layers': ['对所有图层取样', 'すべてのレイヤーを対象'],
  'Shape': ['形状', '形状'],
  'Linear': ['线性', '線形'],
  'Radial': ['径向', '円形'],
  'From': ['起点颜色', '開始色'],
  'To': ['终点颜色', '終了色'],
  'Transparent': ['透明', '透明'],
  'Keep aspect': ['保持长宽比', '縦横比を固定'],
  'Rectangle': ['矩形', '長方形'],
  'Ellipse': ['椭圆', '楕円形'],
  'Mode': ['模式', 'モード'],
  'New selection': ['新选区', '新規選択'],
  'Add to selection': ['添加到选区', '選択範囲に追加'],
  'Subtract from selection': ['从选区减去', '選択範囲から削除'],
  'Intersect with selection': ['与选区交叉', '選択範囲との共通範囲'],
  'Feather': ['羽化', 'ぼかし'],
  'Fixed ratio': ['固定比例', '縦横比を指定'],
  'Polygonal': ['多边形', '多角形'],
  'Anti-alias': ['消除锯齿', 'アンチエイリアス'],
  'Aligned': ['对齐', '調整あり'],
  'Sample': ['取样', 'サンプル'],
  'Current and below': ['当前及下方图层', '現在のレイヤー以下'],
  'Current layer': ['当前图层', '現在のレイヤー'],
  'All layers': ['所有图层', 'すべてのレイヤー'],
  'Type': ['类型', '種類'],
  'Content-aware': ['内容识别', 'コンテンツに応じる'],
  'Proximity match': ['近似匹配', '近似一致'],
  'Source': ['源', 'ソース'],
  'Destination': ['目标', '複製先'],
  'Pupil size': ['瞳孔大小', '瞳孔の大きさ'],
  'Darken amount': ['变暗量', '暗くする量'],
  'Forward warp': ['向前变形', '前方ワープ'],
  'Reconstruct': ['重建', '再構築'],
  'Smooth': ['平滑', 'スムーズ'],
  'Twirl clockwise': ['顺时针旋转扭曲', '時計回りの渦'],
  'Twirl counterclockwise': ['逆时针旋转扭曲', '反時計回りの渦'],
  'Pucker': ['褶皱', '縮小'],
  'Bloat': ['膨胀', '膨張'],
  'Push left': ['左推', '左へ押す'],
  'Freeze mask': ['冻结蒙版', 'マスクを固定'],
  'Thaw mask': ['解冻蒙版', 'マスクを解除'],
  'Density': ['浓度', '密度'],
  'Pressure': ['压力', '筆圧'],
  'Rate': ['速率', '速度'],
  'Show mask': ['显示蒙版', 'マスクを表示'],
  'What to select': ['选择内容', '選択対象'],
  'Object': ['对象', 'オブジェクト'],
  'Sky': ['天空', '空'],
  // The keys of a tool bound on the photo (spec §7.8), and what the page says of a tool that has no layer to work on.
  'Press [ or ] to make the brush smaller or larger, and hold Shift with them to change its hardness.': [
    '按 [ 或 ] 缩小或放大画笔，同时按住 Shift 可调整硬度。',
    '[ キーと ] キーでブラシのサイズを変更し、Shift キーを併用すると硬さを変更できます。',
  ],
  'Press Esc to cancel a stroke or to put the tool away, and Enter to apply.': [
    '按 Esc 取消笔画或放下工具，按 Enter 应用。',
    'Esc キーでストロークを取り消すかツールを解除し、Enter キーで適用します。',
  ],
  'Press Ctrl+D to deselect, Ctrl+Shift+I to invert the selection and Ctrl+A to select all.': [
    '按 Ctrl+D 取消选择，按 Ctrl+Shift+I 反选，按 Ctrl+A 全选。',
    'Ctrl+D で選択を解除し、Ctrl+Shift+I で選択範囲を反転し、Ctrl+A ですべてを選択します。',
  ],
  'Press Ctrl+J for a layer via copy, Ctrl+Shift+J for a layer via cut, Ctrl+Shift+C to copy merged and Ctrl+E to merge down.': [
    '按 Ctrl+J 通过拷贝新建图层，按 Ctrl+Shift+J 通过剪切新建图层，按 Ctrl+Shift+C 合并拷贝，按 Ctrl+E 向下合并。',
    'Ctrl+J でコピーしたレイヤーを、Ctrl+Shift+J でカットしたレイヤーを作成し、Ctrl+Shift+C で結合してコピーし、Ctrl+E で下のレイヤーと結合します。',
  ],
  'Press D for the default colors.': ['按 D 恢复默认颜色。', 'D キーで初期設定の色に戻します。'],
  'Choose a layer in the Layers panel for this tool.': [
    '请在图层面板中为这个工具选择一个图层。',
    'このツールを使うには、レイヤーパネルでレイヤーを選択してください。',
  ],
  // What the viewer says while the engine draws some pixels of the layers empty (`viewer.photo` `missing_pixels`).
  "Some pixels of this photo's layers cannot be read: they are drawn empty.": [
    '这张照片的图层中有些像素无法读取，这些像素显示为空。',
    'この写真のレイヤーの一部のピクセルを読み取れないため、空白で表示しています。',
  ],
  // The options bar (what a brush paints into, the ratio of a marquee, the source of a healing brush or a clone stamp).
  'Paint into': ['绘制到', '描画先'],
  'Width': ['宽度', '幅'],
  'Height': ['高度', '高さ'],
  'Clear source': ['清除源', 'ソースをクリア'],
  // The Select menu of the Photo page's bar, as Photoshop names its items.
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
  // The dialogs of Modify, each titled by what it does, with the pixels it is asked.
  'Expand Selection': ['扩展选区', '選択範囲を拡張'],
  'Contract Selection': ['收缩选区', '選択範囲を縮小'],
  'Feather Selection': ['羽化选区', '選択範囲をぼかす'],
  'Smooth Selection': ['平滑选区', '選択範囲を滑らかに'],
  'Expand by': ['扩展量', '拡張量'],
  'Contract by': ['收缩量', '縮小量'],
  'Feather radius': ['羽化半径', 'ぼかしの半径'],
  'Sample radius': ['取样半径', 'サンプル半径'],
  'pixels': ['像素', 'ピクセル'],
  // What the Color Range dialog says of its picker.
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
