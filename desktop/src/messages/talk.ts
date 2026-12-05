/**
 * The words of the tools around a conversation: what can be done with a task in the list of tasks,
 * with what waits to be read, with what a person said, and with a project of earlier days. What
 * names something (a label, which ends without a full stop) is under `label.talk` of the
 * catalogues, and what is a sentence (which ends with one) under `hint.talk`.
 */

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
    field: '等待中的消息',
  },
  said: {
    editFrom: '从这里编辑',
  },
  recent: {
    forget: (name: string) => `从最近的项目中移除 ${name}`,
  },
  price: {
    partly: '部分模型未计价',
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
    forget: (name: string) => `${name} を最近のプロジェクトから削除`,
  },
  price: {
    partly: '一部のモデルは価格不明',
  },
};

export const talkHintsEn = {
  tasks: {
    deleteForever: 'Deleting it cannot be undone.',
    refused: 'The task was not changed.',
  },
  queue: {
    sendNow: 'Columbina reads it at once, and the step at work is cut short.',
  },
  said: {
    edited: 'What you said is in the field. Sent, it is a new message, and what came after it stays in the task.',
  },
  price: {
    /** The models whose requests are left out of what the task cost, with commas between them. */
    unpriced: (models: string) => `Columbina knows no price for ${models}, so what their requests cost is not counted.`,
  },
};

export const talkHintsZh: typeof talkHintsEn = {
  tasks: {
    deleteForever: '删除后无法恢复。',
    refused: '任务没有改动。',
  },
  queue: {
    sendNow: 'Columbina 会立即读到它，正在进行的这一步会被打断。',
  },
  said: {
    edited: '你说过的话已放进输入框。发送后它是一条新消息，之后的对话仍留在任务里。',
  },
  price: {
    unpriced: (models: string) => `Columbina 不知道 ${models} 的价格，它们的请求费用没有计入。`,
  },
};

export const talkHintsJa: typeof talkHintsEn = {
  tasks: {
    deleteForever: '削除すると元に戻せません。',
    refused: 'タスクは変更されませんでした。',
  },
  queue: {
    sendNow: 'Columbina がすぐに読みます。作業中のステップは中断されます。',
  },
  said: {
    edited: '以前の発言を入力欄に入れました。送信すると新しいメッセージになり、その後の会話はタスクに残ります。',
  },
  price: {
    unpriced: (models: string) => `Columbina は ${models} の価格を知らないため、そのリクエストの費用は含まれていません。`,
  },
};
