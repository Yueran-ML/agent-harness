/**
 * The words of the Effects palette of the Color page (PROTOCOL.md, "Depth Map and Relight", "Object Removal", "Face Refinement"), in
 * English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): its Effects Library and
 * the panels of the effect of a node. Wave 3 fills the library, the panels of Depth Map and Relight and what they say of their
 * analysis; the panels of Object Removal and Face Refinement add theirs in wave 4. The names of the controls are DaVinci Resolve's
 * (Reference Manual 20, pp. 3531–3549).
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.colorAi`, and its sentences (which end with one)
 * under `hint.studio.colorAi`.
 */
const entries = {
  // The palette: its two views, the library's categories and effects, and what is said of the node's effect.
  'Effects Library': ['效果库', 'エフェクトライブラリ'],
  'Library': ['库', 'ライブラリ'],
  'Settings': ['设置', '設定'],
  'Resolve FX Refine': ['Resolve FX 精修', 'Resolve FX リファイン'],
  'Resolve FX Revival': ['Resolve FX 修复', 'Resolve FX リバイバル'],
  'Depth Map': ['深度图', '深度マップ'],
  'Face Refinement': ['面部修饰', '顔の補正'],
  'Relight': ['重新照明', 'リライト'],
  'Object Removal': ['对象移除', 'オブジェクト除去'],
  'On this node': ['在此节点上', 'このノードで使用中'],
  'Remove Effect': ['移除效果', 'エフェクトを削除'],
  'A node holds one effect.': ['一个节点只放一个效果。', '1 つのノードには 1 つのエフェクトを入れられます。'],
  'An effect chosen here takes the place of the one on the node.': [
    '在这里选择的效果会替换节点上原有的效果。', 'ここで選んだエフェクトは、ノードの既存のエフェクトと置き換わります。',
  ],
  'The node has no effect yet: choose one below.': [
    '这个节点还没有效果，请在下面选择一个。', 'このノードにはまだエフェクトがありません。下から選んでください。',
  ],
  'Effects of nodes work on the grade of a clip, not on that of a timeline, a group or a photo.': [
    '节点效果只作用于片段的调色，不作用于时间线、群组或照片的调色。',
    'ノードのエフェクトはクリップのグレードでのみ機能し、タイムライン、グループ、写真のグレードでは機能しません。',
  ],
  'This clip has a Fusion composition of its own, so the AI effects of the Color page do nothing on it: use the node of the Fusion page instead.': [
    '这个片段有自己的 Fusion 合成，所以调色页面的 AI 效果对它不起作用，请改用 Fusion 页面的节点。',
    'このクリップには独自の Fusion コンポジションがあるため、カラーページの AI エフェクトは機能しません。代わりに Fusion ページのノードを使用してください。',
  ],
  // What each effect of the library does.
  'An alpha of how far each pixel is from the camera: near is white and far is black.': [
    '按每个像素离摄像机的远近生成 Alpha 通道，近处为白，远处为黑。', 'カメラからの距離に応じたアルファを作成します。近い所が白、遠い所が黒になります。',
  ],
  'A face found and tracked by a model, with its regions graded apart.': [
    '由模型找到并跟踪人脸，按区域分别调整。', 'モデルが顔を検出して追跡し、部位ごとに調整します。',
  ],
  'A light put into the scene, lit on the surfaces that a model finds in the picture.': [
    '在场景中加入光源，按模型在画面中找到的表面打光。', 'シーンにライトを追加し、モデルが画像から見つけたサーフェスを照らします。',
  ],
  'What the key of the node covers, taken out and filled from the frames about it.': [
    '移除节点键覆盖的内容，并用前后帧的画面填补。', 'ノードのキーが覆う部分を取り除き、前後のフレームから埋めます。',
  ],
  // Depth Map (pp. 3531–3534).
  'Main Controls': ['主要控制', 'メインコントロール'],
  'Quality': ['质量', '品質'],
  'Faster': ['更快', '高速'],
  'Better': ['更好', '高品質'],
  'Depth Map Preview': ['深度图预览', '深度マップのプレビュー'],
  'Invert': ['反转', '反転'],
  'Resulting Map Adjustment': ['结果图调整', '結果マップの調整'],
  'Far Limit': ['远端界限', '遠方リミット'],
  'Near Limit': ['近端界限', '近接リミット'],
  'Gamma': ['伽马', 'ガンマ'],
  'Isolate Specific Depth': ['隔离特定深度', '特定の深度を分離'],
  'Isolation': ['隔离', '分離'],
  'Target Depth': ['目标深度', 'ターゲット深度'],
  'Tolerance': ['容差', '許容範囲'],
  'Softness': ['柔和度', 'ソフトネス'],
  'Map Finesse': ['深度图精细调整', 'マップフィネス'],
  'Post Filter': ['后置滤镜', 'ポストフィルター'],
  'Contract/Expand': ['收缩/扩展', '収縮/拡張'],
  'Blur': ['模糊', 'ブラー'],
  'Advanced Options': ['高级选项', '詳細オプション'],
  'Blanking Regions': ['消隐区域', 'ブランキング領域'],
  'Process Entire Frame': ['处理整个画面', 'フレーム全体を処理'],
  'Handle Automatically': ['自动处理', '自動で処理'],
  'Auto + Extra Crop': ['自动 + 额外裁切', '自動 + 追加クロップ'],
  'Manual Cropping': ['手动裁切', '手動クロップ'],
  'Crop Left': ['左侧裁切', '左のクロップ'],
  'Crop Right': ['右侧裁切', '右のクロップ'],
  'Crop Top': ['顶部裁切', '上のクロップ'],
  'Crop Bottom': ['底部裁切', '下のクロップ'],
  // Relight (pp. 3542–3549).
  'Surface Map': ['表面图', 'サーフェスマップ'],
  'Use Internal': ['使用内部', '内部を使用'],
  'From Depth': ['来自深度', '深度から作成'],
  'Output Surface Map': ['输出表面图', 'サーフェスマップを出力'],
  'Light Type': ['光源类型', 'ライトの種類'],
  'Directional': ['平行光', 'ディレクショナル'],
  'Point Source': ['点光源', 'ポイントソース'],
  'Spotlight': ['聚光灯', 'スポットライト'],
  'Relighting Map Preview': ['重新照明图预览', 'リライトマップのプレビュー'],
  'Diffuse Reflection Properties': ['漫反射属性', '拡散反射のプロパティ'],
  'Brightness': ['亮度', '明るさ'],
  'Distance Falloff': ['距离衰减', '距離減衰'],
  'Light Properties': ['光源属性', 'ライトのプロパティ'],
  'Reach': ['照射范围', 'リーチ'],
  'Contrast': ['对比度', 'コントラスト'],
  'Surface Properties': ['表面属性', 'サーフェスのプロパティ'],
  'Glossiness': ['光泽度', '光沢'],
  'Specularity': ['高光强度', 'スペキュラー'],
  'Shadow Softness': ['阴影柔和度', '影のソフトネス'],
  'Beam Angle': ['光束角度', 'ビーム角度'],
  'Edge Softness': ['边缘柔和度', 'エッジのソフトネス'],
  'Light Position': ['光源位置', 'ライトの位置'],
  'Azimuth': ['方位角', '方位角'],
  'Elevation': ['仰角', '仰角'],
  'Source Follows FX Tracker': ['光源跟随 FX 跟踪器', 'ソースが FX トラッカーに追従'],
  'Spot Follows FX Tracker': ['聚光跟随 FX 跟踪器', 'スポットが FX トラッカーに追従'],
  'Light Source X': ['光源 X', 'ライトソース X'],
  'Light Source Y': ['光源 Y', 'ライトソース Y'],
  'Light Source Z': ['光源 Z', 'ライトソース Z'],
  'Spot Target X': ['聚光目标 X', 'スポットターゲット X'],
  'Spot Target Y': ['聚光目标 Y', 'スポットターゲット Y'],
  'With Output Surface Map on, the node shows the surface map and lights nothing.': [
    '开启“输出表面图”后，节点显示表面图，不进行照明。', '「サーフェスマップを出力」がオンのとき、ノードはサーフェスマップを表示し、照明は行いません。',
  ],
  'The light is the alpha of the node: its corrections are done through it.': [
    '光照就是节点的 Alpha，节点的校正会透过它进行。', 'ライトはノードのアルファになり、ノードの補正はそれを通して適用されます。',
  ],
  // The analysis of an effect: what its models have made of the clip's frames, and asking them for the rest.
  'Analysis': ['分析', '解析'],
  'Generate': ['生成', '生成'],
  'Analysed': ['已分析', '解析済み'],
  'The engine analyses the clip by itself while you are idle; Generate does it now.': [
    '你没有操作时，引擎会自行分析这个片段；点“生成”会立即分析。', '操作していない間は、エンジンがクリップを自動で解析します。「生成」を押すとすぐに解析します。',
  ],
  'The frame at the playhead is not analysed yet, so the node is drawn without its effect there.': [
    '播放头所在的帧还没有分析，所以节点在那里显示时不带效果。', '再生ヘッドのフレームはまだ解析されていないため、そこではノードはエフェクトなしで表示されます。',
  ],
  'This clip is cut from no media, so there is nothing to analyse.': [
    '这个片段不是从媒体剪辑而来，所以没有可分析的内容。', 'このクリップはメディアから作られていないため、解析するものがありません。',
  ],
  'The palette is not told where this node is, so it cannot ask for its analysis.': [
    '这个面板不知道该节点在哪里，所以无法为它请求分析。', 'このパレットにはノードの場所が伝えられていないため、解析を依頼できません。',
  ],
  'A model that this effect needs is not installed.': ['这个效果需要的模型还没有安装。', 'このエフェクトに必要なモデルがインストールされていません。'],
} as const;

export type ColorAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type ColorAiSentence = Extract<ColorAiText, `${string}.`>;
export type ColorAiLabel = Exclude<ColorAiText, ColorAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<ColorAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<ColorAiLabel, string>;
const sentences = (language: Language): Record<ColorAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<ColorAiSentence, string>;

/** Its labels, as `label.studio.colorAi` of the catalogues has them. */
export const colorAiLabelsEn = labels('en');
export const colorAiLabelsZh = labels('zh');
export const colorAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.colorAi` of the catalogues has them. */
export const colorAiHintsEn = sentences('en');
export const colorAiHintsZh = sentences('zh');
export const colorAiHintsJa = sentences('ja');
