// The event binders (LLP 1005 §Events): `on`, and each family's binder, passed to it by the generated module
// only where its plan binds that family.
import { imageEvent } from './elements.js';
import { pointer, record } from './pointer.js';
import { press } from './focus.js';
import {
  settleRadios,
  replaceFieldText,
  sourceField,
  textField,
  onSelection,
  editMenu,
  inertAncestor,
  guestMessageAuthorized,
  scrollDrag,
  pageScroller,
  scrollPort,
  scrollValues,
  contextAt,
  liveById,
  isInputClick,
  pressPointerType,
  pressSample,
  keyboardInset,
  onKeyboard,
  compositionSession,
  moveDialogExitLast,
  popoverSource,
} from './navigation.js';
import { Owner, onEnd, onMount, Origin, Media, inflight, Sounds, Flushing, Publishing, FocusQueue, Mut, commit, Writes, Finishes, deferForReplacement, DEVELOPMENT_STORE, Poisoned, Reporting, say, withTraversal, Dispatch, withInputAt } from './rt.js';
import { clock, advanceBeforeInput, advancing, FIRE_LIMIT, useAdvanceFocus } from './clock.js';
import { PAINT } from './timer-observations.js';
import { Mutations } from './resources.js';
import { start, adoptDropTarget, adoptId, adopting, Portals } from './mount.js';
import { Hooks, releaseHeld } from './tree.js';
import { input, Sh } from './pieces.js';
import { guardFileDrops } from '../web/drag-input.js';
// `Propagating`: the pointer's down or up a handler is running for, which its `stopPropagation()` and `preventDefault()`
// reach (commands.js); `KeyEvent`: the key, focus, wheel, contextmenu, dialog cancel, beforeunload or
// clipboard event whose handler is running, whose `preventDefault()` and `stopPropagation()` commands run before its
// commit returns (rt.js `Hosts`).
export let KeyEvent = null,
  Propagating = null;
export function setEvents(key, prop) {
  KeyEvent = key;
  Propagating = prop;
}
export function withEvent(key, prop, f) {
  const k = KeyEvent, p = Propagating;
  KeyEvent = key;
  Propagating = prop;
  try { return f(); } finally { KeyEvent = k; Propagating = p; }
}
export const clearEvent = f => (...a) => withEvent(null, null, () => f(...a));
// The event a `preventDefault()` or `stopPropagation()` command acts on, kept as it is issued; with none, the command
// runs in its turn after the tree update and acts on nothing.
export function bindEvent(name) {
  return (name === 'preventDefault' || name === 'stopPropagation') && (KeyEvent || Propagating) ? [KeyEvent, Propagating] : null;
}
export function deliverEvents(cmds, run) {
  for (let i = 0; i < cmds.length; ) {
    const c = cmds[i], e = c[3];
    if (e) {
      cmds.splice(i, 1);
      withEvent(e[0], e[1], () => run(c[0], c[1], c[2]));
    } else i++;
  }
}
export const withoutEvent = f => withEvent(null, null, f);
// Host observations rather than the person's act (LLP 1133.023 D7a, runner/src/runner/event.rs `observed`):
// run as `app` while the page shows (`asShown`), keeping no cause of their own while hidden.
const OBSERVED = new Set([
  'load', 'beforeunload', 'midimessage', 'framenavigation', 'framecapture', 'transformgeometry',
  'keyboardgeometrychange',
  'loadedmetadata', 'durationchange', 'timeupdate', 'play', 'playing', 'pause', 'ended', 'waiting',
  'seeking', 'seeked', 'ratechange', 'volumechange', 'canplay', 'fullscreenchange',
]);
/** A loaded piece's own handling of an event (files.js's file input): true when handled. */
export const OnHooks = {};
export const DEFERRED = {};
let DeferPost = null;
const arrivalCutoff = wall => Sh?.replayCutoff ?? (wall && start !== null ? Math.max(clock.now, performance.now() - start) : clock.now);
// Drain everything due by the event's arrival; a paint wait is its frame's, never an event's.
const advanceToInput = (to, wall) => {
  if (clock.timers.some(t => t.due <= to && !(wall && (t.frame || t.wait === PAINT))) || Mutations.some(m => m.due <= to || m.next <= to))
    advanceBeforeInput(to, wall);
};
// EXACT: the page module's `dispatched` hatch (native-glue.js), where it has one, hears the first action a dispatch runs,
// the event's time and when the action's commit began and ended, for its interaction spans. Without the hatch nothing is
// timed.
const timed = (event, run) => {
  const listen = globalThis.exact?.dispatched;
  if (typeof listen !== 'function') return run();
  const named = Dispatch.name, began = performance.now();
  Dispatch.name = null;
  try {
    return run();
  } finally {
    const name = Dispatch.name;
    Dispatch.name = named;
    if (name)
      try {
        listen({ name, input: event?.timeStamp ?? began, start: began, end: performance.now() });
      } catch (e) {
        globalThis.reportError?.(e);
      }
  }
};
const liveBinding = (e, own) => !own?.gone && (e.isConnected || e._exactEditor?.isConnected);

/** Piece events run under no DOM event, keep their caller's cause, and join the same queue as DOM listeners. */
export function orderedPiece(e, f, synchronous = false) {
  const own = Owner;
  return (...args) => withoutEvent(() => {
    const shared = Mut && Sh?.dispatchInput && Sh;
    if (!shared) return f(...args);
    const wall = !clock.agent, to = arrivalCutoff(wall), cause = Origin.cause();
    return shared.dispatchInput(to, synchronous, () => advanceToInput(to, wall), () =>
      liveBinding(e, own) ? Origin.as(cause, () => f(...args)) : false);
  });
}

