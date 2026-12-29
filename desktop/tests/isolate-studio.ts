import { beforeEach } from 'vitest';

// A remount in the same test should restore its page. A different test using the same
// fixture directory must start with no page or timeline chosen.
beforeEach(() => {
  if (typeof window === 'undefined') return;
  for (const key of Object.keys(window.localStorage)) {
    if (key.startsWith('clavilux.studio.last:')) window.localStorage.removeItem(key);
  }
});
