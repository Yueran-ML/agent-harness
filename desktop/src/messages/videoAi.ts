/**
 * The words of the video jobs and of the AI tools of the pages (PROTOCOL.md, "Video jobs"), in English, Chinese and Japanese: each is
 * said by its English, as the jobs of photos are (`messages/photoJobs.ts`). They are the kinds of the jobs (and IntelliTrack, the
 * purpose of the tracker's models in the AI models panel), the stages that their progress tells (the export's Super Scale and Stems
 * among them), their outcomes, the time that is left, the items of the menus of AI Tools, and one sentence for each reason that a
 * job gives for what it did not do; a reason that has none of its own is said by "Try again. If the problem persists, check the log for details.".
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
  'No face was detected in the selected frames.': ['所选帧未检测到人脸。', '選択したフレームから顔を検出できませんでした。'],
  'The source media could not be read. Check its location.': ['无法读取源素材，请检查文件位置。', '素材を読み取れません。ファイルの場所を確認してください。'],
  'At least two usable angles are needed.': ['需要至少两个可用机位。', '使用できるアングルが 2 つ以上必要です。'],
  'This operation does not support retimed clips.': ['此操作不支持变速片段。', '速度を変更したクリップでは利用できません。'],
  'Frames without a tracked face': ['未跟踪到人脸的帧区间', '顔を追跡できなかったフレーム範囲'],
  'Optical flow failures': ['光流分析失败次数', 'オプティカルフローの失敗回数'],
  'Below target': ['低于目标值', '目標値との差'],
  'The requested music duration does not fit. Try a different duration.': ['无法匹配指定音乐时长，请调整时长。', '指定した音楽の長さに合わせられません。長さを変更してください。'],
  'Replace existing speaker assignments on the selected media?': ['覆盖所选素材已有的说话人标注？', '選択した素材の既存の話者割り当てを置き換えますか？'],
  'Skipped items': ['已跳过', 'スキップした項目'],
  'The track is locked.': ['该轨道已锁定。', 'このトラックはロックされています。'],
  'A frame of the timeline could not be drawn for the tracker.': [
    '无法读取时间线画面，跟踪没有进行。请重试。',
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
  'Dialogue Leveler': ['对白响度平衡器', 'ダイアログレベラー'],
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
  'Listening for silence': ['正在检测静音', '無音区間を検出中'],
  'Matching transcript': ['正在匹配转录文本', '文字起こしを照合中'],
  'Applying cuts': ['正在剪切', 'カットを適用中'],
  'Reading the sound': ['正在读取声音', 'サウンドを読み込み中'],
  'Finding speech': ['正在查找语音', '発話を検出中'],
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
  'Canceled': ['已取消', 'キャンセル済み'],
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
  'Not enough memory to run this model. Close other applications or use a smaller model.': ['内存不足，无法运行模型。请关闭其他应用或改用较小的模型。', 'メモリー不足です。他のアプリを終了するか、より小さなモデルを使ってください。'],
  'The inference runtime could not load. Check its installation and version.': ['推理运行库加载失败。请检查安装和版本。', '推論ランタイムを読み込めません。インストールとバージョンを確認してください。'],
  'The model file is invalid. Import a valid model file.': ['模型文件格式无效。请重新导入正确的模型文件。', 'モデルファイルが無効です。正しいファイルを再度読み込んでください。'],
  'The model file is damaged. Replace it with a verified copy.': ['模型文件已损坏。请替换为经过验证的文件。', 'モデルが破損しています。検証済みのファイルに置き換えてください。'],
  'This model cannot be downloaded yet. Import the original files manually.': ['该模型尚未开放下载，请手动导入原始文件。', 'このモデルはまだダウンロードできません。元のファイルを手動で読み込んでください。'],
  'Unable to read or write the model files. Check access and disk space.': ['无法读写模型文件，请检查访问权限和磁盘空间。', 'モデルファイルを読み書きできません。アクセス権と空き容量を確認してください。'],
  'The model failed during inference. Check the error details.': ['模型运行失败，请查看错误详情。', '推論中にエラーが発生しました。詳細を確認してください。'],
  'A model that this needs is not installed.': ['这项操作需要的模型还没有安装。', '必要なモデルがインストールされていません。'],
  'It was canceled.': ['已取消。', 'キャンセルされました。'],
  'This feature is unavailable in this version.': ['该功能暂未实现。', 'この機能はまだできていません。'],
  'The engine does not know this kind of job.': ['引擎不支持此类任务。', 'この種類のジョブはエンジンにありません。'],
  'The job was asked with settings that its kind does not take.': [
    '任务参数中包含该任务类型不支持的设置。', 'この種類のジョブが受け付けない設定が含まれています。',
  ],
  'This needs the engine, and this preview has none.': [
    '此操作需要本地引擎支持，当前预览环境不可用。', 'これにはエンジンが必要ですが、このプレビューにはエンジンがありません。',
  ],
  'Free / reserved / cache limit': ['可用 / 预留 / 缓存上限', '空き / 予約 / キャッシュ上限'],
  'Clear AI cache or raise its limit.': ['请清理 AI 缓存或提高缓存上限。', 'AI キャッシュを削除するか上限を増やしてください。'],
  'Free disk space beyond the reserve.': ['请在预留空间之外再腾出磁盘空间。', '予約分を超える空き容量を確保してください。'],
  'Disk space could not be determined.': ['无法确定磁盘可用空间。', 'ディスクの空き容量を確認できません。'],
  'There is not enough free space on the disk.': ['磁盘可用空间不足。', 'ディスクの空き容量が足りません。'],
  "The graphics card's memory is full, so the model runs on the processor.": [
    '显存不足，模型已切换至 CPU 运行。', 'グラフィックカードのメモリーがいっぱいのため、モデルはプロセッサーで実行されます。',
  ],
  'The Better depth model is missing. Used the Faster model instead.': [
    '未安装“更好”档深度模型，已使用“更快”档模型。', '「高品質」の深度モデルが未導入のため、「高速」のモデルを使いました。',
  ],
  'On the processor, the depth of Better is made by the model of Faster.': [
    '使用 CPU 运行时，“更好”档深度图将改用“更快”档模型生成。', 'プロセッサーでは、「高品質」の深度を「高速」のモデルで作成しました。',
  ],
  'This media has no transcript yet.': ['该素材尚未转录。', 'このメディアにはまだ文字起こしがありません。'],
  'Used signal analysis without an AI model.': ['本次使用信号分析，未使用 AI 模型。', '今回は AI モデルを使用せず信号を分析しました。'],
  'Some lines could not be matched.': ['部分台词未匹配。', '一致しない台詞があります。'],
  'No silence met the current settings.': ['未找到符合当前设置的静音区间。', '現在の設定に一致する無音区間はありません。'],
  'No speech was found in the sound.': ['音频中未检测到人声语音。', 'オーディオから発話を検出できませんでした。'],
  'There is no media to work on.': ['没有可处理的素材。', '処理するメディアがありません。'],
  'The rhythm is weak. Check the beat positions before editing.': ['节奏不明显，请在剪辑前核对节拍位置。', 'リズムが弱いため、編集前にビートの位置を確認してください。'],
  'No beats were found in the sound.': ['声音里没有找到节拍。', 'オーディオにビートが見つかりませんでした。'],
  'Files that go with this model are not beside the file chosen.': [
    '这个模型需要的配套文件不在所选文件旁边。', 'このモデルと一緒に必要なファイルが、選んだファイルの隣にありません。',
  ],
  'No model that is installed transcribes this language.': [
    '已安装的模型都无法转录这种语言。', 'この言語を文字起こしできるモデルがインストールされていません。',
  ],
  'Another operation is using this resource. Wait for it to finish and retry.': ['资源正被占用，请等当前操作完成后重试。', '別の処理が使用中です。完了後に再試行してください。'],
  'A required item is missing. Refresh the project and select it again.': ['找不到所需项目，请刷新后重新选择。', '対象が見つかりません。更新して選び直してください。'],
  'Select a frame within the clip and try again.': ['请在片段范围内选择一帧后重试。', 'クリップ内のフレームを選んで再試行してください。'],
  'Try again. If the problem persists, check the log for details.': ['操作失败，请重试。如果问题持续，请查看日志。', '再試行してください。問題が続く場合はログをご確認ください。'],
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
  transcribing: 'Recognizing speech', listening: 'Listening for silence', matching: 'Matching transcript', cutting: 'Applying cuts',
  queued: 'Queued', reading_sound: 'Reading the sound', finding_speech: 'Finding speech', recognising_speech: 'Recognizing speech',
  aligning_words: 'Aligning words', speakers: 'Speakers', reading_frames: 'Reading frames', running_model: 'Running the model',
  tracking: 'Tracking', writing: 'Writing', encoding: 'Encoding', committing: 'Committing', super_scale: 'Super Scale', stems: 'Stems',
} as const satisfies Record<string, VideoAiLabel>;

/** The sentence of each reason that a video job gives for what it did not do. `yielded` is never shown, and has none. */
export const VIDEO_AI_REASONS = {
  no_range: 'Mark In and Out on the timeline: Auto tracks the frames between them.',
  no_room: 'The requested music duration does not fit. Try a different duration.',
  locked: 'The track is locked.',
  unreadable: 'The source media could not be read. Check its location.',
  no_face: 'No face was detected in the selected frames.',
  angles: 'At least two usable angles are needed.',
  retimed: 'This operation does not support retimed clips.',
  draw: 'A frame of the timeline could not be drawn for the tracker.',
  stale: 'The project changed while this ran, so nothing was applied.',
  stale_revision: 'The project changed while this ran, so nothing was applied.',
  frame: 'A frame of the timeline could not be drawn for the tracker.',
  busy: 'Another operation is using this resource. Wait for it to finish and retry.',
  missing: 'A required item is missing. Refresh the project and select it again.',
  out_of_range: 'Select a frame within the clip and try again.',
  model_memory: 'Not enough memory to run this model. Close other applications or use a smaller model.',
  model_runtime: 'The inference runtime could not load. Check its installation and version.',
  model_invalid: 'The model file is invalid. Import a valid model file.',
  model_corrupt: 'The model file is damaged. Replace it with a verified copy.',
  model_unpinned: 'This model cannot be downloaded yet. Import the original files manually.',
  model_io: 'Unable to read or write the model files. Check access and disk space.',
  model_run: 'The model failed during inference. Check the error details.',
  model: 'A model that this needs is not installed.',
  cancelled: 'It was canceled.',
  not_yet: 'This feature is unavailable in this version.',
  job_kind: 'The engine does not know this kind of job.',
  job_fields: 'The job was asked with settings that its kind does not take.',
  mock: 'This needs the engine, and this preview has none.',
  disk_space: 'There is not enough free space on the disk.',
  vram: "The graphics card's memory is full, so the model runs on the processor.",
  vda_missing: 'The Better depth model is missing. Used the Faster model instead.',
  vda_cpu: 'On the processor, the depth of Better is made by the model of Faster.',
  no_transcript: 'This media has no transcript yet.',
  no_speech: 'No speech was found in the sound.',
  no_media: 'There is no media to work on.',
  weak_beat: 'The rhythm is weak. Check the beat positions before editing.',
  no_beats: 'No beats were found in the sound.',
  with_missing: 'Files that go with this model are not beside the file chosen.',
  language: 'No model that is installed transcribes this language.',
  failed: 'Try again. If the problem persists, check the log for details.',
} as const satisfies Record<string, VideoAiSentence>;
/** A reason that a video job gives, which has a sentence of its own. */
export type VideoAiReason = keyof typeof VIDEO_AI_REASONS;

/** The label of each Track Category of a audio track, the items of its header's menu, and of none. */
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
