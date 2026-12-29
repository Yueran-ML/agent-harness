/**
 * The words of the jobs of the Photo page (PROTOCOL.md, "Jobs on photos"), in English, Chinese and Japanese: each is said by its
 * English, as the lens corrections are (`messages/lens.ts`). They are the kinds of the jobs, the stages that their progress tells,
 * their outcomes, and one sentence for each reason that a job, a tool or the pixel store gives for what it did not do; a reason
 * that has none of its own is said by "Try again. If the problem persists, check the log for details.". The jobs bar reads them as they are, by these English keys.
 *
 * The catalogues of the interface hold them in two places, as they hold every word: what names something (a label, which ends
 * without a full stop) under `label.studio.photoJobs`, and what is a sentence (which ends with one) under `hint.studio.photoJobs`.
 */
const entries = {
  // The kinds of the jobs.
  'Jobs ahead': ['前方任务数', '先行ジョブ数'],
  'Free up disk space before enlarging the picture.': ['请先释放磁盘空间再放大图片。', '画像を拡大する前に空き容量を増やしてください。'],
  'Merge down': ['向下合并', '下のレイヤーと結合'],
  'Flatten': ['拼合图像', '画像を統合'],
  'Content-Aware Fill': ['内容识别填充', 'コンテンツに応じた塗りつぶし'],
  'Select Subject': ['选择主体', '被写体を選択'],
  'Select People': ['选择人物', '人物を選択'],
  'Select Object': ['选择对象', 'オブジェクトを選択'],
  'Select Sky': ['选择天空', '空を選択'],
  'Remove': ['移除', 'オブジェクト除去'],
  'Super Resolution': ['超分辨率', 'スーパー解像度'],
  'Detect faces': ['检测人脸', '顔を検出'],
  'One-click beauty': ['一键美颜', 'ワンクリック美顔'],
  'Skin smoothing': ['磨皮', '肌のスムージング'],
  'Find blemishes': ['查找瑕疵', 'シミやニキビを検出'],
  'Upright': ['Upright', 'Upright'],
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
  'Canceled': ['已取消', 'キャンセル済み'],
  'Failed': ['失败', '失敗'],
  // Why a job, a tool or a change of layers did not do what it was asked: one sentence for each reason.
  'The photo changed while this ran, so nothing was applied.': [
    '运行期间照片有了改动，所以没有应用任何更改。', '実行中に写真が変更されたため、何も適用しませんでした。',
  ],
  'Not enough memory to run this model. Close other applications or use a smaller model.': ['内存不足，无法运行模型。请关闭其他应用或改用较小的模型。', 'メモリー不足です。他のアプリを終了するか、より小さなモデルを使ってください。'],
  'The inference runtime could not load. Check its installation and version.': ['推理运行库加载失败。请检查安装和版本。', '推論ランタイムを読み込めません。インストールとバージョンを確認してください。'],
  'The model file is invalid. Import a valid model file.': ['模型文件格式无效。请重新导入正确的模型文件。', 'モデルファイルが無効です。正しいファイルを再度読み込んでください。'],
  'The model file is damaged. Replace it with a verified copy.': ['模型文件已损坏。请替换为经过验证的文件。', 'モデルが破損しています。検証済みのファイルに置き換えてください。'],
  'This model cannot be downloaded yet. Import the original files manually.': ['该模型尚未开放下载，请手动导入原始文件。', 'このモデルはまだダウンロードできません。元のファイルを手動で読み込んでください。'],
  'Unable to read or write the model files. Check access and disk space.': ['无法读写模型文件，请检查访问权限和磁盘空间。', 'モデルファイルを読み書きできません。アクセス権と空き容量を確認してください。'],
  'The model failed during inference. Check the error details.': ['模型运行失败，请查看错误详情。', '推論中にエラーが発生しました。詳細を確認してください。'],
  'A model that this needs is not installed.': ['这项操作需要的模型还没有安装。', '必要なモデルがインストールされていません。'],
  'It was canceled.': ['已取消。', 'キャンセルされました。'],
  'Some image data is missing. Undo the last change and retry.': ['该操作引用的部分像素数据不在当前项目中。', '一部のピクセルがこのプロジェクトにありません。'],
  "The layer has an incompatible pixel format. Undo the last change and retry.": [
    '图层的像素格式与所在图层位置不兼容。', 'レイヤーのピクセルの種類が、その場所に合っていません。',
  ],
  'A mask, a selection or a field is not of the size of the photo.': [
    '蒙版、选区或变形场的尺寸与照片不一致。', 'マスク、選択範囲、または変形フィールドのサイズが写真と一致しません。',
  ],
  'No matching region was detected.': ['未检测到匹配区域。', '該当する領域が見つかりません。'],
  'No lines found. Manual settings are unchanged.': ['未找到线条，已保留手动设置。', '線が見つからないため手動設定を保持しました。'],
  'Cannot save the picture. Check storage space and permissions.': ['无法保存图片，请检查磁盘空间与权限。', '画像を保存できません。空き容量と権限を確認してください。'],
  'The enlarged version does not include the original layers.': ['放大后的版本不包含原图层。', '拡大版には元のレイヤーが含まれません。'],
  'The selection contains no pixels on this layer.': ['选区内没有当前图层的像素。', 'このレイヤーの選択範囲にはピクセルがありません。'],
  'Exit comparison to use editing tools.': ['请先退出对比模式再使用编辑工具。', '編集するには比較表示を終了してください。'],
  'Move affects the entire layer, including pixels outside the selection.': ['移动会作用于整层，包括选区外的像素。', '選択範囲外を含むレイヤー全体を移動します。'],
  'Draw a new patch outline. The current selection is ignored.': ['请重新圈出修补区域，当前选区不会用于修补。', '現在の選択範囲は使われません。修復範囲を描いてください。'],
  'Show the layer before editing it.': ['请先显示图层再编辑。', '編集するにはレイヤーを表示してください。'],
  'Flatten bakes in Camera Raw and lens corrections.': ['拼合会固定当前的 RAW 和镜头校正效果。', '統合すると RAW とレンズ補正の結果が固定されます。'],
  'The layer is locked.': ['图层已锁定。', 'レイヤーはロックされています。'],
  'A version with layers or a selection keeps the picture that it starts from.': [
    '包含图层或选区的版本不能更换其底图。', 'レイヤーや選択範囲のあるバージョンは、元になる画像を変更できません。',
  ],
  'The result would be larger than 16384 pixels on a side.': ['处理结果的单边尺寸将超过 16384 像素上限。', '結果の一辺が 16384 ピクセルを超えてしまいます。'],
  'This feature is unavailable in this version.': ['该功能暂未实现。', 'この機能はまだできていません。'],
  'Another tool took control of the pointer. Select your tool and try again.': [
    '已退出当前工具，指针已被其他操作占用。', 'ツールを解除しました。別の操作がポインターを使っています。',
  ],
  'The tool was let go: another photo is shown.': [
    '已退出当前工具，当前已切换到其他照片。', 'ツールを解除しました。別の写真が表示されています。',
  ],
  'The license of this model is not with it.': ['缺少该模型的许可证文件。', 'このモデルにはライセンスが付属していません。'],
  'Hold {key} and click the photo to set a sample source first.': ['请先按住 {key} 单击照片，设置取样源。', 'まず {key} キーを押しながら写真をクリックして、サンプル位置を指定してください。'],
  'Make a selection before filling.': ['请先创建选区，再填充。', '塗りつぶす範囲を先に選択してください。'],
  'Select the area to remove first.': ['请先选中要移除的区域。', '先に削除する領域を選択してください。'],
  'No red pupil found. Draw a box around the red pupil.': ['未找到红色瞳孔，请框住红色瞳孔。', '赤い瞳孔がありません。赤い瞳孔を枠で囲んでください。'],
  'The source picture could not be read.': ['无法读取源图像。', '元の画像を読み取れませんでした。'],
  'The selected photo or layer no longer exists.': ['选中的照片或图层已不存在。', '選択した写真またはレイヤーがありません。'],
  'No skin was detected in this photo.': ['这张照片中未检测到皮肤。', 'この写真では肌を検出できませんでした。'],
  'This operation requires a different type of layer.': ['请选择适用于此操作的图层类型。', 'この操作に対応する種類のレイヤーを選択してください。'],
  'The photo cannot be edited with the current settings.': ['当前设置下无法编辑这张照片。', '現在の設定では写真を編集できません。'],
  'Unable to read or write the layer pixels.': ['无法读写图层像素。', 'レイヤーのピクセルを読み書きできません。'],
  'Choose an available layer.': ['请选择可用的图层。', '使用可能なレイヤーを選択してください。'],
  'Check the tool settings and try again.': ['请检查工具设置后重试。', 'ツールの設定を確認して再試行してください。'],
  'Choose an editable layer or mask.': ['请选择可编辑的图层或蒙版。', '編集できるレイヤーまたはマスクを選択してください。'],
  'The photo could not be drawn.': ['无法绘制照片。', '写真を描画できません。'],
  'The edit could not be applied.': ['无法应用此次编辑。', '編集を適用できませんでした。'],
  'Try again. If the problem persists, check the log for details.': ['操作失败，请重试。如果问题持续，请查看日志。', '再試行してください。問題が続く場合はログをご確認ください。'],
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
