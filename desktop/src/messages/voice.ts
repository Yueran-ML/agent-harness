/**
 * The words of the voice of Breeze TTS 2, in English, Chinese and Japanese, each said by its English as the words of the sound by
 * models are (`messages/soundAi.ts`): the Voice section of the AI models panel (its install, the licence that is accepted before
 * it, the server and its settings, and a sentence for each problem that the program tells by its code), and the Voiceover dialog of
 * the Fairlight page (the text, the voice, the take, saving it as a voice and placing it at the playhead). The names of Breeze TTS 2,
 * WSL, its commands and its licence are not translated, nor are the sounds that are written into a text (`[笑]`, `(laugh)`).
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.voice`, and its sentences (which end with one)
 * under `hint.studio.voice`. `{free}`, `{total}`, `{date}`, `{i}`, `{n}` and `{s}` are put in place where the words are said.
 */
const entries = {
  // The section of the AI models panel: its title, and how Breeze stands on this computer.
  'Voice (Breeze TTS 2)': ['语音（Breeze TTS 2）', '音声（Breeze TTS 2）'],
  'Platform': ['平台', 'プラットフォーム'],
  'WSL on this computer': ['本机 WSL', 'このコンピューターの WSL'],
  'Linux on this computer': ['本机 Linux', 'このコンピューターの Linux'],
  'WSL distribution': ['WSL 发行版', 'WSL ディストリビューション'],
  'Graphics card': ['显卡', 'グラフィックカード'],
  '{free} free of {total}': ['可用 {free}，共 {total}', '空き {free}（全体 {total}）'],
  'Model': ['模型', 'モデル'],
  'Installed': ['已安装', 'インストール済み'],
  'Not installed': ['未安装', '未インストール'],
  'Port': ['端口', 'ポート'],
  'Default distribution': ['默认发行版', '既定のディストリビューション'],
  'Server': ['服务器', 'サーバー'],
  'Running': ['运行中', '実行中'],
  'Stopped': ['已停止', '停止済み'],
  'Your own server': ['你自己的服务器', '自分のサーバー'],
  'Problem': ['问题', '問題'],
  // The licence of the weights, which is accepted before the install.
  'License': ['许可证', 'ライセンス'],
  'Accepted on {date}': ['已于 {date} 接受', '{date} に同意済み'],
  'Read the license': ['阅读许可证', 'ライセンスを読む'],
  'I accept the license': ['我接受此许可证', 'ライセンスに同意する'],
  // What can be done with it, and its settings.
  'Install': ['安装', 'インストール'],
  'Installing': ['正在安装', 'インストール中'],
  'Uninstall': ['卸载', 'アンインストール'],
  'Stop server': ['停止服务器', 'サーバーを停止'],
  'Refresh': ['刷新', '更新'],
  'Stop when idle for (minutes)': ['空闲多久后停止（分钟）', 'アイドル時の自動停止（分）'],
  'Use my own server address': ['使用我自己的服务器地址', '自分のサーバーのアドレスを使う'],
  'Server address': ['服务器地址', 'サーバーのアドレス'],
  'Save': ['保存', '保存'],
  // The steps of an install, of the start of the server and of a take, as their progress says them.
  'Checking the system': ['正在检查系统', 'システムを確認中'],
  'Downloading uv': ['正在下载 uv', 'uv をダウンロード中'],
  'Downloading the code': ['正在下载代码', 'コードをダウンロード中'],
  'Installing Python': ['正在安装 Python', 'Python をインストール中'],
  'Installing packages': ['正在安装依赖包', 'パッケージをインストール中'],
  'Downloading the model': ['正在下载模型', 'モデルをダウンロード中'],
  'Setting up the launcher': ['正在配置启动器', 'ランチャーを設定中'],
  'Starting the server': ['正在启动服务器', 'サーバーを起動中'],
  'Speaking': ['正在生成语音', '音声を生成中'],
  // The Voiceover dialog of the Fairlight page.
  'Voiceover': ['配音', 'ボイスオーバー'],
  'Text': ['文本', 'テキスト'],
  'Voice': ['声音', '声'],
  'Saved voice': ['已保存的声音', '保存した声'],
  'Describe a voice': ['描述声音', '声を言葉で指定'],
  'Clone from a clip': ['从片段克隆', 'クリップから複製'],
  'Voice description': ['声音描述', '声の説明'],
  'Clip': ['片段', 'クリップ'],
  'From (s)': ['起点（秒）', '開始（秒）'],
  'To (s)': ['终点（秒）', '終了（秒）'],
  'What is said in it': ['这段说了什么', 'その部分で話している内容'],
  "This is my own voice, or I have the speaker's permission": ['这是我本人的声音，或我已获得说话人的许可', '自分の声である、または話者の許可を得ている'],
  'Seed': ['种子', 'シード'],
  'Random': ['随机', 'ランダム'],
  'Generate': ['生成', '生成'],
  'Sentence {i} of {n}': ['第 {i} 句，共 {n} 句', '{n} 文中 {i} 文目'],
  '{s} s of speech': ['已生成 {s} 秒语音', '{s} 秒分を生成'],
  'Save as voice': ['保存为声音', '声として保存'],
  'Voice name': ['声音名称', '声の名前'],
  'Track': ['轨道', 'トラック'],
  'New audio track': ['新建音频轨道', '新規オーディオトラック'],
  'Place at playhead': ['放到播放头处', '再生ヘッドの位置に配置'],
  'Open voice settings': ['打开语音设置', '音声の設定を開く'],

  // What the section says of Breeze, and of its licence.
  'Voice generation is not available on this system.': ['此系统不支持语音生成。', 'このシステムでは音声生成を利用できません。'],
  'To generate speech on this system, connect to your own server.': [
    '此系统无法在本机运行语音模型，请连接自己的服务器生成语音。', 'このシステムで音声を生成するには、ご自分のサーバーに接続してください。',
  ],
  'Breeze TTS 2 makes speech in Chinese and English on an NVIDIA graphics card with at least 8 GB of free memory, in WSL or on Linux. None of it comes with Clavilux: installing downloads about 7 GB of model files and 3 to 4 GB of packages from their publishers.': [
    'Breeze TTS 2 运行在 WSL 或 Linux 中，可在空闲显存不少于 8 GB 的 NVIDIA 显卡上生成中文和英文语音。Clavilux 不附带它的任何文件：安装时会从各发布方下载约 7 GB 的模型文件和 3–4 GB 的依赖包。',
    'Breeze TTS 2 は WSL または Linux 上で動き、空きメモリーが 8 GB 以上ある NVIDIA のグラフィックカードで中国語と英語の音声を生成します。Clavilux には同梱されておらず、インストール時に約 7 GB のモデルファイルと 3〜4 GB のパッケージを各配布元からダウンロードします。',
  ],
  'The model is published under the BreezeBlue Research and Non-Commercial License: the model and the speech that it makes may be used for research and non-commercial purposes only.': [
    '该模型以 BreezeBlue Research and Non-Commercial License 发布：模型本身及其生成的语音仅可用于研究和非商业用途。',
    'このモデルは BreezeBlue Research and Non-Commercial License で公開されています。モデルと、それで生成した音声は、研究および非商用の目的にのみ使用できます。',
  ],
  'Read the license and accept it before installing.': ['安装前请先阅读并接受许可证。', 'インストールの前に、ライセンスを読んで同意してください。'],
  'Installing can take a long time. If it stops or is cancelled, Install again continues where it left off.': [
    '安装可能需要很长时间。如果中途停止或被取消，再次点击“安装”会从中断处继续。',
    'インストールには時間がかかることがあります。途中で止まったりキャンセルしたりしても、もう一度「インストール」を押せば続きから再開します。',
  ],
  'Installing was canceled. Install again to continue where it left off.': [
    '安装已取消。再次安装会从中断处继续。', 'インストールをキャンセルしました。もう一度インストールすると、続きから再開します。',
  ],
  'Breeze TTS 2 is installed.': ['Breeze TTS 2 已安装。', 'Breeze TTS 2 をインストールしました。'],
  'Uninstall Breeze TTS 2? This deletes about 7 GB of downloaded files inside WSL. Saved voices are kept.': [
    '要卸载 Breeze TTS 2 吗？这会删除 WSL 中约 7 GB 的已下载文件。已保存的声音会保留。',
    'Breeze TTS 2 をアンインストールしますか？WSL 内にダウンロードした約 7 GB のファイルを削除します。保存した声は残ります。',
  ],
  'Uninstall Breeze TTS 2? This deletes about 7 GB of downloaded files. Saved voices are kept.': [
    '要卸载 Breeze TTS 2 吗？这会删除约 7 GB 的已下载文件。已保存的声音会保留。',
    'Breeze TTS 2 をアンインストールしますか？ダウンロードした約 7 GB のファイルを削除します。保存した声は残ります。',
  ],
  'The server stops by itself after this many minutes without a request, to free the memory of the graphics card.': [
    '服务器在这段时间内没有收到请求就会自动停止，以释放显存。',
    'この時間リクエストがないと、サーバーは自動的に停止してグラフィックカードのメモリーを解放します。',
  ],
  'With your own address set, Clavilux uses the server that you run there, and installs, starts or stops nothing.': [
    '设置了自己的地址后，Clavilux 会直接使用你在该地址运行的服务器，不会安装、启动或停止任何东西。',
    '自分のアドレスを設定すると、Clavilux はそこで動いているサーバーを使い、インストール・起動・停止は一切行いません。',
  ],
  // A sentence for each problem that the program tells by its code; any other is said in the program's words.
  'WSL is not installed. Open PowerShell as administrator, run wsl --install, restart the computer, then come back here.': [
    'WSL 尚未安装。请以管理员身份打开 PowerShell，运行 wsl --install，重启电脑后再回到这里。',
    'WSL がインストールされていません。管理者として PowerShell を開いて wsl --install を実行し、コンピューターを再起動してから、ここに戻ってください。',
  ],
  'The server port is busy. Choose a different port.': [
    '服务器端口已占用，请更换端口。', 'サーバーのポートが使用中です。別のポートを選択してください。'
  ],
  'Could not check the voice environment. Check WSL or the configured server.': [
    '无法检查语音环境，请检查 WSL 或已配置的服务器。', '音声環境を確認できません。WSL または設定したサーバーを確認してください。'
  ],
  'The selected WSL distribution is unavailable. Choose another distribution.': [
    '所选 WSL 发行版不可用，请重新选择。', '選択した WSL ディストリビューションは利用できません。別のものを選択してください。'
  ],
  'WSL has no Linux distribution yet. Run wsl --install -d Ubuntu in PowerShell, create its user, then come back here.': [
    'WSL 中还没有 Linux 发行版。请在 PowerShell 中运行 wsl --install -d Ubuntu，创建好用户后再回到这里。',
    'WSL にまだ Linux ディストリビューションがありません。PowerShell で wsl --install -d Ubuntu を実行し、ユーザーを作成してから、ここに戻ってください。',
  ],
  'No NVIDIA graphics card can be seen from WSL. Install the current NVIDIA driver, which supports WSL, and check that nvidia-smi works inside WSL.': [
    '在 WSL 中检测不到 NVIDIA 显卡。请安装最新的 NVIDIA 驱动（已支持 WSL），并确认在 WSL 中可以运行 nvidia-smi。',
    'WSL から NVIDIA のグラフィックカードが見えません。WSL に対応した最新の NVIDIA ドライバーをインストールし、WSL 内で nvidia-smi が動くことを確認してください。',
  ],
  'No NVIDIA graphics card was found. Install the NVIDIA driver and check that nvidia-smi works.': [
    '未找到 NVIDIA 显卡。请安装 NVIDIA 驱动，并确认可以运行 nvidia-smi。',
    'NVIDIA のグラフィックカードが見つかりません。NVIDIA ドライバーをインストールし、nvidia-smi が動くことを確認してください。',
  ],
  'The Linux distribution lacks curl or tar. Install them there (on Ubuntu: sudo apt install curl tar), then refresh.': [
    '该 Linux 发行版缺少 curl 或 tar。请先在其中安装（Ubuntu 上运行 sudo apt install curl tar），然后刷新。',
    'Linux ディストリビューションに curl または tar がありません。そこにインストールしてから（Ubuntu では sudo apt install curl tar）、更新してください。',
  ],
  'Less than 8 GB of graphics memory is free right now. Close games or other models that use the graphics card, then try again.': [
    '当前空闲显存不足 8 GB。请关闭正在占用显卡的游戏或其他模型，然后重试。',
    '現在、グラフィックカードの空きメモリーが 8 GB 未満です。グラフィックカードを使っているゲームや他のモデルを閉じてから、もう一度お試しください。',
  ],
  'Breeze TTS 2 is not installed yet.': ['Breeze TTS 2 尚未安装。', 'Breeze TTS 2 はまだインストールされていません。'],
  // Why a command or a take was refused, by its code.
  'Accept the license first.': ['请先接受许可证。', '先にライセンスに同意してください。'],
  "Confirm that this is your own voice, or that you have the speaker's permission.": [
    '请确认这是你本人的声音，或你已获得说话人的许可。', '自分の声であること、または話者の許可を得ていることを確認してください。',
  ],
  'Wait for voice jobs to finish or cancel them before unloading.': ['请先等配音任务结束或取消任务，再卸载模型。', '音声の処理が終わるまで待つか、キャンセルしてからモデルを解放してください。'],
  'This is running already.': ['该任务已在运行。', 'すでに実行中です。'],
  'It did not finish in time.': ['未能在限定时间内完成。', '時間内に終わりませんでした。'],
  // The Voiceover dialog.
  'Breeze TTS 2 is not installed. Install it in the Voice section of the settings.': [
    'Breeze TTS 2 尚未安装，请在设置的“语音”部分中安装。', 'Breeze TTS 2 がインストールされていません。設定の「音声」でインストールしてください。',
  ],
  'Add sounds in the text: [笑] [咳嗽] [清嗓子] [叹气] in Chinese, (laugh) (cough) (clears throat) (sigh) in English.': [
    '可以在文本中插入声音：中文写作 [笑] [咳嗽] [清嗓子] [叹气]，英文写作“(laugh) (cough) (clears throat) (sigh)”。',
    'テキストに音を入れられます。中国語では [笑] [咳嗽] [清嗓子] [叹气]、英語では「(laugh) (cough) (clears throat) (sigh)」と書きます。',
  ],
  'Describe how the voice sounds: who speaks, their age, their tone and their pace.': [
    '描述声音的特点，例如说话人是谁、年龄、语气和语速。', '話し手や年齢、口調、話す速さなど、声の特徴を説明してください。',
  ],
  'Use at most 15 seconds of the clip where one person speaks clearly, and type exactly what is said in it.': [
    '选取片段中不超过 15 秒、只有一个人清楚说话的部分，并准确输入这段话的内容。',
    'クリップのうち、一人がはっきり話している 15 秒以内の部分を選び、話している内容を正確に入力してください。',
  ],
  'Filled in from the transcription of the clip: check that it matches what is said.': [
    '已根据片段的转录自动填入，请核对与实际所说是否一致。', 'クリップの文字起こしから入力しました。実際に話している内容と合っているか確認してください。',
  ],
  'Tick this again for each take.': ['每次生成前都需要重新勾选。', '生成するたびに、改めてチェックしてください。'],
  'Speech takes about twice as long to make as it plays.': ['生成语音所需的时间约为语音时长的两倍。', '音声の生成には、再生時間のおよそ 2 倍の時間がかかります。'],
  'Generating was canceled.': ['已取消生成。', '生成をキャンセルしました。'],
  'The take could not be played.': ['无法播放生成的语音。', '生成した音声を再生できませんでした。'],
  'This will replace the saved voice and its recording.': ['这会覆盖已保存的声音及其录音。', '保存済みの声と録音を上書きします。'],
  'Delete this voice and its recording.': ['删除该声音及其录音。', 'この声と録音を削除します。'],
  'The voice is deleted.': ['已删除该声音。', '声を削除しました。'],
  'Enter an HTTP or HTTPS server address.': ['请输入 HTTP 或 HTTPS 服务器地址。', 'HTTP または HTTPS サーバーのアドレスを入力してください。'],
  'Use a valid file name of 1 to 64 characters.': ['请使用 1 到 64 个字符的有效文件名。', '1～64 文字の有効なファイル名を使用してください。'],
  'Check the voice settings and try again.': ['请检查声音设置后重试。', '音声設定を確認して再試行してください。'],
  'The voice is saved.': ['声音已保存。', '声を保存しました。'],
  'The voiceover is placed at the playhead.': ['配音已放到播放头处。', 'ボイスオーバーを再生ヘッドの位置に配置しました。'],
  'Generated speech may be used for non-commercial purposes only (Breeze license).': [
    '生成的语音仅限非商业用途（Breeze 许可证）。', '生成した音声は非商用の目的にのみ使用できます（Breeze ライセンス）。',
  ],
} as const;

export type VoiceText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop or a question mark. The others are labels. */
export type VoiceSentence = Extract<VoiceText, `${string}.` | `${string}?`>;
export type VoiceLabel = Exclude<VoiceText, VoiceSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.') || key.endsWith('?');
const labels = (language: Language): Record<VoiceLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<VoiceLabel, string>;
const sentences = (language: Language): Record<VoiceSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<VoiceSentence, string>;

/** Its labels, as `label.studio.voice` of the catalogues has them. */
export const voiceLabelsEn = labels('en');
export const voiceLabelsZh = labels('zh');
export const voiceLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.voice` of the catalogues has them. */
export const voiceHintsEn = sentences('en');
export const voiceHintsZh = sentences('zh');
export const voiceHintsJa = sentences('ja');

/** Words with what they name put in place of `{name}`. */
export function filled(words: string, values: Readonly<Record<string, string | number>>): string {
  return words.replace(/\{(\w+)\}/g, (whole, name: string) => (Object.hasOwn(values, name) ? String(values[name]) : whole));
}
