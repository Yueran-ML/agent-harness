// What the window for the bot of WeCom can ask of the shell, and nothing else of the system.
const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('claviluxWecom', {
  context: () => ipcRenderer.invoke('clavilux-wecom:context'),
  store: (document) => ipcRenderer.invoke('clavilux-wecom:store', document),
  openPage: (address) => ipcRenderer.invoke('clavilux-wecom:open-page', address),
  close: () => ipcRenderer.invoke('clavilux-wecom:close'),
});
