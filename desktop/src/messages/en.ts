/**
 * What the interface says, in English.
 *
 * The type of this catalogue is the contract: every other language has the
 * same keys, and the compiler checks that.
 *
 * How the words are written:
 *
 * - Nothing here is a value of the protocol, a code or the name of an event.
 *   Those are for a view of the details.
 * - `what` says what happened. `why` says the reason where one is known,
 *   and is left out where none is.
 * - For a call of a tool, `what` is a few words for the row of the call and
 *   has no full stop. Everywhere else it is a sentence.
 * - Short, calm and concrete, without exclamation marks.
 * - A sentence that takes a number is a function.
 */
import { fairlightEn } from './fairlight';
import { deliverEn } from './deliver';
import { markersEn } from './markers';
import { cacheEn } from './cache';
import { multicamClipEn } from './multicamClip';
import { exchangeEn } from './exchange';
import { poolEn } from './pool';
import { multicamEn } from './multicam';
import { vividHintsEn, vividLabelsEn } from './vivid';
import { lensHintsEn, lensLabelsEn } from './lens';
import { workflowsHintsEn, workflowsLabelsEn } from './workflows';
import { talkHintsEn, talkLabelsEn } from './talk';
import { photoToolsHintsEn, photoToolsLabelsEn } from './photoTools';
import { photoLayersHintsEn, photoLayersLabelsEn } from './photoLayers';
import { photoAiHintsEn, photoAiLabelsEn } from './photoAi';
import { photoBeautyHintsEn, photoBeautyLabelsEn } from './photoBeauty';
import { photoEffectsHintsEn, photoEffectsLabelsEn } from './photoEffects';
import { photoJobsHintsEn, photoJobsLabelsEn } from './photoJobs';
import { videoAiHintsEn, videoAiLabelsEn } from './videoAi';
import { aiShellHintsEn, aiShellLabelsEn } from './aiShell';
import { transcriptHintsEn, transcriptLabelsEn } from './transcript';
import { subtitlesHintsEn, subtitlesLabelsEn } from './subtitles';
import { scenesHintsEn, scenesLabelsEn } from './scenes';
import { peopleHintsEn, peopleLabelsEn } from './people';
import { editAiHintsEn, editAiLabelsEn } from './editAi';
import { pictureAiHintsEn, pictureAiLabelsEn } from './pictureAi';
import { magicMaskHintsEn, magicMaskLabelsEn } from './magicMask';
import { colorAiHintsEn, colorAiLabelsEn } from './colorAi';
import { soundAiHintsEn, soundAiLabelsEn } from './soundAi';
import { fusionAiHintsEn, fusionAiLabelsEn } from './fusionAi';
import { panAiHintsEn, panAiLabelsEn } from './panAi';
import { voiceHintsEn, voiceLabelsEn } from './voice';
import { creditsHintsEn, creditsLabelsEn } from './credits';
import { splitDuration } from './duration';

function duration(seconds: number): string {
  const time = splitDuration(seconds);
  if (time.hours > 0) return time.minutes > 0 ? `${time.hours} h ${time.minutes} min` : `${time.hours} h`;
  if (time.minutes > 0) return time.seconds > 0 ? `${time.minutes} min ${time.seconds} s` : `${time.minutes} min`;
  return `${time.seconds} s`;
}

// A turn that reached a limit stops between two steps, whichever limit it was.
const afterLimit = 'It stopped before its next step. Tell it to go on if it should.';

type Weekday = 'mon' | 'tue' | 'wed' | 'thu' | 'fri' | 'sat' | 'sun';
// The days of the week, for a task that runs on one of them.
const weekdays: Record<Weekday, string> = { mon: 'Monday', tue: 'Tuesday', wed: 'Wednesday', thu: 'Thursday', fri: 'Friday', sat: 'Saturday', sun: 'Sunday' };

// A click with a key held, given the key as the system writes it: Alt+click, or ⌥-click on a Mac, which joins the sign of a
// key to the click with a hyphen, as it writes ⌘-click.
const clickWith = (key: string): string => `${key}${/^[A-Za-z]/.test(key) ? '+' : '-'}click`;

const SCHEDULE_ENDS: Readonly<Record<string, string>> = {
  completed: 'completed',
  running: 'running',
  aborted: 'stopped',
  blocked: 'blocked',
  error: 'failed',
  'max-tokens': 'reached output limit',
  interrupted: 'interrupted',
  forked: 'forked',
};

function scheduleEnd(end: string): string {
  return Object.hasOwn(SCHEDULE_ENDS, end) ? SCHEDULE_ENDS[end] : end;
}

