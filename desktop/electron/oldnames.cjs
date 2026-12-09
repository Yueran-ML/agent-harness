// What a version of the application that was still called Columbina left behind, read by Clavilux: its variables of the
// environment, its folders (the home of the program, the folder of the assistants and the chat beside it, the user data of
// Electron, the folder of AI models on Windows, the folder of a project) and the marks that it wrote into files. The
// service in Python moves the same folders by the same rules (`src/clavilux`), so that whichever starts first does it and
// the result is the same.
const { existsSync, lstatSync, readlinkSync, renameSync, statSync } = require('node:fs');
const os = require('node:os');
const path = require('node:path');

/** The old name and the new one, as each is written. */
const OLD = { name: 'Columbina', dot: '.columbina', variable: 'COLUMBINA_', mark: 'columbina' };
const NEW = { name: 'Clavilux', dot: '.clavilux', variable: 'CLAVILUX_', mark: 'clavilux' };

/**
 * Copy every `COLUMBINA_X` of an environment to `CLAVILUX_X` where that is not set, so that what the user set for Columbina
 * holds, and the processes started from here inherit it. Windows takes the names of variables in any case. Answers the names
 * that were copied.
 */
function carryEnvironment(env, platform) {
  const carried = [];
  for (const name of Object.keys(env)) {
    const upper = platform === 'win32' ? name.toUpperCase() : name;
    if (!upper.startsWith(OLD.variable) || upper.length === OLD.variable.length) continue;
    const named = NEW.variable + upper.slice(OLD.variable.length);
    if (env[named] !== undefined) continue;
    env[named] = env[name];
    carried.push(named);
  }
  return carried;
}

/** Whether something lies at a path, a link that leads nowhere among it. */
function there(at) {
  try {
    lstatSync(at);
    return true;
  } catch {
    return existsSync(at);
  }
}
/** Whether a path is a folder. */
function isFolder(at) {
  try { return statSync(at).isDirectory(); } catch { return false; }
}

/**
 * Rename the folder of the old name to the new one, once: only where nothing lies at the new path and the old is a folder.
 * Answers the folder to use (`folder`), whether it was moved here (`moved`), and why it could not be (`error`), in which
 * case the old folder is used for this run. Where another process moved it meanwhile, the new one is used.
 */
function moveFolder(from, to) {
  if (there(to) || !isFolder(from)) return { folder: to, moved: false, error: null };
  try {
    renameSync(from, to);
    return { folder: to, moved: true, error: null };
  } catch (error) {
    if (isFolder(to) && !isFolder(from)) return { folder: to, moved: false, error: null };
    return { folder: from, moved: false, error };
  }
}

/**
 * The home of the program before it is moved: the folder that `CLAVILUX_HOME` names (after `carryEnvironment`, also one
 * that `COLUMBINA_HOME` named), which is the user's and never moved, else `.clavilux` in the user's folder.
 */
function homeOf(env, userHome) {
  const named = env[`${NEW.variable}HOME`];
  return named ? { folder: named, named: true } : { folder: path.join(userHome, NEW.dot), named: false };
}
/**
 * Move `~/.columbina` to `~/.clavilux` where the home is not named by the environment. Answers as `moveFolder`, and for a
 * home that is named, that folder as it is.
 */
function moveHome(env, userHome) {
  const home = homeOf(env, userHome);
  if (home.named) return { folder: home.folder, moved: false, error: null };
  return moveFolder(path.join(userHome, OLD.dot), home.folder);
}
/**
 * The folder beside the home of the program where the assistants and the chat work (`Clavilux`, beside `.clavilux`), moved
 * from `Columbina` there where it is not yet.
 */
function moveBeside(home) {
  const parent = path.dirname(home);
  return moveFolder(path.join(parent, OLD.name), path.join(parent, NEW.name));
}

/**
 * Whether another application of Chromium runs over a folder of user data: on macOS and Linux it holds `SingletonLock` there,
 * a link to `<host>-<process>`. On Windows a folder in use cannot be renamed, which says it.
 */
function heldByChromium(folder, platform, alive) {
  if (platform === 'win32') return false;
  let target;
  try { target = readlinkSync(path.join(folder, 'SingletonLock')); } catch { return false; }
  const at = target.lastIndexOf('-');
  const host = target.slice(0, at);
  const pid = Number(target.slice(at + 1));
  if (at <= 0 || !Number.isSafeInteger(pid) || pid <= 0) return false;
  if (host !== os.hostname()) return true;
  return alive(pid);
}
/**
 * Move the user data of Electron from the folder of the old name in `appData` to that of the new one (`userData`), before
 * anything reads it. Where an application of Columbina still runs over it, or it cannot be moved, it stays, and is used for
 * this run. A folder of user data named another way (`--user-data-dir`) is the user's and is left alone.
 */
function moveUserData(appData, userData, platform, alive) {
  const from = path.join(appData, OLD.name);
  const to = path.join(appData, NEW.name);
  if (path.resolve(userData) !== path.resolve(to)) return { folder: userData, moved: false, error: null };
  if (!there(to) && isFolder(from) && heldByChromium(from, platform, alive)) {
    return { folder: from, moved: false, error: new Error(`An application of ${OLD.name} runs over ${from}.`) };
  }
  return moveFolder(from, to);
}

/**
 * The name of the folder of the program in a project folder: `.clavilux`, moved from `.columbina` the first time it is
 * needed. Answers as `moveFolder`, with the name (`name`) of the folder to use.
 */
function moveProjectFolder(project) {
  const moved = moveFolder(path.join(project, OLD.dot), path.join(project, NEW.dot));
  return { ...moved, name: path.basename(moved.folder) };
}
/** Whether a name is that of the folder of the program in a project, under either name. */
const isProjectFolderName = (name) => name === NEW.dot || name === OLD.dot;

/**
 * On Windows, move the folder of the AI models in the local application data from the old name to the new one, where
 * `CLAVILUX_AI_HOME` names none (see `aiRoot` of models.cjs, and the engine's `paths.rs`). Elsewhere the models lie in the
 * home of the program, which moves as a whole. Answers as `moveFolder`, or null where there is nothing of the kind to move.
 */
function moveAiRoot(env, platform) {
  if (platform !== 'win32' || env[`${NEW.variable}AI_HOME`] || !env.LOCALAPPDATA || !path.isAbsolute(env.LOCALAPPDATA)) return null;
  return moveFolder(path.join(env.LOCALAPPDATA, OLD.name), path.join(env.LOCALAPPDATA, NEW.name));
}

module.exports = {
  OLD, NEW, carryEnvironment, moveFolder, homeOf, moveHome, moveBeside, heldByChromium, moveUserData, moveProjectFolder,
  isProjectFolderName, moveAiRoot,
};
