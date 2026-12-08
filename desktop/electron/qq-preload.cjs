// What the window for the bot of QQ can ask of the shell, and nothing else of the system.
const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('claviluxQq', {
  context: () => ipcRenderer.invoke('clavilux-qq:context'),
  store: (document) => ipcRenderer.invoke('clavilux-qq:store', document),
  openPage: (address) => ipcRenderer.invoke('clavilux-qq:open-page', address),
  close: () => ipcRenderer.invoke('clavilux-qq:close'),
});
