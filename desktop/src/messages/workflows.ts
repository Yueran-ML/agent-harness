/** Workflow labels and sentences, keyed by their English. */
const entries = {
  "Workflows": ["工作流", "ワークフロー"],
  "Workflow": ["工作流", "ワークフロー"],
  "Run a workflow": ["运行工作流", "ワークフローを実行"],
  "Starting": ["正在开始", "開始中"],
  "Running": ["运行中", "実行中"],
  "Paused": ["已暂停", "一時停止中"],
  "Held": ["已挂起", "保留中"],
  "Stopping": ["正在停止", "停止中"],
  "Completed": ["已完成", "完了"],
  "Completed with failures": ["已完成，有失败", "完了（失敗あり）"],
  "Failed": ["失败", "失敗"],
  "Stopped": ["已停止", "停止済み"],
  "Interrupted": ["已中断", "中断"],
  "Queued": ["排队中", "待機中"],
  "Waiting for you": ["等你回答", "あなたの回答待ち"],
  "Done": ["完成", "完了"],
  "Skipped": ["已跳过", "スキップ済み"],
  "Taken from an earlier run": ["沿用之前的结果", "前回の結果を使用"],
  "Stop": ["停止", "停止"],
  "Pause": ["暂停", "一時停止"],
  "Continue": ["继续", "続行"],
  "Resume": ["续跑", "再開"],
  "Skip": ["跳过", "スキップ"],
  "Open": ["打开", "開く"],
  "Show the script": ["查看脚本", "スクリプトを表示"],
  "Hide the script": ["收起脚本", "スクリプトを隠す"],
  "Show the whole log": ["查看完整日志", "ログをすべて表示"],
  "Allow for this run": ["本次运行都允许", "この実行ではすべて許可"],
  "Stop them and close": ["停止它们并关闭", "停止して閉じる"],
  "Stop them and continue": ["停止它们并继续", "停止して続行"],
  "Keep Columbina open": ["不关闭 Columbina", "Columbina を開いたままにする"],
  "New spend cap": ["新的花费上限", "新しい費用の上限"],
  "Continue with this cap": ["按这个上限继续", "この上限で続行"],
  "Phases": ["阶段", "フェーズ"],
  "Agents": ["各个 Agent", "エージェント"],
  "Log": ["日志", "ログ"],
  "Script": ["脚本", "スクリプト"],
  "Cost": ["花费", "費用"],
  "Chain cost": ["历次续跑总花费", "再開を含む総費用"],
  "Task cost": ["任务总花费", "タスクの総費用"],
  "Task spend cap": ["任务花费上限", "タスクの費用上限"],
  "Token ceiling": ["Token 用量上限", "トークン上限"],
  "Chain tokens": ["历次续跑 Token 用量", "再開を含むトークン数"],
  "Task tokens": ["任务 Token 用量", "タスクのトークン数"],
  "Resets at": ["重置时间", "リセット時刻"],
  "Spend cap": ["花费上限", "費用の上限"],
  "Budget": ["预算", "予算"],
  "Output tokens": ["输出 token", "出力トークン"],
  "Started": ["开始于", "開始"],
  "Took": ["用时", "所要時間"],
  "Model": ["模型", "モデル"],
  "Steps": ["步数", "ステップ数"],
  "Calls": ["调用次数", "呼び出し回数"],
  "Worktree": ["Worktree 目录", "ワークツリー"],
  "Kept worktrees": ["保留的 Worktree", "残したワークツリー"],
  "Result": ["结果", "結果"],
  "Why": ["原因", "理由"],
  "Not priced": ["没有价格", "価格不明"],
  "All": ["全部", "すべて"],
  "Only running": ["只看运行中", "実行中のみ"],
  "Only failed": ["只看失败", "失敗のみ"],
  "Only waiting for you": ["只看等你回答", "回答待ちのみ"],
  "Result of a workflow": ["工作流的结果", "ワークフローの結果"],
  "A workflow runs in this task": ["这个任务里有工作流在运行", "このタスクでワークフローが実行中"],
  "A workflow has finished": ["工作流做完了", "ワークフローが終わりました"],
  "A workflow has stopped": ["工作流停下了", "ワークフローが止まりました"],
  "A workflow waits for you": ["工作流在等你", "ワークフローがあなたを待っています"],
  "A workflow agent needs your consent": ["工作流的 Agent 需要你同意", "ワークフローのエージェントがあなたの同意を求めています"],
  "Usage limit": ["用量上限", "利用上限"],
  "Spend cap reached": ["花费到达上限", "費用が上限に到達"],
  "Too many requests": ["请求过多", "リクエストが多すぎます"],
  "Resumed in another run": ["已在另一次运行中续跑", "別の実行で再開済み"],
  "Resumes an earlier run": ["续跑之前的一次运行", "以前の実行の再開"],
  "In another window": ["在另一个窗口", "別のウィンドウ"],
  "Ultracode": ["Ultracode 模式", "Ultracode モード"],
  // The composer and the tray.
  "Ultracode for this task": ["本任务使用 Ultracode", "このタスクで Ultracode を使用"],
  "Budget of this task": ["本任务的预算", "このタスクの予算"],
  "Keep running in the tray": ["在托盘里继续运行", "トレイで実行を続ける"],
  "No workflow has run in this project yet.": ["这个项目里还没有运行过工作流。", "このプロジェクトではまだワークフローを実行していません。"],
  "Choose a run on the left to see its agents.": ["在左边选一次运行，查看它的 Agent。", "左側で実行を選ぶと、そのエージェントが表示されます。"],
  "The run is paused: no agent begins, and the agents at work stop before their next step.": ["运行已暂停：不再开始新的 Agent，正在工作的 Agent 会在下一步之前停下。", "実行は一時停止中です。新しいエージェントは始まらず、作業中のエージェントは次のステップの前に止まります。"],
  "The model service says that its usage limit is reached. The run goes on when the limit is reset, or when you continue it.": ["模型服务说用量已达上限。上限重置后，或者你点继续时，运行会接着进行。", "モデルサービスの利用上限に達しました。上限がリセットされるか、続行を選ぶと、実行が再開されます。"],
  "The account at the model service has no credit left. Add credit, then continue the run.": ["模型服务的账户没有余额了。充值后再继续运行。", "モデルサービスのアカウントに残高がありません。チャージしてから実行を続行してください。"],
  "The model service keeps refusing requests as too many. The run goes on when you continue it.": ["模型服务一直以请求太多为由拒绝。你点继续后，运行会接着进行。", "モデルサービスが、リクエストが多すぎるとして断り続けています。続行を選ぶと実行が再開されます。"],
  "The run has spent its cap. Continue it with a higher cap, or stop it.": ["运行已花到上限。提高上限后继续，或者停止它。", "実行が費用の上限に達しました。上限を上げて続行するか、停止してください。"],
  "Stopping the run stops its agents. What they finished is kept, and the run can be resumed later.": ["停止运行会让它的 Agent 停下。已完成的结果会保留，之后可以续跑。", "実行を止めると、そのエージェントも止まります。終わった結果は残り、あとで再開できます。"],
  "Workflows are running. Closing Columbina stops them, and they can be resumed later in the view of workflows.": ["有工作流正在运行。关闭 Columbina 会让它们停下，之后可以在工作流视图里续跑。", "ワークフローが実行中です。Columbina を閉じるとそれらは止まりますが、あとでワークフローの画面から再開できます。"],
  "This run is held by another window of Columbina.": ["这次运行由另一个 Columbina 窗口管着。", "この実行は別の Columbina のウィンドウが管理しています。"],
  "Switching projects stops the running workflows. Their results are kept, and they can be resumed later.": ["切换项目会停止正在运行的工作流。结果会保留，之后可以续跑。", "プロジェクトを切り替えると、実行中のワークフローは停止します。結果は残り、あとで再開できます。"],
  "Opening chat stops the running workflows. Their results are kept, and they can be resumed later.": ["打开聊天会停止正在运行的工作流。结果会保留，之后可以续跑。", "チャットを開くと、実行中のワークフローは停止します。結果は残り、あとで再開できます。"],
  "Allowing it for this run allows the same call for every agent of the run.": ["选“本次运行都允许”后，这次运行的所有 Agent 再做同样的调用时不再询问。", "「この実行ではすべて許可」を選ぶと、この実行のすべてのエージェントが同じ呼び出しをするときは確認しません。"],
  "Columbina wants to run a workflow, in which many agents work on this task at once.": ["Columbina 想运行一个工作流，让很多 Agent 同时做这个任务。", "Columbina はワークフローを実行しようとしています。多くのエージェントがこのタスクに同時に取り組みます。"],
  "Ultracode: the most thinking, and a workflow for every task that is more than a question. The slowest and the dearest, and only for this run.": ["Ultracode：最深思考，除了简单问题，每个任务都交给工作流。最慢、花费最多，只对这次运行有效。", "Ultracode：最も深く考え、質問以外のすべてのタスクをワークフローで進めます。最も遅く、費用も最もかかります。この実行の間だけ有効です。"],
  "Ultracode: a workflow for every task that is more than a question. The service is not asked to think harder. Only for this run.": ["Ultracode：除了简单问题，每个任务都交给工作流，不要求服务想得更深。只对这次运行有效。", "Ultracode：質問以外のすべてのタスクをワークフローで進めます。サービスにより深く考えるよう求めることはしません。この実行の間だけ有効です。"],
  "The run can be resumed: what was done is taken from its record, and the rest runs again.": ["可以续跑：已完成的部分取自记录，其余的重新运行。", "再開できます。終わった部分は記録から取り出し、残りをもう一度実行します。"],
  "Some prices are unknown; the token ceiling applies, but dollar cost cannot be bounded.": ["有些模型的价格未知；会限制 Token 用量，但无法保证金额上限。", "一部の価格は不明です。トークン上限は適用されますが、金額の上限は保証できません。"],
  "Escape stops the turn of the conversation, and not a workflow: stop a workflow here.": ["Esc 只停止对话的这一轮，不停止工作流。要停工作流请在这里停。", "Esc キーで止まるのは会話のターンだけで、ワークフローは止まりません。ワークフローはここで止めてください。"],
  "Nothing is shown for this agent yet.": ["这个 Agent 还没有可显示的内容。", "このエージェントにはまだ表示するものがありません。"],
} as const;

export type WorkflowsText = keyof typeof entries;
export type WorkflowsSentence = Extract<WorkflowsText, `${string}.`>;
export type WorkflowsLabel = Exclude<WorkflowsText, WorkflowsSentence>;
type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string =>
  language === 'en' ? key : value[language === 'zh' ? 0 : 1];
const labels = (language: Language): Record<WorkflowsLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !key.endsWith('.'))
    .map(([key, value]) => [key, said(key, value, language)])) as Record<WorkflowsLabel, string>;
const hints = (language: Language): Record<WorkflowsSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => key.endsWith('.'))
    .map(([key, value]) => [key, said(key, value, language)])) as Record<WorkflowsSentence, string>;

export const workflowsLabelsEn = labels('en');
export const workflowsLabelsZh = labels('zh');
export const workflowsLabelsJa = labels('ja');
export const workflowsHintsEn = hints('en');
export const workflowsHintsZh = hints('zh');
export const workflowsHintsJa = hints('ja');