export function drainPublishedFocus() {
  if (Flushing || Publishing) return !Poisoned;
  while (FocusQueue.length && !Poisoned) FocusQueue.shift()();
  return !Poisoned;
}
let pendingFocus = null, nextFocus = 0, suspendedCommands = null;
function deferFocus(run) {
  if (!advancing()) return false;
  pendingFocus ??= [];
  if (pendingFocus.length < FIRE_LIMIT) pendingFocus.push(run);
  else say(`refused input: held focus queue is full (${FIRE_LIMIT})`);
  return true;
}
function drainFocus(reset = false) {
  if (reset) { pendingFocus = null; return; }
  if (suspendedCommands || !pendingFocus) return;
  suspendedCommands = [];
  try {
    while (!Poisoned && (nextFocus < pendingFocus.length || suspendedCommands.length)) {
      if (nextFocus < pendingFocus.length) withoutEvent(pendingFocus[nextFocus++]);
      else withoutEvent(suspendedCommands.pop()[0]);
    }
  } finally {
    pendingFocus = null;
    nextFocus = 0;
    const abandoned = suspendedCommands;
    suspendedCommands = null;
    for (const [, finish] of abandoned) finish(false);
  }
}
function suspendCommands(resume, finish) {
  if (!suspendedCommands || nextFocus === pendingFocus.length) return false;
  // The pending input runs before the rest of this batch, without nesting commit tails.
  suspendedCommands.push([resume, finish]);
  return true;
}
function queueFocus(f) {
  f.deferFocus = deferFocus;
  // Focus raised by a host command must run before the commit starts its next command.
  useAdvanceFocus(drainFocus, suspendCommands);
}
export function on(e, kind, f, bind, recordPrefix) {
  // Server renders emit static `data-exact-on` and dispatch no browser events.
  if (globalThis.__exactRender) return;
  // The runner's dispatch_at fires what is due at the event's time first (a focus's `then` before the input); a refusal
  // still lets the event run.
  let received;
  const ends = kind === 'close' || kind === 'scrollend' || kind === 'cancel',
    pointer = kind === 'pointerdown' || kind === 'pointerup' || kind === 'pointercancel',
    alive = ends || pointer || kind === 'press' || kind === 'beforeinput' || kind === 'pointermove'
      || kind === 'contextmenu' || kind === 'scroll' || kind === 'scrolldragstart' || kind === 'scrolldragend',
    go = f,
    wall = !clock.agent,
    own = Owner,
    run = (...a) => {
      if (typeof a[0] === 'function') a[0] = a[0]();
      if (recordPrefix && Array.isArray(a[0])) a[0] = a[0].slice(0, recordPrefix);
      return go(...a);
    };
  f = (...a) => {
    const post = DeferPost;
    DeferPost = null;
    const isObserved =
      OBSERVED.has(kind) ||
      (kind === 'error' && !!e.$media) ||
      (kind === 'message' && !!e.exactNative) ||
      (kind === 'close' && e.localName === 'iframe');
    const key = KeyEvent;
    const propagation = pointer ? Propagating : null;
    const event = received ?? key ?? propagation;
    const traversal = received?.exactTraversal;
    const activates = ['press', 'contextmenu', 'dblclick'].includes(kind)
      || (kind === 'key' || kind === 'keycapture') && event?.key !== 'Escape'
      || kind === 'pointerdown' && event?.pointerType === 'mouse'
      || kind === 'pointerup' && event?.pointerType !== 'mouse';
    const inputAct = activates && (event?.isTrusted || isInputClick(event)) || kind === 'submit' && key?.isTrusted === true;
    const cause = isObserved ? Origin.shownCause(Origin.pageShown()) : Origin.person(inputAct);
    const shared = Mut && Sh?.dispatchInput && Sh;
    const to = arrivalCutoff(wall);
    // Click's binder has already handled navigation and propagation. A key, edit or pointer handler can still
    // affect this dispatch, so it must run before the browser takes its default.
    const synchronous = event?.eventPhase && event.cancelable && (key || propagation);
    // A queued change can start delivery after its field has been removed.
    const recheck = synchronous && (e.isConnected || e._exactEditor?.isConnected);
    const advance = () => advanceToInput(to, wall);
    const deliver = replayed => {
      try {
        if (replayed && event?.$stopped ||
            (alive || replayed || recheck) && !liveBinding(e, own)) return;
        const inputAt = !isObserved && typeof event?.timeStamp === 'number' ? event.timeStamp : null;
        const invoke = () => withEvent(key, propagation, () => timed(event, () => Origin.as(cause, () => {
          if (globalThis.__exactProfile && globalThis.__exactTraceHooks) {
            return globalThis.__exactTraceHooks.measure(`event:${kind}`, () => run(...a), {
              track: 'Events',
              color: 'secondary',
              properties: { kind },
            });
          }
          return run(...a);
        })));
        const traced = inputAt != null ? () => withInputAt(inputAt, invoke) : invoke;
        return traversal ? withTraversal(traversal, traced) : traced();
      } finally {
        if (replayed && traversal?.held) traversal.ran?.();
      }
    };
    const dispatch = replayed => {
      if (shared) return shared.dispatchInput(to, synchronous, advance, replayed ? () => deliver(true) : deliver, post);
      advance();
      return deliver(replayed);
    };
    if (!synchronous && f.deferFocus?.(() => dispatch(true))) return DEFERRED;
    // Work due before the event is not its handler: its `preventDefault()` and `stopPropagation()` act on nothing.
    const result = withoutEvent(() => (traversal ? withTraversal(null, dispatch) : dispatch()));
    if (result === DEFERRED && traversal) traversal.held = true;
    return result;
  };
  // A dialog's close or cancel (or a scroll's end a due task's removal outlived) can outlive its arm, even while an
  // exit animation keeps the element connected.
  const l = (t, g, capture = false) => {
    const listener = ev => {
      if (ev.$copy) return;
      const outer = received;
      received = ev;
      try { return withEvent(null, null, () => g(ev)); } finally { received = outer; }
    };
    e.addEventListener(t, listener, capture);
    if (ends) onEnd(() => e.removeEventListener(t, listener, capture));
    return listener;
  };
  if (OnHooks.file && e.localName === 'input' && e.type === 'file' && OnHooks.file(e, kind, clearEvent(f))) return;
  // media.js: the glue's reports
  if (e.$media && Media.MEDIA_EVENTS.has(kind)) return Media.mediaOn(e, kind, clearEvent(f));
  // A module view hears its module's events, and the page's own input as any element does (glue.js `attach`): a click
  // is its press.
  if (e.exactNative) {
    l('exact-native', ev => {
      if (ev.detail.kind === kind) f(...(ev.detail.value == null ? (kind === 'press' ? [pressRecord()] : []) : [ev.detail.value]));
    });
    if (kind === 'message') return;
  }
  if (e.localName === 'iframe' && kind === 'error') return l(kind, ev => f(ev.detail ?? 'iframe did not load'));
  // picture-in-picture.js: the failure's reason; a modal route's `cancel` ignores bubbling descendant cancels (file inputs).
  return bind
    ? bind(e, kind, f, l)
    : l(kind, kind === 'pictureinpictureerror' ? ev => f(ev.detail) : kind === 'cancel' && e.localName !== 'dialog' ? ev => { if (ev.target === e) f(); } : () => f());
}
// Each event family's binder, passed to `on` by the generated module only where its plan binds that family
// (emit.rs `binder`), so a plan carries only the families it hears; any other event is a plain listener.
// An image's `load` and `error` (elements.js `imageEvent`); another element's are plain listeners.
export const onImage = (e, kind, f, l) => (e.localName === 'img' ? imageEvent(e, kind, clearEvent(f), inflight, onMount, onEnd) : l(kind, () => f()));
// A link with a press is the app's navigation: the browser's is prevented. A modified or other-button click, a `target`
// or `download`, is the browser's alone and the press does not run, with a router or without (`router`, input-glue.js).
// a press action taking one more parameter hears the MouseEvent's modifiers (gallery F20) and point (LLP 1021 D2)
const pressRecord = (ev = {}) => {
  const sample = pressSample(ev) ?? ev;
  return [!!ev.shiftKey, !!ev.ctrlKey, !!ev.altKey, !!ev.metaKey, ev.clientX ?? 0, ev.clientY ?? 0, sample.detail ?? 0, pressPointerType(sample) ?? ''];
};
export const onPress = (e, kind, f, l) => {
  // the input piece presses it by key (input-glue.js `pressesByKey`)
  if (!e.matches('button, a[href], input, select, textarea, summary')) input();
  return l('click', ev => {
    const a = ev.target.closest?.('a[href]');
    if (a && a !== e && e.contains(a)) return;
    // a disabled box on the way presses nothing, as on iOS (PointerIOS.swift `activationTarget`)
    for (let n = ev.target; n && n !== e.parentNode; n = n.parentNode)
      if (n.nodeType === 1 && n.hasAttribute('disabled')) {
        ev.stopPropagation();
        return;
      }
    if (
      e.localName === 'a' &&
      (ev.button ||
        ev.metaKey ||
        ev.ctrlKey ||
        ev.shiftKey ||
        ev.altKey ||
        (e.target && e.target !== '_self') ||
        e.hasAttribute('download'))
    )
      return;
    ev.stopPropagation();
    if (e.localName === 'a') ev.preventDefault();
    const done = ev.detail > 0 ? press(e) : null;
    try {
      // a press of a Back control carries the Back it stands for (navigation.js `capturePress`)
      withTraversal(ev.exactTraversal, () => f(pressRecord(ev)));
    } finally {
      done?.();
    }
  });
};
// A checkbox's value is whether it is checked, a radio's its `value`; the platform moves the control at once, and an
// action that refuses snaps the box or the radio group back (glue.js, navigation.js). A host's change carries its own
// text (files.js: a picker's lines, which an input's value would flatten). A range's is a number (the events table). An
// action taking one more parameter hears the `InputEvent` (x2apps codeedit #2, survey #2).
export const onValue = (e, kind, f, l) => {
  // A direct echo needs a finish callback only while an external rewrite is held.
  let echoCheck = null;
  if (kind === 'input' && e.$echo) {
    e.$echo = check => { echoCheck = check ?? null; };
  }
  const run = (value, record, box, radio) => {
    const after = ok => {
      if (ok && echoCheck) echoCheck();
      if (box && e.$checked !== undefined && e.checked !== e.$checked) e.checked = e.$checked;
      if (radio) settleRadios(e, r => r.$checked);
    };
    const prev = DeferPost;
    DeferPost = after;
    let res;
    try {
      res = f(value, record);
    } finally {
      DeferPost = prev;
    }
    if (res !== DEFERRED) after(res);
  };
  return l(kind, ev => {
    if (ev instanceof CustomEvent) return f(ev.detail);
    const box = e.type === 'checkbox',
      radio = e.type === 'radio',
      v = box ? e.checked : e.type === 'range' ? Number(e.value) : e.value,
      rec = inputRecord(e, box || radio ? e.value : String(v), box ? e.checked : radio, ev);
    if ((Flushing || Publishing) && kind === 'change') FocusQueue.push(() => run(v, rec, box, radio));
    else run(v, rec, box, radio);
  });
};
// Check the reads before settlement can switch a conditional to another arm. `control` says the node is a control
// that shows a `value` (tree.js `controlValue`); any other input is checked only while its type holds text.
export function filterInput(e, action, control) {
  const run = (...args) => {
    if (deferForReplacement(() => run(...args))) return true;
    return commit(() => {
      const first = Writes.length;
      action(...args);
      if (first === Writes.length || !control && e.localName === 'input' && !/^(text|search|url|tel|email|password)$/.test(e.type)) return;
      const { binding, show } = e.$field;
      const assigned = new Set();
      for (let i = first; i < Writes.length; i++) assigned.add(Writes[i][0]);
      const seen = new Set(), pending = [binding];
      while (pending.length) {
        const node = pending.pop();
        if (assigned.has(node)) {
          e.$field.replace = replaceFieldText;
          Finishes.push(ok => {
            try { if (ok && !binding.gone) show(); }
            finally { e.$field.replace = undefined; }
          });
          break;
        }
        if (seen.has(node) || node.resource) continue;
        seen.add(node);
        for (const source of node.src) pending.push(source);
      }
    }, 'action');
  };
  return run;
}
export const onBeforeInput = (e, kind, f, l) =>
  l(kind, ev => withEvent(ev, null, () => f(inputRecord(e, e.value, false, ev))));
