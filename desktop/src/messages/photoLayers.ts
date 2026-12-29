/**
 * The words of the layers of the Photo page (PROTOCOL.md, "Layers of photos"): its Layers panel, the kinds of layers, their masks,
 * and the names that a tool or a job gives a layer that it makes, in English, Chinese and Japanese; each is said by its English, as
 * the lens corrections are (`messages/lens.ts`).
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoLayers`, and what is a sentence (which ends with one) under
 * `hint.studio.photoLayers`. The panel reads both as one.
 */
const entries = {
  'Layers': ['图层', 'レイヤー'],
  // The kinds of layers, as the panel names them.
  'Grade': ['调色', 'グレード'],
  'Pixel layer': ['像素图层', 'ピクセルレイヤー'],
  'Adjustment layer': ['调整图层', '調整レイヤー'],
  'Smoothing layer': ['磨皮图层', 'スムージングレイヤー'],
  'Liquify layer': ['液化图层', 'ゆがみレイヤー'],
  'Beauty layer': ['美颜图层', '美顔レイヤー'],
  'Reshape layer': ['塑形图层', 'リシェイプレイヤー'],
  'Mask': ['蒙版', 'マスク'],
  // The names that a tool or a job gives a layer that it makes.
  'Layer': ['图层', 'レイヤー'],
  'Retouch': ['修饰', 'レタッチ'],
  'Liquify': ['液化', 'ゆがみ'],
  'Flattened': ['拼合', '統合'],
  'The grade layer is where the grade of this version is done: the layers below it are graded, and those above it are not.': [
    '调色图层是这个版本调色的位置：它下面的图层会被调色，上面的图层不会。',
    'グレードレイヤーは、このバージョンのグレードが行われる位置です。その下のレイヤーはグレードされ、上のレイヤーはグレードされません。',
  ],
  // The Layers panel: its buttons, the settings of the layer chosen, and the menu of a row (Photoshop's names of them).
  'New pixel layer': ['新建像素图层', '新規ピクセルレイヤー'],
  'New adjustment layer': ['新建调整图层', '新規調整レイヤー'],
  'New smoothing layer': ['新建磨皮图层', '新規スムージングレイヤー'],
  'New liquify layer': ['新建液化图层', '新規ゆがみレイヤー'],
  'Duplicate layer': ['复制图层', 'レイヤーを複製'],
  'Delete layer': ['删除图层', 'レイヤーを削除'],
  'Rename layer': ['重命名图层', 'レイヤー名を変更'],
  'Layer name': ['图层名称', 'レイヤー名'],
  'Layer menu': ['图层菜单', 'レイヤーメニュー'],
  'Show layer': ['显示图层', 'レイヤーを表示'],
  'Hide layer': ['隐藏图层', 'レイヤーを非表示'],
  'Lock layer': ['锁定图层', 'レイヤーをロック'],
  'Unlock layer': ['解锁图层', 'レイヤーのロックを解除'],
  'Opacity': ['不透明度', '不透明度'],
  'Blend mode': ['混合模式', '描画モード'],
  'Copy layers': ['拷贝图层', 'レイヤーをコピー'],
  'Paste layers': ['粘贴图层', 'レイヤーをペースト'],
  'Layer via copy': ['通过拷贝的图层', 'コピーしたレイヤー'],
  'Load selection from layer': ['从图层载入选区', 'レイヤーから選択範囲を読み込む'],
  'Transparency': ['透明度', '透明部分'],
  // The masks of layers.
  'Add mask': ['添加蒙版', 'マスクを追加'],
  'Reveal all': ['显示全部', 'すべての領域を表示'],
  'Hide all': ['隐藏全部', 'すべての領域を隠す'],
  'From selection': ['从选区', '選択範囲から'],
  'Paint mask': ['绘制蒙版', 'マスクを描画'],
  'Disable mask': ['停用蒙版', 'マスクを使用しない'],
  'Enable mask': ['启用蒙版', 'マスクを使用'],
  'Delete mask': ['删除蒙版', 'マスクを削除'],
  'Mask disabled': ['蒙版已停用', 'マスク使用停止中'],
  // The names of the layers that the panel makes, numbered after them, and of a copy of a layer.
  'Adjustment': ['调整', '調整'],
  'Smoothing': ['磨皮', 'スムージング'],
  '{name} copy': ['{name}拷贝', '{name}のコピー'],
  // The Color page on the grade of an adjustment layer, and where the grade layer of a photo sits.
  'Grade of the adjustment layer “{name}”': ['调整图层“{name}”的调色', '調整レイヤー「{name}」のグレード'],
  'Back to the grade of the photo': ['回到照片的调色', '写真のグレードに戻る'],
  'Layers below: {below}, above: {above}': ['下方图层：{below}，上方图层：{above}', '下のレイヤー：{below}、上のレイヤー：{above}'],
  // What the panel, the Photo tab and the Color page say of the layers.
  'Choose a photo to see its layers.': ['选择一张照片即可查看它的图层。', '写真を選ぶと、そのレイヤーが表示されます。'],
  'This version has no layers yet.': ['这个版本还没有图层。', 'このバージョンにはまだレイヤーがありません。'],
  'Drag a layer to move it, or hold Alt and press the up or down arrow. Double-click a name to rename it.': [
    '拖动图层可以移动它，也可以按住 Alt 再按上下方向键。双击名称可以重命名。',
    'レイヤーはドラッグするか、Alt キーを押しながら上下の矢印キーを押すと移動します。名前をダブルクリックすると変更できます。',
  ],
  // On a Mac, where the key is the Option key, written ⌥.
  'Drag a layer to move it, or hold ⌥ and press the up or down arrow. Double-click a name to rename it.': [
    '拖动图层可以移动它，也可以按住 ⌥ 再按上下方向键。双击名称可以重命名。',
    'レイヤーはドラッグするか、⌥ キーを押しながら上下の矢印キーを押すと移動します。名前をダブルクリックすると変更できます。',
  ],
  'These sliders change the adjustment layer “{name}”.': ['这些滑块调整的是调整图层“{name}”。', 'これらのスライダーは調整レイヤー「{name}」を調整します。'],
  'An adjustment layer has a grade of its own, done to the layers below it.': [
    '调整图层有自己的调色，作用于它下面的图层。', '調整レイヤーには独自のグレードがあり、その下のレイヤーに適用されます。',
  ],
  'Highlight, Live Preview and the pickers work on the grade of a photo, not on that of an adjustment layer.': [
    '突出显示、实时预览和取色器只能用于照片的调色，不能用于调整图层的调色。',
    'ハイライト、ライブプレビュー、ピッカーは写真のグレードで使えますが、調整レイヤーのグレードでは使えません。',
  ],
  'Some layers or masks were left out, as they cannot go into this photo.': [
    '有些图层或蒙版不能放进这张照片，所以没有粘贴。', 'この写真に入れられないレイヤーやマスクはペーストできませんでした。',
  ],
  // Why the engine refused a change of the layers.
  'A version holds at most 100 layers besides the grade layer.': [
    '一个版本除调色图层外最多有 100 个图层。', 'ひとつのバージョンには、グレードレイヤーのほかに最大 100 個のレイヤーを置けます。',
  ],
  'Only pixel layers can lie above the grade layer.': ['只有像素图层可以放在调色图层上方。', 'グレードレイヤーの上に置けるのはピクセルレイヤーだけです。'],
  'A version has at most one beauty layer and one reshape layer.': [
    '一个版本最多只能有一个美颜图层和一个塑形图层。', 'ひとつのバージョンに置ける美顔レイヤーとリシェイプレイヤーは、それぞれひとつまでです。',
  ],
  'The grade layer is only shown or hidden.': ['调色图层只能显示或隐藏。', 'グレードレイヤーは表示と非表示を切り替えることだけができます。'],
  'This layer has no grade of its own.': ['这个图层没有自己的调色。', 'このレイヤーには独自のグレードがありません。'],
  'The layer is not there any more.': ['这个图层已经不在了。', 'このレイヤーはもうありません。'],
} as const;

export type PhotoLayersText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoLayersSentence = Extract<PhotoLayersText, `${string}.`>;
export type PhotoLayersLabel = Exclude<PhotoLayersText, PhotoLayersSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoLayersLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoLayersLabel, string>;
const sentences = (language: Language): Record<PhotoLayersSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoLayersSentence, string>;

/** Its labels, as `label.studio.photoLayers` of the catalogues has them. */
export const photoLayersLabelsEn = labels('en');
export const photoLayersLabelsZh = labels('zh');
export const photoLayersLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoLayers` of the catalogues has them. */
export const photoLayersHintsEn = sentences('en');
export const photoLayersHintsZh = sentences('zh');
export const photoLayersHintsJa = sentences('ja');
