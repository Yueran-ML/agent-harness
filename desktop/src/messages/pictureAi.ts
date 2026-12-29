/**
 * The words of the pictures that models make (PROTOCOL.md, "Speed Warp and Smooth Cut", "Super Scale and UltraNR"), in English,
 * Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): the motion estimation and the
 * motion range of a clip, Super Scale of media, the Smooth Cut transition, the Master Settings of the project (Frame Interpolation,
 * Output Scaling, Speaker Detection and the Automatic Smart Bins), the Motion Effects palette of the Color page with UltraNR, the
 * cache of AI in the Render Cache panel, and what an export says while it waits for Super Scale and for the stems.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.pictureAi`, and its sentences (which end with one)
 * under `hint.studio.pictureAi`. `Deleted {size}.` is said with the size deleted in place of `{size}`.
 */
const entries = {
  // Retime and Scaling of a clip (Reference Manual 20, pp. 1081–1082), and Frame Interpolation of the project (p. 146).
  'Motion Estimation': ['运动估计', 'モーション推定'],
  'Motion Range': ['运动范围', 'モーション範囲'],
  'Project Settings': ['项目设置', 'プロジェクト設定'],
  'Standard Faster': ['标准（更快）', '標準（高速）'],
  'Standard Better': ['标准（更好）', '標準（高品質）'],
  'Enhanced Faster': ['增强（更快）', '拡張（高速）'],
  'Enhanced Better': ['增强（更好）', '拡張（高品質）'],
  'Speed Warp Faster': ['速度变形（更快）', 'スピードワープ（高速）'],
  'Speed Warp Better': ['速度变形（更好）', 'スピードワープ（高品質）'],
  'Small': ['小', '小'],
  'Medium': ['中', '中'],
  'Large': ['大', '大'],
  // Super Scale of media (pp. 286, 428–429), and of the output of the project (p. 149).
  'Super Scale': ['超级缩放', 'スーパースケール'],
  'None': ['无', 'なし'],
  '2x': ['2x', '2x'],
  '3x': ['3x', '3x'],
  '4x': ['4x', '4x'],
  'Auto': ['自动', '自動'],
  'Enhanced': ['增强', '拡張'],
  'Sharpness': ['锐度', 'シャープネス'],
  'Noise Reduction': ['降噪', 'ノイズ除去'],
  'Low': ['低', '低'],
  'High': ['高', '高'],
  // The Smooth Cut transition (pp. 619–622, 1027).
  'Mode': ['模式', 'モード'],
  'Faster': ['更快', '高速'],
  'Better': ['更好', '高品質'],
  'Speed Warp': ['速度变形', 'スピードワープ'],
  // Master Settings of the Project Settings (pp. 141–149, 852, 115).
  'Frame Interpolation': ['帧插值', 'フレーム補間'],
  'Motion estimation mode': ['运动估计模式', 'モーション推定モード'],
  'Motion range': ['运动范围', 'モーション範囲'],
  'Output Scaling': ['输出缩放', '出力スケーリング'],
  'Speaker Detection': ['说话人检测', '話者検出'],
  'Automatic Smart Bins': ['自动智能素材箱', '自動スマートビン'],
  'Smart Bins for People': ['人物智能素材箱', '人物のスマートビン'],
  'Smart Bins for Sound Categories': ['音频类别智能素材箱', 'サウンドカテゴリーのスマートビン'],
  // The Motion Effects palette of the Color page: Spatial NR, of which UltraNR alone is made (pp. 3446–3451).
  'Spatial NR': ['空间降噪', '空間ノイズ除去'],
  'UltraNR': ['UltraNR', 'UltraNR'],
  'Radius': ['半径', '半径'],
  'Luma Threshold': ['亮度阈值', '輝度しきい値'],
  'Chroma Threshold': ['色度阈值', '色度しきい値'],
  'Link Luma and Chroma': ['联动亮度和色度', '輝度と色度を連動'],
  'NR Blend': ['降噪混合', 'ノイズ除去のブレンド'],
  'Analyze': ['分析', '解析'],
  'Analyzing': ['正在分析', '解析中'],
  'Show Patch': ['显示取样框', 'パッチを表示'],
  'Hide Patch': ['隐藏取样框', 'パッチを非表示'],
  // The cache of AI in the Render Cache panel of the Project Settings.
  'AI Cache': ['AI 缓存', 'AI キャッシュ'],
  'AI cache files': ['模型生成的内容', 'モデルが作成した内容'],
  'Delete AI Cache': ['删除 AI 缓存', 'AI キャッシュを削除'],
  'Not known': ['未知', '不明'],
  // What is said of the settings: how they are used, and why some cannot be set.
  'Motion Estimation and Motion Range are used where the Retime Process is Optical Flow.': [
    '运动估计和运动范围只在变速处理为“光流”时使用。', 'モーション推定とモーション範囲は、リタイム処理がオプティカルフローのときに使われます。',
  ],
  'Until Speed Warp has made a frame, the viewer shows the frame of optical flow in its place.': [
    '速度变形生成画面之前，检视器先显示光流的画面。', 'スピードワープがフレームを作成するまで、ビューアにはオプティカルフローのフレームが表示されます。',
  ],
  'Super Scale is set on the media: every clip of it is scaled.': [
    '超级缩放在源素材层级生效，引用该素材的所有片段均会同步放大。', 'スーパースケールはメディアに設定されるため、そのメディアのすべてのクリップが拡大されます。',
  ],
  'Camera raw is not scaled by Super Scale.': ['相机 RAW 不能使用超级缩放。', 'カメラ RAW はスーパースケールで拡大できません。'],
  "The project's Output Scaling gives Super Scale to media that sets none of its own.": [
    '未单独设置超级缩放的素材，将沿用项目设置中的“输出缩放”。', 'プロジェクトの出力スケーリングにより、個別に設定していないメディアにもスーパースケールが適用されます。',
  ],
  'Generate now': ['立即生成', '今すぐ生成'],
  'Until the file of Super Scale is made, the viewer scales the picture as it scales any.': [
    '超级缩放文件生成完毕前，检视器先按常规方式缩放画面。', 'スーパースケールのファイルが作成されるまで、ビューアでは通常の方法で拡大されます。',
  ],
  'On the processor this takes minutes for each second of the clip.': [
    '仅用 CPU 处理时，每 1 秒片段可能需要数分钟。', 'プロセッサーでは、クリップの 1 秒ごとに数分かかります。',
  ],
  'Smooth Cut works best when it is short: two to six frames.': [
    '平滑剪辑在时长较短（2 至 6 帧）时效果最佳。', 'スムースカットは短いほど効果的です。2～6 フレームが目安です。',
  ],
  'Faster morphs between the last picture before the cut and the first after it; Better keeps the motion of what is filmed.': [
    '“更快”在剪辑点前的最后一帧和之后的第一帧之间变形过渡；“更好”会保留拍摄主体的运动趋势。',
    '「高速」はカット前の最後のフレームと後の最初のフレームの間で変形します。「高品質」は被写体の動きを保ちます。',
  ],
  'Off, the frames of the Smooth Cut are made by optical flow as they are drawn.': [
    '关闭后，平滑剪辑的过渡帧在渲染时由光流生成。', 'オフにすると、スムースカットのフレームは描画時にオプティカルフローで作成されます。',
  ],
  'The motion estimation and range of every clip that sets none of its own. Each clip keeps its own Retime Process.': [
    '作为未单独配置片段的默认运动估计与运动范围；变速处理方式仍保留各片段自身的设置。',
    '個別に設定していないクリップのモーション推定とモーション範囲です。リタイム処理はクリップごとの設定のままです。',
  ],
  'Default Super Scale for media without its own setting. Auto scales media that is at most half as wide and as high as its timeline.': [
    '用于未单独设置超级缩放的素材。“自动”会放大宽高均不超过时间线一半的素材。',
    '個別に設定していないメディアのスーパースケールです。「自動」では、幅と高さがタイムラインの半分以下のメディアを拡大します。',
  ],
  'Transcripts made from now on tell who speaks.': ['之后生成的转录会标出说话人。', '今後作成する文字起こしでは、話者が区別されます。'],
  'Collections of the people named and of the categories of sound are made by themselves.': [
    '会自动生成已命名人物和声音类别的集合。', '名前を付けた人物とサウンドカテゴリーのコレクションが自動で作成されます。',
  ],
  'UltraNR works on the first node that the source goes into. Choose that node to set it.': [
    'UltraNR 仅在连接源输入的首个节点上生效，请先选中该节点。',
    'UltraNR はソースが最初に入るノードでのみ機能します。そのノードを選んで設定してください。',
  ],
  'Motion Effects are of the picture of a clip: the grade of a timeline and those of a group hold none.': [
    '运动特效仅适用于视频片段，不支持时间线级或群组调色。',
    'モーションエフェクトはクリップの映像に対するものです。タイムラインやグループのグレードでは使えません。',
  ],
  'Motion Effects are of the picture of a clip: the grade of a photo holds none.': [
    '运动特效仅适用于视频片段，不支持照片调色。', 'モーションエフェクトはクリップの映像に対するものです。写真のグレードでは使えません。',
  ],
  'Analyze finds a flat part of the picture and sets both thresholds by its noise.': [
    '“分析”会在画面中寻找平坦区域，并根据其噪点自动设置两个阈值。', '「解析」は映像の平坦な部分を探し、そのノイズから 2 つのしきい値を設定します。',
  ],
  'Analyze needs the clip at the playhead.': ['请先将播放头移至片段上再执行“分析”。', '「解析」を使うには、再生ヘッドの位置にクリップが必要です。'],
  'Linked, Chroma Threshold follows Luma Threshold.': ['联动时，色度阈值跟随亮度阈值。', '連動中は、色度しきい値が輝度しきい値に合わせられます。'],
  'Radius is kept and does not change UltraNR.': ['半径值会保留，但不影响 UltraNR。', '半径は保存されますが、UltraNR には影響しません。'],
  'What models made for this project: frames of Speed Warp and UltraNR, masks, depth and analyses. It is made again when it is needed.': [
    '模型为本项目生成的缓存内容（包括速度变形与 UltraNR 帧、遮罩、深度图及分析结果），需要时会自动重新生成。',
    'モデルがこのプロジェクト用に作成した内容です。スピードワープと UltraNR のフレーム、マスク、深度、解析結果が含まれ、必要になると作り直されます。',
  ],
  'Delete what models made for this project? It is made again when it is needed, which can take a long time.': [
    '要删除模型为这个项目生成的内容吗？需要时会重新生成，这可能要花很长时间。',
    'モデルがこのプロジェクト用に作成した内容を削除しますか？必要になると作り直されますが、時間がかかることがあります。',
  ],
  'Deleted {size}.': ['已删除 {size}。', '{size} を削除しました。'],
  // What an export says while it waits before its first frame (PROTOCOL.md, "Rendering a timeline").
  'The export waits for Super Scale to make the files that it needs.': [
    '正在等待超级缩放生成所需文件，完成后继续导出。', '書き出しは、スーパースケールが必要なファイルを作成するのを待っています。',
  ],
  'The export waits for the stems of its sound to be made.': ['正在等待音轨分离生成完毕，完成后继续导出。', '書き出しは、サウンドのステムが作成されるのを待っています。'],
} as const;

export type PictureAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PictureAiSentence = Extract<PictureAiText, `${string}.`>;
export type PictureAiLabel = Exclude<PictureAiText, PictureAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PictureAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PictureAiLabel, string>;
const sentences = (language: Language): Record<PictureAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PictureAiSentence, string>;

/** Its labels, as `label.studio.pictureAi` of the catalogues has them. */
export const pictureAiLabelsEn = labels('en');
export const pictureAiLabelsZh = labels('zh');
export const pictureAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.pictureAi` of the catalogues has them. */
export const pictureAiHintsEn = sentences('en');
export const pictureAiHintsZh = sentences('zh');
export const pictureAiHintsJa = sentences('ja');