// Composition session events on plain text fields (LLP 1005): start at DOM compositionstart, end (capture,
// ahead of `writeValue`'s held rewrite) after any committing `input`, before later edits, keys, change or blur.
export const onComposition = (e, kind, f) => {
  let s = e.$compose;
  if (!s) {
    s = e.$compose = compositionSession(e, {
      has: k => !!s[k],
      live: () => (e._exactEditor ?? e).isConnected,
      deliver: (k, value) => {
        const h = s[k], run = () => (e._exactEditor ?? e).isConnected && !h[1]?.gone && withEvent(null, null, () => h[0](value));
        if (h) (Flushing || Publishing) ? FocusQueue.push(run) : run();
      },
      release: () => {
        releaseHeld(e);
        e.$markup?.releaseComposition?.();
      },
    });
  }
  const own = Owner;
  s[kind] = [f, own];
  onEnd(() => {
    if (s[kind]?.[1] === own) delete s[kind];
    if (!s.compositionend) s.clear();
    if (!s.compositionstart && !s.compositionend) s.open = s.pre = false;
  });
};
// A finger has no hover, as on Apple's hosts, whose hover is the pointer's and the pencil's: the enter and leave a touch
// sends around its tap would move hover intent on every tap. A mouse or a pen hovers. A node's hover spans the popovers
// it shows: the pointer crossing from the node onto an open popover whose source is the node (or inside it), or from
// one such popover onto another, stays on the node, so a trigger's hover holds as the pointer crosses onto its tip, and
// ends once the pointer is on neither or the popover closes under it. A pointer that reaches such a popover from
// anywhere else is not on the node. Its state is `unknown` until an observed or reconciled edge, so a first
// `pointerleave` under a resting pointer still fires; then `out`, `on` the node, or `spanned` over `popover` by
// `pointer`, the one that crossed onto it: another pointer leaving the popover or moving elsewhere does not move the
// first off it.
// Ignore events targeting an SVG `<use>` shadow copy of `e`: a `use` instance hovers as its `use` (LLP 1055.000 D17).
// Adopting a rendered document reconciles the current mouse or pen `:hover` path in registration (outermost-first)
// order once adoption stands, so a pointer already resting on a slice before activation delivers its initial enter once.
let adoptedHover = null,
  hoverPointer = null,
  watchingHoverPointer = false;
