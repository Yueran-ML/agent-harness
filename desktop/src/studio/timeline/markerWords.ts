import { useWords } from '../../app/locale';
import type { MarkerText } from '../../messages/markers';

/** The words of markers, of the name of a clip and of the timecode that a timeline starts at, each said by its English. */
export function useMarkerText() {
  const text = useWords().label.studio.markers;
  return (key: MarkerText) => text[key];
}
