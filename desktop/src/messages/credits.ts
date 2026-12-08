/**
 * The words of the credits and licences of the settings (`app/Credits.tsx`): what Columbina does
 * with the software and the data of others that it brings or downloads, and what their licences or
 * their makers ask to be said, in English, Chinese and Japanese. Each is said by its English, as the
 * lens corrections are (`messages/lens.ts`). The names of the software, of the models and of their
 * licences are not translated, and are not here: they are the component's.
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names
 * something (a label, which ends without a full stop) under `label.app.credits`, and what is a
 * sentence (which ends with one) under `hint.app.credits`. The list reads both as one.
 */
const entries = {
  'Credits and licences': ['致谢与许可', 'クレジットとライセンス'],
  'Models that are downloaded when they are first used': ['首次使用时才下载的模型', '初めて使うときにダウンロードするモデル'],
  'Open its page': ['打开项目主页', 'ページを開く'],
  // What the list is, and where the whole notices are.
  'Columbina is made with the software and the data of others, each under its own licence.': [
    'Columbina 使用了第三方开源软件与数据，均遵循各自的许可证。',
    'Columbina は他者のソフトウェアとデータを使っています。それぞれに固有のライセンスがあります。',
  ],
  'Their whole notices and the texts of their licences come with the application, beside its engine.': [
    '完整版权声明与许可证全文随应用程序附带，存放在引擎同级目录中。',
    'それらの表示とライセンスの全文は、アプリケーションのエンジンの隣にあります。',
  ],
  // What Columbina does with each piece of software.
  'Reads, writes and converts video and sound.': ['读取、写入和转换视频与音频。', '動画と音声の読み込み、書き出し、変換を行います。'],
  'Manages colour, with the ACES configs that are built into it.': [
    '管理色彩，并使用其内置的 ACES 配置。',
    'カラーを管理します。ACES の構成が組み込まれています。',
  ],
  'Reads the raw files of cameras.': ['读取相机的 RAW 文件。', 'カメラの RAW ファイルを読み込みます。'],
  'Finds the corrections of a lens.': ['查找镜头的校正数据。', 'レンズの補正データを見つけます。'],
  'Runs the models of the Photo page on the processor, and on the graphics card when it is chosen.': [
    '默认在 CPU 上运行照片页模型，选用显卡时则通过 GPU 运行。',
    '写真ページのモデルをプロセッサーで実行します。グラフィックスカードを選んだ場合はそちらで実行します。',
  ],
  'FFmpeg holds code of libjpeg for its discrete cosine transforms.': [
    'FFmpeg 的离散余弦变换使用了 libjpeg 的代码。',
    'FFmpeg の離散コサイン変換には libjpeg のコードが使われています。',
  ],
  // What each model does.
  'Finds the faces in a photo.': ['查找照片中的人脸。', '写真の中の顔を見つけます。'],
  'Finds the points of a face.': ['查找面部的特征点。', '顔の特徴点を見つけます。'],
  'Finds the pose of a person.': ['查找人体的姿态。', '人の姿勢を見つけます。'],
  'Tells hair, skin, clothes and the background apart.': ['区分头发、皮肤、衣服和背景。', '髪、肌、服、背景を区別します。'],
  'Fills what is removed from a photo.': ['填补从照片中移除的部分。', '写真から取り除いた部分を埋めます。'],
  'Selects an object that is clicked, and the sky.': ['选择点击的对象以及天空。', 'クリックした対象と空を選択します。'],
  'Selects the subject of a photo.': ['选择照片的主体。', '写真の被写体を選択します。'],
  'Selects the people in a photo.': ['选择照片中的人物。', '写真の人物を選択します。'],
  'Makes a photo two or four times as large.': ['将照片放大到两倍或四倍。', '写真を 2 倍または 4 倍に拡大します。'],
  // What a licence or the makers ask to be said.
  "Lens profiles from the Lensfun project's database, CC BY-SA 3.0.": [
    '镜头配置文件来自 Lensfun 项目的数据库，依据 CC BY-SA 3.0 许可。',
    'レンズプロファイルは Lensfun プロジェクトのデータベースのもので、CC BY-SA 3.0 のもとで提供されています。',
  ],
  'Changed files of the database would be released under the same licence.': [
    '数据库中被修改的文件将以相同的许可发布。',
    '変更したデータベースのファイルは、同じライセンスで公開します。',
  ],
  'This software is based in part on the work of the Independent JPEG Group.': [
    '本软件部分基于 Independent JPEG Group 的成果。',
    'このソフトウェアの一部は、Independent JPEG Group の成果に基づいています。',
  ],
  'MI-GAN was trained on the Places2 dataset, which its makers offer for non-commercial research and education only.': [
    'MI-GAN 使用 Places2 数据集训练，该数据集的制作者只允许将其用于非商业的研究和教育。',
    'MI-GAN は Places2 データセットで学習されています。このデータセットは、作成者が非営利の研究と教育のためにのみ提供しているものです。',
  ],
  'Converted to ONNX from the models of MediaPipe by the Columbina project.': [
    '由 Columbina 项目从 MediaPipe 的模型转换为 ONNX 格式。',
    'Columbina プロジェクトが MediaPipe のモデルを ONNX に変換しました。',
  ],
  'Converted to ONNX from the models of Real-ESRGAN by the Columbina project.': [
    '由 Columbina 项目从 Real-ESRGAN 的模型转换为 ONNX 格式。',
    'Columbina プロジェクトが Real-ESRGAN のモデルを ONNX に変換しました。',
  ],
} as const;

export type CreditsText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type CreditsSentence = Extract<CreditsText, `${string}.`>;
export type CreditsLabel = Exclude<CreditsText, CreditsSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<CreditsLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<CreditsLabel, string>;
const sentences = (language: Language): Record<CreditsSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<CreditsSentence, string>;

/** Its labels, as `label.app.credits` of the catalogues has them. */
export const creditsLabelsEn = labels('en');
export const creditsLabelsZh = labels('zh');
export const creditsLabelsJa = labels('ja');
/** Its sentences, as `hint.app.credits` of the catalogues has them. */
export const creditsHintsEn = sentences('en');
export const creditsHintsZh = sentences('zh');
export const creditsHintsJa = sentences('ja');
