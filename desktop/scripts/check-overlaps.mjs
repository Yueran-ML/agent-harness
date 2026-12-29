// Look for what lies over something else in a running Clavilux: each page of the studio, each section of the settings, each
// panel of the Project Settings and the conversation, at several sizes of the window. The window is resized through Windows
// (an emulated viewport is not zoomed as the window is, and the shell zooms the window out where the studio has no room);
// elsewhere the window is taken at the size it has.
//
// Start the desktop with --remote-debugging-port=<port> and a project with its studio open, then
//   node scripts/check-overlaps.mjs [--port 9229] [--sizes 760x640,1000x700,1600x1000,2400x1400] [--only studio,settings,project,conversation]
// It prints each view and what overlaps in it, and ends with 1 where anything does.
import { execFileSync } from 'node:child_process';

const option = (name, fallback) => { const at = process.argv.indexOf(`--${name}`); return at > 0 ? process.argv[at + 1] : fallback; };
const port = Number(option('port', '9229'));
const sizes = option('sizes', '760x640,1000x700,1600x1000,2400x1400').split(',').map(each => each.split('x').map(Number));
const only = new Set(option('only', 'studio,settings,project,conversation').split(','));
const PAGES = ['media', 'cut', 'edit', 'fusion', 'color', 'photo', 'fairlight', 'deliver'];

import { overlapsInPage } from './overlaps.mjs';

const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const target = targets.find(each => each.type === 'page' && each.url.includes('index.html'));
if (!target) throw new Error(`No page of Clavilux answers on port ${port}.`);
const socket = new WebSocket(target.webSocketDebuggerUrl);
let id = 0;
const waiting = new Map();
socket.onmessage = event => { const message = JSON.parse(event.data); waiting.get(message.id)?.(message); waiting.delete(message.id); };
const call = (method, params = {}) => new Promise(resolve => { id += 1; waiting.set(id, resolve); socket.send(JSON.stringify({ id, method, params })); });
const evaluate = async expression => {
  const answer = (await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })).result;
  if (answer?.exceptionDetails) throw new Error(answer.exceptionDetails.exception?.description ?? answer.exceptionDetails.text);
  return answer?.result?.value;
};
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const click = selector => evaluate(`(() => { const e = ${selector}; if (!e) return false; e.click(); return true; })()`);
const visible = test => `[...document.querySelectorAll('[data-test=${test}]')].find(e => e.getClientRects().length > 0)`;
const escape = async () => {
  for (const type of ['keyDown', 'keyUp']) await call('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await wait(800);
};
await new Promise(resolve => { socket.onopen = resolve; });

/** Sizes the window that has the page, in pixels of the screen, through Windows; false elsewhere. */
const resize = (width, height) => {
  if (process.platform !== 'win32') return false;
  const script = `Add-Type @"
using System; using System.Runtime.InteropServices;
public static class ClaviluxWindow {
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int ht, uint flags);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
}
"@
$p = Get-Process electron, Clavilux -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like '*Clavilux' } | Select-Object -First 1
if (-not $p) { exit 3 }
[ClaviluxWindow]::ShowWindow($p.MainWindowHandle, 9) | Out-Null
[ClaviluxWindow]::SetWindowPos($p.MainWindowHandle, [IntPtr]::Zero, 40, 40, ${width}, ${height}, 0x0014) | Out-Null`;
  execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { stdio: 'ignore' });
  return true;
};

const report = [];
let overlaps = 0;
const look = async label => {
  await wait(1200);
  const found = await evaluate(`(${overlapsInPage.toString()})()`);
  overlaps += found.length;
  report.push(`${found.length === 0 ? 'ok  ' : 'FAIL'} ${label}${found.map(each => `\n       ${each}`).join('')}`);
};

for (const [width, height] of process.platform === 'win32' ? sizes : [[0, 0]]) {
  const size = resize(width, height) ? `${width}x${height}` : 'as it is';
  // The shell may zoom the window after it is resized: look once its size and its zoom have held for a second.
  let before = '';
  for (let tries = 0; tries < 20; tries += 1) {
    await wait(1000);
    const now = await evaluate('`${innerWidth}x${innerHeight}@${devicePixelRatio}`');
    if (now === before) break;
    before = now;
  }
  if (only.has('studio')) {
    if (!await evaluate(`!!document.querySelector('[data-test=studio]')`)) await click(visible('open-studio'));
    await wait(2500);
    for (const page of PAGES) {
      if (!await click(`document.querySelector('[data-test="page-${page}"]')`)) { report.push(`skip ${size} studio ${page}: no such page here`); continue; }
      await wait(1300);
      await look(`${size} studio ${page}`);
    }
  }
  if (only.has('settings')) {
    await click(`document.querySelector('[data-test=show-tasks]')`);
    await wait(600);
    if (await click(visible('open-settings'))) {
      await wait(1200);
      const sections = await evaluate(`[...document.querySelectorAll('[data-test=settings-nav-item]')].map(e => e.innerText.trim())`);
      for (const [at, section] of sections.entries()) {
        await click(`document.querySelectorAll('[data-test=settings-nav-item]')[${at}]`);
        await look(`${size} settings ${section}`);
      }
      await escape();
    } else report.push(`skip ${size} settings: no button for them`);
  }
  if (only.has('project')) {
    if (await click(`document.querySelector('[data-test=project-settings-open]')`)) {
      await wait(1500);
      const panels = await evaluate(`[...document.querySelectorAll('[data-test^=settings-panel-]')].map(e => e.innerText.trim())`);
      for (const [at, panel] of panels.entries()) {
        await click(`document.querySelectorAll('[data-test^=settings-panel-]')[${at}]`);
        await look(`${size} project settings ${panel}`);
      }
      await escape();
    } else report.push(`skip ${size} project settings: the studio is not open`);
  }
  if (only.has('conversation')) {
    const studio = await click(`document.querySelector('[data-test=close-studio]')`);
    await look(`${size} conversation`);
    if (studio) { await click(visible('open-studio')); await wait(2500); }
  }
}

console.log(report.join('\n'));
console.log(overlaps === 0 ? 'Nothing lies over anything else.' : `${overlaps} overlaps.`);
socket.close();
process.exitCode = overlaps === 0 ? 0 : 1;
