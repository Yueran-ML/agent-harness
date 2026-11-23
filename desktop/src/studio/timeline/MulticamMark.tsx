import { Grid2x2 } from 'lucide-react';
import { useWords } from '../../app/locale';
import './multicamClip.css';

/**
 * The badge of a multicam clip before its name on the timeline, as DaVinci Resolve draws one
 * (Reference Manual 20, p. 894). It is a picture: it adds no letter to the name, and says what it
 * is as its label.
 */
export function MulticamBadge() {
  const label = useWords().label.studio.multicamClip['Multicam Clip'];
  return <Grid2x2 className="timeline-clip-multicam" size={10} role="img" aria-label={label} data-test="multicam-badge" />;
}

/** The name of the angle that a multicam clip shows, at its lower left. */
export function AngleName({ name }: { name: string }) {
  return <span className="timeline-clip-angle" title={name} data-test="multicam-angle">{name}</span>;
}
