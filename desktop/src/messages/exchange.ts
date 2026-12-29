/**
 * The words of the exchange of a timeline with other editors, in English, Chinese and Japanese:
 * each is said by its English, as the catalogue of markers is. They are labels: none ends with a
 * full stop. The names of the formats (OpenTimelineIO, FCPXML, ASC CDL) are written as they are
 * in every language, by the dialogs themselves; what the engine says of something that was not
 * carried is in English, and is shown as it is.
 */
const entries = {
  // Where the dialogs are opened from.
  'Timelines': ['时间线', 'タイムライン'],
  'Import and export timelines': ['导入和导出时间线', 'タイムラインの読み込みと書き出し'],
  'Import Timeline': ['导入时间线', 'タイムラインを読み込む'],
  'Export Timeline': ['导出时间线', 'タイムラインを書き出す'],
  'Export markers as CSV': ['把标记导出为 CSV', 'マーカーを CSV で書き出す'],
  'Export markers as EDL': ['把标记导出为 EDL', 'マーカーを EDL で書き出す'],
  // The sheet of an import.
  'File': ['文件', 'ファイル'],
  'Timeline name': ['时间线名称', 'タイムライン名'],
  'As the file names it': ['沿用文件里的名称', 'ファイルの名前を使用'],
  'As the first event of the EDL': ['沿用 EDL 第一个事件的时间码', 'EDL の最初のイベントに合わせる'],
  'An EDL says neither its frame rate nor where its timeline starts': ['EDL 不记录帧率，也不记录时间线从哪里开始', 'EDL にはフレームレートもタイムラインの開始位置も記録されていません'],
  'Apply CDL as a node': ['把 CDL 应用为节点', 'CDL をノードとして適用'],
  'This is not a timecode at this frame rate': ['这个帧率下没有这个时间码', 'このフレームレートのタイムコードではありません'],
  'The name of this file does not say what it is': ['从文件名看不出这是哪种文件', 'ファイル名からは形式がわかりません'],
  'Import': ['导入', '読み込む'],
  'The timeline could not be imported': ['无法导入时间线', 'タイムラインを読み込めませんでした'],
  // The dialog of an export.
  'Format': ['格式', '形式'],
  'EDL of one track': ['单条轨道的 EDL', '1 トラックの EDL'],
  'EDL of the markers': ['标记的 EDL', 'マーカーの EDL'],
  'CSV of the markers': ['标记的 CSV', 'マーカーの CSV'],
  'Video track': ['视频轨道', 'ビデオトラック'],
  'CDL of each clip': ['每个片段的 CDL', '各クリップの CDL'],
  'Not written': ['不写入', '書き出さない'],
  'As comments in the EDL': ['写成 EDL 里的注释', 'EDL のコメントとして'],
  'By reference to a collection': ['引用 CDL 合集', 'コレクションを参照'],
  'A LUT for each graded clip': ['为每个调过色的片段导出 LUT', 'グレーディングしたクリップごとに LUT を書き出す'],
  'The folder for the LUTs is asked for after the file': ['选好文件后会再询问存放 LUT 的文件夹', 'ファイルの後に LUT のフォルダーを選びます'],
  'Flatten multicam clips': ['展平多机位片段', 'マルチカムクリップをフラット化'],
  'Export': ['导出', '書き出す'],
  'No timeline to export': ['没有可导出的时间线', '書き出せるタイムラインがありません'],
  'This timeline has no video track': ['这条时间线没有视频轨道', 'このタイムラインにはビデオトラックがありません'],
  'The timeline could not be exported': ['无法导出时间线', 'タイムラインを書き出せませんでした'],
  'The markers could not be exported': ['无法导出标记', 'マーカーを書き出せませんでした'],
  // What came of it.
  'Timeline imported': ['时间线已导入', 'タイムラインを読み込みました'],
  'Timeline exported': ['时间线已导出', 'タイムラインを書き出しました'],
  'Markers exported': ['标记已导出', 'マーカーを書き出しました'],
  'Written to': ['已写入', '書き出し先'],
  'Everything was carried': ['全部内容都已带入', 'すべて引き継がれました'],
  'Not carried': ['未带入的内容', '引き継がれなかった項目'],
  'Not exchanged by any format': ['任何格式都不交换的内容', 'どの形式でもやり取りされない項目'],
  'Missing files leave gaps. Restore the original paths, undo the import and import again.': ['缺失文件会留下空隙。请恢复素材原路径，撤销本次导入后再重新导入。', 'ファイルがない部分は空白になります。元の場所に素材を戻し、読み込みを取り消してから再度読み込んでください。'],
  'Offline media': ['离线媒体', 'オフラインのメディア'],
  'Clips left out': ['未放入的片段', '配置されなかったクリップ'],
  'CDLs of the clips': ['片段的 CDL', 'クリップの CDL'],
  'Applied as a node': ['已应用为节点', 'ノードとして適用済み'],
  'Not applied': ['未应用', '未適用'],
  'LUTs of the clips': ['片段的 LUT', 'クリップの LUT'],
  'Whole timeline': ['整条时间线', 'タイムライン全体'],
  'Track': ['轨道', 'トラック'],
  'Media': ['媒体', 'メディア'],
  'Done': ['完成', '完了'],
  // The kinds of what is not carried, as the engine names them.
  'Fusion composition': ['Fusion 合成', 'Fusion コンポジション'],
  'Grade': ['调色', 'グレード'],
  'Group grade': ['群组调色', 'グループのグレード'],
  'Timeline grade': ['时间线调色', 'タイムラインのグレード'],
  'Stabilization': ['稳定', 'スタビライゼーション'],
  'Transform': ['变换', 'トランスフォーム'],
  'Crop': ['裁切', 'クロップ'],
  'Composite mode': ['合成模式', 'コンポジットモード'],
  'Fades': ['淡入淡出', 'フェード'],
  'Clip audio': ['片段音频', 'クリップのオーディオ'],
  'Track audio': ['轨道音频', 'トラックのオーディオ'],
  'Automation': ['自动化', 'オートメーション'],
  'Mixer': ['调音台', 'ミキサー'],
  'Retime process': ['变速处理', 'リタイム処理'],
  'Speed points': ['速度点', '速度ポイント'],
  'Title style': ['标题样式', 'タイトルのスタイル'],
  'Generators': ['生成器', 'ジェネレーター'],
  'Subtitles': ['字幕', '字幕'],
  'Transitions': ['转场', 'トランジション'],
  'Tracks': ['轨道设置', 'トラックの設定'],
  'Disabled clips': ['已停用的片段', '無効なクリップ'],
  'Reel names': ['卷名', 'リール名'],
  'Source timecode': ['源时间码', 'ソースタイムコード'],
  'Frame rates': ['帧率', 'フレームレート'],
  'Limits of the format': ['格式的限制', '形式の制限'],
  'Markers': ['标记', 'マーカー'],
  'Nested timelines': ['嵌套时间线', 'ネストしたタイムライン'],
  'Effects': ['效果', 'エフェクト'],
  'Unknown items': ['未知内容', '不明な項目'],
  'Audio channels': ['音频声道', 'オーディオチャンネル'],
  'CDL collections': ['CDL 合集', 'CDL コレクション'],
  'Other': ['其他', 'その他'],
} as const;

