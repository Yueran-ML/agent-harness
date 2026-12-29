// The voice of Breeze TTS 2, as the shell reaches it: through `clavilux voice <command> --json` of the program, as it reaches
// `setup`, and never through Breeze or WSL itself. The program owns Breeze (its install into WSL or onto Linux, its server, the
// licence that the user accepted, the saved voices); the shell checks what the page asks, hands it on as one document on the
// standard input of the command, and reads what the command writes: a document on each line.
//
// The short commands (`status`, `settings`, `voices`, `uninstall`, `stop`) are run as `setup` is, and answer with their last line.
// The long ones (`install`, `start`, `say`) are jobs: each line that says how far it has come (`{"step": …}`) is told to the page
// as it comes, the last line that is not one is the answer, and a job is cancelled by ending the command with whatever it started
// (the next `install` goes on where this one stopped). One job of a kind runs at a time.
//
// The page names no file. A take that `say` wrote is named to it by a word of the shell's (`take-1`), and the shell alone puts the
// takes into the folder `Voiceover` beside the project; the clip that a voice is cloned from is named by its media, whose file the
// engine knows.
const path = require('node:path');
const { StringDecoder } = require('node:string_decoder');

/** The jobs, by the commands that they run. */
const JOBS = ['install', 'start', 'say'];
/**
 * How long a command may run, in milliseconds; null for as long as it takes. An install downloads some 11 GB and may take hours
 * (and goes on where it stopped), a start waits for the model to load (180 s at most, by the program), and a text is spoken about
 * two times slower than it plays.
 */
const TIMEOUTS = {
  status: 45_000, settings: 45_000, voices: 45_000, save: 120_000, delete: 45_000, stop: 60_000, uninstall: 600_000,
  install: null, start: 240_000, say: null,
};
/** How long a line may be, and how much of what the command says besides its lines is kept for an answer that it did not give. */
const LINE_MOST = 64 * 1024;
const SAID_MOST = 2000;
/** How long the shell waits for a command that it ended to say that it has. */
const ENDED_WAIT_MS = 5000;
/** The steps of an install and of a start, and the one of speaking, as the program names them. */
const STEPS = ['check', 'uv', 'code', 'python', 'packages', 'weights', 'launcher', 'start', 'say'];

/** The settings that the page may change, and how long a text, a description of a voice and a transcript may be. */
const TEXT_MOST = 10_000;
const INSTRUCTION_MOST = 2000;
const TRANSCRIPT_MOST = 2000;
const NAME_MOST = 64;
const SEED_MOST = 2 ** 32 - 1;

/** The licence of the weights of Breeze TTS 2, which the shell opens and no other page. */
const LICENCE_URL = 'https://huggingface.co/BreezeBlue/Breeze-TTS-2/blob/3e28c5151381a722f1d8661b4118c298caa77aa4/LICENSE';
/** The folder of the takes beside the project, and the most bytes of a take that the page is given to listen to. */
const TAKES_FOLDER = 'Voiceover';
const TAKE_MOST = 256 * 1024 * 1024;

const isObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
const count = (value) => (typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : undefined);
const whole = (value) => (Number.isSafeInteger(value) && value >= 0 ? value : undefined);
/** Text without the characters that control a terminal, of so many characters at most. */
const plain = (value, most) => typeof value === 'string' && !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/.test(value) && Array.from(value).length <= most;
const refusal = (code, message) => ({ ok: false, error: { code, message } });

/**
 * The changes of the settings that the page asks for, each checked, in the document that `settings` reads: the WSL distribution,
 * the address of a server that the user runs (empty to use none), its port, the minutes after which an idle server stops, and
 * whether the licence is accepted. Anything else is left out; a value that cannot be is refused.
 */
