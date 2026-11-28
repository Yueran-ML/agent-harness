/**
 * The words of the Scene Detect window of the Media page and of Detect Scene Cuts (PROTOCOL.md, "Scene cuts"; Reference Manual 20,
 * pp. 458–464), in English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`):
 * the window's parts (its viewers, its transport, the graph of probabilities with its threshold, the cut list and its Options), the
 * dialog of Detect Scene Cuts (its threshold, method and tracks), and a sentence for each thing that either tells.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.scenes`, and its sentences (which end with one)
 * under `hint.studio.scenes`. `{n}` is said with a count in its place.
 */
const entries = {
  // The window, and what it says of the media and its analysis.
  'Scene Detect': ['场景检测', 'シーン検出'],
  'Found by TransNetV2': ['由 TransNetV2 检测', 'TransNetV2 で検出'],
  'Found by the classic method': ['由传统方法检测', '従来の方法で検出'],
  'Analysed': ['已分析', '分析済み'],
  'Playhead': ['播放头', '再生ヘッド'],
  // The three viewers (p. 459).
  'Last frame of the outgoing shot': ['前一镜头的最后一帧', '前のショットの最後のフレーム'],
  'First frame of the incoming shot': ['后一镜头的第一帧', '次のショットの最初のフレーム'],
  'Second frame of the incoming shot': ['后一镜头的第二帧', '次のショットの 2 番目のフレーム'],
  // The transport, In, Out, Prune and Show Cut List (pp. 460–461).
  'First Frame': ['第一帧', '最初のフレーム'],
  'Step Back': ['后退一帧', '1 フレーム戻る'],
  'Play Reverse': ['反向播放', '逆再生'],
  'Stop': ['停止', '停止'],
  'Play Forward': ['正向播放', '順再生'],
  'Step Forward': ['前进一帧', '1 フレーム進む'],
  'Last Frame': ['最后一帧', '最後のフレーム'],
  'In': ['入点', 'イン点'],
  'Out': ['出点', 'アウト点'],
  'Prune': ['精简', '間引き'],
  'Show Cut List': ['显示剪切点列表', 'カットリストを表示'],
  // The graph and the controls under it (pp. 461–462).
  'Probability of a cut': ['剪切点概率', 'カットの確率'],
  'Cut threshold': ['剪切阈值', 'カットのしきい値'],
  'Auto Scene Detect': ['自动场景检测', '自動シーン検出'],
  'Add': ['添加', '追加'],
  'Delete': ['删除', '削除'],
  'Zoom': ['缩放', 'ズーム'],
  // The cut list (p. 462).
  'Cut List': ['剪切点列表', 'カットリスト'],
  'Number': ['序号', '番号'],
  'Frame': ['帧', 'フレーム'],
  'Timecode': ['时间码', 'タイムコード'],
  '{n} cuts': ['{n} 个剪切点', '{n} 個のカット'],
  'Add Cuts to Media Pool': ['将剪切点添加到媒体池', 'カットをメディアプールに追加'],
  // The Options menu (p. 463).
  'Options': ['选项', 'オプション'],
  'Reset Zoom': ['重置缩放', 'ズームをリセット'],
  'Reset Marks': ['重置标记', 'マークをリセット'],
  'Prune Scene Cuts': ['精简场景剪切点', 'シーンカットを間引き'],
  'Save Scene Cuts…': ['保存场景剪切点…', 'シーンカットを保存…'],
  'Load Scene Cuts…': ['载入场景剪切点…', 'シーンカットを読み込み…'],
  'Auto Cue': ['自动定位', 'オートキュー'],
  // The dialog of Detect Scene Cuts.
  'Threshold': ['阈值', 'しきい値'],
  'Method': ['方法', '方法'],
  'Neural Engine (TransNetV2)': ['神经引擎（TransNetV2）', 'ニューラルエンジン（TransNetV2）'],
  'Classic (no model)': ['传统方法（无需模型）', '従来の方法（モデル不要）'],
  'Auto Track Selector': ['自动轨道选择器', '自動トラックセレクター'],
  'Locked': ['已锁定', 'ロック中'],
  'Between In and Out only': ['仅限入点到出点之间', 'イン点とアウト点の間のみ'],
  'Detect': ['检测', '検出'],
  // What the window tells.
  'No cuts were found in this media.': ['这个媒体里没有找到剪切点。', 'このメディアにカットは見つかりませんでした。'],
  'This media has not been analysed yet. Press Auto Scene Detect to find its cuts.': [
    '这个媒体还没有分析过。按“自动场景检测”来查找它的剪切点。', 'このメディアはまだ分析されていません。「自動シーン検出」を押すとカットを検出します。',
  ],
  'TransNetV2 is not installed, so the cuts are found by the classic method, which needs no model.': [
    'TransNetV2 还没有安装，所以由不需要模型的传统方法查找剪切点。', 'TransNetV2 がインストールされていないため、モデルを使わない従来の方法でカットを検出します。',
  ],
  'Media with moving pictures is needed to find scene cuts.': ['要检测场景剪切点，需要有动态画面的媒体。', 'シーンカットを検出するには、動画のあるメディアが必要です。'],
  'This media is not in the project.': ['项目里没有这个媒体。', 'このメディアはプロジェクトにありません。'],
  'The analysis of this media could not be read.': ['无法读取这个媒体的分析结果。', 'このメディアの分析結果を読み込めませんでした。'],
  'Cuts within one frame of each other between In and Out are pruned to the most likely one.': [
    '入点到出点之间彼此相距一帧以内的剪切点，只保留概率最高的一个。', 'イン点とアウト点の間で 1 フレーム以内に並ぶカットは、確率が最も高いものだけを残します。',
  ],
  '{n} clips were added to the media pool.': ['已将 {n} 个片段添加到媒体池。', '{n} 個のクリップをメディアプールに追加しました。'],
  'At most 4095 cuts are added to the media pool at once.': ['一次最多只能把 4095 个剪切点添加到媒体池。', '一度にメディアプールに追加できるカットは 4095 個までです。'],
  'The cut list was saved.': ['剪切点列表已保存。', 'カットリストを保存しました。'],
  'The cut list was loaded.': ['剪切点列表已载入。', 'カットリストを読み込みました。'],
  'This file is not a cut list of the Scene Detect window.': ['这个文件不是场景检测窗口的剪切点列表。', 'このファイルはシーン検出ウィンドウのカットリストではありません。'],
  'This cut list is of another media.': ['这个剪切点列表属于另一个媒体。', 'このカットリストは別のメディアのものです。'],
  'This cut list was made at another frame rate.': ['这个剪切点列表是按另一种帧率制作的。', 'このカットリストは別のフレームレートで作成されました。'],
  'Files cannot be chosen or saved here.': ['这里无法选择或保存文件。', 'ここではファイルを選択または保存できません。'],
  // What Detect Scene Cuts tells.
  'This timeline is not in the project.': ['项目里没有这条时间线。', 'このタイムラインはプロジェクトにありません。'],
  'This timeline has no clips with moving pictures to cut.': ['这条时间线上没有可以切开的动态画面片段。', 'このタイムラインには、カットできる動画のクリップがありません。'],
  'Each clip of the tracks chosen is cut where a new shot begins, at the frames whose probability of a cut is the threshold or more.': [
    '所选轨道上的每个片段都会在新镜头开始的地方切开，也就是剪切点概率达到或超过阈值的帧。',
    '選んだトラックの各クリップを、新しいショットが始まる位置、つまりカットの確率がしきい値以上のフレームでカットします。',
  ],
  'Clips on locked tracks are left as they are.': ['锁定轨道上的片段保持原样。', 'ロックされたトラックのクリップはそのままです。'],
  'The timeline has no In and Out points, so the whole timeline is used.': ['时间线没有入点和出点，所以使用整条时间线。', 'タイムラインにイン点とアウト点がないため、タイムライン全体を使います。'],
  'Choose at least one track of picture.': ['至少选择一条视频轨道。', 'ビデオトラックを 1 つ以上選んでください。'],
  '{n} cuts were made.': ['已切开 {n} 处。', '{n} か所をカットしました。'],
  'No cuts were made.': ['没有切开任何地方。', 'カットした箇所はありませんでした。'],
  'The files of some media could not be read, so their clips were left as they are.': [
    '有些媒体的文件无法读取，所以它们的片段保持原样。', '一部のメディアのファイルを読み込めなかったため、そのクリップはそのままです。',
  ],
} as const;

export type ScenesText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type ScenesSentence = Extract<ScenesText, `${string}.`>;
export type ScenesLabel = Exclude<ScenesText, ScenesSentence>;

/** The label of each method of finding cuts, as a job names it (`method`). */
export const SCENE_METHODS = {
  model: 'Neural Engine (TransNetV2)', classic: 'Classic (no model)',
} as const satisfies Record<string, ScenesLabel>;

/** What the window says of the method that found the cuts that it shows. */
export const SCENE_FOUND_BY = {
  model: 'Found by TransNetV2', classic: 'Found by the classic method',
} as const satisfies Record<string, ScenesLabel>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<ScenesLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<ScenesLabel, string>;
const sentences = (language: Language): Record<ScenesSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<ScenesSentence, string>;

/** Its labels, as `label.studio.scenes` of the catalogues has them. */
export const scenesLabelsEn = labels('en');
export const scenesLabelsZh = labels('zh');
export const scenesLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.scenes` of the catalogues has them. */
export const scenesHintsEn = sentences('en');
export const scenesHintsZh = sentences('zh');
export const scenesHintsJa = sentences('ja');
