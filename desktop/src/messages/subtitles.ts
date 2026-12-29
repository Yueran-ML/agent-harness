/**
 * The words of the speech pages of the studio (spec of 2026-11-28 §17.4, §17.6), in English, Chinese and Japanese: each is said by
 * its English, as the jobs of the Photo page are (`messages/photoJobs.ts`). They are the words of the dialogs of Create Subtitles
 * from Audio, Import Subtitles, Create New Timeline Using IntelliScript, Remove Silence and AI Checkerboard to New Tracks, of the
 * Subtitles and Transcription panel of the Project Settings, and the sentences of the speech actions of the AI Tools menus. The
 * names of those dialogs (the items of the menus and the kinds of their jobs), the stages and endings of their jobs, the time left
 * and the reasons that a job gives are the words of the video jobs (`messages/videoAi.ts`), so that a dialog and the job bar say
 * the same.
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.subtitles`, and what is a sentence (which ends with one) under `hint.studio.subtitles`.
 * The caption styles of wave 4 add theirs here too.
 */
const entries = {
  // The Subtitles and Transcription panel of the Project Settings (Reference Manual 20, p. 161), whose settings the dialogs start from.
  'Subtitles and Transcription': ['字幕和转录', '字幕と文字起こし'],
  'Subtitles': ['字幕', '字幕'],
  'Transcription': ['转录', '文字起こし'],
  'Max Characters per Line': ['每行最多字符数', '1 行あたりの最大文字数'],
  'Minimum Caption Duration': ['字幕最短时长', '字幕の最短表示時間'],
  'Maximum Characters per Second': ['每秒最多字符数', '1 秒あたりの最大文字数'],
  'Lines': ['行数', '行数'],
  'Single': ['单行', '1 行'],
  'Double': ['双行', '2 行'],
  'Gap Between Subtitles': ['字幕间隔', '字幕の間隔'],
  'frames': ['帧', 'フレーム'],
  'seconds': ['秒', '秒'],
  'Transcription Language': ['转录语言', '文字起こしの言語'],
  'Language': ['语言', '言語'],
  'Auto': ['自动', '自動'],
  // Create Subtitles from Audio (pp. 1090–1092).
  'Between In and Out only': ['仅限入点和出点之间', 'イン点とアウト点の間のみ'],
  'Create': ['创建', '作成'],
  // Import Subtitles (an SRT or WebVTT file into a track of subtitles).
  'Choose File': ['选择文件', 'ファイルを選択'],
  'File': ['文件', 'ファイル'],
  'Import into': ['导入到', '読み込み先'],
  'New subtitle track': ['新建字幕轨道', '新しい字幕トラック'],
  'Replace a track': ['替换轨道', 'トラックを置き換え'],
  'Import': ['导入', '読み込み'],
  // Create New Timeline Using IntelliScript (pp. 856–857).
  'Script': ['剧本', '台本'],
  'Choose Script': ['选择剧本', '台本を選択'],
  'Timeline name': ['时间线名称', 'タイムライン名'],
  'Clips': ['片段', 'クリップ'],
  // Remove Silence of IntelliCut (pp. 3791–3792).
  'Reset to defaults': ['恢复默认设置', 'デフォルトに戻す'],
  'Find silence by': ['静音判断依据', '無音の判定'],
  'Sound level': ['音量电平', '音量レベル'],
  'Speech': ['语音', '発話'],
  'Threshold': ['阈值', 'しきい値'],
  'Pre Head': ['前导余量', 'プリヘッド'],
  'Post Tail': ['尾部余量', 'ポストテール'],
  'Minimum to Strip': ['最短移除时长', '削除する最短の長さ'],
  'Fade Head and Tail': ['首尾淡入淡出', '先頭と末尾をフェード'],
  'Ripple': ['波纹删除', 'リップル'],
  'Remove': ['移除', '削除'],
  // AI Checkerboard to New Tracks (pp. 3792–3793), whose progress is shown under the title of Resolve's dialog.
  'The selected clips': ['所选片段', '選択したクリップ'],
  'The In to Out range of the track': ['该轨道上入点到出点的范围', 'トラックのイン点からアウト点までの範囲'],
  'Start': ['开始', '開始'],
  'Transcribing Audio': ['正在转录音频', 'オーディオを文字起こし中'],
  // The models that a dialog needs, one choice or another.
  'or': ['或', 'または'],
  // What the dialogs and the panel say of what they do.
  'This replaces existing subtitles in the selected range.': ['此操作将替换所选范围内的现有字幕。', '選択範囲の既存の字幕を置き換えます。'],
  'Subtitles are made of what is said on the audio tracks that are turned on, and go into the highest subtitle track, or a new one.': [
    '字幕根据已打开的音频轨道上的语音生成，写入最上面的字幕轨道；没有字幕轨道时新建一条。',
    '字幕は有効なオーディオトラックの発話から作成され、いちばん上の字幕トラックに書き込まれます。字幕トラックがない場合は新しく作成します。',
  ],
  'Dialogue that overlaps on several tracks is not told apart: turn off the audio tracks that should not be heard.': [
    '多条轨道上重叠的对白无法自动区分，请先关闭无需识别的音频轨道。',
    '複数のトラックで重なった台詞は区別できません。不要なオーディオトラックは無効にしてください。',
  ],
  'The timeline has no In and Out points, so the whole timeline is used.': [
    '时间线没有设置入点和出点，所以会处理整条时间线。', 'タイムラインにイン点とアウト点がないため、タイムライン全体を使います。',
  ],
  'This timeline is not in the project.': ['项目里没有这条时间线。', 'このタイムラインはプロジェクトにありません。'],
  'Files can be chosen only in the desktop app.': ['只有在桌面应用里才能选择文件。', 'ファイルはデスクトップアプリでのみ選択できます。'],
  'Save the file as UTF-8 or UTF-16 and try again.': ['请将文件另存为 UTF-8 或 UTF-16 编码后重试。', 'ファイルを UTF-8 または UTF-16 で保存してから再試行してください。'],
  'Choose a text file of at most 16 MiB.': ['请选择不超过 16 MiB 的文本文件。', '16 MiB 以下のテキストファイルを選択してください。'],
  'The file could not be read.': ['无法读取这个文件。', 'ファイルを読み込めませんでした。'],
  'Choose an SRT or WebVTT file of subtitles.': ['请选择 SRT 或 WebVTT 字幕文件。', 'SRT または WebVTT の字幕ファイルを選択してください。'],
  'The language of a new track is taken from the name of the file, as in talk.zh.srt.': [
    '新轨道的语言取自文件名，例如 talk.zh.srt。', '新しいトラックの言語は、talk.zh.srt のようにファイル名から決まります。',
  ],
  'Choose a plain text file of the spoken lines alone, with a full stop after each sentence.': [
    '请选择只含台词的纯文本文件，每句话后面要有句号。',
    '台詞だけを書いたプレーンテキストのファイルを選択してください。各文の終わりには句点が必要です。',
  ],
  'The best take of each sentence goes on the first track, and the other takes go on tracks that are turned off.': [
    '每句台词的最佳一条放在第一条轨道上，其余各条放在已关闭的轨道上。',
    '各文で最も良いテイクを最初のトラックに置き、ほかのテイクは無効のトラックに置きます。',
  ],
  'Choose media with sound in the media pool.': ['请在媒体池中选择带音频的素材。', 'メディアプールで音声のあるメディアを選択してください。'],
  'The silences are cut out of the selected clips and leave gaps, which Ripple closes. Every piece can be trimmed back.': [
    '静音部分会从所选片段中切掉并留下空隙，勾选波纹删除时会合拢空隙。每一段都可以再修剪回来。',
    '選択したクリップから無音部分を切り取り、すき間を残します。リップルをオンにするとすき間を詰めます。どの部分も後からトリムで戻せます。',
  ],
  'By speech, silence is wherever no one speaks, and the threshold is not used.': [
    '按语音判断时，没有人说话的地方都算静音，不使用阈值。',
    '発話で判定する場合は、誰も話していない部分を無音とみなし、しきい値は使いません。',
  ],
  'Choose one or more clips of sound on the timeline.': [
    '请在时间线上选择一个或多个音频片段。', 'タイムラインでオーディオクリップを 1 つ以上選択してください。',
  ],
  'Each speaker heard gets a new audio track with copies of their parts. The clips are muted and left as they are.': [
    '系统会为识别到的每位说话人新建一条音频轨道并放入其发言片段副本；原片段保持不变并设为静音。',
    '話者ごとに新しいオーディオトラックを作り、その人の発話部分のコピーを置きます。元のクリップはミュートし、そのまま残します。',
  ],
  'A range is of one track: choose clips of one track.': [
    '范围模式仅作用于单条轨道，请选择同一轨道上的片段。', '範囲は 1 つのトラックにだけ使えます。同じトラックのクリップを選択してください。',
  ],
  'Create Subtitles from Audio and Export Subtitles start from these settings.': [
    '“从音频创建字幕”和“导出字幕”默认采用以下初始设置。', '「オーディオから字幕を作成」と「字幕を書き出し」は、この設定から始まります。',
  ],
  'Auto lets the engine find the language that is spoken.': ['选择“自动”时，由引擎自动识别语种。', '「自動」では、話されている言語をエンジンが判別します。'],
  // What the speech actions of the menus say where they have nothing to work on.
  'Every clip of this timeline is transcribed already.': ['当前时间线上的所有片段均已完成转录。', 'このタイムラインのクリップはすべて文字起こし済みです。'],
  'None of the selected media has sound to transcribe.': ['所选素材均不含可转录的音频。', '選択したメディアには、文字起こしできる音声がありません。'],
  'None of the selected media has a transcription.': ['所选素材均无转录文本。', '選択したメディアには文字起こしがありません。'],
  'Transcribe the media first: speakers are found in its transcription.': [
    '请先转录所选素材，说话人检测基于转录文本进行识别。', '先にメディアを文字起こししてください。話者は文字起こしから検出します。',
  ],
  // The Caption Style of a subtitle track in the inspector (AI Animated Subtitles, wave 4: inspector/ai/CaptionStyleSection.tsx). The
  // font, size, colour, place and alignment of its letters are named by the words of the inspector, as the Title tab names those of a
  // title; the presets are named as the animations that they give.
  'Caption Style': ['字幕样式', '字幕のスタイル'],
  'Add Style': ['添加样式', 'スタイルを追加'],
  'Clear Style': ['清除样式', 'スタイルをクリア'],
  'Presets': ['预设', 'プリセット'],
  'Animation': ['动画', 'アニメーション'],
  'None': ['无', 'なし'],
  'Word Highlight': ['逐词高亮', '単語ハイライト'],
  'Pop': ['弹出', 'ポップ'],
  'Karaoke': ['卡拉 OK', 'カラオケ'],
  'Word by Word': ['逐词显示', '単語ごとに表示'],
  'Highlight Color': ['高亮颜色', 'ハイライトのカラー'],
  'Outline': ['描边', 'アウトライン'],
  'Outline Color': ['描边颜色', 'アウトラインのカラー'],
  'Outline Width': ['描边宽度', 'アウトラインの幅'],
  'Box': ['背景框', 'ボックス'],
  'Box Color': ['背景框颜色', 'ボックスのカラー'],
  'Box Opacity': ['背景框不透明度', 'ボックスの不透明度'],
  'Padding': ['边距', '余白'],
  'Corner Radius': ['圆角半径', '角の半径'],
  'Subtitles with Timed Words': ['带逐词时间的字幕', '単語のタイミングがある字幕'],
  'Preview': ['预览', 'プレビュー'],
  'Play': ['播放', '再生'],
  'Stop': ['停止', '停止'],
  // The sentence that the preview shows on a track without subtitles: a label, as it is no sentence of the interface.
  'Every word lights up as it is said': ['每个词在说出时亮起', '話した言葉が順に光る'],
  'Without a style, the subtitles of this track are drawn as they always are.': [
    '未添加样式时，该轨道按默认字幕外观显示。', 'スタイルがない場合、このトラックの字幕はこれまでどおり描画されます。',
  ],
  'A preset sets the look and the animation, and keeps the font and where the lines are.': [
    '预设会设置外观和动画，并保留字体和字幕所在的位置。', 'プリセットは見た目とアニメーションを設定し、フォントと字幕の位置はそのまま残します。',
  ],
  'Words are animated as they are said only in subtitles made by Create Subtitles from Audio. A subtitle whose text or timing is changed by hand is drawn whole.': [
    '只有“从音频创建字幕”生成的字幕会随着说话逐词变化。手动改过文字或时间的字幕会整条显示。',
    '単語が話すのに合わせて動くのは、「オーディオから字幕を作成」で作った字幕だけです。テキストやタイミングを手動で変えた字幕は、全体がそのまま表示されます。',
  ],
  'To export the style shown in the viewer, select one track and turn on Burn into video. SRT files contain text only.': [
    '要导出检视器中的样式，请选择一条字幕轨并勾选“烧录至视频”。SRT 文件只包含文字。',
    'ビューアのスタイルを書き出すには、字幕トラックを 1 つ選び「動画に焼き込む」をオンにします。SRT にはテキストだけが入ります。',
  ],
} as const;

export type SubtitlesText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type SubtitlesSentence = Extract<SubtitlesText, `${string}.`>;
export type SubtitlesLabel = Exclude<SubtitlesText, SubtitlesSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<SubtitlesLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<SubtitlesLabel, string>;
const sentences = (language: Language): Record<SubtitlesSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<SubtitlesSentence, string>;

/** Its labels, as `label.studio.subtitles` of the catalogues has them. */
export const subtitlesLabelsEn = labels('en');
export const subtitlesLabelsZh = labels('zh');
export const subtitlesLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.subtitles` of the catalogues has them. */
export const subtitlesHintsEn = sentences('en');
export const subtitlesHintsZh = sentences('zh');
export const subtitlesHintsJa = sentences('ja');