const canReconcileHover = () => {
  const pt = hoverPointer ?? globalThis.exact?.pt ?? null;
  if (pt) return pt === 'mouse' || pt === 'pen';
  return (
    globalThis.document?.documentElement?.dataset?.exactInput !== 'touch' &&
    (typeof matchMedia !== 'function' || matchMedia('(any-hover: hover)').matches)
  );
};
const flushAdoptedHover = ok => {
  if (!adoptedHover?.length) return;
  if (!ok) {
    adoptedHover = adoptedHover.filter(([e, own]) => e.isConnected && !own?.gone);
    if (!adoptedHover.length) adoptedHover = null;
    return;
  }
  const pending = adoptedHover;
  adoptedHover = null;
  const run = () => {
    if (!canReconcileHover()) return;
    for (const [e, own, set] of pending) if (e.isConnected && !own?.gone && e.matches?.(':hover')) set(true);
  };
  if (Flushing || Publishing) FocusQueue.push(run);
  else run();
};
const HoverOut = { phase: 'out' };
// Whether a state is on the node: `undefined` while it is unknown, so its first edge either way is heard.
const hovered = s => (s.phase === 'unknown' ? undefined : s.phase !== 'out');
/** One hover event's step: `enter` and `leave` of the node (`popover`, the open popover it shows that the pointer
 * went onto, or null), `popoverLeave` of the spanned popover (`home`, back onto the node; `popover`, onto another
 * open popover it shows, or null), each leave with its `pointer`'s id, `popoverClosed`, and
 * `gone`, a spanned popover's event after the node left the page, which hears no leave, as a browser sends none for a
 * removed node. `effect` is what the node's `hover` hears: true or false as it changes, else null. */
