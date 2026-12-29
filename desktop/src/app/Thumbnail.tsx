import { useEffect, useState, type ReactNode } from 'react';

/**
 * Where a picture to be shown small is: held by the shell for a message that is being written,
 * by its id, or kept in the project for a message that went, by where the message names it.
 */
export type PictureSource = { held: string } | { kept: string };

/**
 * The pictures of messages that went, by where they are kept, so that a conversation that is
 * shown again reads none of them again. A picture held for a message is read once for its card.
 */
const shown = new Map<string, string>();
/** How many pictures are kept in mind. A screenshot can be some megabytes. */
const SHOWN_MOST = 24;

const keyOfSource = (source: PictureSource) => ('held' in source ? `held:${source.held}` : `kept:${source.kept}`);

/** Ask the shell for a picture. Nothing where there is no shell, or it has no picture to give. */
async function readPicture(source: PictureSource): Promise<string | null> {
  const bridge = window.clavilux;
  try {
    const found = 'held' in source ? await bridge?.attachmentPicture?.(source.held) : await bridge?.keptPicture?.(source.kept);
    // The page shows nothing from a file: only an address of the picture's own data is taken.
    return typeof found === 'string' && found.startsWith('data:image/') ? found : null;
  } catch {
    return null;
  }
}

/**
 * A picture shown small. The page reads no file itself, so the shell hands the picture over as
 * an address of its own data. Until it has come, and where the shell has none to give, what
 * stands in its place is shown.
 */
export function Thumbnail({ source, alt, className, fallback = null }: {
  source: PictureSource;
  /** What the picture is, for whoever does not see it. Empty where its name stands beside it. */
  alt: string;
  className: string;
  fallback?: ReactNode;
}) {
  const key = keyOfSource(source);
  const [address, setAddress] = useState<string | null>(() => shown.get(key) ?? null);
  useEffect(() => {
    const known = shown.get(key);
    if (known !== undefined) {
      setAddress(known);
      return;
    }
    let live = true;
    setAddress(null);
    void readPicture(source).then(found => {
      if (found !== null && 'kept' in source) {
        shown.set(key, found);
        const oldest = shown.keys().next().value;
        if (shown.size > SHOWN_MOST && oldest !== undefined) shown.delete(oldest);
      }
      if (live) setAddress(found);
    });
    return () => { live = false; };
    // The key says all that the source does.
  }, [key]);
  if (address === null) return <>{fallback}</>;
  return <img decoding="async" className={className} src={address} alt={alt} draggable={false} data-test="thumbnail" />;
}