function settingsOf(asked) {
  if (!isObject(asked)) throw new Error('The settings of the voice are an object.');
  const settings = {};
  if (asked.distro === null) settings.distro = null;
  else if (asked.distro !== undefined) {
    if (!plain(asked.distro, 128) || asked.distro.trim() === '') throw new Error('A WSL distribution is named by its name.');
    settings.distro = asked.distro;
  }
  if (asked.url !== undefined) {
    if (!plain(asked.url, 2048)) throw new Error('The address of a server is text.');
    const url = asked.url.trim();
    if (url !== '') {
      let parsed;
      try { parsed = new URL(url); } catch { throw new Error('The address of a server is an address of http or https.'); }
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') throw new Error('The address of a server is an address of http or https.');
    }
    settings.url = url;
  }
  if (asked.port !== undefined) {
    if (!Number.isSafeInteger(asked.port) || asked.port < 1024 || asked.port > 65535) throw new Error('The port is from 1024 to 65535.');
    settings.port = asked.port;
  }
  if (asked.idle_minutes !== undefined) {
    if (!Number.isSafeInteger(asked.idle_minutes) || asked.idle_minutes < 1 || asked.idle_minutes > 60) throw new Error('The idle minutes are from 1 to 60.');
    settings.idle_minutes = asked.idle_minutes;
  }
  if (asked.licence_accepted !== undefined) {
    if (typeof asked.licence_accepted !== 'boolean') throw new Error('The licence is accepted or not.');
    settings.licence_accepted = asked.licence_accepted;
  }
  return settings;
}