export function hoverStep(state, event) {
  const to = next => ({ state: next, effect: hovered(next) === hovered(state) ? null : hovered(next) });
  switch (event.type) {
    case 'enter':
      return to({ phase: 'on' });
    case 'leave':
      return to(state.phase === 'on' && event.popover ? { phase: 'spanned', popover: event.popover, pointer: event.pointer } : HoverOut);
    case 'popoverLeave':
      return to(
        state.phase !== 'spanned' || event.pointer !== state.pointer
          ? state
          : event.home
            ? { phase: 'on' }
            : event.popover
              ? { phase: 'spanned', popover: event.popover, pointer: state.pointer }
              : HoverOut,
      );
    case 'popoverClosed':
      return to(state.phase === 'spanned' ? HoverOut : state);
    case 'gone':
      return { state: HoverOut, effect: null };
  }
}
// The open popover `to` is in, when node `e` (or a node inside it) is its source (popover.js `popoverSource`).
const shownBy = (e, to) => {
  const pop = to?.closest?.('[popover]:popover-open'),
    source = pop && popoverSource(pop);
  return source && e.contains(source) ? pop : null;
};
export const onHover = (e, kind, f, l) => {
  let state = { phase: 'unknown' };
  if (!watchingHoverPointer && typeof addEventListener === 'function') {
    watchingHoverPointer = true;
    const track = ev => {
      if (ev.pointerType) hoverPointer = ev.pointerType;
    };
    for (const t of ['pointerover', 'pointerdown', 'pointermove'])
      addEventListener(t, track, { capture: true, passive: true });
  }
  const spanned = s => (s.phase === 'spanned' ? s.popover : null),
    send = event => {
      const was = spanned(state),
        step = hoverStep(state, event);
      state = step.state;
      const now = spanned(state);
      if (was !== now)
        for (const [at, type, capture, g] of spanning) {
          if (was) at(was).removeEventListener(type, g, capture);
          if (now) at(now).addEventListener(type, g, capture);
        }
      if (step.effect !== null) f(step.effect);
    },
    hear = (ev, event) => ev.pointerType === 'touch' || send(event),
    // Heard only while a popover is spanned, each on its own target: the popover's own leave and close, and the
    // document's next pointermove outside it, as a popover removed under the pointer sends neither. WebKit sends no
    // pointerover after such a removal until the pointer reaches another element, but every engine sends a pointermove
    // on each move. In the ordinary case the popover's pointerleave comes first, so the span has already ended.
    spanning = [
      [p => p, 'pointerleave', false, ev =>
        hear(ev, e.isConnected ? { type: 'popoverLeave', home: e.contains(ev.relatedTarget), popover: shownBy(e, ev.relatedTarget), pointer: ev.pointerId } : { type: 'gone' })],
      [p => p, 'toggle', false, ev =>
        ev.newState === 'closed' && hear(ev, e.isConnected ? { type: 'popoverClosed' } : { type: 'gone' })],
      [p => p.ownerDocument, 'pointermove', true, ev =>
        spanned(state).contains(ev.target) ||
        hear(ev, e.isConnected ? { type: 'popoverLeave', home: e.contains(ev.target), popover: shownBy(e, ev.target), pointer: ev.pointerId } : { type: 'gone' })],
    ];
  l('pointerenter', ev => ev.target !== e || hear(ev, { type: 'enter' }));
  const out = l('pointerleave', ev => ev.target !== e || hear(ev, { type: 'leave', popover: shownBy(e, ev.relatedTarget), pointer: ev.pointerId }));
  // The reconciled entry (`flushAdoptedHover`), which only ever says the pointer is on the node.
  if (adopting()) {
    Hooks.adopted = flushAdoptedHover;
    (adoptedHover ??= []).push([e, Owner, () => send({ type: 'enter' })]);
  }
  return out;
};
// A walk may start at any element of the page (a focus event's `relatedTarget`), where a `<form>`'s controls shadow its
// `parentNode` and `hasAttribute` by name, so it reads the DOM's own (a unit test's stand-ins have no DOM).
const NodeParent = globalThis.Node ? Object.getOwnPropertyDescriptor(Node.prototype, 'parentNode').get : function () { return this.parentNode; };
const exitingNode = n => !!globalThis.Element && n instanceof Element && Element.prototype.hasAttribute.call(n, 'data-exiting');
// DOM's `e.contains(n)` on Exact's tree as it stands: through a moved element's declaration where a plan has `portal`
// (LLP 1013.002 D1), and with a node an exit keeps on the page inside nothing, as one removed is.
const within = (e, n) => {
  for (; n; n = Portals ? Portals.up(n) : NodeParent.call(n)) {
    if (exitingNode(n)) return false;
    if (n === e) return true;
  }
  return false;
};
// The FocusEvent record, in contract/types selection.rs's order, its `within` read as the handler runs, so it needs no
// `id` on either element. With `portal` the handlers on the event's declaration path hear it in that order
// (portal.js `focus`, through `$focus`), and a box that only shows a moved element hears none of its focus.
export const onFocusWithin = (e, kind, f, l) => {
  queueFocus(f);
  (e.$focus ??= {})[kind] = l(kind, ev => {
    if (Portals && ev.$focusAt !== e) return Portals.focus(ev, kind);
    const related = ev.relatedTarget,
      names = [ev.target?.exactExitId ?? ev.target?.id ?? '', related?.exactExitId ?? related?.id ?? null];
    const run = () => {
      if (!ev.$stopped) withEvent(ev, null, () => f([...names, within(e, related)]));
    };
    // Removing the focused subtree fires inside reconciliation. Its replacement must be attached before an
    // ancestor's focus action commits and publishes the tree, as for ordinary focus and blur below.
    if (Flushing || Publishing) FocusQueue.push(run); else run();
  });
};
// `keycapture` hears keydown outermost first, then `key` bubbles; `keyup` bubbles too (#140). An action taking one more
// parameter hears the KeyboardEvent record (contract/types selection.rs's order: code, repeat and isComposing last; a
// keyCode-229 keydown, one an input method processed, is composing, as web code takes it: WebKit's Enter that commits a
// composition comes after `compositionend`, isComposing false). With nothing focused a key or a clipboard event targets
// `<body>`, outside the app, where the DOM's `window` listeners hear it: the first root's handlers hear any event whose
// target is `<body>` or `<html>` (`atBody`; never a copy a flow forwards to a detached node), on `<html>` as it
// bubbles, so after the shortcuts (input-glue's capture listener) and before the document's defaults (a sheet's Escape,
// a list's ⌘A), its `keycapture` before its `key`.
let BodyHeard;
const atBody = (e, kind, g) => {
  (e.$body ??= {})[kind] = g;
  if (!globalThis.document?.documentElement) return g;
  BodyHeard ??= ['keydown', 'keyup', 'copy', 'cut', 'paste'].map(t =>
    document.documentElement.addEventListener(t, ev => {
      const root = document.getElementById('exact-root'),
        h = root?.firstElementChild?.$body;
      if (!h || (ev.target !== document.body && ev.target !== document.documentElement)) return;
      if (t === 'keydown') {
        h.keycapture?.(ev);
        h.key?.(ev);
      } else h[t]?.(ev);
    }),
  );
  return g;
};
export const onKey = (e, kind, f, l) => {
  const type = kind === 'keyup' ? 'keyup' : 'keydown';
  if (!(e.exactFlowEvents ??= []).includes(type)) e.exactFlowEvents.push(type);
  return l(
    type,
    atBody(e, kind, ev => {
      if (ev.$stopped || (kind === 'keycapture' && ev.exactFlowCapture && !ev.exactFlowCapture.includes(e))) return;
      withEvent(ev, null, () =>
        f(ev.key, [
          ev.key,
          ev.shiftKey,
          ev.ctrlKey,
          ev.altKey,
          ev.metaKey,
          ev.code,
          ev.repeat,
          !!(ev.isComposing || ev.keyCode === 229 || ev.key === 'Process'),
        ]),
      );
    }),
    kind === 'keycapture',
  );
};
// a MIDI input's message (LLP 1125 D8), filtered by `midiinputs` in midi.js
export function onMIDI(e, kind, f) {
  const pair = [e, clearEvent(f)],
    listeners = (Sounds.midi ??= new Set());
  listeners.add(pair);
  onEnd(() => listeners.delete(pair));
}
function onWindow(kind, listener) {
  addEventListener(kind, listener);
  onEnd(() => removeEventListener(kind, listener));
}
// The window's, heard by every connected element that declares it (studio diary R17).
export const onUnload = (e, kind, f, l) => {
  return onWindow('beforeunload', ev => {
    if (e.isConnected) withEvent(ev, null, f);
  });
};
// A dialog's own `cancel` runs its action inside the browser's dispatch, so the action's `preventDefault()` cancels that
// event (LLP 1021 §4). A descendant's `cancel` (a file input's) runs under no event; one dispatched while another commit
// is writing joins that commit under no event in `commit()`.
export const onCancel = (e, kind, f, l) => {
  if (e.localName !== 'dialog') return l(kind, ev => { if (ev.target === e) f(); });
  const own = Owner;
  l(kind, ev => {
    if (ev.target !== e) return f();
    if (!e.isConnected || own?.gone) return;
    // A dev reload's frozen checkpoint would hold the action past the dispatch.
    if (!Writes && DEVELOPMENT_STORE) {
      globalThis.__exactDevReplacement?.thaw?.();
      if (!e.isConnected || own?.gone) return;
    }
    return withEvent(ev, null, f);
  });
  moveDialogExitLast(e);
};
// Enter's default: after every `key` handler on the path (the window's listener is last), unless one prevented it, and
// after the browser's own default, HTML's `change` on Enter (gallery F26); the field's next key or edit (before it
// applies; an Enter from a textarea or an editor edits itself) runs it first, so the action reads the text Enter
// submitted (r27 t2: typing at once after Enter submitted the next text)
export const onSubmit = (e, kind, f, l) => {
  return l('keydown', ev => {
    if (ev.key === 'Enter' && !ev.isComposing && ev.keyCode !== 229 && !ev.$submit) {
      ev.$submit = true;
      addEventListener(
        'keydown',
        w => {
          if (w !== ev || ev.defaultPrevented) return;
          const run = () => {
            if (run.done) return;
            run.done = true;
            e.removeEventListener('keydown', run, true);
            e.removeEventListener('beforeinput', run, true);
            withEvent(ev, null, f);
          };
          e.addEventListener('keydown', run, true);
          if (ev.target.localName !== 'textarea' && !ev.target.isContentEditable)
            e.addEventListener('beforeinput', run, true);
          setTimeout(run);
        },
        { once: true },
      );
    }
  });
};
// A package view's declared event (LLP 1133.021 §9 item 2): a message `{"exact:event": name, "args": […]}` runs `f`
// with the arguments as the runtime holds values of `types` (facts.rs `surface_type_json`): a record by position, a
// field left out none.
const fromJSON = (j, t) =>
  typeof t === 'string'
    ? j
    : Array.isArray(t)
      ? t[0] === '?'
        ? j == null
          ? null
          : fromJSON(j, t[1])
        : t[0] === 'e'
          ? j
          : (Array.isArray(j) ? j : []).map(x => fromJSON(x, t[1]))
      : Object.entries(t).map(([f, u]) => fromJSON(j?.[f] ?? null, u));
