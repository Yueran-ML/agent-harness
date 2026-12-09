// What the window for the app of Feishu can ask of the shell, and nothing else of the system.
const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('claviluxFeishu', {
  context: () => ipcRenderer.invoke('clavilux-feishu:context'),
  store: (document) => ipcRenderer.invoke('clavilux-feishu:store', document),
  openPage: (address) => ipcRenderer.invoke('clavilux-feishu:open-page', address),
  close: () => ipcRenderer.invoke('clavilux-feishu:close'),
});
