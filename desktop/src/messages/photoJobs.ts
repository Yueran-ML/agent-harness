/**
 * The words of the jobs of the Photo page (PROTOCOL.md, "Jobs on photos"), in English, Chinese and Japanese: each is said by its
 * English, as the lens corrections are (`messages/lens.ts`). They are the kinds of the jobs, the stages that their progress tells,
 * their outcomes, and one sentence for each reason that a job, a tool or the pixel store gives for what it did not do; a reason
 * that has none of its own is said by "It failed.". The jobs bar reads them as they are, by these English keys.
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoJobs`, and what is a sentence (which ends with one) under `hint.studio.photoJobs`.
 */
const entries = {
  // The kinds of the jobs.
  'Merge down': ['向下合并', '下のレイヤーと結合'],
  'Flatten': ['拼合图像', '画像を統合'],
  'Content-Aware Fill': ['内容识别填充', 'コンテンツに応じた塗りつぶし'],
  'Select Subject': ['选择主体', '被写体を選択'],
  'Select People': ['选择人物', '人物を選択'],
  'Select Object': ['选择对象', 'オブジェクトを選択'],
  'Select Sky': ['选择天空', '空を選択'],
  'Remove': ['移除', '削除'],
  'Super Resolution': ['超分辨率', 'スーパー解像度'],
  'Detect faces': ['检测人脸', '顔を検出'],
  'One-click beauty': ['一键美颜', 'ワンクリック美顔'],
  'Skin smoothing': ['磨皮', '肌のスムージング'],
  'Find blemishes': ['查找瑕疵', 'シミやニキビを検出'],
  'Upright': ['Upright', 'Upright 補正'],
  // The stages that the progress of a job tells.
  'Queued': ['排队中', '待機中'],
  'Reading the picture': ['正在读取画面', '画像を読み込み中'],
  'Running the model': ['正在运行模型', 'モデルを実行中'],
  'Faces': ['人脸', '顔'],
  'People': ['人物', '人物'],
  'Parts': ['部位', 'パーツ'],
  'Filling': ['正在填充', '塗りつぶし中'],
  'Writing': ['正在写入', '書き込み中'],
  // What can be done to a job, and how it ended.
  'Cancel': ['取消', 'キャンセル'],
  'Done': ['完成', '完了'],
  'Cancelled': ['已取消', 'キャンセル済み'],
  'Failed': ['失败', '失敗'],
  // Why a job, a tool or a change of layers did not do what it was asked: one sentence for each reason.
  'The photo changed while this ran, so nothing was applied.': [
    '运行期间照片有了改动，所以没有应用任何更改。', '実行中に写真が変更されたため、何も適用しませんでした。',
  ],
  'A model that this needs is not installed.': ['这项操作需要的模型还没有安装。', '必要なモデルがインストールされていません。'],
  'It was cancelled.': ['已取消。', 'キャンセルされました。'],
  'Some pixels that this names are not in the project.': ['该操作引用的部分像素数据不在当前项目中。', '一部のピクセルがこのプロジェクトにありません。'],
  "A layer's pixels are not of the kind that their place needs.": [
    '图层的像素格式与所在图层位置不兼容。', 'レイヤーのピクセルの種類が、その場所に合っていません。',
  ],
  'A mask, a selection or a field is not of the size of the photo.': [
    '蒙版、选区或变形场的尺寸与照片不一致。', 'マスク、選択範囲、または変形フィールドのサイズが写真と一致しません。',
  ],
  'The layer is locked.': ['图层已锁定。', 'レイヤーはロックされています。'],
  'A version with layers or a selection keeps the picture that it starts from.': [
    '包含图层或选区的版本不能更换其底图。', 'レイヤーや選択範囲のあるバージョンは、元になる画像を変更できません。',
  ],
  'The result would be larger than 16384 pixels on a side.': ['处理结果的单边尺寸将超过 16384 像素上限。', '結果の一辺が 16384 ピクセルを超えてしまいます。'],
  'This is not built yet.': ['该功能暂未实现。', 'この機能はまだできていません。'],
  'The tool was let go: another took the pointer.': [
    '已退出当前工具，指针已被其他操作占用。', 'ツールを解除しました。別の操作がポインターを使っています。',
  ],
  'The tool was let go: another photo is shown.': [
    '已退出当前工具，当前已切换到其他照片。', 'ツールを解除しました。別の写真が表示されています。',
  ],
  'The licence of this model is not with it.': ['缺少该模型的许可证文件。', 'このモデルにはライセンスが付属していません。'],
  'It failed.': ['操作失败了。', '失敗しました。'],
} as const;

export type PhotoJobsText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PhotoJobsSentence = Extract<PhotoJobsText, `${string}.`>;
export type PhotoJobsLabel = Exclude<PhotoJobsText, PhotoJobsSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PhotoJobsLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoJobsLabel, string>;
const sentences = (language: Language): Record<PhotoJobsSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PhotoJobsSentence, string>;

/** Its labels, as `label.studio.photoJobs` of the catalogues has them. */
export const photoJobsLabelsEn = labels('en');
export const photoJobsLabelsZh = labels('zh');
export const photoJobsLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.photoJobs` of the catalogues has them. */
export const photoJobsHintsEn = sentences('en');
export const photoJobsHintsZh = sentences('zh');
export const photoJobsHintsJa = sentences('ja');
