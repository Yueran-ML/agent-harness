/**
 * The words of the video jobs and of the AI tools of the pages (PROTOCOL.md, "Video jobs"), in English, Chinese and Japanese: each is
 * said by its English, as the jobs of photos are (`messages/photoJobs.ts`). They are the kinds of the jobs (and IntelliTrack, the
 * purpose of the tracker's models in the AI models panel), the stages that their progress tells (the export's Super Scale and Stems
 * among them), their outcomes, the time that is left, the items of the menus of AI Tools, and one sentence for each reason that a
 * job gives for what it did not do; a reason that has none of its own is said by "It failed.".
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.videoAi`, and what is a sentence (which ends with one) under `hint.studio.videoAi`.
 * `About {n} min left` is said with the minutes in place of `{n}`.
 */
const entries = {
  'Mark In and Out on the timeline: Auto tracks the frames between them.': [
    '请在时间线上标记入点和出点，自动模式将跟踪其间的帧。',
    'タイムラインにイン点とアウト点を付けてください。自動ではその間のフレームをトラッキングします。',
  ],
  'The track is locked.': ['该轨道已锁定。', 'このトラックはロックされています。'],
  'A frame of the timeline could not be drawn for the tracker.': [
    '无法为跟踪器绘制时间线的帧。',
    'トラッカーのためにタイムラインのフレームを描画できませんでした。',
  ],

  // The kinds of the jobs, and the purpose of the tracker of points.
  'Transcribe': ['转录', '文字起こし'],
  'Speaker Detection': ['说话人检测', '話者検出'],
  'Create Subtitles from Audio': ['从音频创建字幕', 'オーディオから字幕を作成'],
  'IntelliScript': ['IntelliScript', 'IntelliScript'],
  'Remove Silence': ['移除静音', '無音を削除'],
  'AI Checkerboard to New Tracks': ['AI 棋盘格分配到新轨道', 'AI チェッカーボードで新規トラックへ'],
  'Scene Cut Analysis': ['场景切点分析', 'シーンカット解析'],
  'Detect Scene Cuts': ['检测场景切点', 'シーンカットを検出'],
  'Analyze clips for people': ['分析片段中的人物', 'クリップの人物を解析'],
  'Audio Classification': ['音频分类', 'オーディオ分類'],
  'Detect Music Beats': ['检测音乐节拍', '音楽のビートを検出'],
  'Smart Reframe': ['智能重构图', 'スマートリフレーム'],
  'Multicam SmartSwitch': ['多机位智能切换', 'マルチカムのスマートスイッチ'],
  'Speed Warp': ['速度变形', 'スピードワープ'],
  'Smooth Cut': ['平滑剪辑', 'スムースカット'],
  'Super Scale': ['超级缩放', 'スーパースケール'],
  'UltraNR': ['UltraNR', 'UltraNR'],
  'Magic Mask': ['魔法遮罩', 'マジックマスク'],
  'Person Parts': ['人物部位', '人物のパーツ'],
  'Depth Map': ['深度图', '深度マップ'],
  'Relight': ['重新照明', 'リライト'],
  'Object Removal': ['物体移除', 'オブジェクト除去'],
  'Face Refinement': ['面部修饰', '顔の補正'],
  'AI Audio Separation': ['AI 音频分离', 'AI オーディオ分離'],
  'Dialogue Leveler': ['对白响度均衡器', 'ダイアログレベラー'],
  'AI Audio Assistant': ['AI 音频助手', 'AI オーディオアシスタント'],
  'AI Music Editor': ['AI 音乐编辑器', 'AI ミュージックエディター'],
  'Audio Panning to Video': ['按画面声像定位', 'ビデオに合わせたオーディオパン'],
  'IntelliTrack': ['IntelliTrack', 'IntelliTrack'],
  // IntelliTrack's (V2-14): the choice of the Fusion Tracker's IntelliTrack and Point, and what is said where its models are
  // not installed or fail.
  'Point': ['点跟踪', 'ポイント'],
  'Tracking mode': ['跟踪方式', 'トラッキング方式'],
  'IntelliTrack needs BootsTAPIR or VitTrack, and neither is installed. Download one in the AI models of the Project Settings.': [
    'IntelliTrack 需要 BootsTAPIR 或 VitTrack，但两者都没有安装。请在项目设置的 AI 模型中下载其中一个。',
    'IntelliTrack には BootsTAPIR または VitTrack が必要ですが、どちらもインストールされていません。プロジェクト設定の AI モデルでどちらかをダウンロードしてください。',
  ],
  'The model of IntelliTrack failed, so the track stopped. The frames already tracked are kept.': [
    'IntelliTrack 的模型运行失败，跟踪已停止。已经跟踪的帧会保留。',
    'IntelliTrack のモデルが失敗したため、トラッキングを停止しました。トラッキング済みのフレームは保持されます。',
  ],
  // The stages that the progress of a job tells; the export's own are Super Scale (above) and Stems.
  'Detecting music': ['正在检测音乐', '音楽を検出中'],
  'Creating subtitles': ['正在创建字幕', '字幕を作成中'],
  'Warping frames': ['正在生成中间画面', '中間フレームを生成中'],
  'Morphing frames': ['正在生成变形画面', 'モーフィングを生成中'],
  'Processing sound': ['正在处理声音', '音声を処理中'],
  'Queued': ['排队中', '待機中'],
  'Reading the sound': ['正在读取声音', 'サウンドを読み込み中'],
  'Finding speech': ['正在查找语音', '音声を検出中'],
  'Recognizing speech': ['正在识别语音', '音声を認識中'],
  'Aligning words': ['正在对齐字词', '単語の位置を合わせ中'],
  'Speakers': ['说话人', '話者'],
  'Reading frames': ['正在读取画面', 'フレームを読み込み中'],
  'Running the model': ['正在运行模型', 'モデルを実行中'],
  'Tracking': ['正在跟踪', 'トラッキング中'],
  'Writing': ['正在写入', '書き込み中'],
  'Encoding': ['正在编码', 'エンコード中'],
  'Committing': ['正在应用更改', '変更を適用中'],
  'Stems': ['分轨', 'ステム'],
  // What can be done to a job, and how it ended.
  'Cancel': ['取消', 'キャンセル'],
  'Done': ['完成', '完了'],
  'Cancelled': ['已取消', 'キャンセル済み'],
  'Failed': ['失败', '失敗'],
  // The time that is left of a job, by its estimate.
  'About {n} min left': ['大约还剩 {n} 分钟', '残り約 {n} 分'],
  'Less than a minute left': ['还剩不到一分钟', '残り 1 分未満'],
  // The items of the menus of AI Tools (the media pool, the timeline, Fairlight, the multicam clip and the header of a track).
  'AI Tools': ['AI 工具', 'AI ツール'],
  'Audio Transcription': ['音频转录', 'オーディオの文字起こし'],
  'Transcribe Audio': ['转录音频', 'オーディオを文字起こし'],
  'Transcribe Missing Clips': ['转录未转录的片段', '未処理のクリップを文字起こし'],
  'Clear Transcription': ['清除转录', '文字起こしを消去'],
  'Open Transcription': ['打开转录', '文字起こしを開く'],
  'Import Subtitles': ['导入字幕', '字幕を読み込み'],
  'Analyze': ['分析', '解析'],
  'Clear Classification': ['清除分类', '分類を消去'],
  'Scene Cut Detector': ['场景切点检测器', 'シーンカット検出'],
  'People': ['人物', '人物'],
  'Create New Timeline Using IntelliScript': ['使用 IntelliScript 创建新时间线', 'IntelliScript で新規タイムラインを作成'],
  'IntelliCut': ['IntelliCut', 'IntelliCut'],
  'Dialogue Matcher': ['对白匹配器', 'ダイアログマッチャー'],
  // The Voiceover dialog of the Fairlight page, which speaks a text with Breeze TTS 2.
  'Voiceover…': ['配音…', 'ボイスオーバー…'],
  'Track Category': ['轨道类别', 'トラックカテゴリー'],
  'Dialogue': ['对白', 'ダイアログ'],
  'Music': ['音乐', '音楽'],
  'Effects': ['音效', '効果音'],
  'Other': ['其他', 'その他'],
  'None': ['无', 'なし'],
  // Why a job did not do what it was asked: one sentence for each reason.
  'The project changed while this ran, so nothing was applied.': [
    '运行期间项目有了改动，所以没有应用任何更改。', '実行中にプロジェクトが変更されたため、何も適用しませんでした。',
  ],
  'A model that this needs is not installed.': ['这项操作需要的模型还没有安装。', '必要なモデルがインストールされていません。'],
  'It was cancelled.': ['已取消。', 'キャンセルされました。'],
  'This is not built yet.': ['该功能暂未实现。', 'この機能はまだできていません。'],
  'The engine does not know this kind of job.': ['引擎不支持此类任务。', 'この種類のジョブはエンジンにありません。'],
  'The job was asked with settings that its kind does not take.': [
    '任务参数中包含该任务类型不支持的设置。', 'この種類のジョブが受け付けない設定が含まれています。',
  ],
  'This needs the engine, and this preview has none.': [
    '此操作需要本地引擎支持，当前预览环境不可用。', 'これにはエンジンが必要ですが、このプレビューにはエンジンがありません。',
  ],
  'There is not enough free space on the disk.': ['磁盘可用空间不足。', 'ディスクの空き容量が足りません。'],
  "The graphics card's memory is full, so the model runs on the processor.": [
    '显存不足，模型已切换至 CPU 运行。', 'グラフィックカードのメモリーがいっぱいのため、モデルはプロセッサーで実行されます。',
  ],
  'On the processor, the depth of Better is made by the model of Faster.': [
    '使用 CPU 运行时，“更好”档深度图将改用“更快”档模型生成。', 'プロセッサーでは、「高品質」の深度を「高速」のモデルで作成しました。',
  ],
  'This media has no transcript yet.': ['该素材尚未转录。', 'このメディアにはまだ文字起こしがありません。'],
  'No speech was found in the sound.': ['音频中未检测到人声语音。', 'サウンドに音声が見つかりませんでした。'],
  'There is no media to work on.': ['没有可处理的素材。', '処理するメディアがありません。'],
  'No beats were found in the sound.': ['声音里没有找到节拍。', 'サウンドにビートが見つかりませんでした。'],
  'Files that go with this model are not beside the file chosen.': [
    '这个模型需要的配套文件不在所选文件旁边。', 'このモデルと一緒に必要なファイルが、選んだファイルの隣にありません。',
  ],
  'No model that is installed transcribes this language.': [
    '已安装的模型都无法转录这种语言。', 'この言語を文字起こしできるモデルがインストールされていません。',
  ],
  'It failed.': ['操作失败了。', '失敗しました。'],
} as const;

