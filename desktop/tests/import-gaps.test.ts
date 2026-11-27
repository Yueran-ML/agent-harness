/**
 * The frames missing from a sequence of CinemaDNG, as the user is told of them as it is taken in (`gaps` of the answer
 * to `media.import`) and in its camera metadata. None of these has been run yet (2026-11-27).
 */
import { describe, expect, it } from 'vitest';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { gapsOfMetadata, gapsSaid, runsOf } from '../src/studio/media/gaps';

describe('the gaps of a sequence', () => {
  it('are shown by their first runs, and an ellipsis where more are missing than the runs hold', () => {
    expect(runsOf({ missing: 3, ranges: [[3, 3], [7, 8]] })).toBe('3, 7-8');
    const five: [number, number][] = [[2, 2], [4, 4], [6, 6], [8, 8], [10, 11]];
    expect(runsOf({ missing: 6, ranges: five })).toBe('2, 4, 6, 8, 10-11');
    expect(runsOf({ missing: 9, ranges: five })).toBe('2, 4, 6, 8, 10-11, …');
  });

  it('are told of each sequence that has some, in the language of the page', () => {
    const gaps = [
      { media: 'm1', name: 'A001_[000001-000010].dng', missing: 3, ranges: [[3, 3], [7, 8]] as [number, number][] },
      { media: 'm2', name: 'B001_[000001-000004].dng', missing: 1, ranges: [[2, 2]] as [number, number][] },
    ];
    expect(gapsSaid(gaps, en.hint.studio.framesMissing)).toBe(
      '3 frames are missing from A001_[000001-000010].dng (3, 7-8). Each is shown as the frame before it. '
      + '1 frame is missing from B001_[000001-000004].dng (2). Each is shown as the frame before it.',
    );
    expect(gapsSaid(gaps.slice(1), zhCN.hint.studio.framesMissing)).toBe(
      'B001_[000001-000004].dng 缺少 1 帧（2），每个缺口都显示为它前面的那一帧。',
    );
    expect(gapsSaid(gaps.slice(1), ja.hint.studio.framesMissing)).toBe(
      'B001_[000001-000004].dng のフレームが 1 枚欠けています（2）。欠けたフレームは直前のフレームで表示します。',
    );
  });

  it('are read from the camera metadata of a sequence, and nothing of one that says none', () => {
    expect(gapsOfMetadata({ missing_count: '3', missing_frames: '3, 7-8' })).toBe('3 (3, 7-8)');
    expect(gapsOfMetadata({ missing_count: '3' })).toBe('3');
    expect(gapsOfMetadata({ decoder: 'LibRaw 0.22.3' })).toBeNull();
  });
});
