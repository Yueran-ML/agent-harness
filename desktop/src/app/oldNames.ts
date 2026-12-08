/**
 * What the pages of Columbina kept in the storage of the window, read by Clavilux: each key that began with `columbina-` or
 * `columbina.` is copied once to the same key that begins with `clavilux` (`columbina-theme-v3` to `clavilux-theme-v3`), where
 * that has nothing yet. The storage moved with the user data of the application; the keys of Columbina are left as they were.
 */

/** A key that Columbina named after itself, with the rest of it. */
const OLD_KEY = /^columbina(?=[-.])/;
/** What says that the keys were copied, so that one the user cleared since is not brought back. */
export const storageCarriedKey = 'clavilux-storage-carried';

/** The key of Clavilux for a key of Columbina, or null for any other key. */
export function newKeyOf(key: string): string | null {
  return OLD_KEY.test(key) ? key.replace(OLD_KEY, 'clavilux') : null;
}

/** Copy the keys of Columbina to those of Clavilux, once. Answers the keys that were written. */
export function carryOldStorage(storage: Storage): string[] {
  const carried: string[] = [];
  try {
    if (storage.getItem(storageCarriedKey) !== null) return carried;
    const keys: string[] = [];
    for (let at = 0; at < storage.length; at += 1) {
      const key = storage.key(at);
      if (key !== null) keys.push(key);
    }
    for (const key of keys) {
      const named = newKeyOf(key);
      const value = storage.getItem(key);
      if (named === null || value === null || storage.getItem(named) !== null) continue;
      storage.setItem(named, value);
      carried.push(named);
    }
    storage.setItem(storageCarriedKey, '1');
  } catch { /* Storage that cannot be read or written is tried again at the next start. */ }
  return carried;
}
