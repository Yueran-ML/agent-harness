/**
 * The words of the search, the filters and the columns of the media pool, in English, Chinese and
 * Japanese: each is said by its English, as the catalogue of markers is. They are labels: none is a
 * sentence, and none ends with a full stop. The search and its scopes are named as DaVinci Resolve
 * names them (Reference Manual 20, pp. 401–402: All Bins or Selected Bins, All Fields or one
 * column), and the columns as its List view does (pp. 396–398).
 */
const entries = {
  // The search.
  'Search': ['搜索', '検索'],
  'Search media': ['搜索素材', 'メディアを検索'],
  'Clear search': ['清除搜索', '検索をクリア'],
  'Matches': ['匹配的素材', '一致したメディア'],
  'No media matches the search': ['没有符合搜索的素材', '検索に一致するメディアはありません'],
  // Where it looks.
  'Search in': ['搜索范围', '検索範囲'],
  'Selected Bin': ['所选素材箱', '選択したビン'],
  'All Bins': ['所有素材箱', 'すべてのビン'],
  // What it looks at.
  'Filter by': ['筛选依据', 'フィルター条件'],
  'All Fields': ['所有字段', 'すべてのフィールド'],
  // The kinds of media.
  'Media type': ['素材类型', 'メディアの種類'],
  'All types': ['全部类型', 'すべての種類'],
  'Video': ['视频', 'ビデオ'],
  'Video + Audio': ['视频 + 音频', 'ビデオ + オーディオ'],
  'Audio': ['音频', 'オーディオ'],
  'Still': ['静帧', 'スチル'],
  // The order.
  'Sort by': ['排序方式', '並べ替え'],
  'Project order': ['项目顺序', 'プロジェクト順'],
  'Ascending': ['升序', '昇順'],
  'Descending': ['降序', '降順'],
  // The heads of the columns of the List view.
  'Clip Name': ['片段名称', 'クリップ名'],
  'Reel Name': ['卷名', 'リール名'],
  'Start Timecode': ['起始时间码', '開始タイムコード'],
  'Duration': ['时长', '長さ'],
  'Type': ['类型', '種類'],
  'Resolution': ['分辨率', '解像度'],
  'Frame Rate': ['帧率', 'フレームレート'],
  'Bit Depth': ['位深', 'ビット深度'],
  'Codec': ['编码', 'コーデック'],
  'Audio Channels': ['音频声道', 'オーディオチャンネル'],
  'File Name': ['文件名', 'ファイル名'],
  // What a person writes of media: the group of the fields, and each of them, which is a column as well.
  'Shot & Scene': ['场记信息', 'ショットとシーン'],
  'Camera #': ['摄影机编号', 'カメラ番号'],
  'Angle': ['机位', 'アングル'],
  'Scene': ['场次', 'シーン'],
  'Shot': ['镜次', 'ショット'],
  'Take': ['条次', 'テイク'],
  // What the AI features hold of media, each a column: the people seen in it, and the category of its sound (pp. 413–416).
  'People': ['人物', '人物'],
  'Audio Category': ['音频类别', 'オーディオカテゴリー'],
  'Dialogue': ['对白', 'ダイアログ'],
  'Effect': ['音效', 'エフェクト'],
  'Music': ['音乐', '音楽'],
  'Silence': ['静音', '無音'],
  'Uncategorized': ['未分类', '未分類'],
} as const;

export type PoolText = keyof typeof entries;
const catalogue = (language: 'en' | 'zh' | 'ja'): Record<PoolText, string> => Object.fromEntries(Object.entries(entries).map(([key, value]) => [key,
  language === 'en' ? key : value[language === 'zh' ? 0 : 1]])) as Record<PoolText, string>;
export const poolEn = catalogue('en');
export const poolZh = catalogue('zh');
export const poolJa = catalogue('ja');