export const en = {
  /** A length of time, as short as a line of status needs it. */
  duration,

  /** How a call of a tool stands or ended. */
  tool: {
    running: { what: 'Running' },
    waitingForApproval: { what: 'Waiting for you to allow it' },
    done: { what: 'Done' },
    /** Said beside the outcome of a call that the user was asked about and allowed. */
    allowedByYou: 'You allowed this',
    exited: (code: number) => ({ what: `Exit code ${code}` }),
    timedOut: {
      call: { what: 'Timed out', why: 'It exceeded the time limit and was stopped.' },
      command: (seconds: number) => ({
        what: 'Timed out',
        why: `The command was stopped after ${duration(seconds)}.`,
      }),
      search: { what: 'Timed out', why: 'The search took too long, and was stopped.' },
    },
    declined: { what: 'You did not allow this' },
    refused: {
      rule: { what: 'Refused by a rule', why: 'A rule of the permissions is against it.' },
      hook: { what: 'Stopped by a hook', why: 'A hook did not let this call through.' },
      policy: {
        what: 'Not allowed',
        why: 'This would have needed your consent, and this task is set to ask nobody.',
      },
      nobody: { what: 'Not allowed', why: 'This would have needed consent, and nobody could be asked.' },
      approval: { what: 'Not allowed', why: 'This would have needed consent, and it was not given.' },
      readOnly: { what: 'Not written', why: 'This task may only read files, so nothing was written.' },
      protected: { what: 'Not written', why: 'It lies in a folder that is kept from changes, such as .git.' },
      outside: {
        what: 'Outside the project',
        why: 'With the permissions of this task, only files in the project folder are read or written.',
      },
      notWritable: { what: 'Not written', why: 'Nothing in this task allows writing files.' },
      rulesUnreadable: {
        what: 'Not run',
        why: 'The permission rules of this project cannot be read. Nothing is run until they are put right.',
      },
      rulesNotRead: { what: 'Not run', why: 'The permission rules had not been read yet.' },
    },
    stopped: {
      turnStopped: { what: 'Stopped', why: 'It was stopped while it ran, and may have taken effect in part.' },
      programEnded: {
        what: 'Cut short',
        why: 'The program ended while this ran. Whether it took effect is not known.',
      },
    },
    notRun: {
      turnStopped: { what: 'Not run', why: 'The turn was stopped before this began.' },
      programEnded: { what: 'Not run', why: 'The program ended before this began.' },
      questionWithdrawn: {
        what: 'Not run',
        why: 'You were asked about it, and the question was withdrawn before it was answered.',
      },
    },
    unknownTool: { what: 'No such tool', why: 'The model asked for a tool that is not there.' },
    wrongArguments: { what: 'Arguments do not fit', why: 'The model gave this tool arguments that it cannot take.' },
    failed: {
      error: { what: 'Failed' },
      checkFailed: {
        what: 'Could not be checked',
        why: 'A check failed. A call that cannot be checked is not run, '
          + 'and a result that cannot be checked is not passed on.',
      },
      sandboxUnavailable: {
        what: 'Not run',
        why: 'The command sandbox is unavailable, so no commands can run.',
      },
      commandTooLong: { what: 'Command too long', why: 'The command is longer than the shell takes.' },
      projectMoved: {
        what: 'Project folder moved',
        why: 'The project folder points to a different location than when this task began. Start the task again.',
      },
      notFound: { what: 'Not found', why: 'There is no such file or folder.' },
      notAFile: { what: 'Not a file', why: 'The path points to a folder or something other than a file.' },
      notADirectory: { what: 'Not a folder', why: 'A folder was needed, and the path leads to a file.' },
      notText: { what: 'Not a text file' },
      tooLarge: { what: 'File too large', why: 'The file is larger than an edit takes.' },
      notRead: {
        what: 'Not read first',
        why: 'The file is there already and was not read first, so it was not written over.',
      },
      changedSinceRead: {
        what: 'Changed since it was read',
        why: 'The file changed after it was read, so it was not written over.',
      },
      noMatch: { what: 'Text not found', why: 'The text to replace does not occur in the file.' },
      ambiguous: {
        what: 'Text found more than once',
        why: 'The text to replace occurs several times, so it is not clear which one is meant.',
      },
      noChange: { what: 'Nothing to change', why: 'The new text is the same as the old.' },
      invalidPath: { what: 'Path not usable', why: 'The path is written in a way that is not used here.' },
      invalidPattern: {
        what: 'Pattern not usable',
        why: 'The pattern of the search cannot be used as it is written.',
      },
      moved: {
        what: 'Moved meanwhile',
        why: 'The file was not where it had been a moment before, so nothing was done.',
      },
      searchFailed: { what: 'Search failed' },
    },
    withheld: { what: 'Result withheld', why: 'It ran, and a hook kept its result from the model.' },
    noResult: { what: 'No result', why: 'The turn ended before a result was written down.' },
  },

  /** Why a request to the model failed. */
  model: {
    noKey: { what: 'No API key is set up for the model service.' },
    keyRefused: {
      what: 'The model service did not accept the API key.',
      why: 'The key may be mistyped or no longer valid, or it may not be allowed to use this model.',
    },
    keyProblem: {
      what: 'The model service cannot be used with the API key as it is.',
      why: 'No key is set up, or the service did not accept it.',
    },
    /** What is said of a key, where the window knows which service the request went to. */
    named: {
      noKey: (service: string) => ({ what: `No API key is set up for ${service}.` }),
      keyRefused: (service: string) => ({
        what: `${service} did not accept the API key.`,
        why: 'The key may be mistyped or no longer valid, or it may not be allowed to use this model.',
      }),
      keyProblem: (service: string) => ({
        what: `${service} cannot be used with the API key as it is.`,
        why: 'No key is set up, or the service did not accept it.',
      }),
    },
    quota: { what: 'The account at the model service has no credit left.' },
    usageLimit: { what: 'The model service has reached its usage limit.', why: 'It takes requests again once the limit is reset.' },
    rateLimit: {
      what: 'The model service is busy.',
      why: 'It is being sent more requests than it takes at the moment.',
    },
    contextTooLong: { what: 'The conversation has grown too long for the model.' },
    contentFilter: { what: 'The model service withheld the reply.', why: 'Its content filter stopped the reply.' },
    requestRefused: { what: 'The service refused this request.' },
    invalidRequest: {
      what: 'The model service did not take the request.',
      why: 'The name of the model or the address of the service may be wrong.',
    },
    thinkingRefused: {
      what: 'The model service refused what the model thought earlier in this conversation.',
      why: 'The beginning of the conversation changed after the model thought, and the service takes '
        + 'its thinking only with the beginning that it was made with. Begin a new conversation to go on.',
    },
    server: { what: 'The model service ran into an error.', why: 'The fault is on its side.' },
    timeout: { what: 'The model service took too long to answer.' },
    unreachable: {
      what: 'The model service could not be reached.',
      why: 'Check the network, service address and any system or environment proxy settings.',
    },
    cutOff: { what: 'The connection broke off while the model was writing.' },
    malformed: { what: 'The model service sent a reply that could not be read.' },
    empty: { what: 'The model sent back an empty reply.' },
    internal: { what: 'Something went wrong in Clavilux while the reply came in.' },
    unknown: { what: 'The request to the model failed.' },
  },

  /** How a turn ended. */
  turn: {
    /** The line for a turn that came to its end: how long it took, and in how many steps. */
    took: (seconds: number, steps: number) =>
      `Took ${duration(seconds)}, ${steps} ${steps === 1 ? 'step' : 'steps'}`,
    stopped: {
      you: { what: 'You stopped this turn.' },
      parent: { what: 'The agent that handed over this task stopped it.' },
      hook: { what: 'A hook stopped this turn.' },
      budget: { what: 'This turn was stopped at a limit that is set for it.' },
      closing: { what: 'This turn was stopped when its task was closed.' },
      unknown: { what: 'This turn was stopped.' },
    },
    limit: {
      // The limit is null where the log says which limit it was and not how much.
      steps: (limit: number | null) => ({
        what: limit === null
          ? 'This turn reached its limit of steps.'
          : `This turn reached its limit of ${limit} ${limit === 1 ? 'step' : 'steps'}.`,
        why: afterLimit,
      }),
      tokens: { what: 'This turn reached its limit of tokens.', why: afterLimit },
      time: { what: 'This turn reached its limit of time.', why: afterLimit },
    },
    inputStopped: { what: 'A hook stopped what you said.', why: 'It was not sent to the model.' },
    blocked: { what: 'This turn was not allowed to go on.' },
    crashed: { what: 'Something went wrong in Clavilux, and the turn could not go on.' },
    outputLimit: {
      what: 'A reply was cut off.',
      why: 'The reply reached the maximum output length.',
    },
    interrupted: { what: 'This turn was cut short when the program ended.' },
    forked: { what: 'This turn was cut short where the task was copied.' },
    unknown: { what: 'This turn has ended.' },
  },

  /** What is waited for. */
  wait: {
    /** `retry` counts the attempts that follow the first: 1 for the second request. */
    retry: (seconds: number, retry: number) => (seconds > 0
      ? `Trying again in ${duration(seconds)} (retry ${retry}).`
      : `Trying again now (retry ${retry}).`),
    /** The same, told afterwards. */
    retried: (seconds: number, retry: number) => (seconds > 0
      ? `Tried again after ${duration(seconds)} (retry ${retry}).`
      : `Tried again at once (retry ${retry}).`),
    /** Of a request that was to be tried again, and never was. */
    gaveUp: 'It was stopped before it tried again.',
  },

  /** What else a conversation tells of. */
  notice: {
    compactionFailed: { what: 'The earlier part of the conversation could not be summed up.' },
    compactionInterrupted: {
      what: 'Summing up the earlier part of the conversation was cut short when the program ended.',
    },
  },

  /** What a task may do, in a sentence. */
  permissions: {
    readOnlyAsks: 'Can read the files of this project, and asks before it runs a command.',
    readOnlyStrict: 'Can read the files of this project, and runs only commands that a rule allows.',
    writeAsks: 'Can change the files of this project, and asks before it runs a command.',
    writeStrict: 'Can change the files of this project, and runs only commands that a rule allows.',
    fullAccess: 'Can read and change files anywhere on this computer, and runs commands without asking.',
    unknown: 'What this task may do is not known.',
    // A chat has no tool for either, whatever its preset says.
    chat: 'Changes no file and runs no command.',
  },

  /** How well this computer holds a command to what the task may do. */
  confinement: {
    none: 'Commands are not confined on this computer. A command that runs can do whatever you can do.',
    partial: 'Commands are confined only in part here. A command may reach further than these permissions allow.',
    full: 'Commands are confined to what these permissions allow.',
  },

  /** What can be done next. Each is the face of a button. */
  actions: {
    retry: 'Try again',
    openModelSettings: 'Open model settings',
    openPermissions: 'Open permissions',
    compact: 'Sum up earlier messages',
  },

  /** What the interface says to the agent in the place of the user, when a button asks for it. */
  prompt: {
    goOn: 'Go on from where the turn broke off.',
  },

  /**
   * The faces of controls, headings, and other short lines that are no
   * sentences. None ends with a full stop.
   */
  label: {
    workflows: workflowsLabelsEn,
    talk: talkLabelsEn,
    /**
     * The tools of a task beside its conversation: what it cost, planning, export, what the user
     * says of a turn, going back, tasks at set times, worktrees and the groups of the assistant in QQ.
     */
    work: {
      spent: (amount: string) => `~${amount}`,
      /** Whether the agent of a project may use the tools of video and photo, in the settings and in the head of the conversation beside the studio. */
      videoTools: { title: 'Video tools', allow: 'Let the agent use the video tools' },
      plan: 'Plan',
      planning: 'Plan mode',
      exportTask: 'Export',
      right: 'It did what was asked',
      wrong: 'It did not do what was asked',
      rewind: 'Put the files back',
      rewindYes: 'Put them back',
      keep: 'Cancel',
      schedules: {
        title: 'Scheduled tasks',
        name: 'Name',
        folder: 'Folder',
        chooseFolder: 'Choose',
        prompt: 'What the agent is asked',
        every: 'How often',
        kinds: { minutes: 'Every few minutes', hour: 'Every hour', day: 'Every day', week: 'Every week' },
        minutes: 'Minutes, 5 at least',
        at: 'At',
        minute: 'Minute',
        days: weekdays,
        weekday: 'Day',
        missed: 'A time that was missed while Clavilux was closed',
        missedKinds: { run: 'Runs once when it opens', skip: 'Is skipped' },
        add: 'Add the task',
        remove: 'Remove',
        on: 'Enabled',
        edit: 'Edit',
        save: 'Save the task',
        runNow: 'Run now',
        openRun: 'Open the task it ran',
        when: {
          minutes: (count: number) => `every ${count} minutes`,
          hour: (minute: string) => `every hour at minute ${minute}`,
          day: (time: string) => `every day at ${time}`,
          week: (day: Weekday, time: string) => `every ${weekdays[day]} at ${time}`,
        },
        last: (when: string, end: string) => `Last run ${when}: ${scheduleEnd(end)}`,
      },
      worktrees: {
        title: 'Worktrees',
        new: 'Task in a worktree',
        name: 'Name of the task',
        merge: 'Merge',
        remove: 'Remove',
      },
      groups: {
        title: 'Groups',
        unnamed: 'No name',
        name: 'Name of the group',
        save: 'Save',
        memory: (used: number, most: number) => `Memory: ${used} of ${most} characters`,
        show: 'Show the memory',
        hide: 'Hide the memory',
        forget: 'Forget the memory',
      },
    },

    newTask: 'New task',
    searchTasks: 'Search tasks',
    tasks: 'Tasks',
    openProject: 'Open a project',
    /** Asks the service again how much money its account has left. */
    balanceAgain: 'Check the balance',
    // A conversation that belongs to no project, as it is named, and the way into it.
    chat: 'Chat',
    justChat: 'Just chat',
    settings: 'Settings',
    /** The list of the parts of the settings, at their side or above them in a narrow sheet. */
    settingsSections: 'Sections of the settings',
    hideTasks: 'Hide the list of tasks',
    showTasks: 'Show the list of tasks',
    changes: 'Changes',
    details: 'Details',
    close: 'Close',
    cancel: 'Cancel',
    done: 'Done',
    apply: 'Apply',
    copy: 'Copy',
    copied: 'Copied',
    send: 'Send',
    stop: 'Stop',
    stopping: 'Stopping',
    commands: 'Commands',
    restart: 'Start it again',
    latest: 'Latest',
    replay: 'Replay',
    showLog: 'Show the log',
    openLicences: 'Open the licenses',
    lastWords: 'Last service log messages',
    recentProjects: 'Recent projects',
    notices: 'Notices',
    tellMe: 'Tell me when Clavilux waits for me or has finished',
    /** Whether the application starts with the system. */
    startup: 'Startup',
    loginItem: 'Start Clavilux in the tray when I sign in to Windows',
    loginItemMac: 'Start Clavilux in the menu bar when I log in to this Mac',

    /** The window in which a service is chosen and its key is given. */
    key: {
      title: 'Model service',
      service: 'Service',
      ownService: 'Custom service',
      name: 'Name',
      address: 'Address',
      model: 'Model',
      contextWindow: 'Context window',
      tokens: 'tokens',
      apiKey: 'API key',
      store: 'Save',
      storing: 'Storing',
      check: 'Check',
      checking: 'Checking',
      getKey: 'Get a key',
      forget: 'Delete the stored key',
      forgetConfirm: 'Delete it',
      keep: 'Cancel',
      setUp: 'Set up a service or a key',
      inUse: 'In use',
      from: {
        environment: 'From environment variable',
        stored: 'Key stored',
        storedElsewhere: 'Key for another address',
        none: 'No key',
        notNeeded: 'No key needed',
      },
    },

    /** The models of the service in use, as the field and the settings offer them. */
    models: {
      /** The name of the button that shows the model in use, for whoever cannot see it. */
      button: (model: string) => `Model: ${model}`,
      filter: 'Filter, or write the name of a model',
      again: 'List the models again',
      /** A model that was written into the filter, and that the service does not list. */
      use: (model: string) => `Use ${model}`,
      tryAgain: 'Try again',
      settings: 'Model settings',
      /** The services that are set up, at the head of the list of models. */
      services: 'Services',
      /** The name of the service in use among them, for whoever cannot see its mark. */
      inUse: (service: string) => `${service}, in use`,
    },

    /** How hard the model thinks, as the field and the settings offer it. */
    effort: {
      title: 'How hard the model thinks',
      /** What the button that shows the level in use says. */
      button: (level: string) => `Thinking: ${level}`,
      names: { default: 'Default', off: 'Off', low: 'Low', high: 'High', max: 'Max', ultra: 'Ultra' },
    },

    /** The files that go with a message. */
    attachments: {
      attach: 'Attach files',
      list: 'Files that go with the message',
      remove: (name: string) => `Remove ${name}`,
      /** The line before the list of the files, at the end of the message. */
      heading: 'Attached files:',
    },

    /** Signing in to GitHub, and who is signed in. */
    github: {
      signIn: 'Sign in with GitHub',
      enterCode: 'Enter this code on GitHub',
      copyCode: 'Copy the code',
      openGitHub: 'Open GitHub',
      /** How long the code holds yet, as a clock shows it. */
      left: (clock: string) => `${clock} left`,
      newCode: 'Ask for a new code',
      tryAgain: 'Try again',
      checkAgain: 'Check again',
      repositories: 'Repositories that Clavilux may reach',
      chooseRepositories: 'Choose repositories',
      manageRepositories: 'Manage repositories',
      signOut: 'Sign out',
      stay: 'Stay signed in',
      revoke: 'Revoke access on GitHub',
    },

    /** The platforms on which an assistant answers. */
    platforms: { feishu: 'Feishu', lark: 'Lark', wecom: 'WeCom', qq: 'QQ' },

    /** The assistant in Feishu: in the settings, and in the window that takes its app. */
    feishu: {
      title: 'Assistant in Feishu',
      setUp: 'Set up an app',
      change: 'Change the app',
      start: 'Start the assistant',
      starting: 'Starting',
      stop: 'Stop',
      stopping: 'Stopping',
      forget: 'Delete the app',
      forgetConfirm: 'Delete it',
      keep: 'Cancel',
      console: 'Open the developer console',
      log: 'Show the log',
      /** Whether the agent of the assistant may change the files of its folder. */
      writable: 'Let the assistant change the files in its folder',
      folder: 'Open its folder',
      checkAgain: 'Check again',
      copyCode: 'Copy the code',
      pair: (platform: string) => `Send the bot this code in ${platform}`,
      platform: 'Platform',
      choose: (platform: string) => `Choose ${platform}`,
      appId: 'App ID',
      appSecret: 'App Secret',
      store: 'Verify and save',
      storing: 'Checking',
      steps: 'In the developer console',
      next: 'Next steps',
    },

    /** The assistant in WeCom: in the settings, and in the window that takes its bot. */
    wecom: {
      title: 'Assistant in WeCom',
      setUp: 'Set up a bot',
      change: 'Change the bot',
      start: 'Start the assistant',
      starting: 'Starting',
      stop: 'Stop',
      stopping: 'Stopping',
      forget: 'Delete the bot',
      forgetConfirm: 'Delete it',
      keep: 'Cancel',
      console: 'Open the admin console',
      log: 'Show the log',
      /** Whether the agent of the assistant may change the files of its folder. */
      writable: 'Let the assistant change the files in its folder',
      folder: 'Open its folder',
      checkAgain: 'Check again',
      copyCode: 'Copy the code',
      pair: (platform: string) => `Send the bot this code in a direct message in ${platform}`,
      botId: 'Bot ID',
      secret: 'Secret',
      store: 'Verify and save',
      storing: 'Checking',
      steps: 'In the admin console',
      next: 'Next steps',
    },

    /** The assistant in QQ: in the settings, and in the window that takes its bot. */
    qq: {
      title: 'Assistant in QQ',
      setUp: 'Set up a bot',
      change: 'Change the bot',
      start: 'Start the assistant',
      starting: 'Starting',
      stop: 'Stop',
      stopping: 'Stopping',
      forget: 'Delete the bot',
      forgetConfirm: 'Delete it',
      keep: 'Cancel',
      console: 'Open the open platform',
      log: 'Show the log',
      folder: 'Open its folder',
      checkAgain: 'Check again',
      copyCode: 'Copy the code',
      pair: (platform: string) => `Send the bot this code in a direct message in ${platform}`,
      appId: 'AppID',
      secret: 'AppSecret',
      store: 'Verify and save',
      storing: 'Checking',
      steps: 'On the open platform',
      next: 'Next steps',
    },

    /** The model of an assistant and how hard it thinks, in its part of the settings. */
    assistantThinking: {
      model: 'Model',
      effort: 'Thinking',
      followModel: 'The model that Clavilux uses',
      keep: 'Keep',
      levels: {
        follow: 'Same as default', default: 'Service default', off: 'Off', low: 'Low', high: 'High', max: 'Max',
      },
    },

    /** The first steps on the first page. */
    start: {
      title: 'Getting started',
      model: 'Model service',
      optional: 'Optional',
      project: 'Project',
      connect: 'Connect',
      change: 'Change',
      skip: 'Skip',
      hide: 'Hide the first steps',
      show: 'Show the first steps',
    },

    /** What the system shows of this application while its window is in the background. */
    notice: {
      consent: 'Clavilux needs your consent',
      finished: 'Clavilux has finished',
      stopped: 'The task stopped',
    },
    mute: 'Turn the sound off',
    unmute: 'Turn the sound on',
    soundOn: 'Sound on',
    soundOff: 'Sound off',

    /** The opening that plays when the application starts. */
    opening: {
      name: 'Opening',
      loading: 'Loading the opening',
      play: 'Play the opening',
      again: 'Play it again',
      skip: 'Skip',
      anyKey: 'Any key or a click skips',
      begin: 'Press any key to begin',
    },

    /** The music that plays behind the work. */
    music: {
      none: 'No music chosen',
      choose: 'Choose a file',
      change: 'Choose another file',
      play: 'Play',
      useKept: 'Use the music of the application folder',
      remove: 'Remove',
      stands: {
        loading: 'Loading',
        none: 'No music chosen',
        unavailable: 'Cannot be played',
        blocked: 'Waits for you to press play',
        muted: 'Muted',
        playing: 'Playing',
      },
    },
    otherProject: 'Open another project',
    skipToInput: 'Go to the input field',
    confirmLeave: 'Stop the turn that is under way?',
    stay: 'Stay here',
    stopAndLeave: 'Stop it and leave',
    unsavedSettings: { title: 'Save the changes to the settings?', keepEditing: 'Keep editing', discard: 'Discard them', save: 'Save them' },

    /** How long ago a task was last worked on. */
    ago: {
      now: 'just now',
      minutes: (count: number) => `${count} min ago`,
      hours: (count: number) => `${count} h ago`,
      days: (count: number) => `${count} d ago`,
    },

    /** Where the agent stands, in a word. */
    status: {
      ready: 'At rest',
      working: 'At work',
      stopping: 'Stopping',
      stopped: 'Stopped',
      offline: 'Not connected',
      starting: 'Starting',
      opening: 'Opening',
    },
    context: (percent: number) => `Context ${percent}%`,
    contextWindow: 'Context',
    usage: 'Token usage',
    usageIn: 'Input',
    usageOut: 'Output',
    usageCached: 'Cached',
    stats: {
      turns: (count: number) => (count === 1 ? '1 turn' : `${count} turns`),
      steps: (count: number) => (count === 1 ? '1 step' : `${count} steps`),
      speed: (rate: string) => `${rate} tok/s`,
      tokens: (count: string) => `${count} tokens`,
      cached: (percent: string) => `${percent}% cached`,
    },
    trace: {
      view: { conversation: 'Conversation', trace: 'Trace', workflows: 'Workflows' },
      views: 'View of the task',
      kinds: { input: 'Input', thinking: 'Thinking', reply: 'Answer', tool: 'Call', notice: 'Notice' },
      overview: 'The steps of the task',
      filters: 'What the trace shows',
      onlyWrong: 'Only what went wrong',
      search: 'Search the trace',
      clear: 'Clear the search',
      found: (at: number, count: number) => `${at} of ${count}`,
      noneFound: 'Nothing found',
      turn: (number: number) => `Turn ${number}`,
      ends: {
        completed: 'done', aborted: 'stopped', blocked: 'blocked', error: 'failed', 'max-tokens': 'at the length limit',
        interrupted: 'cut short', forked: 'forked', running: 'under way', other: 'ended',
      },
      states: { refused: 'refused', cut: 'cut short', waiting: 'waiting for approval', running: 'running' },
      onlyCalls: (count: number) => (count === 1 ? 'Calls a tool' : `Calls ${count} tools`),
      nothingWritten: 'Wrote nothing',
      tokens: (read: string, written: string) => `${read} in · ${written} out`,
      cut: 'cut short',
      copy: 'Copy',
      copied: 'Copied',
      arguments: 'Arguments',
      result: 'Result',
      error: 'Error',
    },
    tools: 'Tools',
    taskId: 'Task',

    /** What a tool does, in a word that fits before what it does it to. */
    verb: {
      read: 'Read',
      write: 'Write',
      edit: 'Edit',
      list: 'List',
      search: 'Search',
      run: 'Run',
      todo: 'Keep a list',
      skill: 'Use a skill',
      subagent: 'Hand over',
      githubRepos: 'List the repositories on GitHub',
      githubRead: 'Read on GitHub',
      githubChecks: 'See the checks of',
      githubClone: 'Clone',
      githubPush: 'Push',
      githubPullRequest: 'Open a pull request',
      githubComment: 'Comment on',
      other: (tool: string) => `Call ${tool}`,
    },
    /** What the name beside a task that was handed over is. */
    subagentKind: 'Kind of subagent',
    input: 'What it was given',
    output: 'What came back',
    noOutput: 'Nothing came back',
    showAllLines: (lines: number) => `Show all ${lines} lines`,
    before: 'Before',
    after: 'After',
    thought: 'Thought',
    thinking: 'Thinking',
    writing: 'Writing',
    preparing: 'Preparing a call',
    saidOnTheWay: 'Added on the way',
    steeredAway: 'Turned to what you said',
    waiting: 'Waiting',
    summary: 'Earlier messages, summed up',

    placeholderIdle: 'Give Clavilux something to do',
    placeholderChat: 'Say something to Clavilux',
    placeholderRunning: 'Add something for its next step',
    placeholderNoProject: 'Open a project first',
    placeholderStarting: 'Clavilux is starting',
    placeholderOpening: 'The task is being opened',
    placeholderStopped: 'This task has stopped',

    consentTitle: 'Your consent is needed',
    allowOnce: 'Allow this once',
    allowAlways: 'Allow, and do not ask again',
    reject: 'Do not allow',
    stopTurn: 'Stop the turn',
    whyItAsks: 'Why it asks',

    emptyTitle: 'What shall we work on?',
    emptyNoProjectTitle: 'Open a project to begin',
    recentTasks: 'Recent tasks',
    skills: 'Skills',
    /** Over the text of a skill that the user handed to the agent. */
    skillGiven: (name: string | null) => (name ? `Skill: ${name}` : 'A skill'),
    /** Beside a skill that a person cannot hand over. */
    skillOfTheAgent: 'Clavilux loads it itself',

    appearance: 'Appearance',
    theme: 'Theme',
    themeNames: { moonveil: 'Moonveil', moonwhite: 'Moonwhite' },
    /** The themes of the user's own, and the editor in which one is made. */
    themeEditor: {
      newTheme: 'New theme',
      importTheme: 'Import…',
      openFolder: 'Open the themes folder',
      edit: 'Edit',
      duplicate: 'Duplicate',
      exportTheme: 'Export…',
      remove: 'Delete',
      moveToTrash: 'Move to Recycle Bin',
      /** On a Mac, whose Trash is the Recycle Bin of Windows: the words are the same in English, and not in every language. */
      moveToTrashMac: 'Move to Trash',
      title: 'Custom theme',
      name: 'Name',
      base: 'Based on',
      groups: { surfaces: 'Surfaces', text: 'Text and lines', accent: 'Accent', states: 'Status', buttons: 'Primary button', scrim: 'Backdrop' },
      tokens: {
        'ink-0': 'Window', 'ink-1': 'Side panels', 'ink-2': 'Sheets and cards', 'ink-3': 'Raised and hovered', 'ink-4': 'Pressed',
        'moon-0': 'Text', 'moon-1': 'Secondary text', 'moon-2': 'Quiet text', 'moon-3': 'Marks', line: 'Lines', 'line-strong': 'Strong lines',
        accent: 'Accent', 'accent-strong': 'Strong accent', 'accent-ink': 'Text on the accent', 'accent-wash': 'Accent wash', focus: 'Focus ring',
        ok: 'Success', 'ok-wash': 'Success wash', warn: 'Warning', 'warn-wash': 'Warning wash', bad: 'Error', 'bad-wash': 'Error wash',
        button: 'Primary button', 'button-ink': 'Primary button text', 'button-hover': 'Primary button hover', scrim: 'Scrim',
      },
      picker: 'color',
      hex: 'hex',
      auto: 'Auto',
      backToAuto: 'Back to auto',
      backToBase: 'Back to the base',
      save: 'Save',
      contrast: 'Contrast',
      contrastMark: 'Some text stands out too little',
      unusable: 'Cannot be used',
      copyOf: (name: string) => `${name} copy`,
    },
    language: 'Language',
    languageSystem: 'System default',
    reasoningLanguage: 'Language of reasoning',
    reasoningLanguages: { ja: 'Japanese', interface: 'Match interface', zh: 'Chinese', en: 'English', none: 'Not set' },
    typeSize: 'Font size',
    typeSizes: { small: 'Small', standard: 'Standard', large: 'Large' },
    model: 'Model',
    permissions: 'Permissions',
    account: 'GitHub account',
    presets: {
      readOnly: 'Read only',
      workspaceWrite: 'Change files of the project',
      fullAccess: 'Full access',
    },
    openingAndMusic: 'Opening and music',
    playOpening: 'Play the opening when the application starts',
    playOpeningNow: 'Play the opening now',
    about: 'About',

    /** Newer versions of the application. */
    updates: {
      title: 'Updates',
      /** The button in the bar of the window, short, and what it does, in full. */
      told: (version: string) => `Update ${version}`,
      toldInFull: (version: string) => `Clavilux ${version} is out. Open the page to download it`,
      open: 'Open the download page',
      skip: 'Skip this version',
      checking: 'Look for a newer version at start and once a day',
      now: 'Check now',
    },

    pet: {
      title: 'Desktop pet',
      show: 'Show a pet that follows the task',
      choose: 'Pet',
      openFolder: 'Open the folder for your own pets',
      builtin: { moon: 'Little Moon', cat: 'Little Cat', star: 'Little Star' },
      mine: 'yours',
    },
    /** The terms of the DirectX Shader Compiler that the engine brings on Windows, asked at the first start and in the settings. */
    dxc: {
      title: 'DirectX Shader Compiler',
      accept: 'Accept',
      decline: 'Decline',
      use: 'Accept the terms and let the engine use the DirectX Shader Compiler',
      terms: 'Terms',
    },

    /** The application as a whole: the credits and licences of what it is made with, their labels here and their sentences among the hints. */
    app: { credits: creditsLabelsEn },

    /** The studio: a workspace for editing the media of the project. */
    studio: {
      fairlightPage: fairlightEn,
      // Markers, the timecode that a timeline starts at and the name of a clip.
      markers: markersEn,
      // The render cache and the room of the caches of a project.
      cache: { ...cacheEn, 'Pause background caching': 'Pause Background Caching' },
      // A multicam clip on the timeline: its badge, its angles, and the items of its right-click menu.
      multicamClip: multicamClipEn,
      deliver: { ...deliverEn, 'Render queue': 'Render Queue' },
      // The panel of HDR Vivid of the Deliver page: its labels here, and its sentences among the hints.
      vivid: vividLabelsEn,
      // The lens corrections of the Photo tab of the Photo page: their labels here, and their sentences among the hints.
      lens: lensLabelsEn,
      // The tools, the layers, the AI, the beauty, the effects and the jobs of the Photo page: their labels here, and their
      // sentences among the hints.
      photoTools: photoToolsLabelsEn,
      photoLayers: photoLayersLabelsEn,
      photoAi: photoAiLabelsEn,
      photoBeauty: photoBeautyLabelsEn,
      photoEffects: photoEffectsLabelsEn,
      photoJobs: photoJobsLabelsEn,
      // The AI features of video: the jobs and the menus of AI Tools, and the words of each feature's windows, palettes and sections;
      // their labels here, and their sentences among the hints.
      videoAi: videoAiLabelsEn,
      aiShell: aiShellLabelsEn,
      transcript: transcriptLabelsEn,
      subtitles: subtitlesLabelsEn,
      scenes: scenesLabelsEn,
      people: peopleLabelsEn,
      editAi: editAiLabelsEn,
      pictureAi: pictureAiLabelsEn,
      magicMask: magicMaskLabelsEn,
      colorAi: colorAiLabelsEn,
      soundAi: soundAiLabelsEn,
      fusionAi: fusionAiLabelsEn,
      panAi: panAiLabelsEn,
      // The voice of Breeze TTS 2: its section of the AI models panel and the Voiceover dialog of the Fairlight page.
      voice: voiceLabelsEn,
      // The exchange of a timeline with other editors: its dialogs, and the kinds of what is not carried.
      exchange: exchangeEn,
      // The search, the filters and the columns of the media pool.
      mediaPool: poolEn,
      // Making a multicam clip of media of the pool.
      multicam: multicamEn,
      timeline: {
        select: 'Selection mode', trim: 'Trim edit mode', blade: 'Blade edit mode', snap: 'Snapping', linked: 'Linked selection', target: 'Target track',
        title: 'Timeline', position: 'Timeline position',
        zoomIn: 'Zoom in', zoomOut: 'Zoom out', fit: 'Fit timeline', follow: 'Follow playhead',
        lock: 'Lock', unlock: 'Unlock', mute: 'Mute', unmute: 'Unmute', hide: 'Hide track', show: 'Show track', height: 'Track height',
        color: 'Solid color', wavePending: 'Preparing waveform…', waveFailed: 'Waveform unavailable',
        dissolve: 'Dissolve', dip_black: 'Dip to black', dip_white: 'Dip to white', crossfade: 'Crossfade', smooth_cut: 'Smooth Cut',
        addVideoTrack: 'Add video track', addAudioTrack: 'Add audio track', removeTrack: 'Delete track', removeTrackContents: 'Delete this track and all its contents?',
        addTrack: 'Add track', addSubtitleTrack: 'Add subtitle track', addCue: 'Add subtitle', trackMenu: 'Track menu', language: 'Language', noLanguage: 'Unspecified',
        hideSubtitles: 'Hide in the viewer', showSubtitles: 'Show in the viewer, in place of the subtitle track shown', newCue: 'Subtitle',
        /** What a track says of its clips or subtitles where they are drawn too small to be told apart: how many, and how many of them are chosen. */
        items: (count: number, chosen: number) => (chosen > 0 ? `${count} items, ${chosen} selected` : count === 1 ? '1 item' : `${count} items`),
      },
      media: {
        bins: 'Bins', master: 'Master', newBin: 'New bin', name: 'Name', rename: 'Rename', remove: 'Remove from pool', removeBin: 'Remove empty bin',
        list: 'List view', thumbnails: 'Thumbnail view', details: 'Media details', path: 'Path', videoCodec: 'Video codec', audioCodec: 'Audio codec',
        dimensions: 'Dimensions', duration: 'Duration', frameRate: 'Frame rate', depth: 'Bit depth', sampleRate: 'Sample rate', channels: 'Channels',
        markIn: 'In', markOut: 'Out', noProxy: 'No proxy', selected: (count: number) => `${count} selected`,
        /** The right-click menu of media (Reference Manual 20, pp. 221–222, 230, 245). */
        menu: 'Media menu', inputColorSpace: 'Input Color Space', inputGamma: 'Input Gamma', acesInput: 'ACES Input Transform',
        projectDefault: 'Project Default', bypass: 'Bypass', dataLevels: 'Data Levels', levels: { auto: 'Auto', video: 'Video', full: 'Full' },
        /** The clip's own switch of the project's inverse DRT (p. 233), in DaVinci Resolve's words. */
        inverseDrt: 'Inverse DRT for SDR to HDR Conversion',
        /** Reads the files of the selected media again, for what an older import did not read (the turn of a photo). */
        refresh: 'Refresh Media Info',
        removeTimeline: 'Delete timeline', confirmTimeline: 'Delete this timeline and all its tracks?', insertNested: 'Insert at playhead', overwriteNested: 'Overwrite at playhead', appendNested: 'Append to timeline', importBusy: 'Importing media…', relink: 'Relink media…', relinkFolder: 'Relink missing media in folder…', relinked: 'Media relinked', relinkFailed: 'Choose the same original file, even if renamed or moved', relinkBusy: 'Looking for original media…',
        offlineFile: 'Original file unavailable',
        refreshed: (count: number) => (count === 0 ? 'Media info is up to date' : count === 1 ? 'Updated the info of 1 media item' : `Updated the info of ${count} media items`),
        unreadable: (count: number) => count === 1 ? 'Could not read 1 media item' : `Could not read ${count} media items`,
        refreshFailed: (names: string) => `Could not read: ${names}`,
        /** Asks for the proxies of the selected media that have moving pictures and no proxy, in DaVinci Resolve's words (p. 208). */
        makeProxy: 'Generate Proxy Media',
      },
      /** Its way in, beside the tasks, and its name. */
      open: 'Studio',
      close: 'Close the studio',
      pages: 'Pages of the studio',
      page: { media: 'Media', cut: 'Cut', edit: 'Edit', fusion: 'Fusion', color: 'Color', photo: 'Photo', fairlight: 'Fairlight', deliver: 'Deliver' },
      /** The two viewers of the Edit page, as DaVinci Resolve names them. */
      monitor: {
        source: 'Source', timeline: 'Timeline', sourceTitle: 'Source viewer', timelineTitle: 'Timeline viewer', choose: 'Viewer shown',
        /** While a change of the colour management is made, the colour before it still shown (`color_pending`); and where it cannot be made. */
        colorPending: 'Applying color management…',
        colorFailed: (message: string) => `Color management could not be applied; the viewer shows the color before the change. ${message}`,
      },
      editPage: { inspector: 'Inspector', newTimeline: 'New timeline', create: 'Create', noTimeline: 'No timeline' },
      /** The Project Settings window (Reference Manual 20, pp. 19–20, 149–156), in DaVinci Resolve's words. */
      settings: {
        title: 'Project Settings', panels: 'Panels', colorManagement: 'Color Management', generalOptions: 'General Options',
        spaces: 'Color Space & Transforms', lookupTables: 'Lookup Tables', color: 'Color',
        science: 'Color science', automatic: 'Automatic color management', processingMode: 'Color processing mode',
        preset: 'Resolve color management preset', custom: 'Custom', output: 'Output color space', separateGamma: 'Use Separate Color Space and Gamma',
        input: 'Input color space', timeline: 'Timeline color space', inputGamma: 'Input gamma', timelineGamma: 'Timeline gamma', outputGamma: 'Output gamma',
        bypass: 'Bypass', workingLuminance: 'Timeline working luminance', nits: 'Nits', hdr203: 'Use 203 nits reference for Rec.2100 HDR',
        limitGamut: 'Limit output gamut to', none: 'None', inputDrt: 'Input DRT', outputDrt: 'Output DRT',
        drts: { none: 'None', simple: 'Simple', luminance: 'Luminance Mapping', saturation_preserving: 'Saturation Preserving' },
        rolloffStart: 'Sat. Rolloff Start', rolloffLimit: 'Sat. Rolloff Limit',
        inverseDrt: 'Use inverse DRT for SDR to HDR conversion', whitePoint: 'Use white point adaptation', aware: 'Use color space aware grading tools',
        resizeIn: 'Apply resize transformations in',
        resizes: { timeline: 'Timeline', linear: 'Linear', linear_mapped: 'Linear Mapped', gamma: 'Gamma', gamma_mapped: 'Gamma Mapped' },
        graphicsWhite: 'Graphics white level', displayHdr: 'Display HDR On Viewers If Available',
        acesVersion: 'ACES version', idt: 'ACES Input Device Transform', odt: 'ACES Output Device Transform',
        gamutCompress: 'Apply ACES reference gamut compress', nodeLuts: 'Process Node LUTs in',
        inputLut: 'Input Lookup Table', outputLut: 'Output Lookup Table', viewerLut: 'Color Viewer Lookup Table',
        lut1d: '1D lookup table', lut3d: '3D lookup table', noLut: 'No LUT selected', missing: 'missing',
        interpolation: '3D Lookup Table Interpolation', trilinear: 'Trilinear', tetrahedral: 'Tetrahedral', updateLists: 'Update Lists',
        openLutFolder: 'Open LUT Folder', sCurve: 'Use S-curve for contrast', save: 'Save',
      },
      /** Exporting a timeline: DaVinci Resolve's Quick Export, with the settings of its render. */
      render: {
        quickExport: 'Quick Export', title: 'Export timeline', timeline: 'Timeline', range: 'Range', whole: 'Entire timeline', marked: 'In to out',
        codec: 'Codec', quality: 'Quality', high: 'High', medium: 'Medium', low: 'Low', subtitles: 'Subtitle tracks', burnSubtitles: 'Burn into video (one track)',
        /** ProRes as the studio writes it: by FFmpeg's encoder, not by Apple's, and named so. */
        prores: 'ProRes (FFmpeg encoder)',
        /** The row of presets of Quick Export, and what is said of the one chosen. The platforms are named by their own names. */
        presets: 'Presets', custom: 'Custom', listView: 'List view', presetMaster: 'Master', presetAudio: 'Audio', presetMine: 'My presets',
        presetSize: 'Size', timelineSize: 'Same as the timeline', presetRate: 'Bitrate', presetSound: 'Sound', soundOnly: 'Sound only',
        defaultSound: 'Chosen by the file', pcm24: 'PCM, 24 bits', pcmFloat: 'PCM, 32-bit float',
        exportTo: 'Export to…', exporting: 'Exporting', cancelling: 'Canceling', encoder: 'Encoder', reveal: 'Show in folder',
        /** On a Mac, where the file is shown in the Finder. */
        revealMac: 'Show in Finder',
        frames: (done: number, total: number) => `${done} of ${total} ${total === 1 ? 'frame' : 'frames'}`,
      },
      /** The old projects of the folder that became timelines as the studio was opened. */
      migration: { duckYes: "Add ducking", duckNo: "No thanks", duckPending: "Applying…", details: 'Details', hideDetails: 'Hide details', timeline: 'Timeline', dropped: 'Left out', notes: 'Notes', failed: 'Not migrated' },
      /** The Cut page, in DaVinci Resolve's words. */
      cutPage: {
        viewerMode: 'Viewer mode', source: 'Source clip', tape: 'Source tape', timeline: 'Timeline',
        edits: 'Edits', smartInsert: 'Smart insert', append: 'Append', rippleOverwrite: 'Ripple overwrite', placeOnTop: 'Place on top',
        sourceOverwrite: 'Source overwrite', transitions: 'Transitions', dissolve: 'Dissolve', dipBlack: 'Dip to black',
        overview: 'Whole timeline', detail: 'Timeline around the playhead', tapeStrip: 'Source tape of the bin',
        syncBin: 'Sync Bin', syncBinList: 'Media in sync with the clip under the playhead',
      },
      /**
       * The Photo page, in the words of the Photo page of DaVinci Resolve 21 and of Lightroom's Library: the albums and the stills
       * at the left, the LightBox and its filters, the marks of a photo (its stars, its flag and the sixteen clip colours of Resolve
       * as its label), and the tabs of the inspector with what File tells and sets.
       */
      photoPage: {
        albums: 'Albums', allPhotos: 'All Photos', newAlbum: 'New album', newAlbumInside: 'New album inside', rename: 'Rename album',
        remove: 'Delete album', moveUp: 'Move up', moveDown: 'Move down', moveOut: 'Move out of the album', moveIn: 'Move into the album above',
        delete: 'Delete', stills: 'Stills', importPhotos: 'Import photos', addToAlbum: 'Add to album', addToPhotos: 'Add to photos',
        isPhoto: 'Among the photos', filmstrip: 'Filmstrip', lightbox: 'LightBox', viewer: 'Viewer', filters: 'Filters',
        rating: 'Rating', noRating: 'No rating',
        ratings: { any: 'Any rating', one: '1 star or more', two: '2 stars or more', three: '3 stars or more', four: '4 stars or more', five: '5 stars' },
        flag: 'Flag', anyFlag: 'Any flag', flags: { none: 'Unflagged', pick: 'Picked', reject: 'Rejected' },
        label: 'Label', anyLabel: 'Any label', noLabel: 'No label',
        colors: {
          orange: 'Orange', apricot: 'Apricot', yellow: 'Yellow', lime: 'Lime', olive: 'Olive', green: 'Green', teal: 'Teal', navy: 'Navy',
          blue: 'Blue', purple: 'Purple', violet: 'Violet', pink: 'Pink', tan: 'Tan', beige: 'Beige', brown: 'Brown', chocolate: 'Chocolate',
        },
        graded: 'Graded', inspector: 'Inspector', tabs: { raw: 'Raw', photo: 'Photo', effects: 'Effects', file: 'File' },
        fileName: 'File name', size: 'Size', sourceSize: 'Source size', fileSize: 'File size',
        versions: 'Versions', addVersion: 'Add version', removeVersion: 'Remove version', useVersion: 'Use this version', currentVersion: 'Current version',
        removeFromAlbum: 'Remove from album', removePhotos: 'Remove from photos', removePhotosTitle: 'Remove photos', removeConfirm: 'Remove',
        metadata: 'Metadata', camera: 'Camera', lens: 'Lens', exposure: 'Exposure', aperture: 'Aperture', focalLength: 'Focal length',
        iso: 'ISO', time: 'Time taken', place: 'Place', setByHand: 'Set by hand', fromFile: 'From the file',
        resetToFile: "Reset to the file's value", reading: 'Reading the file…', title: 'Title', caption: 'Caption', keywords: 'Keywords',
        addKeyword: 'Add keywords', removeKeyword: 'Remove keyword', mixed: 'Mixed', live: 'Live', livePhoto: 'Live photo',
        versionFile: 'Starts from another file', renameVersion: 'Rename version', moveEarlier: 'Move earlier', moveLater: 'Move later',
        fit: 'Fit', actualSize: 'Actual size', importTitle: 'Photo import', importLibrary: 'Import Apple Photos library…',
        importFolder: 'Import folder…', importLibraryTitle: 'Import an Apple Photos library', importFolderTitle: 'Import a folder of photos',
        importChooseLibrary: 'Choose library…', importChooseFolder: 'Choose folder…', importHidden: 'Include hidden photos',
        importPeople: 'Add the names of people as keywords', importAlbums: 'Make albums of its folders', importStarting: 'Choose the source in the file dialog…',
        importPhases: { scan: 'Scanning…', albums: 'Making albums', photos: 'Adding photos', videos: 'Adding live videos', order: 'Putting photos into albums' },
        importStop: 'Stop', importDone: 'Import finished', importedPhotos: 'Photos added', importedAlready: 'Already in the project',
        importedVideos: 'Videos added', importedAlbums: 'Albums made', importedLeftOut: 'Left out', importNotes: 'Notes',
        crop: {
          tool: 'Crop', aspect: 'Aspect', free: 'Free', original: 'Original', custom: 'Custom', ratioWidth: 'Ratio width',
          ratioHeight: 'Ratio height', swap: 'Swap orientation', straighten: 'Straighten', angle: 'Angle', turnLeft: 'Rotate left',
          turnRight: 'Rotate right', flipHorizontal: 'Flip horizontal', flipVertical: 'Flip vertical', reset: 'Reset frame', done: 'Done',
        },
        compare: {
          tool: 'Before and after', with: 'Compare with', original: 'Original file', layout: 'Layout', split: 'Split',
          sideBySide: 'Side by side',
        },
        preview: 'Preview', missingLuts: 'Missing LUTs', setTime: 'Set the time', setPlace: 'Set the place', dateTime: 'Date and time',
        offset: 'UTC offset', offsetUnknown: 'Not known', latitude: 'Latitude', longitude: 'Longitude', altitude: 'Altitude in meters',
        setValue: 'Set',
        /** The Presets panel of the Photo page, beside the albums: the groups of the studio's presets, and their names by their ids. */
        presets: {
          tab: 'Presets', title: 'Presets', category: 'Group', all: 'All presets',
          categories: {
            portrait: 'Portrait', landscape: 'Landscape', film: 'Film', japanese: 'Japanese style', bw: 'B&W', vintage: 'Vintage',
            user: 'My presets',
          },
          amount: 'Amount', last: 'Last applied', save: 'Save current look as preset…', saveTitle: 'New preset', name: 'Name',
          keep: 'Include', sliders: 'Photo tab sliders', grade: 'Color page nodes', saveConfirm: 'Save', rename: 'Rename',
          renameTitle: 'Rename preset', renameConfirm: 'Rename', duplicate: 'Duplicate', copy: 'copy', delete: 'Delete',
          deleteTitle: 'Delete preset', deleteConfirm: 'Delete', export: 'Export…', exportMine: 'Export my presets…',
          import: 'Import…', more: 'More actions', builtin: 'Studio preset',
          names: {
            portrait_soft: 'Soft Light', portrait_clear: 'Clear Skin', portrait_warm: 'Warm Glow', portrait_matte: 'Matte',
            landscape_vivid: 'Vivid', landscape_golden: 'Golden Hour', landscape_sky: 'Clear Sky', landscape_moody: 'Moody',
            film_warm: 'Warm Film', film_fresh: 'Fresh Film', film_cinema: 'Cinematic', film_faded: 'Faded Film',
            japanese_airy: 'Airy', japanese_morning: 'Morning Light', japanese_mint: 'Mint', japanese_film: 'Soft Film',
            bw_classic: 'Classic B&W', bw_contrast: 'High Contrast B&W', bw_soft: 'Soft B&W', bw_selenium: 'Selenium',
            vintage_seventies: 'Seventies', vintage_sepia: 'Sepia', vintage_instant: 'Instant Film', vintage_cross: 'Cross Process',
          },
        },
        /** The Photo tab of the inspector: Lightroom's Basic panel, in its groups. */
        basic: {
          groups: { balance: 'White balance', tone: 'Tone', presence: 'Presence' },
          sliders: {
            temperature: 'Temperature', tint: 'Tint', exposure: 'Exposure', contrast: 'Contrast', highlights: 'Highlights', shadows: 'Shadows',
            whites: 'Whites', blacks: 'Blacks', texture: 'Texture', clarity: 'Clarity', dehaze: 'Dehaze', vibrance: 'Vibrance', saturation: 'Saturation',
          },
          value: 'value', histogram: 'Histogram', setByPreset: 'Set by the last preset', resetAll: 'Reset all…', resetAllTitle: 'Reset the Photo tab',
          resetConfirm: 'Reset',
        },
        /** Copy, Paste and Sync Settings and Reset Settings, and the parts of the settings that their dialogs choose. */
        settings: {
          copy: 'Copy settings…', paste: 'Paste settings', sync: 'Sync settings…', reset: 'Reset settings…',
          copyTitle: 'Copy settings', syncTitle: 'Sync settings', resetTitle: 'Reset settings',
          copyConfirm: 'Copy', syncConfirm: 'Sync', resetConfirm: 'Reset', checkAll: 'Check all', checkNone: 'Check none',
          frame: 'Frame', frameParts: 'Crop, rotation and straightening', sliders: 'Photo tab', allSliders: 'All sliders',
          grade: 'Color page', gradeParts: 'Nodes after the Photo tab', preset: 'Last preset', written: 'Metadata',
          raw: 'Raw', rawParts: 'Settings of the Raw tab',
          rating: 'Rating', flag: 'Flag', label: 'Label', keywords: 'Keywords', title: 'Title', caption: 'Caption',
        },
        /** The export of photos: its dialog, and how it goes. */
        export: {
          open: 'Export…', title: 'Export photos', confirm: 'Choose folder and export…', which: 'Photos', chosen: 'Selected photos',
          album: 'Photos of the album', all: 'All photos', format: 'Format', quality: 'Quality', bits: 'Bit depth', space: 'Color space',
          size: 'Size',
          sizes: { original: 'Original size', long_edge: 'Long edge', short_edge: 'Short edge', fit: 'Width and height', percent: 'Percentage' },
          pixels: 'Pixels', width: 'Width', height: 'Height', percent: 'Percent', enlarge: 'Enlarge photos that are smaller',
          metadata: 'Metadata', stripGps: 'Remove the location', names: 'File names', pattern: 'Name pattern', insert: 'Insert',
          suffix: 'Suffix', overwrite: 'Replace files that are there',
          tokens: { name: 'File name', photo: 'Photo ID', version: 'Version name', index: 'Number', title: 'Title', date: 'Date taken' },
          exporting: 'Exporting photos', cancelling: 'Canceling', done: 'Export finished', failed: 'Export failed', cancelled: 'Export canceled',
          stopped: 'Export stopped', written: 'Written', notWritten: 'Not written', details: 'Details', reveal: 'Show folder',
          /** On a Mac, where the folder is shown in the Finder. */
          revealMac: 'Show in Finder',
          summaryTitle: 'Export of photos',
          reasons: {
            read: 'Could not be read', draw: 'Could not be drawn', too_large: 'Too large', write: 'Could not be written',
            exists: 'No free name', missing: 'Not in the project', other: 'Other problems',
          },
        },
      },
      /**
       * The Fusion page, in DaVinci Resolve's words (Reference Manual 20, Chapters 64, 67 and 70): the kinds of nodes and their inputs, the
       * commands of the node editor, and the settings of the Inspector (a Merge's on pp. 2162–2170).
       */
      fusionPage: {
        toolbar: 'Fusion page tools', clip: 'Clip', previousClip: 'Previous clip', nextClip: 'Next clip', noClip: 'No clip', viewer: 'Viewer',
        spline: 'Spline', splineEditor: 'Spline Editor', closeSpline: 'Close Spline Editor',
        kinds: {
          media_in: 'MediaIn', media_out: 'MediaOut', merge: 'Merge', transform: 'Transform', background: 'Background',
          rectangle: 'Rectangle', ellipse: 'Ellipse', polygon: 'Polygon', blur: 'Blur', mosaic: 'Mosaic', delta_keyer: 'Delta Keyer', tracker: 'Tracker',
          planar_tracker: 'Planar Tracker', text_plus: 'Text+',
          /** The nodes whose planes models make (PROTOCOL.md, "Fusion's AI nodes"). */
          magic_mask: 'Magic Mask', depth_map: 'Depth Map', relight: 'Relight', object_removal: 'Object Removal',
        },
        inputs: {
          input: 'Input', background: 'Background', foreground: 'Foreground', mask: 'Effect Mask',
          /** The two mattes of a Delta Keyer (Reference Manual 20, p. 2441). */
          garbage_matte: 'Garbage Matte', solid_matte: 'Solid Matte',
          /** Relight's Use Normals Input, and Object Removal's clean plate and the matte of what it removes. */
          normals: 'Normals', clean_plate: 'Clean Plate', matte: 'Matte',
        },
        output: 'Output', passThrough: 'Pass Through', passedThrough: 'Passed through', rename: 'Rename',
        resetComposition: 'Reset Fusion Composition', removeComposition: 'Remove Composition', nodeName: 'Name',
        /** The group of the masks in the tool bar of the node editor. */
        masks: 'Masks',
        /** The group of the effects on a picture in the tool bar of the node editor: a Blur, a Mosaic, a Delta Keyer and a Tracker. */
        effects: 'Effects',
        /** The commands of the menus of the node editor on the nodes that are chosen. */
        copy: 'Copy', cut: 'Cut', paste: 'Paste', duplicate: 'Duplicate',
        /** Select Tool (Shift+Space): the name of its dialog and of its list, its item in a menu, and its field. */
        selectTool: 'Select Tool', selectToolMenu: 'Select Tool…', searchTools: 'Search tools',
        /**
         * The node that the viewer shows: the two commands of the menus, what the dot on the card of that node says, and what the
         * bar says the viewer shows, where `{name}` is the name of the node, or Output.
         */
        view: 'View', viewOutput: 'View Output', viewedMark: 'Shown in the viewer', viewing: 'Viewer: {name}',
        settings: {
          apply: 'Apply Mode', operator: 'Operator', over: 'Over', subtractiveAdditive: 'Subtractive - Additive', alphaGain: 'Alpha Gain', burnIn: 'Burn In',
          blend: 'Blend', centerX: 'Center X', centerY: 'Center Y', size: 'Size', angle: 'Angle', flipHorizontal: 'Flip Horizontal',
          flipVertical: 'Flip Vertical', color: 'Color', red: 'Red', green: 'Green', blue: 'Blue', alpha: 'Alpha',
          /** The controls of the masks (Reference Manual 20, Chapter 108). `{n}` is the number of a point of a Polygon, from 1. */
          level: 'Level', softEdge: 'Soft Edge', borderWidth: 'Border Width', paintMode: 'Paint Mode', invert: 'Invert', solid: 'Solid',
          width: 'Width', height: 'Height', cornerRadius: 'Corner Radius', fill: 'Fill Method',
          points: 'Points', point: 'Point {n}', pointX: 'Point {n} X', pointY: 'Point {n} Y', addPoint: 'Add Point', removePoint: 'Remove Point',
          /**
           * The controls of a Blur (Reference Manual 20, Chapter 93): its Blur Size is one number while its X and Y are locked, and
           * two when they are not. And those of a Mosaic (the Mosaic Blur of Resolve FX, p. 3465).
           */
          filter: 'Filter', lockXY: 'Lock X/Y', blurSize: 'Blur Size', blurSizeX: 'X Blur Size', blurSizeY: 'Y Blur Size',
          pixelFrequency: 'Pixel Frequency', aspect: 'Aspect', offsetX: 'X Offset', offsetY: 'Y Offset', wholeCellsOnly: 'Whole Cells Only',
          /**
           * The controls of a Delta Keyer (Reference Manual 20, pp. 2440–2448). The channels of its two colours are named with
           * their colour, so that each has a name of its own beside its keys and in the Spline Editor.
           */
          viewMode: 'View Mode', backgroundColor: 'Background Color', screenRed: 'Background Red', screenGreen: 'Background Green',
          screenBlue: 'Background Blue', gain: 'Gain', balance: 'Balance', preBlur: 'Pre-Blur', thresholdLow: 'Threshold Low',
          thresholdHigh: 'Threshold High', erodeDilate: 'Erode/Dilate', matteBlur: 'Matte Blur', cleanForeground: 'Clean Foreground',
          cleanBackground: 'Clean Background', replaceMode: 'Replace Mode', replaceColor: 'Replace Color', replaceRed: 'Replace Red',
          replaceGreen: 'Replace Green', replaceBlue: 'Replace Blue', garbageInvert: 'Invert Garbage Matte', spillMethod: 'Spill Method',
          spillSuppression: 'Spill Suppression',
          /**
           * The controls of a Tracker (Reference Manual 20, pp. 2773–2784): `{n}` names a tracker of the node that has no name, by its
           * place in the list from 1. Its path is said at frames of the timeline: how many frames it has (`{count}`), its first
           * (`{first}`) and its last (`{last}`).
           */
          tracker: 'Tracker {n}', trackerName: 'Tracker Name', enabled: 'Enabled', addTracker: 'Add Tracker', removeTracker: 'Remove Tracker',
          clearPath: 'Clear Path', patternX: 'Pattern Center X', patternY: 'Pattern Center Y', patternWidth: 'Pattern Width', patternHeight: 'Pattern Height',
          searchWidth: 'Search Width', searchHeight: 'Search Height',
          noPath: 'No path', pathOne: 'Path: 1 frame, {first}', pathFrames: 'Path: {count} frames, {first}–{last}',
          operation: 'Operation', trackerMerge: 'Merge', position: 'Position', rotation: 'Rotation', scaling: 'Scaling', pivotType: 'Pivot Type',
          pivotTracker: 'Pivot Tracker', pivotX: 'Pivot X', pivotY: 'Pivot Y', reference: 'Reference Frame', setToPlayhead: 'Set to Playhead',
          /**
           * Connect To of the centre of a Merge, a Transform and a mask: what it follows of a Tracker, `{name}` that Tracker and the
           * pattern or the position (`Tracker 1 › Eye`).
           */
          connectTo: 'Connect To', notConnected: 'Not connected', disconnect: 'Disconnect', steadyPosition: 'Steady Position',
          unsteadyPosition: 'Unsteady Position', follows: 'Follows {name}', noTrackers: 'No tracker in this composition',
          /**
           * The controls of a Planar Tracker (Reference Manual 20, pp. 2749–2758). Its path is said at frames of the timeline: how many
           * frames it has (`{count}`), its first (`{first}`) and its last (`{last}`).
           */
          operationMode: 'Operation Mode', motionType: 'Motion Type', referenceTime: 'Reference Time', setReference: 'Set', clearTrack: 'Clear Track',
          notTracked: 'Not tracked', trackOne: 'Track: 1 frame, {first}', trackFrames: 'Track: {count} frames, {first}–{last}',
          topLeftX: 'Top Left X', topLeftY: 'Top Left Y', topRightX: 'Top Right X', topRightY: 'Top Right Y',
          bottomRightX: 'Bottom Right X', bottomRightY: 'Bottom Right Y', bottomLeftX: 'Bottom Left X', bottomLeftY: 'Bottom Left Y',
          /**
           * The controls of a Text+. The numbers of its Transform, of its colours and of its parts are named with what they are of, so
           * that each has a name of its own beside its keys and in the Spline Editor.
           */
          styledText: 'Styled Text', font: 'Font', defaultFont: 'Default font', tracking: 'Tracking', lineSpacing: 'Line Spacing',
          justify: 'Horizontal Justification', vertical: 'Vertical Justification', writeOnStart: 'Write On Start', writeOnEnd: 'Write On End',
          selectTransform: 'Select Transform', transformOffsetX: 'Transform Offset X', transformOffsetY: 'Transform Offset Y',
          transformAngle: 'Transform Angle', transformSize: 'Transform Size',
          fillColor: 'Fill Color', fillRed: 'Fill Red', fillGreen: 'Fill Green', fillBlue: 'Fill Blue', fillAlpha: 'Fill Alpha',
          outline: 'Outline', outlineColor: 'Outline Color', outlineRed: 'Outline Red', outlineGreen: 'Outline Green', outlineBlue: 'Outline Blue',
          outlineAlpha: 'Outline Alpha', outlineThickness: 'Outline Thickness',
          border: 'Border', borderColor: 'Border Color', borderRed: 'Border Red', borderGreen: 'Border Green', borderBlue: 'Border Blue',
          borderAlpha: 'Border Alpha', borderExtend: 'Border Extend', borderRound: 'Border Round',
          follower: 'Follower', order: 'Order', delay: 'Delay', delayType: 'Delay Type', followerOpacity: 'Follower Opacity',
          followerOffsetX: 'Follower Offset X', followerOffsetY: 'Follower Offset Y', followerAngle: 'Follower Angle', followerSize: 'Follower Size',
        },
        /** The tabs of a Tracker, which are the sections of its settings in the Inspector. */
        trackerTabs: { trackers: 'Trackers', operation: 'Operation' },
        /** The tabs of a Planar Tracker, which are the sections of its settings in the Inspector. */
        planarTabs: { controls: 'Controls', cornerPin: 'Corner Pin' },
        /** What a Planar Tracker does with its pictures. */
        planarOperations: { none: 'None', steady: 'Steady', corner_pin: 'Corner Pin' },
        /** Which parts of the motion of the plane the track of a Planar Tracker keeps. */
        planarMotions: {
          translation: 'Translation', translation_rotation: 'Translation/Rotation', translation_rotation_scale: 'Translation/Rotation/Scale',
          perspective: 'Perspective',
        },
        /** The tabs of a Text+, which are the sections of its settings in the Inspector. */
        textTabs: { text: 'Text', layout: 'Layout', transform: 'Transform', shading: 'Shading', follower: 'Follower' },
        /** How the lines of a Text+ lie across, and how the block of them lies about its centre. */
        justifies: { left: 'Left', center: 'Center', right: 'Right' },
        verticals: { top: 'Top', center: 'Center', bottom: 'Bottom' },
        /** What the Transform of a Text+ moves each of. */
        transformSelects: { characters: 'Characters', words: 'Words', lines: 'Lines' },
        /** The order in which the Follower of a Text+ comes to its characters, and how its Delay is counted. */
        followerOrders: { left_to_right: 'Left to Right', right_to_left: 'Right to Left', inside_out: 'Inside Out', outside_in: 'Outside In' },
        delayTypes: { each: 'Between Each Character', first_to_last: 'Between First and Last Character' },
        /** What a Tracker does with its pictures. */
        operations: { none: 'None', match_move: 'Match Move' },
        /** Which pictures a Tracker that match moves draws, and which way the motion goes. */
        trackerMerges: { bg_only: 'BG Only', fg_only: 'FG Only', fg_over_bg: 'FG Over BG', bg_over_fg: 'BG Over FG' },
        /** The point that the turn and the size of a Tracker are about. */
        pivots: { tracker_average: 'Tracker Average', selected_tracker: 'Selected Tracker', manual: 'Manual' },
        /** How a mask is combined with the mask that comes into it. */
        paintModes: { merge: 'Merge', add: 'Add', subtract: 'Subtract' },
        /** Which regions of a Polygon are inside it. */
        fills: { alternate: 'Alternate', non_zero_winding: 'Non Zero Winding' },
        /** How a Blur takes the pixels about each one. */
        filters: { gaussian: 'Gaussian', box: 'Box' },
        /** The tabs of a Delta Keyer, which are the sections of its settings in the Inspector. */
        keyerTabs: { key: 'Key', matte: 'Matte', fringe: 'Fringe' },
        /** What comes out of a Delta Keyer. */
        viewModes: { pre_matte: 'Pre Matte', matte: 'Matte', status: 'Status', final_result: 'Final Result' },
        /** What fills the part of a pixel that the key of a Delta Keyer took away and its matte gave back. */
        replaceModes: { none: 'None', source: 'Source', hard_color: 'Hard Color', soft_color: 'Soft Color' },
        /** How a Delta Keyer takes the spill of the screen from the picture, from the weakest. */
        spillMethods: { none: 'None', rare: 'Rare', medium: 'Medium', well_done: 'Well Done', burnt: 'Burnt' },
      },
      /** The Color page, in DaVinci Resolve's words (Reference Manual 20, Chapters 126–128 and 143). */
      colorPage: {
        viewerZoom: 'Viewer zoom', viewerFit: 'Fit', matching: 'Matching the selected clips…',
        windowControls: {
          addGradient: 'Add Gradient Window', addLinear: 'Add Linear Window', addPolygon: 'Add Polygon Window', addCurve: 'Add Curve Window',
          fields: { size: 'Size', aspect: 'Aspect', pan: 'Pan', tilt: 'Tilt', rotate: 'Rotate', opacity: 'Opacity', softness: 'Soft 1',
            soft1: 'Soft 1', soft2: 'Soft 2', soft3: 'Soft 3', soft4: 'Soft 4', inside: 'Inside Softness', outside: 'Outside Softness' },
          point: 'Point', inserted: 'New point', handleIn: 'in handle', handleOut: 'out handle',
          /** A Curve's Shift-selected points (RM20 p. 3195). */
          selectedPoints: 'Selected points: {count}',
          /** The parts of a refused point edit's explanation: the points and the key interval it names. */
          topology: {
            one: 'point {point}', two: 'points {first} and {second}',
            frames: '{clock} frames {from}–{to}', allFrames: 'every frame',
          },
          osc: 'On-screen controls', none: 'Off', qualifier: 'Qualifier', window: 'Power Window', image_wipe: 'Image Wipe', add: 'Add Circular Window',
          list: 'Windows', editing: 'Editing', static: 'Static', key: 'Key frame', frame: 'Frame', creating: 'Creating window…',
          /** The switches of each row of the Window list (RM20 p. 3189): Mask on adds the window, off subtracts it. */
          invert: 'Invert', mask: 'Mask',
          /** A row's shape button, which turns the window on and off, and its name field (RM20 p. 3189). */
          onOff: 'On/Off', layerName: 'Layer Name',
          clock: { source: 'Source clock', clip: 'Clip clock', timeline: 'Timeline clock' },
          shapes: { circular: 'Circular', linear: 'Linear', polygon: 'Polygon', curve: 'Curve', gradient: 'Gradient' },
          /** While a window is dragged; nothing is said while none is. */
          status: { arming: 'Preparing window drag…', armed: 'Dragging window · Esc to cancel' }
        },
        toolbar: 'Interface toolbar', gallery: 'Gallery', luts: 'LUTs', clips: 'Clips', clipFilter: 'Clip filter', timeline: 'Timeline', nodes: 'Nodes',
        filter: { all: 'All Clips', graded: 'Graded Clips', ungraded: 'Ungraded Clips', grouped: 'Grouped Clips', matched: 'Shot Matched Clips' },
        viewer: 'Viewer', lutBrowser: 'LUT browser', nodeEditor: 'Node editor', thumbnails: 'Thumbnail timeline', miniTimeline: 'Mini-timeline',
        videoTracks: 'Video tracks', level: 'Node graph shown',
        levels: { pre_clip: 'Group Pre-Clip', clip: 'Clip', post_clip: 'Group Post-Clip', timeline: 'Timeline' },
        nodeSource: 'Source', nodeOutput: 'Output',
        kinds: { corrector: 'Corrector', parallel_mixer: 'Parallel Mixer', layer_mixer: 'Layer Mixer', key_mixer: 'Key Mixer', photo: 'Photo' },
        /** The node editor as it is edited, and its right-click menus (Reference Manual 20, pp. 3310–3322). */
        nodeMenu: {
          nodeMenu: 'Node menu', graphMenu: 'Node graph menu', link: 'Link', thumbMenu: 'Clip menu', tools: 'Node editor tools',
          selectTool: 'Selection tool', panTool: 'Hand tool', zoom: 'Zoom', labelField: 'Node label',
          addNode: 'Add Node', serial: 'Add Serial', before: 'Add Before Current', parallel: 'Add Parallel', layer: 'Add Layer', outside: 'Add Outside Node',
          /** A serial node with a window already turned on (RM20 p. 3187). */
          serialWindow: { circular: 'Add Serial Node + CPW', linear: 'Add Serial Node + LPW', polygon: 'Add Serial Node + PPW', curve: 'Add Serial Node + PCW' },
          label: 'Change Label', deleteNode: 'Delete Node', reset: 'Reset Node Grade', resetShotMatch: 'Reset Shot Match', shotMatch: 'Shot Match to This Clip',
          addInput: 'Add One Input', toLayer: 'Morph Into Layer Mixer Node', toParallel: 'Morph Into Parallel Node', composite: 'Composite Mode',
          deleteLink: 'Delete Link', resetAll: 'Reset All Grades and Nodes', cleanup: 'Cleanup Node Graph',
          zoomIn: 'Zoom In', zoomOut: 'Zoom Out', zoomToWindow: 'Zoom to Window', originalSize: 'Original Size', collapse: 'Collapse Group Grades',
          revealLut: 'Reveal Selected LUT', lock: 'Lock Node',
        },
        /** The composite modes of a Layer Mixer, as DaVinci Resolve names them (pp. 1055–1058). */
        composites: {
          normal: 'Normal', add: 'Add', color: 'Color', color_burn: 'Color Burn', color_dodge: 'Color Dodge', darken: 'Darken', darker_color: 'Darker Color',
          difference: 'Difference', divide: 'Divide', exclusion: 'Exclusion', hard_mix: 'Hard Mix', hardlight: 'Hardlight', hue: 'Hue', lighten: 'Lighten',
          lighter_color: 'Lighter Color', linear_burn: 'Linear Burn', linear_dodge: 'Linear Dodge', linear_light: 'Linear Light', luminosity: 'Luminosity',
          multiply: 'Multiply', overlay: 'Overlay', pin_light: 'Pin Light', saturation: 'Saturation', screen: 'Screen', softlight: 'Softlight',
          subtract: 'Subtract', vivid_light: 'Vivid Light',
        },
        /** The Color page as it grades photos (Resolve 21): what it grades, the albums, and the node of the Photo tab. */
        photos: {
          subject: 'What the page grades', clips: 'Timeline clips', photos: 'Photos', album: 'Album', allPhotos: 'All Photos',
          strip: 'Photos of the album', owned: 'Adjusted on the Photo page', level: 'Photo', openInColor: 'Open in Color page',
        },
        disabled: 'Disabled', locked: 'Locked', matched: 'Shot matched', graded: 'Graded', grouped: 'Group', solidColor: 'Solid color', title: 'Title',
        palettes: 'Palettes', leftPalettes: 'Left palettes', centerPalettes: 'Center palettes', rightPanel: 'Keyframes and scopes',
        palette: {
          raw: 'Camera Raw', primaries: 'Primaries', curves: 'Curves', qualifier: 'Qualifier', window: 'Window', tracker: 'Tracker', blur: 'Blur', key: 'Key',
          keyframes: 'Keyframes', scopes: 'Scopes',
          /** The palettes of the AI features: UltraNR's, Magic Mask's, and the Effects Library of the effects of nodes. */
          motion_effects: 'Motion Effects', magic_mask: 'Magic Mask', effects: 'Effects',
        },
        /** The Keyframe Editor (Reference Manual 20, Ch. 148, pp. 3380–3394), in DaVinci Resolve's words. */
        keyframesPanel: {
          title: 'Keyframe Editor', tools: 'Keyframe tools', lanes: 'Keyframe tracks', master: 'Master',
          scope: 'Keyframe mode', scopes: { all: 'All', color: 'Color' },
          addDynamic: 'Add Dynamic Keyframe', addStatic: 'Add Static Keyframe', deleteKey: 'Delete Keyframe', deleteAll: 'Delete All Keyframes',
          toDynamic: 'Change to Dynamic Keyframe', toStatic: 'Change to Static Keyframe', attributes: 'Change Dynamic Attributes',
          previous: 'Previous Keyframe', next: 'Next Keyframe', autoKey: 'Auto-Keyframe', enable: 'Enable Node',
          dynamic: 'Dynamic keyframe', static: 'Static keyframe', keyed: 'Has keyframes',
          start: 'Start', end: 'End', profile: 'Dynamics profile', markMenu: 'Keyframe menu', trackMenu: 'Keyframe track menu',
        },
        timecode: 'Viewer timecode',
        timecodes: { source: 'Source Timecode', record: 'Timeline Timecode', sourceFrame: 'Source Frame', recordFrame: 'Timeline Frame' },
        realtime: 'Playing in real time', dropping: 'Dropping frames', stopped: 'Not playing',
        enhanced: 'Enhanced viewer', full: 'Full page viewer', cinema: 'Cinema viewer', exitCinema: 'Exit cinema viewer',
        missingLut: (name: string) => `Missing LUT: ${name}`, missingLuts: 'Multiple LUTs missing',
        /** The LUT browser (Reference Manual 20, pp. 2970–2971, 3410–3413), in DaVinci Resolve's words. */
        lutPanel: {
          folders: 'LUT folders', list: 'LUTs', project: 'Project LUTs', library: 'LUT library', favorites: 'Favorites', missing: 'Missing LUTs',
          search: 'Search', refresh: 'Refresh', menu: 'LUT menu', apply: 'Apply LUT to Current Node', addFavorite: 'Add to Favorites',
          removeFavorite: 'Remove from Favorites', name: 'LUT name', clips: 'Clips', none: 'None',
          broken: 'cannot be read',
          /** The option menu of the LUT browser (pp. 3259, 3411), in DaVinci Resolve's words. */
          options: 'LUT browser options', livePreview: 'Live Preview', hoverScrub: 'Hover Scrub Preview',
          scrubs: { both: 'Thumbnail and Viewer', thumbnail: 'Thumbnail Only', off: 'Off' },
        },
        /** The options menu of the viewer (p. 2986) with what the plan adds to it (p. 244). */
        viewerOptions: 'Viewer options', displayHdr: 'Display HDR On Viewers If Available', viewerLut: 'Viewer LUT',
        /** The Gallery, its stills and memories (Reference Manual 20, ch. 141–142), in DaVinci Resolve's words. */
        galleryPanel: {
          albums: 'Albums', memories: 'Memories', stills: 'Stills', stillSize: 'Still size', search: 'Search',
          albumMenu: 'Album menu', stillMenu: 'Still menu', galleryMenu: 'Gallery menu', memoryMenu: 'Memory menu', viewerMenu: 'Viewer menu',
          addStillAlbum: 'Add Still Album', addPowerGradeAlbum: 'Add PowerGrade Album', removeAlbum: 'Delete Current Album', renameAlbum: 'Album name',
          applyGrade: 'Apply Grade', appendNodeGraph: 'Append Node Graph', deleteSelected: 'Delete Selected', properties: 'Properties',
          changeLabel: 'Change Label', export: 'Export', import: 'Import', grabStill: 'Grab Still',
          applyGradesUsing: 'Apply Grades Using',
          keyframes: { none: 'No Keyframes', source_timecode: 'Keyframes Aligning Source Timecode', start_frame: 'Keyframes Aligning Start Frames' },
          preserveNodes: 'Copy Grade: Preserve number of nodes',
          memory: 'Memory', clearMemory: 'Clear', memoriesAlbum: 'Memories',
          appendToSelected: 'Append Node to Selected Clips', wipeTimelineClip: 'Wipe Timeline Clip',
          propertiesTitle: 'Still Properties', stillId: 'Still ID', labelField: 'Label', created: 'Created', timeline: 'Timeline', clip: 'Clip',
          recordTimecode: 'Record TC', sourceTimecode: 'Source TC', size: 'Size', imported: 'Imported from', ok: 'OK', delete: 'Delete',
        },
        /** Wipes and split screens of the viewer (pp. 2999–3006), in DaVinci Resolve's words. */
        compare: {
          modes: 'Viewer modes', imageWipe: 'Image Wipe', splitScreen: 'Split Screen', wipeOnOff: 'Wipe On/Off', wipeStyle: 'Wipe Style',
          styles: {
            horizontal: 'Horizontal', vertical: 'Vertical', diagonal: 'Diagonal', mix: 'Mix', difference: 'Difference', box: 'Box',
            venetian_blind: 'Venetian Blind', checkerboard: 'Checkerboard',
          },
          invert: 'Invert Wipe', referenceMode: 'Reference Wipe Mode', referenceModes: { gallery: 'Gallery', timeline: 'Timeline' },
          gang: 'Gang Timeline Wipe With Current Clip', splitMode: 'Split screen mode',
          splitModes: { current_group: 'Current Group', neighbor_clips: 'Neighbor Clips', selected_clips: 'Selected Clips', selected_stills: 'Selected Still Images' },
          showOutline: 'Show Outline', reference: 'Wipe reference clip',
        },
        /** The Qualifier palette (Reference Manual 20, pp. 3157–3184), in DaVinci Resolve's words. */
        qualifierPalette: {
          modes: 'Qualifier mode', hsl: 'HSL', rgb: 'RGB', lum: 'LUM', reset: 'Reset', invert: 'Invert', selectionRange: 'Selection Range',
          tools: { pick: 'Sample Eyedropper', subtract: 'Subtract Color Range', add: 'Add Color Range', harden: 'Subtract Softness', soften: 'Add Softness' },
          components: { hue: 'Hue', sat: 'Sat', lum: 'Lum', red: 'Red', green: 'Green', blue: 'Blue' },
          center: 'Center', width: 'Width', soft: 'Soft', symmetry: 'Sym', low: 'Low', high: 'High', lowSoft: 'L. Soft', highSoft: 'H. Soft',
          finesse: {
            title: 'Matte Finesse', pre_filter: 'Pre-Filter', clean_black: 'Clean Black', black_clip: 'Black Clip', clean_white: 'Clean White',
            white_clip: 'White Clip', blur_radius: 'Blur Radius', in_out_ratio: 'In/Out Ratio', morph: 'Morph Operation', morph_radius: 'Morph Radius',
            morphs: { shrink: 'Shrink', grow: 'Grow', opening: 'Opening', closing: 'Closing' },
          },
        },
        /** The Key palette (Reference Manual 20, pp. 3358–3363), in DaVinci Resolve's words. */
        keyPalette: {
          input: 'Key Input', output: 'Key Output', qualifier: 'Qualifier', invert: 'Invert', matte: 'Matte', mask: 'Mask', gain: 'Gain', offset: 'Offset',
          blurRadius: 'Blur Radius', blurRatio: 'Blur H/V Ratio', reset: 'Reset', mixerInput: (number: number) => `Input ${number}`,
        },
        /** Highlight (pp. 2986, 3170–3171), Bypass Color (p. 2987), Generate LUT (p. 3413) and Update All Thumbnails (p. 3026). */
        highlight: { menu: 'Highlight', off: 'Off', highlight: 'Highlight', bw: 'Highlight B/W' },
        bypass: 'Bypass Color Grades', generateLut: 'Generate LUT', lutSize: (size: number) => `Generate 3D LUT (${size} Point Cube)`,
        updateThumbnails: 'Update All Thumbnails',
        /** The orange dot of a palette's button: the current node is adjusted there. */
        changed: 'Adjusted',
        /** The Primaries palette (Reference Manual 20, Chapter 131), in DaVinci Resolve's words. */
        primariesPalette: {
          modes: 'Primaries mode', wheels: 'Color Wheels', bars: 'Color Bars', log: 'Log Wheels', reset: 'Reset',
          wheel: { lift: 'Lift', gamma: 'Gamma', gain: 'Gain', offset: 'Offset', shadow: 'Shadow', midtone: 'Midtone', highlight: 'Highlight' },
          resetWheel: 'Reset the wheel', master: 'Master wheel', balance: 'Color balance',
          settings: {
            temperature: 'Temp', tint: 'Tint', contrast: 'Contrast', pivot: 'Pivot', midtone_detail: 'Mid/Detail', color_boost: 'Col Boost',
            shadows: 'Shad', highlights: 'Hi/Light', saturation: 'Sat', hue: 'Hue', lum_mix: 'L. Mix', low_range: 'Low Range', high_range: 'High Range',
          },
          auto: 'Auto Color', blackPoint: 'Pick Black Point', whitePoint: 'Pick White Point',
        },
        /** The Curves palette (Reference Manual 20, Chapter 134), in DaVinci Resolve's words. */
        curvesPalette: {
          modes: 'Curve', custom: 'Custom', hue_vs_hue: 'Hue vs Hue', hue_vs_sat: 'Hue vs Sat', hue_vs_lum: 'Hue vs Lum',
          lum_vs_sat: 'Lum vs Sat', sat_vs_sat: 'Sat vs Sat', sat_vs_lum: 'Sat vs Lum',
          editor: 'Curve editor', point: 'Control point', resetCustom: 'Reset Custom Curve', reset: 'Reset',
          gang: 'Gang Custom Curves', channels: { y: 'Luma', r: 'Red', g: 'Green', b: 'Blue' }, intensity: 'Intensity', resetChannel: 'Reset the curve',
          options: 'Options', defaultAnchors: 'Default Anchors', copyToRed: 'Copy to Red', copyToGreen: 'Copy to Green', copyToBlue: 'Copy to Blue',
          softClip: 'Soft Clip', gangSoftClip: 'Gang Soft Clip', low: 'Low', lowSoft: 'Low Soft', high: 'High', highSoft: 'High Soft',
          input: 'Input', hueRotate: 'Hue Rotate', saturation: 'Saturation', lum: 'Lum',
          vectors: { red: 'Red', yellow: 'Yellow', green: 'Green', cyan: 'Cyan', blue: 'Blue', magenta: 'Magenta' },
          picker: 'Sample in the viewer',
        },
        /** The Blur palette (Reference Manual 20, pp. 3454–3456), in DaVinci Resolve's words. */
        /** The Window palette's option menu: its window presets (Reference Manual 20, pp. 3198–3199). */
        windowPresets: {
          options: 'Window options', saveNew: 'Save as New Preset', update: 'Update Preset', delete: 'Delete Preset',
          presets: 'Presets', none: 'No presets', name: 'Preset name', ok: 'OK',
        },
        blurPalette: {
          modes: 'Mode', blur: 'Blur', sharpen: 'Sharpen', mist: 'Mist',
          radius: 'Radius', ratio: 'H/V Ratio', scaling: 'Scaling', coring_softness: 'Coring Softness', level: 'Level', mix: 'Mix',
          gang: 'Gang the red, green and blue sliders', reset: 'Reset', resetColumn: 'Reset',
        },
        /** The Tracker palette in Window mode (Reference Manual 20, pp. 3234–3238), in DaVinci Resolve's words. */
        trackerPalette: {
          transforms: 'Transforms to track', analyze: 'Analyze',
          trackOneReverse: 'Track One Frame Reverse', trackReverse: 'Track Reverse', stop: 'Stop Tracking', trackForward: 'Track Forward',
          trackForwardBack: 'Track Forward and Back', trackOneForward: 'Track One Frame Forward',
          pan: 'Pan', tilt: 'Tilt', zoom: 'Zoom', rotate: 'Rotate', perspective: 'Perspective 3D',
          mode: 'Clip or Frame', clip: 'Clip', frame: 'Frame', graph: 'Tracker graph', scale: 'Graph height',
          tracker: 'Tracker type', cloud: 'Cloud Tracker', point: 'Point Tracker',
          addTracker: 'Add Tracker', deleteTracker: 'Delete Tracker', crosshair: (number: number) => `Tracker ${number}`, x: 'X %', y: 'Y %',
          options: 'Options', reset: 'Reset Track Data on Active Window', clearSelected: 'Clear Selected Track Data',
          addKey: 'Add Keyframe', deleteKey: 'Delete Keyframe', copy: 'Copy Track Data', paste: 'Paste Track Data',
        },
        /** The video scopes (Reference Manual 20, pp. 3007–3022), in DaVinci Resolve's words. */
        scopes: {
          kinds: { waveform: 'Waveform', parade: 'Parade', vectorscope: 'Vectorscope', histogram: 'Histogram', chromaticity: 'CIE Chromaticity' },
          scope: 'Scope', controls: 'Scope settings', menu: 'Video scope options', expand: 'Open in a floating window', close: 'Close',
          window: 'Video Scopes', layout: 'Scope layout', layouts: { one: '1 Up', two: '2 Up', four: '4 Up', nine: '9 Up' },
          waveformScale: 'Waveform Scale Style', tenBit: '10-bit', percent: 'Percentage',
          vectorscopeScale: 'Vectorscope Scale Style', off: 'Off', standard: 'Standard', both: 'Both', hueLabels: 'Show Labels',
          mode: 'Mode', tones: { all: 'ALL', low: 'Low', mid: 'Mid', high: 'High' }, lowRange: 'Low Range', highRange: 'High Range',
          zoom2x: 'Show 2X Zoom', skinTone: 'Show Skin Tone Indicator', showGraticule: 'Show Graticule', graticule: 'Graticule', gain: 'Gain',
          reference: 'Show Reference Levels', low: 'Low', high: 'High', extraGamut: 'Additional Gamut', none: 'None',
        },
      },
      /** The fields of the inspector, as DaVinci Resolve names them. */
      inspector: {
        video: 'Video', audio: 'Audio', title: 'Title', generator: 'Generator', transition: 'Transition', settings: 'Timeline settings',
        transform: 'Transform', composite: 'Composite', fades: 'Fades', compositeMode: 'Composite mode',
        cropping: 'Cropping', cropLeft: 'Crop left', cropRight: 'Crop right', cropTop: 'Crop top', cropBottom: 'Crop bottom', softness: 'Softness',
        retimeAndScaling: 'Retime and Scaling', retimeProcess: 'Retime process', retimeProcesses: { nearest: 'Nearest', frame_blend: 'Frame Blend', optical_flow: 'Optical Flow' },
        /** Stabilization of the Video tab (Reference Manual 20, pp. 633–634 and 1064–1065). Its Zoom is `zoom`. */
        stabilization: 'Stabilization', stabilizeMethod: 'Method',
        stabilizeMethods: { perspective: 'Perspective', similarity: 'Similarity', translation: 'Translation' },
        lockZoomLimit: 'Zoom is capped at 2×. Large motions can leave visible edges.',
        cameraLock: 'Camera Lock', croppingRatio: 'Cropping Ratio', smooth: 'Smooth', strength: 'Strength',
        stabilize: 'Stabilize', stopStabilizing: 'Stop', resetStabilization: 'Reset Stabilization',
        zoom: 'Zoom', positionX: 'Position X', positionY: 'Position Y', rotation: 'Rotation angle', opacity: 'Opacity',
        fadeIn: 'Fade in (frames)', fadeOut: 'Fade out (frames)', volume: 'Volume', pan: 'Pan',
        text: 'Text', size: 'Size', color: 'Color', align: 'Alignment', alignLeft: 'Align left', alignCenter: 'Align center', alignRight: 'Align right',
        titleSize: 'Text size', titleX: 'Text position X', titleY: 'Text position Y',
        /** The font of a title, and the bar over its text that styles the characters chosen in it. */
        font: 'Font', defaultFont: 'Default font', textStyle: 'Style of the selected text', bold: 'Bold', italic: 'Italic',
        textColor: 'Color of the selected text', sizeFactor: 'Size factor', clearStyle: 'Clear style',
        /** The Stroke, Drop Shadow and Background of a title, as DaVinci Resolve's Text inspector names them. */
        stroke: 'Stroke', strokeColor: 'Stroke color', strokeWidth: 'Stroke width',
        shadow: 'Drop Shadow', shadowColor: 'Shadow color', shadowX: 'Shadow offset X', shadowY: 'Shadow offset Y', shadowBlur: 'Shadow blur',
        background: 'Background', backgroundColor: 'Background color', backgroundPadding: 'Background padding', backgroundRadius: 'Corner radius',
        kind: 'Type', length: 'Duration (frames)', start: 'Start on edit', middle: 'Center on edit', end: 'End on edit', removeTransition: 'Delete transition',
        name: 'Name', resolution: 'Resolution', width: 'Width', height: 'Height', custom: 'Custom', frameRate: 'Frame rate', sampleRate: 'Audio sample rate',
        changeSpeed: 'Change clip speed', titleText: 'Title', useLongest: (frames: number) => frames === 1 ? 'Use 1 frame' : `Use ${frames} frames`,
        subtitle: 'Subtitle', cueStart: 'Start (frame)', removeCue: 'Delete subtitle',
        /**
         * The effects of a clip of picture in the Effects tab, which are nodes of its composition: the names that the Edit page
         * gives them (the Fusion page calls the 3D Keyer a Delta Keyer), and the button that opens the clip on the Fusion page.
         */
        effectKinds: { blur: 'Blur', mosaic: 'Mosaic', delta_keyer: '3D Keyer' }, openInFusion: 'Open in Fusion',
      },
      /** The Curve Editor of the Edit page, as DaVinci Resolve names its controls (Reference Manual 20, pp. 1119–1120). */
      curves: {
        title: 'Curve Editor', parameters: 'Parameters', graph: 'Curves', interpolation: 'Keyframe interpolation',
        linear: 'Linear', easeIn: 'Ease In', easeOut: 'Ease Out', easeInOut: 'Ease In and Out', hold: 'Hold',
        fit: 'Full Extent Zoom', copy: 'Copy Keyframes', paste: 'Paste Keyframes', close: 'Close Curve Editor',
      },
      /**
       * The on-screen Transform controls of the Edit page's timeline viewer and the motion path that they show, as DaVinci Resolve
       * names them (Reference Manual 20, pp. 1106–1108). Linear, in the menu of a point, is the Curve Editor's.
       */
      noProxy: 'No proxy needed', undoStep: 'Undo', redoStep: 'Redo', projectChange: 'Changed', historyEmpty: 'Undo only covers this time the project is open. There is nothing to undo or redo.', mediaStep: 'Media', timelineStep: 'Timeline', audioStep: 'Audio', colorStep: 'Color', photoStep: 'Photos', generalStep: 'Project', noVideoProxy: 'No video to proxy', rawProxy: 'Camera RAW uses developed previews',
      editInsert: 'Insert', editOverwrite: 'Overwrite', editReplace: 'Replace',
      mediaReplaced: 'The files have changed. Use the new files for these clips?', nestedSoundTools: 'Apply pitch, EQ and audio effects to the original clip inside the multicam timeline.',
      ungradedPhotos: 'Ungraded', allGrades: 'All', currentPhotoOnly: 'Only the current photo is affected', addPixelsFirst: 'Add a pixel layer in Layers to start painting.',
      loadingSource: 'Loading source…',
      retryPeople: 'Retry', ruleTextRequired: 'Enter text for each text rule.',
      removeUnused: 'Remove these unused items only?', multicamTimeline: 'Multicam',
      deleteCueHere: 'Delete subtitle', deleteTransitionHere: 'Delete transition',
      isolatedAngles: 'These angles do not overlap any other clip. Try syncing by sound.', missingAudioRanges: 'No synchronized audio',
      importSummary: 'Imported items · skipped files below', audioDropBlocked: 'Drop onto an unlocked audio track with a free insert slot.',
      skippedWriting: "Skipped cache entries still being written",
      lutExcluded: "The LUT excludes these corrections",
      lutEffects: "Effects",
      memoryReplace: "Replace the grade in this memory?",
      memoryStored: "Grade saved to memory",
      trackLocked: "Unlock the node before tracking.",
      resetWindows: "Reset all windows",
      autoPause: "Pause playback before applying Auto Color.",
      wipeChoose: "Select a still in the Gallery first.",
      wipeClip: "Choose a reference clip in the thumbnail menu first.",
      retryDisplay: "Retry",
      faceChooseConfirm: "Choosing a face again clears manual corrections and invalidates earlier tracking. Continue?",
      gradeNothing: "Copy a grade first.",
      invalidStudioNumber: "Enter a number or press Esc to cancel.",
      invalidStudioStart: "Enter a valid start timecode (HH:MM:SS:FF).",
      studioNumberReset: "Double-click to reset this value at the playhead. Other keyframes stay in place.",
      studioPowerRemove: "Deleting a PowerGrade album affects all projects.",
      studioApplyEffect: "Double-click or press Enter to apply at the playhead on the target track.",
      studioNoEffectTarget: "Choose an unlocked target track and position the playhead at a compatible edit point.",
      studioDelayCompensation: "Automatic delay compensation",
      studioReplaceCovered: "Replace the overlapping parts of the clips on this track?",
      studioDeleteVertex: "Alt-click or middle-click a point to remove it.",
      studioDeleteVertexMac: "⌥-click or middle-click a point to remove it.",
      studioNoClipMatch: "No clips match the current filters. Clear the filters to show all clips.",
      studioPasteRange: "Place the playhead inside this clip and leave enough room for all copied keys.",
      studioEmptyExport: "This timeline has no clips. Add media before exporting.",
      studioRenameTimeline: "Rename timeline",
      studioProjectLoading: "Loading the selected timeline…",
      studioVoiceReady: "Set up the voice service first.",
      studioVoiceText: "Enter the text to speak.",
      studioVoiceSource: "Select a saved voice, describe the voice, or choose a reference recording.",
      studioVoiceConfirm: "Confirm permission to use the reference voice first.",
      studioVoiceSeed: "Enter an integer seed within the displayed range.",
      studioNeedAudioTarget: "Select an unlocked audio clip on the timeline.",
      studioCaptureVoice: "Select the reference dialogue and capture its profile first.",
      syncBeforeMulti: "For multicam, select all camera originals and the recording together, then create a multicam clip directly.",
      angleTrackOff: "Angle track disabled",
      sameAngle: "Select shots from this angle",
      angleGradeHint: "Grading applies to each cut. It stays on the cut when you switch angles.",
      openTimelineHint: "Load a timeline first",
      openMetersHint: "Turn on meters first",
      reloadMonitor: "Load this timeline in the monitor",
      dragAgent: "The agent edited the project during the drag. Please retry.",
      normalizeCount: "Select 1–256 audio clips on the timeline.",
      studioShortcuts: "Keyboard shortcuts",
      shortcutTransport: "Playback",
      shortcutTimeline: "Edit, Cut and Fairlight",
      shortcutGrade: "Color",
      shortcutPhotos: "Photos",
      keepGap: "Delete and leave a gap",
      closeGap: "Ripple delete",
      playKeys: "Play or pause",
      jklKeys: "Reverse / pause / forward",
      stepKeys: "Previous / next frame",
      edgeKeys: "Start / end",
      toolKeys: "Select / trim / blade",
      markKeys: "Set in / set out / clear marks",
      clipboardKeys: "Cut / copy / paste",
      historyKeys: "Undo / redo",
      clipKeysHelp: "Toggle clip / snapping / linked selection",
      retimeKeys: "Speed / retime controls",
      bladeKeys: "Split at the playhead",
      transitionKeys: "Video / audio transition",
      editPointKeys: "Previous / next edit point",
      selectKeys: "Select adjacent clips",
      lockKeys: "Lock video / audio tracks (1–8 individually, 9 for all)",
      sourceKeys: "Insert / overwrite / replace / place on top / append",
      highlightKeys: "Highlight / black and white",
      brushKeys: "Brush / eraser / spot healing / healing",
      brushSizeKeys: "Decrease / increase brush size",
      exchangeDetails: "Original message",
      noteEdlGap: "EDL leaves a gap for a disabled clip.",
      noteDip: "The dip becomes a dissolve of the same duration.",
      noteSpeed: "The clip is written at a single speed covering the same source range.",
      noteSourceCode: "Source timecode is unknown. Timing starts at zero and the file name identifies the reel.",
      noteEdlTrack: "EDL carries a single video track. Other tracks are omitted.",
      noteNoMarkers: "Timeline markers are omitted from this track export.",
      noteCrop: "Crop keyframes are omitted. The first crop setting is used.",
      noteCropSoft: "Crop softness is omitted.",
      notePan: "Audio pan is omitted.",
      noteSpeedLinear: "Variable speed is written as straight lines between speed points.",
      noteColorGap: "Final Cut uses a gap for solid colors or titles on audio tracks.",
      noteChapter: "Timeline markers become chapter markers.",
      noteMarkerColor: "Marker colors are omitted.",
      noteMusic: "Automatic ducking did not transfer. The fixed music level was retained.",
      noteSourceEnd: "Shortened at source end (frames)",
      noteHandles: "Shortened for available handles (frames)",
      noteMissing: "Optional file missing",
      noteSilence: "Silence detection was unavailable. Cuts follow word boundaries.",
      noteAnchor: "Anchor removed or range outside the film.",
      noteUnavailable: "Source unavailable",
      noteAgain: "Migrated again because the previous timeline was removed.",
      noteTranscript: "Kept the existing Studio transcript.",
      noteCommitted: "Migration completed with a warning.",
      refreshingMedia: "Refreshing media information…",
      askSyncBin: "Looking for synchronized media…",
      syncBinStart: "Create a timeline on the Edit page to see other cameras at the playhead.",
      poolReturn: "Back to Media Pool",
      syncReadError: "Could not read sync information.",
      duckApplied: "Ducking added",
      duckDeclined: "Kept the existing levels",
      automaticSave: "Auto-save",
      automaticSaveNote: "This project saves automatically. No manual save is needed.",
      downloadPage: "Open downloads",
      engineQuarantine: "Check whether antivirus software quarantined the engine. Expected location",
      clipboardUnsent: "The selected text could not be copied to the system clipboard.",
      cancelWaiting: "Stopping…",
      cancelNotSent: "The stop request failed. Please retry.",
      voiceAtStart: "The playhead was unavailable. The voiceover was placed at the start of the timeline.",
      panSeekFail: "Could not move the playhead to the In point.",
      stripCopied: "Settings copied",
      cacheCounts: "Files deleted",
      cacheVolume: "Current size",
      audioExited: "The engine stopped before analysis finished.",
      nodeMoved: "The node changed. The noise reduction settings were not applied.",
      jobStarting: "Starting…",
      maskReveal: "White reveals",
      maskHide: "Black hides",
      queueUnavailable: "Could not load the render queue.",
      standardsUnavailable: "Could not load loudness standards. Reopen Deliver to retry.",
      queueFilesWritten: "{n} files written",
      scienceHint: "DaVinci YRGB suits most standard videos. Changing color science can change the look of existing grades.",
      drtHint: "Maps brightness between the source, working and display ranges.",
      rolloffHint: "Sets the brightness where saturation starts to decrease in highlights.",
      rateControlHint: "Use quality to prioritize detail, or bitrate to control file size.",
      profileHint: "The profile determines which playback devices can decode this file.",
      modelDiskHint: "Required including reserve · {need} / Available · {free}",
      busDefaultName: "Bus {n}",
      versionDefaultName: "Version {n}",
      versionRemoveConfirm: "Delete version “{name}”?",
      busUsedBy: "Remove references from {names} before deleting this bus.",
      discardDownload: "Cancel and discard the partial file",
      curveWheels: "Mouse wheel zooms time. Shift pans. Alt zooms values.",
      curveWheelsMac: "Mouse wheel zooms time. ⇧ pans. ⌥ zooms values.",
      sceneThresholdRange: "Enter a number from 0 to 1.",
      toggleSelectedNodes: "Enable or disable selected nodes",
      confirmPhotoReset: "Reset {name} for {n} photo(s)?",
      fusionNoControls: "This node has no settings that support keyframes.",
      fusionDisconnected: "This node does not feed MediaOut. Press 1 to view it, or connect it to the output using Merge.",
      fusionLoop: "This connection would create a loop in the composition.",
      fusionSourceFrame: "Source frame",
      clipPanStereoOnly: "Clip pan needs a stereo track. For other formats use the track panner.",
      soundUnderrun: "Source audio was late on {n} reads. Some samples played as silence.",
      soundShort: "The mix fell behind on {n} device requests.",
      viewerOutputError: "The viewer could not display this frame.",
      viewerStalled: "The viewer is waiting for the graphics device.",
      immediatePanel: 'Changes here take effect immediately. Cancel only discards unsaved settings.', removeWindow: 'Delete window',
      motionPath: { needsKeys: 'Select one video clip with position keyframes', controls: 'Transform controls', point: 'Motion path point', smooth: 'Smooth' },
      /** DaVinci Resolve's Change Clip Speed. */
      speed: { title: 'Change clip speed', percent: 'Speed', reverse: 'Reverse speed', ripple: 'Ripple sequence', duration: 'Duration', apply: 'Change' },
      /** The effects library, as DaVinci Resolve's toolbox. */
      effects: { title: 'Effects library', videoTransitions: 'Video transitions', audioTransitions: 'Audio transitions', titles: 'Titles', generators: 'Generators', text: 'Text' },
      pool: 'Media pool',
      import: 'Import',
      /** A rate of frames as an editor writes it: 25, 29.97. */
      fps: (rate: string) => `${rate} fps`,
      bits: (bits: number) => `${bits}-bit`,
      audioOnly: 'Audio only',
      proxy: {
        queued: 'Proxy queued',
        making: (percent: number) => `Making proxy ${percent}%`,
        ready: 'Proxy ready',
        failed: 'Proxy failed',
      },
      // Media of camera raw that cannot be read now, by its state (`raw.status`).
      raw: { needs_plugin: 'Plugin needed', plugin_failed: 'Plugin failed', unreadable: 'Unreadable', silent: 'No sound' },
      // The Camera Raw palette of the Color page and the Camera Raw panel of the Project Settings (Reference Manual 20, pp. 166, 3052–3057).
      cameraRaw: {
        title: 'Camera Raw', setAt: 'Set at', settings: 'Settings',
        targets: { clip: 'This clip', media: 'All clips of this media', project: 'Project default' },
        levels: { clip: 'Clip', media: 'Media', project: 'Project', file: 'File' },
        reset: 'Reset', useSettings: 'Use Settings', decodeQuality: 'Decode Quality', automatic: 'Automatic',
        tiers: { full: 'Full', half: 'Half', quarter: 'Quarter', eighth: 'Eighth' },
        stored: 'Stored settings', defaults: 'Project defaults', sidecars: 'Write sidecar files',
        proresRaw: 'Read ProRes RAW', proresRawName: 'ProRes RAW (FFmpeg decoder)',
        cinemaDngName: 'CinemaDNG (LibRaw decoder)', cameraRawName: 'Camera raw (LibRaw decoder)',
        plugins: 'Plugins', rescan: 'Rescan', start: 'Load plugin settings',
        columns: { id: 'ID', name: 'Name', version: 'Version', state: 'State', problem: 'Problem' },
        states: { installed: 'Installed', starting: 'Starting', running: 'Running', failed: 'Failed', unusable: 'Unusable', stopped: 'Stopped' },
        camera: 'Camera', metadata: 'Camera metadata',
        missingFrames: 'Missing frames', soundFile: 'Sound file',
        resetAll: 'Reset All',
      },
      makeAgain: 'Make again',
      makeProxyAgain: 'Make the proxy again',
      nothingLoaded: 'Nothing loaded',
      hideConversation: 'Hide the conversation',
      showConversation: 'Show the conversation',
      /** The name of the key, beside what it does. */
      space: 'Space',
      play: 'Play',
      pause: 'Pause',
      back: 'Previous frame',
      forward: 'Next frame',
      position: 'Position',
      useProxies: 'Use proxies',
      source: { proxy: 'Proxy', original: 'Original', mixed: 'Mixed' },
      sound: { on: 'Sound on', off: 'Sound off', unavailable: 'Sound unavailable', none: 'No sound' },
      retry: 'Try again',
    },

    confirmFullAccess: 'Allow full access?',
    confirmWrite: 'Let Clavilux change files?',
    allowFullAccess: 'Allow full access',
    allowWrite: 'Allow changes',
    openLinkTitle: 'Open this link?',
    openLink: 'Open it',
  },

  /** Sentences that explain: under a field, in an empty place, while something is waited for. */
  hint: {
    workflows: workflowsHintsEn,
    talk: talkHintsEn,
    /** What is said of the tools of a task beside its conversation, as `label.work` names them. */
    work: {
      spent: 'About what the requests of this task cost, by the prices that Clavilux knows. The bill of the service is what counts.',
      videoTools: {
        about: 'The agent of a project then edits the project of the studio with tools of its own, as you do on its pages. '
          + 'A chat never has them.',
        restart: 'The service of the project has them from its next start.',
      },
      plan: 'In plan mode the agent reads and plans, and changes no file and runs no command. Press again to leave it.',
      exportTask: 'Write this conversation into a page of HTML, in the folder of exports of Clavilux.',
      incomplete: 'Task did not complete',
      tokenLimit: 'Reached the token limit',
      missingTask: 'Enter a name, a project folder, a prompt and a valid schedule.',
      servicesFailed: 'Failed to load services',
      loadingServices: 'Opening services…',
      runSaved: 'Run the saved workflow',
      blockedTask: 'Approval required. The action was blocked.',
      noCheckpoint: 'No checkpoint was saved for this turn.',
      leaveWork: 'Leaving will interrupt active work or discard unsaved drafts.',
      videoContext: 'Enabling these tools can add about 50,000 tokens of tool definitions to the model context.',
      restartWork: 'Restarting the service stops running workflows. You can resume them later.',
      agentWork: 'An agent or command is running.',
      aiWork: 'AI job in progress.',
      rewindScope: 'The Studio video project is not restored.',
      exportWork: 'Export in progress.',
      draftWork: 'Some drafts or attachments could not be saved.',
      missingFills: 'Export finished with missing Object Removal data. Run Scene Analysis again for these clips.',
      saveFailed: 'Changes are not saved. Keep the project open and retry saving.',
      offlineMedia: 'Media offline.',
      replaceExports: 'Replace existing output and partial files for all selected jobs?',
      rewindBackAsk: 'Undo the last file restore? These files may include your own edits and changes from other tasks.',
      rewindAsk: (turn: number) => `Restore the files below to before turn ${turn}? This also replaces or removes changes you and other tasks made. Ignored files, nested repositories and excluded media are not restored.`,
      scheduled: (name: string) => `The task ${name} ran.`,
      schedules: {
        about: 'Tasks run only while a project is open, in a conversation of its own, and changes the files of its folder only. '
          + 'Nobody is asked anything while it runs, so a call that needs a yes does not run.',
        none: 'There are no tasks yet.',
        failed: 'The tasks could not be changed.',
        removeAsk: (name: string) => `Remove the task ${name}? It does not run again.`,
        editing: (name: string) => `The form holds the task ${name}. Saving it changes the task.`,
        running: 'The task is running already.',
        unknown: 'There is no such task any more.',
        runFailed: 'The task could not be started.',
        runHere: 'A task is run at once from an open project.',
      },
      worktrees: {
        about: 'A worktree is a copy of the project on a branch of its own. A task there changes none of your files until it is merged.',
        mergeAsk: (name: string) => `Merge the work of ${name} into the project, and remove its worktree? Your files change where its work changed them.`,
        removeAsk: (name: string) => `Remove the worktree ${name}, and drop its work? What was done there cannot be had back.`,
        failed: 'The worktree could not be changed.',
      },
      groups: {
        none: 'The bot has not been asked in a group yet.',
        empty: 'The memory is empty.',
        forgetAsk: (group: string) => `Forget what the assistant remembers of ${group}? It cannot be had back.`,
        failed: 'The groups could not be changed.',
      },
    },

    /**
     * The keys that start a new line and that send at once are given as the system writes them: Shift+Enter and Ctrl+Enter, or
     * ⇧Enter and ⌘Enter on a Mac.
     */
    keysIdle: (newLine: string) => `Enter sends. ${newLine} starts a new line. A slash opens the commands.`,
    keysRunning: (sendNow: string) => `What you send with ${sendNow} is read as soon as running commands finish, and with Enter at the next step. Esc, pressed twice, stops the turn.`,
    escAgain: 'Press Esc once more to stop the turn.',
    returned: 'What you had sent was not read. It is back in the field.',
    confirmLeave: 'Clavilux is still at work on this task. Leaving it stops the turn.',
    unsavedSettings: 'Some settings were changed and not saved. Closed now, they stay as they were.',
    stillCancelled: (n: number) => `Import stopped. ${n} ${n === 1 ? 'still' : 'stills'} added.`,
    idlePlan: 'Wait for this turn to finish before leaving plan mode.',
    petDescription: { moon: 'A little crescent moon.', cat: 'A little cat to keep you company.', star: 'A little shining star.' },
    sessionBusy: 'Close this task in the other window or terminal, then try again.',
    serviceFault: 'The service encountered an internal error. Open the log for details.',
    keyError: (kind: string): string => {
      switch (kind) {
        case 'not_a_key': return 'Enter a key with visible ASCII characters and no spaces.';
        case 'choice_unreadable': return 'Cannot read the saved settings. Check the configuration file.';
        case 'keyring_refused': return 'The system keyring refused the key. Unlock it and try again.';
        case 'setup_busy': return 'Another window is saving settings. Try again shortly.';
        case 'write_failed': return 'Cannot save settings. Check disk space and write permissions.';
        default: return 'Check the service, model and address, then try again.';
      }
    },
    setupFailure: (code: string): string => {
      switch (code) {
        case 'REFUSED': return 'The platform refused access. Check the credentials and bot permissions.';
        case 'NOT_LONG': return 'Enable long connections for incoming messages, then try again.';
        case 'UNREACHABLE':
        case 'TIMEOUT': return 'Cannot reach the platform. Check your network and proxy settings.';
        case 'RUNNING': return 'Stop the assistant before saving its settings.';
        case 'STORE': return 'Cannot save credentials. Check keyring access and configuration folder permissions.';
        default: return 'Cannot save assistant settings. Check the details and try again.';
      }
    },
    requestFailed: 'That did not go through.',
    commandsWhenIdle: 'A command waits until Clavilux is at rest.',
    starting: (folder: string) => `Starting Clavilux in ${folder}.`,
    stillStarting: 'It is still starting.',
    openingTask: 'Opening the task.',
    reading: (read: number, of: number) => `Read ${read} of ${of} events.`,
    compacting: 'Summing up earlier messages.',
    noTasks: 'No task yet in this project.',
    noMatch: 'No task matches.',
    emptyNoProject: 'Choose the folder that Clavilux is to work in.',
    justChat: 'A conversation that belongs to no project. Clavilux changes no file in it and runs no command.',
    moreSkills: (count: number) => (count === 1 ? 'And 1 more. /skills lists them all.' : `And ${count} more. /skills lists them all.`),
    replay: 'This is a replay of a recorded session. No model is asked for anything.',
    stats: (told: {
      turns: number; steps: number; speed: string | null; tokens: string; read: string; cached: string | null; written: string;
    }) => [
      `${told.turns === 1 ? '1 turn' : `${told.turns} turns`} and ${told.steps === 1 ? '1 step' : `${told.steps} steps`}.`,
      told.speed === null ? '' : `The model wrote ${told.speed} tokens a second on average, from when a request was made to when its answer was in.`,
      `${told.tokens} tokens in total: ${told.read} input${told.cached === null ? '' : `, ${told.cached} of them from the cache`}, and ${told.written} output.`,
    ].filter(Boolean).join(' '),
    trace: {
      empty: 'Nothing has happened in this task yet.',
      step: (told: { turn: number; step: number; took: string | null; calls: number; wrong: number; failed: number }) => [
        `Turn ${told.turn}, step ${told.step}.`,
        told.took === null ? 'The model has not answered yet.' : `The model took ${told.took}.`,
        told.failed > 0 ? `${told.failed === 1 ? 'A request' : `${told.failed} requests`} failed before.` : '',
        told.calls > 0 ? `${told.calls === 1 ? 'One call' : `${told.calls} calls`}${told.wrong > 0 ? `, ${told.wrong} of them went wrong` : ''}.` : '',
      ].filter(Boolean).join(' '),
    },
    taskStopped: 'This task has stopped and takes nothing more. Start Clavilux again to go on with it.',
    serviceEnded: 'The service process has ended.',
    serviceNotStarted: 'The service process could not be started.',
    tellMe: 'Only while this window is in the background.',
    loginItem: 'Feishu, WeCom and QQ assistants that were running when Clavilux last quit start with it. A click on the icon in the '
      + 'tray opens the window.',
    loginItemMac: 'Feishu, WeCom and QQ assistants that were running when Clavilux last quit start with it. The window opens from '
      + 'its icon in the menu bar or in the Dock.',
    loginItemApproval: 'macOS does not open it at login yet: allow Clavilux in System Settings, under General, Login Items.',

    consentRun: 'Clavilux wants to run this command.',
    consentWrite: 'Clavilux wants to change this file.',
    consentOther: (tool: string) => `Clavilux wants to use ${tool}.`,
    /** What Clavilux wants to do on GitHub, in its name of the user. */
    consentGitHub: {
      clone: 'Clavilux wants to clone a repository from GitHub.',
      push: 'Clavilux wants to push a branch to GitHub.',
      pullRequest: 'Clavilux wants to open a pull request on GitHub.',
      comment: 'Clavilux wants to write a comment on GitHub.',
    },
    consentWaiting: 'Clavilux waits for your answer.',
    consentSent: 'Your answer is on its way.',
    afterNo: 'It was not done. You can tell Clavilux how to go about it instead.',
    /**
     * What a longer yes covers. The service process keeps it in mind, and that
     * process ends when the project is closed.
     */
    scope: {
      thisCommand: 'Not asking again holds for this command, word for word, in this task, until the project is closed.',
      anyCall: (tool: string) =>
        `Not asking again holds for every call of ${tool} in this task, until the project is closed.`,
      onTarget: (tool: string, target: string) =>
        `Not asking again holds for ${tool} on ${target} in this task, until the project is closed.`,
      other: 'Not asking again holds for the same call in this task, until the project is closed.',
    },

    saveEdit: 'Save', cancelEdit: 'Cancel',
    unavailableFile: 'Some files could not be attached. Use the file picker for local files or paste a supported image.',
    modelCommand: 'Show or switch the current model.', effortCommand: 'Show or change the reasoning effort.',
    zoomWindow: 'Window zoom', exportDone: 'Export finished', exportFailed: 'Export failed',
    assistantLanguage: 'Restart the assistant to apply language changes. Assistants support English and Chinese.',
    projectScript: 'Project scripts cannot choose a model. Save for all projects to keep the model selection.', invalidWorkflow: 'Could not load workflow',
    mergeIgnored: 'Removing the worktree also deletes Git-ignored files inside it.', needModel: 'Enter the model name. After entering a key, use Check to list available models.',
    localOllama: 'Ollama on this machine', localLmStudio: 'LM Studio on this machine',
    vcRuntime: 'On Windows, install or repair Microsoft Visual C++ Redistributable (x64), then restart Clavilux.', invalidPet: 'Could not load pet',
    showExport: 'Show in folder',
    undoFilesDone: 'Previous files restored.',
    filesRestored: 'Files restored. The conversation still contains the later messages. Check the files before continuing.',
    filesSame: 'The files already match the checkpoint.',
    undoFiles: 'Undo file restore',
    compacted: 'Conversation compacted',
    notCompacted: 'Conversation unchanged',
    omittedMessages: 'Messages omitted from the summary',
    compactAction: 'Check the model connection and try /compact again.',
    overwriteVoice: 'Placing this voiceover on an existing track replaces overlapping audio. Continue?',
    videoOn: 'On', videoOff: 'Off',
    startVideo: 'Edit videos and photos in Studio. To let the agent edit too, open a project and enable Video tools in Settings. They are off by default.',
    openForPermissions: 'Open a project to change permissions.',
    accessScope: 'Web search and retrieval can send queries and URLs without approval. To stop desktop control, move the pointer to the top left of the primary display.',
    mergeWorktree: 'Merge this worktree into the parent checkout?',
    clonePermission: 'Only clone your own voice or the voice of a speaker who has given permission.',
    taskGrants: 'Remembered approvals in this task',
    revokeGrants: 'Revoke all',
    concurrent: 'Other active tasks in this folder',
    risks: { delete: 'Deletion', network: 'Network use', outside_workspace: 'Outside the project' },
    workflowLimits: 'The spend cap applies to this run and its resumes. The task cap covers all runs in the task. The token limit applies to models without prices.',
    permissionScope: 'Changes apply to this task only. New tasks use the default permissions.',
    resumeInTask: 'Open the original task to resume',
    configureMcp: 'MCP servers are configured in the patch section of ~/.clavilux/config.yml (or config.yml under CLAVILUX_HOME) with the clavilux.mcp.server plugin.',
    settingsWhenIdle: 'The model and the permissions can be changed when Clavilux is at rest.',
    reasoningLanguage: 'The model is asked to reason in it from the next turn on, in every conversation.',
    confirmFullAccess: 'Full access allows commands, GitHub pushes, pull requests, comments, MCP calls and desktop control without routine approval. Explicit deny and ask rules still apply.',
    confirmWrite: 'Clavilux will be able to change the files of this project. It still asks before it runs a command.',
    openLink: 'It was written in the conversation. It opens in your browser.',
    commandsList: 'A command is carried out by Clavilux itself. The model does not see it.',
    connectedService: 'Connected to the service process that runs in this folder.',
    contextOf: (used: string, window: string) => `${used} of ${window} tokens in the last request.`,
    contextUnknown: (used: string) => `${used} tokens in the last request.`,
    noToolsYet: 'The tools are known once the first request is made.',
    noChanges: 'No file was changed in this task.',
    about: (version: string, protocol: number) => `Clavilux ${version}, protocol ${protocol}.`,
    logKept: 'What goes wrong in the service process is written to a log on this computer.',
    ownLicence: 'Clavilux is under the MIT license, its icon and its opening included.',
    licencesKept: 'This folder contains the application licenses. Engine notices are in the adjacent engine/licenses folder.',

    /** Newer versions of the application. */
    updates: {
      version: (version: string) => `Desktop application ${version}.`,
      fromSource: 'Run from source, the application does not look for newer versions.',
      asking: 'Asking GitHub for the newest version.',
      newer: (version: string) => `Clavilux ${version} is out.`,
      newest: 'This is the newest version.',
      failed: {
        network: 'GitHub could not be reached.',
        busy: 'GitHub turned the question away for now. Try again in a while.',
        unreadable: 'No list of releases came from GitHub.',
      },
      sent: 'The check asks GitHub for the list of releases of Clavilux, and sends nothing else.',
    },
    pet: {
      about: 'The pet stands over the other windows. A click on it brings Clavilux back, and it can be dragged where it suits you.',
      stateFile: (file: string) => `While Clavilux works here, the state of the task and the name of a tool are written to ${file}, and a pet program of your own can follow it. Nothing of the conversation is written.`,
      own: 'A pet of your own is a folder with pet.json and a sheet of frames, in the layout of the pets of Codex. Put it in the folder, and it can be chosen here.',
      none: 'No pet can be shown.',
    },
    /** The terms of the DirectX Shader Compiler that the engine brings on Windows, as `label.dxc` names them. */
    dxc: {
      ask: 'The engine of Clavilux comes with the DirectX Shader Compiler of Microsoft, which it can use to compile its shaders. '
        + 'The terms of Microsoft for it are below, and the engine uses it only if you accept them. '
        + 'If you decline, the engine compiles its shaders with FXC, which is part of the system, and works as before.',
      about: 'Without it the engine compiles its shaders with FXC, which is part of the system. You can change this at any time.',
      restart: 'A change applies the next time the engine starts.',
      unreadable: 'The terms could not be read, so the engine compiles its shaders with FXC.',
    },
    /** The themes of the user's own. */
    themeEditor: {
      about: 'A custom theme names Moonveil or Moonwhite as its base, and the colors it changes in hex. It is a file in the themes folder, and can be shared.',
      removeAsk: (name: string) => `“${name}” will be moved to the Recycle Bin. You can restore it from there.`,
      /** On a Mac, whose Trash is the Recycle Bin of Windows: the words are the same in English, and not in every language. */
      removeAskMac: (name: string) => `“${name}” will be moved to the Trash. You can restore it from there.`,
      imported: (name: string) => `“${name}” was imported.`,
      unknownKeys: (keys: string) => `Left out, as no theme has a color of that name: ${keys}.`,
      badValues: (keys: string) => `Left out, as they are not written in hex: ${keys}.`,
      notATheme: 'That file cannot be used as a theme.',
      faults: {
        filename: 'Use 1–64 lowercase letters, digits or hyphens before .json.',
        json: 'The file is not JSON that can be read.',
        version: 'The file does not say that its clavilux-theme is 1.',
        base: 'Its base is neither moonveil nor moonwhite.',
        name: 'Its name is missing, or longer than 60 characters.',
        colors: 'Its colors are not written one by one under their names.',
        size: 'The file is larger than 64 KB.',
        unreadable: 'The file cannot be read.',
      },
      hexOnly: 'Write a color as #rgb, #rrggbb or #rrggbbaa.',
      nameRule: 'A name has 1 to 60 characters.',
      contrastFine: 'All text stands out enough on its surface.',
      contrastNote: 'Text that stands out too little is only pointed out: the theme can be used all the same.',
      contrast: (text: string, on: string, over: string | null, has: string, needs: string) => (over
        ? `${text} on ${on} over ${over}: ${has} to 1, where ${needs} to 1 is needed.`
        : `${text} on ${on}: ${has} to 1, where ${needs} to 1 is needed.`),
    },
    openingUnavailable: 'The opening cannot be played.',

    /** The window in which a service is chosen and its key is given. */
    key: {
      lead: 'Which service the model comes from, and the key for it.',
      reading: 'Reading what is set up.',
      unavailable: 'Services are set up here when the application runs the service itself, not a replay.',
      ownName: 'A name of your own. It begins with a small letter and goes on with small letters, digits, - and _, '
        + '32 characters at most.',
      ownAddress: 'Where the service is, such as https://api.example.com/v1.',
      modelName: 'The name of the model, as the service has it.',
      windowSize: 'How many tokens the model takes. It may be left empty.',
      notNeeded: 'This service asks for no key.',
      fromVariable: (variable: string) =>
        `The key of this service comes from the variable ${variable}, which goes before a stored key.`,
      stored: 'A key is stored for this service. Leave the field empty to keep it.',
      storedElsewhere: 'A key is stored for this service, for another address than it has now. It is not sent to this address.',
      none: 'No key is there for this service yet.',
      whereItGoes: 'The key goes from this window to Clavilux, which keeps it in the keyring of the system. '
        + 'The window that shows the conversation never has it.',
      done: (service: string, model: string) => `Clavilux talks to ${service} now, with the model ${model}.`,
      inKeyring: 'The key is in the keyring of the system.',
      inFile: 'No keyring took the key. It lies in a file in the folder of Clavilux, as it is and not encrypted.',
      restart: 'New connections use these settings. An idle task reconnects automatically.',
      /** After a key alone was stored for the service that is chosen. */
      invalidAddress: 'Enter a full service URL starting with https:// or http://.',
      invalidSize: 'Enter a positive whole number of tokens, for example 32768.',
      invalidCredentials: 'Check that the app or bot ID and secret belong to the same app.',
      invalidModel: 'Enter a model name from this service.',
      invalidService: 'Check the service name and required fields.',
      invalidKey: 'Check the key for missing characters or spaces.',
      missingKey: 'No key is configured. Add a key before sending messages.',
      insecure: 'This service uses an unencrypted connection.',
      overrides: 'These environment variables can override saved settings',
      discard: 'Discard unsaved changes and close this window?',
      saving: 'Saving settings…',
      atOnce: 'Clavilux looks for the key with every request, so it needs no new start.',
      reached: (service: string, count: number) => (count === 1
        ? `${service} answered, and lists 1 model.`
        : `${service} answered, and lists ${count} models.`),
      noModels: (service: string) => `${service} answered, and lists no model.`,
      notListed: (model: string) => `${model} is not among the models that the service lists.`,
      likeAKey: 'This looks like a key, and not like the name of a model.',
      blankInKey: 'Enter a key with visible ASCII characters and no spaces.',
      failed: {
        network: 'The service could not be reached. See whether this computer is online, and that the proxy is on if there is one.',
        /** On macOS, of a service or a proxy on the local network. */
        local_network: 'The service or the proxy on the local network did not answer. The computer that it runs on may be off, or macOS '
          + 'may not let Clavilux use the local network: turn Clavilux on in System Settings, under Privacy & Security, Local Network.',
        timeout: 'The service did not answer in time. Try again in a moment.',
        key: 'The service does not take this key. See whether it was copied whole.',
        forbidden: 'The service takes the key and does not allow this: the account may have no money left, or the key no right to the models.',
        address: 'Nothing that serves models answers at this address. See whether it was written right.',
        busy: 'The service is busy. Try again in a moment.',
        unknown: 'The check did not succeed.',
      },
      notRunning: {
        ollama: 'Ollama does not answer on this computer. Start it, for instance with ollama serve, and check again.',
        lmstudio: 'LM Studio does not answer on this computer. Start its local server, and check again.',
        other: 'The service does not answer on this computer. Start it, and check again.',
      },
      forgetAsk: (service: string) => `Delete the key that is stored for ${service}? What else is set up for it stays.`,
      forgotten: (service: string) => `The key of ${service} was deleted.`,
      noneToForget: (service: string) => `No key was stored for ${service}.`,
    },

    /** How hard the model thinks. */
    effort: {
      /** What each level does, beneath its name. */
      notes: {
        default: 'As the service decides.',
        off: 'No thinking: the fastest answers.',
        low: 'A little thinking.',
        high: 'Thinks the task through.',
        max: 'The most thinking that the model does.',
        ultra: 'The most thinking, and subagents that share the work and review it. The slowest and most expensive, and only for this run.',
        /** Ultra, where the service is not told how much to think. */
        ultraTeam: 'Subagents that share the work and review it. The service is not asked to think harder. Only for this run.',
      },
      /** Before the levels: why none can be chosen now. */
      whenIdle: 'How hard the model thinks can be changed when Clavilux is at rest.',
      /** The level was changed for the service process, and the setup program did not store it. */
      notKept: 'The level of thinking is in use now, and could not be kept for the next start.',
    },

    /** The models of the service in use. */
    models: {
      asking: (service: string) => `Asking ${service} for its models.`,
      none: (service: string) => `${service} lists no model.`,
      noMatch: 'No model matches.',
      whenIdle: 'The model can be changed when Clavilux is at rest.',
      unavailable: 'The models of a service are listed where the application runs the service itself, not in a replay.',
      /** The model was changed for the service process, and the setup program did not store it. */
      notKept: 'The model is in use now, and could not be kept for the next start.',
      /** A model of another service is shown, and can be chosen. */
      switch: (service: string) => `Choosing a model of ${service} starts Clavilux again with ${service}, and the task goes on.`,
      /** The setup program did not store the service and the model that were chosen. */
      notSwitched: 'The service was not changed.',
      failed: {
        network: 'The service could not be reached. See whether this computer is online, and that the proxy is on if there is one.',
        /** On macOS, of a service or a proxy on the local network. */
        local_network: 'The service or the proxy on the local network did not answer. The computer that it runs on may be off, or macOS '
          + 'may not let Clavilux use the local network: turn Clavilux on in System Settings, under Privacy & Security, Local Network.',
        timeout: 'The service did not answer in time. Try again in a moment.',
        key: 'The service does not take the key that is set up for it.',
        forbidden: 'The service takes the key and does not let it list the models: the account may have no money left, or the key no right to them.',
        address: 'Nothing that serves models answers at the address of this service.',
        busy: 'The service is busy. Try again in a moment.',
        unknown: 'The models could not be listed.',
      },
      notRunning: {
        ollama: 'Ollama does not answer on this computer. Start it, for instance with ollama serve, and try again.',
        lmstudio: 'LM Studio does not answer on this computer. Start its local server, and try again.',
        other: 'The service does not answer on this computer. Start it, and try again.',
      },
    },

    /** The files that go with a message. */
    attachments: {
      picture: 'The model looks at a picture with its tool read, where its service takes pictures.',
      refused: {
        gone: (name: string) => `${name} is not there any more.`,
        notAFile: (name: string) => `${name} is a folder, and only files can be attached.`,
        tooBig: (name: string) => `${name} is larger than 25 MB.`,
        tooMany: (name: string) => `${name} was left out: ten files at most go with one message.`,
      },
      command: 'A command takes no files. They wait for the next message.',
      drop: 'Let go of the files to attach them.',
      /** The files could not be copied into the project. The message was kept back with them. */
      notKept: 'The files could not be kept in the project, so the message was not sent.',
    },

    /** The first steps on the first page. */
    start: {
      lead: 'A few steps, and Clavilux is ready to work.',
      noKey: (service: string) => `No key is set up for ${service} yet.`,
      github: 'Once you are signed in, Clavilux can work on your repositories, issues and pull requests. '
        + 'You can also sign in later in the settings.',
    },

    /** Signing in to GitHub, and who is signed in. */
    github: {
      lead: 'Once you are signed in, Clavilux can read repositories, issues, pull requests and checks in your name, '
        + 'clone and push, open pull requests and comment. It asks you before each push, pull request and comment, '
        + 'unless full access or a rule allows it.',
      checking: 'Asking who is signed in to GitHub.',
      asking: 'Asking GitHub for a code.',
      waiting: 'Clavilux waits until you have confirmed it in the browser.',
      expired: 'The code has run out.',
      signedIn: (login: string) => `Signed in to GitHub as @${login}.`,
      noRepositories: 'Clavilux reaches only the repositories that you choose for it on GitHub, and none is chosen yet.',
      moreRepositories: (count: number) => (count === 1 ? 'And 1 more.' : `And ${count} more.`),
      offline: 'GitHub could not be asked which repositories Clavilux may reach.',
      ended: 'The sign-in to GitHub has run out. Sign in again.',
      unavailable: 'Signing in to GitHub works where the application runs the service itself, and not in a replay.',
      unreadable: 'What this computer keeps of the sign-in to GitHub cannot be read.',
      statusFailed: 'Clavilux could not find out who is signed in to GitHub.',
      signOutAsk: (login: string) =>
        `Sign out of GitHub on this computer? Clavilux can then no longer act in the name of @${login}.`,
      signedOut: 'Signed out on this computer. The app keeps the right that you gave it until you take it back on GitHub.',
      signOutFailed: 'The sign-out did not go through.',
      failed: {
        unreachable: 'GitHub could not be reached. See whether this computer is online, and that the proxy is on if you use one.',
        timeout: 'GitHub did not answer in time. Try again in a moment.',
        busy: 'GitHub is busy. Try again in a moment.',
        expired: 'The code ran out before it was confirmed. Ask for a new one.',
        denied: 'The sign-in was turned down on GitHub.',
        rateLimited: 'GitHub asks Clavilux to wait before it asks again. The details say for how long.',
        unregistered: 'This build of Clavilux cannot sign in to GitHub yet.',
        store: 'The sign-in could not be kept on this computer.',
        ended: 'The sign-in stopped before it was done.',
        notStarted: 'The sign-in could not be started.',
        unknown: 'The sign-in did not go through.',
      },
    },

    /** The assistant in Feishu. */
    feishu: {
      lead: 'Talk to Clavilux in Feishu or Lark, through an app of your own on its open platform. The assistant answers '
        + 'you alone and reads the documents that are shared with the app. It runs no commands and changes none of your '
        + 'files: the files and skills that you send it are kept in a folder of its own.',
      reading: 'Asking how the assistant in Feishu is doing.',
      unavailable: 'The assistant in Feishu is set up here where the application runs the service itself, and not in a replay.',
      statusFailed: 'Clavilux could not find out how the assistant in Feishu is doing.',
      notRunning: 'The assistant is not running.',
      connecting: (platform: string) => `Connecting to ${platform}.`,
      reconnecting: (platform: string) => `${platform} cannot be reached just now. The assistant keeps trying.`,
      connected: (platform: string) => `Connected. The assistant answers you in ${platform}.`,
      trouble: 'Something did not go through lately.',
      pairNote: 'Whoever sends it first is the one whom the assistant answers. The code holds for 10 minutes. '
        + 'After that, a message to the bot makes a new one here.',
      pairNotHeard: 'No answer from the bot? In the developer console, see that events come through a persistent '
        + 'connection, that the event for receiving messages is added, and that a version of the app is released.',
      noCode: 'The code was given up on after too many wrong tries. Stop the assistant and start it again for a new one.',
      stopping: 'Stopping the assistant.',
      elsewhere: 'The assistant is running elsewhere on this computer, such as in a terminal, and must be stopped there.',
      withClavilux: 'While the assistant runs, closing the window keeps Clavilux in the tray, where the assistant goes on '
        + 'answering. Quit from the tray to stop both. If it runs when Clavilux quits, it starts again the next time.',
      /** On a Mac, where what stays is the icon in the menu bar and the one in the Dock, and ⌘Q quits. */
      withClaviluxMac: 'While the assistant runs, closing the window keeps Clavilux in the menu bar and the Dock, and the '
        + 'assistant goes on answering. Quit with ⌘Q or from the menu bar to stop both. If it runs when Clavilux quits, '
        + 'it starts again the next time.',
      writable: 'It can then make and change files in its own folder, and still runs no commands. A running assistant starts '
        + 'again for the change.',
      writableFailed: 'Whether the assistant may change files could not be changed.',
      folderFailed: 'The folder of the assistant could not be opened.',
      service: 'The assistant talks to the service that Clavilux uses when the assistant starts. After another service is '
        + 'chosen, stop the assistant and start it again.',
      ended: 'The assistant stopped.',
      lastError: 'The last run of the assistant did not end well.',
      startFailed: 'The assistant could not be started.',
      stopFailed: 'The assistant could not be stopped.',
      forgetAsk: (appId: string) => `Delete the app ${appId} on this computer? Its App Secret and whom the assistant answers `
        + 'are deleted, and an assistant that runs stops first. The app on the open platform stays as it is.',
      forgotten: 'The app was deleted on this computer.',
      forgetFailed: 'The app could not be deleted.',
      windowLead: 'An app that you made on the open platform of Feishu or Lark. Its App ID and App Secret are on its page of '
        + 'credentials.',
      appId: 'It begins with cli_.',
      appIdWrong: 'An App ID begins with cli_, followed by letters and digits.',
      secret: 'The App Secret goes from this window to Clavilux, which keeps it in the keyring of the system. '
        + 'The window that shows the conversation never has it.',
      secretAgain: 'The App Secret that is stored is not shown. Enter it again to store the app anew.',
      blankInSecret: 'An App Secret has no blank in it. See whether what was pasted brought more along.',
      wrongPlatform: (asked: string, other: string) => `${asked} does not know this app. An app that was made in the `
        + `developer console of ${other} is one of ${other}: choose ${other}, and store it again.`,
      done: (appId: string, platform: string) => `${platform} takes the app ${appId}, and it is stored.`,
      inKeyring: 'The App Secret is in the keyring of the system.',
      inFile: 'No keyring took the App Secret. It lies in a file in the folder of Clavilux, as it is and not encrypted.',
      steps: (platform: string) => [
        'In the developer console, make a custom app. Its App ID and App Secret are under Credentials & Basic Info.',
        'Under Add Features, add a bot.',
        'Under Permissions & Scopes, add the permissions below.',
        'Once the app is stored here, start the assistant in the settings.',
        'While the assistant runs, set the subscription mode under Events & Callbacks to a persistent connection, and add '
          + 'the event for receiving messages, im.message.receive_v1.',
        'Under Version Management & Release, make a version and ask for its release, with yourself among those who may use it.',
        `Find the bot by its name in ${platform}, and send it the code in a direct message.`,
      ],
      scopes: 'The last three are for reading documents, and may be left out.',
    },

    /** How much money the account of the service in use has left. */
    balance: {
      reading: 'Asking the service how much money its account has left.',
      amount: (service: string, total: string, paid: string, given: string) =>
        `${service}: ${total} left, of which ${paid} paid in and ${given} given.`,
      none: (service: string) => `${service} names no money in its account.`,
      cannotPay: 'The account cannot pay for calls: top it up on the page of the service.',
      unsupported: (service: string) => `${service} does not tell a program how much money its account has left. `
        + 'See it on the page of the service.',
      failed: (service: string) => `${service} could not be asked how much money its account has left.`,
    },

    /** The assistant in WeCom. */
    wecom: {
      lead: 'Talk to Clavilux in WeCom, through a smart bot of your own. The assistant answers you alone, in a direct '
        + 'message with the bot. It runs no commands and changes none of your files: the files and skills that you send it are '
        + 'kept in a folder of its own. In a group, it answers whoever mentions the bot, in a conversation for each group, '
        + 'and only reads: it sees none of your files, skills or private instructions.',
      reading: 'Asking how the assistant in WeCom is doing.',
      unavailable: 'The assistant in WeCom is set up here where the application runs the service itself, and not in a replay.',
      statusFailed: 'Clavilux could not find out how the assistant in WeCom is doing.',
      notRunning: 'The assistant is not running.',
      connecting: (platform: string) => `Connecting to ${platform}.`,
      reconnecting: (platform: string) => `${platform} cannot be reached just now. The assistant keeps trying.`,
      connected: (platform: string) => `Connected. The assistant answers you in ${platform}.`,
      trouble: 'Something did not go through lately.',
      pairNote: 'Whoever sends it first is the one whom the assistant answers. The code holds for 10 minutes. '
        + 'After that, a message to the bot makes a new one here.',
      pairNotHeard: 'No answer from the bot? In the admin console, see that the bot uses the API mode with a long connection, '
        + 'and not an address for callbacks.',
      noCode: 'The code was given up on after too many wrong tries. Stop the assistant and start it again for a new one.',
      stopping: 'Stopping the assistant.',
      elsewhere: 'The assistant is running elsewhere on this computer, such as in a terminal, and must be stopped there.',
      withClavilux: 'While the assistant runs, closing the window keeps Clavilux in the tray, where the assistant goes on '
        + 'answering. Quit from the tray to stop both. If it runs when Clavilux quits, it starts again the next time.',
      /** On a Mac, where what stays is the icon in the menu bar and the one in the Dock, and ⌘Q quits. */
      withClaviluxMac: 'While the assistant runs, closing the window keeps Clavilux in the menu bar and the Dock, and the '
        + 'assistant goes on answering. Quit with ⌘Q or from the menu bar to stop both. If it runs when Clavilux quits, '
        + 'it starts again the next time.',
      writable: 'It can then make and change files in its own folder, and still runs no commands. A running assistant starts '
        + 'again for the change.',
      writableFailed: 'Whether the assistant may change files could not be changed.',
      folderFailed: 'The folder of the assistant could not be opened.',
      service: 'The assistant talks to the service that Clavilux uses when the assistant starts. After another service is '
        + 'chosen, stop the assistant and start it again.',
      ended: 'The assistant stopped.',
      lastError: 'The last run of the assistant did not end well.',
      startFailed: 'The assistant could not be started.',
      stopFailed: 'The assistant could not be stopped.',
      forgetAsk: (botId: string) => `Delete the bot ${botId} on this computer? Its Secret and whom the assistant answers `
        + 'are deleted, and an assistant that runs stops first. The bot in WeCom stays as it is.',
      forgotten: 'The bot was deleted on this computer.',
      forgetFailed: 'The bot could not be deleted.',
      windowLead: 'A smart bot that you made in the admin console of WeCom. Once it uses the API mode with a long connection, '
        + 'its page shows its Bot ID and Secret.',
      botId: 'As the page of the bot shows it.',
      botIdWrong: 'A Bot ID is made of letters, digits and signs, with no blank in it.',
      secret: 'The Secret goes from this window to Clavilux, which keeps it in the keyring of the system. '
        + 'The window that shows the conversation never has it.',
      secretAgain: 'The Secret that is stored is not shown. Enter it again to store the bot anew.',
      blankInSecret: 'A Secret has no blank in it. See whether what was pasted brought more along.',
      done: (botId: string) => `WeCom takes the bot ${botId}, and it is stored.`,
      inKeyring: 'The Secret is in the keyring of the system.',
      inFile: 'No keyring took the Secret. It lies in a file in the folder of Clavilux, as it is and not encrypted.',
      steps: [
        'In the admin console of WeCom, make a smart bot.',
        'On the page of the bot, turn on the API mode and choose the long connection. The page then shows its Bot ID and Secret.',
        'Once the bot is stored here, start the assistant in the settings.',
        'Find the bot in WeCom, and send it the code in a direct message.',
      ],
    },

    /** The assistant in QQ. */
    qq: {
      lead: 'Chat with Clavilux in QQ, through a bot of your own. In a direct message it answers you alone; put it in '
        + 'a group, and it answers whoever mentions it there, in a conversation for each group. It answers quickly and '
        + 'thinks little, changes no file and runs no command, and in a group it sees none of your files or private instructions.',
      reading: 'Asking how the assistant in QQ is doing.',
      unavailable: 'The assistant in QQ is set up here where the application runs the service itself, and not in a replay.',
      statusFailed: 'Clavilux could not find out how the assistant in QQ is doing.',
      notRunning: 'The assistant is not running.',
      connecting: (platform: string) => `Connecting to ${platform}.`,
      reconnecting: (platform: string) => `${platform} cannot be reached just now. The assistant keeps trying.`,
      connected: (platform: string) => `Connected. The assistant answers you in ${platform}.`,
      trouble: 'Something did not go through lately.',
      pairNote: 'Whoever sends it first is the one whom the assistant answers in a direct message. The code holds for 10 minutes. '
        + 'After that, a message to the bot makes a new one here.',
      pairNotHeard: 'No answer from the bot? On the open platform, see that its events come by WebSocket, and that you are '
        + 'among the people who may use it while it is not public.',
      noCode: 'The code was given up on after too many wrong tries. Stop the assistant and start it again for a new one.',
      stopping: 'Stopping the assistant.',
      elsewhere: 'The assistant is running elsewhere on this computer, such as in a terminal, and must be stopped there.',
      withClavilux: 'While the assistant runs, closing the window keeps Clavilux in the tray, where the assistant goes on '
        + 'answering. Quit from the tray to stop both. If it runs when Clavilux quits, it starts again the next time.',
      /** On a Mac, where what stays is the icon in the menu bar and the one in the Dock, and ⌘Q quits. */
      withClaviluxMac: 'While the assistant runs, closing the window keeps Clavilux in the menu bar and the Dock, and the '
        + 'assistant goes on answering. Quit with ⌘Q or from the menu bar to stop both. If it runs when Clavilux quits, '
        + 'it starts again the next time.',
      folderFailed: 'The folder of the assistant could not be opened.',
      service: 'The assistant talks to the service that Clavilux uses when the assistant starts. After another service is '
        + 'chosen, stop the assistant and start it again.',
      ended: 'The assistant stopped.',
      lastError: 'The last run of the assistant did not end well.',
      startFailed: 'The assistant could not be started.',
      stopFailed: 'The assistant could not be stopped.',
      forgetAsk: (appId: string) => `Delete the bot ${appId} on this computer? Its AppSecret and whom the assistant answers `
        + 'are deleted, and an assistant that runs stops first. The bot in QQ stays as it is.',
      forgotten: 'The bot was deleted on this computer.',
      forgetFailed: 'The bot could not be deleted.',
      windowLead: 'A bot that you made on the open platform of QQ. Its development settings show its AppID and AppSecret. Saving checks the credentials and retrieves the gateway address. If IP restrictions apply, allow your current network.',
      appId: 'As the development settings of the bot show it.',
      appIdWrong: 'An AppID is made of letters, digits and signs, with no blank in it.',
      secret: 'The AppSecret goes from this window to Clavilux, which keeps it in the keyring of the system. '
        + 'The window that shows the conversation never has it.',
      secretAgain: 'The AppSecret that is stored is not shown. Enter it again to store the bot anew.',
      blankInSecret: 'An AppSecret has no blank in it. See whether what was pasted brought more along.',
      done: (appId: string) => `QQ takes the bot ${appId}, and it is stored.`,
      inKeyring: 'The AppSecret is in the keyring of the system.',
      inFile: 'No keyring took the AppSecret. It lies in a file in the folder of Clavilux, as it is and not encrypted.',
      steps: [
        'On the open platform of QQ, make a bot.',
        'In its development settings, have its events come by WebSocket. They show its AppID and AppSecret.',
        'Once the bot is stored here, start the assistant in the settings.',
        'Find the bot in QQ and send it the code in a direct message. Put it in a group, and anyone can mention it there.',
      ],
    },

    /** The model of an assistant and how hard it thinks. */
    assistantThinking: {
      note: 'What is left empty follows what holds for all. An assistant that runs starts again for a change.',
      failed: 'The model and the thinking of the assistant could not be changed.',
    },

    music: {
      about: 'It plays on repeat, through the opening and while you work.',
      kinds: 'MP3, WAV, M4A, OGG or FLAC, up to 100 MB. The file is kept on this computer.',
      problem: {
        cannotPlay: 'This file cannot be played. Choose another one.',
        cannotOpenKept: 'The music of the application folder cannot be opened. Choose another file.',
        wrongKind: 'Choose a file of one of these kinds: MP3, WAV, M4A, OGG, FLAC.',
        wrongSize: 'Choose a file that is not empty and no larger than 100 MB.',
        noKept: 'There is no music in the application folder. Choose a file.',
      },
      unkept: {
        cannotRead: 'What was chosen earlier cannot be read. A choice made now holds for this window only.',
        thisWindowOnly: 'This file plays in this window only. It could not be kept for the next start.',
        notCleared: 'The music was removed from this window. The kept copy could not be cleared, '
          + 'and may be back after the next start.',
        choiceNotKept: 'The music of the application folder plays in this window. The choice could not be kept.',
      },
    },

    /** What the application says of the credits and licences of what it is made with. */
    app: { credits: creditsHintsEn },

    /** What the studio says: in its viewer, under its tools, and when something did not work. */
    studio: {
      // The sentences of the panel of HDR Vivid of the Deliver page.
      vivid: vividHintsEn,
      // The sentences of the lens corrections of the Photo tab.
      lens: lensHintsEn,
      // The sentences of the tools, the layers, the AI, the beauty, the effects and the jobs of the Photo page.
      photoTools: photoToolsHintsEn,
      photoLayers: photoLayersHintsEn,
      photoAi: photoAiHintsEn,
      photoBeauty: photoBeautyHintsEn,
      photoEffects: photoEffectsHintsEn,
      photoJobs: photoJobsHintsEn,
      // The sentences of the AI features of video: of the jobs, and of each feature's windows, palettes and sections.
      videoAi: videoAiHintsEn,
      aiShell: aiShellHintsEn,
      transcript: transcriptHintsEn,
      subtitles: subtitlesHintsEn,
      scenes: scenesHintsEn,
      people: peopleHintsEn,
      editAi: editAiHintsEn,
      pictureAi: pictureAiHintsEn,
      magicMask: magicMaskHintsEn,
      colorAi: colorAiHintsEn,
      soundAi: soundAiHintsEn,
      fusionAi: fusionAiHintsEn,
      panAi: panAiHintsEn,
      voice: voiceHintsEn,
      // The Camera Raw palette of the Color page and the Camera Raw panel of the Project Settings.
      cameraRaw: {
        noClip: 'There is no clip at the playhead.',
        notRaw: 'The current clip is not camera raw.',
        photo: 'Photos are not developed as camera raw here.',
        asking: 'Asking the plugin what can be set.',
        unavailable: 'The plugin of this clip cannot be used now. Its stored settings are shown, and cannot be changed.',
        clip: 'A change is set on this clip alone.',
        media: 'A change is set for every clip of this media, and written into the sidecar file beside it.',
        project: 'A change is the default of every file that this plugin reads.',
        reset: 'Takes the setting away from where it is set, so that the value below it shows.',
        useSettings: 'Gives the selected clips that the same plugin reads the settings of this clip.',
        decode: 'The timeline monitor develops at the smallest size that is as large as the timeline, and an export at full size.',
        sidecars: 'When the settings of media change, the engine writes them into the sidecar file beside it. Changes that the agent makes are kept in the project only.',
        proresRaw: 'ProRes RAW is decoded by the FFmpeg decoder and developed by the engine. When this is off, its files are refused and its clips show nothing.',
        noPlugins: 'No plugins are installed.',
        notStarted: 'This plugin has not been started yet, so its settings are not known.',
        noSettings: 'This plugin has no settings to set.',
        photoNotRaw: 'This photo is not camera raw: its file is developed already, so there is nothing to set here.',
        photoUnreadable: 'What can be set of this raw file cannot be read now.',
        photoVersion: 'These settings are kept by the current version of the photo. What it does not set is developed as the file says.',
      },
      emptyBin: 'This bin is empty.', mediaUsed: 'This media is used on a timeline. Remove its clips first.', binUsed: 'This bin contains media or other bins. Move them out first.', mediaEditFailed: 'The media pool could not be changed.', thumbnailFailed: 'The thumbnail could not be read.',
      mediaPhoto: 'This media is used as a photo. Remove the photo first.',
      mediaVersion: 'A version of a photo starts from this media. Remove that version first.',
      mediaLive: 'This media plays as the live part of a photo. Take it off the photo first.',
      edit: {
        failed: "The edit could not be completed.",
        locked: "A track affected by this edit is locked.",
        ripple_blocked: "A clip on another track prevents this ripple edit.",
        no_room: "There is not enough room on the target track.",
        no_handles: "The source does not have enough frames for this edit.",
        "one_level": "Only a multicam clip can be nested here. Check its source tracks for nested clips.",
        "bus_cycle": "This route would feed the bus back into itself.",
        "bus_depth": "Use a route of at most six buses.",
        "too_many_inserts": "Remove an insert first. Each strip allows six.",
        "too_many_sends": "Remove a send first. Each strip allows ten.",
        "too_many_outputs": "Remove an output first. Each strip allows ten.",
        "has_transition": "Remove the transition on this clip first.",
        "not_adjacent": "Move the clips together so the end of the first meets the start of the next.",
        "cut_taken": "This cut already has a transition. Remove it before adding another.",
        "fade_at_transition": "Remove the transition at this cut before adding a fade.",
        "no_port": "Check the input and output ports of the selected nodes.",
        "input_taken": "Disconnect the existing link to this input first.",
        "channel_count": "Clips on this track have custom channel counts that conflict with the new format. Reset their channel settings first.",
        "unknown_bus": "This bus is no longer available. Choose another bus.",
        "unknown_vca": "This VCA is no longer available. Choose another VCA.",
        "unknown_group": "This track group is no longer available. Choose another group.",
        "order": "Include inserts, dynamics and EQ once each in the signal path.",
        "vca_cycle": "A VCA cannot control itself through another VCA.",
        "vca_depth": "Use at most six levels of VCAs.",
        "audio_settings": "Check the audio settings and their values.",
        "out_of_range:retimed": "Remove speed points first, or exclude volume when pasting attributes.",
        "automation_protected": "Turn off Safe or enable the automation categories you want to edit.",
        "stabilize_needed": "This clip has no motion analysis. Press Stabilize.",
        "stabilize_more": "Part of this clip is outside the analysis. Stabilize it again.",
        "speed_limited": "The next clip limited the new duration. Use ripple to move later clips.",
        "edit_limited": "The edit was limited to the available range.",
        "out_of_range:lane": "Check the automation points against the new range. Edit or clear the lane first.",
        "out_of_range:keys": "Use at least one key, in increasing frame order. Keep horizontal Bézier handles between 0 and 1.",
        "out_of_range:angle_track": "This angle has no track of the selected kind.",
        "out_of_range:angle_unchanged": "This camera angle is already active.",
        "out_of_range:track index": "Choose another track position within the timeline.",
        "out_of_range:width": "Choose an even width from 16 to 16384 pixels.",
        "out_of_range:height": "Choose an even height from 16 to 16384 pixels.",
        "out_of_range:media_width": "Media width must be positive.",
        "out_of_range:media_height": "Media height must be positive.",
        "out_of_range:rotation": "Use 0, 90, 180 or 270 degrees.",
        "out_of_range:speed": "Choose a speed from 0.01× to 100×.",
        "out_of_range:marker_place": "There is already a marker here.",
        "out_of_range:markers": "A timeline or clip can contain up to 4096 markers.",
        "out_of_range:reel": "Use a reel name of 1 to 255 characters.",
        "out_of_range:clip_name": "Use a clip name of 1 to 100 characters.",
        "out_of_range:gain_db": "Set gain between −96 and 24 dB.",
        "out_of_range:flatten": "Flattening requires plain media at normal speed and matching frame rates.",
        "nested_silent": "Nested audio is silent. Match both sample rates and use forward playback at normal speed.",
        "out_of_range:photo_frame": "Reduce the crop to the original picture before changing leg length.",
        "out_of_range:last_angle": "Keep at least one angle in the multicam clip.",
        "out_of_range:retime_unit": "Simplify the speed ratios and try again.",
        "out_of_range:speed_point": "Select a speed point after the first segment.",
        "bypass_warning": "Color bypass is on. Export still includes grades. Click to turn off bypass.",
        "finishing": "Finishing the output file…",
        "audio_preset_taken": "This processor already has a preset with that name.",
        "silent_audio": "These clips cannot play audio",
        "mix_failed": "The audio mix could not start",
        "angle_failed": "Unreadable camera angles",
        "bars_warning": "Fitting this frame adds black bars.",
        "queue_unreadable": "Cannot read the render queue. The file was left intact.",
        "scope_failed": "Cannot measure this scope",
        "no_picture": "No picture",
        "window_read_failed": "Cannot load window presets",
        "window_no_tracking": "Tracking and frame offsets are excluded from this preset.",
        "fair_no_copy": "Copy settings first",
        "fair_eq_bands": "Different numbers of EQ bands",
        "fair_auto_clipboard": "Pastes automation copied with this toolbar. For points copied in a lane, paste in a lane.",
        "fair_noise_range": "Use a noise-only range of up to 30 seconds.",
        "fair_noise_edited": "For many cuts, apply noise reduction to the track. Retimed clips and clips without handles may need time to learn the noise again.",
        "fair_fx_copied": "Effects copied",
        "flow_fallback": "Optical Flow unavailable. Frame Blend used.",
        "match_color_lighting": "Match Color page lighting",
        "removal_linear": "Fusion uses Linear blending. For an external clean plate, choose a frame of this clip. The Clean Plate input link is ignored.",
        "font_fallback": "Unavailable fonts will be substituted.",
        empty_range: "Choose a range containing at least one frame.",
        nothing_at: "There is no clip at this position.",
        no_track: "Choose a track for this media.",
        stale_revision: "The project changed during this edit; try again.",
        pending: "The edit before is still being applied; try again in a moment.",
        no_edit_point: "No two clips meet on a video track near the playhead.",
        no_edit_at_playhead: "No two clips meet at the playhead on the target tracks.",
        no_edit_chosen: "The selected clips meet no other clip.",
        missing: "An item used by this edit is no longer in the project.",
        taken: "Another item already uses this name.",
        out_of_list: "This position is outside the track list.",
        no_stream: "This media does not have the stream required by this track.",
        wrong_kind: "Move clips to a track of the same kind.",
        wrong_track: "This track cannot hold the selected item.",
        out_of_source: "The selected range extends beyond the source.",
        scale: "The source time could not be converted.",
        overlap: "Another clip occupies these frames.",
        cue_overlap: "Another subtitle occupies these frames.",
        copy_locked: "A copy would go on a locked track, so nothing was copied.",
        copy_no_track: "There is no track there for every copy, so nothing was copied.",
        move_no_track: "There is no track there for every clip and its linked clips, so nothing was moved.",
        subtitle_shown: "Another subtitle track is shown. A timeline shows one subtitle track at a time.",
        out_of_timeline: "A clip cannot start before the timeline.",
        no_timecode: "The source or the clip under the playhead has no source timecode.",
        no_match: "No frame of the source has the timecode under the playhead. Mark an In point on the source, or move the playhead.",
        no_overlap: "The source in sync does not overlap the clip under the playhead.",
        in_use: "This item is still used by the project.",
        too_large: "This edit exceeds the supported size.",
        out_of_range: "A setting is outside its allowed range.",
        zero_rate: "The frame rate must be greater than zero.",
        negative_duration: "The duration cannot be negative.",
        reserved: "This identifier is reserved.",
        ids_exhausted: "The project cannot create more identifiers.",
        dollar: "This item reference could not be resolved.",
        no_id: "The edit is missing an item reference.",
        not_absolute: "Choose a file with an absolute path.",
        not_a_proxy_path: "The proxy path is outside the project cache.",
        too_long: "The transition is longer than the available clip.",
        source: "The source cannot be changed by this edit.",
        cycle: "A bin cannot be placed inside itself.",
        nested: "A timeline cannot be shown inside itself.",
        not_empty: "The bin still contains items.",
        no_input: "That node has no such input.",
        no_output: "That node has no output to link from.",
        input_linked: "That input already has a link.",
        one_media_out: "A composition has exactly one MediaOut node.",
        loop: "This link would make the grade loop back on itself.",
        grouped: "A clip is still in this group. Take it out of the group first.",
        ungrouped: "This clip is not in a group.",
        params: "These settings do not fit this kind of node.",
        wrong_node: "This cannot be done with the selected node.",
        camera_raw: "The color space of camera raw media comes from its camera and cannot be set.",
        node_locked: "This node is locked. Unlock it to change its settings.",
        photo_node: "This node holds the sliders of the Photo tab. Change them on the Photo page.",
        unknown_space: "That color space or transform is not one that the engine knows.",
        inapplicable: "This setting does not apply to the current color management.",
        color_settings: "These color settings could not be read.",
      },
      timeline: { empty: 'Choose or create a timeline to begin editing.' },
      settings: {
        /** The key held to keep the window open is given as the system writes it: Alt, or ⌥ on a Mac. */
        applied: (alt: string) => `Changes are made when you click Save, as one step that can be undone. ${clickWith(alt)} Save to keep this window open.`,
        changedElsewhere: 'The settings of the project were changed elsewhere. What you have not changed here shows the new values.',
        folderAbsent: 'This folder does not exist yet.',
        folderFailed: 'The folder could not be opened.',
        noProject: 'Open the project in the studio to change its settings.',
        regrade: 'Changing this after grading has begun changes how every grade looks.',
        displayHdr: 'This is kept on this computer for every project. The viewers show HDR only where HDR is on in the display settings of Windows.',
        hdrOff: 'Windows has HDR off for the display of the viewer, so it shows SDR.',
        displayHdrMac: 'This is kept on this computer for every project. The viewers show an HDR picture in HDR only on a display that macOS shows HDR on (EDR).',
        hdrOffMac: 'The display of the viewer shows no HDR, so it shows SDR.',
        notYet: 'Not in effect yet: kept with the project, it does not change the picture in this version.',
        lutFolders: 'A LUT is looked for in these folders, in this order.',
      },
      loadSource: 'Double-click media in the media pool to see it here.',
      newTimeline: 'The timeline takes the size of the first video in the media pool, and its frame rate unless you choose another. It starts with one video track and one audio track. Once it has content, its frame rate is locked.',
      newTimelineFailed: 'The timeline could not be created.',
      inspectorEmpty: 'Select a clip on the timeline.',
      curvesEmpty: 'Select one video clip on the timeline to edit its keyframes.',
      inspector: {
        longest: (frames: number) => `The longest that fits is ${frames === 1 ? '1 frame' : `${frames} frames`}.`,
        rate: 'The frame rate is locked because the timeline has content. A new timeline can use another rate.',
        rateRefused: 'At this frame rate, a clip would run past the end of its media.',
        fadeAtTransition: 'A transition is at this edge, so a fade cannot be set here.',
        locked: 'These clips are on locked tracks. Unlock the track to change them.',
        speedMedia: 'Only clips of media can change speed.',
        speedRange: 'The speed is from 1% to 10000%.',
        library: 'Drag a transition onto an edit point on the timeline, or a title or a solid color onto a video track, where it overwrites 5 seconds.',
        addCue: 'Double-click empty space on a subtitle track to add a subtitle at the playhead, or right-click it and choose Add subtitle to add one where you clicked.',
        /** The effects of a clip of picture in the Effects tab: several clips selected, a clip that has none, and a composition with more nodes than its effects. */
        effectsOne: 'Select one clip to see its effects.',
        noEffects: 'This clip has no effects yet.',
        effectsComposition: 'This clip has a composition with more nodes than these effects. The Fusion page shows all of it.',
        /** The bar over the text of a title: what it works on, and why a change of it was not sent. */
        spans: 'Select characters in the text to style them.',
        spansFull: 'A title can have at most 256 styled parts of its text.',
        /**
         * The analysis of the stabilizer of a clip: how far it went (`{done}` frames of `{total}`), how it ended, where the picture
         * was lost (`{lost}` frames), a Method that needs a new analysis (`{method}`), and why the engine would not measure.
         */
        stabilize: {
          analysing: 'Analyzing: {done} of {total} frames.',
          done: 'Stabilized. Frames analyzed: {frames}.',
          lost: 'The picture was lost at {lost} of them, which keep the motion of the frame before.',
          stopped: 'Stabilizing stopped. Nothing was kept.',
          changed: 'Stabilizing stopped because the project changed. Nothing was kept.',
          again: 'Stabilize again to use {method}.',
          one: 'Select one clip to stabilize it.',
          failed: {
            untrackable: 'A title, a color, a still or a clip whose media is missing cannot be stabilized.',
            busy: 'Another track or analysis is running. Try again when it has ended.',
            stale_revision: 'The project changed. Try again.',
            target: 'This clip is no longer on the timeline.',
            missing_frame: 'A frame could not be read, so nothing was kept.',
            cannot_read: 'The media of this clip could not be read.',
            other: 'Stabilizing failed.',
          },
        },
      },
      render: {
        marks: 'Mark an In and an Out point on the timeline to export only the part between them.',
        codec: 'H.264 and HEVC use hardware encoding first. If it is unavailable, the system encoder may be slower. If both are unavailable, the export switches to ProRes in a .mov file.',
        subtitles: 'Each subtitle track checked, shown in the viewer or not, is saved beside the video as an SRT file.',
        running: 'An export is running. Wait for it to finish, or cancel it.',
        noTimeline: 'There is no timeline to export yet.',
        presetApplying: 'The preset is being worked out for this timeline.',
        presetCrop: 'This preset fills a picture of another shape than the timeline: the middle of the picture is kept, and the rest is cut away.',
        presetEnlarged: 'This preset makes the picture larger than the timeline is.',
        presetUnofficial: 'This platform publishes no upload specification. These are recommended values.',
        presetRefused: 'This preset cannot be used with this timeline.',
        done: 'The export is finished.',
        failed: 'The export failed.',
        cancelled: 'The export was canceled, and nothing was written.',
        stopped: 'The engine of the studio stopped during the export.',
        fallback: 'This computer has no hardware encoder for H.264 or HEVC, so the video was written as ProRes into a .mov file.',
        fallbackSystem: 'The graphics card has no encoder for this video, so Windows encoded it (Media Foundation). That is slower, and the file is the one you asked for.',
        /** On a Mac, where VideoToolbox encoded the video on the processor. */
        fallbackSystemMac: 'The graphics of this Mac cannot encode this video, so macOS encoded it on the processor (VideoToolbox). That is slower, and the file is in the format you asked for.',
        refused: {
          busy: 'Another export of this project is running, maybe one that the agent started. Try again when it has finished.',
          exists: 'Files that this export writes beside the video are there already, such as an SRT or a .mov file. Choose another name, or move them away.',
          output_busy: 'The output file is in use or cannot be replaced. Close it in other apps or choose another name.',
          part_exists: 'A partial file of an export that did not finish is there. Delete it, or choose another name.',
          source: 'That file is media of this project, and is not written over. Choose another name.',
          invalid: 'The engine did not take these settings.',
          other: 'The export could not start.',
        },
      },
      migration: {
        duck: "This old project lowered music while someone spoke. Choose whether to restore that behavior.",
        duckFailed: "Ducking was not completed. You can try again.",
        /** `names` are those of the first few of `count`; the rest are counted. */
        done: (names: readonly string[], count: number) => (count === 1
          ? `An old project became a timeline: ${names[0]}. Its files are kept as they were.`
          : `${count} old projects became timelines: ${names.join(', ')}${count > names.length ? `, and ${count - names.length} more` : ''}. Their files are kept as they were.`),
        failed: (count: number) => (count === 1
          ? 'An old project could not be migrated. Its files are untouched.'
          : `${count} old projects could not be migrated. Their files are untouched.`),
        checkFailed: 'The old projects in this folder could not be looked at.',
      },
      cutPage: {
        smartInsert: 'Inserts the source at the edit point nearest the playhead, which the timeline marks.',
        append: 'Puts the source after the last clip of the timeline.',
        rippleOverwrite: 'Replaces the clip at the playhead with the source, and moves what follows by the difference in length.',
        placeOnTop: 'Puts the source at the playhead on the first free track above.',
        sourceOverwrite: 'Puts the source on the first free track above the clip under the playhead, in sync with it by source timecode.',
        syncBin: 'Shows the media whose source timecode covers the clip under the playhead, in step with the timeline. Click one to load it into the viewer at the frame in sync.',
        syncBinNothing: 'There is no clip under the playhead to sync with.',
        syncBinNoTimecode: 'The clip under the playhead has no source timecode.',
        syncBinEmpty: 'No media in the pool has the source timecode under the playhead.',
        transition: 'Adds the transition at the edit point nearest the playhead.',
        emptyBin: 'This bin has no media for the source tape.',
        noTimeline: 'Create a timeline on the Edit page to begin.',
        /** Why an edit of the source cannot be pressed: the viewer has no source, which choosing a medium in the pool does not give it. */
        noSource: 'The viewer has no source yet: double-click a clip in the media pool to load it, or show the source tape.',
      },
      fusionPage: {
        noClip: 'There is no clip on a video track at the playhead. Move the playhead onto one to see its composition.',
        hiddenClip: 'The selected clip is on a disabled track. Enable the track to open its composition.',
        soundClip: 'An audio clip has no composition. Move the playhead onto a clip on a video track.',
        /** A clip shown with the composition that every clip begins with, which is not in the project yet. */
        first: 'This clip has no composition yet. Your first change makes one.',
        chooseNode: 'Select one node to see its settings.',
        noSettings: 'This node has no settings of its own.',
        noCurves: 'No setting has keyframes yet. Select a node to see the curves of its settings.',
        /** A Polygon of fewer than three points is a mask of nothing. */
        fewPoints: 'A polygon needs three points at least to be a mask.',
        /** What Whole Cells Only of a Mosaic does, said where the pointer rests on it. */
        wholeCells: 'Only the cells that the effect mask covers whole are shown as cells. With no effect mask linked, this changes nothing.',
        /** Paste or Duplicate that would give a composition more nodes than it may have. */
        tooManyNodes: 'A composition holds 256 nodes at most, so nothing was pasted.',
        /** Select Tool, where nothing that the editor adds is named as what was typed. */
        noTool: 'No tool matches what you typed.',
        /** What the Invert of the garbage matte of a Delta Keyer does, said where the pointer rests on it. */
        garbageInvert: 'Reads the garbage matte the other way round. With no garbage matte linked, this changes nothing.',
        /** A screen colour of a Delta Keyer that the engine refused: none of its channels is above the other two. */
        keyerScreen: 'The background color needs one channel above the other two, as a green or a blue has. A gray cannot be keyed.',
        /** Thresholds of a Delta Keyer that the engine refused: the lower one is above the upper one. */
        keyerThreshold: 'The low threshold cannot be above the high threshold.',
        /** A Tracker that has no patterns to place on the picture. */
        noTrackers: 'There are no trackers in this node yet. Add Tracker puts one in the middle of the picture.',
        /**
         * The tracking of the patterns of a Tracker: the frame of the timeline reached (`{timecode}`), how many frames of how many
         * are done and how many patterns were lost; how it ended, with where each pattern (`{name}`) was lost; and why the
         * engine would not track, by its reason.
         */
        track: {
          tracking: 'Tracking {timecode}: frame {done} of {total}. Patterns lost: {lost}.',
          done: 'Frames tracked: {frames}.',
          lostAt: '{name} was lost at {timecode}.',
          stopped: 'Tracking stopped. The frames already tracked are kept.',
          changed: 'Tracking stopped because the project changed. The frames already tracked are kept.',
          failed: {
            missing_frame: 'A frame could not be read. The frames already tracked are kept.',
            cannot_read: 'The media of this clip could not be read.',
            untrackable: 'A title, a color or a still has no frames to track.',
            frame: 'The playhead is outside the clip. Move it onto the clip to track from there.',
            busy: 'Another track is running. Try again when it has ended.',
            no_trackers: 'There is no pattern to track. Enable a pattern or add one.',
            stale_revision: 'The project changed. Try again.',
            target: 'This Tracker is no longer in the composition of the clip.',
            other: 'Tracking failed.',
          },
        },
        /** How the region of a Planar Tracker is drawn and changed on the viewer, with the key held as the system writes it: Alt, or ⌥ on a Mac. */
        planarRegion: (alt: string) => `Drag the points of the region in the viewer. Click a side of it to add a point there, and ${clickWith(alt)} a point to remove it.`,
        /** Settings of a Planar Tracker that the engine refused: its region, a corner of its Corner Pin, its reference frame. */
        planarRegionRange: 'The region needs 3 to 64 points, none of them far outside the picture.',
        planarCornersRange: 'A corner of the Corner Pin lies too far outside the picture.',
        planarReferenceRange: 'The reference frame is too far from the clip.',
        /**
         * The tracking of the region of a Planar Tracker: the frame of the timeline reached (`{timecode}`), how many frames of how
         * many are done, and how many frames the plane was lost at; how it ended; and why the engine would not track, by its reason,
         * where the words of the Tracker do not say it.
         */
        planarTrack: {
          tracking: 'Tracking {timecode}: frame {done} of {total}. Frames lost: {lost}.',
          done: 'Frames tracked: {frames}. Frames lost: {lost}.',
          failed: {
            region: 'The region cannot be tracked from here. It needs three points or more, an area of a pixel at least, and a part inside the picture.',
            no_features: 'The region holds nothing that can be followed at the playhead. Draw it over more detail, or track from another frame.',
            target: 'This Planar Tracker is no longer in the composition of the clip.',
            wrong_node: 'This node is not a Planar Tracker.',
          },
        },
      },
      colorPage: {
        /** The Color page as it grades photos (Resolve 21): what it does not offer for a photo, and why. */
        photos: {
          noPhotos: 'There are no photos in the project. Add them on the Photo page.',
          emptyAlbum: 'This album has no photos.',
          noPhoto: 'Choose a photo in the strip below to grade it.',
          notDrawn: 'The viewer cannot show this photo.',
          level: 'A photo has its own grade alone, with no group or timeline grade.',
          noKeyframes: 'A photo has no frames, so its grade has no keyframes.',
          noTracking: 'A photo has no frames, so its windows are not tracked.',
          windows: 'The windows of a photo are changed with these numbers. They are not drawn on the viewer yet.',
          noComparison: 'Wipes and split screens compare frames of the timeline. Compare a photo with its file or its versions on the Photo page.',
          noTimeline: 'A photo has no timeline.',
        },
        noClip: 'There is no clip at the playhead.',
        noClips: 'There are no clips on the video tracks shown.',
        noNodes: 'This grade has no nodes yet.',
        incomplete: 'The grade is off: a node is not connected.',
        gallery: {
          /** The key that grabs a still, as the system writes it: Ctrl+Alt+G, or ⌥⌘G on a Mac. */
          empty: (keys: string) => `There are no stills in this album. Press ${keys} to grab one.`,
          noneFound: 'No still here has a label like this.',
          failed: 'The Gallery could not be read.',
          deleted: (keys: string) => `Deleted. Press ${keys} in the Gallery to bring them back.`,
          confirmRemoveAlbum: 'The album will be removed with all its stills. This cannot be undone.',
          /** Why the engine refused a change of the Gallery, or of grades from it, by its reason. */
          refusals: {
            last_album: 'The last album cannot be removed.',
            exists: 'Files of these names are there already. Choose another name or place.',
            no_grade: 'This still holds no grade for the mode of the node editor.',
            not_a_still: 'This file cannot be read as a still.',
            missing: 'This still or album is not in the Gallery any more.',
            link: 'The folder of the Gallery is a link, so it is not used.',
            gallery: 'The folder of the Gallery could not be read or written.',
            write: 'The stills could not be written there.',
            not_loaded: 'Open a timeline in the viewer to grab a still.',
            draw: 'The frame could not be read from the viewer.',
          },
        },
        lutsFailed: 'The LUTs could not be listed.',
        ignoredLutKeywords: 'Ignored declarations (line numbers)',
        lutsTruncated: 'There are too many LUTs to list them all.',
        noLuts: 'No LUTs were found. Put .cube files in the folder of the project or in the LUT library, then refresh.',
        noLutsHere: 'There are no LUTs here.',
        noFavorites: 'Point at a LUT and click its star to add it to the favorites.',
        lutShadowed: 'A LUT of the same name in the folder of the project is used instead.',
        lutBroken: 'This LUT cannot be read, so it cannot be used.',
        missingLuts: 'These LUTs could not be read. The nodes that use them are graded without them.',
        palette: 'The controls of this palette come in a later version.',
        noCorrector: 'Choose a corrector node in the node editor to adjust it.',
        autoFlat: 'Auto Color found too little range in this frame to balance it.',
        /** The Tracker palette (pp. 3229–3238). */
        tracker: {
          noWindow: 'Select a window in the Window palette to track it.',
          tracking: (frame: number, done: number, total: number) => `Tracking frame ${frame} (${done} of ${total}).`,
          done: (frames: number, lost = 0) => `Tracked ${frames} ${frames === 1 ? 'frame' : 'frames'}.` + (lost > 0 ? ` Lost ${lost} frames. The window interpolates between tracked positions.` : ''),
          stopped: 'Tracking stopped. The frames already tracked are kept.',
          changed: 'Tracking stopped because the project changed.',
          copied: 'Track data copied. Select another window of this node and paste it.',
          failed: {
            no_features: 'Nothing inside the window can be tracked. Place it over a feature with detail.',
            no_points: 'Add a tracker first.',
            missing_frame: 'A frame could not be read. The frames already tracked are kept.',
            cannot_read: 'The media of this clip could not be read.',
            window_off: 'Enable this window before tracking.',
            draft: 'Finish drawing the curve before tracking.',
            frame_size: 'Reset tracking data recorded at a different frame size.',
            untrackable: 'This window cannot be tracked here. Only the windows of a video clip can be.',
            frame: 'The playhead is outside the clip.',
            busy: 'Another track is going on.',
            untracked: 'Only the windows of a video clip can be keyframed here.',
            nothing_to_paste: 'The copied window has no track data.',
            stale_revision: 'The project changed. Try again.',
            other: 'Tracking failed.',
          },
        },
        windowControls: {
          refused: 'Window controls are unavailable for this frame. Select the window again to retry.',
          /** An adjustment layer's windows under a liquify or reshape layer, which the engine does not draw or edit on the picture. */
          warped: 'A liquify or reshape layer above warps this adjustment layer, so its windows cannot be edited on the picture. Edit them here.',
          /** What a Curve's selected points take (RM20 p. 3195). */
          selectedPoints: 'Drag inside the box to move them, a corner to scale them, a side to stretch them, or just beside a corner to rotate them. Backspace deletes them; Esc deselects them.',
          /** On a Mac, where the key that deletes back is the Delete key, written ⌫. */
          selectedPointsMac: 'Drag inside the box to move them, a corner to scale them, a side to stretch them, or just beside a corner to rotate them. ⌫ deletes them; Esc deselects them.',
          /** Why a Polygon point was not added or deleted; nothing was changed. */
          topology: {
            maximum: 'A polygon window holds at most {most} points, so no point was added.',
            minimum: 'A polygon window keeps at least {least} points, so the point was not deleted.',
            minimumCurve: 'A closed curve window keeps at least {least} points, so the point was not deleted.',
            minimumCurvePoints: 'A closed curve window keeps at least {least} points, so the selected points were not deleted.',
            unsupported: 'This point cannot be added or deleted.',
            jump: 'No point was added: the {axis} of {points} mixes a held jump with a continuous change ({frames}), so a new point would change the shape between keyframes. Give those keyframes the same times and interpolation (for example Linear), then add the point. The animation was not changed.',
            timing: 'No point was added: the {axis} of {points} uses different easing curves ({frames}), so a new point would change the shape between keyframes. Give those fields the same easing, then add the point. The animation was not changed.',
            overshoot: 'No point was added: the {axis} curve of {points} overshoots the coordinate range and is clipped ({frames}). Reduce that overshoot, or use an interpolation without overshoot, then add the point. The animation was not changed.',
            range: 'No point was added: the new point would lie outside the coordinate range ({frames}). Adjust the window shape or click elsewhere on this edge. The animation was not changed.',
            encoding: 'No point was added: splitting the easing of the {axis} of {points} ({frames}) needs a keyframe handle that keyframes cannot store. Ask the agent to align those keyframes, or adjust that easing, then add the point. The animation was not changed.',
          },
        },
        shotMatch: {
          done: (count: number) => `Matched ${count} ${count === 1 ? 'clip' : 'clips'}.`,
          changed: 'A selected clip or the reference is no longer available. Choose the clips again.',
          wrongNode: 'Choose a corrector node in each clip to match.', locked: 'Unlock the selected nodes before matching.',
          animated: 'The existing Shot Match has keyframes. Reset Shot Match before matching again.',
          cleanup: 'Matching did not finish, and the temporary nodes could not be safely restored. Added default nodes may remain; your other edits were preserved.',
          graded: 'Some clips already had adjustments; these can affect the match.',
          space: 'Shot Match is designed for Rec.709 Gamma 2.4 and measures each node in the timeline working space.',
        },
        picker: 'Click on the viewer to take the color of a pixel, or drag to take the colors of a range.',
        qualifierEmpty: 'Choose the Sample Eyedropper and click or drag on the viewer to pick the colors to key.',
        noKeyNode: 'Choose a corrector or a Key Mixer in the node editor to adjust its key.',
        lutGenerated: (path: string, ignored: number) => (ignored === 0 ? `The LUT was saved as ${path}.`
          : `The LUT was saved as ${path}. ${ignored === 1 ? 'A node' : `${ignored} nodes`} with qualifiers, windows or filters ${ignored === 1 ? 'was' : 'were'} left out of it.`),
        lutFailed: (message: string) => `The LUT could not be generated. ${message}`,
        keyed: 'This setting has keyframes: a change goes into the keyframe at the playhead or to its left.',
        /** Why a window preset was not saved, recalled or deleted. */
        windowPresets: {
          nameTaken: 'A preset named “{name}” already exists. Choose another name.',
          noWindows: 'This node has no window to save as a preset.',
          missing: 'This preset is no longer in the library.',
          library: 'The window presets could not be read or written.',
        },
        scopes: {
          preparing: 'The scope is being prepared. The first time takes a while.',
          empty: 'There is nothing in the viewer to measure.',
          failed: 'The scope could not be shown.',
          tooMany: 'No more scopes can be open at once.',
          unavailable: 'This engine has no viewer, so it has no scopes.',
          floating: 'The scopes are shown in their floating window.',
          browser: 'The scopes appear only in the desktop app.',
        },
      },
      notHere: 'The editing studio runs only on Windows and macOS.',
      browser: 'The viewers appear only in the desktop app.',
      opening: 'The project is being opened in the studio.',
      takingOver: 'The project is being taken over from the agent.',
      stopped: 'The studio engine stopped. Reopen and check your last changes. Unsaved edits may be lost and undo history will be cleared.',
      transportFeedback: {
        preparing: 'Preparing playback…', dropping: 'Dropping frames', proxy: 'Try enabling proxies or render caching.', buffering: 'Buffering audio', lost: 'Audio output was lost. Stop and restart playback.', silent: 'This timeline has no audio.', decode: 'Could not decode video near frame',
      },
      rawConvert: 'The BRAW plug-in is not bundled. Convert to ProRes or DNxHR first.',
      importWarning: (warning: string) => {
        const [code, value] = warning.split(':');
        if (code === 'audio_codec') return 'Cannot decode audio track · ' + value;
        if (code === 'pixel_aspect') return 'Non-square pixels may distort the picture. Convert to square pixels · ' + value;
        if (code === 'heif_auxiliary') return 'This HEIF/AVIF has additional image streams. Auxiliary transparency is not read. Use a PNG to preserve alpha.';
        if (code === 'still_icc') return 'The timeline cannot apply this ICC profile. Convert to sRGB or edit the photo first.';
        return code === 'interlaced' ? 'Interlaced footage may show combing. Deinterlace before editing.' : warning;
      },
      externalRender: 'Export from another client',
      measurePass: { audio: 'Measuring loudness', light: 'Measuring HDR brightness' },
      mediaProblem: (reason: string): string => {
        switch (reason) {
          case 'not_found': return 'File not found. Check its path and relink it.';
          case 'read': case 'unreadable': return 'Check file permissions and reconnect the drive.';
          case 'not_media': case 'unsupported': case 'no_streams': case 'no_video': case 'decode': return 'The file may be damaged or use an unsupported format or codec. Try converting it.';
          case 'needs_plugin': case 'plugin': return 'A decoder plug-in is required. Convert the file to a supported format.';
          default: return '';
        }
      },
      unreadableProject: 'Keep the project folder intact. Check permissions and look for project.previous.json. If present, copy it to a separate recovery folder as project.json before opening it.',
      newerProject: 'This project requires a newer version of Clavilux. Update the app to open it.',
      engineUnavailable: 'The project engine is not responding. Check for other apps using this project and try again.',
      missing: 'The engine of the studio is not installed.',
      install: 'Download Clavilux again to get its engine. In a copy of the source code, build the engine first.',
      notOpened: 'The studio could not be opened.',
      unsupported: 'The preview cannot be shown on this system yet.',
      headless: 'The project is open in an engine without a window, so the preview cannot be shown.',
      noMedia: 'There is no media yet. Import some to begin.',
      load: 'Double-click media on the Media page to see it here.',
      inexact: 'A frame near the playhead is shown until the frame itself is ready.',
      importFailed: 'The media could not be imported.',
      framesMissing: (name: string, missing: number, runs: string) =>
        `${missing === 1 ? '1 frame is' : `${missing} frames are`} missing from ${name} (${runs}). Each is shown as the frame before it.`,
      loadFailed: 'This media could not be opened.',
      failed: 'The engine did not do what was asked.',
      engineError: 'The engine of the studio reported a problem.',
      journalRefused: 'Some edits could not be restored when this project opened.',
      journalSchema: 'Some edits were saved by another journal version and could not be restored.',
      journalBackup: (path: string) => `The original edit journal is preserved at ${path}.`,
      softwareGrade: (correctors: number, most: number) => `Without a graphics card, a grade of more than ${most} correctors cannot be drawn safely, and this one has ${correctors}, so it is not drawn. Use fewer correctors, or a computer with a graphics card.`,
      proxyReasons: {
        failed_before: "A previous attempt failed. Try again manually.",
        no_ffmpeg: "FFmpeg is unavailable.",
        stuck: "Encoding stopped responding.",
        source_changed: "The original was changed or removed.",
        disk: "Check free space and write access.",
        encoders: "The available encoders could not create the proxy.",
        source_unreadable: "Check access to the source file.",
      },
      proxyFailed: 'The proxy could not be made.',
      useProxies: 'Proxies are copies of the media that are quick to scrub. They are made automatically.',
      source: {
        proxy: 'The picture is read from the proxy.',
        original: 'The picture is read from the media itself.',
        mixed: 'The picture of some clips is read from their proxies, and of the others from the media itself.',
      },
      sound: {
        on: 'The sound plays.',
        off: 'No sound is played while paused.',
        offSpeed: 'The sound plays at normal speed only.',
        unavailable: 'No sound device can be used, so the picture plays alone.',
        none: 'This media has no sound.',
      },
      /** The Photo page: what its empty places say, what its tabs will hold, what is asked before a removal, and its refusals. */
      photoPage: {
        noPhotos: 'There are no photos yet. Add stills from the list on the left, or import photos.',
        emptyAlbum: 'This album has no photos. Add stills from the list on the left.',
        noneShown: 'No photo of this album passes the filters.',
        noStills: 'The project has no stills yet. Import photos to begin.',
        noPhoto: 'Choose a photo in the filmstrip.',
        notDrawn: 'The engine could not draw this photo, so its thumbnail is shown.',
        raw: 'The settings of raw files will be here: white balance, exposure, highlight recovery and the color matrix.',
        effects: 'The effects of the photo will be here.',
        graded: 'Filtering by grade is currently unavailable.',
        deleteAlbum: 'The album and the albums inside it will be deleted. Their photos stay in the project, and Undo brings the albums back.',
        removePhotos: 'The photos will be taken out of the project and every album. Their media stays in the media pool, and Undo brings the photos back.',
        notStills: 'Some of the files imported are not stills. They are in the media pool, but not among the photos.',
        albumCycle: 'An album cannot be moved into itself or into an album inside it.',
        albumDepth: 'Albums can be nested at most 16 levels deep.',
        photoMedia: 'Only stills can be photos.',
        currentVersion: 'The current version cannot be removed. Use another version first.',
        albumPhotos: 'The album already holds one of these photos.',
        noExif: 'The file holds no EXIF.',
        metadataFailed: 'What the file says could not be read.',
        keywordsRefused: 'A keyword is 1 to 255 characters long, and a photo has each once and at most 1000 of them.',
        titleRefused: 'A title is at most 1000 characters long.',
        captionRefused: 'A caption is at most 10000 characters long.',
        photoImportFailed: 'The photos could not be imported.',
        photoImportStopped: 'The import was stopped. What it had added stays, and importing again goes on from there.',
        photoImportLibrary: 'The photos of the library are added where it keeps them, with the edits of Apple Photos as versions and its albums as albums. Each batch is one step to undo.',
        photoImportFolder: 'The photos of the folder and of the folders inside it are added where they lie, live photos and the edits of Apple Photos paired as Apple names them.',
        leftOut: {
          icloud: 'These originals are only in iCloud. Download the originals to the Mac first (in Photos, Settings, iCloud, Download Originals to this Mac), then copy the library again.',
          referenced: 'These files were kept on the Mac outside the library. Locate them, copy them to this computer and import their folder.',
          missing: 'These files were not found.',
          unreadable: 'These files could not be read.',
          not_still: 'These are not still pictures.',
          refused: 'The project could not take these.',
          apple: 'Apple Photos keeps these in a way that cannot be read.',
        },
        /**
         * Of a library imported on a Mac, where it is read where it lies and nothing is copied to another computer. A file that the
         * library keeps outside itself is imported where it lies too, and is left out only where it is not there, or where a folder
         * on the way to it cannot be read, such as one of another user.
         */
        leftOutMac: {
          icloud: 'These originals are only in iCloud. Download the originals first (in Photos, Settings, iCloud, Download Originals to this Mac), then import the library again.',
          referenced: 'These files are kept outside the library, and are not where it says they are or are in a folder that cannot be read. Connect the disk that holds them or get permission to read that folder, then import the library again, or locate them and import their folder.',
        },
        /**
         * The key held to move the selected photos within the album, and the keys of the settings and of the export, are given as
         * the system writes them: Alt and Ctrl+Shift+C, or ⌥ and ⇧⌘C on a Mac.
         */
        keys: (held: string, copy: string, paste: string, sync: string, exported: string) => `Keys: 0 to 5 set the rating, P picks, X rejects, U removes the flag, 6 to 9 set the orange, yellow, green and blue labels, the arrow keys move along the filmstrip, ${held} with the arrow keys moves the selected photos within the album, G shows the LightBox, R turns the crop tool on and off, \\ compares the photo before and after, ${copy} copies its settings, ${paste} pastes them onto the selected photos, ${sync} syncs them, and ${exported} exports the photos.`,
        /** The key held to straighten: Ctrl, or ⌘ on a Mac. */
        crop: (held: string) => `Drag a corner or a side to crop, and inside the box to move it. Straighten, or ${held} held, draws a line along the horizon. Enter applies and Esc cancels.`,
        compareNeedsView: 'The comparison is drawn by the viewer of the engine, which a browser does not have.',
        draft: 'A draft is shown while a setting changes, and the sharp picture follows.',
        missingLuts: 'These LUTs cannot be read, so the photo is shown without them.',
        timeInvalid: 'Give a date and a time between the years 1 and 9999.',
        placeInvalid: 'The latitude is from -90 to 90 degrees, the longitude from -180 to 180, and the altitude within 1000000 meters.',
        presets: {
          apply: 'Click a preset to apply it to the selected photos. Each click is one step to undo, and a preset clicked after another takes its place.',
          amount: 'How much of the last preset applied shows. At 0 the photo is as it was.',
          changed: 'The look was changed after the preset was applied, so its amount stays as it is. Apply a preset again to set it.',
          noPhoto: 'Choose a photo to see the presets on it.',
          noneMine: 'The presets you save or import are listed here.',
          save: 'The preset keeps the sliders of the Photo tab, the nodes of the Color page, or both, of the current version of the photo.',
          nameTaken: 'A preset of that name is there already.',
          nameInvalid: 'A name is 1 to 100 characters long.',
        "tooManyNodes": "Presets can contain up to 32 nodes.",
        "incompleteGrade": "Connect the grade nodes from input to output first.",
          nothingToKeep: 'The current version has nothing of that to keep. Keep its sliders, or add nodes on the Color page.',
          deleteAsk: 'The preset will be deleted for good. Photos that it was applied to keep their looks.',
          builtin: 'The presets of the studio cannot be changed. Duplicate one to make your own.',
          imported: 'The presets were imported.',
          exported: 'The presets were exported.',
          notAFile: 'The file is not one of presets, so nothing was imported.',
          library: 'The presets could not be read or written.',
        },
        basic: {
          keys: 'Drag a slider, with Shift held for finer steps, or use the arrow keys, with Shift for finer steps. Double-click a slider or its name to set it back to 0.',
          locked: 'The node of the Photo tab is locked on the Color page, so its sliders cannot be moved.',
          resetAll: 'Every slider of the Photo tab of the selected photos goes back to 0. Undo brings them back.',
        },
        settings: {
          copy: 'Choose what to copy from the current photo. Paste settings puts it on the selected photos.',
          sync: 'Choose what goes from the current photo to the other selected photos.',
          reset: 'Choose what goes back to how it was when the photo was added.',
          step: 'However many photos there are, it is one step to undo.',
          presetNone: 'The current photo has no unmodified preset applied.',
          presetNeeds: 'The last preset comes with the sliders that it set and the nodes after the Photo tab.',
          copied: 'Settings copied.',
          nothing: 'Choose one part at least.',
        },
        export: {
          about: 'Each photo is written whole, graded and framed by its current version. The folder is chosen next.',
          quality: 'Below 90, the colors of a JPEG are kept at half size.',
          pattern: 'Text, and any of the parts below in braces. A name that is taken is numbered.',
          name: 'The name pattern or the suffix cannot make a file name.',
          size: 'A side is 1 to 65535 pixels, and a percentage more than 0 and at most 1000.',
          qualityRange: 'The quality is from 1 to 100.',
          busy: 'Another export is running. Try again once it ends.',
          folder: 'The photos cannot be written into that folder.',
          missing: 'A photo is no longer in the project.',
          allWritten: 'Every photo was written.',
          someFailed: 'Some photos could not be written.',
        },
      },
    },
  },
};

export type Messages = typeof en;
export type { Weekday };
