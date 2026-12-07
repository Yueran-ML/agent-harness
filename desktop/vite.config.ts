import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
// The notices of the packages of npm that the page bundles, written into dist/ by the build.
import { npmNotices } from './scripts/npm-notices.mjs';

export default defineConfig({
  plugins: [react(), npmNotices()],
  base: './',
  server: { watch: { ignored: ['**/release/**', '**/dist/**'] } },
  build: {
    // Every asset is written as a file. Vite would put a small one into the
    // stylesheet as a `data:` address, and the page refuses a font that comes
    // that way: its policy is `font-src 'self'`.
    assetsInlineLimit: 0,
    rollupOptions: {
      // The pages: the application, the window that takes a key, the ones that take the app of
      // Feishu, the bot of WeCom and the bot of QQ, the window of the pet, and the floating window of
      // the video scopes of the Color page.
      input: { index: 'index.html', key: 'key.html', feishu: 'feishu.html', wecom: 'wecom.html', qq: 'qq.html', pet: 'pet.html', scopes: 'scopes.html' },
      output: {
        entryFileNames: 'assets/[name].js',
        chunkFileNames: 'assets/[name].js',
        assetFileNames: 'assets/[name][extname]',
      },
    },
  },
});
