// Mounting the view: its regions (`when`, `match`, `each`), the adoption of a rendered page, in slices once its budget
// runs out, the boot, and the page's checkpoint.
import { rt as Link } from './rt-link.js';
import { inOrder, rowKey } from './rows.js';
import { servedKeyText } from './served-keys.js';
import { reloadOnGone } from './generation-reload.js';
import { viewChildren, listRow, listOwner, unwrapListItem, sheetLeaves, refreshPreparedLinkHrefs, liveById } from './navigation.js';
import { head, syncHead } from './document.js';
import { BOOT_AUTOFOCUS, EARLY_FOCUS, autofocus, bootAutofocus, mayFocus, resumeAutofocus, waitRows } from './focus.js';
import {
  Owner,
  onEnd,
  scope,
  mounted,
  ins,
  end,
  endAll,
  untracked,
  write,
  writeItem,
  sig,
  effect,
  memo,
  sampleInitializer,
  stood,
  commit,
  say,
  stageConsole,
  setQuiet,
  journal,
  inflight,
  Store,
  R,
  After,
  Paint,
  Hooks,
  Scrolls,
  Selects,
  drain,
  presentArm,
  presentRows,
  data,
  Refused,
  Restoring,
  Why,
  startLate,
  Origin,
  Routes,
  poison,
  Poisoned,
} from './rt.js';
import { clock, agentMode, agentColdCall } from './clock.js';
import { at, mark, passed, isBoundary, Mismatch, adoptUnmarked } from './tree.js';
import { Leave, exiting } from './pieces.js';
import { Resources } from './resources.js';
import { conforms } from './shape.js';
import { scheduleSlice, postTask, yieldToMain, inputPending } from './yield.js';
import { overlaps, mergeMask } from './read-mask.js';
import { runSlice } from './commit-phase.js';
export { overlaps };
export const TASK_REGIONS = true;
const DOCUMENTS = true, LISTS = true;
// `Booting`: while the boot builds the view (`mount`); `start`: the page's time when it mounted, from which its wall
// clock runs, null before then. It may be 0 or less: a paused test clock can read 0 at the mount, and an adopted
// render's clock may have run longer than the page has.
export let Booting = false,
  start = null,
  // Whether the boot adopted the rendered page, so its document is the one the server sent (marks.js)
  Adopted = false;
export const booting = () => Booting && !Restoring;
// True across the start's own commits (the boot's, its adoption slices' heads, and the reader-device commit right after
// it, before any other commit).
let Starting = false,
  BootEpoch = -1;
export const startHead = () => Starting;
export let Adopt = false,
  // The parents whose rows a keyed list adopted: one holding rows past the list's (a page built ahead, opened at a
  // query it was not built at) is no projection of this plan either (`mount`).
  AdoptedLists = DOCUMENTS ? new Set() : null;
let Replaying = false;
/** Build fresh inside an adopted page (a virtualized list's rows). */
export function unadopted(f) {
  if (!DOCUMENTS) return f();
  const a = Adopt;
  Adopt = false;
  try {
    return f();
  } finally {
    Adopt = a;
  }
}
/** Whether construction is adopting a rendered page. */
export const adopting = () => DOCUMENTS && Adopt;
/** Whether initial boot adoption (including its waiting slices) is adopting a rendered page. */
export const bootAdopting = () => DOCUMENTS && Adopt && !Restoring && (Booting || Lazy.length > 0);
/** Placement by `portal` (portal.js), installed by a plan that says it. */
export let Portals = null;
export const usePortals = p => (Portals = p);
/** Adopt a rendered row under `w` (a virtualized list's, LLP 1048.001):
 * one that isn't this plan's projection is built afresh, alone. On a page whose plan says `portal` the whole page is
 * (LLP 1013.002 D7): a row cannot give back the elements it claimed, and one built afresh would show its mover beside
 * the element the page served for it. */
export function adoptRow(w, f, budgeted = false) {
  if (!DOCUMENTS) return f();
  const a = Adopt,
    prevStart = AdoptStart,
    prevBy = AdoptBy,
    prevArms = AdoptArms,
    setBudget = budgeted && AdoptBy === Infinity,
    lazyMark = Lazy.length;
  Adopt = true;
  if (setBudget) {
    AdoptStart = performance.now();
    AdoptBy = AdoptStart + SLICE_MS;
    AdoptArms = 0;
  }
  const endStage = !globalThis.__exactProduction ? stageConsole?.() : null;
  let mismatch = false,
    adopted = false;
  try {
    const out = f();
    adopted = true;
    return out;
  } catch (e) {
    if (!(e instanceof Mismatch)) throw e;
    rollbackLazy(lazyMark);
    if (!globalThis.__exactProduction) mismatch = true;
    if (Portals) throw e;
    say(`list: a row built afresh: ${e.message}`);
    w.textContent = '';
    w.$n = undefined;
  } finally {
    if (!globalThis.__exactProduction) endStage?.(!mismatch);
    Adopt = a;
    if (setBudget) {
      AdoptStart = prevStart;
      AdoptBy = prevBy;
      AdoptArms = prevArms;
    }
    if (adopted && LazyAt < Lazy.length && !Booting) startLazy();
    if (!a && !Replaying) Hooks.adopted?.(adopted);
  }
  return unadopted(f);
}
/** A `head` (LLP 1048.003 D1): its node, which the kernel keeps in the tree, and its fields, the page's while it is
 * the innermost active head (document.js, as runner/src/head.rs). The node is an empty comment, as a region's anchor
 * is: an element there would be a child to every rule of the page's sheet that counts children. Adopting, it is the
 * comment the page serves at the head's place. */
let HeadsMounted = 0,
  SyncHead = null;
