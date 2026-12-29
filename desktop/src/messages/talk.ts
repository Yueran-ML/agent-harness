/**
 * The words of the tools around a conversation: what can be done with a task in the list of tasks,
 * with what waits to be read, with what a person said, and with a project of earlier days. What
 * names something (a label, which ends without a full stop) is under `label.talk` of the
 * catalogues, and what is a sentence (which ends with one) under `hint.talk`.
 */

import { afterWord, beforeWord, between } from './spacing';

export const talkLabelsEn = {
  /** The list of tasks. */
  tasks: {
    menu: 'Actions of the task',
    rename: 'Rename',
    name: 'Name of the task',
    pin: 'Pin',
    unpin: 'Unpin',
    pinned: 'Pinned',
    archive: 'Archive',
    unarchive: 'Unarchive',
    archived: 'Archived',
    delete: 'Delete',
    deleteTitle: 'Delete the task',
    showArchived: 'Show archived tasks',
    hideArchived: 'Hide archived tasks',
  },
  /** What waits to be read, above the field. */
  queue: {
    withdraw: 'Withdraw',
    edit: 'Edit',
    sendNow: 'Send now',
    field: 'The waiting message',
  },
  /** What the user said, in the conversation. */
  said: {
    editFrom: 'Edit from here',
  },
  /** A project of earlier days, on the first page. */
  recent: {
    forget: (name: string) => `Remove ${name} from recent projects`,
  },
  /** What the task cost, in the status line. */
  price: {
    partly: 'Some models are not priced',
  },
};

export const talkLabelsZh: typeof talkLabelsEn = {
  tasks: {
    menu: '任务操作',
    rename: '重命名',
    name: '任务名称',
    pin: '置顶',
    unpin: '取消置顶',
    pinned: '已置顶',
    archive: '归档',
    unarchive: '取消归档',
    archived: '已归档',
    delete: '删除',
    deleteTitle: '删除任务',
    showArchived: '显示已归档的任务',
    hideArchived: '隐藏已归档的任务',
  },
  queue: {
    withdraw: '撤回',
    edit: '编辑',
    sendNow: '立即发送',
    field: '待发送消息',
  },
  said: {
    editFrom: '从此处重新编辑',
  },
  recent: {
    forget: (name: string) => `从最近项目中移除${afterWord(name)}`,
  },
  price: {
    partly: '部分模型无定价信息',
  },
};

export const talkLabelsJa: typeof talkLabelsEn = {
  tasks: {
    menu: 'タスクの操作',
    rename: '名前を変更',
    name: 'タスクの名前',
    pin: 'ピン留め',
    unpin: 'ピン留めを外す',
    pinned: 'ピン留め済み',
    archive: 'アーカイブ',
    unarchive: 'アーカイブから戻す',
    archived: 'アーカイブ済み',
    delete: '削除',
    deleteTitle: 'タスクを削除',
    showArchived: 'アーカイブしたタスクを表示',
    hideArchived: 'アーカイブしたタスクを隠す',
  },
  queue: {
    withdraw: '取り消す',
    edit: '編集',
    sendNow: '今すぐ送信',
    field: '待機中のメッセージ',
  },
  said: {
    editFrom: 'ここから編集',
  },
  recent: {
    forget: (name: string) => `${beforeWord(name)}を最近のプロジェクトから削除`,
  },
  price: {
    partly: '一部のモデルは価格不明',
  },
};

export const talkHintsEn = {
  tasks: {
    deleteForever: 'You cannot undo deletion. Attachments, long tool outputs, exported pages and file checkpoints may remain on disk.',
    refused: 'The task was not changed.',
  },
  queue: {
    sendNow: 'Clavilux reads it at once, and the step at work is cut short.',
  },
  said: {
    edited: 'What you said is in the field. Sent, it is a new message, and what came after it stays in the task.',
  },
  price: {
    /** The models whose requests are left out of what the task cost, with commas between them. */
    unpriced: (models: string) => `Clavilux knows no price for ${models}, so what their requests cost is not counted.`,
  },
};

export const talkHintsZh: typeof talkHintsEn = {
  tasks: {
    deleteForever: '删除后无法恢复。附件、工具的长输出、导出页面和文件检查点仍可能保留在磁盘上。',
    refused: '未能更改该任务。',
  },
  queue: {
    sendNow: '立即发送给 Clavilux，并中断当前正在执行的步骤。',
  },
  said: {
    edited: '原消息已填入输入框。发送后将作为新消息追加，原消息及其后的对话仍会保留。',
  },
  price: {
    unpriced: (models: string) => `暂无${between(models)}的定价信息，其请求费用未计入总额。`,
  },
};

export const talkHintsJa: typeof talkHintsEn = {
  tasks: {
    deleteForever: '削除すると元に戻せません。添付ファイル、長い出力、書き出したページ、チェックポイントはディスク上に残る場合があります。',
    refused: 'タスクは変更されませんでした。',
  },
  queue: {
    sendNow: 'Clavilux がすぐに読みます。作業中のステップは中断されます。',
  },
  said: {
    edited: '以前の発言を入力欄に入れました。送信すると新しいメッセージになり、その後の会話はタスクに残ります。',
  },
  price: {
    unpriced: (models: string) => `Clavilux は ${models} の価格を知らないため、そのリクエストの費用は含まれていません。`,
  },
};