export const viewEvent = (name, types, f) => text => {
  let m;
  try {
    m = JSON.parse(text);
  } catch {
    return;
  }
  if (m?.['exact:event'] === name) f(...types.map((t, i) => fromJSON(m.args?.[i] ?? null, t)));
};
// Only from the origin of the src the app committed (glue.js `guestMessageAuthorized`, LLP 1020 D2): a guest that
// navigated away is not heard; an opaque sandbox's origin is "null".
export const onMessage = (e, kind, f, l) => {
  // a GPU canvas's surface (x.message)
  if (e.localName !== 'iframe')
    return l('exact-native', ev => {
      if (ev.detail?.kind === 'message') f(ev.detail.value);
    });
  return onWindow('message', ev => {
    if (ev.source === e.contentWindow && guestMessageAuthorized(e, ev.origin))
      withEvent(null, null, () => f(typeof ev.data === 'string' ? ev.data : JSON.stringify(ev.data)));
  });
};
// The port's offsets, as the web host sends them (`glue.js` `attach`); an action taking one more parameter hears the
// `ScrollEvent` record. The boot's restored offset ends no reader's scroll, unless a smooth restore went on to
// deliver scrolls. When `scroll document` makes the document the active scroller (`pageScroller`), the browser fires
// `scroll` and `scrollend` at `document` (bubbling to `window`), so `document-scroll.js` forwards them here.
export const onScroll = (e, kind, f, l) => {
  const own = Owner;
  const fire = () => {
    if (own?.gone) return;
    if (e.$bootScroll) {
      e.$bootScroll = false;
      return;
    }
    e.$bootScrollEnd = false;
    const values = scrollValues(scrollPort(e));
    values.push(...(e.$list?.scrollAnchor() ?? [null, 0]), e.$zoom ?? 1);
    const previous = Reporting.now;
    Reporting.now = e;
    try { f(values[0], values[1], values); }
    finally { Reporting.now = previous; }
  };
  const slot = kind === 'scrollend' ? '$docScrollEnd' : '$docScroll';
  const doc = () => withEvent(null, null, fire);
  (e[slot] ??= new Set()).add(doc);
  Reporting.watch?.(e);
  onEnd(() => { e[slot]?.delete(doc); Reporting.unwatch?.(e); });
  return l(kind, ev => {
    if (!pageScroller(e) || ev?.$zoom) fire();
    else if (kind === 'scrollend') e.$bootScrollEnd = false;
    else e.$bootScroll = false;
  });
};
export const onScrollend = (e, kind, f, l) => {
  const own = Owner;
  const fire = () => {
    if (own?.gone) return;
    if (e.$bootScrollEnd) {
      e.$bootScrollEnd = false;
      return;
    }
    const previous = Reporting.now;
    Reporting.now = e;
    try { f(); }
    finally { Reporting.now = previous; }
  };
  const doc = () => withEvent(null, null, fire);
  (e.$docScrollEnd ??= new Set()).add(doc);
  Reporting.watch?.(e);
  onEnd(() => { e.$docScrollEnd?.delete(doc); Reporting.unwatch?.(e); });
  return l(kind, ev => {
    if (!pageScroller(e) || ev?.$zoom) fire();
    else e.$bootScrollEnd = false;
  });
};
// A scroll drag's start and release, one tracker for both (navigation.js `scrollDrag`; Charlie, 2026-11-10): the
// release's `ScrollDragEvent` is its velocity and no target, which a browser never says.
export const onScrollDrag = (e, kind, f, l) => {
  if (!e.$scrollDrag) {
    e.$scrollDrag = {};
    const own = Owner;
    const onDoc = scrollDrag(
      e,
      l,
      () => e.$scrollDrag.scrolldragstart?.(),
      (vx, vy) => e.$scrollDrag.scrolldragend?.([vx, vy, null, null]),
    );
    const forward = () => {
      if (!own?.gone) withEvent(null, null, onDoc);
    };
    (e.$docScroll ??= new Set()).add(forward);
    onEnd(() => e.$docScroll?.delete(forward));
  }
  e.$scrollDrag[kind] = f;
};
// Pull to refresh is a native port's; the web has none (`glue.js` attaches nothing).
export const onRefresh = () => {};
export const onDblclick = (e, kind, f, l) => {
  return l(kind, ev => {
    ev.preventDefault();
    f();
  });
};
// pointer.js (LLP 1005 §Events, 1056 §3)
export const onPointer = (e, kind, f, l) => {
  return pointer(
    e,
    kind,
    kind === 'pointermove'
      ? r => withEvent(null, null, () => f(r))
      : (r, ev) => withEvent(null, ev, () => f(r)),
  );
};
// UI Events' `contextmenu` is a PointerEvent: where the secondary click was (studio diary R22).
// A text field's own edit menu stays the browser's (navigation.js `editMenu`); a control's input has none, so its
// node's handler runs (#487). The nearest handler alone hears it, as on the wasm host and macOS (review b5-b 3). The
// browser's menu is its default, which only the action's `preventDefault()` stops once its own render succeeds, before
// post-render commands (such as `focus`, whose handler may fail independently) run (LLP 1021 §5.1).
export const onContextmenu = (e, kind, f, l) => {
  return l(kind, ev => {
    if (editMenu(ev.target)) return;
    ev.stopPropagation();
    let prevented = false, stopped = false, finalized = false, armed = false;
    const apply = ok => {
      if (finalized) return;
      finalized = true;
      if (!ok) return;
      if (prevented) ev.preventDefault();
      if (stopped) ev.$stopped = true;
    };
    const arm = () => {
      if (armed || !Finishes) return;
      armed = true;
      Finishes.push(apply);
    };
    const pending = {
      type: 'contextmenu',
      preventDefault() {
        prevented = true;
        arm();
      },
      get $stopped() {
        return stopped;
      },
      set $stopped(v) {
        stopped = v;
        if (v) arm();
      },
    };
    const result = withEvent(pending, null, () => f(() => record(e, ev)));
    if (!finalized && result && result !== DEFERRED && !Poisoned) apply(true);
  });
};
// DOM's own, bubbling to every ancestor's handler; one that calls `preventDefault()` keeps the scroll (a pinch is a
// Control-held wheel) from happening (studio diary R3).
export const onWheel = (e, kind, f, l) => {
  return e.addEventListener(
    'wheel',
    ev => {
      if (ev.$stopped || e.matches(':disabled') || inertAncestor(e)) return;
      withEvent(ev, null, () =>
        f([
          ...record(e, ev).slice(0, 2),
          ev.deltaX,
          ev.deltaY,
          ev.deltaMode,
          ev.shiftKey,
          ev.ctrlKey,
          ev.altKey,
          ev.metaKey,
        ]),
      );
    },
    { passive: false },
  );
};
// Files dropped from outside, each a `Picked` record whose `path` is a `doc:` handle, and a file drag's enter and leave (files.js, documents-glue.js;
// studio diary R19).
export const onFileDrop = (e, kind, f, l) => {
  const root = e.ownerDocument?.getElementById?.('exact-root');
  if (root && !globalThis.__exactRender) {
    const live = () => (e._exactEditor ?? e).isConnected && !(e._exactEditor ?? e).closest('[data-exiting]');
    onEnd(guardFileDrops(root, node => Boolean(node.$exactTree || node.exactMarkup || node.exactNative), live,
      node => node.$portal?.anchor.parentNode, () => globalThis.exact?.hatchWords, adoptDropTarget));
  }
  return OnHooks.drop?.(e, clearEvent(f));
};
export const onFileDrag = (e, kind, f, l) => {
  return OnHooks.drag?.(e, kind, clearEvent(f));
};
// A drag of the node itself, its start and end, which drag-out.js tells it (LLP 1094.000 D16): the point it began at and
// no data, which is the node's own.
export const onDragSource = (e, kind, f, l) => {
  e.exactDragEvents = true;
  l(`exact${kind}`, ev => {
    const d = ev.detail;
    f([d.x, d.y, [], '', '', d.effect, d.shift, d.ctrl, d.alt, d.meta, d.cx, d.cy, [], []]);
  });
};
// Normal blur commits before focusout chooses its DOM path. Flush callbacks run before post-flush focus commands or
// autofocus; retired owners never dispatch teardown blur. Ignore SVG `<use>` shadow copies (`ev.target !== e`).
export const onFocus = (e, kind, f, l) => {
  queueFocus(f);
  const own = Owner,
    run = () => (e.isConnected || !!e._exactEditor?.isConnected) && !own?.gone && withEvent(null, null, f);
  return l(kind, ev => ev.target === e && (Flushing || Publishing ? FocusQueue.push(run) : run()));
};
// the nearest handler hears the ClipboardEvent record, a paste's files as Picked records (files.js); the default (a
// field's own paste) proceeds unless it calls preventDefault() (#125)
export const onClipboard = (e, kind, f, l) => {
  if (kind === 'paste') OnHooks.pasteWarm?.();
  const handler = atBody(e, kind, ev => {
    ev.stopPropagation();
    withEvent(ev, null, () => {
      const text = ev.clipboardData?.getData('text/plain') ?? '', files = kind === 'paste' ? (OnHooks.pasted?.(ev, text) ?? []) : [];
      if (files) f([text, files]);
    });
  });
  ((e._exactClipboard ??= {})[kind] ??= []).push(handler);
  return l(kind, handler);
};
export const onToggle = (e, kind, f, l) => l(kind, ev => f([ev.oldState, ev.newState]));
// @ref LLP 1039 D11 — `keyboardgeometrychange` on the root `main`, dispatched after D9 commits when overlap changes.
let keyboardListener = null, announcedKeyboard = 0;
export function notifyKeyboardGeometry() {
  const next = keyboardInset();
  if (next === announcedKeyboard) return;
  announcedKeyboard = next;
  const active = keyboardListener;
  if (active && active.e.isConnected && !active.own?.gone) withEvent(null, null, () => active.f([next]));
}
export const onKeyboardGeometry = (e, kind, f) => {
  if (globalThis.__exactRender) return;
  const entry = { e, f, own: Owner };
  keyboardListener = entry;
  onEnd(() => { if (keyboardListener === entry) keyboardListener = null; });
  const ex = (globalThis.exact ??= {});
  if (!ex.keyboardChanged) {
    const changed = () => {
      if (!deferForReplacement(changed)) notifyKeyboardGeometry();
    };
    ex.keyboardChanged = changed;
    globalThis.visualViewport?.addEventListener('resize', changed);
    onKeyboard(changed);
  }
};
// a capture's `FrameCapture`, always the refusal (frame-navigation.js, LLP 1020.002 D7)
export const onFrameCapture = (e, kind, f, l) =>
  l('exactcapture', ev => f(['path', 'width', 'height', 'error', 'message'].map(k => ev.detail[k])));
