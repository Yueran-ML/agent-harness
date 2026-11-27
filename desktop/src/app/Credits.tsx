import type { CreditsSentence } from '../messages/credits';
import { useWords } from './locale';
import './Credits.css';

/** One piece of the software or the data of others. */
export type Credit = {
  /** Its name, as its makers write it. */
  name: string;
  /** Its licence, by its SPDX identifier, or as its makers name it. */
  licence: string;
  /** Its page, which a click on its name opens in the browser of the system. */
  page: string;
  /** What Columbina does with it. */
  use: CreditsSentence;
  /** What its licence or its makers ask to be said of it, where they ask something. */
  notices?: readonly CreditsSentence[];
};

/** The software and the data that the application brings, in the order in which they are listed. */
export const SOFTWARE: readonly Credit[] = [
  { name: 'FFmpeg', licence: 'LGPL-3.0-or-later', page: 'https://ffmpeg.org', use: 'Reads, writes and converts video and sound.' },
  { name: 'OpenColorIO', licence: 'BSD-3-Clause', page: 'https://opencolorio.org', use: 'Manages colour, with the ACES configs that are built into it.' },
  { name: 'LibRaw', licence: 'CDDL-1.0', page: 'https://www.libraw.org', use: 'Reads the raw files of cameras.' },
  {
    name: 'Lensfun',
    licence: 'CC BY-SA 3.0',
    page: 'https://lensfun.github.io',
    use: 'Finds the corrections of a lens.',
    notices: [
      "Lens profiles from the Lensfun project's database, CC BY-SA 3.0.",
      'Changed files of the database would be released under the same licence.',
    ],
  },
  {
    name: 'ONNX Runtime',
    licence: 'MIT',
    page: 'https://onnxruntime.ai',
    use: 'Runs the models of the Photo page on the processor, and on the graphics card when it is chosen.',
  },
  {
    name: 'Independent JPEG Group',
    licence: 'IJG',
    page: 'https://ijg.org',
    use: 'FFmpeg holds code of libjpeg for its discrete cosine transforms.',
    notices: ['This software is based in part on the work of the Independent JPEG Group.'],
  },
];

/** What is said of a model of MediaPipe, which the Columbina project made ONNX of. */
const FROM_MEDIAPIPE: readonly CreditsSentence[] = ['Converted to ONNX from the models of MediaPipe by the Columbina project.'];

/** The models that the Photo page downloads when they are first used, in the order in which they are listed. */
export const MODELS: readonly Credit[] = [
  { name: 'BlazeFace (MediaPipe)', licence: 'Apache-2.0', page: 'https://ai.google.dev/edge/mediapipe', use: 'Finds the faces in a photo.', notices: FROM_MEDIAPIPE },
  { name: 'Face Landmarker (MediaPipe)', licence: 'Apache-2.0', page: 'https://ai.google.dev/edge/mediapipe', use: 'Finds the points of a face.', notices: FROM_MEDIAPIPE },
  { name: 'Pose Landmarker (MediaPipe)', licence: 'Apache-2.0', page: 'https://ai.google.dev/edge/mediapipe', use: 'Finds the pose of a person.', notices: FROM_MEDIAPIPE },
  {
    name: 'Selfie Multiclass Segmentation (MediaPipe)',
    licence: 'Apache-2.0',
    page: 'https://ai.google.dev/edge/mediapipe',
    use: 'Tells hair, skin, clothes and the background apart.',
    notices: FROM_MEDIAPIPE,
  },
  {
    name: 'MI-GAN',
    licence: 'MIT',
    page: 'https://github.com/Picsart-AI-Research/MI-GAN',
    use: 'Fills what is removed from a photo.',
    notices: ['MI-GAN was trained on the Places2 dataset, which its makers offer for non-commercial research and education only.'],
  },
  { name: 'EfficientSAM', licence: 'Apache-2.0', page: 'https://github.com/yformer/EfficientSAM', use: 'Selects an object that is clicked, and the sky.' },
  { name: 'BiRefNet', licence: 'MIT', page: 'https://github.com/ZhengPeng7/BiRefNet', use: 'Selects the subject of a photo.' },
  { name: 'MODNet', licence: 'Apache-2.0', page: 'https://github.com/ZHKKKe/MODNet', use: 'Selects the people in a photo.' },
  {
    name: 'Real-ESRGAN',
    licence: 'BSD-3-Clause',
    page: 'https://github.com/xinntao/Real-ESRGAN',
    use: 'Makes a photo two or four times as large.',
    notices: ['Converted to ONNX from the models of Real-ESRGAN by the Columbina project.'],
  },
];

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
 * Columbina brings, and the models that it downloads when they are first used, each with its
 * licence, what Columbina does with it, and what its licence or its makers ask to be said (the
 * attribution of the database of Lensfun, the training data of MI-GAN, the Independent JPEG Group,
 * the models made ONNX by the Columbina project). The names, the licences and the pages are not
 * translated; the words are those of `messages/credits.ts`. The whole notices are beside the
 * engine (`THIRD_PARTY_ENGINE.md` and `licenses/`), and the licence files of a model beside it.
 */
export function Credits({ onOpen }: { onOpen: (url: string) => void }) {
  const words = useWords();
  const labels = words.label.app.credits;
  const hints = words.hint.app.credits;
  return <section className="setting" data-test="credits">
    <h3>{labels['Credits and licences']}</h3>
    <p className="caption">{hints['Columbina is made with the software and the data of others, each under its own licence.']}</p>
    <ul className="credits" data-test="credits-software">
      {SOFTWARE.map(credit => <Row key={credit.name} credit={credit} onOpen={onOpen} />)}
    </ul>
    <div className="overline credits-title">{labels['Models that are downloaded when they are first used']}</div>
    <ul className="credits" data-test="credits-models">
      {MODELS.map(credit => <Row key={credit.name} credit={credit} onOpen={onOpen} />)}
    </ul>
    <p className="caption">{hints['Their whole notices and the texts of their licences come with the application, beside its engine.']}</p>
  </section>;
}
