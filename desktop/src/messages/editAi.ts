/**
 * The words of the AI tools of editing (PROTOCOL.md, "Smart Reframe and SmartSwitch"; "Smart bins, sound classes and beats"), in
 * English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): Smart Reframe in the
 * Inspector and its Reference Point box on the viewer of the Edit page (Reference Manual 20, pp. 599, 811–812), and the dialog of
 * Multicam SmartSwitch (pp. 900–902). The lines of the beats of a clip say nothing: they are only drawn.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.editAi`, and its sentences (which end with one)
 * under `hint.studio.editAi`.
 */
const entries = {
  // Smart Reframe, in the Video tab of the Inspector, and its box on the viewer.
  'Smart Reframe': ['智能重新构图', 'スマートリフレーム'],
  'Object of Interest': ['关注对象', '注目するオブジェクト'],
  'Auto': ['自动', '自動'],
  'Reference Point': ['参考点', 'リファレンスポイント'],
  'Show the box on the viewer': ['在检视器上显示框', 'ビューアにボックスを表示'],
  'Reframe': ['重新构图', 'リフレーム'],
  'Smart Reframe works on clips of moving pictures.': ['智能重新构图只适用于动态画面的片段。', 'スマートリフレームは動画のクリップにのみ使えます。'],
  'The picture of this clip has the shape of the timeline: give the timeline another size to reframe it.': [
    '这个片段的画面与时间线的比例相同，请先给时间线另设尺寸再重新构图。',
    'このクリップの画像はタイムラインと同じ縦横比です。リフレームするには、タイムラインのサイズを変えてください。',
  ],
  'None of the models that find the subject is installed.': ['查找主体所需的模型都还没有安装。', '被写体を見つけるモデルがどれもインストールされていません。'],
  'Reference Point needs the viewer of the Edit page.': ['参考点需要剪辑页的检视器。', 'リファレンスポイントにはエディットページのビューアが必要です。'],
  'Show the box on the viewer to place it around the subject.': ['在检视器上显示框，再把它放到主体周围。', 'ボックスをビューアに表示して、被写体の周りに置いてください。'],
  'Drag the box around the subject on the viewer, then choose Reframe.': [
    '在检视器上把框拖到主体周围，然后选择“重新构图”。', 'ビューアでボックスを被写体の周りにドラッグしてから、「リフレーム」を選んでください。',
  ],
  'Move the playhead onto this clip to place the box.': ['把播放头移到这个片段上，才能放置框。', 'ボックスを置くには、再生ヘッドをこのクリップの上に移動してください。'],
  'Turn the Transform controls off to place the box.': ['关闭变换控制后才能放置框。', 'ボックスを置くには、トランスフォームコントロールをオフにしてください。'],
  'The box shows again once the timeline stops.': ['时间线停止后，框会再次显示。', 'タイムラインが停止すると、ボックスがまた表示されます。'],
  'The timeline viewer cannot show the box now.': ['时间线检视器现在无法显示框。', 'タイムラインビューアは今ボックスを表示できません。'],
  'This clip has the shape of the timeline already, so it was left as it is.': [
    '这个片段的画面比例已经和时间线一致，所以保持原样。', 'このクリップはすでにタイムラインと同じ縦横比のため、そのままにしました。',
  ],
  // The dialog of Multicam SmartSwitch, its settings in the groups and the order of Resolve's.
  'Multicam SmartSwitch': ['多机位智能切换', 'マルチカムのスマートスイッチ'],
  'Angle Switching': ['机位切换', 'アングルの切り替え'],
  'Minimum Edit Duration': ['最短剪辑时长', '最小編集時間'],
  'Edit Change Delay': ['剪辑切换延迟', '編集切り替えの遅延'],
  'sec': ['秒', '秒'],
  'Wide Angle Setup': ['广角设置', 'ワイドアングルの設定'],
  'Automatically detect wide angles': ['自动检测广角', 'ワイドアングルを自動で検出'],
  'Wide Angle': ['广角', 'ワイドアングル'],
  'Wide Angle Frequency': ['广角频率', 'ワイドアングルの頻度'],
  'Low': ['低', '低'],
  'Medium': ['中', '中'],
  'High': ['高', '高'],
  'Use wide angle for intro and outro': ['片头和片尾使用广角', 'イントロとアウトロにワイドアングルを使用'],
  'Use wide angle for silence': ['静音时使用广角', '無音のときにワイドアングルを使用'],
  'SmartSwitch Setup': ['智能切换设置', 'スマートスイッチの設定'],
  'Switch': ['切换', '切り替え'],
  'Video Only': ['仅视频', 'ビデオのみ'],
  'Video and Audio': ['视频和音频', 'ビデオとオーディオ'],
  'Use Audio Only Fast Analysis': ['仅用音频快速分析', 'オーディオのみの高速分析を使用'],
  'Analyze': ['分析', '分析'],
  'Choose a clip of a multicam clip on the timeline.': ['请在时间线上选择一个多机位片段。', 'タイムラインでマルチカムクリップを選んでください。'],
  'Some of the models that this needs are not installed.': ['这项操作需要的部分模型还没有安装。', 'これに必要なモデルの一部がインストールされていません。'],
} as const;

export type EditAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type EditAiSentence = Extract<EditAiText, `${string}.`>;
export type EditAiLabel = Exclude<EditAiText, EditAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<EditAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<EditAiLabel, string>;
const sentences = (language: Language): Record<EditAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<EditAiSentence, string>;

/** Its labels, as `label.studio.editAi` of the catalogues has them. */
export const editAiLabelsEn = labels('en');
export const editAiLabelsZh = labels('zh');
export const editAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.editAi` of the catalogues has them. */
export const editAiHintsEn = sentences('en');
export const editAiHintsZh = sentences('zh');
export const editAiHintsJa = sentences('ja');
