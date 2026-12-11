import { Refusal } from './shape.js';
import { refuseReveal } from './rt-link.js';

function keyTag(value) {
  if (typeof value === 'string') {
    if (!value.isWellFormed()) throw new Refusal('a row key string contains an unpaired surrogate');
    return 's';
  }
  if (typeof value === 'number' && Number.isFinite(value)) return 'n';
  if (typeof value === 'boolean') return 'b';
  throw new Refusal('a row key is a string, a finite number or a bool');
}

/** The key in the virtualized list's size index and scroll state. */
export function listKeyText(value) {
  return keyTag(value) + ':' + value;
}

export function missingReveal(id, row) {
  if (row == null) return `no virtualized list has id ${id}`;
  let key = '';
  try { key = listKeyText(row); } catch { /* An invalid key cannot name a row. */ }
  return `no virtualized list holds a row keyed ${key}`;
}
export function revealRow(reveal, poison, id, key, block, inline, behavior, row, offset) {
  if (offset != null && !Number.isFinite(offset)) return refuseReveal(id, 'offset must be a finite number of CSS pixels');
  if (!reveal) return refuseReveal(id, missingReveal(id, row));
  try { return reveal(id, key, block, inline, behavior, row, offset); }
  catch (e) { poison(e); }
}

/** `document_keys.rs`: the typed key and its zero-based repeat as they go in
 * the document. The `s1:` tag keeps escaped strings disjoint from the raw
 * `s:` strings in older documents. */
export function servedKeyText(value, duplicate) {
  if (duplicate !== (duplicate >>> 0)) throw new Refusal('a row key repeat must be an unsigned 32-bit integer');
  const tag = keyTag(value), prefix = duplicate ? `d${duplicate}:` : '';
  if (tag !== 's') return prefix + tag + ':' + value;
  const text = encodeURIComponent(value).replace(/[-!'()*]/g, c => '%' + c.charCodeAt(0).toString(16).toUpperCase());
  return prefix + 's1:' + text;
}

export function servedRowKey(k) {
  const [, repeat, kind, value] = /^(?:d(\d+):)?(string|number|boolean):([\s\S]*)$/.exec(k);
  if (kind === 'string' && !value.isWellFormed()) return null;
  return servedKeyText(kind === 'string' ? value : kind === 'number' ? Number(value) : value === 'true', Number(repeat ?? 0));
}
export function eachOpen(keys) {
  if (!keys.length) return 'e';
  const out = [];
  for (const k of keys) {
    const s = servedRowKey(k);
    if (s === null) return `e! ${keys.length}`;
    out.push(s);
  }
  return 'e ' + out.join(' ');
}

/** Scan a served marked arm from `<!--a0-->`/`<!--a1-->` to its matching `<!--/a-->` among direct siblings. */
export function scanArmEnd(a, passed, Mismatch) {
  let depth = 1;
  const els = [];
  for (let n = a.nextSibling; n; n = n.nextSibling) {
    if (n.nodeType === 8) {
      const d = n.data;
      if (d === 'a0' || d === 'a1') depth++;
      else if (d === '/a' && --depth === 0) return [n, els];
    } else if (n.nodeType === 1 && !passed(n)) els.push(n);
  }
  throw new Mismatch('adoption: expected <!--/a-->, found nothing');
}
/** Scan a served marked list from `<!--e ...-->` to its matching `<!--/e-->` among direct siblings. */
export function scanListEnd(a, passed, Mismatch) {
  let depth = 1;
  const els = [];
  for (let n = a.nextSibling; n; n = n.nextSibling) {
    if (n.nodeType === 8) {
      const d = n.data;
      if (d === 'e' || d.startsWith('e ') || d.startsWith('e!')) depth++;
      else if (d === '/e' && --depth === 0) return [n, els];
    } else if (n.nodeType === 1 && !passed(n)) els.push(n);
  }
  throw new Mismatch('adoption: expected <!--/e-->, found nothing');
}

export const COMMAND_ID_FIRST = /*#__PURE__*/ new Set([
  'blur',
  'cancelReorder',
  'captureScreenshot',
  'close',
  'fastSeek',
  'focus',
  'format',
  'hidePopover',
  'load',
  'navigate',
  'openDevTools',
  'reload',
  'requestFullscreen',
  'requestPermission',
  'requestPictureInPicture',
  'saveFile',
  'scrollBy',
  'scrollIntoView',
  'selectText',
  'setRangeText',
  'setSelectionRange',
  'showDirectoryPicker',
  'showModal',
  'showOpenFilePicker',
  'showPicker',
  'showPopover',
  'showSaveFilePicker',
  'stopLoading',
  'togglePopover',
  'traverseHistory',
]);
export const COMMAND_ID_SECOND = /*#__PURE__*/ new Set(['openURL', 'postMessage', 'showPopover', 'togglePopover']);
