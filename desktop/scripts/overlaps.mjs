/** Runs in the page: the pairs of visible things that overlap, where one of them is drawn over the other. */
export function overlapsInPage() {
  const shown = e => {
    const style = getComputedStyle(e);
    if (style.visibility === 'hidden' || style.display === 'none' || Number(style.opacity) === 0) return false;
    const box = e.getBoundingClientRect();
    return box.width > 2 && box.height > 2 && box.bottom > 0 && box.right > 0 && box.top < innerHeight && box.left < innerWidth;
  };
  const hasText = e => [...e.childNodes].some(node => node.nodeType === 3 && node.textContent.trim());
  const things = [...document.querySelectorAll('button,input,select,textarea,svg,img,canvas,label,span,strong,small,p,h1,h2,h3,a,td,th,div')]
    .filter(e => (e.matches('button,input,select,textarea,svg,img,canvas') || hasText(e)) && shown(e) && !e.closest('svg *'))
    // What a closed <details> folds away is laid out but not shown.
    .filter(e => !e.closest('details:not([open]) > :not(summary)'));
  // Where a sheet lies over the page, only what is in it counts: the page under it is meant to be covered.
  const sheet = [...document.querySelectorAll('dialog[open], [role=dialog]')].filter(shown).at(-1);
  // What is inside a control is the control's own: only the control counts.
  const counted = things.filter(e => (!sheet || sheet.contains(e)) && !(e.parentElement?.closest('button,select,label') && !e.matches('input')));
  // Each box as much of it as its clipping ancestors let be seen.
  const seen = e => {
    const box = e.getBoundingClientRect();
    let r = { l: box.left, t: box.top, r: box.right, b: box.bottom };
    for (let up = e.parentElement; up; up = up.parentElement) {
      const style = getComputedStyle(up);
      if (style.overflowX === 'visible' && style.overflowY === 'visible') continue;
      const c = up.getBoundingClientRect();
      r = { l: Math.max(r.l, c.left), t: Math.max(r.t, c.top), r: Math.min(r.r, c.right), b: Math.min(r.b, c.bottom) };
    }
    return r;
  };
  const boxes = counted.map(e => ({ e, r: seen(e) })).filter(each => each.r.r - each.r.l > 2 && each.r.b - each.r.t > 2);
  const name = e => `${(e.innerText || e.value || e.getAttribute('aria-label') || e.getAttribute('title') || e.tagName).trim().replace(/\s+/g, ' ').slice(0, 24)}<${
    e.getAttribute('data-test') || (typeof e.className === 'string' ? e.className.split(' ')[0] : '') || e.tagName.toLowerCase()}>`;
  // What is drawn over a picture on purpose: the name and the speed of a clip over its waveform or its frames, the graticule
  // of a scope over its picture.
  const picture = e => e.matches('svg,canvas,img');
  const host = e => e.closest('.timeline-clip') ?? e.parentElement?.closest('[class*=scope]');
  const found = new Set();
  for (let i = 0; i < boxes.length; i += 1) for (let j = i + 1; j < boxes.length; j += 1) {
    const a = boxes[i], b = boxes[j];
    if (a.e.contains(b.e) || b.e.contains(a.e)) continue;
    if ((picture(a.e) || picture(b.e)) && host(a.e) && host(a.e) === host(b.e)) continue;
    const width = Math.min(a.r.r, b.r.r) - Math.max(a.r.l, b.r.l), height = Math.min(a.r.b, b.r.b) - Math.max(a.r.t, b.r.t);
    if (width <= 3 || height <= 3) continue;
    const x = (Math.max(a.r.l, b.r.l) + Math.min(a.r.r, b.r.r)) / 2, y = (Math.max(a.r.t, b.r.t) + Math.min(a.r.b, b.r.b)) / 2;
    const top = document.elementFromPoint(x, y);
    if (top && (a.e.contains(top) || b.e.contains(top) || top.contains(a.e) || top.contains(b.e)))
      found.add(`${name(a.e)}  over  ${name(b.e)}  at ${Math.round(x)},${Math.round(y)} (${Math.round(width)}×${Math.round(height)})`);
  }
  return [...found];
}

