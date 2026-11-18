import { describe, expect, it } from 'vitest';
import {
  applyOp, currentLook, emptyGrade, FIRST_VERSION, frameCanvas, newPhoto, newVersionName, PHOTO_LABELS,
  type GradeNode, type Media, type Op, type Photo, type Project,
} from '../src/studio/engine';
import {
  addAlbum, addPhotos, addVersion, chooseVersion, moveAlbum, movePhotos, photoGrade, putPhotos, removeAlbum, removePhotos,
  removeVersion, renameAlbum, renameVersion, setPhotoFrame, setPhotos, takePhotos,
} from '../src/studio/photos';

const still = (id: string): Media => ({
  id, name: `${id}.jpg`, bin: null, mark_in: null, mark_out: null, path: `C:\\photos\\${id}.jpg`,
  identity: { size: 1000, modified_us: 1_790_000_000_000_000, digest: '0'.repeat(64) },
  facts: {
    duration: { ticks: 1, scale: 25 },
    video: { still: true, width: 6000, height: 4000, rate: { num: 25, den: 1 }, codec: 'mjpeg', bits: 8, rotation: 0 },
    audio: null,
  },
});
const project = (): Project => ({ schema: 6, next_id: 10, bins: [], groups: [], media: [still('m1'), still('m2')], timelines: [] });

/** `op` as the engine gives it back done: every photo with the id that it is given, in order from `first`. */
function named(op: Op, first: number): Op {
  if (op.op !== 'add_photos') return op;
  return { ...op, photos: op.photos.map((placed, k) => ({ ...placed, photo: { ...placed.photo, id: `p${first + k}` } })) };
}

const ids = (project: Project) => (project.photos ?? []).map(photo => photo.id);

describe('the operations on photos that the desktop writes', () => {
  it('adds a photo of each still into an album in a row, each one version of the whole picture', () => {
    const op = addPhotos(['m1', 'm2'], { id: 'l3', at: 1 });
    expect(op).toEqual({ op: 'add_photos', photos: [
      { photo: newPhoto('m1'), albums: [{ album: 'l3', at: 1 }] },
      { photo: newPhoto('m2'), albums: [{ album: 'l3', at: 2 }] },
    ] });
    expect(addPhotos(['m1'])).toEqual({ op: 'add_photos', photos: [{ photo: newPhoto('m1') }] });
    expect(addPhotos(['m1'], { id: 'l3' })).toEqual({ op: 'add_photos', photos: [{ photo: newPhoto('m1'), albums: [{ album: 'l3' }] }] });
    const photo = newPhoto('m1');
    expect(photo).toEqual({
      id: '', media: 'm1', version: 0, rating: 0, flag: 'none', label: null,
      versions: [{ name: FIRST_VERSION, grade: emptyGrade(), frame: { crop: null, angle: 0, turns: 0, flip_horizontal: false, flip_vertical: false } }],
    });
    expect(currentLook(photo).name).toBe('Version 1');
  });

  it('writes the other operations with the fields the engine takes', () => {
    expect(setPhotos(['p1', 'p2'], { rating: 3, label: null })).toEqual({ op: 'set_photos', photos: [
      { id: 'p1', rating: 3, label: null }, { id: 'p2', rating: 3, label: null },
    ] });
    expect(removePhotos(['p1'])).toEqual({ op: 'remove_photos', photos: ['p1'] });
    expect(addVersion('p1')).toEqual({ op: 'add_version', photo: 'p1' });
    expect(addVersion('p1', null, 0)).toEqual({ op: 'add_version', photo: 'p1', index: 0 });
    expect(removeVersion('p1', 1)).toEqual({ op: 'remove_version', photo: 'p1', index: 1 });
    expect(renameVersion('p1', 0, 'Warm')).toEqual({ op: 'set_version', photo: 'p1', index: 0, name: 'Warm' });
    expect(chooseVersion('p1', 2)).toEqual({ op: 'choose_version', photo: 'p1', index: 2 });
    expect(addAlbum('Trip')).toEqual({ op: 'add_album', album: { id: '', name: 'Trip', photos: [] } });
    expect(addAlbum('Trip', ['p1'], 0)).toEqual({ op: 'add_album', album: { id: '', name: 'Trip', photos: ['p1'] }, index: 0 });
    expect(removeAlbum('l1')).toEqual({ op: 'remove_album', id: 'l1' });
    expect(renameAlbum('l1', 'Picks')).toEqual({ op: 'set_album', id: 'l1', name: 'Picks' });
    expect(moveAlbum('l1', 0)).toEqual({ op: 'move_album', id: 'l1', index: 0 });
    expect(putPhotos('l1', ['p1'])).toEqual({ op: 'put_photos', album: 'l1', photos: ['p1'] });
    expect(putPhotos('l1', ['p1'], 0)).toEqual({ op: 'put_photos', album: 'l1', photos: ['p1'], at: 0 });
    expect(takePhotos('l1', ['p1'])).toEqual({ op: 'take_photos', album: 'l1', photos: ['p1'] });
    expect(movePhotos('l1', ['p1'], 1)).toEqual({ op: 'move_photos', album: 'l1', photos: ['p1'], at: 1 });
    expect(photoGrade('p1')).toEqual({ level: 'photo', photo: 'p1' });
    expect(PHOTO_LABELS).toHaveLength(16);
    expect([PHOTO_LABELS[0], PHOTO_LABELS[15]]).toEqual(['orange', 'chocolate']);
  });
});