export function hd(p, fields) {
  const t = DOCUMENTS && Adopt ? mark(p) : p.appendChild(document.createComment(''));
  t.$exactTree = true;
  HeadsMounted++;
  SyncHead = syncHead;
  onEnd(() => HeadsMounted--);
  onEnd(head(t, fields, effect, After));
}
function range(p, expect) {
  if (DOCUMENTS && Adopt) {
    const a = mark(p, expect);
    return [a, null, a.data !== ''];
  }
  const a = document.createComment(''),
    b = document.createComment('');
  p.append(a, b);
  return [a, b, false];
}
function leave(n) {
  Portals?.rescue(n);
  const shell = LISTS && n.nodeType === 1 && n.hasAttribute('data-exact-list-item') ? n : null;
  n = LISTS && shell ? listRow(shell) : n;
  if (n && !exiting(n) && !Hooks.dismissalLeaves?.(n)) Leave ? Leave(n) : sheetLeaves(n) || n.remove();
  // A wrapper left leaving stays with its row (navigation.js `dismissalLeaves`).
  if (LISTS && shell?.parentNode && !exiting(shell)) unwrapListItem(shell);
}
function clear(a, b) {
  Paint?.list(a.parentNode);
  for (let n = a.nextSibling; n !== b;) {
    const m = n.nextSibling;
    leave(n);
    n = m;
  }
}
function fragment(parent) {
  const frag = document.createDocumentFragment();
  if (LISTS) frag.$listOwner = listOwner(parent);
  frag.$parent = parent;
  return frag;
}
function build(b, f, own) {
  const frag = fragment(b.parentNode);
  const s = scope(() => f(frag), own, false, true);
  b.before(frag);
  ins(s);
  Paint?.list(b.parentNode);
  return s;
}
/** A region's first arm while adopting: built in place, then its end anchor. */
function adoptArm(p, f, own, marked) {
  const build = () => scope(() => f(p), own);
  const s = f ? (marked ? build() : adoptUnmarked(build)) : null;
  try {
    return [s, mark(p, marked ? '/a' : undefined)];
  } catch (e) {
    if (s) end(s);
    throw e;
  }
}
// An owning task can refuse a new instance. Prepare its detached subtree during
// settlement, before any existing scope or DOM range is replaced. Null until the
// plan owns a task (schedule.js `ownedTasks`); then what a commit that stands
// runs to retire the preparations it superseded.
export let PrepareTasks = null;
export function taskRegions() { if (TASK_REGIONS) PrepareTasks = finishTaskScopes; }
const PreparedScopes = TASK_REGIONS ? new Set() : null;
/** Task owners follow the candidate regions, even while their DOM update waits. */
export function taskScopeLive(s) {
  for (; s; s = s.up) if (s.gone || s.taskCurrent?.() === false) return false;
  return true;
}
function prepareScope(s, current, used, forget) {
  s.taskCurrent = current;
  const prepared = { s, used, committed: false };
  PreparedScopes.add(prepared);
  (s.ends ??= []).push(() => { PreparedScopes.delete(prepared); forget(); });
  const keep = () => {};
  keep.refused = () => {
    if (!prepared.committed && !used()) {
      if (!s.gone) end(s);
      PreparedScopes.delete(prepared);
    }
  };
  stood(keep);
}
/** Once validation succeeds, retire preparations superseded before publication. */
function finishTaskScopes() {
  for (const p of PreparedScopes) {
    if (p.s.gone || p.used()) PreparedScopes.delete(p);
    else if (!untracked(() => taskScopeLive(p.s))) {
      end(p.s);
      PreparedScopes.delete(p);
    } else p.committed = true;
  }
}
function preparedView(view, own, parent) {
  const frag = fragment(parent);
  const s = view ? scope(() => view(frag), own, true) : null;
  return { frag, s, used: false };
}
// Set by compiled plans that declare `sharedElement` (motion.rs): an omitted `sh`
// argument then means the arm or row holds no `sharedElement` node. Without it
// (direct runtime tests), omitted `sh` stays conservative (`1`, any name).
export function sharedRegions() { Link.sharedRegions = true; }
/** Scan a served marked arm from `<!--a0-->`/`<!--a1-->` to its matching `<!--/a-->` among direct siblings. */
function scanArmEnd(a) {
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
function scanListEnd(a) {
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
/** Region-local recovery (#3068): rebuild only `[a, endMark]` with control-site and focus transfer,
 * preserving untouched siblings and drafts outside the mismatched region. */
function recoverArm(p, a, view, own, message) {
  const [endMark, els] = scanArmEnd(a);
  const keep = Documents?.keep(els);
  say(`when: an arm built afresh: ${message}`);
  p.$n = endMark.nextSibling;
  clear(a, endMark);
  let ns = null, restore;
  if (view) {
    const frag = fragment(endMark.parentNode);
    const sites = keep && new Map();
    const runBuild = () => scope(() => view(frag), own, false, true);
    ns = unadopted(() => (keep ? recordControlSites(sites, runBuild) : runBuild()));
    restore = keep?.(frag, sites);
    endMark.before(frag);
    ins(ns);
    Paint?.list(endMark.parentNode);
  }
  restore?.();
  Hooks.virtualRowChanged?.(endMark.parentNode);
  return [ns, endMark];
}
function armRegion(p, subject, a0, a1, matched, sh, rd) {
  let [a, b, marked] = range(p, 'a'), own = Owner, arm = -1, s = null, waitingArm = null;
  if (!Adopt && globalThis.__exactRender) { a.data = 'a1'; b.data = '/a'; }
  const guard = globalThis.__exactRender ? memo(subject) : null;
  if (guard) subject = guard;
  const bound = matched ? sig(null) : null;
  const choose = () => {
    const v = subject(), want = (matched ? v != null : v) ? 0 : a1 ? 1 : -1;
    if (matched && v != null) write(bound.n, v);
    return want;
  };
  const viewFor = want => {
    const view = presentArm(want < 0 ? null : want ? a1 : matched ? p2 => a0(p2, bound) : a0, subject, want, bound);
    return guard && view ? parent => {
      Owner.renderInputs = [guard.n];
      view(parent);
    } : view;
  };
  const pending = TASK_REGIONS ? new Map() : null;
  const ready = TASK_REGIONS && PrepareTasks ? memo(() => {
    const want = choose();
    return untracked(() => {
      let made = null;
      if (want !== arm && b) {
        made = pending.get(want);
        if (!made || made.s?.gone) {
          made = preparedView(viewFor(want), own, b.parentNode);
          pending.set(want, made);
          const prepared = made;
          if (made.s) prepareScope(made.s, () => ready().made === prepared,
            () => prepared.used, () => { if (pending.get(want) === prepared) pending.delete(want); });
        }
      }
      return { want, made };
    });
  }) : null;
  const currentScope = () => {
    if (TASK_REGIONS && s && ready) {
      const current = s;
      s.taskCurrent = () => ready().want === arm && s === current;
    }
  };
  effect(() => {
    const next = TASK_REGIONS ? ready?.() : null, want = next ? next.want : choose();
    if (b && want === arm) return;
    arm = want;
    if (DOCUMENTS && !b) return untracked(() => {
      const view = viewFor(want);
      const armRd = rd ? (rd[want] ?? -1) : -1;
      if (marked) {
        const expected = want === 0 ? 'a0' : 'a1';
        if (a.data !== expected) {
          if (Portals) throw new Mismatch(`adoption: expected region arm ${expected}, found ${a.data}`);
          [s, b] = recoverArm(p, a, view, own, `adoption: expected region arm ${expected}, found ${a.data}`);
          currentScope();
          return;
        }
      }
      const shouldDefer = FlushMask
        ? !overlaps(armRd, FlushMask)
        : AdoptTarget
          ? true
          : (AdoptArms > 0 || Lazy.length > LazyAt) && overBudget();
      if (marked && view && !Portals && shouldDefer) {
        const [endMark, els] = scanArmEnd(a);
        if ((els.length > 1 || els[0]?.firstElementChild) && (!AdoptTarget || !containsTarget(els))) {
          b = endMark;
          p.$n = b.nextSibling;
          waitingArm = {
            k: 1, p, a, b, view, own, els, rd: armRd, done: false,
            setScope(ns) { s = ns; waitingArm = null; currentScope(); },
          };
          lazyUnit(waitingArm);
          return;
        }
      }
      const lazyMark = Lazy.length;
      try {
        [s, b] = adoptArm(p, view, own, marked);
      } catch (e) {
        if (!(e instanceof Mismatch) || !marked || Portals) throw e;
        rollbackLazy(lazyMark);
        [s, b] = recoverArm(p, a, view, own, e.message);
      }
      if (Adopt && a.nextSibling !== b) AdoptArms++;
      currentScope();
    });
    untracked(() => {
      if (globalThis.__exactRender) a.data = want === 0 ? 'a0' : 'a1';
      if (DOCUMENTS && waitingArm) { cancelLazy(waitingArm); waitingArm = null; }
      if (s) end(s);
      clear(a, b);
      if (TASK_REGIONS && next?.made) {
        next.made.used = true;
        s = next.made.s;
        pending.delete(want);
        const resync = Hooks.virtualListsIn?.(next.made.frag);
        refreshPreparedLinkHrefs(next.made.frag);
        b.before(next.made.frag);
        resync?.();
        mounted(s);
        Paint?.list(b.parentNode);
      } else {
        const view = viewFor(want);
        s = view ? build(b, view, own) : null;
      }
      Hooks.virtualRowChanged?.(b.parentNode);
      currentScope();
    });
  }).$r = () => ({ a, b, arm, s, matched, bound, a0, a1, subject, ready, sh });
}
/** `when`: arm 0 while the subject holds, else arm 1 (or nothing). */
export function when(p, subject, a0, a1, sh, rd) { armRegion(p, subject, a0, a1, false, sh, rd); }
/** `match`: arm 0 with the bound value while the subject is `some`, else arm 1. */
export function match(p, subject, a0, a1, sh, rd) { armRegion(p, subject, a0, a1, true, sh, rd); }
function markRow(r) {
  r.start.$rowKey = r.k;
  if (r.start !== r.end) r.start.$rowEnd = r.end;
  else r.start.$row = r;
}
/** An element replaced in place (e.g., `mde` swapping its textarea) keeps its `each` row anchor and key. */
export function replaceRowNode(from, to) {
  const r = from.$row;
  if (!r) return;
  if (r.start === from) r.start = to;
  if (r.end === from) r.end = to;
  if (Object.hasOwn(from, '$rowKey')) {
    to.$rowKey = from.$rowKey;
    delete from.$rowKey;
  }
  to.$row = r;
  delete from.$row;
}
/** `each`: rows by key in item order; a kept row keeps its elements, its
 * item and position are signals its bindings read. */
export function each(p, list, key, row, pure, _region, sh, sync, rd = -1) {
  row = presentRows(row, list, key);
  const guard = globalThis.__exactRender ? memo(list) : null;
  if (guard) list = guard;
  let [a, b, marked] = range(p, 'e'),
    own = Owner;
  if (!Adopt && globalThis.__exactRender) { a.data = 'e'; b.data = '/e'; }
  let rows = new Map(),
    single = false,
    order = null,
    // This list's rows that wait for a slice, until it next changes.
    waiting = null;
  const pending = TASK_REGIONS ? new Map() : null;
  const prepare = () => {
    const items = list(),
      // rows go where the end anchor is: at an arm's top, `p` is the fragment the arm was built in
      parent = b?.parentNode ?? p;
    // A key that reads more than its item and index (a slot) is read tracked, re-keying the rows as the runner's; a
    // pure one only where needed.
    const keyInputs = guard && !pure ? [] : null;
    const keys = pure
        ? null
        : items.map((item, i) => {
            if (!keyInputs) return key(() => item, () => i);
            const [value, inputs] = sampleInitializer(() => key(() => item, () => i));
            keyInputs.push(inputs);
            return value;
          }),
      keyAt = i =>
        keys
          ? keys[i]
          : key(
              () => items[i],
              () => i,
            );
    return untracked(() => {
      // Conditional arms leave their build fragment.
      if (b) p = a.parentNode;
      // Rows moving or leaving are adopted rows (a row waiting for its slice
      // shows its rendered values until then, and adopts at the current ones).
      // Another list's waiting rows keep their slices: no row's adoption reads
      // outside its own element.
      if (DOCUMENTS && b && waiting?.size) for (const x of [...waiting]) adoptLazy(x);
      // Keys that didn't move: new items to their rows, nothing else (LLP 1071.000 D2).
      if (pure && order && items.length === order.length) {
        let i = 0;
        for (; i < items.length; i++) {
          const item = items[i],
            r = order[i];
          if (r.item.n.v === item) continue;
          const k = keyAt(i);
          if (rowKey(k) !== r.k) break;
          writeItem(r.item.n, item);
        }
        if (i === items.length) return;
      }
      // A row's place in the last pass is its `at`; repeats count once a key repeats.
      const next = new Map(),
        gone = new Map(rows),
        seen = new Map();
      let adoptedKeys = null,
        localRecovery = null;
      const startListRecovery = message => {
        const [endMark, els] = scanListEnd(a);
        const keep = Documents?.keep(els);
        say(`each: a list built afresh: ${message}`);
        b = endMark;
        p.$n = b.nextSibling;
        clear(a, b);
        localRecovery = { keep, sites: keep ? new Map() : null };
      };
      if (DOCUMENTS && !b) {
        if (marked) {
          adoptedKeys = items.map((_, i) => {
            const k = rowKey(keyAt(i), next, seen);
            next.set(k, null);
            return k;
          });
          next.clear();
          const expected = eachOpen(adoptedKeys);
          if (a.data !== expected || expected.startsWith('e!')) {
            if (Portals) throw new Mismatch("adoption: a list's document does not match its items");
            startListRecovery("adoption: a list's document does not match its items");
          }
        } else if (Booting) AdoptedLists.add(p);
      }
      const buildItems = () => items.forEach((item, i) => {
        const k = adoptedKeys ? adoptedKeys[i] : rowKey(keyAt(i), next, seen);
        const inputs = guard ? [guard.n, ...(keyInputs?.[i] ?? [])] : null;
        if (k.startsWith('d')) journal.push(`each: repeated key ${k}`);
        let r = rows.get(k) ?? (TASK_REGIONS ? pending.get(k) : null);
        if (r?.s?.gone) r = null;
        if (r) {
          if (inputs && r.s) r.s.renderInputs = inputs;
          gone.delete(k);
          r.old = r.at;
          if (!Object.is(r.item.n.v, item)) writeItem(r.item.n, item);
          if (r.index.n.v !== i) write(r.index.n, i);
        } else if (DOCUMENTS && !b) {
          // Adopting: the row's elements are in place, in item order.
          r = { k, item: sig(item), index: sig(i) };
          let lazyRow = null;
          if (single && i && !sync && (FlushMask ? !overlaps(rd, FlushMask) : (AdoptTarget || overBudget()))) {
            // Past the adoption's budget (or during targeted adoption for a sibling row),
            // a row of one element waits for a slice (`lazy`); a press on it or a change
            // to its list adopts it first.
            let e = at(p);
            while (e && (e.nodeType !== 1 || passed(e))) {
              if (isBoundary(e)) throw new Mismatch(`adoption: expected a row, found <!--${e.data}-->`);
              e = e.nextSibling;
            }
            if (!e) throw new Mismatch(`adoption: expected a row, found nothing`);
            if (!AdoptTarget || !containsTarget(e)) lazyRow = e;
          }
          if (lazyRow) {
            p.$n = lazyRow.nextSibling;
            r.start = r.end = lazyRow;
            lazy([p, r, row, own, (waiting ??= new Set()), rd]);
          } else {
            let next = at(p);
            while (next && passed(next)) next = next.nextSibling;
            const last = next ? next.previousSibling : p.lastChild;
            // A served row of anything but one element begins at its own anchor.
            const served = marked
              ? (next?.nodeType === 8 && next.data === 'r' ? mark(p, 'r') : null)
              : (next?.nodeType === 8 && !isBoundary(next) ? mark(p) : null);
            if (marked && !served && next && isBoundary(next)) {
              throw new Mismatch(`adoption: expected a row, found <!--${next.data}-->`);
            }
            r.s = buildRow(p, r, row, own, false, inputs);
            // A row of one element is that element, as a fresh build keeps it
            // (a region at its top would have put its own anchors beside it).
            const first = last ? last.nextSibling : p.firstChild;
            if (served) [r.start, r.end] = [served, mark(p, marked ? '/r' : undefined)];
            else if (first && first.nodeType === 1 && first.nextSibling === at(p)) r.start = r.end = first;
            else if (marked) {
              throw new Mismatch("adoption: a row's document does not match its shape");
            } else {
              r.start = document.createComment('');
              p.insertBefore(r.start, first ?? at(p));
              r.end = mark(p);
            }
            if (!i) single = r.start.nodeType === 1;
          }
        } else {
          r = { k, item: sig(item), index: sig(i) };
          const frag = fragment(parent);
          r.s = buildRow(frag, r, row, own, TASK_REGIONS && !!PrepareTasks, inputs, true);
          if (TASK_REGIONS && PrepareTasks) {
            pending.set(k, r);
            const made = r;
            prepareScope(r.s, () => (prepared()?.next ?? rows).get(k) === made,
              () => !made.frag, () => { if (pending.get(k) === made) pending.delete(k); });
          }
          // A row of one element is that element (a region at its top would
          // have put its own anchors beside it); any other is bracketed.
          if (frag.childNodes.length === 1 && frag.firstChild.nodeType === 1) r.start = r.end = frag.firstChild;
          else {
            r.start = document.createComment(globalThis.__exactRender ? 'r' : '');
            r.end = document.createComment(globalThis.__exactRender ? '/r' : '');
            frag.prepend(r.start);
            frag.append(r.end);
          }
          r.frag = frag;
        }
        r.k = k;
        markRow(r);
        if (TASK_REGIONS && PrepareTasks && r.s) r.s.taskCurrent = () => (prepared()?.next ?? rows).get(k) === r;
        next.set(k, r);
      });
      if (localRecovery) {
        unadopted(() => (localRecovery.keep ? recordControlSites(localRecovery.sites, buildItems) : buildItems()));
      } else if (DOCUMENTS && !b && marked && !Portals) {
        const lazyMark = Lazy.length;
        try {
          buildItems();
        } catch (e) {
          if (!(e instanceof Mismatch)) throw e;
          rollbackLazy(lazyMark);
          endAll(next);
          next.clear();
          seen.clear();
          waiting?.clear();
          startListRecovery(e.message);
          unadopted(() => (localRecovery.keep ? recordControlSites(localRecovery.sites, buildItems) : buildItems()));
        }
      } else {
        buildItems();
      }
      return { next, gone, parent, keep: localRecovery?.keep ?? null, sites: localRecovery?.sites ?? null };
    });
  };
  const prepared = TASK_REGIONS && PrepareTasks ? memo(prepare) : prepare;
  effect(() => {
    const result = prepared();
    if (!result) return;
    untracked(() => {
      const { next, gone } = result;
      // Resolve the live parent from the anchor at apply time: a nested `each`
      // prepared inside a `when` arm moves from the arm's fragment into the DOM
      // before its own row update runs.
      const parent = b?.parentNode ?? result.parent;
      const list = (order = [...next.values()]);
      if (globalThis.__exactRender && b) a.data = eachOpen(list.map(r => r.k));
      for (let i = 0; i < list.length; i++) list[i].at = i;
      // Every row goes and the region is all its parent holds: emptied at once, but not where the parent holds a modal
      // route or a popover still shown for its exit, which may leave, or a child already leaving, such as a list's
      // wrapper kept for its popover's exit, which `viewChildren` passes over (navigation.js `sheetLeaves`,
      // `dismissalLeaves`).
      if (
        gone.size &&
        b &&
        !Leave &&
        list.every(r => r.frag) &&
        !a.previousSibling &&
        !b.nextSibling &&
        !viewChildren(parent).some(r => ['modal', 'popover'].includes(r.getAttribute('navigationPresentation')) || r.hasAttribute('data-exact-dismissing')) &&
        ![...parent.children].some(exiting)
      ) {
        endAll(gone);
        Portals?.rescue(parent);
        parent.textContent = '';
        parent.append(a, b);
      } else if (gone.size) {
        endAll(gone);
        for (const r of gone.values()) {
          let n = r.start;
          while (n) {
            const m = n.nextSibling;
            leave(n);
            if (n === r.end) break;
            n = m;
          }
        }
      }
      // Order, from the last row back: kept rows on the longest run already in
      // order stay; any other moves before the row after it; new rows go in
      // one fragment per run.
      if (b) {
        if (result.keep) {
          const frag = document.createDocumentFragment();
          const inserted = [];
          for (let i = 0; i < list.length; i++) {
            const r = list[i];
            if (r.frag) {
              frag.append(r.start === r.end ? r.start : r.frag);
              r.frag = null;
              if (r.s) inserted.push(r.s);
            }
          }
          const restore = result.keep(frag, result.sites);
          parent.insertBefore(frag, b);
          for (let i = 0; i < inserted.length; i++) ins(inserted[i]);
          restore?.();
        } else {
          const stay = inOrder(list);
          let anchor = b,
            batchRows = null,
            first = null,
            batchScopes = null;
          const flush = () => {
            if (batchRows) {
              let batch;
              if (batchRows.length === 1) {
                batch = batchRows[0].frag;
                batchRows[0].frag = null;
              } else {
                batch = document.createDocumentFragment();
                for (let j = batchRows.length - 1; j >= 0; j--) {
                  const row = batchRows[j];
                  batch.append(row.start === row.end ? row.start : row.frag);
                  row.frag = null;
                }
              }
              const resync = TASK_REGIONS && batchScopes ? Hooks.virtualListsIn?.(batch) : null;
              if (TASK_REGIONS && batchScopes) refreshPreparedLinkHrefs(batch);
              parent.insertBefore(batch, anchor);
              for (let j = batchRows.length - 1; j >= 0; j--) ins(batchRows[j].s);
              resync?.();
              if (TASK_REGIONS && batchScopes) for (let j = batchScopes.length - 1; j >= 0; j--) mounted(batchScopes[j]);
              anchor = first;
              batchRows = null;
              batchScopes = null;
            }
          };
          for (let i = list.length - 1; i >= 0; i--) {
            const r = list[i];
            if (r.frag) {
              (batchRows ??= []).push(r);
              if (TASK_REGIONS && r.s?.deferMount) (batchScopes ??= []).push(r.s);
              first = r.start;
              if (TASK_REGIONS) pending.delete(r.k);
              continue;
            }
            flush();
            if (!stay.has(i) && Portals) Portals.moveRange(parent, r.start, r.end, anchor);
            else if (!stay.has(i)) {
              const f = document.createDocumentFragment();
              let n = r.start;
              while (n) {
                const m = n.nextSibling;
                f.append(n);
                if (n === r.end) break;
                n = m;
              }
              parent.insertBefore(f, anchor);
            }
            anchor = r.start;
          }
          flush();
        }
      }
      rows = next;
      Paint?.list(parent);
      if (b) Hooks.virtualRowChanged?.(parent);
      if (DOCUMENTS) b ??= mark(p, marked ? '/e' : undefined);
    });
  }).$r = () => ({ a, b, rows, order, pure, list, key, prepared: prepared !== prepare ? prepared : null, sh, lazy: !!waiting?.size }); // for shared.js
}
// Adoption in slices (LLP 1048.001 D5): single-element keyed rows, marked
// `when`/`match` arms, and compiler-marked single-element subtrees (`sl`) adopt
// in the boot task until its budget runs out or browser input is pending, then
// in short macrotasks (`post`) so no one task blocks typed keys or taps. Any
// waiting unit adopts synchronously as soon as the reader's pointer, focus,
// early act or file drop reaches it, or its enclosing list changes; a waiting
// `when`/`match` arm cancels cleanly if its arm switches before its slice runs.
const ADOPT_MS = 8,
  SLICE_MS = 8;
let AdoptStart = Infinity,
  AdoptBy = Infinity,
  AdoptArms = 0,
  AdoptTarget = null,
  FlushMask = 0;
function containsTarget(node) {
  if (!AdoptTarget || !node) return false;
  if (Array.isArray(node)) {
    for (let i = 0; i < node.length; i++) {
      if (node[i] === AdoptTarget || node[i].contains?.(AdoptTarget)) return true;
    }
    return false;
  }
  return node === AdoptTarget || !!node.contains?.(AdoptTarget);
}
const overBudget = () => {
  if (AdoptBy === Infinity) return false;
  const t = performance.now();
  return t > AdoptBy || (t >= AdoptStart && inputPending());
};
// `LazyLists` (each list's waiting rows), `LazyUnits` (waiting arms and `sl` subtrees), and `AdoptingLazy` are the
// boot's autofocus's (focus.js `waitRows`), kept only where the plan can carry autofocus on a rendered document.
const Lazy = DOCUMENTS ? [] : null,
  LazyRows = DOCUMENTS ? new Map() : null,
  LazyLists = DOCUMENTS && BOOT_AUTOFOCUS ? new Set() : null,
  LazyUnits = DOCUMENTS && BOOT_AUTOFOCUS ? new Set() : null,
  FirstSliceHooks = DOCUMENTS ? [] : null;
let LazyAt = 0,
  LazyTask = null,
  LazyActive = false,
  AfterLazy = null,
  AdoptingLazy = 0;
function startLazy(root) {
  if (!LazyActive) {
    LazyActive = true;
    inflight.n++;
    Hooks.adoptCommand = adoptCommand;
    Hooks.beforeCommitWrite = flushOverlapping;
    Documents?.hear(root ?? document.getElementById('exact-root'), Waiting);
  }
  if (!LazyTask && LazyAt < Lazy.length && !Booting) LazyTask = scheduleSlice(slice);
}
/** Adopt a single-element subtree in a later slice once the adoption budget is spent (LLP 1048.001 D5). */
export function sl(p, f, rd = -1) {
  if (!DOCUMENTS || !Adopt || Portals) return f(p);
  const shouldDefer = FlushMask ? !overlaps(rd, FlushMask) : AdoptTarget ? true : overBudget();
  if (!shouldDefer) return f(p);
  let e = at(p);
  while (e && (e.nodeType !== 1 || passed(e))) {
    if (isBoundary(e)) throw new Mismatch(`adoption: expected an element, found <!--${e.data}-->`);
    e = e.nextSibling;
  }
  if (!e) throw new Mismatch('adoption: expected an element, found nothing');
  if (AdoptTarget && containsTarget(e)) return f(p);
  p.$n = e.nextSibling;
  lazyUnit({ k: 2, p, e, f, own: Owner, rd, done: false });
}
let RecordingControls = null;
export const REPLAY_SITE = 'data-exact-replay';
/** Collect a replacement's control identities while its row builds. */
export function recordControlSites(sites, build) {
  if (!DOCUMENTS) return build();
  const was = RecordingControls;
  RecordingControls = sites;
  try {
    return build();
  } finally {
    RecordingControls = was;
  }
}
function buildRow(p, r, row, own, prepared, inputs, detached = prepared) {
  return scope(() => {
    if ((DOCUMENTS && (Adopt || RecordingControls)) || globalThis.__exactRender) Owner.$eachKey = r.k;
    if (inputs) Owner.renderInputs = inputs;
    row(p, r.item, r.index, r.k);
  }, own, prepared, detached);
}
function servedRowKey(k) {
  const [, repeat, kind, value] = /^(?:d(\d+):)?(string|number|boolean):([\s\S]*)$/.exec(k);
  if (kind === 'string' && !value.isWellFormed()) return null;
  return servedKeyText(kind === 'string' ? value : kind === 'number' ? Number(value) : value === 'true', Number(repeat ?? 0));
}
function eachOpen(keys) {
  if (!keys.length) return 'e';
  const out = [];
  for (const k of keys) {
    const s = servedRowKey(k);
    if (s === null) return `e! ${keys.length}`;
    out.push(s);
  }
  return 'e ' + out.join(' ');
}
/** The served keys of the rows around the scope being built, outermost first; null where one has none. A row's scope
 * holds its key while a page is rendered or adopted (`buildRow`, list.js `createRow`). */
function rowKeys() {
  const keys = [];
  for (let s = Owner; s; s = s.up) {
    if (s.$row) {
      keys.push(s.$row.wrapper.getAttribute('data-listitemkey'));
    } else if (s.$eachKey !== undefined) {
      keys.push(servedRowKey(s.$eachKey));
    }
  }
  return keys.includes(null) ? null : keys.reverse();
}
/** The instance of plan site `site` being built (document_keys.rs `instance_key`): the site, which fixes its component
 * calls and arms, then its rows' keys; null where a key has no served form. */
export function instanceKey(site, keys = rowKeys()) {
  return keys && [site, ...keys].join(' ');
}
/** The site fixes a control's enclosing arms for this plan. Row keys supply the dynamic part of its identity. */
export function controlSite(el, site) {
  if (!globalThis.__exactRender && !(DOCUMENTS && RecordingControls)) return;
  const keys = rowKeys();
  if (!keys?.length) return;
  const id = instanceKey(site, keys);
  if (DOCUMENTS && RecordingControls) RecordingControls.set(id, RecordingControls.has(id) ? null : el);
  else el.setAttribute(REPLAY_SITE, id);
}
/** Whether a rendered row still waits to be adopted. */
export const rowsWait = () => DOCUMENTS && LazyRows.size > 0;
// Each list's waiting set holds its rows in ascending DOM order, so its first live row is its earliest.
function waitingForAutofocus(el, inside) {
  if (!LazyLists.size && !LazyUnits.size) return false;
  if (inside) return !!Waiting.at(el);
  for (const set of LazyLists) {
    for (const x of set) {
      const row = x[1].start;
      if (x[1].s || x[3]?.gone || !row.isConnected) { set.delete(x); LazyRows.delete(row); continue; }
      if (!el || row === el || (row.compareDocumentPosition(el) & 4)) return true;
      break;
    }
    if (!set.size) LazyLists.delete(set);
  }
  for (const x of LazyUnits) {
    const first = x.k === 1 ? x.els[0] : x.e;
    if (x.done || x.own?.gone || !first?.isConnected) { cancelLazy(x); continue; }
    if (!el || first === el || (first.compareDocumentPosition(el) & 4)) return true;
  }
  return false;
}
if (DOCUMENTS && BOOT_AUTOFOCUS) waitRows(waitingForAutofocus, () => Booting || AdoptingLazy > 0);
// `x`: a waiting row's parent, row, builder, owner and its list's waiting rows.
function lazy(x) {
  Paint?.wait(x[1].start);
  Lazy.push(x);
  LazyRows.set(x[1].start, x);
  x[4].add(x);
  if (BOOT_AUTOFOCUS) LazyLists.add(x[4]);
}
function lazyUnit(x) {
  if (x.k === 1) {
    for (const e of x.els) {
      Paint?.wait(e);
      LazyRows.set(e, x);
    }
  } else {
    Paint?.wait(x.e);
    LazyRows.set(x.e, x);
  }
  Lazy.push(x);
  if (BOOT_AUTOFOCUS) LazyUnits.add(x);
}
function cancelLazy(x) {
  if (Array.isArray(x)) {
    LazyRows.delete(x[1].start);
    x[4].delete(x);
    return;
  }
  if (x.done) return;
  x.done = true;
  if (x.k === 1) for (const e of x.els) LazyRows.delete(e);
  else LazyRows.delete(x.e);
  if (BOOT_AUTOFOCUS) LazyUnits.delete(x);
}
function rollbackLazy(from) {
  for (let i = from; i < Lazy.length; i++) cancelLazy(Lazy[i]);
  Lazy.length = from;
}
function settleSlice() {
  const needsScrollMark = Lazy.length > 0 && !LazyRows.size;
  const hasDomWork = needsScrollMark || Scrolls.size > 0 || Selects.size > 0 || !!Paint;
  runSlice({
    domDirty: hasDomWork,
    postLayoutWrite() {
      // Resolve the page's scroll mode once the last waiting row adopts, before draining authored scroll offsets.
      if (needsScrollMark) Hooks.documentScroll?.mark();
      if (Scrolls.size || Selects.size) drain();
      Paint?.flush();
    },
    observe() {
      if (HeadsMounted && SyncHead) {
        const start = clock.epoch === BootEpoch;
        if (start) Starting = true;
        try {
          SyncHead();
        } finally {
          if (start) Starting = false;
        }
      }
    },
  });
}
/** Adopt a waiting row, arm or element in place; on mismatch, rebuild locally with control-site transfer. */
function adoptLazy(x, defer = false) {
  const isRow = Array.isArray(x);
  let k, p, own, old, target, startNode, after = null;
  if (isRow) {
    let r, waiting;
    [p, r, , own, waiting] = x;
    old = r.start;
    LazyRows.delete(old);
    waiting.delete(x);
    if (r.s || own?.gone || !old.isConnected) return false;
    k = 0;
    target = startNode = old;
  } else {
    if (x.done) return false;
    cancelLazy(x);
    ({ k, p, own } = x);
    if (
      own?.gone ||
      (k === 1
        ? !x.a.isConnected || !x.b.isConnected || x.a.parentNode !== p || x.b.parentNode !== p
        : !x.e.isConnected || x.e.parentNode !== p)
    )
      return false;
    target = k === 1 ? x.els : x.e;
    startNode = k === 1 ? x.a.nextSibling : x.e;
    if (k === 2) after = x.e.nextSibling;
  }
  const keep = Documents?.keep(target),
    save = p.$n,
    acc = Adopt,
    lazyMark = Lazy.length;
  p.$n = startNode;
  Adopt = true;
  const endStage = !globalThis.__exactProduction ? stageConsole?.() : null;
  let mismatch = false,
    adopted = false,
    restore;
  if (BOOT_AUTOFOCUS) AdoptingLazy++;
  try {
    if (k === 0) x[1].s = buildRow(p, x[1], x[2], own);
    else if (k === 1) {
      const ns = scope(() => x.view(p), own);
      if (mark(p, '/a') !== x.b) throw new Mismatch('adoption: arm end moved');
      x.setScope(ns);
    } else {
      scope(() => x.f(p), own);
      if (p.$n !== after) throw new Mismatch('adoption: element subtree did not match its shape');
    }
    adopted = true;
    return false;
  } catch (e) {
    if (!(e instanceof Mismatch)) throw e;
    rollbackLazy(lazyMark);
    if (!globalThis.__exactProduction) {
      mismatch = true;
      endStage?.(false);
    }
    say(`${k === 0 ? 'each: a row' : k === 1 ? 'when: an arm' : 'mount: an element'} built afresh: ${e.message}`);
    Adopt = false;
    const frag = fragment(p);
    const buildUnit = () =>
      k === 0 ? buildRow(frag, x[1], x[2], own, false, null, true) : scope(() => (k === 1 ? x.view(frag) : x.f(frag)), own, false, true);
    const sites = keep && new Map();
    const ns = keep ? recordControlSites(sites, buildUnit) : buildUnit();
    restore = keep?.(frag, sites);
    if (k === 0) {
      const r = x[1];
      r.s = ns;
      if (frag.childNodes.length === 1 && frag.firstChild.nodeType === 1) r.start = r.end = frag.firstChild;
      else {
        r.start = document.createComment('');
        r.end = document.createComment('');
        frag.prepend(r.start);
        frag.append(r.end);
      }
      old.replaceWith(frag);
      ins(ns);
      Paint?.list(p);
    } else if (k === 1) {
      clear(x.a, x.b);
      x.b.before(frag);
      ins(ns);
      x.setScope(ns);
      Paint?.list(p);
    } else {
      x.e.replaceWith(frag);
      ins(ns);
      Paint?.list(p);
    }
  } finally {
    if (BOOT_AUTOFOCUS) AdoptingLazy--;
    if (!globalThis.__exactProduction && !mismatch) endStage?.(true);
    if (k === 0) markRow(x[1]);
    Adopt = acc;
    p.$n = save;
    if (!acc && !Replaying) {
      if (defer && adopted) queueMicrotask(() => Hooks.adopted?.(true));
      else Hooks.adopted?.(adopted);
    }
  }
  return { focus: restore?.() ?? false };
}
/** Adopt every live waiting unit whose transitive read mask overlaps `mask` before state mutates.
 * Propagates `FlushMask` so disjoint nested subtrees re-queue and stay lazy. */
export function flushOverlapping(mask) {
  if (!DOCUMENTS || !LazyRows.size || mask === 0 || Poisoned) return;
  const prevFlush = FlushMask,
    prevTarget = AdoptTarget,
    prevStart = AdoptStart,
    prevBy = AdoptBy,
    prevArms = AdoptArms;
  FlushMask = mergeMask(prevFlush, mask);
  AdoptTarget = null;
  AdoptStart = performance.now();
  const flushStart = globalThis.__exactProfile ? AdoptStart : 0;
  AdoptBy = AdoptStart + SLICE_MS;
  AdoptArms = 0;
  let adoptedAny = false;
  try {
    for (let i = LazyAt; i < Lazy.length && !Poisoned; i++) {
      const x = Lazy[i];
      const rd = Array.isArray(x) ? (x[5] ?? -1) : (x.rd ?? -1);
      if (!overlaps(rd, FlushMask)) continue;
      if (Array.isArray(x)) {
        if (x[1].s || x[3]?.gone || !x[1].start.isConnected) continue;
      } else if (x.done || x.own?.gone) continue;
      adoptLazy(x);
      adoptedAny = true;
    }
  } finally {
    FlushMask = prevFlush;
    AdoptTarget = prevTarget;
    AdoptStart = prevStart;
    AdoptBy = prevBy;
    AdoptArms = prevArms;
  }
  if (adoptedAny && !Poisoned) {
    settleSlice();
    if (globalThis.__exactProfile) {
      globalThis.__exactTraceHooks?.span('adopt.flushOverlapping', flushStart, performance.now(), {
        track: 'Mount',
        color: 'tertiary',
      });
    }
  }
  if (!LazyRows.size) Hooks.beforeCommitWrite = null;
}
// A language change adopts every waiting row, whose text is the render's (language-assets.js; a build with languages
// exports this).
function adoptAll() {
  if (!DOCUMENTS) return;
  while (LazyAt < Lazy.length) adoptLazy(Lazy[LazyAt++]);
  settleSlice();
  lazyDone();
}
function lazyDone() {
  if (LazyAt < Lazy.length || !Lazy.length) return;
  Lazy.length = LazyAt = 0;
  LazyRows.clear();
  FirstSliceHooks.length = 0;
  if (BOOT_AUTOFOCUS) LazyUnits.clear();
  Hooks.adoptCommand = null;
  Hooks.beforeCommitWrite = null;
  const wasActive = LazyActive;
  LazyActive = false;
  Documents?.hear(document.getElementById('exact-root'));
  if (DOCUMENTS && !HeadsMounted) Documents?.resetHead?.();
  const after = AfterLazy;
  AfterLazy = null;
  try {
    after?.();
  } finally {
    BootEpoch = -1;
    if (wasActive) inflight.n--;
  }
  if (BOOT_AUTOFOCUS && !Poisoned) resumeAutofocus();
}
// What page-checkpoint.js adopts waiting rows with as the reader reaches them: the row a node is in, its adoption
// outside a commit, and the check that none waits any more.
const Waiting = {
  at(target) {
    for (let n = target; n && n.nodeType === 1; n = n.parentNode) {
      const x = LazyRows.get(n);
      if (x) return x;
    }
  },
  adopt(x, defer, target = null) {
    const prevTarget = AdoptTarget,
      prevStart = AdoptStart,
      prevBy = AdoptBy,
      prevArms = AdoptArms;
    const outsideSlice = AdoptBy === Infinity;
    AdoptTarget = target ?? null;
    if (outsideSlice) {
      AdoptStart = performance.now();
      AdoptBy = AdoptStart + SLICE_MS;
      AdoptArms = 0;
    }
    let rebuilt;
    try {
      rebuilt = adoptLazy(x, defer);
    } finally {
      AdoptTarget = prevTarget;
      if (outsideSlice) {
        AdoptStart = prevStart;
        AdoptBy = prevBy;
        AdoptArms = prevArms;
      }
    }
    settleSlice();
    if (!LazyTask && LazyAt < Lazy.length && !Booting) LazyTask = scheduleSlice(slice);
    return rebuilt;
  },
  onFirstSlice(fn) {
    if (DOCUMENTS && Lazy.length && LazyAt < Lazy.length) FirstSliceHooks.push(fn);
  },
  done: lazyDone,
};
/** A drag from outside the page sends none of the pointer events that adopt a waiting row, so the file drop guard adopts
 * the row on the drag's path before the drop owners choose a zone. Answers whether that row was built afresh. */
export function adoptDropTarget(path) {
  if (!DOCUMENTS || !LazyRows.size) return false;
  for (const node of path) {
    const row = node.nodeType === 1 && LazyRows.get(node);
    if (!row) continue;
    const rebuilt = Waiting.adopt(row, true, path[0] ?? node);
    Waiting.done();
    return !!rebuilt;
  }
  return false;
}
const COMMAND_ID_FIRST = DOCUMENTS ? new Set([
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
]) : null;
const COMMAND_ID_SECOND = DOCUMENTS ? new Set(['openURL', 'postMessage', 'showPopover', 'togglePopover']) : null;
export function adoptId(id) {
  if (!DOCUMENTS || !LazyRows.size || typeof id !== 'string' || !id) return;
  const el = liveById(id);
  if (!el) return;
  let prev, row;
  while ((row = Waiting.at(el)) && row !== prev) {
    prev = row;
    Waiting.adopt(row, false, el);
  }
  Waiting.done();
}
function adoptCommand(name, args) {
  if (!DOCUMENTS || !LazyRows.size) return;
  if (COMMAND_ID_FIRST.has(name) && (name !== 'scrollBy' || args.length >= 3)) adoptId(args[0]);
  if (COMMAND_ID_SECOND.has(name) && (name !== 'postMessage' || args[2] === 'iframe')) adoptId(args[1]);
}
function slice() {
  LazyTask = null;
  if (FirstSliceHooks.length) {
    const hooks = FirstSliceHooks.splice(0);
    for (const h of hooks) h();
  }
  const start = performance.now(),
    end = start + SLICE_MS;
  // A waiting unit adopting here adopts its own children until the slice ends; the rest wait for later slices.
  AdoptStart = start;
  AdoptBy = end;
  AdoptArms = 0;
  let ran = 0;
  try {
    while (LazyAt < Lazy.length && !Poisoned) {
      const t = performance.now();
      if (t >= end || (ran && t >= start && inputPending())) break;
      adoptLazy(Lazy[LazyAt++]);
      ran++;
    }
  } catch (e) {
    poison(e);
  } finally {
    AdoptStart = AdoptBy = Infinity;
    AdoptArms = 0;
  }
  if (Poisoned) LazyAt = Lazy.length;
  else settleSlice();
  if (globalThis.__exactProfile) {
    globalThis.__exactTraceHooks?.span('adopt.slice', start, performance.now(), {
      track: 'Mount',
      color: 'primary-light',
      properties: { units: ran, remaining: Lazy.length - LazyAt },
    });
  }
  if (LazyAt < Lazy.length) {
    if (BOOT_AUTOFOCUS) resumeAutofocus();
    LazyTask = scheduleSlice(slice);
  } else lazyDone();
}
// ---------------------------------------------------------------- boot
/** What a page does once whatever its state (`work`, which the entry names: build.mjs), in a task of its own after
 * `waits`; the promise settles in the next task, where the entry starts the first render. A reader's press made
 * meanwhile waits for one of the two tasks, not for both as one. A piece that throws is said and the rest still run.
 * Null under the agent's clock and in a render, whose first render starts in the entry's own task. */
export const ahead = (work, waits) =>
  typeof document !== 'object' || agentMode()
    ? null
    : Promise.all(waits).then(() => new Promise(next => {
        for (const f of work) {
          try {
            f();
          } catch (e) {
            say(`ahead of the first render: ${e?.message ?? e}`);
          }
        }
        postTask(next);
      }));
/** Async-capable boot wrapper for live browser boots: yields once before mount's adoption
 * commit so module setup and adoption do not share one long task, while keeping `mount()`
 * synchronous for callers that rely on synchronous return (SSR, difftest, agent mode). */
export function mountAsync(f, after, defer) {
  if (typeof document === 'object' && !agentMode() && !globalThis.__exactRender) {
    const deferBoot = data.deferBoot;
    return yieldToMain().then(() => {
      const prev = data.deferBoot;
      if (deferBoot) data.deferBoot = true;
      try {
        return mount(f, after, defer);
      } finally {
        data.deferBoot = prev;
      }
    });
  }
  return mount(f, after, defer);
}
let PendingReplay = null;
/** Run buffered activation replay once the router has written the served page's initial entry. */
export function flushReplay() {
  const f = PendingReplay;
  PendingReplay = null;
  f?.();
}
/** Build the view into `#exact-root` and start the clock. */
export function mount(f, after, defer, opts) {
  if (opts?.asyncBoot) return mountAsync(f, after, defer);
  const profileStart = globalThis.__exactProfile ? performance.now() : 0;
  PendingReplay = null;
  const root = document.getElementById('exact-root');
  // A press on a `retainFocus` node keeps the focus where it is (an
  // editor's), as the web host's glue does: the browser's focus move on
  // pointerdown is prevented, unless the contact is on an editor.
  root?.addEventListener('pointerdown', ev => {
    const t = ev.target;
    if (!(t.closest?.('input, textarea, select') || t.isContentEditable) && t.closest?.('[retainFocus="true"]'))
      ev.preventDefault();
  });
  // Under the agent, and in a render, the clock is the driver's: no timer runs by itself.
  clock.agent = agentMode();
  // (a build kept no more: the page again, once)
  if (!clock.agent && typeof window !== 'undefined') reloadOnGone(window);
  Store.load();
  // Ask again each page answer that read the store when the device's store holds the app's own entries, which the
  // render never had (LLP 1048.000 D6); `res` does so for one made later. A dev reload's carried answers have no page
  // checkpoint, so this rule does not apply to them, as in the runner's carried boot.
  if (DOCUMENTS && Store.map.size && checkpoint().kept) {
    for (const r of Resources) {
      if (r.store && r.stand === 'page' && !r.fault) {
        r.baked = true;
      }
    }
  }
  if (DOCUMENTS && EARLY_FOCUS) checkpoint();
  // The reader's acts are taken before the boot changes the document: emptying it blurs its focused field, which is no
  // act of the reader's.
  const replay = DOCUMENTS ? Documents?.early(Waiting, root) : null;
  // A document whose page links no reader (page-checkpoint.js: its plan renders none) is built afresh, as one
  // rendered at another location or without its named answers.
  if ((DOCUMENTS && checkpoint().afresh) || (!Documents && document.querySelector('script[type="application/vnd.exact.checkpoint"]')))
    root.textContent = '';
  const bootCause = Origin.current ?? (agentColdCall() ? Origin.modelTool() : Origin.cause());
  // End the view if its commit is refused after `scope` returns (the list check below, settlement, or its tree
  // update), before rollback settles and flushes; a throw inside `f` ends its scope in `scope`.
  const buildView = () => {
    const view = scope(() => f(root));
    stood(Object.assign(() => {}, { refused: () => { if (!view.gone) end(view); } }));
  };
  const attempt = fresh => {
    let built = false;
    Adopt = DOCUMENTS && !fresh && !!(checkpoint().kept && root.firstChild);
    // A served document not adopted is not this boot's: its `portal` holder goes with its root.
    if (!Adopt) Portals?.abandon();
    // Elapsed time continues from where a render's clock stopped.
    start = clock.start = performance.now() - clock.now;
    const adopting = DOCUMENTS && Adopt;
    Starting = true;
    if (DOCUMENTS) {
      AdoptStart = performance.now();
      AdoptBy = AdoptStart + ADOPT_MS;
      AdoptArms = 0;
    }
    Booting = true;
    const endStage = !globalThis.__exactProduction && adopting ? stageConsole?.() : null;
    if (!globalThis.__exactProduction) setQuiet?.(2);
    let booted = Origin.as(bootCause, () =>
      commit(
        () => {
          startLate();
          // A page whose plan says `portal` indexes served movers before any site walks (LLP 1013.002 D7). Lists that
          // can declare or receive a mover, sit inside one, or hold a hatch/module pass `sync` to `each` so they adopt
          // whole during boot, while unrelated plain lists keep sliced adoption.
          if (DOCUMENTS && adopting && Portals) {
            Portals.index(root);
          }
          buildView();
          if (DOCUMENTS) {
            for (const p of AdoptedLists) {
              let n = at(p);
              while (n && (n.nodeType !== 1 || passed(n))) n = n.nextSibling;
              if (n) throw new Mismatch("adoption: a list's document holds more rows than its items");
            }
          }
          if (DOCUMENTS && adopting) Portals?.claimed();
          if (DOCUMENTS && !HeadsMounted && ((adopting && LazyAt >= Lazy.length) || (!adopting && checkpoint().afresh)))
            Documents?.resetHead?.();
          built = true;
        },
        adopting ? 'adopt' : 'boot',
      ),
    );
    if (!globalThis.__exactProduction) setQuiet?.(0);
    if (DOCUMENTS) {
      AdoptedLists.clear();
      Adopt = false;
      AdoptStart = AdoptBy = Infinity;
      AdoptArms = 0;
      if (!built || booted === false) {
        Lazy.length = LazyAt = 0;
        LazyRows.clear();
        FirstSliceHooks.length = 0;
        Hooks.beforeCommitWrite = null;
        AfterLazy = null;
        ReadAgain.clear();
        if (BOOT_AUTOFOCUS) {
          LazyLists.clear();
          LazyUnits.clear();
        }
      }
      Adopted = adopting && built && booted !== false;
    }
    if (!Adopted) Hooks.adopted?.(false);
    if (DOCUMENTS && adopting && !Adopted) Portals?.abandon();
    if (!globalThis.__exactProduction) endStage?.(Adopted);
    if (DOCUMENTS && !built && adopting && !Refused?.deferBoot) {
      // The document isn't this plan's projection: build afresh (and say so).
      say(`adoption abandoned ${Why}`);
      root.textContent = '';
      if (!globalThis.__exactProduction) setQuiet?.(2);
      booted = Origin.as(bootCause, () =>
        commit(() => {
          startLate();
          buildView();
          if (!HeadsMounted) Documents?.resetHead?.();
          built = true;
        }, 'boot'),
      );
      if (!globalThis.__exactProduction) setQuiet?.(0);
    }
    Booting = false;
    // A refused start is no start: a deferred boot's attempt starts again.
    if (!built || booted === false) {
      Starting = false;
      BootEpoch = -1;
    }
    return built && booted !== false;
  };
  const finishMount = () => {
    // the runner's journal line (LLP 1012 logs); skip the full-DOM walk on production live boots
    if (!globalThis.__exactProduction || clock.agent)
      say(`boot: ${root.getElementsByTagName('*').length} nodes, epoch ${clock.epoch}`);
    if (DOCUMENTS && Adopted) say('adopted the document');
    BootEpoch = clock.epoch;
    // The reader's own device, asked once the document is adopted with the render's answers (resources.js `res`); a
    // fresh boot asked it already. When slices still wait to adopt, wait until the last slice finishes so waiting arms
    // and subtrees adopt under the render's answers before the device's replace them.
    const askDevice = () => {
      const asked = [...ReadAgain];
      ReadAgain.clear();
      if (!Adopted || !asked.length) return;
      const start = clock.epoch === BootEpoch;
      if (start) Starting = true;
      try {
        commit(() => {
          for (const r of asked) R(r);
        }, "the reader's device, after the document's");
      } finally {
        if (start) Starting = false;
      }
    };
    // Rows waiting are in flight, for the agent's `clock settle`.
    if (DOCUMENTS && Lazy.length) {
      Starting = false;
      AfterLazy = askDevice;
      startLazy(root);
    } else {
      if (DOCUMENTS) askDevice();
      Starting = false;
      BootEpoch = -1;
    }
    root.dataset.bootMs = String(Math.round(performance.now()));
    // The document's autofocus (LLP 1035.000 D9), then each commit's mounts (`commit`, focus.js). A rendered page offers
    // it once the rows the reader reached are adopted and before the reader's early acts replay (page-checkpoint.js).
    // Replay pre-activation input before reconciling resting hover, including lazy rows adopted during replay,
    // so a later pointer move cannot run a hover handler that removes an earlier click's target.
    const runReplay = () => {
      let replayed = false;
      Replaying = true;
      try {
        if (DOCUMENTS && BOOT_AUTOFOCUS && replay) replay(bootAutofocus, Adopted);
        else {
          mayFocus();
          autofocus(root);
          if (DOCUMENTS) replay?.();
        }
        replayed = true;
      } finally {
        Replaying = false;
        if (DOCUMENTS && Adopted) Hooks.adopted?.(replayed);
      }
    };
    if (DOCUMENTS && Routes.length) PendingReplay = runReplay;
    else runReplay();
    const out = after?.();
    if (DOCUMENTS && after) flushReplay();
    if (globalThis.__exactProfile) {
      globalThis.__exactTraceHooks?.span(Adopted ? 'adopt' : 'boot', profileStart, performance.now(), {
        track: 'Mount',
        color: Adopted ? 'primary' : 'secondary',
        properties: { lazy: Lazy?.length ?? 0 },
      });
    }
    return out;
  };
  const qBefore = data.q.length;
  if (!attempt(false)) {
    root.textContent = '';
    if (defer && Refused?.deferBoot) {
      data.q.length = qBefore;
      for (const r of Resources) r.waiting = false;
      defer(() => {
        data.skipBaked = true;
        let ok;
        try {
          ok = attempt(true);
        } finally {
          data.skipBaked = false;
        }
        if (!ok) {
          if (DOCUMENTS && EARLY_FOCUS) replay?.(null);
          root.textContent = '';
          throw new Error(`boot refused ${Why}`);
        }
        return finishMount();
      });
      return null;
    }
    if (DOCUMENTS && EARLY_FOCUS) replay?.(null);
    // A boot whose settlement refused (a derive outside its type) is refused whole, as `Runner::boot` fails: nothing
    // shows.
    throw new Error(`boot refused ${Why}`);
  }
  return finishMount();
}
/** The page's checkpoint (LLP 1048.000 D6; page-checkpoint.js `read`), read once: none on a page whose plan renders no
 * document, which links no reader. */
let Checkpoint = null,
  Documents = null;
// A document's answer from the reader's own device was the render's: `res` adopts with it and asks it again, as a
// bake's (LLP 1048.007 D2); `ReadAgain` holds those the boot adopted with, for the commit after it.
export const READER = new Set(['exactViewport', 'exactPage']),
  ReadAgain = new Set();
export const documents = d => {
  Documents = d;
};
export const checkpoint = strict => (DOCUMENTS ? (Checkpoint ??= Documents?.read(strict) ?? { kept: null }) : { kept: null });
/** A declared resource's page answer when it names `source` and fits `type` (a list's element's: each.js
 * `keptMember`). */
export function keptAnswer(name, source, type) {
  if (!DOCUMENTS) return undefined;
  const kept = checkpoint().kept?.get(name),
    answer = kept?.source === source ? kept.answers.find(a => a[4] === undefined) : undefined;
  return answer && (!type || conforms(answer[1], type)) ? answer : undefined;
}