export type VideoAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type VideoAiSentence = Extract<VideoAiText, `${string}.`>;
export type VideoAiLabel = Exclude<VideoAiText, VideoAiSentence>;

/** The label of each kind of video job (PROTOCOL.md, "Video jobs"), and of IntelliTrack, the purpose `video:intellitrack` of the AI models panel. */
export const VIDEO_AI_KINDS = {
  transcribe: 'Transcribe', speakers: 'Speaker Detection', subtitles: 'Create Subtitles from Audio', intelliscript: 'IntelliScript',
  remove_silence: 'Remove Silence', checkerboard: 'AI Checkerboard to New Tracks', scene_cuts: 'Scene Cut Analysis', detect_cuts: 'Detect Scene Cuts',
  people: 'Analyze clips for people', classify_sound: 'Audio Classification', beats: 'Detect Music Beats', reframe: 'Smart Reframe',
  smart_switch: 'Multicam SmartSwitch', speed_warp: 'Speed Warp', smooth_cut: 'Smooth Cut', super_scale: 'Super Scale', ultra_nr: 'UltraNR',
  magic_mask: 'Magic Mask', parts: 'Person Parts', depth: 'Depth Map', normals: 'Relight', object_removal: 'Object Removal',
  face_track: 'Face Refinement', stems: 'AI Audio Separation', leveler: 'Dialogue Leveler', audio_assistant: 'AI Audio Assistant',
  music_edit: 'AI Music Editor', audio_pan: 'Audio Panning to Video', intellitrack: 'IntelliTrack',
} as const satisfies Record<string, VideoAiLabel>;
/** A kind of video job, or `intellitrack`, the purpose of the tracker of points. */
export type VideoAiKind = keyof typeof VIDEO_AI_KINDS;

