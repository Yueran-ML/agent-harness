/**
 * The words of the Effects palette of the Color page (PROTOCOL.md, "Depth Map and Relight", "Object Removal", "Face Refinement"), in
 * English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): its Effects Library and
 * the panels of the effect of a node.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.colorAi`, and its sentences (which end with one)
 * under `hint.studio.colorAi`. A word with `{n}` is said with a number in place of it.
 */
const entries = {
  'Effects Library': ['效果库', 'エフェクトライブラリ'],
  'A node holds one effect.': ['一个节点只放一个效果。', '1 つのノードには 1 つのエフェクトを入れられます。'],
  // The panels of Object Removal and Face Refinement (video spec §17.6, wave 4): what both say.
  'Stop': ['停止', '停止'],
  'None': ['无', 'なし'],
  'Low': ['下限', '下限'],
  'High': ['上限', '上限'],
  'Go to Frame': ['转到该帧', 'そのフレームへ移動'],
  'The effect of this node is of another kind.': ['这个节点的效果是另一种。', 'このノードのエフェクトは別の種類です。'],
  'Choose a clip of the timeline to work on its picture.': [
    '请先选择时间线上的一个片段，再处理它的画面。', 'タイムラインのクリップを選んでから、その画像を処理してください。',
  ],
  // Object Removal (Reference Manual 20, pp. 3567–3569): General, Analysis, Render and Clean Plate.
  'General': ['常规', '一般'],
  'Show Mask Overlay': ['显示遮罩叠加', 'マスクオーバーレイを表示'],
  'Analysis': ['分析', '解析'],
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
    '要移除的区域就是这个节点的键：先用窗口、限定器或魔法遮罩框出对象，再按“场景分析”。',
    '除去する範囲はこのノードのキーです。ウィンドウ、クオリファイアー、マジックマスクのいずれかでオブジェクトを切り出してから、「シーン解析」を押してください。',
  ],
  'Press Scene Analysis again after changing a setting of the analysis.': [
    '改动分析的设置后，要再按一次“场景分析”。', '解析の設定を変えたら、もう一度「シーン解析」を押してください。',
  ],
  'These settings have not been analysed yet.': ['这些设置还没有分析过。', 'この設定ではまだ解析していません。'],
  '{n} frames could not be filled: they are shown gray.': [
    '有 {n} 帧没能填充，这些帧显示为灰色。', '{n} フレームを埋められませんでした。灰色で表示されます。',
  ],
  'Every frame that was analysed is filled.': ['分析过的每一帧都已填充。', '解析したすべてのフレームを埋めました。'],
  'An external clean plate is a frame of the clip: choose one.': [
    '外部干净底板是片段中的一帧：请选择一帧。', '外部のクリーンプレートはクリップのフレームです。フレームを選んでください。',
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
    '这些人脸是在另一帧检测到的：请在这里重新检测。', 'この顔は別のフレームで検出したものです。ここでもう一度検出してください。',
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
    '在检视器上拖动，可把所选特征点放到它在此帧应在的位置；此帧已移动过的特征点会从原处拖动。',
    'ビューア上でドラッグすると、選んだポイントをこのフレームでの位置に置けます。このフレームで動かしたポイントはその位置からドラッグできます。',
  ],
  'No more points can be moved by hand: at most 4096 are kept.': [
    '不能再手动移动更多特征点了：最多保留 4096 个。', 'これ以上ポイントを手動で動かせません。保持できるのは最大 4096 個です。',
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
  'Gamma': ['伽马', 'ガンマ'],
  'Gain': ['亮部', 'ゲイン'],
  'Saturation': ['饱和度', '彩度'],
  'Side Lighting': ['侧光', 'サイドライティング'],
  'Angle': ['角度', '角度'],
  'Softness': ['柔化', 'ソフトネス'],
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
