/**
 * The words of the AI of the Photo page (PROTOCOL.md, "Inference"): the panel of its models, where they run, and the actions that
 * select or remove with them, in English, Chinese and Japanese; each is said by its English, as the lens corrections are
 * (`messages/lens.ts`). The names of the models and of their licences are not translated.
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoAi`, and what is a sentence (which ends with one) under `hint.studio.photoAi`.
 */
const entries = {
  'Xenova exported the portrait matting model MODNet to ONNX (huggingface.co/Xenova/modnet).': [
    'Xenova 将人像抠图模型 MODNet 导出为 ONNX 格式（huggingface.co/Xenova/modnet）。',
    'Xenova が人物の切り抜き用モデル MODNet を ONNX 形式に変換しました（huggingface.co/Xenova/modnet）。',
  ],
  'Silero VAD v5.1.2 by the Silero Team.': ['Silero VAD v5.1.2 由 Silero 团队开发。', 'Silero VAD v5.1.2 は Silero チームの開発です。'],
  'VitTrack of OpenCV Zoo.': ['VitTrack 来自 OpenCV Zoo。', 'VitTrack は OpenCV Zoo のモデルです。'],
  'Places2 images are restricted to non-commercial research and education.': ['Places2 图像仅限非商业研究和教育使用。', 'Places2 の画像は非営利の研究と教育に限られます。'],
  'SA-1B training data is licensed for research only.': ['SA-1B 训练数据仅限研究使用。', 'SA-1B の学習データは研究目的でのみ使用できます。'],
  'AI models': ['AI 模型', 'AI モデル'],
  // What opens the AI models panel where a model is missing: most models are imported there, not downloaded.
  'AI models…': ['AI 模型…', 'AI モデル…'],
  'Device': ['设备', 'デバイス'],
  'Installed': ['已安装', 'インストール済み'],
  'Not installed': ['未安装', '未インストール'],
  'Download': ['下载', 'ダウンロード'],
  'Import': ['导入', '読み込み'],
  'Remove model': ['移除模型', 'モデルを削除'],
  'License': ['许可证', 'ライセンス'],
  'This model is not installed: download it, or import its files.': [
    '该模型尚未安装，请直接下载或手动导入模型文件。',
    'このモデルはインストールされていません。ダウンロードするか、ファイルを読み込んでください。',
  ],
  // The AI models panel of the Project Settings: where the models run, and each model or runtime, how it stands and what it is.
  'Runtime': ['运行库', 'ランタイム'],
  'Runs on': ['运行设备', '実行デバイス'],
  'Cannot run models': ['无法运行模型', 'モデルを実行できません'],
  'Problem': ['问题', '問題'],
  'Processor (CPU)': ['处理器（CPU）', 'プロセッサー（CPU）'],
  'Graphics card (GPU)': ['显卡（GPU）', 'グラフィックカード（GPU）'],
  'Runtime for the graphics card': ['显卡运行库', 'グラフィックカード用ランタイム'],
  'Loaded': ['已加载', '読み込み済み'],
  'Not loaded yet': ['尚未加载', 'まだ読み込まれていません'],
  'Models in memory': ['已加载模型的内存', '読み込んだモデルのメモリー'],
  'Memory of the graphics card': ['显存', 'グラフィックカードのメモリー'],
  // On a Mac the graphics card takes the memory of the processor (unified memory): what the engine uses of it, and may use.
  'Unified memory': ['统一内存', 'ユニファイドメモリー'],
  'Not known': ['未知', '不明'],
  'Refresh': ['刷新', '更新'],
  'Remove': ['移除', '削除'],
  'Version': ['版本', 'バージョン'],
  'Used for': ['用途', '用途'],
  'Notice': ['须知', '注意事項'],
  'Size': ['大小', 'サイズ'],
  'Source': ['来源', '入手先'],
  'Imported': ['已导入', '読み込み済み'],
  'Damaged': ['已损坏', '破損'],
  'Not published yet': ['尚未发布', '未公開'],
  'Partly downloaded': ['未下载完', 'ダウンロード途中'],
  'Downloading': ['正在下载', 'ダウンロード中'],
  'Downloaded': ['已下载', 'ダウンロード済み'],
  // Of the models of video too: the graphics adapter that the card's models use, what they take of the card, and a model that runs
  // on the processor whatever the device.
  'Graphics adapter': ['图形适配器', 'グラフィックアダプター'],
  'Models on the graphics card': ['显卡上的模型', 'グラフィックカード上のモデル'],
  'Processor only': ['仅限处理器', 'プロセッサーのみ'],
  'Clavilux downloads models to the AI folder on this computer and verifies each file.': [
    '模型从模型清单指定的地址下载到这台电脑的 AI 文件夹，每个文件都会边下载边校验。',
    'モデルは登録された場所から、このコンピューターの AI フォルダーにダウンロードします。各ファイルはダウンロードしながら検証します。',
  ],
  'The engine cannot run models now.': ['引擎现在无法运行模型。', 'エンジンは現在モデルを実行できません。'],
  'No runtime is loaded yet: one is loaded when a model first runs.': [
    '运行库尚未加载，将在首次运行模型时按需加载。',
    'ランタイムはまだ読み込まれていません。最初にモデルを実行するときに読み込みます。',
  ],
  'The device takes effect the next time the engine starts.': [
    '运行设备更改将在引擎下次启动时生效。',
    'デバイスの変更は、次にエンジンを起動したときに有効になります。',
  ],
  'The graphics runtime requires manual import of its files and licenses.': [
    '请手动导入显卡运行库及其许可文件。',
    'GPU ランタイムとライセンスファイルを手動で読み込んでください。',
  ],
  'Its license files are not with it: download them, or import them.': [
    '缺少配套许可证文件，请下载或手动导入。',
    'ライセンスファイルがありません。ダウンロードするか、読み込んでください。',
  ],
  'Its files are not published yet, so it cannot be downloaded: import its files instead.': [
    '该模型文件暂未公开发布，无法在线下载，请手动导入本地文件。',
    'ファイルがまだ公開されていないため、ダウンロードできません。代わりにファイルを読み込んでください。',
  ],
  'The license could not be opened.': ['无法打开许可证。', 'ライセンスを開けませんでした。'],
  // Why models do not run as wanted: one sentence for each problem that the engine tells of its runtime.
  'The runtime for the processor is not in this installation of Clavilux.': [
    '当前安装的 Clavilux 缺少 CPU 推理运行库。',
    'この Clavilux のインストールには、プロセッサー用ランタイムがありません。',
  ],
  'The CPU runtime is out of date. Reinstall Clavilux to update it.': [
    'CPU 运行库版本过旧，不满足引擎要求。',
    'プロセッサー用ランタイムが、エンジンが対応するバージョンより古いです。',
  ],
  'The runtime could not be loaded.': ['无法加载运行库。', 'ランタイムを読み込めませんでした。'],
  'The graphics card is wanted, but its runtime is not installed: models run on the processor.': [
    '已选择显卡推理，但尚未安装显卡运行库，模型将暂由 CPU 运行。',
    'グラフィックカードが選択されていますが、そのランタイムがインストールされていません。モデルはプロセッサーで実行します。',
  ],
  'A model could not use the graphics card. It runs on the processor.': [
    '某个模型无法使用显卡，该模型改用处理器运行。',
    'グラフィックカードを利用できなかったモデルをプロセッサーで実行しています。',
  ],
  'The runtime for the graphics card failed: models run on the processor.': [
    '显卡运行库加载失败，模型将暂由 CPU 运行。',
    'グラフィックカード用ランタイムでエラーが起きました。モデルはプロセッサーで実行します。',
  ],
  'Restart Clavilux to switch to the selected device.': [
    '当前已加载其他运行设备，新选择的设备将在引擎重启后生效。',
    '選択したものとは別のデバイスが読み込まれています。選択したデバイスは、次にエンジンを起動したときに有効になります。',
  ],
  'The memory of the graphics card is full: some models run on the processor.': [
    '显存不足，部分模型已切换至 CPU 运行。',
    'グラフィックカードのメモリーがいっぱいのため、一部のモデルはプロセッサーで実行します。',
  ],
  // Why the engine did not take in or remove a file: one sentence for each reason of its own.
  'The file is named as none of the files of this model.': [
    '所选文件名与该模型所需的文件均不匹配。',
    'このファイルの名前は、このモデルのどのファイルとも一致しません。',
  ],
  'The file is not the one that was published, so it was not taken in.': [
    '文件校验与官方发布版本不符，未予导入。',
    'このファイルは公開されたものと一致しないため、取り込みませんでした。',
  ],
  'It is loaded in the engine: it can be changed after the engine starts again.': [
    '该模型已在引擎中加载，重启引擎后方可更改或移除。',
    'エンジンに読み込まれています。エンジンを再起動したあとで変更できます。',
  ],
  'A file of the folder of AI could not be read or written.': ['无法读写 AI 文件夹里的文件。', 'AI フォルダーのファイルを読み書きできませんでした。'],
  'What was chosen is not a file.': ['选择的不是文件。', '選択したものはファイルではありません。'],
  // Why a download did not end well: one sentence for each reason that the shell gives.
  'The download was canceled.': ['下载已取消。', 'ダウンロードをキャンセルしました。'],
  'The download failed.': ['下载失败了。', 'ダウンロードできませんでした。'],
  'A downloaded file is not the one that was published, so it was deleted.': [
    '下载的文件与发布的不一致，已删除。',
    'ダウンロードしたファイルが公開されたものと一致しないため、削除しました。',
  ],
  'A downloaded file is not of the size that was published, so it was deleted.': [
    '下载的文件大小与发布的不一致，已删除。',
    'ダウンロードしたファイルのサイズが公開されたものと一致しないため、削除しました。',
  ],
  'The server did not give the file.': ['服务器没有提供这个文件。', 'サーバーがファイルを返しませんでした。'],
  'The file could not be downloaded: check the connection to the network.': [
    '无法下载文件，请检查网络连接。',
    'ファイルをダウンロードできませんでした。ネットワークの接続を確認してください。',
  ],
  'The file could not be written to the disk.': ['无法将文件写入磁盘。', 'ファイルをディスクに書き込めませんでした。'],
  'There is not enough room on the disk for its files.': ['磁盘可用空间不足，无法保存模型文件。', 'ディスクの空き容量が足りないため、ファイルを保存できません。'],
  'It names a place to download from that is not allowed.': ['下载地址不在受信任的允许列表内。', 'ダウンロード元が許可されていない場所です。'],
  'It would be written outside the folder of AI, which is not allowed.': [
    '目标路径超出 AI 模型目录范围，已拒绝写入。',
    'AI フォルダーの外に書き込むことになるため、許可されていません。',
  ],
  'It is being downloaded already.': ['该模型正在下载中。', 'すでにダウンロード中です。'],
  'The engine does not know this model.': ['引擎不认识这个模型。', 'エンジンはこのモデルを認識していません。'],
  'There is no folder for AI on this computer.': ['这台电脑上没有 AI 文件夹。', 'このコンピューターには AI フォルダーがありません。'],
  // The parts of a person that Select People selects (spec §11 `people`).
  'Person': ['整个人物', '人物全体'],
  'Face skin': ['面部皮肤', '顔の肌'],
  'Body skin': ['身体皮肤', '体の肌'],
  'Hair': ['头发', '髪'],
  'Clothes': ['衣服', '衣服'],
  'Others': ['其他', 'その他'],
  'Background': ['背景', '背景'],
  // The AI selections that bind the AI select tool, and AI remove of the selection.
  'Object by a click': ['点选对象', 'クリックでオブジェクトを選択'],
  'Sky by a click': ['点选天空', 'クリックで空を選択'],
  'Remove (AI)': ['移除（AI）', 'オブジェクト除去（AI）'],
  // Super Resolution in the photo menu, and what it says where the result would be too large or the photo is camera raw.
  'Super Resolution ×2': ['超分辨率 ×2', 'スーパー解像度 ×2'],
  'Super Resolution ×4': ['超分辨率 ×4', 'スーパー解像度 ×4'],
  'At most ×2 fits this photo.': ['这张照片最多只能放大到 2 倍。', 'この写真は 2 倍までしか拡大できません。'],
  'Neither ×2 nor ×4 fits this photo.': ['这张照片放大 2 倍或 4 倍都会超出尺寸上限。', 'この写真は 2 倍にも 4 倍にも拡大できません。'],
  'Highlights brighter than white are clipped in the enlarged photo.': [
    '放大后的照片会截去比白色更亮的高光。',
    '拡大した写真では、白より明るいハイライトがクリップされます。',
  ],
} as const;

export type PhotoAiText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoAiSentence = Extract<PhotoAiText, `${string}.`>;
export type PhotoAiLabel = Exclude<PhotoAiText, PhotoAiSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoAiLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoAiLabel, string>;
const sentences = (language: Language): Record<PhotoAiSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoAiSentence, string>;

/** Its labels, as `label.studio.photoAi` of the catalogues has them. */
export const photoAiLabelsEn = labels('en');
export const photoAiLabelsZh = labels('zh');
export const photoAiLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoAi` of the catalogues has them. */
export const photoAiHintsEn = sentences('en');
export const photoAiHintsZh = sentences('zh');
export const photoAiHintsJa = sentences('ja');
