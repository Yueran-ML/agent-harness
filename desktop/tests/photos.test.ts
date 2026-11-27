import { describe, expect, it } from 'vitest';
import {
  albumSiblingIndex, albumSubtreeEnd, applyOp, currentLook, emptyGrade, FIRST_VERSION, frameCanvas, newLook, newPhoto,
  newPhotoBasic, newPhotoLens, newVersionName, orderAlbums, PHOTO_BASIC, PHOTO_LABELS, photoBasicNode, photoBasicOf, setPhotoBasic,
  type GradeNode, type Media, type Op, type Photo, type PhotoAlbum, type PhotoLayer, type PhotoLayerContent, type PhotoLens, type Project,
} from '../src/studio/engine';
import {
  addAlbum, addLayer, addPhotos, addVersion, chooseVersion, layerGrade, moveAlbum, moveLayer, movePhotos, photoGrade, putPhotos, removeAlbum,
  removeLayer, removePhotos, removeVersion, renameAlbum, renameVersion, setEachPhoto, setLayer, setPhotoBasic as setPhotoBasicOfPhotos,
  setPhotoEffects, setPhotoFrame, setPhotoLens, setPhotos, setPhotoSelection, setVersionMedia, takePhotos, withKeywords,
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

  it('sets the lens corrections of the current version whole, replaces them, and takes them away so that the version has no lens', () => {
    const lens: PhotoLens = {
      ...newPhotoLens(), profile: { kind: 'named', maker: 'Canon', model: 'Canon EF 24-105mm f/4L IS USM' }, tca: 0.5,
      transform: { ...newPhotoLens().transform, rotate: 1.5 },
    };
    expect(setPhotoLens('p11', lens)).toEqual({ op: 'set_photo_lens', photo: 'p11', lens });
    expect(setPhotoLens('p11', null)).toEqual({ op: 'set_photo_lens', photo: 'p11', lens: null });
    expect(newPhotoLens()).toEqual({
      profile: { kind: 'auto' }, distortion: 1, tca: 1, vignetting: 1, manual_distortion: 0, manual_vignetting: 0,
      transform: { vertical: 0, horizontal: 0, rotate: 0, scale: 1, aspect: 0 },
    });
    // A second version, then the lens of the current one: the other version and the other photo have none, and no key of it.
    let copy = applyOp(library(), addVersion('p11'));
    copy = applyOp(copy, setPhotoLens('p11', lens));
    expect(currentLook(copy.photos![0]).lens).toEqual(lens);
    expect('lens' in copy.photos![0].versions[1]).toBe(false);
    expect('lens' in currentLook(copy.photos![1])).toBe(false);
    // A copy of the current version keeps its lens, as the engine copies a version.
    expect(applyOp(copy, addVersion('p11')).photos![0].versions[2].lens).toEqual(lens);
    // Replaced whole.
    copy = applyOp(copy, setPhotoLens('p11', newPhotoLens()));
    expect(currentLook(copy.photos![0]).lens).toEqual(newPhotoLens());
    // Taken away, by null or by leaving it out: the version is written as it was before it had one.
    const without = applyOp(copy, setPhotoLens('p11', null));
    expect('lens' in currentLook(without.photos![0])).toBe(false);
    expect(without).toStrictEqual(applyOp(library(), addVersion('p11')));
    expect(applyOp(copy, { op: 'set_photo_lens', photo: 'p11' })).toStrictEqual(without);
    expect(() => applyOp(copy, setPhotoLens('p99', lens))).toThrow();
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

describe('albums inside albums in the copy of the project', () => {
  const album = (id: string, parent?: string): PhotoAlbum => (parent === undefined ? { id, name: id, photos: [] } : { id, name: id, parent, photos: [] });
  const order = (project: Project) => (project.albums ?? []).map(each => each.id);

  /** As the engine gives back what it did: Trip (l10) holding Lyon (l16) and Paris (l15), Paris the Louvre (l17); Picks (l11) at the top. */
  function nested(): Project {
    let copy = project();
    const adds: Op[] = [
      { op: 'add_album', album: album('l10') },
      { op: 'add_album', album: album('l11') },
      { op: 'add_album', album: album('l15', 'l10') },
      { op: 'add_album', album: album('l16', 'l10'), index: 0 },
      { op: 'add_album', album: album('l17', 'l15') },
    ];
    for (const op of adds) copy = applyOp(copy, op);
    return copy;
  }

  it('writes an album inside another with its parent, and one at the top without', () => {
    expect(addAlbum('Paris', ['p1'], 0, 'l10')).toEqual({ op: 'add_album', album: { id: '', name: 'Paris', parent: 'l10', photos: ['p1'] }, index: 0 });
    expect(addAlbum('Paris', [], null, null)).toEqual({ op: 'add_album', album: { id: '', name: 'Paris', photos: [] } });
    expect(moveAlbum('l1', 0, 'l2')).toEqual({ op: 'move_album', id: 'l1', parent: 'l2', index: 0 });
    expect(moveAlbum('l1', 0, null)).toEqual({ op: 'move_album', id: 'l1', parent: null, index: 0 });
  });

  it('keeps the albums in the order of their tree, those beside one another in theirs', () => {
    const copy = nested();
    expect(order(copy)).toEqual(['l10', 'l16', 'l15', 'l17', 'l11']);
    expect(copy.albums![0]).toEqual({ id: 'l10', name: 'l10', photos: [] });
    expect(copy.albums![1]).toEqual({ id: 'l16', name: 'l16', parent: 'l10', photos: [] });
    expect(albumSubtreeEnd(copy.albums!, 0)).toBe(4);
    expect(albumSiblingIndex(copy.albums!, 2)).toBe(1);
    expect(orderAlbums([album('l4', 'l2'), album('l1'), album('l5', 'l1'), album('l3'), album('l2', 'l1')]).map(each => each.id))
      .toEqual(['l1', 'l5', 'l2', 'l4', 'l3']);
    // An album written with a parent of null is kept at the top level, without one.
    const top = applyOp(project(), { op: 'add_album', album: { id: 'l1', name: 'Top', parent: null, photos: [] } });
    expect(top.albums).toEqual([{ id: 'l1', name: 'Top', photos: [] }]);
    expect(() => applyOp(project(), { op: 'add_album', album: album('l2', 'l9') })).toThrow(/album l9/);
  });

  it('takes an album away with the albums inside it, and puts them back with its inverse', () => {
    const before = nested();
    const removed = applyOp(before, removeAlbum('l15'));
    expect(order(removed)).toEqual(['l10', 'l16', 'l11']);
    const back = applyOp(removed, {
      op: 'add_album', album: before.albums![2], index: 1, descendants: [before.albums![3]],
    });
    expect(back).toEqual(before);
    expect(order(applyOp(before, removeAlbum('l10')))).toEqual(['l11']);
  });

  it('moves an album with the albums inside it into another, to the top, or among those beside it', () => {
    const before = nested();
    let copy = applyOp(before, moveAlbum('l15', 0, null));
    expect(order(copy)).toEqual(['l15', 'l17', 'l10', 'l16', 'l11']);
    expect('parent' in copy.albums![0]).toBe(false);
    copy = applyOp(copy, moveAlbum('l11', 0, 'l16'));
    expect(copy.albums!.find(each => each.id === 'l11')!.parent).toBe('l16');
    copy = applyOp(copy, moveAlbum('l10', 0));
    expect(order(copy)).toEqual(['l10', 'l16', 'l11', 'l15', 'l17']);
    // Back as the inverses say, the last first.
    copy = applyOp(copy, moveAlbum('l10', 1));
    copy = applyOp(copy, moveAlbum('l11', 2, null));
    copy = applyOp(copy, moveAlbum('l15', 1, 'l10'));
    expect(copy).toEqual(before);
    expect(() => applyOp(before, moveAlbum('l15', 3, 'l10'))).toThrow(/place 3/);
  });
});

describe('live photos, versions of other stills, and what is written of photos in the copy', () => {
  it('sets keywords, a title, a time, a place and a live video, and writes none of them where they are none', () => {
    let copy = applyOp(project(), named(addPhotos(['m1', 'm2']), 11));
    copy = applyOp(copy, setPhotos(['p11', 'p12'], {
      keywords: ['Lake'], title: 'Geneva', time: { utc: 1_700_000_000, offset: 60 }, place: { latitude: 46.2, longitude: 6.15 }, live_video: 'm3',
    }));
    expect(copy.photos![0]).toMatchObject({
      keywords: ['Lake'], title: 'Geneva', time: { utc: 1_700_000_000, offset: 60 }, place: { latitude: 46.2, longitude: 6.15 }, live_video: 'm3',
    });
    // Taken away, they are left out, as the engine writes them.
    copy = applyOp(copy, setPhotos(['p11'], { keywords: [], title: '', time: null, place: null, live_video: null }));
    for (const key of ['keywords', 'title', 'time', 'place', 'live_video']) expect(key in copy.photos![0]).toBe(false);
    expect(copy.photos![1].title).toBe('Geneva');
    expect(withKeywords(['a', 'b'], ['b', 'c'])).toEqual(['a', 'b', 'c']);
    expect(setEachPhoto([{ id: 'p11', keywords: ['x'] }])).toEqual({ op: 'set_photos', photos: [{ id: 'p11', keywords: ['x'] }] });
    expect(setPhotos(['p11'], { caption: 'Dusk' })).toEqual({ op: 'set_photos', photos: [{ id: 'p11', caption: 'Dusk' }] });
  });

  it('sets the still that a version starts from and the video that it plays, and writes none where it has none', () => {
    let copy = applyOp(project(), named(addPhotos(['m1']), 11));
    copy = applyOp(copy, addVersion('p11', { ...newLook('Apple edit'), media: 'm2', live_video: 'm3' }));
    expect(copy.photos![0].versions[1]).toMatchObject({ name: 'Apple edit', media: 'm2', live_video: 'm3' });
    copy = applyOp(copy, setVersionMedia('p11', 1, { media: null }));
    expect('media' in copy.photos![0].versions[1]).toBe(false);
    expect(copy.photos![0].versions[1].live_video).toBe('m3');
    expect(setVersionMedia('p11', 1, { live_video: null })).toEqual({ op: 'set_version', photo: 'p11', index: 1, live_video: null });
    // A copy of the current version keeps the still that it starts from.
    copy = applyOp(copy, setVersionMedia('p11', 0, { media: 'm2' }));
    copy = applyOp(copy, addVersion('p11'));
    expect(copy.photos![0].versions.map(look => look.media ?? null)).toEqual(['m2', null, 'm2']);
  });
});

describe('the sliders of the Photo tab in the copy of the project', () => {
  it('lists the sliders of the Basic panel in its order, each 0 at first, Exposure in stops', () => {
    expect(PHOTO_BASIC.map(slider => slider.name)).toEqual([
      'temperature', 'tint', 'exposure', 'contrast', 'highlights', 'shadows', 'whites', 'blacks',
      'texture', 'clarity', 'dehaze', 'vibrance', 'saturation',
    ]);
    expect(Object.keys(newPhotoBasic()).sort()).toEqual(PHOTO_BASIC.map(slider => slider.name).sort());
    expect(Object.values(newPhotoBasic()).every(value => value === 0)).toBe(true);
    expect(PHOTO_BASIC.find(slider => slider.name === 'exposure')).toEqual({ name: 'exposure', low: -5, high: 5, default: 0 });
    expect(PHOTO_BASIC.filter(slider => slider.name !== 'exposure').every(slider => slider.low === -100 && slider.high === 100)).toBe(true);
  });

  it('writes the edit of the Photo tab and applies the add_node and set_node that it is worked out into', () => {
    expect(setPhotoBasic('p11', { exposure: 0.5, shadows: 20 })).toEqual({
      edit: 'set_photo_basic', photo: 'p11', settings: { exposure: 0.5, shadows: 20 },
    });
    let copy = applyOp(project(), named(addPhotos(['m1']), 11));
    const grade = { level: 'photo' as const, photo: 'p11' };
    expect(photoBasicNode(currentLook(copy.photos![0]).grade)).toBeNull();
    expect(photoBasicOf(currentLook(copy.photos![0]).grade)).toEqual(newPhotoBasic());
    // What the engine does of the first slider moved: the node, first, fed by the source.
    const node: GradeNode = {
      id: 'n12', kind: 'photo', label: '', enabled: true, locked: false, pos: null,
      params: { ...newPhotoBasic(), exposure: 0.5, shadows: 20 },
    };
    copy = applyOp(copy, {
      op: 'add_node', grade, node, index: 0,
      links: [{ from: 'source', to: 'n12', kind: 'rgb', input: 0 }, { from: 'n12', to: 'output', kind: 'rgb', input: 0 }],
    });
    const made = currentLook(copy.photos![0]).grade;
    expect(photoBasicNode(made)?.id).toBe('n12');
    expect(made.links).toEqual([
      { from: 'source', to: 'n12', kind: 'rgb', input: 0 },
      { from: 'n12', to: 'output', kind: 'rgb', input: 0 },
    ]);
    // And of the next: the settings given, the others kept.
    copy = applyOp(copy, { op: 'set_node', grade, id: 'n12', params: { contrast: -10, exposure: 1 } });
    expect(photoBasicOf(currentLook(copy.photos![0]).grade)).toEqual({ ...newPhotoBasic(), exposure: 1, shadows: 20, contrast: -10 });
  });

  it('writes the edit of the Photo tab of an adjustment layer with the layer, and photos.ts gives the same edit', () => {
    expect(setPhotoBasic('p11', { exposure: 0.5 }, 'y30')).toEqual({ edit: 'set_photo_basic', photo: 'p11', settings: { exposure: 0.5 }, layer: 'y30' });
    expect('layer' in setPhotoBasic('p11', { exposure: 0.5 })).toBe(false);
    expect(setPhotoBasicOfPhotos).toBe(setPhotoBasic);
  });
});

describe('the operations on the layers, the selection and the effects of a photo that the desktop writes', () => {
  const hash = 'a'.repeat(64);
  const pixel: PhotoLayer = { id: '', content: { kind: 'pixel', pixels: hash } };

  it('adds a layer with an empty id where its kind goes, or at an index, and takes one away', () => {
    expect(addLayer('p1', pixel)).toEqual({ op: 'add_layer', photo: 'p1', layer: pixel });
    expect(addLayer('p1', pixel, 0)).toEqual({ op: 'add_layer', photo: 'p1', layer: pixel, index: 0 });
    expect(addLayer('p1', pixel, null)).toEqual({ op: 'add_layer', photo: 'p1', layer: pixel });
    expect(removeLayer('p1', 'y20')).toEqual({ op: 'remove_layer', photo: 'p1', layer: 'y20' });
    expect(moveLayer('p1', 'y20', 2)).toEqual({ op: 'move_layer', photo: 'p1', layer: 'y20', index: 2 });
  });

  it('sets the settings given of a layer, its mask taken away by null, and its content whole', () => {
    expect(setLayer('p1', 'y20', { opacity: 0.5, blend: 'screen' })).toEqual({ op: 'set_layer', photo: 'p1', layer: 'y20', opacity: 0.5, blend: 'screen' });
    expect(setLayer('p1', 'grade', { visible: false })).toEqual({ op: 'set_layer', photo: 'p1', layer: 'grade', visible: false });
    expect(setLayer('p1', 'y20', { mask: null })).toEqual({ op: 'set_layer', photo: 'p1', layer: 'y20', mask: null });
    expect(setLayer('p1', 'y20', { mask: { pixels: hash, enabled: false } })).toEqual({
      op: 'set_layer', photo: 'p1', layer: 'y20', mask: { pixels: hash, enabled: false },
    });
    const content: PhotoLayerContent = { kind: 'liquify', field: hash };
    expect(setLayer('p1', 'y21', { content, name: 'Liquify' })).toEqual({ op: 'set_layer', photo: 'p1', layer: 'y21', content, name: 'Liquify' });
  });

  it('sets the selection and the effects whole, or takes them away, and names the grade of an adjustment layer', () => {
    expect(setPhotoSelection('p1', { mask: hash })).toEqual({ op: 'set_photo_selection', photo: 'p1', selection: { mask: hash } });
    expect(setPhotoSelection('p1', null)).toEqual({ op: 'set_photo_selection', photo: 'p1', selection: null });
    const grain = { amount: 0.3, size: 0.25, roughness: 0.5 };
    expect(setPhotoEffects('p1', { grain })).toEqual({ op: 'set_photo_effects', photo: 'p1', effects: { grain } });
    expect(setPhotoEffects('p1', null)).toEqual({ op: 'set_photo_effects', photo: 'p1', effects: null });
    expect(layerGrade('p1', 'y21')).toEqual({ level: 'layer', photo: 'p1', layer: 'y21' });
    expect(photoGrade('p1')).toEqual({ level: 'photo', photo: 'p1' });
  });
});
