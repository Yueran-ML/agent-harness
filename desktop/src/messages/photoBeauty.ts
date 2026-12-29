/**
 * The words of the beauty of the Photo page (PROTOCOL.md, "Beauty of photos"): its Beauty tab, the styles of one-click beauty, its
 * items and the reshaping of faces and bodies, in English, Chinese and Japanese; each is said by its English, as the lens
 * corrections are (`messages/lens.ts`).
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoBeauty`, and what is a sentence (which ends with one) under
 * `hint.studio.photoBeauty`. The tab reads both as one.
 */
const entries = {
  'Beauty': ['美颜', '美顔'],
  'Natural': ['自然', 'ナチュラル'],
  'Refined': ['精致', 'リファイン'],
  'Strength': ['强度', '強さ'],
  'Reshaping': ['塑形', 'リシェイプ'],
  'Reshaping is copied with the settings of a photo only when checked.': [
    '仅在勾选此项时，复制照片设置才会一并复制塑形参数。',
    '写真の設定をコピーするとき、リシェイプはチェックしたときだけ含まれます。',
  ],
  // W3-12: the Beauty tab (one-click beauty, its items and the deformation, the faces), the deformed mark of a photo's card and
  // Mark as retouched of the export dialog.
  'One-click beauty': ['一键美颜', 'ワンクリック美顔'],
  'Reshape': ['塑形', 'リシェイプ'],
  'Beauty items': ['美颜项目', '美顔の項目'],
  'Smoothing': ['磨皮', 'なめらか肌'],
  'Texture': ['质感', '質感'],
  'Brighten skin': ['美白', '肌を明るく'],
  'Bright eyes': ['亮眼', '目の輝き'],
  'White teeth': ['白牙', '歯を白く'],
  'Blemishes': ['祛瑕', 'シミ・ニキビ'],
  'Off': ['关闭', 'オフ'],
  'Red': ['红色痘印', '赤いニキビ'],
  'Red and dark': ['红色痘印与暗斑', '赤いニキビと暗いシミ'],
  'Moles': ['痣', 'ほくろ'],
  'Find blemishes': ['查找瑕疵', 'シミやニキビを検出'],
  'Spots healed': ['已修复瑕疵', '修正したスポット'],
  'Erase beauty': ['擦除美颜', '美肌補正を消去'],
  'Erase reshaping': ['擦除塑形', 'リシェイプを消す'],
  'Enlarge eyes': ['大眼', '目を大きく'],
  'Slim face': ['瘦脸', '小顔'],
  'Chin': ['下巴', 'あご'],
  'Slim body': ['瘦身', '細身'],
  'Longer legs': ['长腿', '脚を長く'],
  'Background protection': ['背景保护', '背景の保護'],
  'Level 1': ['一级', 'レベル 1'],
  'Level 2': ['二级', 'レベル 2'],
  'Reshape every face': ['塑形所有人脸', 'すべての顔をリシェイプ'],
  'Person': ['人物', '人物'],
  'Faces': ['人脸', '顔'],
  'Face': ['人脸', '顔'],
  'Show mesh': ['显示网格', 'メッシュを表示'],
  'Detect faces': ['检测人脸', '顔を検出'],
  'Detect faces again': ['重新检测人脸', '顔を再検出'],
  'On': ['开启', 'オン'],
  'On its own': ['单独调整', '個別に調整'],
  'Glasses': ['眼镜', 'メガネ'],
  'Subject': ['主体', '主役'],
  'Reset': ['重置', 'リセット'],
  'Reset beauty': ['重置美颜', '美顔をリセット'],
  'Reshaped': ['已塑形', 'リシェイプあり'],
  'Mark as retouched': ['标记为已修饰', 'レタッチ済みとして記録'],
  'No usable body shape was found.': ['没有找到可用的身体轮廓。', '利用できる体の輪郭が見つかりません。'],
  'Some faces were excluded by selection, pose or detection quality.': ['部分人脸因选择范围、角度或识别质量未参与调整。', '選択範囲、角度、検出精度により一部の顔は調整されません。'],
  'The lower face is covered.': ['下半脸被遮挡，无法调整。', '顔の下部が隠れているため調整できません。'],
  'Glasses limit eye enlargement.': ['眼镜限制了眼部放大幅度。', '眼鏡のため目の拡大が制限されています。'],
  'The effect was reduced to prevent distortion.': ['为避免扭曲，已降低调整幅度。', 'ゆがみを防ぐため効果を抑えました。'],
  'The background bends near the body.': ['靠近身体边缘的背景可能会产生轻微形变。', '体の近くの背景がゆがみます。'],
  'Another person is stretched with the legs.': ['画面中的其他人物可能会随长腿效果一同拉伸。', 'ほかの人も脚と一緒に伸びます。'],
  'The legs of a person are not found in this photo.': ['这张照片里找不到人物的腿。', 'この写真では人物の脚が見つかりません。'],
  'Leg length is unchanged. Analyse the photo and apply the detected legs.': ['腿长尚未改变。请分析照片并应用识别出的腿部范围。', '脚の長さは変わっていません。写真を解析し、検出した脚の範囲を適用してください。'],
  'Apply detected legs': ['应用腿部范围', '検出した脚の範囲を適用'],
  'No faces are found in this photo.': ['这张照片里没有找到人脸。', 'この写真には顔が見つかりません。'],
  'The faces of this photo are not detected yet.': ['这张照片的人脸还没有检测。', 'この写真の顔はまだ検出されていません。'],
  'The beauty layer is locked.': ['美颜图层已锁定。', '美顔レイヤーはロックされています。'],
  'The reshape layer is locked.': ['塑形图层已锁定。', 'リシェイプレイヤーはロックされています。'],
  'Choose the layer in the Layers panel and paint its mask with black.': [
    '在图层面板中选择该图层，用黑色涂抹它的蒙版。',
    'レイヤーパネルでレイヤーを選び、そのマスクを黒で塗ってください。',
  ],
  'Paint black on the photo to take this away there, and white to bring it back.': [
    '在照片上涂黑色可去掉那里的效果，涂白色可恢复。',
    '写真に黒を塗るとその部分の効果が消え、白を塗ると戻ります。',
  ],
  'Takes the beauty and reshape layers away from this version.': [
    '从这个版本中移除美颜图层和塑形图层。',
    'このバージョンから美顔レイヤーとリシェイプレイヤーを取り除きます。',
  ],
  'Its faces or its body are reshaped, or it is liquified.': [
    '该照片已应用面部或身材塑形，或包含液化调整。',
    '顔や体がリシェイプされているか、ゆがみが加えられています。',
  ],
  'The file says in its XMP that the photo was retouched, by hand or with generative AI.': [
    '文件会在 XMP 中注明照片经过修饰，是手工修饰还是用生成式 AI 修饰。',
    'ファイルの XMP に、写真が手作業か生成 AI でレタッチされたことを記録します。',
  ],
} as const;

export type PhotoBeautyText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoBeautySentence = Extract<PhotoBeautyText, `${string}.`>;
export type PhotoBeautyLabel = Exclude<PhotoBeautyText, PhotoBeautySentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoBeautyLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoBeautyLabel, string>;
const sentences = (language: Language): Record<PhotoBeautySentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoBeautySentence, string>;

/** Its labels, as `label.studio.photoBeauty` of the catalogues has them. */
export const photoBeautyLabelsEn = labels('en');
export const photoBeautyLabelsZh = labels('zh');
export const photoBeautyLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoBeauty` of the catalogues has them. */
export const photoBeautyHintsEn = sentences('en');
export const photoBeautyHintsZh = sentences('zh');
export const photoBeautyHintsJa = sentences('ja');
