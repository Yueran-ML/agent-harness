/**
 * The words of the people of a project and of the collections of the media pool (PROTOCOL.md, "People"; "Smart bins, sound
 * classes and beats"; spec of the video AI round §13.2–§13.4 and §17.6), in English, Chinese and Japanese, each said by its English
 * as the jobs of photos are (`messages/photoJobs.ts`): the People Management window (Reference Manual 20, pp. 415–417), the
 * Collections of the pool and the editor of their smart bins, the rules' fields and tests, the categories of sound (p. 413), the
 * badges of media, the change of a category by hand, and the question that Clear Classification asks (p. 415). `{n}` is said with a
 * count in its place.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.people`, and its sentences (which end with one)
 * under `hint.studio.people`.
 */
const entries = {
  'Speech': ['语音', '話し声'],
  'Conversation': ['交谈', '会話'],
  'Narration, monologue': ['旁白或独白', 'ナレーション・独白'],
  'Child speech, kid speaking': ['儿童说话', '子どもの声'],
  'Shout': ['呼喊', '叫び声'],
  'Whispering': ['耳语', 'ささやき'],
  'Laughter': ['笑声', '笑い声'],
  'Crying, sobbing': ['哭泣', '泣き声'],
  'Singing': ['歌唱', '歌声'],
  'Choir': ['合唱', '合唱'],
  'Whistling': ['口哨', '口笛'],
  'Breathing': ['呼吸声', '呼吸音'],
  'Snoring': ['鼾声', 'いびき'],
  'Cough': ['咳嗽', '咳'],
  'Sneeze': ['喷嚏', 'くしゃみ'],
  'Clapping': ['拍手', '手拍子'],
  'Applause': ['掌声', '拍手'],
  'Crowd': ['人群', '群衆'],
  'Chatter': ['嘈杂人声', 'ざわめき'],
  'Walk, footsteps': ['脚步声', '足音'],
  'Animal': ['动物', '動物'],
  'Dog': ['狗', '犬'],
  'Bark': ['犬吠', '犬の鳴き声'],
  'Cat': ['猫', '猫'],
  'Meow': ['猫叫', '猫の鳴き声'],
  'Bird': ['鸟', '鳥'],
  'Bird vocalization, bird call, bird song': ['鸟鸣', '鳥のさえずり'],
  'Insect': ['昆虫', '昆虫'],
  'Musical instrument': ['乐器', '楽器'],
  'Guitar': ['吉他', 'ギター'],
  'Piano': ['钢琴', 'ピアノ'],
  'Drum': ['鼓', 'ドラム'],
  'Violin, fiddle': ['小提琴', 'バイオリン'],
  'Background music': ['背景音乐', '背景音楽'],
  'Classical music': ['古典音乐', 'クラシック音楽'],
  'Rock music': ['摇滚乐', 'ロック音楽'],
  'Pop music': ['流行音乐', 'ポップ音楽'],
  'Wind': ['风声', '風'],
  'Wind noise (microphone)': ['麦克风风噪', 'マイクの風切り音'],
  'Rain': ['雨声', '雨'],
  'Thunder': ['雷声', '雷'],
  'Water': ['水声', '水音'],
  'Waves, surf': ['海浪', '波音'],
  'Fire': ['火焰声', '火の音'],
  'Vehicle': ['车辆', '乗り物'],
  'Car': ['汽车', '自動車'],
  'Motorcycle': ['摩托车', 'バイク'],
  'Train': ['火车', '列車'],
  'Aircraft': ['飞机', '航空機'],
  'Engine': ['发动机', 'エンジン'],
  'Traffic noise, roadway noise': ['道路噪声', '交通騒音'],
  'Siren': ['警笛', 'サイレン'],
  'Door': ['门', 'ドア'],
  'Knock': ['敲击', 'ノック'],
  'Telephone': ['电话', '電話'],
  'Alarm': ['警报', '警報'],
  'Typing': ['打字', 'タイピング'],
  'Noise': ['噪声', 'ノイズ'],
  'White noise': ['白噪声', 'ホワイトノイズ'],
  'Static': ['静电噪声', '静電ノイズ'],
  'Inside, small room': ['室内小房间', '屋内・小部屋'],
  'Outside, rural or natural': ['乡村或自然环境', '屋外・田園や自然'],
  // The People Management window: its bins, a person's cell, and what is done to faces.
  'People Management': ['人物管理', '人物の管理'],
  'People': ['人物', '人物'],
  'Other People': ['其他人物', 'その他の人物'],
  'Unnamed': ['未命名', '名前なし'],
  'Name': ['姓名', '名前'],
  'Role': ['角色', '役割'],
  'Faces: {n}': ['人脸：{n}', '顔：{n}'],
  'New Person': ['新建人物', '新しい人物'],
  'Untag': ['取消标记', 'タグを解除'],
  'Tag As': ['标记为', 'タグ付け先'],
  'Tagged by hand': ['手动标记', '手動でタグ付け'],
  'Reset Face Database': ['重置人脸数据库', '顔データベースをリセット'],
  'Reset': ['重置', 'リセット'],
  'Close': ['关闭', '閉じる'],
  'Cancel': ['取消', 'キャンセル'],
  'Download': ['下载', 'ダウンロード'],
  // The Collections of the pool and the editor of a smart bin.
  'Collections': ['集合', 'コレクション'],
  'Smart Bins': ['智能素材箱', 'スマートビン'],
  'New Smart Bin': ['新建智能素材箱', '新規スマートビン'],
  'Edit Smart Bin': ['编辑智能素材箱', 'スマートビンを編集'],
  'Delete Smart Bin': ['删除智能素材箱', 'スマートビンを削除'],
  'Smart Bin {n}': ['智能素材箱 {n}', 'スマートビン {n}'],
  'Match': ['匹配方式', '一致条件'],
  'Match All': ['全部匹配', 'すべてに一致'],
  'Match Any': ['任一匹配', 'いずれかに一致'],
  'Rules': ['规则', 'ルール'],
  'Add Rule': ['添加规则', 'ルールを追加'],
  'Remove Rule': ['移除规则', 'ルールを削除'],
  'Field': ['字段', 'フィールド'],
  'Test': ['条件', '条件'],
  'Value': ['值', '値'],
  'Seconds': ['秒', '秒'],
  'Frames per second': ['每秒帧数', '毎秒フレーム数'],
  'Pixels': ['像素', 'ピクセル'],
  'Create': ['创建', '作成'],
  'Save': ['保存', '保存'],
  // What a rule of a smart bin reads of media.
  'Clip Name': ['片段名称', 'クリップ名'],
  'Camera #': ['摄影机编号', 'カメラ番号'],
  'Angle': ['机位', 'アングル'],
  'Scene': ['场次', 'シーン'],
  'Shot': ['镜次', 'ショット'],
  'Take': ['条次', 'テイク'],
  'Audio Category': ['音频类别', 'オーディオカテゴリー'],
  'Audio Subcategory': ['音频子类别', 'オーディオサブカテゴリー'],
  'Transcript': ['转录文本', '文字起こし'],
  'Codec': ['编码', 'コーデック'],
  'Frame Rate': ['帧率', 'フレームレート'],
  'Duration': ['时长', '長さ'],
  'Width': ['宽度', '幅'],
  'Height': ['高度', '高さ'],
  'Type': ['类型', '種類'],
  // How a rule tests what it reads.
  'Is': ['等于', '一致する'],
  'Is Not': ['不等于', '一致しない'],
  'Contains': ['包含', '含む'],
  'Does Not Contain': ['不包含', '含まない'],
  'Starts With': ['开头为', 'で始まる'],
  'Greater Than': ['大于', 'より大きい'],
  'Less Than': ['小于', 'より小さい'],
  // The kinds of media, and the categories of sound (p. 413).
  'Video': ['视频', 'ビデオ'],
  'Audio': ['音频', 'オーディオ'],
  'Still': ['静帧', 'スチル'],
  'Dialogue': ['对白', 'ダイアログ'],
  'Effect': ['音效', '効果音'],
  'Music': ['音乐', '音楽'],
  'Silence': ['静音', '無音'],
  'Uncategorized': ['未分类', '未分類'],
  // The badges of media, and its Audio Category set by hand.
  'Transcribed': ['已转录', '文字起こし済み'],
  'Transcribed from another file': ['转录自另一个文件', '別のファイルから文字起こし'],
  'Set by hand': ['手动设置', '手動で設定'],
  'Change Audio Category': ['更改音频类别', 'オーディオカテゴリーを変更'],
  // Clear Classification (p. 415).
  'Clear Classification': ['清除分类', '分類を消去'],
  'Remove': ['移除', '削除'],
  // The sentences of the window, of the Collections and of Clear Classification.
  'No faces have been analyzed yet: choose media in the media pool, then Analyze clips for people in its AI Tools.': [
    '还没有分析过人脸。请在媒体池中选择媒体，然后在“AI 工具”中选择“分析片段中的人物”。',
    'まだ顔を解析していません。メディアプールでメディアを選び、「AI ツール」の「クリップの人物を解析」を選んでください。',
  ],
  'Drag faces onto a person to tag them, onto Other People to untag them, or onto New Person.': [
    '把人脸拖到某个人物上即可标记，拖到“其他人物”上即取消标记，拖到“新建人物”上即新建人物。',
    '顔を人物にドラッグするとタグ付けし、「その他の人物」にドラッグするとタグを解除し、「新しい人物」にドラッグすると新しい人物にします。',
  ],
  'A name given here is written to the People of the media that the person is seen in.': [
    '在此输入的姓名将写入该人物所出现素材的“人物”字段。', 'ここで付けた名前は、その人物が映っているメディアの「人物」に書き込まれます。',
  ],
  'All analyzed faces and people will be removed from the project. Undo brings them back.': [
    '将从项目中移除所有已分析的人脸和所有人物。撤销可以恢复。', 'プロジェクトから解析済みの顔とすべての人物を削除します。元に戻すと復元されます。',
  ],
  'The people could not be listed.': ['无法列出人物。', '人物を一覧にできませんでした。'],
  'The faces could not be tagged.': ['无法标记这些人脸。', '顔にタグを付けられませんでした。'],
  'The name or the role could not be written.': ['无法写入姓名或角色。', '名前または役割を書き込めませんでした。'],
  'The face database could not be reset.': ['无法重置人脸数据库。', '顔データベースをリセットできませんでした。'],
  'The models that find and recognize faces are not installed.': [
    '用于查找和识别人脸的模型还没有安装。', '顔を見つけて識別するモデルがインストールされていません。',
  ],
  'A smart bin needs a name and at least one rule.': ['智能素材箱需要一个名称和至少一条规则。', 'スマートビンには名前と 1 つ以上のルールが必要です。'],
  'A rule of a number needs a number as its value.': ['数值字段的规则需要填写一个数字。', '数値のフィールドのルールには数値を入力してください。'],
  'The collections could not be worked out.': ['无法生成集合列表。', 'コレクションを計算できませんでした。'],
  'Smart bins collect the media whose fields match their rules.': [
    '智能素材箱会自动汇集字段符合规则的素材。', 'スマートビンには、フィールドがルールに一致するメディアが集まります。',
  ],
  'A rule of the codec reads the codec of the picture, else of the sound; the width and the height are those of the picture held upright.': [
    '编码规则读取画面的编码，没有画面时读取声音的编码；宽度和高度是画面摆正后的尺寸。',
    'コーデックのルールは映像のコーデックを、映像がなければサウンドのコーデックを読み取ります。幅と高さは、正しい向きにした映像の大きさです。',
  ],
  'Is Not and Does Not Contain hold of media that names no one or has no subcategories.': [
    '未标记人物或无音频子类别的素材，同样会匹配“不等于”和“不包含”条件。', '「一致しない」と「含まない」は、人物やサブカテゴリーがないメディアにも当てはまります。',
  ],
  'Automatic collections of people and of sounds are made where Automatic Smart Bins are on in the Master Settings.': [
    '在“主设置”中打开“自动智能素材箱”后，才会自动生成人物和音频类别的集合。',
    '「マスター設定」で「自動スマートビン」をオンにすると、人物とサウンドのコレクションが自動で作られます。',
  ],
  'The smart bin could not be saved.': ['无法保存智能素材箱。', 'スマートビンを保存できませんでした。'],
  'The audio category and subcategories of {n} media items will be removed. Undo brings them back.': [
    '将移除 {n} 项素材的音频类别和子类别。撤销可以恢复。',
    '{n} 件のメディアのオーディオカテゴリーとサブカテゴリーを削除します。元に戻すと復元されます。',
  ],
} as const;

