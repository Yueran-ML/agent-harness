/**
 * The words of the credits and licences of the settings (`app/Credits.tsx`): what Clavilux does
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
  'Credits and licenses': ['致谢与许可', 'クレジットとライセンス'],
  'Models that are downloaded when they are first used': ['首次使用时才下载的模型', '初めて使うときにダウンロードするモデル'],
  'Open its page': ['打开项目主页', 'ページを開く'],
  // What the list is, and where the whole notices are.
  'Clavilux is made with the software and the data of others, each under its own license.': [
    'Clavilux 使用了他人的软件与数据，各自遵循自己的许可。',
    'Clavilux は他者のソフトウェアとデータを使っています。それぞれに固有のライセンスがあります。',
  ],
  'Their whole notices and the texts of their licenses come with the application, in its folder of licenses.': [
    '完整版权声明与许可证全文随应用程序附带，存放在它的许可文件夹中。',
    'それらの表示とライセンスの全文は、アプリケーションのライセンスのフォルダーにあります。',
  ],
  // What Clavilux does with each piece of software.
  'Reads, writes and converts video and sound.': ['读取、写入和转换视频与音频。', '動画と音声の読み込み、書き出し、変換を行います。'],
  'Manages color, with the ACES configs that are built into it.': [
    '管理色彩，并使用其内置的 ACES 配置。',
    'カラーを管理します。ACES の構成が組み込まれています。',
  ],
  'Reads the raw files of cameras.': ['读取相机的 RAW 文件。', 'カメラの RAW ファイルを読み込みます。'],
  'Finds the corrections of a lens.': ['查找镜头的校正数据。', 'レンズの補正データを見つけます。'],
  'Runs the AI models.': ['运行 AI 模型。', 'AI モデルを実行します。'],
  'Compiles the shaders of the engine for the graphics card.': ['为显卡编译引擎的着色器。', 'エンジンのシェーダーをグラフィックスカード用にコンパイルします。'],
  'Stretches sound in time and shifts its pitch.': ['在时间上拉伸声音，并改变它的音高。', '音声の長さを伸縮し、ピッチを変えます。'],
  'FFmpeg holds code of libjpeg for its discrete cosine transforms.': [
    'FFmpeg 的离散余弦变换使用了 libjpeg 的代码。',
    'FFmpeg の離散コサイン変換には libjpeg のコードが使われています。',
  ],
  'Runs the window of the application.': ['运行应用程序的窗口。', 'アプリケーションのウィンドウを動かします。'],
  'Draws the pages of the application inside Electron.': ['在 Electron 中绘制应用程序的页面。', 'Electron の中でアプリケーションのページを描画します。'],
  'Runs the agent and its tools.': ['运行 Agent 和它的工具。', 'エージェントとそのツールを実行します。'],
  // What each model does.
  'Voice generation. Installed on request on Windows and Linux.': ['用于配音。仅在 Windows 和 Linux 上按需安装。', '音声の生成に使います。Windows と Linux でのみ、希望時にインストールします。'],
  'Fills what is removed from a photo.': ['填补从照片中移除的部分。', '写真から取り除いた部分を埋めます。'],
  'Selects an object that is clicked, and the sky.': ['选择点击的对象以及天空。', 'クリックした対象と空を選択します。'],
  'Selects the subject of a photo.': ['选择照片的主体。', '写真の被写体を選択します。'],
  'Selects the people in a photo.': ['选择照片中的人物。', '写真の人物を選択します。'],
  'Finds where people speak in a recording.': ['查找录音中有人说话的部分。', '録音の中で人が話している部分を見つけます。'],
  'Follows an object through a video.': ['在视频中跟踪一个对象。', '動画の中で対象を追跡します。'],
  // What a licence or the makers ask to be said, and where more is said.
  "Lens profiles from the Lensfun project's database, CC BY-SA 3.0.": [
    '镜头配置文件来自 Lensfun 项目的数据库，依据 CC BY-SA 3.0 许可。',
    'レンズプロファイルは Lensfun プロジェクトのデータベースのもので、CC BY-SA 3.0 のもとで提供されています。',
  ],
  'Changed files of the database would be released under the same license.': [
    '数据库中被修改的文件将以相同的许可发布。',
    '変更したデータベースのファイルは、同じライセンスで公開します。',
  ],
  'It comes from the Windows SDK of Microsoft, whose terms for it are in the notices of the engine.': [
    '它来自 Microsoft 的 Windows SDK，相关条款见引擎的声明。',
    'Microsoft の Windows SDK に含まれるもので、その条項はエンジンの表示にあります。',
  ],
  'With Signalsmith Linear, under the same license.': [
    '同时使用 Signalsmith Linear，许可相同。',
    'Signalsmith Linear も使っています。ライセンスは同じです。',
  ],
  'This software is based in part on the work of the Independent JPEG Group.': [
    '本软件部分基于 Independent JPEG Group 的成果。',
    'このソフトウェアの一部は、Independent JPEG Group の成果に基づいています。',
  ],
  'It brings the software of others, each under its own license, which its notices list.': [
    '它包含他人的软件，各自遵循自己的许可，详见它的声明。',
    '他者のソフトウェアを含んでいます。それぞれのライセンスは、その表示に記載されています。',
  ],
  'MI-GAN was trained on the Places2 dataset, which its makers offer for non-commercial research and education only.': [
    'MI-GAN 使用 Places2 数据集训练，该数据集的制作者只允许将其用于非商业的研究和教育。',
    'MI-GAN は Places2 データセットで学習されています。このデータセットは、作成者が非営利の研究と教育のためにのみ提供しているものです。',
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