describe('the photos of the copy of the project', () => {
  /** The project with album l10 holding p11 (m1) and p12 (m2), and album l13 holding p12. */
  function library(): Project {
    let copy = applyOp(project(), { op: 'add_album', album: { id: 'l10', name: 'Trip', photos: [] } });
    copy = applyOp(copy, named(addPhotos(['m1', 'm2'], { id: 'l10' }), 11));
    return applyOp(copy, { op: 'add_album', album: { id: 'l13', name: 'Picks', photos: ['p12'] } });
  }

  it('writes no photos and no albums where there are none, as the engine writes the project', () => {
    const copy = library();
    expect(ids(copy)).toEqual(['p11', 'p12']);
    expect(copy.albums).toEqual([{ id: 'l10', name: 'Trip', photos: ['p11', 'p12'] }, { id: 'l13', name: 'Picks', photos: ['p12'] }]);
    const emptied = applyOp(applyOp(applyOp(copy, removePhotos(['p11', 'p12'])), removeAlbum('l10')), removeAlbum('l13'));
    expect('photos' in emptied).toBe(false);
    expect('albums' in emptied).toBe(false);
    expect(emptied).toEqual(project());
  });

  it('takes photos out of every album, and puts them back where the inverse says', () => {
    const copy = library();
    const removed = applyOp(copy, removePhotos(['p12']));
    expect(removed.albums!.map(album => album.photos)).toEqual([['p11'], []]);
    const p12 = copy.photos![1];
    const back = applyOp(removed, { op: 'add_photos', photos: [{ photo: p12, index: 1, albums: [{ album: 'l10', at: 1 }, { album: 'l13', at: 0 }] }] });
    expect(back).toEqual(copy);
  });

  it('sets the marks of several photos and the frame and versions of one', () => {
    let copy = applyOp(library(), setPhotos(['p11', 'p12'], { rating: 4, flag: 'pick', label: 'teal' }));
    expect(copy.photos!.map(photo => [photo.rating, photo.flag, photo.label])).toEqual([[4, 'pick', 'teal'], [4, 'pick', 'teal']]);
    copy = applyOp(copy, setPhotos(['p12'], { label: null }));
    expect(copy.photos![1].label).toBeNull();
    const frame = { crop: { x: 0, y: 500, width: 6000, height: 3000 }, angle: 2.5, turns: 1, flip_horizontal: true, flip_vertical: false };
    copy = applyOp(copy, setPhotoFrame('p11', frame));
    expect(currentLook(copy.photos![0]).frame).toEqual(frame);
    expect(frameCanvas(frame, 6000, 4000)).toEqual({ width: 4000, height: 6000 });

    // A copy of the current version before it, which stays the current one.
    copy = applyOp(copy, addVersion('p11', null, 0));
    const photo: Photo = copy.photos![0];
    expect(photo.versions.map(look => look.name)).toEqual(['Version 2', 'Version 1']);
    expect(photo.version).toBe(1);
    expect(photo.versions[0].frame).toEqual(frame);
    expect(newVersionName(photo)).toBe('Version 3');
    copy = applyOp(copy, chooseVersion('p11', 0));
    copy = applyOp(copy, removeVersion('p11', 1));
    expect(copy.photos![0].versions.map(look => look.name)).toEqual(['Version 2']);
    expect(copy.photos![0].version).toBe(0);
    copy = applyOp(copy, renameVersion('p11', 0, 'Final'));
    expect(currentLook(copy.photos![0]).name).toBe('Final');
    expect(() => applyOp(copy, removeVersion('p11', 0))).toThrow(/current/);
  });

  it('changes the grade of the current version of a photo by the operations of grades', () => {
    let copy = applyOp(library(), addVersion('p12'));
    copy = applyOp(copy, chooseVersion('p12', 1));
    // The copy keeps a node as the engine gave it, and does not read its settings.
    const node = { id: 'n20', kind: 'corrector', label: '', enabled: true, params: {} } as unknown as GradeNode;
    copy = applyOp(copy, {
      op: 'add_node', grade: photoGrade('p12'), node,
      links: [{ from: 'n20', to: 'output', kind: 'rgb', input: 0 }, { from: 'source', to: 'n20', kind: 'rgb', input: 0 }],
    });
    const photo = copy.photos![1];
    expect(photo.versions[0].grade).toEqual(emptyGrade());
    expect(photo.versions[1].grade.nodes.map(each => each.id)).toEqual(['n20']);
    // In the engine's order: into n20 before into output.
    expect(photo.versions[1].grade.links.map(link => link.to)).toEqual(['n20', 'output']);
  });

  it('moves albums and the photos within one, and puts photos in and takes them out', () => {
    let copy = applyOp(library(), moveAlbum('l13', 0));
    expect(copy.albums!.map(album => album.id)).toEqual(['l13', 'l10']);
    copy = applyOp(copy, movePhotos('l10', ['p12'], 0));
    expect(copy.albums![1].photos).toEqual(['p12', 'p11']);
    copy = applyOp(copy, putPhotos('l13', ['p11'], 0));
    expect(copy.albums![0].photos).toEqual(['p11', 'p12']);
    copy = applyOp(copy, takePhotos('l13', ['p12']));
    expect(copy.albums![0].photos).toEqual(['p11']);
    copy = applyOp(copy, { op: 'set_album', id: 'l13', name: 'Best', photos: ['p12', 'p11'] });
    expect(copy.albums![0]).toEqual({ id: 'l13', name: 'Best', photos: ['p12', 'p11'] });
    expect(() => applyOp(copy, moveAlbum('l99', 0))).toThrow(/album l99/);
  });
});
