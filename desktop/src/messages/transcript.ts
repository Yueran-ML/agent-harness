/**
 * The words of the Transcription window (spec of 2026-11-28 §17.6; Reference Manual 20, pp. 848–862), in English, Chinese and
 * Japanese: each is said by its English, as the jobs of photos are (`messages/photoJobs.ts`). They are the parts of the window, its
 * Options, the tools of its right-click menu and of its foot, the Search and Replace bar, the small dialogs it opens, and one
 * sentence for each thing that it tells or that went wrong. The window reads them as they are, by these English keys; the Chinese
 * says transcription as the menus of AI Tools say it (`messages/videoAi.ts`).
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.transcript`, and what is a sentence (which ends with one) under `hint.studio.transcript`.
 * A speaker who has no name is shown as the label `Speaker` and its place among the speakers of the project ("Speaker 2"), put
 * together by the window, so that no sentence here takes a number.
 */
const entries = {
  // The window, its two modes and its parts.
  'Transcription': ['转录', '文字起こし'],
  'Timeline Transcription': ['时间线转录', 'タイムラインの文字起こし'],
  'Clips': ['片段', 'クリップ'],
  'Transcript': ['转录文本', '文字起こしテキスト'],
  'Silence': ['静音', '無音'],
  'Not transcribed': ['未转录', '未文字起こし'],
  'Transcription Pending': ['等待转录', '文字起こし待ち'],
  'Transcribing': ['正在转录', '文字起こし中'],
  'Transcribe': ['转录', '文字起こし'],
  'Download': ['下载', 'ダウンロード'],
  // Search and Replace (p. 850).
  'Search': ['搜索', '検索'],
  'Contains': ['包含', '部分一致'],
  'Full Word': ['完整单词', '単語単位'],
  'Search for': ['查找内容', '検索する語句'],
  'Replace with': ['替换为', '置換後の語句'],
  'Replace all': ['全部替换', 'すべて置換'],
  'Replace all matches in the complete transcripts of these clips.': ['将替换这些片段整份转录中的所有匹配项。', '以下のクリップの文字起こし全体で一致する箇所をすべて置き換えます。'],
  'No speech was detected.': ['未检测到语音。', '発話が検出されませんでした。'],
  'Replace': ['替换', '置換'],
  'Previous match': ['上一处', '前の一致'],
  'Next match': ['下一处', '次の一致'],
  'Matches': ['匹配项', '一致件数'],
  // The Options menu (p. 850).
  'Options': ['选项', 'オプション'],
  'Speaker Detection': ['说话人检测', '話者検出'],
  'Display Speakers': ['显示说话人', '話者を表示'],
  'Transcribe Missing Clips': ['转录未转录的片段', '未処理のクリップを文字起こし'],
  'Remove Silent Portions': ['移除静音部分', '無音部分を削除'],
  'Create Subtitles from Audio': ['从音频创建字幕', 'オーディオから字幕を作成'],
  'Import Subtitles': ['导入字幕', '字幕を読み込み'],
  'Export Subtitles': ['导出字幕', '字幕を書き出し'],
  'Export Text': ['导出文本', 'テキストを書き出し'],
  'Reset Speaker Data': ['重置说话人数据', '話者データをリセット'],
  // The tools of the right-click menu (p. 852) and of timeline mode (p. 860).
  'Edit': ['编辑', '編集'],
  'Delete': ['删除', '削除'],
  'Undelete': ['恢复', '削除を取り消し'],
  'Copy': ['复制', 'コピー'],
  'Cut': ['剪切', 'カット'],
  'Paste': ['粘贴', 'ペースト'],
  'Assign To': ['指定给', '割り当て先'],
  'Speaker': ['说话人', '話者'],
  'New Speaker': ['新说话人', '新しい話者'],
  'No Speaker': ['无说话人', '話者なし'],
  'Speaker name': ['说话人名称', '話者の名前'],
  // The tools of the foot of the window (pp. 851, 858–859).
  'Create Subclip': ['创建子片段', 'サブクリップを作成'],
  'Marker': ['标记', 'マーカー'],
  'Insert': ['插入', '挿入'],
  'Append': ['追加', '末尾に追加'],
  'Place on Top': ['放到上层', '上のトラックに配置'],
  // The small dialogs: the words of a selection edited, a subclip named, the subtitles exported (p. 862), the speakers reset.
  'Edit Words': ['编辑文字', '文字を編集'],
  'Word': ['词语', '単語'],
  'Name': ['名称', '名前'],
  'Max Characters per Line': ['每行最多字符数', '1 行の最大文字数'],
  'Lines': ['行数', '行数'],
  'Gap Between Subtitles': ['字幕间隔', '字幕の間隔'],
  'Frames': ['帧', 'フレーム'],
  'Create': ['创建', '作成'],
  'Export': ['导出', '書き出し'],
  'Reset': ['重置', 'リセット'],
  // What the window tells, and what went wrong: one sentence for each.
  'Click a word to go to it, and drag over words to set In and Out.': [
    '单击词语可跳转至对应位置，拖选多个词语可设置入点和出点。', '単語をクリックするとその位置に移動し、単語の上をドラッグするとイン点とアウト点を設定します。',
  ],
  'This clip has no transcript yet.': ['这个片段还没有转录。', 'このクリップにはまだ文字起こしがありません。'],
  'No clip of this timeline is transcribed yet.': ['这条时间线上还没有转录过的片段。', 'このタイムラインには、文字起こし済みのクリップがまだありません。'],
  'This transcript was made of another file, so its words may not match the sound.': [
    '这份转录来自另一个文件，文字可能与声音对不上。', 'この文字起こしは別のファイルから作られたため、文字が音声と合わないことがあります。',
  ],
  'Transcribing needs a speech model that is not installed.': ['转录需要的语音模型还没有安装。', '文字起こしに必要な音声モデルがインストールされていません。'],
  'The project changed while this was asked, so nothing was applied.': [
    '请求期间项目已有改动，所以没有应用任何更改。', '要求している間にプロジェクトが変更されたため、何も適用しませんでした。',
  ],
  'The transcript could not be read.': ['无法读取这份转录。', '文字起こしを読み込めませんでした。'],
  'The file could not be read as subtitles.': ['无法将此文件作为字幕读取。', 'このファイルを字幕として読み込めませんでした。'],
  'The subtitles run past the end of the clip.': ['字幕超出了片段的结尾。', '字幕がクリップの終わりを超えています。'],
  'Untranscribed clips': ['尚未转录的片段', '文字起こし未完了のクリップ'],
  'Outdated transcripts': ['转录内容已过期的素材', '文字起こしが古い素材'],
  'Export incomplete text anyway?': ['仍要导出不完整的文字吗？', '不完全なテキストをそのまま書き出しますか？'],
  'The words could not be saved to a file.': ['无法把文字保存到文件。', '文字をファイルに保存できませんでした。'],
  'Media has no markers of its own, so mark the clips on the timeline instead.': [
    '源素材本身不支持添加标记，请改为在时间线片段上打标记。', 'メディア自体にはマーカーがないため、タイムライン上のクリップにマーカーを付けてください。',
  ],
  'A marker is there already.': ['当前位置已有标记。', 'そこにはすでにマーカーがあります。'],
  'There is no timeline to edit.': ['没有可编辑的时间线。', '編集できるタイムラインがありません。'],
  'Choose words first.': ['请先选择文字。', '先に文字を選択してください。'],
  'Copy or cut words first, then paste them.': ['请先复制或剪切文字，再粘贴。', '先に文字をコピーまたはカットしてから、ペーストしてください。'],
  'Nothing was found.': ['没有找到。', '見つかりませんでした。'],
  'Each word is changed on its own, as it is shown.': ['每个输入框对应一个词语，可逐词独立修改。', '各単語は表示どおりに個別に変更されます。'],
  'The subtitles are made of the words that are not deleted.': ['字幕由未删除的词语生成。', '字幕は削除されていない単語から作られます。'],
  'This removes all speaker names, detected voices and speaker assignments from the project. Transcript words stay. Undo restores the speaker data.': [
    '此操作会清除项目中所有说话人名称、检测到的声纹和转录中的说话人标记。转录文字会保留。撤销可恢复说话人数据。', 'プロジェクトの話者名、検出した声紋、話者の割り当てをすべて削除します。文字起こしの本文は残ります。取り消すと話者データを復元できます。',
  ],
  'Only video media can be made into a subclip.': [
    '仅视频素材支持创建子片段。', 'サブクリップを作成できるのは、動画のあるメディアだけです。',
  ],
  'The subclip could not be made.': ['无法创建子片段。', 'サブクリップを作成できませんでした。'],
  'The subclip references the same media file, marked In and Out at the words chosen.': [
    '子片段将引用同一源素材文件，并按所选文字的起止时间标记入点和出点。', 'サブクリップは同じファイルのメディアで、選択した文字の位置にイン点とアウト点が付きます。',
  ],
} as const;

export type TranscriptText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type TranscriptSentence = Extract<TranscriptText, `${string}.`>;
export type TranscriptLabel = Exclude<TranscriptText, TranscriptSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<TranscriptLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<TranscriptLabel, string>;
const sentences = (language: Language): Record<TranscriptSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<TranscriptSentence, string>;

/** Its labels, as `label.studio.transcript` of the catalogues has them. */
export const transcriptLabelsEn = labels('en');
export const transcriptLabelsZh = labels('zh');
export const transcriptLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.transcript` of the catalogues has them. */
export const transcriptHintsEn = sentences('en');
export const transcriptHintsZh = sentences('zh');
export const transcriptHintsJa = sentences('ja');
