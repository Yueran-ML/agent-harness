/**
 * The words of the nodes of the Fusion page whose planes models make (PROTOCOL.md, "Fusion's AI nodes"), in English, Chinese and
 * Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): the inspectors of Magic Mask (its Tracking
 * and Matte tabs, pp. 2459–2463), Depth Map (pp. 2449–2451), Relight (pp. 2484–2488) and Object Removal (pp. 2229–2232), in the words
 * of DaVinci Resolve, and what they say of the plane that a node draws, which is of the clip's source.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.fusionAi`, and its sentences (which end with one)
 * under `hint.studio.fusionAi`.
 */
const entries = {
  'Nodes of models': ['AI 节点', 'モデルのノード'],
  // Magic Mask: its Tracking tab.
  'Tracking': ['跟踪', 'トラッキング'],
  'Strokes': ['笔画', 'ストローク'],
  'Stroke Mode': ['笔画模式', 'ストロークモード'],
  'Add': ['添加', '追加'],
  'Subtract': ['减去', '減算'],
  'Clear Strokes': ['清除笔画', 'ストロークをクリア'],
  'Current': ['当前帧', '現在のフレーム'],
  'All': ['全部', 'すべて'],
  'Disk Cache': ['磁盘缓存', 'ディスクキャッシュ'],
  'Regenerate All': ['全部重新生成', 'すべて再生成'],
  'Reference Time': ['参考时间', 'リファレンスタイム'],
  'Set to Playhead': ['设为播放头位置', '再生ヘッドに設定'],
  'Go to Reference Frame': ['转到参考帧', 'リファレンスフレームへ移動'],
  'Mode': ['模式', 'モード'],
  'Faster': ['更快', '高速'],
  'Better': ['更好', '高品質'],
  'Post-Multiply Image': ['后乘图像', 'イメージをポストマルチプライ'],
  // Magic Mask: its Matte tab.
  'Matte': ['遮罩', 'マット'],
  'Filter': ['滤镜', 'フィルター'],
  'Box': ['均值方框', 'ボックス'],
  'Linear': ['线性', 'リニア'],
  'Gaussian': ['高斯', 'ガウス'],
  'Mitchell': ['Mitchell', 'ミッチェル'],
  'Lanczos': ['Lanczos', 'ランチョス'],
  'Blur': ['模糊', 'ブラー'],
  'Erode/Dilate': ['腐蚀/扩张', '収縮/膨張'],
  'Gamma': ['伽马', 'ガンマ'],
  'Threshold Low': ['阈值下限', 'しきい値の下限'],
  'Threshold High': ['阈值上限', 'しきい値の上限'],
  'Restore Fringe': ['恢复边缘', 'フリンジを復元'],
  'Invert Matte': ['反转遮罩', 'マットを反転'],
  // Depth Map.
  'Depth Map Preview': ['深度图预览', '深度マッププレビュー'],
  'Invert': ['反转', '反転'],
  'Adjust Map Levels': ['调整深度图色阶', 'マップレベルを調整'],
  'Far Limit': ['远端界限', '遠方リミット'],
  'Near Limit': ['近端界限', '近方リミット'],
  'Isolate Specific Depth': ['隔离特定深度', '特定の深度を分離'],
  'Isolation': ['隔离', '分離'],
  'Target Depth': ['目标深度', 'ターゲット深度'],
  'Tolerance': ['容差', '許容値'],
  'Softness': ['柔和度', 'ソフトネス'],
  'Map Finesse': ['深度图精修', 'マップの微調整'],
  'Post Filter': ['后置滤镜', 'ポストフィルター'],
  'Contract/Expand': ['收缩/扩展', '縮小/拡大'],
  'Blanking Regions': ['消隐区域', 'ブランキング領域'],
  'Process Entire Frame': ['处理整个画面', 'フレーム全体を処理'],
  'Handle Automatically': ['自动处理', '自動で処理'],
  'Auto and Extra Crop': ['自动 + 额外裁切', '自動と追加クロップ'],
  'Manual Cropping': ['手动裁切', '手動クロップ'],
  'Crop Left': ['左侧裁切', '左のクロップ'],
  'Crop Right': ['右侧裁切', '右のクロップ'],
  'Crop Top': ['顶部裁切', '上のクロップ'],
  'Crop Bottom': ['底部裁切', '下のクロップ'],
  // Relight.
  'Surface Map': ['表面贴图', 'サーフェスマップ'],
  'Use Internal': ['使用内置贴图', '内部を使用'],
  'From Depth': ['由深度图生成', '深度から作成'],
  'Output Surface Map': ['输出表面贴图', 'サーフェスマップを出力'],
  'Light': ['光源', 'ライト'],
  'Directional': ['平行光', 'ディレクショナル'],
  'Point Source': ['点光源', 'ポイントソース'],
  'Spotlight': ['聚光灯', 'スポットライト'],
  'Relighting Map Preview': ['重新照明贴图预览', 'リライティングマッププレビュー'],
  'Diffuse Reflection': ['漫反射', '拡散反射'],
  'Brightness': ['亮度', '明るさ'],
  'Distance Falloff': ['距离衰减', '距離による減衰'],
  'Light Properties': ['光源属性', 'ライトのプロパティ'],
  'Reach': ['照射范围', '到達範囲'],
  'Contrast': ['对比度', 'コントラスト'],
  'Surface Properties': ['表面属性', 'サーフェスのプロパティ'],
  'Glossiness': ['光泽度', '光沢'],
  'Specularity': ['镜面反射', 'スペキュラー'],
  'Shadow Softness': ['阴影柔和度', 'シャドウのソフトネス'],
  'Light Direction': ['光照方向', 'ライトの方向'],
  'Azimuth': ['方位角', '方位角'],
  'Elevation': ['仰角', '仰角'],
  'Light Position': ['光源位置', 'ライトの位置'],
  'Light X': ['光源 X', 'ライト X'],
  'Light Y': ['光源 Y', 'ライト Y'],
  'Light Z': ['光源 Z', 'ライト Z'],
  'Spot': ['聚光', 'スポット'],
  'Beam Angle': ['光束角度', 'ビーム角度'],
  'Edge Softness': ['边缘柔和度', 'エッジのソフトネス'],
  'Spot Target X': ['聚光目标 X', 'スポットのターゲット X'],
  'Spot Target Y': ['聚光目标 Y', 'スポットのターゲット Y'],
  // Object Removal.
  'Show Mask Overlay': ['显示遮罩叠加', 'マスクオーバーレイを表示'],
  'Analysis': ['分析', '解析'],
  'Scene Analysis': ['场景分析', 'シーン解析'],
  'Assume No Motion': ['假定无运动', '動きなしと見なす'],
  'Scene Mode': ['场景模式', 'シーンモード'],
  'Background': ['背景', '背景'],
  'Boundary': ['边界', '境界'],
  'Object': ['对象', 'オブジェクト'],
  'Analysis Boundary': ['分析边界', '解析の境界'],
  'Render': ['渲染', 'レンダー'],
  'Search Range': ['搜索范围', '検索範囲'],
  'Blend Mode': ['混合模式', 'ブレンドモード'],
  'Adaptive': ['自适应', 'アダプティブ'],
  'Clean Plate': ['干净底板', 'クリーンプレート'],
  'Clean Plate Source': ['干净底板来源', 'クリーンプレートのソース'],
  'Gray Image': ['灰色图像', 'グレーの画像'],
  'Internal': ['内部', '内部'],
  'External': ['外部', '外部'],
  'Plate Frame': ['底板帧', 'プレートのフレーム'],
  'Use Current Frame': ['使用当前帧', '現在のフレームを使用'],
  'Go to Frame': ['转到该帧', 'フレームへ移動'],
  // What the inspectors say.
  "The node works on the picture of the clip's source at the frame that the clip shows. Fed by the MediaIn, or by nodes that do not move the picture, its plane lies over its input; after a Transform or a Merge that moves the picture, it lies where the source's picture was.": [
    '该节点基于当前帧对应的源素材画面进行计算。直接连接媒体输入或仅经过未移动画面的节点时，结果与输入画面对齐；若上游经过了移动画面的变换或合并节点，结果仍位于源画面的原始坐标处。',
    'ノードは、クリップが表示するフレームでのクリップのソースの画像に働きます。メディア入力から、または画像を動かさないノードを通して入力されると、プレーンは入力に重なります。画像を動かす変形やマージの後では、ソースの画像があった位置に重なります。',
  ],
  'Until its plane is made, the node hands its input on as it is.': ['计算完成前，该节点直接透传输入画面。', 'プレーンができるまで、ノードは入力をそのまま渡します。'],
  'The clip is cut from no media, so the node has no plane and hands its input on as it is.': [
    '该片段不关联源素材，节点无法生成结果，将直接透传输入画面。',
    'このクリップはメディアから作られていないため、ノードにはプレーンがなく、入力をそのまま渡します。',
  ],
  'Draw strokes over what to pick on the picture below. Blue strokes add to the mask and red ones take from it, as do strokes drawn with Alt held.': [
    '在下方画面中涂抹要选取的区域。蓝色笔画添加到遮罩，红色笔画或按住 Alt 涂抹的笔画从遮罩中排除。',
    '下の画像で、選ぶ部分にストロークを描いてください。青いストロークはマスクに追加し、赤いストロークと Alt を押しながら描いたストロークはマスクから除きます。',
  ],
  // On a Mac, where the key is the Option key, written ⌥.
  'Draw strokes over what to pick on the picture below. Blue strokes add to the mask and red ones take from it, as do strokes drawn with ⌥ held.': [
    '在下方画面中涂抹要选取的区域。蓝色笔画添加到遮罩，红色笔画或按住 ⌥ 涂抹的笔画从遮罩中排除。',
    '下の画像で、選ぶ部分にストロークを描いてください。青いストロークはマスクに追加し、赤いストロークと ⌥ を押しながら描いたストロークはマスクから除きます。',
  ],
  'The mask holds as many clicks as it can. Clear some strokes first.': [
    '遮罩的点击已达上限。请先清除一些笔画。',
    'マスクのクリックは上限に達しています。先にストロークをいくつかクリアしてください。',
  ],
  'The picture of this frame cannot be shown.': ['无法显示此帧的画面。', 'このフレームの画像を表示できません。'],
  'No Reference Time is set: it is the frame of the first stroke.': [
    '尚未设定参考时间，将使用第一笔所在的帧。',
    'リファレンスタイムは設定されていません。最初のストロークのフレームが使われます。',
  ],
  'With its Normals input linked, the node lights the map of surfaces that comes into it.': [
    '法线输入已连接时，节点照亮输入的表面贴图。',
    '法線入力が接続されていると、ノードは入力されたサーフェスマップを照らします。',
  ],
  'Link a mask of what to remove to the Matte input, then press Scene Analysis. Press it again after changing these settings.': [
    '将要移除部分的遮罩连接到移除遮罩输入，然后按场景分析。更改这些设置后请再按一次。',
    '除去する部分のマスクを除去マット入力に接続してから、シーン解析を押してください。設定を変えた後はもう一度押してください。',
  ],
  'An external clean plate is a frame of the clip: choose one.': [
    '请从当前片段中选择一帧作为外部干净底板。',
    '外部のクリーンプレートはクリップのフレームです。フレームを選んでください。',
  ],
} as const;

export type FusionAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type FusionAiSentence = Extract<FusionAiText, `${string}.`>;
export type FusionAiLabel = Exclude<FusionAiText, FusionAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<FusionAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<FusionAiLabel, string>;
const sentences = (language: Language): Record<FusionAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<FusionAiSentence, string>;

/** Its labels, as `label.studio.fusionAi` of the catalogues has them. */
export const fusionAiLabelsEn = labels('en');
export const fusionAiLabelsZh = labels('zh');
export const fusionAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.fusionAi` of the catalogues has them. */
export const fusionAiHintsEn = sentences('en');
export const fusionAiHintsZh = sentences('zh');
export const fusionAiHintsJa = sentences('ja');
