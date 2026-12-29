import type { CreditsSentence } from '../messages/credits';
import { useWords } from './locale';
import type { Bundled } from './updates';
import './Credits.css';

/** One piece of the software or the data of others. */
export type Credit = {
  /** Its name, as its makers write it. */
  name: string;
  /** Its licence, by its SPDX identifier, or as its makers name it. */
  licence: string;
  /** Its page, which a click on its name opens in the browser of the system. */
  page: string;
  /** What Clavilux does with it. */
  use: CreditsSentence;
  /** What its licence or its makers ask to be said of it, where they ask something. */
  notices?: readonly CreditsSentence[];
  /** Whether a package brings it, by what the package says it brings; a package brings it where this is not given. */
  brought?: (bundled: Bundled) => boolean;
  /** The id of a model in the registry of the engine (engine/crates/infer/src/models.json). */
  id?: string;
};

/** Who holds the copyright of Clavilux, as its LICENSE says. */
export const CLAVILUX_COPYRIGHT = 'Copyright (c) 2026 Yueran Ma';

/** The licence of the FFmpeg of the engine, where the package does not say another. */
export const FFMPEG_LICENCE = 'LGPL-2.1-or-later';

/** The software and the data that the application brings, in the order in which they are listed. */
export const SOFTWARE: readonly Credit[] = [
  { name: 'FFmpeg', licence: FFMPEG_LICENCE, page: 'https://ffmpeg.org', use: 'Reads, writes and converts video and sound.' },
  { name: 'OpenColorIO', licence: 'BSD-3-Clause', page: 'https://opencolorio.org', use: 'Manages color, with the ACES configs that are built into it.' },
  { name: 'LibRaw', licence: 'CDDL-1.0', page: 'https://www.libraw.org', use: 'Reads the raw files of cameras.' },
  {
    name: 'Lensfun',
    licence: 'CC BY-SA 3.0',
    page: 'https://lensfun.github.io',
    use: 'Finds the corrections of a lens.',
    notices: [
      "Lens profiles from the Lensfun project's database, CC BY-SA 3.0.",
      'Changed files of the database would be released under the same license.',
    ],
    brought: bundled => bundled.lensfun,
  },
  {
    name: 'ONNX Runtime',
    licence: 'MIT',
    page: 'https://onnxruntime.ai',
    use: 'Runs the AI models.',
    brought: bundled => bundled.onnxruntime,
  },
  {
    name: 'DirectX Shader Compiler',
    licence: 'Windows SDK',
    page: 'https://github.com/microsoft/DirectXShaderCompiler',
    use: 'Compiles the shaders of the engine for the graphics card.',
    notices: ['It comes from the Windows SDK of Microsoft, whose terms for it are in the notices of the engine.'],
    brought: bundled => bundled.dxc,
  },
  {
    name: 'Signalsmith Stretch',
    licence: 'MIT',
    page: 'https://github.com/Signalsmith-Audio/signalsmith-stretch',
    use: 'Stretches sound in time and shifts its pitch.',
    notices: ['With Signalsmith Linear, under the same license.'],
  },
  {
    name: 'Independent JPEG Group',
    licence: 'IJG',
    page: 'https://ijg.org',
    use: 'FFmpeg holds code of libjpeg for its discrete cosine transforms.',
    notices: ['This software is based in part on the work of the Independent JPEG Group.'],
  },
  { name: 'Electron', licence: 'MIT', page: 'https://www.electronjs.org', use: 'Runs the window of the application.' },
  {
    name: 'Chromium',
    licence: 'BSD-3-Clause',
    page: 'https://www.chromium.org',
    use: 'Draws the pages of the application inside Electron.',
    notices: ['It brings the software of others, each under its own license, which its notices list.'],
  },
  { name: 'Python', licence: 'PSF-2.0', page: 'https://www.python.org', use: 'Runs the agent and its tools.' },
];

/**
 * The models that the application downloads when they are first used, in the order in which they are
 * listed: those of the registry whose files are all pinned, which are the only ones it downloads.
 */
