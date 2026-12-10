// Compact 31-bit SMI read/write bitmask operations for overlap-guarded lazy adoption.
// Masks are encoded as `0` (empty), `-1` (opaque), a 31-bit SMI, or an array of 31-bit SMI words.

/** Whether a waiting unit's transitive read mask `rd` overlaps a commit's write mask `written`. */
export function overlaps(rd, written) {
  if (rd === 0 || written === 0) return false;
  if (rd === -1 || written === -1) return true;
  if (typeof rd === 'number') {
    return typeof written === 'number' ? (rd & written) !== 0 : (rd & (written[0] | 0)) !== 0;
  }
  if (typeof written === 'number') return ((rd[0] | 0) & written) !== 0;
  const len = rd.length < written.length ? rd.length : written.length;
  for (let i = 0; i < len; i++) if ((rd[i] & written[i]) !== 0) return true;
  return false;
}

/** Merge two read/write masks into their union. */
export function mergeMask(a, b) {
  if (a === 0) return b;
  if (b === 0) return a;
  if (a === -1 || b === -1) return -1;
  if (typeof a === 'number' && typeof b === 'number') return a | b;
  const aa = typeof a === 'number' ? [a] : a;
  const bb = typeof b === 'number' ? [b] : b;
  const len = aa.length > bb.length ? aa.length : bb.length;
  const out = new Array(len);
  for (let i = 0; i < len; i++) out[i] = (aa[i] | 0) | (bb[i] | 0);
  return out;
}

/** Add root bit `bit` into a compact 31-bit SMI read/write mask (`0`, `-1`, SMI, or `SMI[]`). */
export function addBit(mask, bit) {
  if (mask === -1) return -1;
  if (bit === undefined || bit === null || bit < 0) return -1;
  const wi = (bit / 31) | 0;
  const b = 1 << (bit % 31);
  if (wi === 0) {
    if (typeof mask === 'number') return mask | b;
    mask[0] |= b;
    return mask;
  }
  if (typeof mask === 'number') {
    const arr = new Array(wi + 1).fill(0);
    arr[0] = mask;
    arr[wi] = b;
    return arr;
  }
  while (mask.length <= wi) mask.push(0);
  mask[wi] |= b;
  return mask;
}

export const bitMask = bit => addBit(0, bit);

/** Compute the write mask for pending commit buffers (`Writes`, `Sends`, `Refresh`, and clock). */
export function commitWriteMask(Now, clock, Writes, Sends, Refresh, wi, si, ri, checkClock) {
  let mask = 0;
  if (checkClock && Now.v !== clock.now && Now.bit !== undefined) mask = addBit(mask, Now.bit);
  for (let i = wi; i < Writes.length; i++) {
    const n = Writes[i][0];
    mask = addBit(mask, n.bit ?? n.res?.bit ?? n.mut?.bit);
    if (mask === -1) return -1;
  }
  for (let i = si; i < Sends.length; i++) {
    const m = Sends[i][0];
    mask = addBit(mask, m.bit);
    if (m.slot) mask = addBit(mask, m.slot.bit);
    for (const r of m.refreshes ?? []) mask = addBit(mask, r.bit);
    if (mask === -1) return -1;
  }
  for (let i = ri; i < Refresh.length; i++) {
    mask = addBit(mask, Refresh[i][0].bit);
    if (mask === -1) return -1;
  }
  return mask;
}