export type ExchangeText = keyof typeof entries;
const catalogue = (language: 'en' | 'zh' | 'ja'): Record<ExchangeText, string> => Object.fromEntries(Object.entries(entries).map(([key, value]) => [key,
  language === 'en' ? key : value[language === 'zh' ? 0 : 1]])) as Record<ExchangeText, string>;
export const exchangeEn = catalogue('en');
export const exchangeZh = catalogue('zh');
export const exchangeJa = catalogue('ja');

/** What each kind of note of the engine is called (`NoteKind::name`), by its English; a kind that the page does not know is `Other`. */
export const NOTE_KINDS: Readonly<Record<string, ExchangeText>> = {
  fusion: 'Fusion composition', grade: 'Grade', group_grade: 'Group grade', timeline_grade: 'Timeline grade', stabilizer: 'Stabilization',
  transform: 'Transform', crop: 'Crop', composite: 'Composite mode', fade: 'Fades', clip_sound: 'Clip audio', track_sound: 'Track audio',
  automation: 'Automation', mixer: 'Mixer', retime_process: 'Retime process', speed_points: 'Speed points', title_style: 'Title style',
  generator: 'Generators', subtitle: 'Subtitles', transition: 'Transitions', track: 'Tracks', disabled: 'Disabled clips', reel: 'Reel names',
  source_timecode: 'Source timecode', rate: 'Frame rates', limit: 'Limits of the format', marker: 'Markers', offline: 'Offline media',
  nested: 'Nested timelines', effect: 'Effects', unknown: 'Unknown items', channels: 'Audio channels', collection: 'CDL collections',
};
