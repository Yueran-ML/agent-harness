import { useWords } from '../../app/locale';

type Labels = ReturnType<typeof useWords>['label']['studio'];

// Migration reports are also read from older saved receipts. Preserve IDs, file names and
// counts as opaque values and leave unfamiliar messages intact.
function migrated(s: Labels, reason: string) {
  const match = /^(.+?): (.+)$/.exec(reason);
  if (!match) return reason.startsWith('migration committed') ? s.noteCommitted : null;
  const [, id, detail] = match;
  const at = (text: string) => id + ' · ' + text;
  const length = /^length (\d+) shortened to (\d+) frames at source end$/.exec(detail);
  if (length) return at(s.noteSourceEnd + ' ' + length[1] + ' → ' + length[2]);
  const handles = /^(\d+) frames shortened to (\d+) for available handles$/.exec(detail);
  if (handles) return at(s.noteHandles + ' ' + handles[1] + ' → ' + handles[2]);
  if (detail.startsWith('missing optional file ')) return at(s.noteMissing + ' · ' + detail.slice('missing optional file '.length));
  if (detail.startsWith('silences not found')) return at(s.noteSilence);
  if (detail.startsWith('its anchor was cut')) return at(s.noteAnchor);
  if (/^its .+ source is unavailable$/.test(detail)) return at(s.noteUnavailable);
  if (detail === 'existing Studio transcription kept') return at(s.noteTranscript);
  if (id === 'migrated again') return s.noteAgain;
  return id.startsWith('migration committed') ? s.noteCommitted : null;
}

export function LocalNote({ reason, migration, code }: { reason: string; migration?: boolean; code?: string | undefined }) {
  const s = useWords().label.studio;
  const notes = new Map([
    ['edl_gap', s.noteEdlGap], ['dip', s.noteDip], ['speed', s.noteSpeed], ['source_code', s.noteSourceCode],
    ['edl_track', s.noteEdlTrack], ['no_markers', s.noteNoMarkers], ['crop', s.noteCrop], ['crop_soft', s.noteCropSoft],
    ['pan', s.notePan], ['speed_linear', s.noteSpeedLinear], ['color_gap', s.noteColorGap],
    ['chapter', s.noteChapter], ['marker_color', s.noteMarkerColor],
  ]);
  if (migration && reason.startsWith('duck: automatic music ducking')) return <>{s.noteMusic}</>;
  const local = migration ? migrated(s, reason) : notes.get(code ?? '');
  if (!local) return <span lang="en">{reason}</span>;
  return <>{local}<details><summary>{s.exchangeDetails}</summary><span lang="en">{reason}</span></details></>;
}
