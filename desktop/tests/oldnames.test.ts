/** What Columbina left behind, as oldnames.cjs moves it on the disk itself. */
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import oldNames from '../electron/oldnames.cjs';

const folders: string[] = [];
afterEach(() => { for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true }); });
const scratch = () => {
  const folder = mkdtempSync(path.join(tmpdir(), 'clavilux-oldnames-'));
  folders.push(folder);
  return folder;
};

describe('a folder of the old name', () => {
  it('is renamed to the new one with what it holds, once', () => {
    const home = scratch();
    mkdirSync(path.join(home, '.columbina', 'ai'), { recursive: true });
    writeFileSync(path.join(home, '.columbina', 'workflows.yml'), 'kept');
    const moved = oldNames.moveHome({}, home);
    expect(moved).toEqual({ folder: path.join(home, '.clavilux'), moved: true, error: null });
    expect(readFileSync(path.join(home, '.clavilux', 'workflows.yml'), 'utf8')).toBe('kept');
    expect(existsSync(path.join(home, '.columbina'))).toBe(false);
    expect(oldNames.moveHome({}, home)).toEqual({ folder: path.join(home, '.clavilux'), moved: false, error: null });
  });

  it('is left alone where the new one is there, which is used', () => {
    const home = scratch();
    mkdirSync(path.join(home, '.columbina'));
    mkdirSync(path.join(home, '.clavilux'));
    expect(oldNames.moveHome({}, home)).toEqual({ folder: path.join(home, '.clavilux'), moved: false, error: null });
    expect(existsSync(path.join(home, '.columbina'))).toBe(true);
    // A file of the old name is no folder to move.
    const other = scratch();
    writeFileSync(path.join(other, '.columbina'), '');
    expect(oldNames.moveHome({}, other).moved).toBe(false);
  });

  it('is used where it is when it cannot be renamed', () => {
    const project = scratch();
    mkdirSync(path.join(project, '.columbina'));
    // The rename cannot be made: the old path is a folder, and the new one lies in a folder that is not there.
    const moved = oldNames.moveFolder(path.join(project, '.columbina'), path.join(project, 'none', '.clavilux'));
    expect(moved.folder).toBe(path.join(project, '.columbina'));
    expect(moved.moved).toBe(false);
    expect(moved.error).toBeInstanceOf(Error);
  });

  it('is never moved for a home that the environment names, which is the user\'s', () => {
    const home = scratch();
    mkdirSync(path.join(home, '.columbina'));
    expect(oldNames.moveHome({ CLAVILUX_HOME: path.join(home, 'mine') }, home)).toEqual({ folder: path.join(home, 'mine'), moved: false, error: null });
    expect(existsSync(path.join(home, '.columbina'))).toBe(true);
  });

  it('of a project is .clavilux, from .columbina, by its name', () => {
    const project = scratch();
    expect(oldNames.moveProjectFolder(project)).toMatchObject({ name: '.clavilux', moved: false });
    mkdirSync(path.join(project, '.columbina', 'studio'), { recursive: true });
    expect(oldNames.moveProjectFolder(project)).toMatchObject({ name: '.clavilux', moved: true });
    expect(existsSync(path.join(project, '.clavilux', 'studio'))).toBe(true);
    expect(oldNames.isProjectFolderName('.columbina')).toBe(true);
    expect(oldNames.isProjectFolderName('.clavilux')).toBe(true);
    expect(oldNames.isProjectFolderName('.git')).toBe(false);
  });

  it('beside the home is Columbina, moved to Clavilux', () => {
    const home = scratch();
    mkdirSync(path.join(home, 'Columbina', 'feishu'), { recursive: true });
    expect(oldNames.moveBeside(path.join(home, '.clavilux'))).toEqual({ folder: path.join(home, 'Clavilux'), moved: true, error: null });
    expect(existsSync(path.join(home, 'Clavilux', 'feishu'))).toBe(true);
  });
});

describe('the variables of the old name', () => {
  it('are copied to the new one where that is not set, and nothing else is', () => {
    const env: Record<string, string> = { COLUMBINA_HOME: '/a', COLUMBINA_ENGINE: '/e', CLAVILUX_ENGINE: '/new', COLUMBINA_: 'x', PATH: '/bin' };
    expect(oldNames.carryEnvironment(env, 'linux')).toEqual(['CLAVILUX_HOME']);
    expect(env).toEqual({ COLUMBINA_HOME: '/a', COLUMBINA_ENGINE: '/e', CLAVILUX_ENGINE: '/new', COLUMBINA_: 'x', PATH: '/bin', CLAVILUX_HOME: '/a' });
  });
});
