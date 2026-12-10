/**
 * The voice of Breeze TTS 2 in the shell (`electron/voice.cjs`): how a job of `clavilux voice` is run, its lines of JSON read as they
 * come (each line of progress told to the page, the last other document its answer), cancelled, and run out of time; one of a kind
 * at a time; and what the page asks of the program, each field checked, with the file of a recording put in place of its media by
 * the shell, and the file that a take is written to. The commands are small programs of Node written for the test, which say what
 * the program would: nothing of Breeze is downloaded or run.
 */
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import voice from '../electron/voice.cjs';

const folder = mkdtempSync(join(tmpdir(), 'clavilux-voice-'));
afterAll(() => rmSync(folder, { recursive: true, force: true }));

/** A command that runs a program of Node, written for the test, as `programCommand` gives a command. */
function commandOf(name: string, source: string) {
  const file = join(folder, `${name}.cjs`);
  writeFileSync(file, source);
  return { executable: process.execPath, args: [file], env: { ...process.env } };
}

type Told = { job: string; state: string; progress?: Record<string, unknown>; error?: { code: string; message: string } };
function jobsOf() {
  const told: Told[] = [];
  const killed: unknown[] = [];
  const jobs = voice.voiceJobs({
    spawn,
    kill: (child: { kill(): boolean }) => { killed.push(child); child.kill(); },
    tell: (what: Told) => { told.push(what); },
  });
  return { jobs, told, killed };
}

// A program that reads what it is asked, says three lines of progress (the second in two pieces, and a line that is no JSON between
// them), and answers with the text that it was asked to say.
const speaking = String.raw`
let input = '';
process.stdin.on('data', (chunk) => { input += chunk; });
process.stdin.on('end', () => {
  const asked = JSON.parse(input);
  process.stdout.write(JSON.stringify({ step: 'say', sentence: 1, sentences: 2, seconds: 1.5 }) + '\n');
  process.stdout.write('{"step":"say","sente');
  setTimeout(() => {
    process.stdout.write('nce":2,"sentences":2,"seconds":3.25}\nnot json\n');
    process.stderr.write('a warning of torch\n');
    process.stdout.write(JSON.stringify({ result: { path: asked.out, seconds: 3.25, sample_rate: 24000 } }) + '\n');
  }, 20);
});
`;

// A program that says one line of progress of a download and then waits, as a long install does.
const waiting = String.raw`
process.stdin.resume();
process.stdout.write(JSON.stringify({ step: 'weights', message: 'model.safetensors', done: 1024, total: 7200000000 }) + '\n');
setInterval(() => {}, 1000);
`;

