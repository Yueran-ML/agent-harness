/**
 * The words of the render cache and of the room of the caches of a project, in English, Chinese
 * and Japanese: each is said by its English, as the catalogue of markers is
 * (`messages/markers.ts`). They are labels: none ends with a full stop. The names of Fusion and
 * of the units (GB) are not translated.
 */
const entries = {
  'Render cache completed': ['渲染缓存已生成', 'レンダーキャッシュを生成しました'],
  'Frames not cached': ['未能缓存的帧数', 'キャッシュできなかったフレーム数'],
  'Render Cache': ['渲染缓存', 'レンダーキャッシュ'],
  'Render cache mode': ['渲染缓存模式', 'レンダーキャッシュのモード'],
  'Off': ['关闭', 'オフ'],
  'Smart': ['智能', 'スマート'],
  'User': ['用户', 'ユーザー'],
  'Render cache format': ['渲染缓存格式', 'レンダーキャッシュのフォーマット'],
  'Lossless (half float)': ['无损（半浮点）', 'ロスレス（半精度浮動小数点）'],
  'Lossy 10-bit (playback only)': ['有损 10 位（仅用于播放）', '非可逆 10 ビット（再生専用）'],
  'Automatically cache transitions in User mode': ['在用户模式下自动缓存转场', 'ユーザーモードでトランジションを自動キャッシュ'],
  'Automatically cache composites in User mode': ['在用户模式下自动缓存合成', 'ユーザーモードで合成を自動キャッシュ'],
  'Automatically cache Fusion effects in User mode': ['在用户模式下自动缓存 Fusion 效果', 'ユーザーモードで Fusion エフェクトを自動キャッシュ'],
  // What is of this computer, not of the project.
  'This computer': ['本机', 'このコンピューター'],
  'Pause background caching': ['暂停后台缓存', 'バックグラウンドキャッシュを一時停止'],
  'Background work starts 5 seconds after you stop and stops when you are away 3 minutes': [
    '后台任务在你停手 5 秒后开始，离开 3 分钟后停止',
    'バックグラウンド処理は操作を止めて 5 秒後に始まり、3 分間離れると止まります',
  ],
  'Background caching is allowed now': ['现在可以后台缓存', '現在バックグラウンドキャッシュできます'],
  // Why it is not, as `app.presence` names it.
  'Paused': ['已暂停', '一時停止中'],
  'No word from the studio window': ['未收到工作室窗口的消息', 'スタジオのウィンドウから通知がありません'],
  'Background caching is on hold because the studio window is in the background': ['工作室不在前台', 'スタジオが前面にありません'],
  'Background caching is on hold after 3 minutes of inactivity': ['你已离开', '席を外しています'],
  'Background caching is on hold while you use the app': ['你正在操作', '操作中'],
  // The room.
  'Cache size limit for this project': ['本项目的空间上限', 'このプロジェクトの容量上限'],
  'Always keep free on disk': ['磁盘至少保留', 'ディスクの空き容量の下限'],
  'Cached frames': ['缓存帧', 'キャッシュフレーム'],
  'Proxies': ['代理文件', 'プロキシ'],
  'Thumbnails': ['缩略图', 'サムネイル'],
  'Waveforms': ['波形', '波形'],
  'Other files': ['其他文件', 'その他のファイル'],
  'Used toward the limit': ['计入上限', '上限に算入'],
  'Free disk space': ['磁盘可用空间', 'ディスクの空き容量'],
  'Not known': ['未知', '不明'],
  'The cache is full': ['缓存已满', 'キャッシュがいっぱいです'],
  'Delete render cache': ['删除渲染缓存', 'レンダーキャッシュを削除'],
  'Delete unused render cache': ['删除未使用的渲染缓存', '未使用のレンダーキャッシュを削除'],
  'Delete unused proxies': ['删除未使用的代理文件', '未使用のプロキシを削除'],
  'Delete thumbnails and waveforms': ['删除缩略图和波形', 'サムネイルと波形を削除'],
  'Refresh': ['刷新', '再読み込み'],
  // The switch of the Deliver page.
  'Use render cached images': ['使用渲染缓存的图像', 'レンダーキャッシュの画像を使用'],
  // The Playback menu of the timeline, and the right-click menu of a clip.
  'Playback': ['播放', '再生'],
  'Render Cache: Off': ['渲染缓存：关闭', 'レンダーキャッシュ：オフ'],
  'Render Cache: Smart': ['渲染缓存：智能', 'レンダーキャッシュ：スマート'],
  'Render Cache: User': ['渲染缓存：用户', 'レンダーキャッシュ：ユーザー'],
  'Render Cache Fusion Output: Auto': ['渲染缓存 Fusion 输出：自动', 'レンダーキャッシュ Fusion 出力：自動'],
  'Render Cache Fusion Output: On': ['渲染缓存 Fusion 输出：开', 'レンダーキャッシュ Fusion 出力：オン'],
  'Render Cache Fusion Output: Off': ['渲染缓存 Fusion 输出：关', 'レンダーキャッシュ Fusion 出力：オフ'],
  'Render Cache Color Output': ['渲染缓存调色输出', 'レンダーキャッシュのカラー出力'],
  'Render Cache for Selected Clips': ['为所选片段生成渲染缓存', '選択したクリップのレンダーキャッシュを生成'],
  'Render Cache Between In and Out': ['为入点到出点之间生成渲染缓存', 'インからアウトまでのレンダーキャッシュを生成'],
  // The sequence: the frames as the timeline shows them once every layer is on them (Resolve's Sequence caching, p. 203).
  'Render Sequence Cache Between In and Out': ['为入点到出点之间生成序列渲染缓存', 'インからアウトまでのシーケンスのレンダーキャッシュを生成'],
  'Render Sequence Cache for the Whole Timeline': ['为整条时间线生成序列渲染缓存', 'タイムライン全体のシーケンスのレンダーキャッシュを生成'],
  // The bands under the ruler, and a render of the cache asked for.
  'Render cache of the clips': ['片段的渲染缓存', 'クリップのレンダーキャッシュ'],
  'Render cache after every layer': ['所有轨道合成后的渲染缓存', 'すべてのレイヤーの後のレンダーキャッシュ'],
  'Cached': ['已缓存', 'キャッシュ済み'],
  'Not cached yet': ['尚未缓存', 'まだキャッシュされていません'],
  'Rendering cache': ['正在生成渲染缓存', 'レンダーキャッシュを生成中'],
  'Waiting for the studio to come to the front': ['等待工作室回到前台', 'スタジオが前面に戻るのを待機中'],
  'Render cache could not be rendered': ['渲染缓存未能生成', 'レンダーキャッシュを生成できませんでした'],
  'Stop rendering cache': ['停止生成渲染缓存', 'レンダーキャッシュの生成を停止'],
} as const;

export type CacheText = keyof typeof entries;
const catalogue = (language: 'en' | 'zh' | 'ja'): Record<CacheText, string> => Object.fromEntries(Object.entries(entries).map(([key, value]) => [key,
  language === 'en' ? key : value[language === 'zh' ? 0 : 1]])) as Record<CacheText, string>;
export const cacheEn = catalogue('en');
export const cacheZh = catalogue('zh');
export const cacheJa = catalogue('ja');
