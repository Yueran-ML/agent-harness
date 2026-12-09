// Look for what lies over something else in a running Clavilux: each page of the studio, each section of the settings, each
// panel of the Project Settings and the conversation, at several sizes of the window. The window is resized through Windows
// (an emulated viewport is not zoomed as the window is, and the shell zooms the window out where the studio has no room);
// elsewhere the window is taken at the size it has.
//
// Start the desktop with --remote-debugging-port=<port> and a project with its studio open, then
//   node scripts/check-overlaps.mjs [--port 9229] [--sizes 1000x700,1600x1000,2400x1400] [--only studio,settings,project,conversation]
// It prints each view and what overlaps in it, and ends with 1 where anything does.
import { execFileSync } from 'node:child_process';

const option = (name, fallback) => { const at = process.argv.indexOf(`--${name}`); return at > 0 ? process.argv[at + 1] : fallback; };
const port = Number(option('port', '9229'));
const sizes = option('sizes', '1000x700,1600x1000,2400x1400').split(',').map(each => each.split('x').map(Number));
const only = new Set(option('only', 'studio,settings,project,conversation').split(','));
const PAGES = ['media', 'cut', 'edit', 'fusion', 'color', 'photo', 'fairlight', 'deliver'];

/** Runs in the page: the pairs of visible things that overlap, where one of them is drawn over the other. */
function overlapsInPage() {
  const shown = e => {
    const style = getComputedStyle(e);
    if (style.visibility === 'hidden' || style.display === 'none' || Number(style.opacity) === 0) return false;
    const box = e.getBoundingClientRect();
    return box.width > 2 && box.height > 2 && box.bottom > 0 && box.right > 0 && box.top < innerHeight && box.left < innerWidth;
  };
  const hasText = e => [...e.childNodes].some(node => node.nodeType === 3 && node.textContent.trim());
  const things = [...document.querySelectorAll('button,input,select,textarea,svg,img,canvas,label,span,strong,small,p,h1,h2,h3,a,td,th,div')]
    .filter(e => (e.matches('button,input,select,textarea,svg,img,canvas') || hasText(e)) && shown(e) && !e.closest('svg *'))
    // What a closed <details> folds away is laid out but not shown.
    .filter(e => !e.closest('details:not([open]) > :not(summary)'));
  // Where a sheet lies over the page, only what is in it counts: the page under it is meant to be covered.
  const sheet = [...document.querySelectorAll('dialog[open], [role=dialog]')].filter(shown).at(-1);
  // What is inside a control is the control's own: only the control counts.
  const counted = things.filter(e => (!sheet || sheet.contains(e)) && !(e.parentElement?.closest('button,select,label') && !e.matches('input')));
  // Each box as much of it as its clipping ancestors let be seen.
  const seen = e => {
    const box = e.getBoundingClientRect();
    let r = { l: box.left, t: box.top, r: box.right, b: box.bottom };
    for (let up = e.parentElement; up; up = up.parentElement) {
      const style = getComputedStyle(up);
      if (style.overflowX === 'visible' && style.overflowY === 'visible') continue;
      const c = up.getBoundingClientRect();
      r = { l: Math.max(r.l, c.left), t: Math.max(r.t, c.top), r: Math.min(r.r, c.right), b: Math.min(r.b, c.bottom) };
    }
    return r;
  };
  const boxes = counted.map(e => ({ e, r: seen(e) })).filter(each => each.r.r - each.r.l > 2 && each.r.b - each.r.t > 2);
  const name = e => `${(e.innerText || e.value || e.getAttribute('aria-label') || e.getAttribute('title') || e.tagName).trim().replace(/\s+/g, ' ').slice(0, 24)}<${
    e.getAttribute('data-test') || (typeof e.className === 'string' ? e.className.split(' ')[0] : '') || e.tagName.toLowerCase()}>`;
  // What is drawn over a picture on purpose: the name and the speed of a clip over its waveform or its frames, the graticule
  // of a scope over its picture.
  const picture = e => e.matches('svg,canvas,img');
  const host = e => e.closest('.timeline-clip') ?? e.parentElement?.closest('[class*=scope]');
  const found = new Set();
  for (let i = 0; i < boxes.length; i += 1) for (let j = i + 1; j < boxes.length; j += 1) {
    const a = boxes[i], b = boxes[j];
    if (a.e.contains(b.e) || b.e.contains(a.e)) continue;
    if ((picture(a.e) || picture(b.e)) && host(a.e) && host(a.e) === host(b.e)) continue;
    const width = Math.min(a.r.r, b.r.r) - Math.max(a.r.l, b.r.l), height = Math.min(a.r.b, b.r.b) - Math.max(a.r.t, b.r.t);
    if (width <= 3 || height <= 3) continue;
    const x = (Math.max(a.r.l, b.r.l) + Math.min(a.r.r, b.r.r)) / 2, y = (Math.max(a.r.t, b.r.t) + Math.min(a.r.b, b.r.b)) / 2;
    const top = document.elementFromPoint(x, y);
    if (top && (a.e.contains(top) || b.e.contains(top) || top.contains(a.e) || top.contains(b.e)))
      found.add(`${name(a.e)}  over  ${name(b.e)}  at ${Math.round(x)},${Math.round(y)} (${Math.round(width)}×${Math.round(height)})`);
  }
  return [...found];
}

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
