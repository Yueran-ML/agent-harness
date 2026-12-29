/**
 * The words of making a multicam clip in the media pool, in English, Chinese and Japanese: each is
 * said by its English, as the words of the media pool are (`pool.ts`). They are labels: none ends
 * with a full stop. They are named as DaVinci Resolve names the dialog of Create New Multicam Clip
 * and its settings (Reference Manual 20, pp. 890–891: Multicam Clip Name, Angle Sync, Angle Name).
 */
const entries = {
  'End drift in frames': ['末尾漂移（帧）', '終端のずれ（フレーム）'],
  'Pair discrepancy in frames': ['配对最大偏差（帧）', 'ペアの最大誤差（フレーム）'],
  'Clips aligned': ['已对齐片段数', '整列したクリップ数'],
  'Group clips from the same camera': ['合并同一台摄影机的片段', '同じカメラのクリップをまとめる'],
  'Match reel': ['按卷号匹配', 'リールで一致'],
  'Match camera': ['按摄影机匹配', 'カメラで一致'],
  'Match folder': ['按文件夹匹配', 'フォルダーで一致'],
  'Paused clicks switch the whole clip. Number keys cut here. Hold ⌥ to switch without cutting.': ['暂停时点击切换整段，数字键在此切开，按住 ⌥ 只切换机位。', '一時停止中にクリックするとクリップ全体が切り替わります。数字キーはここでカットし、⌥ でカットせず切り替えます。'],
  'Paused clicks switch the whole clip. Number keys cut here. Hold Alt to switch without cutting.': ['暂停时点击切换整段，数字键在此切开，按住 Alt 只切换机位。', '一時停止中にクリックするとクリップ全体が切り替わります。数字キーはここでカットし、Alt でカットせず切り替えます。'],
  'Edit angles': ['编辑机位', 'アングルを編集'],
  'Add angle': ['添加机位', 'アングルを追加'],
  'Video track': ['视频轨道', 'ビデオトラック'],
  'Audio track': ['音频轨道', 'オーディオトラック'],
  'New angle from media': ['从素材添加机位', 'メディアからアングルを追加'],
  'Append clip': ['追加片段', 'クリップを追加'],
  'Move up': ['上移', '上へ'],
  'Move down': ['下移', '下へ'],
  'New angles start at frame zero. Additional clips follow the last clip in their angle.': ['新机位从第 0 帧开始，追加片段接在该机位末尾。', '新しいアングルはフレーム 0 で始まり、追加クリップはそのアングルの末尾に配置されます。'],
  // The item of the menu of media, and the dialog.
  'Create New Multicam Clip Using Selected Clips': ['使用所选片段新建多机位片段', '選択したクリップで新規マルチカムクリップを作成'],
  'New Multicam Clip': ['新建多机位片段', '新規マルチカムクリップ'],
  'Multicam Clip Name': ['多机位片段名称', 'マルチカムクリップ名'],
  'Selected clips': ['所选片段', '選択したクリップ'],
  // How the angles are laid against each other.
  'Angle Sync': ['机位同步', 'アングル同期'],
  'Timecode': ['时间码', 'タイムコード'],
  'In': ['入点', 'イン点'],
  'Out': ['出点', 'アウト点'],
  'Sound': ['声音', 'サウンド'],
  'Sound is read from every file first, which can take a while': ['会先读取每个文件的声音，可能需要一些时间', '先に各ファイルのサウンドを読み込むため、時間がかかることがあります'],
  // How the angles are named.
  'Angle Name': ['机位命名', 'アングル名'],
  'Sequential': ['按顺序', '連番'],
  'Angle': ['机位', 'アングル'],
  'Camera': ['摄影机', 'カメラ'],
  'Clip Name': ['片段名称', 'クリップ名'],
  // Doing it, and what came of it.
  'Create': ['创建', '作成'],
  'Done': ['完成', '完了'],
  'Multicam clip created': ['多机位片段已创建', 'マルチカムクリップを作成しました'],
  'The multicam clip could not be created': ['无法创建多机位片段', 'マルチカムクリップを作成できませんでした'],
  'Media not synced': ['未同步的素材', '同期できなかったメディア'],
  // Why a media was not synced.
  'Before the start of the timeline': ['对齐后会越过时间线开头', '同期するとタイムラインの開始位置より前になります'],
  'No timecode': ['没有时间码', 'タイムコードなし'],
  'No In or Out point': ['没有入点或出点', 'イン点またはアウト点なし'],
  'No sound': ['没有声音', 'サウンドなし'],
  'The file could not be read': ['无法读取文件', 'ファイルを読み込めませんでした'],
  'No sound in common was found': ['找不到共同的声音', '共通のサウンドが見つかりません'],
  'The match is not sure enough': ['匹配把握不足', '一致の確度が不十分'],
  'Silent': ['无声', '無音'],
  // The multicam clips kept in a bin, and Open in Timeline (p. 895).
  'Multicam clips': ['多机位片段', 'マルチカムクリップ'],
  'Angles': ['机位数', 'アングル数'],
  'Open in Timeline': ['在时间线中打开', 'タイムラインで開く'],
  // The Multicam Viewer (pp. 896–898): a mode of the source viewer, its grid, its pages and what a click switches.
  'Multicam': ['多机位', 'マルチカム'],
  'Show the angles of the multicam clip under the playhead': ['显示播放头下多机位片段的各机位', '再生ヘッド位置のマルチカムクリップのアングルを表示'],
  'Grid': ['宫格', 'グリッド'],
  'Allow a grid of 16 angles': ['允许 16 个机位的宫格', '16 アングルのグリッドを許可'],
  'Previous page': ['上一页', '前のページ'],
  'Next page': ['下一页', '次のページ'],
  'What a click switches': ['点击时切换的内容', 'クリックで切り替える内容'],
  'Video and Audio': ['视频和音频', 'ビデオとオーディオ'],
  'Video Only': ['仅视频', 'ビデオのみ'],
  'Audio Only': ['仅音频', 'オーディオのみ'],
  'Angles of the multicam clip': ['多机位片段的机位', 'マルチカムクリップのアングル'],
  'No multicam clip under the playhead': ['播放头下没有多机位片段', '再生ヘッド位置にマルチカムクリップなし'],
  'Some angles are shown late': ['部分机位显示滞后', '一部のアングルの表示が遅延'],
  // A sync by sound, which reads every file first: how far it is, and stopping it (nothing is made then).
  'Reading sound': ['正在读取声音', 'サウンドを読み込み中'],
  'Files read': ['已读取的文件', '読み込んだファイル'],
  'Pairs matched': ['已匹配的组合', '照合した組み合わせ'],
  'Cancel sync': ['取消同步', '同期をキャンセル'],
  // Auto Sync Audio of media of the pool (pp. 438–443): pictures and the recordings of sound beside them.
  'Auto Sync Audio': ['自动同步音频', 'オーディオを自動同期'],
  'Sync By': ['同步依据', '同期方法'],
  'Based on Timecode': ['基于时间码', 'タイムコードに基づく'],
  'Based on Waveform': ['基于波形', '波形に基づく'],
  'Camera audio': ['摄影机音频', 'カメラのオーディオ'],
  'Append Tracks': ['追加音轨', 'トラックを追加'],
  'Replace Audio': ['替换音频', 'オーディオを置き換え'],
  'Sync': ['同步', '同期'],
  'Synced clips created': ['已创建同步片段', '同期クリップを作成しました'],
  'The media could not be synced': ['无法同步素材', 'メディアを同期できませんでした'],
  'No recording overlaps it': ['没有与之重叠的录音', '重なる録音がありません'],
  // Auto Align Clips of the timeline (pp. 809–810).
  'Auto Align Clips Based on Timecode': ['基于时间码自动对齐片段', 'タイムコードに基づいてクリップを自動整列'],
  'Auto Align Clips Based on Waveform': ['基于波形自动对齐片段', '波形に基づいてクリップを自動整列'],
  'The clips could not be aligned': ['无法对齐片段', 'クリップを整列できませんでした'],
} as const;

export type MulticamText = keyof typeof entries;
const catalogue = (language: 'en' | 'zh' | 'ja'): Record<MulticamText, string> => Object.fromEntries(Object.entries(entries).map(([key, value]) => [key,
  language === 'en' ? key : value[language === 'zh' ? 0 : 1]])) as Record<MulticamText, string>;
export const multicamEn = catalogue('en');
export const multicamZh = catalogue('zh');
export const multicamJa = catalogue('ja');
