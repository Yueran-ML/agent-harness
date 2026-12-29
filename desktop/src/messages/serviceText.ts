import type { Messages } from './en';
import { zhCN } from './zh-CN';
import { ja } from './ja';

export function serviceLanguage(words: Messages) {
  return words === zhCN ? 'zh' : words === ja ? 'ja' : 'en';
}

export const ZH_COMMAND_SUMMARIES: Readonly<Record<string, string>> = {
  'Show the model, or name another.': '查看当前模型，或选择其他模型。',
  'Show how hard the model thinks, or choose a level.': '查看或设置模型的思考深度。',
  'Restore files only: /rewind N files, /rewind back to undo.': '只恢复文件。使用 /rewind N files 恢复，/rewind back 撤销。',
  'List the commands.': '列出所有可用命令。',
  'Sum up the older part of the conversation to make room: /compact [WHAT TO KEEP].': '压缩较早的对话以腾出上下文空间：/compact [要保留的重点]。',
  'Say what the conversation is made of, and how much room is left.': '查看当前对话的上下文构成与剩余空间。',
  'Write the conversation into a page of HTML, or of Markdown: /export [md].': '将当前对话导出为 HTML 或 Markdown 文件：/export [md]。',
  'Go on in a copy of this session, and leave the session as it is.': '基于当前任务创建副本继续对话，保留原任务不变。',
  'List the MCP servers: how each is connected, and how many tools it has.': '列出已配置的 MCP 服务、连接状态与工具数量。',
  'Show what the session may do, or change it to a preset.': '查看当前任务权限，或切换权限预设。',
  'Go into plan mode, where nothing is changed, or out of it.': '进入或退出计划模式（仅制定计划，不修改文件或运行命令）。',
  'Go back to before a turn: /rewind [N [files|conversation]], /rewind back.': '回退到指定轮次之前：/rewind [N [files|conversation]] 或 /rewind back。',
  'List the sessions of this directory.': '列出当前项目目录下的历史任务。',
  'List the skills, and what cannot be used as one.': '列出所有可用 Skill 及加载异常项。',
  'Hand a skill to the agent: /skill NAME [TASK].': '指定 Agent 使用某个 Skill：/skill NAME [TASK]。',
  'Show the list of things to do that the agent keeps.': '查看 Agent 当前维护的待办事项列表。',
  'List the tools of the agent, and how their calls went.': '列出 Agent 可用的工具及调用统计。',
  'Say whether the last turn did what was asked: /verdict right|wrong [NOTE].': '标记上一轮回复是否符合预期：/verdict right|wrong [备注]。',
  'List the workflows of this directory, show one, or control it.': '列出、查看或控制当前目录下的工作流。',
};

export const JA_COMMAND_SUMMARIES: Readonly<Record<string, string>> = {
  'Show the model, or name another.': '現在のモデルを表示、または別のモデルを選択します。',
  'Show how hard the model thinks, or choose a level.': 'モデルの思考レベルを表示、または変更します。',
  'Restore files only: /rewind N files, /rewind back to undo.': 'ファイルのみ復元します。復元は /rewind N files、取り消しは /rewind back です。',
  'List the commands.': '利用可能なコマンドを一覧表示します。',
  'Sum up the older part of the conversation to make room: /compact [WHAT TO KEEP].': '古い対話を要約してコンテキストの空きを作ります：/compact [残したい内容]。',
  'Say what the conversation is made of, and how much room is left.': '現在のコンテキストの内訳と残り容量を表示します。',
  'Write the conversation into a page of HTML, or of Markdown: /export [md].': '現在の対話を HTML または Markdown に書き出します：/export [md]。',
  'Go on in a copy of this session, and leave the session as it is.': '現在のセッションを複製して対話を続け、元のセッションはそのまま残します。',
  'List the MCP servers: how each is connected, and how many tools it has.': 'MCP サーバーの一覧、接続状態、ツール数を表示します。',
  'Show what the session may do, or change it to a preset.': '現在のセッション権限を表示するか、プリセットを切り替えます。',
  'Go into plan mode, where nothing is changed, or out of it.': '計画モード（変更や実行を行わず計画のみ作成）を切り替えます。',
  'Go back to before a turn: /rewind [N [files|conversation]], /rewind back.': '指定したターンの前の状態に戻します：/rewind [N [files|conversation]]、/rewind back。',
  'List the sessions of this directory.': 'このディレクトリの過去のセッションを一覧表示します。',
  'List the skills, and what cannot be used as one.': '利用可能なスキルと読み込めなかった項目を一覧表示します。',
  'Hand a skill to the agent: /skill NAME [TASK].': '指定したスキルをエージェントに渡します：/skill NAME [TASK]。',
  'Show the list of things to do that the agent keeps.': 'エージェントが管理している TODO リストを表示します。',
  'List the tools of the agent, and how their calls went.': 'エージェントが使えるツールと呼び出し結果の集計を表示します。',
  'Say whether the last turn did what was asked: /verdict right|wrong [NOTE].': '直前のターンの結果が期待どおりだったか記録します：/verdict right|wrong [メモ]。',
  'List the workflows of this directory, show one, or control it.': 'このディレクトリのワークフローを一覧・表示・操作します。',
};