describe('a job of the voice', () => {
  it('tells each line of progress as it comes and answers with the last document, whatever is between the lines', async () => {
    const { jobs, told } = jobsOf();
    const answer = await jobs.run('say', commandOf('speaking', speaking), JSON.stringify({ text: '你好', out: 'C:/film/Voiceover/a.wav' }), { cwd: folder });
    expect(answer).toEqual({ ok: true, result: { path: 'C:/film/Voiceover/a.wav', seconds: 3.25, sample_rate: 24000 } });
    expect(told).toEqual([
      { job: 'say', state: 'running', progress: { step: 'say', sentence: 1, sentences: 2, seconds: 1.5 } },
      { job: 'say', state: 'running', progress: { step: 'say', sentence: 2, sentences: 2, seconds: 3.25 } },
      { job: 'say', state: 'done' },
    ]);
    expect(jobs.jobs()).toEqual([]);
  });

  it('answers with the error that the program gives, and tells that the job failed', async () => {
    const { jobs, told } = jobsOf();
    const refusing = commandOf('refusing', String.raw`
      process.stdin.resume();
      process.stdin.on('end', () => {
        process.stdout.write(JSON.stringify({ error: { code: 'clone_unconfirmed', message: 'Confirm the clone.' } }) + '\n');
        process.exitCode = 1;
      });
    `);
    const answer = await jobs.run('say', refusing, '{}', { cwd: folder });
    expect(answer).toEqual({ ok: false, error: { code: 'clone_unconfirmed', message: 'Confirm the clone.' } });
    expect(told).toEqual([{ job: 'say', state: 'failed', error: { code: 'clone_unconfirmed', message: 'Confirm the clone.' } }]);
  });

  it('answers a program that wrote no document by the last line that it said besides', async () => {
    const { jobs } = jobsOf();
    const silent = commandOf('silent', String.raw`
      process.stdin.resume();
      process.stdin.on('end', () => { process.stderr.write('first\nTraceback: CUDA out of memory\n'); process.exitCode = 1; });
    `);
    expect(await jobs.run('start', silent, '', { cwd: folder })).toEqual({ ok: false, error: { code: 'program', message: 'Traceback: CUDA out of memory' } });
  });

  it('refuses a second job of a kind while one runs, says how far each has come, and cancels one by ending what it started', async () => {
    const { jobs, told, killed } = jobsOf();
    const running = jobs.run('install', commandOf('waiting', waiting), '', { cwd: folder });
    await expect.poll(() => told.length).toBe(1);
    expect(jobs.jobs()).toEqual([{ job: 'install', progress: { step: 'weights', message: 'model.safetensors', done: 1024, total: 7200000000 } }]);
    expect(await jobs.run('install', commandOf('waiting-again', waiting), '', { cwd: folder }))
      .toEqual({ ok: false, error: { code: 'running', message: 'This runs already.' } });
    expect(jobs.cancel('say')).toBe(false);
    expect(jobs.cancel('install')).toBe(true);
    expect(jobs.cancel('install')).toBe(false);
    expect(await running).toEqual({ ok: false, error: { code: 'cancelled', message: 'It was cancelled.' } });
    expect(killed).toHaveLength(1);
    expect(told.at(-1)).toEqual({ job: 'install', state: 'cancelled' });
    expect(jobs.jobs()).toEqual([]);
  });

  it('ends a job that runs out of time, and every job as the application quits', async () => {
    const { jobs, told } = jobsOf();
    expect(await jobs.run('start', commandOf('slow', waiting), '', { cwd: folder, timeout: 300 }))
      .toEqual({ ok: false, error: { code: 'timeout', message: 'The voice program did not end in time.' } });
    expect(told.at(-1)).toEqual({ job: 'start', state: 'failed', error: { code: 'timeout', message: 'The voice program did not end in time.' } });
    const install = jobs.run('install', commandOf('quitting', waiting), '', { cwd: folder });
    await expect.poll(() => jobs.jobs().length).toBe(1);
    jobs.stopAll();
    expect((await install).ok).toBe(false);
    expect(jobs.jobs()).toEqual([]);
  });

  it('fails a job whose line is longer than is read, and one whose program cannot be started', async () => {
    const { jobs } = jobsOf();
    const long = commandOf('long', String.raw`
      process.stdin.resume();
      process.stdin.on('end', () => { process.stdout.write('x'.repeat(${voice.LINE_MOST + 10})); });
    `);
    expect(await jobs.run('say', long, '', { cwd: folder })).toMatchObject({ ok: false, error: { code: 'program' } });
    const missing = { executable: join(folder, 'no-such-program.exe'), args: [], env: {} };
    expect(await jobs.run('say', missing, '', { cwd: folder })).toMatchObject({ ok: false, error: { code: 'program' } });
    expect(jobs.jobs()).toEqual([]);
  });

  it('waits as long as each command may take: an install as long as it takes, a take some twenty minutes, a start four', () => {
    expect(voice.TIMEOUTS.install).toBeNull();
    expect(voice.TIMEOUTS.say).toBe(20 * 60 * 1000);
    expect(voice.TIMEOUTS.start).toBe(4 * 60 * 1000);
  });
});

