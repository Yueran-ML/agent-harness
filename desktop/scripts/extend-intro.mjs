// Keep the source clip, slow its last three seconds, and take its sound away, on every system (`npm run assets:extend`).
// FFmpeg and FFprobe must be on PATH. The source and what is made of it lie outside Git, in a directory of artwork given as
// the first argument, by COLUMBINA_ASSET_DIR or by assets.local.json (ASSETS.md).
import { spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** Run a tool of FFmpeg from PATH: whether it went well, and what it wrote where that is `read`; what else it writes is shown. */
function run(tool, args, read = false) {
  const done = spawnSync(tool, args, { encoding: 'utf8', stdio: read ? ['ignore', 'pipe', 'inherit'] : 'inherit' });
  if (done.error?.code === 'ENOENT') throw new Error(`${tool} is not on PATH. See ASSETS.md.`);
  if (done.error) throw done.error;
  return { ok: done.status === 0, out: done.stdout ?? '' };
}
for (const tool of ['ffmpeg', 'ffprobe']) {
  if (spawnSync(tool, ['-version'], { stdio: 'ignore' }).error?.code === 'ENOENT') throw new Error(`${tool} is not on PATH. See ASSETS.md.`);
}

const desktop = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
let assetDirectory = process.argv[2] || process.env.COLUMBINA_ASSET_DIR;
if (!assetDirectory) {
  try {
    assetDirectory = JSON.parse(await readFile(path.join(desktop, 'assets.local.json'), 'utf8')).assetDirectory;
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
}
if (typeof assetDirectory !== 'string' || !path.isAbsolute(assetDirectory)) {
  throw new Error('Give an external artwork directory by its absolute path as the first argument, '
    + 'or set COLUMBINA_ASSET_DIR or assets.local.json to one. See ASSETS.md.');
}
const sourcePath = path.join(assetDirectory, 'columbina-intro.mp4');
const outputPath = path.join(assetDirectory, 'columbina-intro-extended.mp4');

/** What FFprobe says of a file, or the failure given where it cannot say. */
function probe(file, entries, failure) {
  const { ok, out } = run('ffprobe', ['-v', 'error', '-show_entries', entries, '-of', 'json', file], true);
  if (!ok) throw new Error(failure);
  return JSON.parse(out);
}
/** A tag of the container, by its name in any case. */
const tagOf = (probed, name) => Object.entries(probed.format?.tags ?? {}).find(([key]) => key.toLowerCase() === name.toLowerCase())?.[1];
/** A number of seconds as FFmpeg is given it: six decimals at the most, and no nought at the end. */
const seconds = (value) => String(Number(value.toFixed(6)));

const source = probe(sourcePath, 'format=duration:format_tags:stream=codec_type', 'Could not inspect the opening video.');
const requiredTags = ['AIGC', 'UserComment', 'LvMetaInfo'];
for (const tag of requiredTags) {
  if (!tagOf(source, tag)) throw new Error(`The source is missing its required ${tag} provenance tag.`);
}
const duration = Number(source.format?.duration);
if (!Number.isFinite(duration)) throw new Error('Could not inspect the opening video.');
const tailDuration = 3.0;
const tailSpeed = 0.5;
if (duration <= tailDuration) throw new Error('The source clip is too short for the three-second ending.');
const cut = seconds(duration - tailDuration);
const end = seconds(duration);
const extended = seconds(duration - tailDuration + tailDuration / tailSpeed);
const filter = [
  '[0:v:0]split=2[vhead][vtail];',
  `[vhead]trim=end=${cut},setpts=PTS-STARTPTS[vnormal];`,
  `[vtail]trim=start=${cut}:end=${end},setpts=(PTS-STARTPTS)/${tailSpeed}[vslow];`,
  `[vnormal][vslow]concat=n=2:v=1:a=0,tpad=stop_mode=clone:stop_duration=0.3,trim=duration=${extended},format=yuv420p[vout]`,
].join('\n');
const made = run('ffmpeg', [
  '-hide_banner', '-y', '-i', sourcePath, '-filter_complex', filter, '-map', '[vout]', '-an',
  '-c:v', 'libx264', '-preset', 'medium', '-crf', '18', '-fps_mode', 'vfr', '-map_metadata', '0', '-movflags', '+faststart+use_metadata_tags', outputPath,
]);
if (!made.ok) throw new Error('The opening video extension failed.');
const output = probe(outputPath, 'format=duration,size:format_tags:stream=codec_type,codec_name,width,height',
  'Could not inspect the extended opening video.');
for (const tag of requiredTags) {
  if (tagOf(output, tag) !== tagOf(source, tag)) {
    throw new Error(`The extended video did not preserve its ${tag} provenance tag. Do not distribute this output.`);
  }
}
if ((output.streams ?? []).some(stream => stream.codec_type === 'audio')) throw new Error('The extended opening video still contains audio.');
console.log(`Extended video: ${output.format.duration} seconds; no audio; AIGC, UserComment and LvMetaInfo preserved.`);