/** The name of a saved voice, as the page names it: text that can be the name of a file. */
function voiceNameOf(name) {
  if (!plain(name, NAME_MOST) || name.trim() === '' || name !== name.trim() || /[\\/:*?"<>|]/.test(name) || /^\.+$/.test(name)) {
    throw new Error('A voice is named by 1 to 64 characters that a file may be named with.');
  }
  return name;
}

/** A seed, where one is given: a whole number of 32 bits. */
function seedOf(seed) {
  if (seed === undefined || seed === null) return undefined;
  if (!Number.isSafeInteger(seed) || seed < 0 || seed > SEED_MOST) throw new Error('A seed is a whole number from 0 to 4294967295.');
  return seed;
}

/** A description of a voice, where one is given. */
function instructionOf(instruction) {
  if (instruction === undefined || instruction === null) return undefined;
  if (!plain(instruction, INSTRUCTION_MOST)) throw new Error('A description of a voice is text of 2000 characters at most.');
  return instruction.trim() === '' ? undefined : instruction;
}

/**
 * The part of a clip that a voice is cloned from, as the page names it: its media, the seconds of the media where it begins and
 * ends (both, or neither for the whole), and the words said in it. The shell finds the file of the media itself.
 */
function referenceOf(reference) {
  if (reference === undefined || reference === null) return undefined;
  if (!isObject(reference)) throw new Error('A recording is named by its media, its range and its transcript.');
  if (typeof reference.media !== 'string' || reference.media === '' || reference.media.length > 64) throw new Error('A recording is named by the id of its media.');
  if (!plain(reference.transcript, TRANSCRIPT_MOST) || reference.transcript.trim() === '') throw new Error('A recording needs the words that are said in it.');
  const range = {};
  if (reference.start !== undefined || reference.end !== undefined) {
    const start = count(reference.start);
    const end = count(reference.end);
    if (start === undefined || end === undefined || end <= start) throw new Error('A recording ends after it begins.');
    range.start = start;
    range.end = end;
  }
  return { media: reference.media, ...range, transcript: reference.transcript };
}

/**
 * What the page asks of `say`, each checked: the text; the voice, as a saved voice, a description, or a part of a clip of the
 * project; a seed; and whether the user confirmed, for this take, that the recording is their own voice or that they have the
 * speaker's permission (only `true` goes over).
 */
function sayAskedOf(asked) {
  if (!isObject(asked)) throw new Error('What is to be said is an object.');
  if (!plain(asked.text, TEXT_MOST) || asked.text.trim() === '') throw new Error('The text to say is text of 1 to 10000 characters.');
  const voice = asked.voice === undefined || asked.voice === null ? undefined : voiceNameOf(asked.voice);
  const instruction = instructionOf(asked.instruction);
  const reference = referenceOf(asked.reference);
  const seed = seedOf(asked.seed);
  return {
    text: asked.text,
    ...(voice === undefined ? {} : { voice }),
    ...(instruction === undefined ? {} : { instruction }),
    ...(reference === undefined ? {} : { reference }),
    ...(seed === undefined ? {} : { seed }),
    ...(asked.confirmed_clone === true ? { confirmed_clone: true } : {}),
  };
}

/** What the page asks of `voices --save`, each checked: a name, and a description with its seed or a part of a clip. */
function saveAskedOf(asked) {
  if (!isObject(asked)) throw new Error('A voice to save is an object.');
  const name = voiceNameOf(asked.name);
  const instruction = instructionOf(asked.instruction);
  const reference = referenceOf(asked.reference);
  const seed = seedOf(asked.seed);
  if (instruction === undefined && reference === undefined) throw new Error('A voice is saved from a description or from a recording.');
  return {
    name,
    ...(asked.replace === true ? { replace: true } : {}),
    ...(instruction === undefined ? {} : { instruction }),
    ...(reference === undefined ? {} : { reference }),
    ...(seed === undefined ? {} : { seed }),
    ...(asked.confirmed_clone === true ? { confirmed_clone: true } : {}),
  };
}

/** The document that a command reads, with the file of the media of a recording in place of its media (`file`). */
function withFile(asked, file) {
  if (asked.reference === undefined) return { ...asked };
  const { media: _media, ...rest } = asked.reference;
  return { ...asked, reference: { path: file, ...rest } };
}

/**
 * The file that a take is written to: `Voiceover/voiceover-YYYYMMDD-HHMMSS.wav` in the folder of the project, by the clock of this
 * computer, with `-2`, `-3` and so on where a take of that second is there already (`taken`).
 * @param {string} folder
 * @param {Date} now
 * @param {(file: string) => boolean} [taken]
 */
function takePath(folder, now, taken = () => false) {
  const two = (value) => String(value).padStart(2, '0');
  const stamp = `${now.getFullYear()}${two(now.getMonth() + 1)}${two(now.getDate())}-${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
  const named = (at) => path.join(folder, TAKES_FOLDER, `voiceover-${stamp}${at === 1 ? '' : `-${at}`}.wav`);
  let at = 1;
  while (taken(named(at)) && at < 1000) at += 1;
  return named(at);
}

/** How far a job says that it has come, its fields each checked, or null for a line that says no such thing. */
function progressOf(document) {
  if (!isObject(document) || typeof document.step !== 'string' || 'result' in document || 'error' in document) return null;
  const step = STEPS.includes(document.step) ? document.step : 'check';
  const progress = { step };
  if (plain(document.message, 500)) progress.message = document.message;
  for (const field of ['done', 'total', 'seconds']) {
    const value = count(document[field]);
    if (value !== undefined) progress[field] = value;
  }
  for (const field of ['sentence', 'sentences']) {
    const value = whole(document[field]);
    if (value !== undefined) progress[field] = value;
  }
  return progress;
}

/** An error as the program gives it, with its code and its message, each as text. */
function errorOf(error) {
  const code = isObject(error) && plain(error.code, 64) && error.code !== '' ? error.code : 'program';
  const message = isObject(error) && plain(error.message, 2000) && error.message.trim() !== '' ? error.message : 'The voice program failed.';
  return { code, message };
}

/**
 * The answer of a command, from its last document: its error, its result, or the document itself where it is no result (the status
 * of `status` and `settings`). A command that wrote no document is answered by the last line that it said besides.
 */
function answerOf(document, said = '') {
  if (!isObject(document)) {
    const last = said.trim().split('\n').at(-1)?.trim();
    return refusal('program', last ? Array.from(last).slice(0, 500).join('') : 'The voice program ended without an answer.');
  }
  if (document.error !== undefined) return { ok: false, error: errorOf(document.error) };
  if ('result' in document) return { ok: true, result: document.result };
  return { ok: true, result: document };
}

/**
 * The jobs of the voice: each runs a command (`{executable, args, env}`, as `programCommand` makes it) with `spawn`, given `input`
 * on its standard input, tells the page how far it has come and how it ended (`tell`), and is ended with whatever it started by
 * `kill`. One of each kind runs at a time.
 */
function voiceJobs({ spawn, kill, tell }) {
  const running = new Map();

  /**
   * Run a job until its command ends, is cancelled, or runs out of time (`timeout` in milliseconds, none for as long as it takes),
   * in the folder `cwd`. Answers `{ok: true, result}` or `{ok: false, error: {code, message}}`; `cancelled` where it was cancelled,
   * `timeout` where it ran out of time, `running` where one of its kind runs already.
   * @param {string} job
   * @param {{ executable: string, args: string[], env?: Record<string, string | undefined> }} command
   * @param {string} input
   * @param {{ cwd?: string, timeout?: number | null, env?: Record<string, string> }} [options]
   */
  function run(job, command, input, { cwd, timeout = null, env = {} } = {}) {
    if (running.has(job)) return Promise.resolve(refusal('running', 'This runs already.'));
    return new Promise((resolve) => {
      let child;
      try {
        child = spawn(command.executable, command.args, {
          cwd, env: { ...command.env, ...env }, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'],
        });
      } catch (error) {
        resolve(refusal('program', `The voice program could not be started: ${error.message}`));
        return;
      }
      const entry = { child, stopped: false, late: false, progress: null };
      running.set(job, entry);
      const decoder = new StringDecoder('utf8');
      let pending = '';
      let over = false;
      let last = null;
      let said = '';
      let done = false;
      let timer = null;
      let ending = null;
      const heard = (line) => {
        const text = line.trim();
        if (text === '') return;
        let document;
        try { document = JSON.parse(text); } catch { return; }
        if (!isObject(document)) return;
        const progress = progressOf(document);
        if (progress === null) {
          last = document;
          return;
        }
        entry.progress = progress;
        tell({ job, state: 'running', progress });
      };
      const finish = (answer) => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        clearTimeout(ending);
        if (running.get(job) === entry) running.delete(job);
        if (answer.ok) tell({ job, state: 'done' });
        else if (answer.error.code === 'cancelled') tell({ job, state: 'cancelled' });
        else tell({ job, state: 'failed', error: answer.error });
        resolve(answer);
      };
      const ended = () => {
        if (entry.stopped) finish(refusal('cancelled', 'It was cancelled.'));
        else if (entry.late) finish(refusal('timeout', 'The voice program did not end in time.'));
        else if (over) finish(refusal('program', 'The voice program wrote a line longer than is read.'));
        else {
          heard(pending + decoder.end());
          pending = '';
          finish(answerOf(last, said));
        }
      };
      entry.end = () => {
        kill(child);
        // A command that does not say that it ended is taken to have.
        ending = setTimeout(ended, ENDED_WAIT_MS);
      };
      if (timeout !== null) {
        timer = setTimeout(() => {
          entry.late = true;
          entry.end();
        }, timeout);
      }
      child.stdout.on('data', (chunk) => {
        if (over) return;
        pending += decoder.write(chunk);
        const lines = pending.split('\n');
        pending = lines.pop();
        for (const line of lines) heard(line);
        if (pending.length > LINE_MOST) {
          over = true;
          pending = '';
        }
      });
      // What it says besides its lines is kept for an answer that it did not give, and otherwise nowhere.
      child.stderr.on('data', (chunk) => { said = `${said}${chunk}`.slice(-SAID_MOST); });
      // A command that ended before it read is told of by how it ended.
      child.stdin.on('error', () => {});
      child.on('error', (error) => finish(refusal('program', `The voice program could not be started: ${error.message}`)));
      child.on('close', ended);
      child.stdin.end(input);
    });
  }

  /** Cancel a job, where one of its kind runs: whether one did. */
  function cancel(job) {
    const entry = running.get(job);
    if (entry === undefined || entry.stopped) return false;
    entry.stopped = true;
    entry.end();
    return true;
  }

  /** The jobs that run, each with how far it said last that it has come. */
  function jobs() {
    return [...running].map(([job, entry]) => ({ job, progress: entry.progress }));
  }

  /** End every job, as the application quits: an install goes on from there the next time. */
  function stopAll() {
    for (const job of [...running.keys()]) cancel(job);
  }

  return { run, cancel, jobs, stopAll };
}

module.exports = {
  JOBS, TIMEOUTS, LICENCE_URL, TAKES_FOLDER, TAKE_MOST, LINE_MOST,
  settingsOf, voiceNameOf, sayAskedOf, saveAskedOf, withFile, takePath, progressOf, answerOf, voiceJobs,
};
