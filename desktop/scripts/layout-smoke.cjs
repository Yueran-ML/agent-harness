// Run the built renderer in an isolated, hidden Electron window with the replay workspace.
// No preload, debugging port, native service or access to an existing application profile.
const { app, BrowserWindow } = require('electron');
const path = require('node:path');

async function smoke() {
  const { overlapsInPage } = await import('./overlaps.mjs');
  const win = new BrowserWindow({
    width: 760, height: 640, show: false, paintWhenInitiallyHidden: true,
    webPreferences: { partition: 'layout-smoke', sandbox: true, contextIsolation: true, backgroundThrottling: false },
  });
  win.webContents.setAudioMuted(true);
  const run = source => win.webContents.executeJavaScript(source);
  const visible = name => `[...document.querySelectorAll('[data-test="${name}"]')].find(node => node.getClientRects().length)`;
  const shown = async name => {
    const deadline = Date.now() + 15000;
    while (Date.now() < deadline) {
      if (await run(`Boolean(${visible(name)})`)) return;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    throw new Error(`No visible ${name} at minimum size`);
  };
  let failed = false;
  const check = async name => {
    await run('document.fonts.ready.then(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true)))))');
    const overlaps = await run(`(${overlapsInPage.toString()})()`);
    console.log(name, overlaps);
    if (overlaps.length) failed = true;
  };
  try {
    const page = path.join(__dirname, '../dist/index.html');
    await win.loadFile(page);
    await run("localStorage.setItem('clavilux-opening','seen')");
    await win.loadFile(page);
    await shown('composer');
    await check('conversation');
    if (!await run(`Boolean(${visible('open-settings')})`)) await run(`${visible('show-tasks')}?.click()`);
    await shown('open-settings');
    await run(`${visible('open-settings')}.click()`);
    await shown('settings-done');
    const count = await run('document.querySelectorAll("[data-test=settings-nav-item]").length');
    if (!count) throw new Error('No settings sections');
    for (let at = 0; at < count; at++) {
      await run(`document.querySelectorAll('[data-test=settings-nav-item]')[${at}].click()`);
      await check('settings ' + at);
    }
    if (failed) throw new Error('Overlaps at minimum window size');
  } finally {
    win.destroy();
  }
}

app.on('window-all-closed', () => {});
const timeout = setTimeout(() => app.exit(1), 120000);
app.whenReady().then(smoke).then(() => app.exit(0), error => {
  console.error(error);
  app.exit(1);
}).finally(() => clearTimeout(timeout));
