/**
 * The words of the sound by models (PROTOCOL.md, "Stems", "Dialogue Leveler and Dialogue Matcher", "Audio Assistant and Music Editor"),
 * in English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`). Wave 3 fills the
 * Track FX of a strip and the sound section of a clip (Reference Manual 20, pp. 974–979, 3937–3942): Voice Isolation, the Dialogue
 * Leveler, the Dialogue Separator and the Music Remixer with their controls, where the settings of a clip come from, the strip's
 * analysing, the models that they need, and what the sound actions of the AI Tools menus say they cannot do. The AI Audio Assistant,
 * the Dialogue Matcher and the Music Editor add theirs in wave 4.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.soundAi`, and its sentences (which end with one)
 * under `hint.studio.soundAi`.
 */
const entries = {
  // The four items of the sound by models, in the order of the Track FX of a strip.
  'Voice Isolation': ['人声隔离', 'ボイスアイソレーション'],
  'Dialogue Leveler': ['对白电平器', 'ダイアログレベラー'],
  'Dialogue Separator': ['对白分离器', 'ダイアログセパレーター'],
  'Music Remixer': ['音乐重混器', 'ミュージックリミキサー'],
  // Voice Isolation (p. 3942): Amount, and Strong, which takes the voice out of the music first.
  'Amount': ['强度', '量'],
  'Strong': ['强力', '強力'],
  // The Dialogue Leveler (pp. 3938–3939): its preset, its three switches and its Output Gain.
  'Preset': ['预设', 'プリセット'],
  'Allow Wider Dynamics': ['允许更宽的动态', 'ダイナミクスを広く保つ'],
  'More Lift for Low Levels': ['更多提升低电平', '低いレベルをさらに持ち上げる'],
  'Lift Soft Whispery Sources': ['提升轻柔的耳语', 'ささやき声を持ち上げる'],
  'Optimize Moderate Levels': ['优化中等电平', '中程度のレベルを最適化'],
  'Reduce Loud Dialogue': ['压低过响的对白', '大きいダイアログを抑える'],
  'Lift Soft Dialogue': ['提升轻柔的对白', '小さいダイアログを持ち上げる'],
  'Background Reduction': ['降低背景声', 'バックグラウンドの低減'],
  'Output Gain': ['输出增益', '出力ゲイン'],
  // The Dialogue Separator (p. 3939): the level of each of its three parts.
  'Voice': ['人声', 'ボイス'],
  'Background': ['背景', 'バックグラウンド'],
  'Ambience': ['环境声', 'アンビエンス'],
  // The Music Remixer (p. 3942): the level of each of its four stems, and their Mute.
  'Vocals': ['歌声', 'ボーカル'],
  'Drums': ['鼓', 'ドラム'],
  'Bass': ['贝斯', 'ベース'],
  'Other': ['其他', 'その他'],
  'Mute': ['静音', 'ミュート'],
  // What each item has: its switch, what takes it away, and where the settings of a clip come from.
  'Enable': ['启用', '有効'],
  'Reset': ['重置', 'リセット'],
  'Use Track Settings': ['使用轨道设置', 'トラックの設定を使用'],
  'Clip Settings': ['片段设置', 'クリップの設定'],
  'Track Settings': ['轨道设置', 'トラックの設定'],
  // The strip and the section while the stems or the envelope of the sound are made, and the models that they need.
  'Analysing': ['正在分析', '分析中'],
  'Download': ['下载', 'ダウンロード'],
  // The sentences.
  'The sound plays as it is until its analysis is done.': ['分析完成之前，声音按原样播放。', '分析が終わるまで、サウンドはそのまま再生されます。'],
  'This clip maps its channels one by one, so only the Dialogue Leveler acts on it.': [
    '这个片段逐一指定了声道，所以只有对白电平器对它起作用。', 'このクリップはチャンネルを個別に割り当てているため、ダイアログレベラーだけが適用されます。',
  ],
  'The Music Remixer or the Dialogue Separator is on, so Voice Isolation is not heard.': [
    '音乐重混器或对白分离器已开启，所以听不到人声隔离的效果。', 'ミュージックリミキサーかダイアログセパレーターがオンのため、ボイスアイソレーションは反映されません。',
  ],
  'The Music Remixer is on, so the Dialogue Separator is not heard.': [
    '音乐重混器已开启，所以听不到对白分离器的效果。', 'ミュージックリミキサーがオンのため、ダイアログセパレーターは反映されません。',
  ],
  'A model that this needs is not installed.': ['这项功能需要的模型还没有安装。', 'この機能に必要なモデルがインストールされていません。'],
  'Each setting of the clip is used in place of the same one of its track.': [
    '片段的每项设置都会代替轨道上的同一项设置。', 'クリップの各設定は、トラックの同じ設定の代わりに使用されます。',
  ],
  'The clip uses the settings of its track until it has its own.': [
    '片段在有自己的设置之前，使用所在轨道的设置。', 'クリップ独自の設定がない間は、トラックの設定を使用します。',
  ],
  'Only a track of sound has a Track Category.': ['只有声音轨道才有轨道类别。', 'トラックカテゴリーがあるのはオーディオトラックだけです。'],
  'This timeline has no sound to mix.': ['这条时间线没有可以混音的声音。', 'このタイムラインには、ミックスできるサウンドがありません。'],
  'This timeline has no clips of sound.': ['这条时间线没有声音片段。', 'このタイムラインにはオーディオクリップがありません。'],
} as const;

export type SoundAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type SoundAiSentence = Extract<SoundAiText, `${string}.`>;
export type SoundAiLabel = Exclude<SoundAiText, SoundAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<SoundAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<SoundAiLabel, string>;
const sentences = (language: Language): Record<SoundAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<SoundAiSentence, string>;

/** Its labels, as `label.studio.soundAi` of the catalogues has them. */
export const soundAiLabelsEn = labels('en');
export const soundAiLabelsZh = labels('zh');
export const soundAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.soundAi` of the catalogues has them. */
export const soundAiHintsEn = sentences('en');
export const soundAiHintsZh = sentences('zh');
export const soundAiHintsJa = sentences('ja');
