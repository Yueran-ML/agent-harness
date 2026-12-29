/**
 * The words of Audio Panning to Video on the viewer of the Fairlight page (PROTOCOL.md, "Audio Panning to Video"; Reference Manual
 * 20, pp. 3900–3903), in English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`):
 * its Tracker Controls (Auto, L–R, F–B, Track, Show Tracker Coordinates), its Tracker Object, and what they say of what is done and
 * of what is not.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.panAi`, and its sentences (which end with one)
 * under `hint.studio.panAi`.
 */
const entries = {
  'Tracker Controls': ['跟踪器控件', 'トラッカーコントロール'],
  'Tracker Object': ['跟踪器对象', 'トラッカーオブジェクト'],
  'Auto': ['自动', '自動'],
  'L–R': ['左右', '左右'],
  'F–B': ['前后', '前後'],
  'Left–Right pan': ['左右声像', '左右パン'],
  'Front–Back pan': ['前后声像', '前後パン'],
  'Track': ['跟踪', 'トラッキング'],
  'Stop': ['停止', '停止'],
  'Tracking': ['正在跟踪', 'トラッキング中'],
  'Show Tracker Coordinates': ['显示跟踪器坐标', 'トラッカー座標を表示'],
  'Choose an audio track to write its pan.': ['请选择要写入声像的音频轨道。', 'パンを書き込むオーディオトラックを選んでください。'],
  'Mark In and Out on the timeline: Auto tracks the frames between them.': [
    '请在时间线上标记入点和出点，自动模式将跟踪其间的帧。',
    'タイムラインにイン点とアウト点を付けてください。自動ではその間のフレームをトラッキングします。',
  ],
  'Put the Tracker Object on what it is to follow at In, then press Track.': [
    '请在入点处将跟踪器对象移至目标位置，然后点击“跟踪”。',
    'イン点で追従させる対象にトラッカーオブジェクトを置いてから、「トラッキング」を押してください。',
  ],
  'The playhead is at In now: put the Tracker Object on what it is to follow, then press Track.': [
    '播放头已移至入点，请将跟踪器对象移至目标位置，然后点击“跟踪”。',
    '再生ヘッドをイン点に移動しました。追従させる対象にトラッカーオブジェクトを置いてから、「トラッキング」を押してください。',
  ],
  'Front–Back is written by hand only: turn Auto off to write it.': [
    '前后声像仅支持手动写入，请先关闭“自动”模式。',
    '前後パンは手動でのみ書き込めます。「自動」をオフにしてから書き込んでください。',
  ],
  'Each move of the Tracker Object writes a point at the playhead.': [
    '每次移动跟踪器对象，都会在播放头处写入一个点。',
    'トラッカーオブジェクトを動かすたびに、再生ヘッドの位置にポイントを書き込みます。',
  ],
  'Stop the transport to write a point.': ['请先停止播放，再写入点。', 'ポイントを書き込むには再生を止めてください。'],
  'Turn L–R or F–B on to write a point.': ['请打开“左右”或“前后”以写入点。', 'ポイントを書き込むには「左右」か「前後」をオンにしてください。'],
  'The pan of the track follows the point over the range.': [
    '轨道的声像已在该范围内跟随该点。',
    'トラックのパンが範囲内でポイントに追従するようになりました。',
  ],
  'The point was lost in some frames, where the pan keeps its last place.': [
    '有几帧没跟上目标，这几帧沿用之前的声像。',
    '一部のフレームでポイントを見失いました。そのフレームでは最後のパンが保たれます。',
  ],
  'A frame of the timeline could not be drawn for the tracker.': [
    '无法读取时间线画面，跟踪没有进行。请重试。',
    'トラッカーのためにタイムラインのフレームを描画できませんでした。',
  ],
  'The track is locked.': ['该轨道已锁定。', 'このトラックはロックされています。'],
} as const;

export type PanAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PanAiSentence = Extract<PanAiText, `${string}.`>;
export type PanAiLabel = Exclude<PanAiText, PanAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PanAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PanAiLabel, string>;
const sentences = (language: Language): Record<PanAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PanAiSentence, string>;

/** Its labels, as `label.studio.panAi` of the catalogues has them. */
export const panAiLabelsEn = labels('en');
export const panAiLabelsZh = labels('zh');
export const panAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.panAi` of the catalogues has them. */
export const panAiHintsEn = sentences('en');
export const panAiHintsZh = sentences('zh');
export const panAiHintsJa = sentences('ja');