describe('what the page asks of the voice', () => {
  it('keeps the settings that it may change, each checked, and an empty address that takes the own server away', () => {
    expect(voice.settingsOf({ distro: 'Ubuntu-24.04', url: ' http://127.0.0.1:7860 ', port: 7861, idle_minutes: 10, licence_accepted: true, other: 1 }))
      .toEqual({ distro: 'Ubuntu-24.04', url: 'http://127.0.0.1:7860', port: 7861, idle_minutes: 10, licence_accepted: true });
    expect(voice.settingsOf({ url: '' })).toEqual({ url: '' });
    for (const wrong of [{ url: 'file:///etc/passwd' }, { url: 'not an address' }, { port: 80 }, { idle_minutes: 0 }, { idle_minutes: 61 },
      { licence_accepted: 'yes' }, { distro: '' }, null]) {
      expect(() => voice.settingsOf(wrong), JSON.stringify(wrong)).toThrow();
    }
  });

  it('sends a take its text, its voice and its seed, and a confirmed clone only where the user ticked it', () => {
    const reference = { media: 'm1', start: 1.5, end: 9, transcript: '你好，世界' };
    expect(voice.sayAskedOf({ text: 'Hello (laugh)', reference, seed: 42, confirmed_clone: true, out: 'C:/elsewhere.wav' }))
      .toEqual({ text: 'Hello (laugh)', reference, seed: 42, confirmed_clone: true });
    expect(voice.sayAskedOf({ text: 'Hi', voice: 'Narrator', confirmed_clone: 'yes' })).toEqual({ text: 'Hi', voice: 'Narrator' });
    expect(voice.sayAskedOf({ text: 'Hi', instruction: 'A calm, deep voice.' })).toEqual({ text: 'Hi', instruction: 'A calm, deep voice.' });
    for (const wrong of [{ text: '' }, { text: 'x'.repeat(10001) }, { text: 'Hi', voice: '../escape' }, { text: 'Hi', seed: -1 },
      { text: 'Hi', seed: 2 ** 32 }, { text: 'Hi', reference: { media: 'm1', transcript: '' } }, { text: 'Hi', reference: { media: 'm1', start: 5, end: 2, transcript: 'a' } },
      { text: 'Hi', reference: { path: 'C:/secret.wav', transcript: 'a' } }]) {
      expect(() => voice.sayAskedOf(wrong), JSON.stringify(wrong)).toThrow();
    }
  });

  it('saves a voice from a description or a recording, never from neither', () => {
    expect(voice.saveAskedOf({ name: 'Narrator', instruction: 'Warm.', seed: 7 })).toEqual({ name: 'Narrator', instruction: 'Warm.', seed: 7 });
    expect(voice.saveAskedOf({ name: 'Me', reference: { media: 'm1', transcript: 'a' }, confirmed_clone: true }))
      .toEqual({ name: 'Me', reference: { media: 'm1', transcript: 'a' }, confirmed_clone: true });
    expect(() => voice.saveAskedOf({ name: 'Nothing' })).toThrow();
    expect(() => voice.saveAskedOf({ name: 'a/b', instruction: 'Warm.' })).toThrow();
  });

  it('puts the file of the media of a recording in place of the media, which the program reads', () => {
    const asked = { text: 'Hi', reference: { media: 'm1', start: 0, end: 4, transcript: 'a' } };
    expect(voice.withFile(asked, 'C:/film/talk.wav')).toEqual({ text: 'Hi', reference: { path: 'C:/film/talk.wav', start: 0, end: 4, transcript: 'a' } });
    expect(voice.withFile({ text: 'Hi' }, 'C:/unused.wav')).toEqual({ text: 'Hi' });
  });

  it('writes a take to the folder Voiceover of the project, named by its second, and numbers a second take of the same second', () => {
    const now = new Date(2026, 11, 9, 7, 5, 3);
    const first = voice.takePath('C:/film', now);
    expect(first.replaceAll('\\', '/')).toBe('C:/film/Voiceover/voiceover-20261209-070503.wav');
    const taken = new Set([first]);
    expect(voice.takePath('C:/film', now, (file: string) => taken.has(file)).replaceAll('\\', '/')).toBe('C:/film/Voiceover/voiceover-20261209-070503-2.wav');
  });

  it('reads a line of progress field by field, and none from a result or an error', () => {
    expect(voice.progressOf({ step: 'weights', done: 10, total: 20, message: 'x', other: true })).toEqual({ step: 'weights', done: 10, total: 20, message: 'x' });
    expect(voice.progressOf({ step: 'mystery', sentence: 1.5 })).toEqual({ step: 'check' });
    expect(voice.progressOf({ step: 'say', result: {} })).toBeNull();
    expect(voice.progressOf({ result: 'installed' })).toBeNull();
    expect(voice.answerOf({ result: 'installed' })).toEqual({ ok: true, result: 'installed' });
    expect(voice.answerOf({ platform: 'wsl', installed: false })).toEqual({ ok: true, result: { platform: 'wsl', installed: false } });
    expect(voice.answerOf({ error: { code: 'licence', message: 'Accept it.' } })).toEqual({ ok: false, error: { code: 'licence', message: 'Accept it.' } });
  });
});
