// What the window for the key can ask of the shell, and nothing else of the system.
const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('claviluxKey', {
  context: () => ipcRenderer.invoke('clavilux-key:context'),
  store: (document) => ipcRenderer.invoke('clavilux-key:store', document),
  check: (document) => ipcRenderer.invoke('clavilux-key:check', document),
  forget: (name) => ipcRenderer.invoke('clavilux-key:forget', name),
  openPage: (address) => ipcRenderer.invoke('clavilux-key:open-page', address),
  close: () => ipcRenderer.invoke('clavilux-key:close'),
});