/**
 * The label of each stage that the progress of a video job tells, by the stage it gives (`video.job.progress`), and of the stages of
 * an export that waits for Super Scale and for the stems (`render.progress`). A stage that is not here is shown as Running the model.
 */
export const VIDEO_AI_STAGES = {
  music: 'Detecting music', subtitles: 'Creating subtitles', warping: 'Warping frames', morphing: 'Morphing frames', processing: 'Processing sound',
  queued: 'Queued', reading_sound: 'Reading the sound', finding_speech: 'Finding speech', recognising_speech: 'Recognizing speech',
  aligning_words: 'Aligning words', speakers: 'Speakers', reading_frames: 'Reading frames', running_model: 'Running the model',
  tracking: 'Tracking', writing: 'Writing', encoding: 'Encoding', committing: 'Committing', super_scale: 'Super Scale', stems: 'Stems',
} as const satisfies Record<string, VideoAiLabel>;

/** The sentence of each reason that a video job gives for what it did not do. `yielded` is never shown, and has none. */
export const VIDEO_AI_REASONS = {
  no_range: 'Mark In and Out on the timeline: Auto tracks the frames between them.',
  locked: 'The track is locked.',
  draw: 'A frame of the timeline could not be drawn for the tracker.',
  stale: 'The project changed while this ran, so nothing was applied.',
  model: 'A model that this needs is not installed.',
  cancelled: 'It was cancelled.',
  not_yet: 'This is not built yet.',
  job_kind: 'The engine does not know this kind of job.',
  job_fields: 'The job was asked with settings that its kind does not take.',
  mock: 'This needs the engine, and this preview has none.',
  disk_space: 'There is not enough free space on the disk.',
  vram: "The graphics card's memory is full, so the model runs on the processor.",
  vda_cpu: 'On the processor, the depth of Better is made by the model of Faster.',
  no_transcript: 'This media has no transcript yet.',
  no_speech: 'No speech was found in the sound.',
  no_media: 'There is no media to work on.',
  no_beats: 'No beats were found in the sound.',
  with_missing: 'Files that go with this model are not beside the file chosen.',
  language: 'No model that is installed transcribes this language.',
  failed: 'It failed.',
} as const satisfies Record<string, VideoAiSentence>;
/** A reason that a video job gives, which has a sentence of its own. */
export type VideoAiReason = keyof typeof VIDEO_AI_REASONS;

/** The label of each Track Category of a track of sound, the items of its header's menu, and of none. */
export const VIDEO_AI_TRACK_CATEGORIES = {
  dialogue: 'Dialogue', music: 'Music', effects: 'Effects', other: 'Other', none: 'None',
} as const satisfies Record<string, VideoAiLabel>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<VideoAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<VideoAiLabel, string>;
const sentences = (language: Language): Record<VideoAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<VideoAiSentence, string>;

/** Its labels, as `label.studio.videoAi` of the catalogues has them. */
export const videoAiLabelsEn = labels('en');
export const videoAiLabelsZh = labels('zh');
export const videoAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.videoAi` of the catalogues has them. */
export const videoAiHintsEn = sentences('en');
export const videoAiHintsZh = sentences('zh');
export const videoAiHintsJa = sentences('ja');