export const ZH_BUILTIN_WORKFLOWS: Readonly<Record<string, string>> = {
  'A task with many good answers, where the best one is worth several tries: a design, a hard fix, a text. Args: {"task": what to do, "attempts": how many tries (optional, 3), "criteria": what a good answer has (optional, a list)}.':
    '适用于有多种可行方案的设计、疑难修复或写作任务，并行尝试多个方向后由评审组打分并融合最优方案。参数：{"task": 任务描述, "attempts": 尝试数（可选，默认 3）, "criteria": 评分标准列表（可选）}。',
  'Move many places from one interface to another. Args: {"old": the old interface, "new": the new one, "how": how to change a use (optional), "most": how many places in one run (optional, 40)}.':
    '在独立 Worktree 中批量将旧接口迁移到新接口并逐处校验。参数：{"old": 旧接口, "new": 新接口, "how": 替换说明（可选）, "most": 单次最多处理处数（可选，默认 40）}。',
  'Answer a question that needs sources: documents, issue trackers, code, recent changes. Args: {"question": what to find out, "angles": where to look (optional, a list)}.':
    '从多个角度并行检索资料、精读来源并汇总带引用的回答。参数：{"question": 调研问题, "angles": 检索维度列表（可选）}。',
  'Review the changes of a branch or of a range of commits. Args: {"base": the ref to compare with, "dimensions": what to look for (optional, a list), "votes": skeptics for each finding (optional, 3)}.':
    '按维度并行审查分支或提交范围的变更，仅保留多数质疑 Agent 未能推翻的问题。参数：{"base": 对比基准引用, "dimensions": 审查维度列表（可选）, "votes": 每条发现的复核人数（可选，默认 3）}。',
};

export const JA_BUILTIN_WORKFLOWS: Readonly<Record<string, string>> = {
  'A task with many good answers, where the best one is worth several tries: a design, a hard fix, a text. Args: {"task": what to do, "attempts": how many tries (optional, 3), "criteria": what a good answer has (optional, a list)}.':
    '設計、難解な修正、文章作成など複数の解が考えられるタスクで、複数案を並列に試して評価・統合し最良案を導きます。引数：{"task": タスク内容, "attempts": 試行回数（任意、既定 3）, "criteria": 評価基準のリスト（任意）}。',
  'Move many places from one interface to another. Args: {"old": the old interface, "new": the new one, "how": how to change a use (optional), "most": how many places in one run (optional, 40)}.':
    '独立したワークツリーで旧インターフェースから新インターフェースへ一括移行し、箇所ごとに検証します。引数：{"old": 旧インターフェース, "new": 新インターフェース, "how": 書き換え方針（任意）, "most": 1 回の最大処理箇所数（任意、既定 40）}。',
  'Answer a question that needs sources: documents, issue trackers, code, recent changes. Args: {"question": what to find out, "angles": where to look (optional, a list)}.':
    'ドキュメント、Issue、コード、最近の変更など複数の観点から並列に調査し、出典付きで回答をまとめます。引数：{"question": 調べたい内容, "angles": 調査観点のリスト（任意）}。',
  'Review the changes of a branch or of a range of commits. Args: {"base": the ref to compare with, "dimensions": what to look for (optional, a list), "votes": skeptics for each finding (optional, 3)}.':
    'ブランチやコミット範囲の変更を観点別に並列レビューし、複数の検証エージェントが妥当と認めた指摘のみを残します。引数：{"base": 比較元の参照, "dimensions": レビュー観点のリスト（任意）, "votes": 各指摘の検証人数（任意、既定 3）}。',
};

export function localizeApprovalReason(reason: string, language: ReturnType<typeof serviceLanguage>): string {
  const isZh = language === 'zh';
  const isJa = language === 'ja';
  if (!isZh && !isJa) return reason;
  if (reason === 'No rule allows this command, and nothing holds it here.') {
    return isZh
      ? '没有放行该命令的权限规则，且当前未启用命令隔离。'
      : 'このコマンドを許可するルールがなく、サンドボックスによる隔離も有効になっていません。';
  }
  if (reason === 'No rule allows calls of this tool.') {
    return isZh ? '没有放行该工具调用的权限规则。' : 'このツールの呼び出しを許可するルールがありません。';
  }
  if (reason === 'No rule can allow this command: it is not of the plain shape that can be taken apart with certainty.') {
    return isZh
      ? '该命令包含复杂语法结构，无法被权限规则自动拆解核验。'
      : 'コマンドの構文が複雑なため、ルールで安全に分解・検証できません。';
  }
  if (reason === 'A workflow starts agents that may read and change files and spend money.') {
    return isZh
      ? '工作流会启动多个 Agent，可能读写文件并产生调用费用。'
      : 'ワークフローは複数のエージェントを起動し、ファイルの読み書きや API 費用が発生する場合があります。';
  }
  if (reason === 'A hook wants somebody asked about this call.') {
    return isZh ? '自定义 Hook 要求在执行此调用前先征得确认。' : 'フックにより、この呼び出しの前に確認が求められています。';
  }
  const ruleMatch = /^The rule (.+) wants somebody to be asked first\.$/.exec(reason);
  if (ruleMatch) {
    return isZh
      ? `权限规则 ${ruleMatch[1]} 要求在执行前先征得确认。`
      : `ルール ${ruleMatch[1]} により、実行前の確認が求められています。`;
  }
  return reason;
}