export const MODELS: readonly Credit[] = [
  {
    name: 'Breeze TTS 2',
    licence: 'BreezeBlue Research and Non-Commercial License',
    page: 'https://huggingface.co/BreezeBlue/Breeze-TTS-2',
    use: 'Voice generation. Installed on request on Windows and Linux.',
  },
  {
    id: 'migan',
    name: 'MI-GAN',
    licence: 'MIT',
    page: 'https://github.com/Picsart-AI-Research/MI-GAN',
    use: 'Fills what is removed from a photo.',
    notices: ['MI-GAN was trained on the Places2 dataset, which its makers offer for non-commercial research and education only.'],
  },
  { id: 'efficientsam_ti', name: 'EfficientSAM', licence: 'Apache-2.0', page: 'https://github.com/yformer/EfficientSAM', use: 'Selects an object that is clicked, and the sky.' },
  { id: 'birefnet_lite', name: 'BiRefNet', licence: 'MIT', page: 'https://github.com/ZhengPeng7/BiRefNet', use: 'Selects the subject of a photo.' },
  { id: 'modnet', name: 'MODNet', licence: 'Apache-2.0', page: 'https://github.com/ZHKKKe/MODNet', use: 'Selects the people in a photo.' },
  { id: 'silero_vad', name: 'Silero VAD', licence: 'MIT', page: 'https://github.com/snakers4/silero-vad', use: 'Finds where people speak in a recording.' },
  {
    id: 'vittrack',
    name: 'VitTrack (OpenCV Zoo)',
    licence: 'Apache-2.0',
    page: 'https://github.com/opencv/opencv_zoo',
    use: 'Follows an object through a video.',
  },
];

/** The software of the list that a package brings, by what it says it brings; all of it where nothing is said (from the checkout). */
export function broughtSoftware(bundled: Bundled | null): readonly Credit[] {
  if (bundled === null) return SOFTWARE;
  return SOFTWARE.filter(credit => credit.brought?.(bundled) ?? true)
    .map(credit => (credit.name === 'FFmpeg' ? { ...credit, licence: bundled.ffmpeg } : credit));
}

/** A row of the list: the name, which opens the page, the licence, what it is used for, and its notices. */
function Row({ credit, onOpen }: { credit: Credit; onOpen: (url: string) => void }) {
  const words = useWords();
  const hints = words.hint.app.credits;
  return <li data-test="credit">
    <button
      type="button"
      className="link credit-name"
      title={words.label.app.credits['Open its page']}
      onClick={() => onOpen(credit.page)}
    >
      {credit.name}
    </button>
    <span className="caption mono credit-licence">{credit.licence}</span>
    <p className="caption credit-use">{hints[credit.use]}</p>
    {credit.notices?.map(notice => <p key={notice} className="caption credit-notice" data-test="credit-notice">{hints[notice]}</p>)}
  </li>;
}

/**
 * The credits and licences, which end the settings: the software and the data of others that
 * Clavilux brings (what a package says it brings, `bundled`, or everything from the checkout), and
 * the models that it downloads when they are first used, each with its licence, what Clavilux does
 * with it, and what its licence or its makers ask to be said (the attribution of the database of
 * Lensfun, the training data of MI-GAN, the Independent JPEG Group). The names, the licences and the
 * pages are not translated; the words are those of `messages/credits.ts`. The whole notices are in
 * the folder of the licences of the package, which the About of the settings opens, and the licence
 * files of a model beside it.
 */
export function Credits({ onOpen, bundled = null }: { onOpen: (url: string) => void; bundled?: Bundled | null }) {
  const words = useWords();
  const labels = words.label.app.credits;
  const hints = words.hint.app.credits;
  return <section className="setting" data-test="credits">
    <h3>{labels['Credits and licenses']}</h3>
    <p className="caption">{hints['Clavilux is made with the software and the data of others, each under its own license.']}</p>
    <ul className="credits" data-test="credits-software">
      {broughtSoftware(bundled).map(credit => <Row key={credit.name} credit={credit} onOpen={onOpen} />)}
    </ul>
    <div className="overline credits-title">{labels['Models that are downloaded when they are first used']}</div>
    <ul className="credits" data-test="credits-models">
      {MODELS.map(credit => <Row key={credit.name} credit={credit} onOpen={onOpen} />)}
    </ul>
    <p className="caption">{hints['Their whole notices and the texts of their licenses come with the application, in its folder of licenses.']}</p>
  </section>;
}
