/**
 * The words of the sound by models (PROTOCOL.md, "Stems", "Dialogue Leveler and Dialogue Matcher", "Audio Assistant and Music Editor"),
 * in English, Chinese and Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`). Wave 3 fills the
 * Track FX of a strip and the sound section of a clip (Reference Manual 20, pp. 974–979, 3937–3942): Voice Isolation, the Dialogue
 * Leveler, the Dialogue Separator and the Music Remixer with their controls, where the settings of a clip come from, the strip's
 * analysing, the models that they need, and what the sound actions of the AI Tools menus say they cannot do. Wave 4 adds the AI
 * Audio Assistant (pp. 983, 3889–3890: its Delivery Standard, Auto Mix and the progress of the mix), the Dialogue Matcher (pp.
 * 982–983: Capture, Apply and Remove of a dialogue profile) and the AI Music Editor (pp. 977–978: Target Length, Adjust, the four
 * versions and Live Trim), after the words of wave 3, whose words they share where one fits (Download, the models missing).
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

  // --- Wave 4. The AI Audio Assistant (pp. 983, 3889–3890): the standard that it mixes to, Auto Mix, the progress and the end of the mix.
  'Delivery Standard': ['交付标准', '納品規格'],
  'EBU R128 (−23 LUFS)': ['EBU R128 广播标准（−23 LUFS）', 'EBU R128 放送規格（−23 LUFS）'],
  'ATSC A/85 (−24 LUFS)': ['ATSC A/85 广播标准（−24 LUFS）', 'ATSC A/85 放送規格（−24 LUFS）'],
  'Streaming (−14 LUFS)': ['流媒体（−14 LUFS）', 'ストリーミング（−14 LUFS）'],
  'Auto Mix': ['自动混音', 'オートミックス'],
  'Mix Progress': ['混音进度', 'ミックスの進行状況'],
  'Undo Mix': ['撤销混音', 'ミックスを取り消す'],
  // The Dialogue Matcher (pp. 982–983): the profile captured from a reference clip, the clips that it is applied to, and what it does.
  'Dialogue Profile': ['对白特征', 'ダイアログプロファイル'],
  'Reference Clip': ['参考片段', '参照クリップ'],
  'Capture Dialogue Profile': ['捕获对白特征', 'ダイアログプロファイルをキャプチャ'],
  'Apply Dialogue Profile': ['应用对白特征', 'ダイアログプロファイルを適用'],
  'Remove Applied Profile': ['移除已应用的特征', '適用したプロファイルを削除'],
  'Clips to Match': ['要匹配的片段', 'マッチさせるクリップ'],
  'Loudness': ['响度', 'ラウドネス'],
  'Reverb Time': ['混响时间', '残響時間'],
  'Capturing': ['正在捕获', 'キャプチャ中'],
  'Applying': ['正在应用', '適用中'],
  'Removing': ['正在移除', '削除中'],
  'Locked': ['已锁定', 'ロック中'],
  // The AI Music Editor (pp. 977–978): the length wanted, Adjust, the four versions worked out, and Live Trim.
  'Target Length': ['目标长度', '目標の長さ'],
  'Adjust': ['调整', '調整'],
  'Live Trim': ['实时修剪', 'ライブトリム'],
  'Versions': ['版本', 'バージョン'],
  'Version {n}': ['版本 {n}', 'バージョン {n}'],
  'Cuts the Ending': ['剪掉了原曲的结尾', '元の曲のエンディングをカット'],
  // The sentences of wave 4: of the AI Audio Assistant first, then of the Dialogue Matcher, then of the AI Music Editor.
  'The Audio Assistant sorts the tracks into dialogue, music and effects, evens out the dialogue, ducks the music under it and sets the main bus to the loudness of the standard.': [
    '音频助手会把轨道分成对白、音乐和效果，统一对白的电平，在对白下方压低音乐，并把主总线设到所选标准的响度。',
    'オーディオアシスタントは、トラックをダイアログ、音楽、エフェクトに分け、ダイアログのレベルをそろえ、ダイアログの下で音楽をダッキングし、メインバスを規格のラウドネスに合わせます。',
  ],
  'The mix is done. Play it back and change what you like, or undo it in one step.': [
    '混音已完成。可以回放并按需调整，也可以一步撤销。', 'ミックスが完了しました。再生して必要に応じて調整するか、一度で取り消せます。',
  ],
  'If a track is in the wrong category, set its Track Category in the menu of its header and mix again.': [
    '如果某条轨道的类别不对，请在它的轨道头菜单里设置轨道类别，然后重新混音。',
    'トラックのカテゴリーが違う場合は、トラックヘッダーのメニューでトラックカテゴリーを設定してから、もう一度ミックスしてください。',
  ],
  'The mix is undone.': ['混音已撤销。', 'ミックスを取り消しました。'],
  'The project changed after the mix, so Undo Mix would take back another change.': [
    '混音之后项目又有了改动，所以撤销混音会撤销其他更改。', 'ミックスの後にプロジェクトが変更されたため、ミックスを取り消すと別の変更が取り消されます。',
  ],
  'No dialogue profile is captured yet.': ['还没有捕获对白特征。', 'ダイアログプロファイルはまだキャプチャされていません。'],
  'Choose the clip whose dialogue the others should sound like, and capture its profile.': [
    '选择要让其他片段的对白听起来与之相同的片段，并捕获它的特征。', 'ほかのクリップのダイアログをそろえたいクリップを選び、そのプロファイルをキャプチャしてください。',
  ],
  'Applying the profile sets the volume and the equaliser of each clip, and lowers the ambience of its Dialogue Separator where the reference is drier.': [
    '应用特征会设置每个片段的音量和均衡器；参考片段更干时，还会降低该片段对白分离器的环境声。',
    'プロファイルを適用すると、各クリップの音量とイコライザーを設定し、参照クリップのほうが残響が少ない場合はダイアログセパレーターのアンビエンスを下げます。',
  ],
  'Remove puts back the volume, the equaliser and the sound by models that a clip had before its profile was applied.': [
    '移除会恢复片段在应用特征之前的音量、均衡器和模型处理声音的设置。', '削除すると、プロファイルを適用する前のクリップの音量、イコライザー、モデルによるサウンド処理の設定に戻します。',
  ],
  'Of a clip matched before the project was opened, Remove sets the volume to 0 dB and turns the equaliser off.': [
    '对于打开项目之前匹配过的片段，移除会把音量设为 0 dB，并关闭均衡器。',
    'プロジェクトを開く前にマッチさせたクリップでは、削除すると音量を 0 dB にし、イコライザーをオフにします。',
  ],
  'Choose one or more clips of sound on the timeline.': ['请在时间线上选择一个或多个声音片段。', 'タイムラインでオーディオクリップを 1 つ以上選んでください。'],
  'A clip on a locked track is not changed.': ['锁定轨道上的片段不会被更改。', 'ロックされたトラックのクリップは変更されません。'],
  'The profile is captured.': ['特征已捕获。', 'プロファイルをキャプチャしました。'],
  'The profile is applied.': ['特征已应用。', 'プロファイルを適用しました。'],
  'The applied profile is removed.': ['已移除应用的特征。', '適用したプロファイルを削除しました。'],
  'There is nothing to remove from the clips chosen.': ['所选片段没有可以移除的内容。', '選んだクリップには、削除するものがありません。'],
  'The Music Editor works with music that has a beat, such as pop or dance, and not with free-form or ambient music.': [
    '音乐编辑器适用于有节拍的音乐，例如流行乐或舞曲，不适用于自由形式或氛围音乐。',
    'ミュージックエディターは、ポップやダンスのようにビートのある音楽に向いており、自由な形式やアンビエントの音楽には向いていません。',
  ],
  'Type the length as timecode.': ['请以时间码输入长度。', '長さをタイムコードで入力してください。'],
  'The model that finds beats is not installed, so the beats are found from the sound alone and the bars are guessed.': [
    '检测节拍的模型还没有安装，所以只根据声音检测节拍，小节则靠推测。', 'ビートを検出するモデルがインストールされていないため、サウンドだけからビートを検出し、小節は推定します。',
  ],
  'The beats of the music are found first, as a step of their own.': ['会先检测音乐的节拍，这一步单独记录。', '先に音楽のビートを検出し、これは別のステップになります。'],
  'Choosing another version takes this one back first.': ['选择其他版本时，会先撤销这个版本。', '別のバージョンを選ぶと、先にこのバージョンを取り消します。'],
  'The project changed after this version was applied, so another version cannot take its place.': [
    '应用这个版本之后项目又有了改动，所以不能再换成其他版本。', 'このバージョンを適用した後にプロジェクトが変更されたため、別のバージョンに置き換えられません。',
  ],
  'The project changed, so the versions are worked out again.': ['项目有了改动，所以会重新计算这些版本。', 'プロジェクトが変更されたため、バージョンを計算し直します。'],
  'With Live Trim on, trimming the clip works the music out again for its new length.': [
    '开启实时修剪后，修剪片段会按新的长度重新编排音乐。', 'ライブトリムがオンのときは、クリップをトリミングすると、新しい長さに合わせて音楽を編集し直します。',
  ],
  'No version of this music comes within half a beat of that length.': [
    '这段音乐没有能在半拍之内达到这个长度的版本。', 'この音楽には、その長さに半拍以内で合うバージョンがありません。',
  ],
  'Only a clip cut from media has a Music Editor.': ['只有从媒体剪出的片段才有音乐编辑器。', 'ミュージックエディターがあるのは、メディアから切り出したクリップだけです。'],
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
