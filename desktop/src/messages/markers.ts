/**
 * The words of markers, of the timecode that a timeline starts at and of the name of a clip, in
 * English, Chinese and Japanese: each is said by its English, as the catalogue of the Fairlight
 * page is. They are labels: none is a sentence, and none ends with a full stop. The ids of
 * markers, the names that the user gives and timecodes are never translated.
 */
const entries = {
  'Markers': ['标记', 'マーカー'],
  'Marker': ['标记点', 'マーカー項目'],
  'Add Marker': ['添加标记', 'マーカーを追加'],
  'Modify Marker': ['修改标记', 'マーカーを編集'],
  'Remove Marker': ['删除标记', 'マーカーを削除'],
  'Clear All Markers': ['清除全部标记', 'すべてのマーカーを消去'],
  'Previous Marker': ['上一个标记', '前のマーカー'],
  'Next Marker': ['下一个标记', '次のマーカー'],
  'Timeline marker': ['时间线标记', 'タイムラインマーカー'],
  'Clip marker': ['片段标记', 'クリップマーカー'],
  'Marker name': ['标记名称', 'マーカー名'],
  'Notes': ['备注', 'メモ'],
  'Marker color': ['标记颜色', 'マーカーのカラー'],
  'Marker time': ['标记时间', 'マーカーの時間'],
  'Marker duration': ['标记时长', 'マーカーの長さ'],
  'On clip': ['所在片段', 'クリップ上'],
  'Timeline': ['时间线', 'タイムライン'],
  'Done': ['完成', '完了'],
  'Change marker duration': ['调整标记时长', 'マーカーの長さを変更'],
  // The sixteen colours of a marker, as DaVinci Resolve names them.
  'Blue': ['蓝色', 'ブルー'],
  'Cyan': ['青色', 'シアン'],
  'Green': ['绿色', 'グリーン'],
  'Yellow': ['黄色', 'イエロー'],
  'Red': ['红色', 'レッド'],
  'Pink': ['粉色', 'ピンク'],
  'Purple': ['紫色', 'パープル'],
  'Fuchsia': ['紫红色', 'フューシャ'],
  'Rose': ['玫瑰色', 'ローズ'],
  'Lavender': ['薰衣草色', 'ラベンダー'],
  'Sky': ['天蓝色', 'スカイ'],
  'Mint': ['薄荷色', 'ミント'],
  'Lemon': ['柠檬色', 'レモン'],
  'Sand': ['沙色', 'サンド'],
  'Cocoa': ['可可色', 'ココア'],
  'Cream': ['奶油色', 'クリーム'],
  // The list of markers.
  'Marker list': ['标记列表', 'マーカーリスト'],
  'Show clip markers': ['显示片段标记', 'クリップマーカーを表示'],
  'All colors': ['全部颜色', 'すべてのカラー'],
  'Filter by color': ['按颜色筛选', 'カラーで絞り込む'],
  'Search markers': ['搜索标记', 'マーカーを検索'],
  'No markers': ['没有标记', 'マーカーはありません'],
  'Select marker': ['选择标记', 'マーカーを選択'],
  'Select all markers': ['选择全部标记', 'すべてのマーカーを選択'],
  'Delete selected markers': ['删除所选标记', '選択したマーカーを削除'],
  'Color of selected markers': ['所选标记的颜色', '選択したマーカーのカラー'],
  'Go to marker': ['跳到标记', 'マーカーへ移動'],
  'Sort ascending': ['升序排列', '昇順で並べ替え'],
  'Sort descending': ['降序排列', '降順で並べ替え'],
  // The heads of its columns.
  'Color': ['颜色', 'カラー'],
  'Timecode': ['时间码', 'タイムコード'],
  'Duration': ['时长', '長さ'],
  'Name': ['名称', '名前'],
  'Clip': ['片段', 'クリップ'],
  // What is said where something cannot be done.
  'A marker is at this place already': ['这个位置已经有标记', 'この位置にはすでにマーカーがあります'],
  'This is not a timecode of this timeline': ['这不是这条时间线上的时间码', 'このタイムラインのタイムコードではありません'],
  'The clip does not show this place': ['片段没有显示这个位置', 'クリップはこの位置を表示していません'],
  // The name of a clip.
  'Clip name': ['片段名称', 'クリップ名'],
  'Rename Clip': ['重命名片段', 'クリップの名前を変更'],
  'Use the name of the media': ['使用素材的名称', 'メディアの名前を使用'],
  // The timecode that a timeline starts at.
  'Start timecode': ['起始时间码', '開始タイムコード'],
  'Drop frame timecode': ['丢帧时间码', 'ドロップフレームタイムコード'],
  'Drop frame': ['丢帧', 'ドロップフレーム'],
  'Non-drop frame': ['不丢帧', 'ノンドロップフレーム'],
} as const;

export type MarkerText = keyof typeof entries;
const catalogue = (language: 'en' | 'zh' | 'ja'): Record<MarkerText, string> => Object.fromEntries(Object.entries(entries).map(([key, value]) => [key,
  language === 'en' ? key : value[language === 'zh' ? 0 : 1]])) as Record<MarkerText, string>;
export const markersEn = catalogue('en');
export const markersZh = catalogue('zh');
export const markersJa = catalogue('ja');
