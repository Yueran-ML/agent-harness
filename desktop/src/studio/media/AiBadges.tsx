/**
 * What the AI features show of a medium in the media pool (spec of the video AI round, §17.1 and §17.6):
 *
 * - `AiBadges`, on its thumbnail and on its row of the list: the speech balloon of a transcribed medium (Reference Manual 20,
 *   p. 848; marked where the transcript is of another file than the medium's now), and the category of its sound with its
 *   subcategories (p. 413), which a pointer resting on it is told. Nothing where it holds neither.
 * - `SoundCell`, the Audio Category cell of its row of the List view: the category, its subcategories in its tooltip, and a choice
 *   of the five categories that sets it by hand (`set_media_ai {sound: {category, labels, model: "manual"}}`, its labels kept, one
 *   step), as the manual lets a category that the computer got wrong be changed.
 *
 * Both are drawn inside a row of the pool, which is drawn again only for what it shows: they read the AI context, which changes
 * with the session alone (`useAiShell`), and take the context of the moment when a category is chosen.
 */
import { memo, useState, type MouseEvent, type SyntheticEvent } from 'react';
import { AudioWaveform, ChevronDown, CircleHelp, MessageSquareText, Music, Speech, VolumeX, type LucideIcon } from 'lucide-react';
import { useWords } from '../../app/locale';
import { PEOPLE_SOUND_CATEGORIES, soundLabel } from '../../messages/people';
import { applyAi, useAiShell } from '../ai/context';
import type { Menu } from '../color/ColorMenu';
import { CoveringMenu } from '../color/CoveringMenu';
import type { Media } from '../engine';
import type { SoundCategory, SoundClass } from '../videoAiModel';
import { BY_HAND, hasSound, SOUND_CATEGORIES, soundByHand } from '../people/sound';
import { soundCell, SOUND_WORDS, type Said } from './columns';
import '../people/people.css';

/** What the media pool gives the badges of a medium: the medium, on its thumbnail and on its row of the list. */
export interface AiBadgesProps { media: Media }

/** The mark of each category of sound. */
const SOUND_ICONS: Readonly<Record<SoundCategory, LucideIcon>> = {
  dialogue: Speech, effect: AudioWaveform, music: Music, silence: VolumeX, uncategorized: CircleHelp,
};

/** What a pointer resting on the class of a sound is told: its category, its subcategories, and that it was set by hand. */
export function soundTitle(sound: SoundClass, category: string, byHand: string, words: Readonly<Record<string, string>> = {}): string {
  const parts = [category];
  if ((sound.labels?.length ?? 0) > 0) parts.push((sound.labels ?? []).map(name => soundLabel(name, words)).join(', '));
  if (sound.model === BY_HAND) parts.push(byHand);
  return parts.join(' · ');
}

/** Whether the transcript of media is of another file than the one it is now (its digest of identity is another). */
export function transcriptStale(media: Media): boolean {
  const transcript = media.ai?.transcript;
  return transcript !== undefined && transcript.of !== media.identity.digest;
}

/**
 * The badges of a medium: the speech balloon where it has a transcript, and the mark of the category of its sound where it has a
 * class, each with its words for a pointer and for whoever cannot see it. Nothing where it has neither.
 */
export function AiBadges({ media }: AiBadgesProps) {
  const labels = useWords().label.studio.people;
  const transcript = media.ai?.transcript;
  const sound = media.ai?.sound;
  if (transcript === undefined && sound === undefined) return null;
  const stale = transcriptStale(media);
  const spoken = stale ? labels['Transcribed from another file'] : labels.Transcribed;
  const Icon = sound === undefined ? null : SOUND_ICONS[sound.category];
  const heard = sound === undefined ? '' : soundTitle(sound, labels[PEOPLE_SOUND_CATEGORIES[sound.category]], labels['Set by hand'], labels);
  return <span className="ai-badges" data-media={media.id} data-test="ai-badges">
    {transcript !== undefined && <span className="ai-badge" role="img" aria-label={spoken} title={spoken} data-badge="transcript"
      data-stale={stale || undefined} data-test="ai-badge-transcript"><MessageSquareText size={12} aria-hidden="true" /></span>}
    {sound !== undefined && Icon !== null && <span className="ai-badge" role="img" aria-label={heard} title={heard} data-badge="sound"
      data-category={sound.category} data-manual={sound.model === BY_HAND || undefined} data-test="ai-badge-sound"><Icon size={12} aria-hidden="true" /></span>}
  </span>;
}

/** Keep what is done in the menu of a cell to the menu: its clicks and keys are not the row's (a portal's events reach the row). */
const kept = (event: SyntheticEvent) => event.stopPropagation();

/**
 * The Audio Category cell of a medium's row of the List view: the category of its sound (as the column says it, `soundCell`), its
 * subcategories in its tooltip, and, where the medium has sound and the studio has an AI context, a button for the mouse (the row
 * keeps the keyboard, as the button that makes a proxy again does) that offers the five categories, the one in force checked.
 * Choosing another sets it by hand.
 */
export const SoundCell = memo(function SoundCell({ media, said, gridColumn }: { media: Media; said: Said; gridColumn?: number }) {
  const shell = useAiShell();
  const labels = useWords().label.studio.people;
  const [menu, setMenu] = useState<Menu | null>(null);
  const sound = media.ai?.sound;
  const text = soundCell(media, said);
  const title = sound === undefined ? undefined : soundTitle(sound, text, labels['Set by hand'], labels);
  const settable = shell !== null && hasSound(media);
  const setCategory = (category: SoundCategory) => {
    const ctx = shell?.now() ?? null;
    const op = soundByHand(media, category);
    if (ctx !== null && op !== null) void applyAi(ctx, [op]);
  };
  const open = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    const box = event.currentTarget.getBoundingClientRect();
    setMenu({
      x: box.left, y: box.bottom, label: labels['Change Audio Category'],
      items: SOUND_CATEGORIES.map(category => ({
        id: `sound-${category}`, label: said.text(SOUND_WORDS[category]), checked: sound?.category === category, run: () => setCategory(category),
      })),
    });
  };
  return <span className="pool-cell pool-cell-sound" data-column="sound" style={{ gridColumn }} title={title} data-test="pool-sound">
    <span className="pool-sound-word">{text}</span>
    {settable && <button type="button" className="pool-sound-choose" tabIndex={-1} aria-label={labels['Change Audio Category']}
      title={labels['Change Audio Category']} aria-haspopup="menu" aria-expanded={menu !== null} onClick={open} onDoubleClick={kept}
      data-test="pool-sound-choose"><ChevronDown size={11} aria-hidden="true" /></button>}
    {menu !== null && <span className="pool-sound-menu" onClick={kept} onDoubleClick={kept} onContextMenu={kept} onKeyDown={kept} onPointerDown={kept}>
      <CoveringMenu menu={menu} onClose={() => setMenu(null)} />
    </span>}
  </span>;
});
