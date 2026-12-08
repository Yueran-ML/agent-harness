/**
 * The words of the Magic Mask palette of the Color page (Reference Manual 20, pp. 3201–3228; PROTOCOL.md, "Magic Mask"), in English,
 * Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): its objects, its tools on the
 * viewer, its tracking, its quality, its click list, its Matte Finesse, the parts of a person, its options, and why it cannot be used
 * where it cannot. Labels in which a number goes say `{n}` where it goes.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.magicMask`, and its sentences (which end with one)
 * under `hint.studio.magicMask`.
 */
const entries = {
  'Magic Mask': ['魔法遮罩', 'マジックマスク'],
  // The objects of the mask (each is the union of what its clicks pick).
  'Objects': ['对象', 'オブジェクト'],
  'Object {n}': ['对象 {n}', 'オブジェクト {n}'],
  'New Object': ['新对象', '新しいオブジェクト'],
  'Add Object': ['添加对象', 'オブジェクトを追加'],
  'Delete Object': ['删除对象', 'オブジェクトを削除'],
  // The tools on the viewer: the click tools (the plus and minus eyedroppers, p. 3207) and the paint tools with the size of the brush.
  'Tools': ['工具', 'ツール'],
  'Click to Add': ['点选添加', 'クリックで追加'],
  'Click to Subtract': ['点选排除', 'クリックで除外'],
  'Paint to Add': ['涂抹添加', 'ペイントで追加'],
  'Paint to Subtract': ['涂抹排除', 'ペイントで除外'],
  'Brush Size': ['画笔大小', 'ブラシサイズ'],
  // The tracking controls, from left to right (p. 3206).
  'Tracking': ['跟踪', 'トラッキング'],
  'Go To Reference Frame': ['转到参考帧', '参照フレームへ移動'],
  'Go To First Frame of Tracked Area': ['转到跟踪区域的第一帧', 'トラッキング範囲の最初のフレームへ移動'],
  'Track One Frame Reverse': ['反向跟踪一帧', '1 フレーム逆方向にトラッキング'],
  'Track Reverse': ['反向跟踪', '逆方向にトラッキング'],
  'Stop Tracking': ['停止跟踪', 'トラッキングを停止'],
  'Track Forward and Reverse': ['双向跟踪', '順方向と逆方向にトラッキング'],
  'Track Forward': ['正向跟踪', '順方向にトラッキング'],
  'Track One Frame Forward': ['正向跟踪一帧', '1 フレーム順方向にトラッキング'],
  'Go To Last Frame of Tracked Area': ['转到跟踪区域的最后一帧', 'トラッキング範囲の最後のフレームへ移動'],
  // The mask adjustment controls (p. 3207), Invert and Mask Overlay.
  'Quality': ['质量', '品質'],
  'Faster': ['更快', '高速'],
  'Better': ['更好', '高品質'],
  'Smart Refine': ['智能优化', 'スマートリファイン'],
  'Invert Mask': ['反转遮罩', 'マスクを反転'],
  'Mask Overlay': ['遮罩叠加', 'マスクオーバーレイ'],
  // The click list: the overall track of the frames tracked, a row of each click with the mark of its reference frame.
  'Click List': ['点击列表', 'クリックリスト'],
  'Overall Track': ['整体跟踪', '全体のトラック'],
  'Click {n}': ['点击 {n}', 'クリック {n}'],
  'Frame {n}': ['第 {n} 帧', 'フレーム {n}'],
  'Adds to the mask': ['添加到遮罩', 'マスクに追加'],
  'Subtracts from the mask': ['从遮罩中减去', 'マスクから除外'],
  'Delete Click': ['删除点击', 'クリックを削除'],
  // Matte Finesse (pp. 3207–3208).
  'Matte Finesse': ['遮罩优化', 'マットフィネス'],
  'Shape': ['形状', '形状'],
  'None': ['无', 'なし'],
  'Shrink': ['收缩', '縮小'],
  'Grow': ['扩展', '拡大'],
  'Opening': ['开运算', 'オープニング'],
  'Closing': ['闭运算', 'クロージング'],
  'Radius': ['半径', '半径'],
  'Smoothing': ['平滑', 'スムージング'],
  'Blur Radius': ['模糊半径', 'ぼかし半径'],
  'Clean Black': ['清理黑色', 'クリーンブラック'],
  'Clean White': ['清理白色', 'クリーンホワイト'],
  'Iterations': ['迭代次数', '反復回数'],
  'Denoise': ['降噪', 'ノイズ除去'],
  'In/Out Ratio': ['内/外比例', 'イン/アウト比'],
  'Black Clip': ['黑场截断', 'ブラッククリップ'],
  'White Clip': ['白场截断', 'ホワイトクリップ'],
  'Post Filter': ['后置滤镜', 'ポストフィルター'],
  'Consistency': ['一致性', '一貫性'],
  'Reset Matte Finesse': ['重置遮罩优化', 'マットフィネスをリセット'],
  // The parts of a person that the mask keeps (the Features of the first Magic Mask, pp. 3216–3217).
  'Person Parts': ['人物部位', '人物のパーツ'],
  'Face': ['面部', '顔'],
  'Hair': ['头发', '髪'],
  'Torso': ['躯干', '胴体'],
  'Clothing (Top)': ['上装', '服（上）'],
  'Clothing (Bottom)': ['下装', '服（下）'],
  'Arms': ['手臂', '腕'],
  'Shoes': ['鞋子', '靴'],
  'Legs': ['腿部', '脚'],
  'Hat': ['帽子', '帽子'],
  // The options menu (p. 3227), and the button that opens the AI models panel.
  'Options': ['选项', 'オプション'],
  'Clear All': ['全部清除', 'すべて消去'],
  'Clear Clicks of Current Frame': ['清除当前帧的点击', '現在のフレームのクリックを消去'],
  'Clear Paint of Current Frame': ['清除当前帧的绘制', '現在のフレームのペイントを消去'],
  'Clear Tracking': ['清除跟踪', 'トラッキングを消去'],
  'AI Models': ['AI 模型', 'AI モデル'],
  // Sentences: what the palette asks of the user, and why it does not do something.
  'Click on the viewer to add an object.': ['在检视器上单击以添加对象。', 'ビューアをクリックしてオブジェクトを追加してください。'],
  'Paint fixes the mask of an object: click on the viewer to add one first.': [
    '涂抹用于修补对象遮罩，请先在检视器中点选添加对象。',
    'ペイントはオブジェクトのマスクを修正します。先にビューアをクリックしてオブジェクトを追加してください。',
  ],
  'Paint fixes the mask of the current frame only.': ['绘制只修正当前帧的遮罩。', 'ペイントで修正されるのは現在のフレームのマスクだけです。'],
  'A mask has at most 8 objects.': ['一个遮罩最多有 8 个对象。', 'マスクのオブジェクトは 8 個までです。'],
  'An object has at most 64 clicks.': ['一个对象最多有 64 次点击。', 'オブジェクトのクリックは 64 個までです。'],
  'The clicks of a mask are on at most 64 frames.': ['一个遮罩的点击最多分布在 64 帧上。', 'マスクのクリックを置けるフレームは 64 個までです。'],
  'Smart Refine works with Better only.': ['智能优化只在“更好”质量下可用。', 'スマートリファインは「高品質」でのみ使えます。'],
  'Magic Mask works on the grade of a clip, not on that of a timeline or a group.': [
    '魔法遮罩仅适用于片段级调色，不支持时间线或群组调色。',
    'マジックマスクはクリップのグレードに使えます。タイムラインやグループのグレードには使えません。',
  ],
  'Magic Mask works on clips of media, not on titles, colours or nested timelines.': [
    '魔法遮罩仅适用于视频素材片段，不支持标题、纯色或嵌套时间线。',
    'マジックマスクはメディアのクリップに使えます。タイトル、カラー、ネストされたタイムラインには使えません。',
  ],
  'Photos are not masked by Magic Mask.': ['魔法遮罩不支持照片。', 'マジックマスクは写真には使えません。'],
  'There is no clip at the playhead.': ['播放头处没有片段。', '再生ヘッドの位置にクリップがありません。'],
  'This clip has a composition of its own, so the AI nodes of the Color page do nothing on it. Use the Magic Mask node of the Fusion page.': [
    '该片段包含独立的 Fusion 合成，调色页的 AI 节点无法生效，请改用 Fusion 页的魔法遮罩节点。',
    'このクリップには独自のコンポジションがあるため、カラーページの AI ノードは効きません。Fusion ページのマジックマスクノードを使ってください。',
  ],
  'The model of this quality is not installed.': ['这种质量需要的模型还没有安装。', 'この品質に必要なモデルがインストールされていません。'],
  'The models of the parts of a person are not installed.': [
    '识别人物部位需要的模型还没有安装。', '人物のパーツの認識に必要なモデルがインストールされていません。',
  ],
  'Choose the parts of the people that the mask keeps. With none chosen, it keeps the objects whole.': [
    '选择遮罩保留的人物部位。都不选时，保留整个对象。', 'マスクに残す人物のパーツを選んでください。何も選ばなければ、オブジェクト全体が残ります。',
  ],
  'Frames that were not tracked have no mask: track the clicks to follow the subject.': [
    '未跟踪的帧不会生成遮罩，请先运行跟踪以跟随主体。',
    'トラッキングしていないフレームにはマスクがありません。クリックをトラッキングして被写体を追ってください。',
  ],
  'The picture shown is not of this clip, so the click was not taken.': [
    '当前检视器显示的并非此片段画面，本次点击无效。', '表示されている画像がこのクリップのものではないため、クリックは使われませんでした。',
  ],
  'A click outside the picture is not taken.': ['画面区域外的点击无效。', '画像の外のクリックは使われません。'],
} as const;

export type MagicMaskText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type MagicMaskSentence = Extract<MagicMaskText, `${string}.`>;
export type MagicMaskLabel = Exclude<MagicMaskText, MagicMaskSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<MagicMaskLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<MagicMaskLabel, string>;
const sentences = (language: Language): Record<MagicMaskSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<MagicMaskSentence, string>;

/** A label in which a number goes, with the number in place of `{n}`. */
export const numbered = (label: string, n: number): string => label.replace('{n}', String(n));

/** Its labels, as `label.studio.magicMask` of the catalogues has them. */
export const magicMaskLabelsEn = labels('en');
export const magicMaskLabelsZh = labels('zh');
export const magicMaskLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.magicMask` of the catalogues has them. */
export const magicMaskHintsEn = sentences('en');
export const magicMaskHintsZh = sentences('zh');
export const magicMaskHintsJa = sentences('ja');
