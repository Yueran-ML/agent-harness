// What the window of the pet can ask of the shell, and nothing else of the system.
const { contextBridge, ipcRenderer } = require('electron');
const subscribe = (channel, callback) => {
  const listener = (_event, value) => callback(value);
  ipcRenderer.on(channel, listener);
  return () => ipcRenderer.removeListener(channel, listener);
};
contextBridge.exposeInMainWorld('claviluxPet', {
  // A press of the left button with Control is the right click on a Mac, and the page goes by the system.
  platform: process.platform,
  ready: () => ipcRenderer.invoke('clavilux-pet:ready'),
  onShown: (callback) => subscribe('clavilux-pet:shown', callback),
  onSheet: (callback) => subscribe('clavilux-pet:sheet', callback),
  passThrough: (ignore) => ipcRenderer.send('clavilux-pet:pass-through', ignore),
  click: () => ipcRenderer.invoke('clavilux-pet:click'),
  drag: (phase) => ipcRenderer.invoke('clavilux-pet:drag', phase),
  menu: () => ipcRenderer.invoke('clavilux-pet:menu'),
});