/** Keep YAMNet class names stable in the project, localizing only their presentation. */
export function soundLabel(name: string, labels: Readonly<Record<string, string>>): string {
  return Object.hasOwn(labels, name) ? labels[name] ?? name : name;
}

export type PeopleText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PeopleSentence = Extract<PeopleText, `${string}.`>;
export type PeopleLabel = Exclude<PeopleText, PeopleSentence>;

/** The label of each category of sound (`sound_class.rs`), by the category as the project writes it. */
export const PEOPLE_SOUND_CATEGORIES = {
  dialogue: 'Dialogue', effect: 'Effect', music: 'Music', silence: 'Silence', uncategorized: 'Uncategorized',
} as const satisfies Record<string, PeopleLabel>;

/** The label of each field that a rule of a smart bin reads of media (`smart_bin.rs`), by the field as the project writes it. */
export const PEOPLE_RULE_FIELDS = {
  name: 'Clip Name', camera: 'Camera #', angle: 'Angle', scene: 'Scene', shot: 'Shot', take: 'Take', people: 'People',
  sound_category: 'Audio Category', sound_label: 'Audio Subcategory', transcript: 'Transcript', codec: 'Codec', rate: 'Frame Rate',
  duration: 'Duration', width: 'Width', height: 'Height', kind: 'Type',
} as const satisfies Record<string, PeopleLabel>;

/** The label of each test of a rule, by the test as the project writes it. */
export const PEOPLE_RULE_TESTS = {
  is: 'Is', is_not: 'Is Not', contains: 'Contains', excludes: 'Does Not Contain', starts_with: 'Starts With', above: 'Greater Than',
  below: 'Less Than',
} as const satisfies Record<string, PeopleLabel>;

/** The label of each kind of media that a rule of `kind` takes: a picture that moves, sound alone, a still. */
export const PEOPLE_MEDIA_KINDS = { video: 'Video', audio: 'Audio', still: 'Still' } as const satisfies Record<string, PeopleLabel>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PeopleLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PeopleLabel, string>;
const sentences = (language: Language): Record<PeopleSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PeopleSentence, string>;

/** Its labels, as `label.studio.people` of the catalogues has them. */
export const peopleLabelsEn = labels('en');
export const peopleLabelsZh = labels('zh');
export const peopleLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.people` of the catalogues has them. */
export const peopleHintsEn = sentences('en');
export const peopleHintsZh = sentences('zh');
export const peopleHintsJa = sentences('ja');
