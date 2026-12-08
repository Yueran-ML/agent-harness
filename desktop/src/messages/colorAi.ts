/**
 * The words of the Effects palette of the Color page (PROTOCOL.md, "Depth Map and Relight", "Object Removal", "Face Refinement"), in
 * English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): its Effects Library and
 * the panels of the effect of a node. Wave 3 fills the library, the panels of Depth Map and Relight and what they say of their
 * analysis; the panels of Object Removal and Face Refinement add theirs in wave 4. The names of the controls are DaVinci Resolve's
 * (Reference Manual 20, pp. 3531–3549).
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.colorAi`, and its sentences (which end with one)
 * under `hint.studio.colorAi`. A word with `{n}` is said with a number in place of it.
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
  'Object Removal': ['物体移除', 'オブジェクト除去'],
  'On this node': ['当前节点效果', 'このノードで使用中'],
  'Remove Effect': ['移除效果', 'エフェクトを削除'],
  'A node holds one effect.': ['每个节点只能添加一个效果。', '1 つのノードには 1 つのエフェクトを入れられます。'],
  'An effect chosen here takes the place of the one on the node.': [
    '在此选择的效果将替换当前节点原有的效果。', 'ここで選んだエフェクトは、ノードの既存のエフェクトと置き換わります。',
  ],
  'The node has no effect yet: choose one below.': [
    '当前节点尚未添加效果，请在下方选择。', 'このノードにはまだエフェクトがありません。下から選んでください。',
  ],
  'Effects of nodes work on the grade of a clip, not on that of a timeline, a group or a photo.': [
    '节点效果仅适用于片段级调色，不支持时间线、群组或照片调色。',
    'ノードのエフェクトはクリップのグレードでのみ機能し、タイムライン、グループ、写真のグレードでは機能しません。',
  ],
  'This clip has a Fusion composition of its own, so the AI effects of the Color page do nothing on it: use the node of the Fusion page instead.': [
    '该片段包含独立的 Fusion 合成，调色页的 AI 效果无法生效，请改用 Fusion 页中的对应节点。',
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
    '抹除节点遮罩（Key）覆盖的物体，并利用前后帧画面自动修补。', 'ノードのキーが覆う部分を取り除き、前後のフレームから埋めます。',
  ],
  // Depth Map (pp. 3531–3534).
  'Main Controls': ['主控参数', 'メインコントロール'],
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
  'Map Finesse': ['深度图精修', 'マップフィネス'],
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
  'Surface Map': ['表面贴图', 'サーフェスマップ'],
  'Use Internal': ['使用内置贴图', '内部を使用'],
  'From Depth': ['由深度图生成', '深度から作成'],
  'Output Surface Map': ['输出表面贴图', 'サーフェスマップを出力'],
  'Light Type': ['光源类型', 'ライトの種類'],
  'Directional': ['平行光', 'ディレクショナル'],
  'Point Source': ['点光源', 'ポイントソース'],
  'Spotlight': ['聚光灯', 'スポットライト'],
  'Relighting Map Preview': ['重新照明贴图预览', 'リライトマップのプレビュー'],
  'Diffuse Reflection Properties': ['漫反射属性', '拡散反射のプロパティ'],
  'Brightness': ['亮度', '明るさ'],
  'Distance Falloff': ['距离衰减', '距離減衰'],
  'Light Properties': ['光源属性', 'ライトのプロパティ'],
  'Reach': ['照射范围', 'リーチ'],
  'Contrast': ['对比度', 'コントラスト'],
  'Surface Properties': ['表面属性', 'サーフェスのプロパティ'],
  'Glossiness': ['光泽度', '光沢'],
  'Specularity': ['镜面反射', 'スペキュラー'],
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
    '开启“输出表面贴图”后，节点仅显示表面贴图，不应用光照。', '「サーフェスマップを出力」がオンのとき、ノードはサーフェスマップを表示し、照明は行いません。',
  ],
  'The light is the alpha of the node: its corrections are done through it.': [
    '受光分布将作为当前节点的 Alpha 通道，节点的调色校正仅在受光区域生效。', 'ライトはノードのアルファになり、ノードの補正はそれを通して適用されます。',
  ],
  // The analysis of an effect: what its models have made of the clip's frames, and asking them for the rest.
  'Analysis': ['分析', '解析'],
  'Generate': ['生成', '生成'],
  'Analyzed': ['已分析', '解析済み'],
  'The engine analyzes the clip by itself while you are idle; Generate does it now.': [
    '空闲时引擎会自动分析当前片段；点击“生成”可立即分析。', '操作していない間は、エンジンがクリップを自動で解析します。「生成」を押すとすぐに解析します。',
  ],
  'The frame at the playhead is not analyzed yet, so the node is drawn without its effect there.': [
    '播放头所在帧尚未完成分析，暂不显示该节点效果。', '再生ヘッドのフレームはまだ解析されていないため、そこではノードはエフェクトなしで表示されます。',
  ],
  'This clip is cut from no media, so there is nothing to analyze.': [
    '该片段不关联源素材，没有可分析的内容。', 'このクリップはメディアから作られていないため、解析するものがありません。',
  ],
  'The palette is not told where this node is, so it cannot ask for its analysis.': [
    '无法定位当前节点，暂时不能发起分析。', 'このパレットにはノードの場所が伝えられていないため、解析を依頼できません。',
  ],
  'A model that this effect needs is not installed.': ['这个效果需要的模型还没有安装。', 'このエフェクトに必要なモデルがインストールされていません。'],
  // The panels of Object Removal and Face Refinement (video spec §17.6, wave 4): what both say.
  'Stop': ['停止', '停止'],
  'None': ['无', 'なし'],
  'Low': ['下限', '下限'],
  'High': ['上限', '上限'],
  'Go to Frame': ['转到该帧', 'そのフレームへ移動'],
  'Choose a clip of the timeline to work on its picture.': [
    '请先选择时间线上的一个片段，再处理它的画面。', 'タイムラインのクリップを選んでから、その画像を処理してください。',
  ],
  // Object Removal (Reference Manual 20, pp. 3567–3569): General, Analysis, Render and Clean Plate.
  'General': ['常规', '一般'],
  'Show Mask Overlay': ['显示遮罩叠加', 'マスクオーバーレイを表示'],
  'Scene Analysis': ['场景分析', 'シーン解析'],
  'Assume No Motion': ['假定无运动', '動きなしと見なす'],
  'Scene Mode': ['场景模式', 'シーンモード'],
  'Background': ['背景', '背景'],
  'Boundary': ['边界', '境界'],
  'Object': ['对象', 'オブジェクト'],
  'Analysis Boundary': ['分析边界', '解析の境界'],
  'Render': ['渲染', 'レンダリング'],
  'Search Range': ['搜索范围', '検索範囲'],
  'Blend Mode': ['混合模式', 'ブレンドモード'],
  'Linear': ['线性', 'リニア'],
  'Adaptive': ['自适应', 'アダプティブ'],
  'Clean Plate': ['干净底板', 'クリーンプレート'],
  'Clean Plate Source': ['干净底板来源', 'クリーンプレートのソース'],
  'Gray Image': ['灰色图像', 'グレー画像'],
  'Internal': ['内部', '内部'],
  'External': ['外部', '外部'],
  'Plate Frame': ['底板帧', 'プレートのフレーム'],
  'Use Current Frame': ['使用当前帧', '現在のフレームを使用'],
  'Build Clean Plate': ['构建干净底板', 'クリーンプレートを作成'],
  'Frames filled': ['已填充的帧', '埋めたフレーム'],
  'The hole is the key of this node: isolate the object with a window, the qualifier or Magic Mask, then press Scene Analysis.': [
    '当前节点的遮罩（Key）即待移除区域，请先用窗口、限定器或魔法遮罩分离出目标物体，再点击“场景分析”。',
    '除去する範囲はこのノードのキーです。ウィンドウ、クオリファイアー、マジックマスクのいずれかでオブジェクトを切り出してから、「シーン解析」を押してください。',
  ],
  'Press Scene Analysis again after changing a setting of the analysis.': [
    '修改场景分析参数后，请重新点击“场景分析”。', '解析の設定を変えたら、もう一度「シーン解析」を押してください。',
  ],
  'These settings have not been analyzed yet.': ['当前参数下尚未运行分析。', 'この設定ではまだ解析していません。'],
  '{n} frames could not be filled: they are shown gray.': [
    '有 {n} 帧未能填补，这些帧将显示为灰色。', '{n} フレームを埋められませんでした。灰色で表示されます。',
  ],
  'Every frame that was analyzed is filled.': ['所有已分析的帧均已填补。', '解析したすべてのフレームを埋めました。'],
  'An external clean plate is a frame of the clip: choose one.': [
    '请从当前片段中选择一帧作为外部干净底板。', '外部のクリーンプレートはクリップのフレームです。フレームを選んでください。',
  ],
  // Face Refinement (pp. 3535–3542): finding and tracking the face.
  'Detect Faces in Frame': ['检测画面中的人脸', 'フレーム内の顔を検出'],
  'Face {n}': ['人脸 {n}', '顔 {n}'],
  'Track Reverse': ['反向跟踪', '逆方向にトラッキング'],
  'Track Reverse 1 Frame': ['反向跟踪 1 帧', '逆方向に 1 フレームトラッキング'],
  'Find in Frame': ['在当前帧中查找', 'フレーム内で検出'],
  'Track Forward then Reverse': ['先正向再反向跟踪', '順方向の後に逆方向へトラッキング'],
  'Track Forward 1 Frame': ['正向跟踪 1 帧', '順方向に 1 フレームトラッキング'],
  'Track Forward': ['正向跟踪', '順方向にトラッキング'],
  'Show Overlay': ['显示叠加', 'オーバーレイを表示'],
  'Tracked': ['已跟踪', 'トラッキング済み'],
  'Face chosen at frame {n}': ['已在第 {n} 帧选定人脸', 'フレーム {n} で顔を選択済み'],
  'No face chosen': ['尚未选定人脸', '顔が選択されていません'],
  'Detect the faces in the frame, then click the box of the face to refine.': [
    '先检测画面中的人脸，再点击要修饰的人脸方框。', 'フレーム内の顔を検出してから、補正する顔の枠をクリックしてください。',
  ],
  'Click inside a box on the viewer, or choose a face here, to refine it.': [
    '在检视器里点击某个方框，或在这里选择一张人脸，即可修饰它。', 'ビューアの枠の内側をクリックするか、ここで顔を選んでください。',
  ],
  'No face was found in this frame.': ['这一帧里没有找到人脸。', 'このフレームに顔が見つかりませんでした。'],
  'The faces were found at another frame: detect them again here.': [
    '当前人脸列表来自其他帧，请在本帧重新运行检测。', 'この顔は別のフレームで検出したものです。ここでもう一度検出してください。',
  ],
  'Choose a face before tracking it.': ['先选定人脸，再进行跟踪。', 'トラッキングする前に顔を選んでください。'],
  // Face Location, and the points of the face moved by hand (Interpolate).
  'Face Location': ['面部位置', '顔の位置'],
  'Effect Strength': ['效果强度', 'エフェクトの強さ'],
  'Interpolate (Keyframed)': ['插值（关键帧）', '補間（キーフレーム）'],
  'Point': ['特征点', 'ポイント'],
  'Previous Key': ['上一个关键帧', '前のキー'],
  'Next Key': ['下一个关键帧', '次のキー'],
  'Delete Keys at This Frame': ['删除此帧的关键帧', 'このフレームのキーを削除'],
  'Delete All Keys': ['删除所有关键帧', 'すべてのキーを削除'],
  'Keys at this frame: {n}': ['此帧的关键帧：{n}', 'このフレームのキー：{n}'],
  'Turn on Interpolate (Keyframed) to move the points of the face by hand.': [
    '打开“插值（关键帧）”后，可以手动移动人脸的特征点。', '「補間（キーフレーム）」をオンにすると、顔のポイントを手動で動かせます。',
  ],
  'Drag on the viewer to put the point chosen where it is at this frame; a point moved at this frame already is dragged from where it is.': [
    '在检视器中拖动可将所选特征点移至本帧的目标位置；本帧调整过的特征点可在当前位置直接继续拖动。',
    'ビューア上でドラッグすると、選んだポイントをこのフレームでの位置に置けます。このフレームで動かしたポイントはその位置からドラッグできます。',
  ],
  'No more points can be moved by hand: at most 4096 are kept.': [
    '手动调整的特征点已达上限（最多保留 4096 个）。', 'これ以上ポイントを手動で動かせません。保持できるのは最大 4096 個です。',
  ],
  // The points of the mesh of a face that can be moved by hand: right and left are the person's own.
  'Forehead Top': ['额头顶部', '額の上端'],
  'Chin Bottom': ['下巴底部', 'あごの下端'],
  'Nose Tip': ['鼻尖', '鼻先'],
  'Nose Bridge': ['鼻梁', '鼻筋'],
  'Right Eye, Outer Corner': ['右眼外眼角', '右目の目尻'],
  'Right Eye, Inner Corner': ['右眼内眼角', '右目の目頭'],
  'Right Eye, Top': ['右眼上缘', '右目の上端'],
  'Right Eye, Bottom': ['右眼下缘', '右目の下端'],
  'Right Pupil': ['右眼瞳孔', '右目の瞳'],
  'Left Eye, Outer Corner': ['左眼外眼角', '左目の目尻'],
  'Left Eye, Inner Corner': ['左眼内眼角', '左目の目頭'],
  'Left Eye, Top': ['左眼上缘', '左目の上端'],
  'Left Eye, Bottom': ['左眼下缘', '左目の下端'],
  'Left Pupil': ['左眼瞳孔', '左目の瞳'],
  'Right Brow, Inner End': ['右眉内端', '右眉の眉頭'],
  'Right Brow, Middle': ['右眉中部', '右眉の中央'],
  'Right Brow, Outer End': ['右眉外端', '右眉の眉尻'],
  'Left Brow, Inner End': ['左眉内端', '左眉の眉頭'],
  'Left Brow, Middle': ['左眉中部', '左眉の中央'],
  'Left Brow, Outer End': ['左眉外端', '左眉の眉尻'],
  'Mouth, Right Corner': ['右嘴角', '右の口角'],
  'Mouth, Left Corner': ['左嘴角', '左の口角'],
  'Upper Lip, Top': ['上唇上缘', '上唇の上端'],
  'Upper Lip, Bottom': ['上唇下缘', '上唇の下端'],
  'Lower Lip, Top': ['下唇上缘', '下唇の上端'],
  'Lower Lip, Bottom': ['下唇下缘', '下唇の下端'],
  'Right Cheek': ['右脸颊', '右頬'],
  'Left Cheek': ['左脸颊', '左頬'],
  // Skin Isolation (p. 3537).
  'Skin Isolation': ['皮肤隔离', '肌の分離'],
  'Show Mask': ['显示遮罩', 'マスクを表示'],
  'Skin Mask Source': ['皮肤遮罩来源', '肌マスクのソース'],
  'Internal Skin Model': ['内置皮肤模型', '内部の肌モデル'],
  'Input Alpha': ['输入 Alpha', '入力アルファ'],
  'Shadow Range': ['阴影范围', 'シャドウの範囲'],
  'Tint Range': ['色调范围', '色かぶりの範囲'],
  'Temp Range': ['色温范围', '色温度の範囲'],
  'Limit to Face Region': ['限制在面部区域', '顔の領域に限定'],
  'Region Size': ['区域大小', '領域のサイズ'],
  'Region Softness': ['区域柔化', '領域のソフトネス'],
  'Flat Skin Areas Only': ['仅平坦皮肤区域', '平らな肌の部分のみ'],
  'Exclude Mouth': ['排除嘴部', '口を除外'],
  'Denoise Mask': ['遮罩降噪', 'マスクのノイズ除去'],
  'Refine Mask': ['优化遮罩', 'マスクの調整'],
  // The groups of the face, each in the order of the settings that its field keeps.
  'Skin Texture': ['皮肤纹理', '肌のテクスチャ'],
  'Amount': ['程度', '量'],
  'Scale': ['比例', 'スケール'],
  'Smoothing': ['平滑', 'スムージング'],
  'Detail Size': ['细节大小', 'ディテールのサイズ'],
  'Detail': ['细节', 'ディテール'],
  'Color Grading': ['调色', 'カラーグレーディング'],
  'Lift': ['暗部', 'リフト'],
  'Gain': ['亮部', 'ゲイン'],
  'Saturation': ['饱和度', '彩度'],
  'Side Lighting': ['侧光', 'サイドライティング'],
  'Angle': ['角度', '角度'],
  'Eye Shadow': ['眼影', 'アイシャドウ'],
  'Upper Lid': ['上眼睑', '上まぶた'],
  'Lower Lid': ['下眼睑', '下まぶた'],
  'Eye': ['眼睛', '目'],
  'Sharpening': ['锐化', 'シャープ'],
  'Brightening': ['提亮', '明るさ'],
  'Eye Light': ['眼部补光', 'アイライト'],
  'Eyebag Removal': ['去眼袋', '目の下のたるみ除去'],
  'Lips': ['嘴唇', '唇'],
  'Hue Shift': ['色相偏移', '色相シフト'],
  'Teeth': ['牙齿', '歯'],
  'Blue Gain': ['蓝色增益', 'ブルーゲイン'],
  'Blush': ['腮红', 'チーク'],
  'Hue': ['色相', '色相'],
  'Forehead': ['额头', '額'],
  'Cheeks': ['脸颊', '頬'],
  'Chin': ['下巴', 'あご'],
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