// an iframe's navigation records, the subset a page sees (frame-navigation.js, LLP 1020.002 D2)
export const onFrameNavigation = (e, kind, f) => {
  if (globalThis.__exactRender) return;
  inflight.n++;
  import('./frame-navigation.js')
    .then(m =>
      m.watch(e, (name, r) => {
        if (name === kind) withEvent(null, null, () => f(m.positional(r)));
      }),
    )
    .finally(() => inflight.n--);
};
// a press on an inline atom (LLP 1045.000 D7), its `AtomEvent` record the event's detail (atoms.js, markup-editor.js)
export const onAtompress = (e, kind, f, l) =>
  l(kind, ev => {
    if (Array.isArray(ev.detail)) f(ev.detail);
  });
export const onSelectionChange = (e, kind, f, l) => {
  if (globalThis.__exactRender) return;
  return sourceField(e)
    ? l(kind, () => f(inputRecord(e, e.value, false)))
    : onEnd(onSelection(e, (text, a, b, rects) => withEvent(null, null, () => f([text, a, b, rects]))));
};
/** `select`: the editor's selection facts (runner Event::Select); a field's `InputEvent` (x2apps codeedit #2). */
export function onSelect(e, f) {
  if (globalThis.__exactRender) return;
  f = orderedPiece(e, f);
  e.$select = f;
  e.addEventListener('select', () => {
    if (textField(e)) f(inputRecord(e, e.value, false));
  });
}
/** The `InputEvent` record (contract/types selection.rs's order); a type
 * with none has its caret after its text, a control 0, 0, `none`. */
