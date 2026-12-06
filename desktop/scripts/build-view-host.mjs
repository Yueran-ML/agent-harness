// Build the host of the engine's view on macOS (native/view-host/view_host.m), a native module of
// Node-API, into build/view-host/view_host.node, which electron/main.cjs loads once the studio
// shows a view on macOS; electron/package.mjs builds it for the package. It is compiled with the
// clang of Xcode or of its command line tools against the headers of Node-API, which are the same
// for every version of Node and of Electron: those of NODE_INCLUDE, else of the Node that runs
// this, else of the Node beside the repository (.deps/node24).
//
//   node scripts/build-view-host.mjs
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const desktop = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
if (process.platform !== 'darwin') {
  console.error('The host of the view is built on macOS only.');
  process.exit(1);
}
const places = process.env.NODE_INCLUDE
  ? [process.env.NODE_INCLUDE]
  : [path.join(path.dirname(process.execPath), '..', 'include', 'node'), path.join(desktop, '..', '.deps', 'node24', 'include', 'node')];
const include = places.find((place) => existsSync(path.join(place, 'node_api.h')));
if (include === undefined) {
  console.error(`No node_api.h in ${places.join(' nor in ')}: name the headers of Node with NODE_INCLUDE.`);
  process.exit(1);
}
const source = path.join(desktop, 'native', 'view-host', 'view_host.m');
const out = path.join(desktop, 'build', 'view-host');
mkdirSync(out, { recursive: true });
const built = path.join(out, 'view_host.node');
const clang = spawnSync('xcrun', [
  'clang', '-bundle', '-undefined', 'dynamic_lookup', '-fobjc-arc', '-O2', '-Wall', '-Wextra', '-Werror',
  '-mmacosx-version-min=12.0', '-arch', 'arm64', '-arch', 'x86_64',
  '-framework', 'AppKit', '-framework', 'QuartzCore', '-I', include, '-o', built, source,
], { stdio: 'inherit' });
if (clang.status !== 0) process.exit(clang.status ?? 1);
console.log(built);
