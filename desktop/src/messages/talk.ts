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
};

export const talkHintsEn = {
  tasks: {
    deleteForever: 'Deleting it cannot be undone.',
    refused: 'The task was not changed.',
  },
};

export const talkHintsZh: typeof talkHintsEn = {
  tasks: {
    deleteForever: '删除后无法恢复。',
    refused: '任务没有改动。',
  },
};

export const talkHintsJa: typeof talkHintsEn = {
  tasks: {
    deleteForever: '削除すると元に戻せません。',
    refused: 'タスクは変更されませんでした。',
  },
};