function inputRecord(e, value, checked, event) {
  const n = e.value?.length ?? 0,
    field = sourceField(e);
  return [
    value,
    checked,
    field ? (e.selectionStart ?? n) : 0,
    field ? (e.selectionEnd ?? n) : 0,
    field ? (e.selectionDirection ?? 'none') : 'none',
    event?.inputType ?? '',
    event?.data ?? null,
    event?.cancelable ?? false,
    event?.isComposing ?? false,
  ];
}
/** A context menu's popover (LLP 1021 §5.1): after the node's own `contextmenu` (both fire), the popover its
 * `contextpopover` names opens anchored to it, the browser's own menu prevented and no ancestor hearing the event
 * (macOS consumes the click too); a text field's edit menu stays the browser's (navigation.js `editMenu`), and a
 * disabled or inert node opens nothing. */
export function cp(e) {
  if (globalThis.__exactRender) return;
  e.addEventListener('contextmenu', ev => {
    if (
      ev.$cp ||
      !e.getAttribute('contextpopover') ||
      editMenu(ev.target) ||
      e.matches(':disabled') ||
      inertAncestor(e)
    )
      return;
    ev.$cp = 1;
    ev.preventDefault();
    ev.stopPropagation();
    contextAt(ev, () => {
      if (!e.isConnected || e.matches(':disabled') || inertAncestor(e)) return;
      const id = e.getAttribute('contextpopover') ?? '';
      adoptId(id);
      const p = liveById(id);
      // An engine that does not know `:popover-open` has no popover open
      if (p && !((globalThis.CSS?.supports?.("selector(:popover-open)") ?? true) && p.matches(':popover-open'))) return [p, e];
    });
  });
}
