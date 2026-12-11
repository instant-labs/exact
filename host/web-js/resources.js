// Resources and mutations (LLP 1016): a resource's value, the arguments it settled with and its one ticket in flight;
// a mutation's slot and its newest-winning, queued or parallel tickets; each request's reply lands in its own commit.
import { notifySettle } from './held.js';
import { sendRequest } from './request-send.js';
import { rt as Link } from './rt-link.js';
import { takeSourceFault, takeSourceAnswer } from '../web/faults.js';
import { conforms, eq, equal, unchangedArguments, failureCode, failureReason, loneSurrogate, Refusal, Failed, checkArguments, finiteArguments } from './shape.js';
import * as Ov from './overlay.js';
import {
  node, read, sampleInitializer, memo, write, onEnd, commit, recommit, deferForReplacement, say, journal,
  alert, alertResource, CommitAlerted, W, R, data, Store, inflight, Inspections, DEVELOPMENT_STORE,
  Out, Landed, Sends, Writes, Finishes, Refused, Restoring, Poisoned, unasked, stood, Sched, beforeCommitWrite, bitMask,
} from './rt.js';
import { clock, armedAt, drive, timerExecution, useMutations, Origin, Invocation } from './clock.js';
import { booting, bootAdopting, checkpoint, READER, ReadAgain, keptAnswer } from './mount.js';
import { Sh } from './pieces.js';
const STORE_WRITES = true;
/**
 * A failed ask the page now shows, to the page module's `failed` hatch (native-glue.js): whether a resource or a
 * mutation, its name, its source's name, the failure's code (`offline`, `timeout`, `refused`, `shape`, `storage` or
 * `error`, shape.js `failureCode`), and whether an answer it kept still shows; never the call's arguments. One record
 * per failed ask: an ask a newer one superseded lands nothing, an answer the source shapes as a refusal is an answer,
 * and a retry is an ask of its own, which reports only if it fails too; one asked again at once, as what it reads changed
 * while it was in flight, sends none. Inside a commit it is sent once the commit stands and only if the failure still
 * shows then (`shows`): a refused commit takes its failure back, and a later write in the same commit (an assignment to
 * the mutation's slot, a send after it) clears it. Without the hatch nothing is sent.
 */
function failedAsk(kind, name, source, code, kept, shows = () => true) {
  const hatch = globalThis.exact?.failed;
  if (typeof hatch !== 'function') return;
  const send = () => {
    try {
      hatch({ kind, name, source, code: code || 'error', kept });
    } catch (e) {
      globalThis.reportError?.(e);
    }
  };
  if (Finishes) Finishes.push(ok => ok && shows() && send());
  else send();
}
/** Resource instances, including list members; list aggregates have no entry. */
export const Resources = [];
const CALL_ID = Symbol.for('exact.call-id');
const plainRead = req => typeof req?.url === 'string' && !req.stream && !req.socket && req.listen == null && !req.longPoll &&
  req.storage === undefined && !req.canvas && (!req.http || req.http === 'ordered' || req.http === 'ordered held');
/** A source change during an ordinary request waits for its reply. Several changes
 * while it is in flight owe one more ask (LLP 1016.002 D4). */
export function sourceChanged(r, topic) {
  const t = r.ticket;
  if (!t || t.stream || t.req?.stream) {
    if (r.landing) r.landing.refresh = true;
    return R(r, true);
  }
  if (!t.again?.refresh) say(`changed ${topic}: ticket ${t.id} (${r.name}) lands first, then it is asked again`);
  t.again = { ...t.again, refresh: true };
}

let ResourceIndex = 0, MutationIndex = 0;
export let Ticket = 0;
export const ticket = () => Ticket,
  nextTicket = () => ++Ticket;
/** What its resource reads (a watched topic, ts-data.js `changed`, LLP 1016.002 D4; the store, `lateReaders`) changed
 * while ticket `t` was in flight (`t.again`): its reply landed or failed, so the resource is asked again. */
const again = t => {
    const r = t.r, why = t.again;
    if (why?.context) {
      // The parser can change this instance's props, close its gate or retire it.
      // Hold its value until the reply's commit has applied those changes.
      const landing = r.landing = { out: Out, refresh: !!why.refresh, cause: why.cause ?? t.cause };
      const follow = () => {
        if (r.landing !== landing) return;
        r.landing = null;
        if (r.gone) return;
        say(`${r.name}: asked again, a with value changed while ticket ${t.id} was in flight`);
        const refresh = landing.refresh;
        const followCause = refresh ? Origin.unowned(landing.cause) : Origin.ownedBy(landing.cause, t.cause.owner);
        Origin.as(followCause, () => recommit(() => {
          if (refresh) R(r);
          else {
            r.failed = r.code = r.reason = r.error = r.overrun = undefined;
            r.revise();
          }
        }, `follow-up ${r.name}`, r));
      };
      (Out.followUps ??= []).push(Object.assign(() => { if (!deferForReplacement(follow)) follow(); }, {
        refused: () => { if (r.landing === landing) r.landing = null; },
      }));
    } else if (why?.refresh) {
      t.again = undefined;
      say(`${r.name}: asked again, what it reads changed while ticket ${t.id} was in flight`);
      R(r, true);
    }
  },
  openEnded = t => !!(t.stream || t.req?.stream || t.req?.longPoll || t.call?.held > 0),
  callOf = t => t?.madeBy ?? t?.call ?? null,
  hasMatchingRead = (r, match) => {
    const c = callOf(r.ticket);
    if (r.storeReads === true || (r.store && r.storeReads == null) || (c?.seen?.read && !c?.reads)) return match(null);
    for (const set of [r.storeReads, c?.reads]) if (set instanceof Set) for (const n of set) if (match(n)) return true;
    return false;
  },
  noteReads = (r, read, names) => {
    r.storeRev = Store.rev;
    if (read) r.store = true;
    if (r.storeReads === true) return;
    if (names) {
      if (!(r.storeReads instanceof Set)) r.storeReads = new Set();
      for (const n of names) r.storeReads.add(n);
    } else if (read) r.storeReads = true;
    else r.storeReads ??= new Set();
  },
  readsWritten = (r, names) => {
    const own = callOf(r.ticket),
      same = n => {
        const w = names.get(n);
        if (!w) return false;
        return r.ticket ? w === own : r.lastCall === w && (Store.changedAt.get(n) ?? 0) <= r.storeRev;
      },
      other = n => names.has(n) && !same(n);
    return hasMatchingRead(r, n => (n === null ? [...names.keys()].some(other) : other(n)));
  },
  storeStale = (r, changed) => {
    const since = r.storeRev, moved = n => changed.has(n) && (Store.changedAt.get(n) ?? 0) > since;
    return Store.rev > since && changed.size > 0 && hasMatchingRead(r, n => (n === null ? [...changed].some(moved) : moved(n)));
  },
  // A store write outside a commit asks only readers of the written secrets (one whose answer has read a written name
  // so far, landed or not), a failed one too, as the runner's commit after a module turn does (LLP 1146 D2): one in
  // flight once its reply lands, marked before that commit's checkpoint so a refusal keeps the mark, and one whose
  // request may never land (a stream, a long poll, a held fetch) now. A reader in flight is kept under `wrote` too,
  // the cause of the app's own write (null for one with no cause, as another tab's), since its next ask reads what was
  // written (the runner's `note_kept`).
  lateReaders = (names, wrote = null) => {
    for (const r of Resources) {
      if (!readsWritten(r, names)) continue;
      const t = r.ticket;
      if (t && !openEnded(t)) {
        t.again = { ...t.again, refresh: true };
        if (wrote) {
          t.cause = Origin.ownedBy(Origin.join(t.cause, wrote), t.cause?.owner ?? 0);
          if (Origin.has(t.cause, 'tool') || t.cause.backgroundAction) r.askCause = Origin.unowned(t.cause);
          if (t.again.cause) t.again.cause = Origin.join(t.again.cause, wrote);
        }
      }
      if (r.landing) {
        r.landing.refresh = true;
        if (wrote) r.landing.cause = Origin.join(r.landing.cause, wrote);
      }
    }
  },
  flushLate = (names, cause, what) => {
    lateReaders(names, cause?.none ? null : cause);
    const run = () => recommit(() => { for (const r of Resources) if (readsWritten(r, names) && (!r.ticket || openEnded(r.ticket))) R(r); }, what);
    cause ? Origin.as(cause, run) : Origin.asNone(run);
  };
let lateStoreCause = null, lateStoreNames = null;
const notifyStoreWrite = (k, wrote, writer) => {
  const cause = !wrote && Origin.current?.none ? Origin.current : Origin.noInput(Origin.join(Origin.dataCause(), wrote));
  const owed = lateStoreCause;
  lateStoreCause = Origin.join(owed, cause);
  lateStoreNames ??= new Map();
  lateStoreNames.set(k, lateStoreNames.has(k) && lateStoreNames.get(k) !== writer ? null : writer);
  if (owed) return;
  queueMicrotask(() => {
    const cause = lateStoreCause, names = lateStoreNames;
    lateStoreCause = lateStoreNames = null;
    Store.persist();
    flushLate(names, cause, 'a store write outside a commit');
  });
};
const notifyPeerStore = k => flushLate(new Map([[k, null]]), null, "another tab's store write");
function sameBytes(a, b) {
  if (a === b) return true;
  if (!a || !b || a.byteLength !== b.byteLength) return false;
  const bytes = value => value instanceof Uint8Array ? value : new Uint8Array(value);
  const right = bytes(b);
  return bytes(a).every((byte, i) => byte === right[i]);
}
const sameReq = (a, b) =>
  a &&
  b &&
  !a.canvas &&
  !b.canvas &&
  !a.surface &&
  !b.surface &&
  a.scope === b.scope &&
  a.storage === b.storage &&
  a.method === b.method &&
  a.url === b.url &&
  a.body === b.body &&
  (!(plainRead(a) && plainRead(b)) || sameBytes(a.raw, b.raw)) &&
  JSON.stringify(a.headers) === JSON.stringify(b.headers) &&
  a.http === b.http &&
  a.timeoutMs === b.timeoutMs &&
  a.idleTimeoutMs === b.idleTimeoutMs &&
  !!a.keepalive === !!b.keepalive &&
  a.cache === b.cache &&
  JSON.stringify(a.longPoll) === JSON.stringify(b.longPoll);
function renderInputs(inputs, owner) {
  const seen = new Set([owner]), nodes = [...inputs];
  let pending = false, fact = false, unresolved = false;
  while (nodes.length) {
    const node = nodes.pop();
    if (seen.has(node) || node.gone) continue;
    seen.add(node);
    const r = node.resource, t = r?.ticket;
    unresolved ||= !!(r?.failed || t?.refused || t?.call?.refused);
    pending ||= !!(t || r?.stale);
    fact ||= !!(r?.fact || t?.fact || t?.call?.fact);
    if (node.initializer) {
      fact ||= node.initializer.fact;
      for (const input of node.initializer.inputs) nodes.push(input);
    }
    for (const input of node.src) nodes.push(input);
  }
  return { pending, fact, unresolved };
}
// A request with effects can use only settled inputs during a render.
export function renderHttp(owner, ownFact) {
  if (ownFact) return 'device facts';
  const node = owner?.node, inputs = [...(node?.src ?? [])];
  for (let scope = node?.up; scope; scope = scope.up) {
    if (scope.renderInputs) inputs.push(...scope.renderInputs);
  }
  const { pending, fact, unresolved } = renderInputs(inputs, node);
  return unresolved ? 'unresolved inputs' : pending ? false : fact ? 'device facts' : true;
}

function slot(n, t, name) {
  n.t = t;
  n.name = name;
  const get = () => read(n);
  get.n = n;
  return get;
}

function check(v, t) {
  if (t && !conforms(v, t)) throw new Error(`a slot's initial value does not conform to its type: ${v}`);
}

export function sig(v, t, name) {
  check(v, t);
  return slot(node(null, v), t, name);
}

function initialValue(init) {
  const [value, inputs] = sampleInitializer(init);
  const { pending, fact, unresolved } = renderInputs(inputs);
  // The slot keeps the fact it read even if its source later answers with
  // a device-independent value. Unsettled inputs still need to resolve.
  return [value, pending || unresolved ? { fact, inputs } : fact ? { fact, inputs: [] } : undefined];
}

export function state(init, t, name) {
  if (!globalThis.__exactRender) return sig(init(), t, name);
  const [value, initializer] = initialValue(init);
  const get = sig(value, t, name);
  if (initializer) get.n.initializer = initializer;
  return get;
}

// A child's state used outside every region starts after its inputs exist
// (LLP 1017 P4c), during the boot commit.
const Late = [];
export function late(init, t, name) {
  const n = node(null, undefined);
  Late.push([n, init]);
  return slot(n, t, name);
}

export function startLate() {
  for (const [n, init] of Late) {
    const initialized = globalThis.__exactRender ? initialValue(init) : null;
    const value = initialized ? initialized[0] : init();
    check(value, n.t);
    if (initialized) n.initializer = initialized[1];
    write(n, value);
  }
}

const send = (t, land) => {
  if (globalThis.__exactRender && !globalThis.__exactProduction && t.r && /^https?:/.test(t.req?.url)) (t.r.renderUrls ??= new Set()).add(t.req.url);
  return sendRequest(t, land, Out, data, inflight, say);
};

function ask(source, args, name, mutation, forced, owner = mutation, send) {
  checkArguments(name, args);
  if (mutation) {
    mutation.requests++;
    if (!globalThis.__exactProduction) {
      const sent = (Mutations.sent ??= Object.create(null));
      sent[source] = { times: (sent[source]?.times ?? 0) + 1, last: args.slice() };
    }
  }
  if (['startActivity', 'updateActivity', 'endActivity'].includes(source))
    throw new Refusal(`${source} is not linked into this artifact`);
  if (!globalThis.__exactProduction) {
    const answered = takeSourceAnswer(source, name);
    if (answered !== null) return { v: answered.value, sourceFault: true };
    if (!data.reserved?.[source]) {
      const fault = takeSourceFault(source);
      if (fault !== null) throw Object.assign(new Error(fault), { code: 'error', reason: '', sourceFault: true });
    }
  }
  let a;
  const profileStart = globalThis.__exactProfile ? performance.now() : 0;
  try {
    a = data.reserved?.[source]
      ? (v => (v?.then ? v : { v }))(data.reserved[source](source, args, name, forced, owner))
      : data.answer(source, args, Store, name, !!mutation, forced, owner, send);
  } catch (e) {
    // what a resource's source sent before it threw goes if the commit stands (ts-data.js)
    Out.push(...(data.thrown?.() ?? []));
    throw e;
  }
  if (globalThis.__exactProfile && a && 'v' in a) {
    globalThis.__exactTraceHooks?.span(`resource:${name}`, profileStart, performance.now(), {
      track: 'Resources',
      color: 'tertiary',
      properties: { name, source, sync: true },
    });
  }
  // A ticket hears its answer only once its commit stands (request-send.js `send`); the rejection of one a refused
  // commit let go is no page error.
  a?.promise?.then(undefined, () => {});
  // (a reaped build's lazy chunk fails here: the page loads again, generation-reload.js)
  return a && a.then
    ? (a.then(undefined, e => globalThis.exact?.generationGone?.(e)), { promise: a, call: a.call, madeBy: a.call })
    : a;
}
/** An answer in flight whose commit is refused is kept until the turn ends: its source has run, and a TypeScript
 * source has sent what it fetches (ts-fetch.js `fetchOf`). The resource, or an element of the same list, that asks at
 * the same arguments in that turn hears it (`heard`) in place of calling the source again, as the boot does after a
 * refused adoption (mount.js). A refresh calls the source, and so does an ask in a later turn: by then the answer has
 * run on with its ticket let go (ts-fetch.js `letGo`). A stream, an upload and an answer that sent on a socket, which
 * the refusal took back, are not kept. A TypeScript answer's own effect (`flight`, ts-data.js) sends nothing: it tells
 * the call whether the commit that asked it stood, and is told again by the commit that hears the answer.
 *
 * A refused commit puts the store back too (rt.js `Store.restore`), and the commit that follows may write it before it
 * asks. So an answer is heard only while each store name its source read holds the value it held as the source
 * answered, and never if the source wrote or forgot any name; the names are its call's (`seen`: the module's store,
 * admission.js; a declared fetch's header, fetches.js). One that used the store and kept no names is not kept.
 * `writes`: the store's writes so far when the source was called. */
function unheard(r, a, ans, writes) {
  if (!ans.promise || ans.stream || ans.upload || ans.effects?.some(effect => !effect.flight)) return;
  const seen = ans.call?.seen;
  if (Store.writes.length > writes || (!seen?.names && (ans.store || seen?.read))) return;
  const of = r.family ?? r, kept = [a, ans, [...(seen?.names ?? [])].map(k => [k, Store.get(k)])];
  const refused = () => {
    (of.unheard ??= []).push(kept);
    queueMicrotask(() => (of.unheard = of.unheard.filter(k => k !== kept)));
  };
  stood(Object.assign(() => {}, { refused }));
}
function heard(r, a) {
  const of = r.family ?? r,
    k = of.unheard?.findIndex(([b, , held]) => equal(a, b) && held.every(([k, v]) => Store.get(k) === v)) ?? -1;
  return k < 0 ? null : of.unheard.splice(k, 1)[0][1];
}
/** The reply to ticket `t` while its target `held()` it: a commit in which `f` takes the source's answer (a TypeScript
 * promise's value, or the parse of the outcome). Any refusal spends the reply: the ticket goes in a commit of its own,
 * as the runner's `release_failed` (admission.rs), so a derive's refusal cannot leave it pending forever. */
function reply(t, name, source, held, f, next, gone) {
  t.held = held;
  // what the answer's module calls read (ts-data.js `__exact_module`); not `call.held`, held.js's count of its held
  // fetches
  if (t.call) t.call.wanted = held;
  const land = o => Origin.as(t.cause, () => {
    if (globalThis.__exactProfile) {
      const end = performance.now();
      const elapsed = Number.isFinite(t.elapsed) ? t.elapsed : 0;
      globalThis.__exactTraceHooks?.span(`resource:${name}`, Math.max(0, end - elapsed), end, {
        track: 'Resources',
        color: o?.error !== undefined ? 'error' : 'tertiary',
        properties: { name, source, ticket: t.id, ...(o?.more ? { stream: true } : {}) },
      });
    }
    const outcome = {};
    if (
      commit(
        () => {
          if (!held()) return say(`dropped reply for ${name}: ticket ${t.id} is no longer held`);
          let p;
          try {
            if (o.error !== undefined) throw new Failed(o.error, o.code, o.reason);
            p = o.v !== undefined ? { v: o.v } : data.parse(source, t.args, o, Store, t.req);
          } catch (e) {
            throw e instanceof Failed ? e : new Failed(String(e?.message ?? e), failureCode(e), failureReason(e));
          }
          // a socket frame's replies from its mapper (a Rust parse's, a TypeScript stream's), sent once this commit
          // stands (LLP 1016.000 D7)
          Out.push(...(p.effects ?? []));
          f(p, o);
          Out.push(...(o.effects ?? []));
        },
        `${o.more ? 'message' : 'reply'} ${name}; wall ${t.elapsed} ms`,
        undefined,
        false,
        outcome,
      ) !== false ||
      !held()
    )
      return;
    // why, on the line a test failure quotes (sb4 farm wave 6, E3: a mutation's refused reply named nowhere); a
    // development page's console too (LLP 1142 D4)
    const err = outcome.error, msg = err?.message ?? String(err);
    const failed = `request ${t.id} (${name}) failed and is no longer pending: ${next}: ${msg}`;
    if (!globalThis.__exactProduction && DEVELOPMENT_STORE && !outcome.alerted) alert(failed);
    else say(failed);
    gone(msg, err?.code, err?.reason, o.ask?.args);
    recommit(() => {
      if (t.r) again(t);
    }, 'a failed request');
  });
  return o => {
    if (!deferForReplacement(() => land(o))) return land(o);
  };
}
// runner lines.rs
/** The journal's word when an answer lands on what stood in for it while the launch asked it again (LLP 1102 §3.17),
 * in the runner's words (`revalidated`): a build-time answer either way, a page's answer only when the fresh one
 * contradicts it, a placeholder never. The runner says so of a page's answer asked again at `data_ready`; the JS target
 * of every one asked again. */
function revalidated(name, same, stand) {
  if (stand === 'build') say(`${name} answered: ${same ? 'equal to its build-time answer' : 'replaces its build-time answer'}`);
  else if (!same) say(`${name} answered differently from the page's answer: the first frame showed the rendered page's value until its source answered`);
}
/** A resource: its value, the arguments it settled with, one ticket in flight. A bake's answer is a first frame:
 * `baked` asks at launch, as a native runner at `data_ready` (LLP 1048.003 D6; feed F24); a document's `kept` was asked
 * for its page, and is asked again when the page lists it as `open`, or when it read the store and the device's store
 * holds the app's own entries; one that read the store is a store reader's (LLP 1048.000 D6). `carried`: settled, not
 * a bake to ask again — a dev reload's (checkpoint.js), an `else` row's (emit.rs); `kept`: the page's answer it
 * starts from, a list element's as each.js finds it. */
export function res(
  name,
  source,
  args,
  initial,
  initialArgs,
  type,
  ph,
  carried = false,
  kept = keptAnswer(name, source, type),
) {
  const fault = kept?.[5],
    ver = sig(0),
    pend = sig(false),
    fail = sig(fault?.fail ?? null),
    // `current(x)` (LLP 1161.001), its own signal: an answer equal to the placeholder changes no value
    cur = sig(false);
  if (kept) [initialArgs, initial] = kept;
  // `marks`: the uploads it asked, `context`: how many of its last arguments are its `with` context (uploads.js)
  const r = {
    index: ResourceIndex++,
    name,
    source,
    type,
    value: initial,
    settled: initialArgs,
    settledAt: initialArgs !== undefined || kept || carried ? (clock.agent ? clock.now : performance.now()) : null,
    resume: null,
    pending: pend,
    baked: kept
      ? (fault ? kept[2] : !kept[6] && (READER.has(source) || checkpoint().revalidate || kept[2] || (kept[3] && Store.map.size > 0)))
      : !carried && (initialArgs !== undefined || initial !== undefined),
    // What it shows until it takes an answer: the page's (LLP 1048.000 D6), a build-time one whatever arguments the bake
    // names (a store reader's names none), or neither (a placeholder, a carried value); `stale`: asked again at launch,
    // or a build-time answer asked when its source is not ready, and not yet answered, as the runner's `stale`
    stand: kept ? 'page' : !carried && initial !== undefined ? 'build' : null,
    stale: false,
    ticket: null,
    lastCall: null,
    forced: false,
    rev: false,
    store: !!kept?.[3],
    storeReads: null,
    storeRev: Store.rev,
    origin: 0,
    marks: [],
    context: args.context ?? 0,
    ...(!globalThis.__exactProduction && { sourceFaultValue: false, sourceFaultFailure: false }),
    ...(fault && { fault: true, placeholder: fault.placeholder, asleep: fault.asleep, slept: fault.slept }),
    ...(fault?.fail && { failed: fault.fail[0], code: fault.fail[1], error: fault.fail[2], reason: fault.fail[3], overrun: !!fault.fail[4] }),
  };
  pend.n.res = fail.n.res = ver.n.res = r;
  Inspections?.track(r, !kept && !carried, () => pend.n.v);
  let givingUpAlerted = false;
  const flag = (s, v, undo) => {
      if (!eq(s.n.v, v)) {
        undo?.push([s.n, s.n.v]);
        write(s.n, v);
      }
    },
    release = () => {
      r.lastCall = null;
      if (r.ticket) {
        Invocation.letGo(r.ticket);
        say(`forget ticket ${r.ticket.id} (${name})`);
        r.ticket = null;
      }
      flag(pend, false);
    },
    fails = (args, error, code, reason, sourceFault = false) => {
      beforeCommitWrite(bitMask(r.bit));
      r.failed = args;
      r.error = error;
      r.code = code;
      r.reason = reason;
      r.overrun = false;
      if (!globalThis.__exactProduction) r.sourceFaultFailure = !!sourceFault;
      flag(fail, failure());
      release();
      if (!globalThis.__exactProduction && DEVELOPMENT_STORE && !givingUpAlerted) alertResource(r, `resource ${name} failed: ${error}`, args);
      else say(`resource ${name} failed: ${error}`);
      Inspections?.fail(r);
      failedAsk('resource', name, source, code, r.value !== undefined && !r.placeholder, () => r.failed != null);
      return r.value;
    },
    // `fail` holds the message too: a `failure(x)` reader is asked again when only it changes
    failure = () => (r.failed ? [r.failed, r.code ?? 'error', r.error ?? 'it failed', r.reason ?? '', !!r.overrun] : null);
  const hold = () => {
    if (r.value === undefined) {
      // a placeholder until an answer lands: what time-to-interactive waits for (marks.js)
      r.placeholder = true;
      const v = typeof ph === 'function' ? ph() : ph;
      if (v === undefined) throw new Failed(`${name} answers later and has nothing to show; give it an \`else\``);
      r.value = v;
      Inspections?.placeholder(r);
    } else if (r.placeholder && r.stand !== 'build' && typeof ph === 'function') {
      const v = ph();
      if (v !== undefined) r.value = v;
    }
  };
  // `id`: the call arguments, `with` aside (`current`, LLP 1161.001); `asleep`: a closed `when`, the value kept (but a
  // build-time one never shown, D4) and no answer, a request let go but an upload's (LLP 1161.002 D2)
  const id = a => a?.slice(0, Math.max(0, a.length - r.context)),
    asleep = () => {
      beforeCommitWrite(bitMask(r.bit));
      // Idle at its first settlement, it adopts nothing compiled and shows its placeholder (LLP 1161.002 D4); a page's
      // answer stays (§7). A build-time answer is `stale` from the first settlement that finds the gate open, so one
      // that is not has never shown. `passed` keeps it for a wake that adopts it (`adopt`).
      if (r.stand === 'build' && !r.stale) {
        r.passed = [r.value, r.settled];
        r.value = r.settled = undefined;
        r.stand = null;
      }
      r.landing = null;
      r.lastCall = null;
      r.deferred = null;
      r.asleep = r.slept = true;
      r.forced = r.rev = r.reconciling = r.launch = false;
      if (!r.ticket?.upload) release();
      if (r.failed) {
        r.failed = null;
        r.error = r.code = r.reason = r.overrun = undefined;
        if (!globalThis.__exactProduction) r.sourceFaultFailure = false;
      }
      flag(fail, failure());
      hold();
      return r.value;
    };
  // A wake shows the build-time answer the closed gate passed over, where the runner adopts a compiled value
  const adopt = () => {
    [r.value, r.settled] = r.passed;
    r.stand = 'build';
    r.placeholder = false;
    Inspections?.stoodIn(r);
  };
  // `origin`: when it was asked (overlay.js)
  const take = (v, a, origin, generation, call, sourceFault = false) => {
    if (type && !conforms(v, type, [0], r.checked))
      throw new Failed(
        loneSurrogate(v)
          ? `${name}: result string contains a lone surrogate`
          : `${name}: the answer does not conform to its shape`,
        'shape',
      );
    beforeCommitWrite(bitMask(r.bit));
    r.checked = v;
    r.value = v;
    r.settled = a;
    r.settledAt = clock.agent ? clock.now : performance.now();
    r.origin = origin;
    r.placeholder = false;
    // a fresh answer: current again after idleness (LLP 1161.001)
    r.slept = false;
    if (!globalThis.__exactProduction) {
      r.sourceFaultValue = !!sourceFault;
      r.sourceFaultFailure = false;
    }
    // In a render, keep the call that gave the answer taken: the checkpoint lists the answer in `open` when that call
    // watched a document or was refused storage or visitor credentials (checkpoint.js `answers`)
    if (globalThis.__exactRender) {
      r.renderCall = call;
      if (!globalThis.__exactProduction) for (const url of call?.urls ?? []) (r.renderUrls ??= new Set()).add(url);
    }
    r.stand = null;
    r.stale = false;
    r.passed = undefined;
    Inspections?.take(r, generation);
  };
  const land = t =>
    reply(
      t,
      name,
      source,
      () => r.ticket === t,
      // an upload keeps how it ended (uploads.js)
      ...data.uploads.ends(
        r,
        t,
        (p, o, a = o.ask?.args ?? t.args) => {
          const c = o.ask?.call ?? callOf(t);
          if (c?.seen?.read || p.store) t.read = true;
          t.fact ||= !!p.fact;
          noteReads(r, !!(c?.seen?.read || p.store), c?.reads ?? p.reads);
          if (c?.clockRead || p.clock) r.clock = true;
          if (p.req) {
            // A request its reply asks for is the same answer's, asked by the same origin.
            const req = { ...p.req, forced: t.forced, origin: t.req?.origin };
            if (o.more) {
              const n = {
                id: ++Ticket,
                name,
                owner: r,
                cause: t.cause,
                get invocation() { return this.cause.owner; },
                args: t.args,
                forced: t.forced,
                req,
                r,
                origin: t.origin,
                generation: t.generation,
                fact: t.fact,
                replayUnsafe: t.replayUnsafe,
              };
              r.ticket = n;
              send(n, land(n));
            } else {
              if (req.stream || req.socket || req.longPoll) t.again = { refresh: t.again?.refresh };
              t.req = req;
              t.id = ++Ticket;
              send(t, land(t));
            }
            return;
          }
          // what the first frame showed, said once the answer is taken
          const stood = r.stale && r.stand && [eq(p.v, r.value), r.stand];
          const ask = o.ask;
          take(p.v, a, t.origin, ask ? ask.generation : t.generation, ask?.call ?? t.madeBy);
          r.fact = t.fact || !!c?.fact;
          r.replayUnsafe = t.replayUnsafe || !!c?.replayUnsafe;
          if (stood) revalidated(name, ...stood);
          r.failed = null;
          r.error = r.code = r.reason = r.overrun = undefined;
          if (!o.more) {
            r.lastCall = c;
            r.ticket = null;
          }
          again(t);
          // an upload is pending until its reply
          W(pend, !!(o.more && t.upload));
          W(fail, null);
          W(ver, ver.n.v + 1);
        },
        'it keeps its last value',
        (error, code, reason, a = t.args) => {
          beforeCommitWrite(bitMask(r.bit));
          const threwRead = !!data.threwRead?.(), threwNames = data.threwReads?.(), c = callOf(t);
          noteReads(r, !!(c?.seen?.read || t.read || threwRead), c?.reads ?? (t.read ? null : threwNames));
          if (c?.clockRead || data.threwClock?.()) r.clock = true;
          r.lastCall = c;
          r.replayUnsafe = t.replayUnsafe || !!c?.replayUnsafe;
          r.ticket = null;
          r.failed = a;
          r.error = error;
          r.code = code;
          r.reason = reason;
          r.overrun = false;
          if (!globalThis.__exactProduction) r.sourceFaultFailure = false;
          write(pend.n, false);
          write(fail.n, failure());
          Inspections?.fail(r);
          // One asked again at once, as what it reads changed while it was in flight (`again`), never shows its failure.
          if (!t.again?.refresh && !t.again?.context) failedAsk('resource', name, source, code, r.value !== undefined && !r.placeholder);
        },
      ),
    );
  const m = memo(() => {
    const shown = Ov.shown(
      r,
      (() => {
        ver();
        // Post-boot owned child renders once with its placeholder before asking (`each.js` `own`).
        if (r.stand === 1) return (hold(), r.value);
        // `when` (LLP 1161.002): closed, nothing is asked; waking asks again, forced
        if (args.gate && !args.gate()) return asleep();
        if (r.asleep) {
          r.asleep = false;
          r.forced = true;
        }
        // `asked`: the overlay's arguments while a placeholder stands; a refused commit put `failed` back, and `fail`
        // follows it there too
        const a = (r.asked = args());
        // A refused commit's settle asks nothing, and the next commit reads this again; one waiting for its source is
        // asked as the source becomes ready (`data.ready`).
        if (Restoring && (!r.waiting || Refused?.deferBoot)) unasked(m.n);
        // Hold the landed value during its own reply commit and outside commits
        // (while the tree flushes); a later commit must still evaluate new arguments
        // so refusals roll back immediately.
        if (Restoring || (r.landing && (!Writes || r.landing.out === Out)))
          return (flag(fail, failure()), r.value);
        // `reconciling`: asked after a write ended, a refusal fails it (overlay.js); `mk`: an upload asked at these
        // arguments, not asked again (LLP 1016.000 D10), and none at non-finite ones (settlement.rs `valid_args`)
        // `forced` 2: a device re-ask's
        const forced = r.forced > 0,
          reasking = r.forced > 1,
          waited = r.launch,
          rev = r.rev,
          reconciling = r.reconciling,
          mk = finiteArguments(a) ? data.uploads.at(r, a) : null;
        // `launch`: true while the launch's own ask waits for the source, false once a refresh was asked meanwhile or
        // the gate closed, as a wake is asked as a refresh is (LLP 1161.002 D3)
        r.forced = r.rev = r.reconciling = false;
        if (forced) r.launch = undefined;
        // A failure keeps the value for its arguments, including NaN; `refresh` or new ones ask again (settlement.rs),
        // but not an upload's. `fail` follows.
        if (r.failed && ((forced && !mk?.failed) || !unchangedArguments(a, r.failed))) {
          r.failed = null;
          r.error = r.code = r.reason = r.overrun = undefined;
          if (!globalThis.__exactProduction) r.sourceFaultFailure = false;
        }
        flag(fail, failure());
        if (r.failed) {
          if (r.placeholder) hold();
          return r.value;
        }
        try {
          checkArguments(name, a);
        } catch (e) {
          if (!reconciling) throw e;
          return fails(a, e.message, failureCode(e), failureReason(e));
        }
        // an upload answers as it ended, or goes on
        if (mk) return data.uploads.answer(r, mk, a, { take, fails, release });
        // The reader's own device, while the boot (and its adoption slices) adopts a document: the render's answer, so
        // the document is this projection of it; the device is asked once adoption finishes (mount.js `mount`), as on a resize.
        if (r.baked && READER.has(source) && bootAdopting() && !forced && !rev) {
          ReadAgain.add(r);
          return r.value;
        }
        // an instance has a `path` (each.js `own`)
        const baked = r.baked,
          was = r.stale,
          root = r.path === undefined;
        r.baked = false;
        if (baked) r.stale = true;
        // the first frame's build-time answer, or a store reader's placeholder in place of one (store-reader.js), said
        // once when it starts to stand in for an answer (the runner's `journal_build_time`)
        let quiet = false;
        const stands = () => {
          if (was || quiet || !r.stale) return;
          if (r.stand === 'build') say(`${name} shows its build-time answer until its source answers`);
          else r.unseen?.();
        };
        if (!forced && !rev) {
          // Reuse follows the request in flight; the displayed value may answer older arguments (LLP 1016 D5).
          // `equal`: `-0` is `0`, NaN asks again; a bake is asked once anyway (LLP 1048.003 D6).
          if (!r.ticket && r.settled !== undefined && equal(a, r.settled) && !baked) {
            // before its source is ready, a root resource's arguments are its build-time answer's again
            if (root && r.stand === 'build') flag(pend, false);
            return r.value;
          }
          if (r.ticket && equal(a, r.ticket.args)) {
            if (r.placeholder) hold();
            return r.value;
          }
        }
        // A later commit that asks the resource again supersedes any deferred
        // follow-up while preserving an owed forced refresh policy and cause.
        const pendingRefresh = !!r.landing?.refresh;
        const pendingCause = r.landing?.cause;
        r.landing = null;
        r.lastCall = null;
        let ans;
        Inspections?.begin(r);
        // the launch's own ask is sent as an ordinary one (LLP 1162.000 D1; `Runner::launch` in the runner)
        const refresh = (forced && waited !== true) || pendingRefresh || r.forcedIn === Out;
        if (refresh) r.forcedIn = Out;
        // Device re-asks keep the reader's last/waiting ask cause, owned by no invocation (LLP 1133.023 D7, D7a): a
        // call's ask they let go, however they answer, supersedes the call.
        if (globalThis.__exactRender && !globalThis.__exactProduction) r.renderUrls = new Set();
        const ownCurrent = Origin.current && !Origin.current.none ? Origin.current : null;
        let baseCause;
        if (reasking || !ownCurrent) {
          const prior = [r.askCause, r.deferred?.[0], ownCurrent].filter(Boolean);
          baseCause = prior.length ? Origin.unowned(prior.reduce(Origin.join)) : Origin.none();
        } else {
          baseCause = ownCurrent;
        }
        const cause = Origin.noInput(pendingCause ? Origin.join(pendingCause, baseCause) : baseCause);
        const writes = Store.writes.length;
        try {
          ans = Origin.as(cause, () => (!forced && !rev && heard(r, a)) || ask(source, a, name, false, refresh, r));
          // what its source sent on a socket goes once this commit stands (LLP 1016.000 D7, amended 2026-10-18)
          Out.push(...(ans?.effects ?? []));
        } catch (e) {
          // a failed ask watched what it read, the shown answer's topics kept
          const threwRead = !!data.threwRead?.(), threwNames = data.threwReads?.();
          noteReads(r, threwRead, threwNames);
          if (data.threwClock?.()) r.clock = true;
          for (const t of data.threwWatches?.() ?? []) (r.watches ??= new Set()).add(t);
          if (e instanceof Refusal && !(reconciling && e instanceof Failed)) throw e;
          if (e.refuse && !reconciling && !r.deferred) throw new Failed(`resource ${name}: ${e.message}`);
          if (globalThis.__exactRender || (!globalThis.__exactProduction && e?.sourceFault) || r.placeholder) hold();
          // its newest ask failed: an older one in flight is let go
          r.deferred = null;
          return Origin.as(cause, () => fails(a, String(e?.message ?? e), failureCode(e), failureReason(e), !globalThis.__exactProduction && !!e?.sourceFault));
        }
        // a fresh answer's topics replace the last's (LLP 1016.002 D2), a later turn's joining them
        if (ans) noteReads(r, !!ans.store, ans.reads ?? callOf(ans)?.reads);
        if (ans && ans.clock) r.clock = true;
        r.watches = ans?.watches;
        if (ans && 'v' in ans) {
          // a placeholder answered as it is asked shows in no frame
          if (r.stand) stands();
          const stood = r.stale && r.stand && [eq(ans.v, r.value), r.stand];
          try {
            take(ans.v, a, Ov.tick(), undefined, ans.madeBy, !globalThis.__exactProduction && !!ans.sourceFault);
            r.fact = !!(ans.fact || ans.madeBy?.fact);
            r.replayUnsafe = !!ans.madeBy?.replayUnsafe;
          } catch (e) {
            // outside its shape it fails as a reply does, keeping what it showed (runner `shaped_answer`); with
            // nothing to show, the shape refusal refuses the commit
            try {
              hold();
            } catch {
              throw e;
            }
            return Origin.as(cause, () => fails(a, String(e?.message ?? e), 'shape', undefined, !globalThis.__exactProduction && !!ans.sourceFault));
          }
          r.askCause = Origin.unowned(cause);
          r.deferred = null;
          if (stood) revalidated(name, ...stood);
          if (r.ticket) {
            Origin.as(cause, () => Invocation.letGo(r.ticket));
            say(`forget ticket ${r.ticket.id} (${name})`);
            r.ticket = null;
          }
          if (!r.ticket) flag(pend, false);
          return r.value;
        }
        // a Rust request, or an upload (LLP 1016.000 D10)
        if (
          ans &&
          !forced &&
          !rev &&
          r.ticket &&
          !r.ticket.refused &&
          !equal(a, r.ticket.args) &&
          ((ans.req && r.ticket.req && sameReq(ans.req, r.ticket.req)) ||
            (ans.upload && ans.upload === r.ticket.upload))
        ) {
          say(`keep request ${r.ticket.id} (${name}): the same request for newer arguments`);
          const t = r.ticket;
          t.cause = Origin.ownedBy(Origin.join(t.cause, cause), t.cause.owner);
          if (t.cause.call || t.cause.backgroundAction) r.askCause = Origin.unowned(t.cause);
          if (r.context && t.waiting !== undefined && !t.refused && !t.upload && !t.stream && plainRead(t.req) && plainRead(ans.req)) {
            t.again = {
              refresh: t.again?.refresh,
              context: t.again?.context || !equal(a.slice(-r.context), t.args.slice(-r.context)),
              cause: Origin.join(t.again?.cause ?? t.cause, cause),
            };
          }
          r.ticket.args = a;
          t.fact ||= !!ans.fact;
          if (ans.req && r.ticket.req && CALL_ID in ans.req) r.ticket.req[CALL_ID] = ans.req[CALL_ID];
          r.ticket.generation = r.inspection?.request;
          if (r.placeholder) hold();
          return data.uploads.kept(r, a, ans);
        }
        if (ans && (ans.req || ans.promise || ans.stream)) {
          hold();
          const t = {
            id: ++Ticket,
            name,
            owner: r,
            cause,
            get invocation() { return this.cause.owner; },
            args: a,
            forced: refresh,
            // The origin of the commit that asked it (LLP 1133.036 D6), which the host sends it as.
            req: ans.req && { ...ans.req, forced: refresh, origin: cause.origin },
            promise: ans.promise,
            call: ans.call,
            madeBy: ans.madeBy,
            stream: ans.stream,
            upload: ans.upload,
            r,
            origin: Ov.tick(),
            generation: r.inspection?.request,
            fact: !!ans.fact,
          };
          if (t.call) t.call.ticket = t;
          r.askCause = Origin.unowned(cause);
          r.deferred = null;
          stands();
          if (r.ticket) {
            Origin.as(cause, () => Invocation.letGo(r.ticket));
            say(`forget ticket ${r.ticket.id} (${name})`);
          }
          r.ticket = t;
          flag(pend, true);
          send(t, land(t));
          unheard(r, a, ans, writes);
          return r.value;
        }
        // Not ready (Rust loads after first paint): the bake's answer stands, not pending, asked at `ready` as at
        // data_ready (review B3); another compiled value stands, stale, forced then (LLP 1027 D4). That ask's refusal
        // fails it, not the commit; a commit refused otherwise is followed by one failing it.
        // While the source is not ready the runner adopts a compiled value in any settlement, but for an instance
        // after the boot. So a wake shows the build-time answer a closed gate passed over: in the boot, with the
        // journal's line, which the runner says of its boot alone, and after it for a root resource only, which is
        // pending only at other arguments however often it is asked before its source is ready.
        if (r.passed && r.stand === null && (root || booting())) {
          adopt();
          quiet = !booting();
        }
        const shown = (baked || (root && r.stand === 'build')) && eq(a, r.settled);
        r.launch = !forced && waited !== false;
        if (!shown) {
          try { hold(); }
          catch (e) { if (booting() && data.deferBoot && e instanceof Failed) e.deferBoot = true; throw e; }
        }
        // a source rule's row whose ask its render left outstanding stays pending, as rendered (`seed_page_row`)
        flag(pend, !shown || (baked && !!r.fault));
        // a build-time answer stands in for any arguments until the source answers, as the runner's `stale`
        if (r.stand === 'build') r.stale = true;
        stands();
        // Keep the waiting ask's cause for `data.ready` (runner `note_deferred`, provenance.rs).
        r.deferred = r.deferred && equal(a, r.deferred[1]) ? [Origin.join(cause, r.deferred[0]), a] : [cause, a];
        if (!r.waiting) {
          r.waiting = true;
          data.ready(() => {
            r.waiting = false;
            if (globalThis.__exactRender) notifySettle();
            if (!r.deferred) return;
            const readyCause = r.deferred?.[0] ?? r.askCause ?? Origin.person();
            r.forced = r.reconciling = true;
            r.baked ||= shown;
            Origin.as(readyCause, () => recommit(() => {
              r.ov = null;
              W(ver, ver.n.v + 1);
              W(pend, false);
            }, `data ready ${name}`));
          });
        }
        return r.value;
      })(),
      // idle before any answer, it has read no arguments: none, as the runner's placeholder state
      r.settled ?? r.asked ?? [],
      r.origin,
    );
    flag(
      cur,
      !r.placeholder &&
        !r.slept &&
        r.settled !== undefined &&
        r.asked !== undefined &&
        equal(id(r.settled), id(r.asked)),
    );
    return shown;
  }, type);
  Object.assign(r, {
    save: () => [
      r.value,
      r.settled,
      r.ticket,
      r.ticket?.args,
      r.store,
      r.failed,
      r.baked,
      r.error,
      r.ticket?.again,
      r.code,
      r.origin,
      r.forced,
      r.reconciling,
      r.rev,
      r.reason,
      r.inspection && { ...r.inspection },
      r.ticket?.generation,
      r.marks,
      r.placeholder,
      pend.n.v,
      r.asleep,
      r.slept,
      r.watches,
      r.launch,
      r.askCause,
      r.renderCall,
      r.stand,
      r.stale,
      r.asked,
      r.landing,
      r.deferred,
      r.ticket?.cause,
      r.ticket?.madeBy,
      r.ticket?.req?.[CALL_ID],
      r.storeReads instanceof Set ? new Set(r.storeReads) : r.storeReads,
      r.storeRev,
      r.lastCall,
      r.fact,
      r.ticket?.fact,
      r.ticket?.replayUnsafe,
      r.overrun,
      r.settledAt,
      ...(!globalThis.__exactProduction ? [r.sourceFaultValue, r.sourceFaultFailure] : []),
    ],
    restore: x => {
      [r.value, r.settled, r.ticket] = x;
      if (r.ticket) {
        r.ticket.args = x[3];
        r.ticket.again = x[8];
        r.ticket.generation = x[16];
        if (x[31]) r.ticket.cause = x[31];
        r.ticket.madeBy = x[32];
        r.ticket.fact = x[38];
        r.ticket.replayUnsafe = x[39];
        if (r.ticket.req && x[33] !== undefined) r.ticket.req[CALL_ID] = x[33];
        else if (r.ticket.req) delete r.ticket.req[CALL_ID];
      }
      r.store = x[4];
      r.storeReads = x[34];
      r.storeRev = x[35];
      r.lastCall = x[36];
      r.fact = x[37];
      r.failed = x[5];
      r.baked = x[6];
      r.error = x[7];
      r.code = x[9];
      r.origin = x[10];
      r.forced = x[11];
      r.reconciling = x[12];
      r.rev = x[13];
      r.reason = x[14];
      r.inspection = x[15];
      r.marks = x[17];
      r.placeholder = x[18];
      r.asleep = x[20];
      r.slept = x[21];
      r.watches = x[22];
      r.launch = x[23];
      r.askCause = x[24];
      r.renderCall = x[25];
      r.stand = x[26];
      r.stale = x[27];
      r.asked = x[28];
      r.landing = x[29];
      r.deferred = x[30];
      r.overrun = x[40];
      r.settledAt = x[41];
      if (!globalThis.__exactProduction) {
        r.sourceFaultValue = x[42];
        r.sourceFaultFailure = x[43];
      }
      write(pend.n, x[19]);
      // and what it shows is read again, from what was put back
      write(ver.n, ver.n.v + 1);
    },
    force: (undo, reasking) => {
      r.forced = reasking ? 2 : true;
      r.launch = false;
      flag(ver, ver.n.v + 1, undo);
    },
    touch: undo => flag(ver, ver.n.v + 1, undo), // its writes changed: what it shows is laid over again
    reconcile: undo => {
      r.forced = r.reconciling = true;
      r.launch = false;
      flag(ver, ver.n.v + 1, undo);
    },
    revise: undo => {
      r.rev = true;
      flag(ver, ver.n.v + 1, undo);
    },
    // owed by a refused commit (`commit`)
    giveUp: (why, alerted = CommitAlerted) => {
      r.baked = r.forced = r.reconciling = r.launch = false;
      if (!globalThis.__exactProduction && DEVELOPMENT_STORE && alerted) {
        givingUpAlerted = true;
        try { fails(r.asked ?? [], why, 'error'); }
        finally { givingUpAlerted = false; }
      } else fails(r.asked ?? [], why, 'error');
    },
  });
  // its region ended: an open stream closes (`Open`)
  onEnd(() => {
    r.gone = true;
    r.landing = null;
  });
  if (STORE_WRITES) {
    Store.onWrite = notifyStoreWrite;
    Store.onPeer = notifyPeerStore;
    Store.isStale = storeStale;
  }
  Resources.push(r);
  m.p = () => (m(), pend());
  m.c = () => (m(), cur());
  m.f = () => (m(), fail() != null);
  // `failure(x)`: `none`, or the `Failure` record `[code, message, reason]`
  m.e = () => {
    m();
    const f = fail();
    return f ? [f[4] ? f[1] : f[3] || f[1], f[2], f[3]] : null;
  };
  m.n.resource = r;
  r.node = m.n;
  m.r = r;
  return m;
}
/** A mutation (LLP 1016): its slot, resources, and newest-winning ticket — or (`mode` 1), a `queue` (LLP 1092), one
 * ticket and the sends waiting their turn (`wait`, schedule.js), each asked at its `next`; or (`mode` 2), `parallel`
 * (LLP 1161.000), a ticket per send in flight (`tickets`), numbered in send order (`send`), the slot and failure
 * following the latest to conclude (`concluded`, runner parallel.rs). */
export const Mutations = [];
// The runner's QUEUE_BOUND: a parallel mutation's 65th send in flight refuses its action.
const BOUND = 64;
export function mut(name, slot, refreshes, type, mode, thenReply) {
  useMutations(MutOps);
  const pend = sig(false),
    fail = sig(null);
  const m = {
    index: MutationIndex++,
    name,
    requests: 0,
    ticket: null,
    then: null,
    thenReply: !!thenReply,
    due: Infinity,
    next: Infinity,
    queue: mode === 1,
    parallel: mode === 2,
    tickets: [],
    unsent: [],
    waiting: false,
    sends: 0,
    concluded: 0,
    pend,
    slot: slot.n,
    refreshes: refreshes.map(x => x.r),
  };
  pend.n.mut = fail.n.mut = m;
  // an assignment or a newer send forgets nothing (LLP 1092 D4, LLP 1161.000 D4); `out`: `t` is no longer in flight,
  // whether `m` is still pending
  const keeps = () => !!(m.wait || m.parallel),
    pendingNow = () => !!(m.ticket || m.tickets.length || m.unsent.length || m.wait?.length),
    out = t => {
      m.tickets = m.tickets.filter(x => x !== t);
      return m.tickets.length > 0 || m.unsent.length > 0 || !!m.wait?.length;
    };
  // a send's reply landed or it failed without one: whether its outcome reaches the slot and the failure, as no later
  // send has concluded (D4)
  const concludes = t => {
    if (!m.parallel) return true;
    if (m.concluded > t.send) return false;
    m.concluded = t.send;
    return true;
  };
  // a write began or ended (overlay.js)
  const shown = (re, undo) => {
    for (const r of m.refreshes) r.touch(undo);
    for (const r of re ?? []) r.reconcile(undo);
  };
  Mutations.push(m);
  slot.n.m = m;
  // An answer now lands before the action's own writes, as the runner's do: an assignment in the same action wins.
  const landWrite = (v, undo) => {
    if (!Writes.some(w => w[0] === slot.n)) {
      slot.n.landing = 1;
      try {
        undo.push([slot.n, slot.n.v]);
        write(slot.n, v);
      } finally {
        slot.n.landing = 0;
      }
    }
    if (m.then) Landed.push([m, m.thenReply ? v : undefined]);
  };
  // A reply the source cannot take ends it unsent: its slot as it was, its `then` unarmed (`reply`).
  const land = t =>
    reply(
      t,
      name,
      t.source,
      () => (m.parallel ? m.tickets.includes(t) : m.ticket === t),
      (p, o) => {
        if (p.req) {
          const req = { ...p.req, origin: t.req?.origin };
          if (o.more) {
            const n = { id: ++Ticket, name, owner: m, cause: t.cause, get invocation() { return this.cause.owner; }, source: t.source, args: t.args, req, write: t.write, send: t.send };
            if (m.parallel) m.tickets = [...m.tickets.filter(x => x !== t), n];
            else m.ticket = n;
            send(n, land(n));
          } else {
            t.req = req;
            send(t, land(t));
          }
          return;
        }
        if (type && !conforms(p.v, type, [0], m.checked))
          throw new Failed(`${name}: the answer does not conform to its shape`, 'shape');
        m.checked = p.v;
        if (m.parallel) {
          if (!o.more) W(pend, out(t));
        } else {
          if (!o.more) m.ticket = null;
          W(pend, !!(m.unsent.length || m.wait?.length));
        }
        Ov.land(m, p.v, t.write);
        // a reply concluding after a later send's leaves the slot (LLP 1161.000 D4)
        if (concludes(t)) {
          W(fail, null);
          slot.n.landing = 1;
          W(slot, p.v);
        }
        if (m.then) Landed.push([m, m.thenReply ? p.v : undefined]);
        for (const r of refreshes) R(r.r);
        queueMicrotask(() => {
          slot.n.landing = 0;
        });
      },
      'it ends unsent',
      (error, code, reason) => {
        beforeCommitWrite(bitMask(m.bit));
        if (concludes(t)) {
          write(fail.n, [reason || code || 'error', error, reason || '']);
          failedAsk('mutation', name, t.source, code, false);
        }
        if (m.parallel) write(pend.n, out(t));
        else {
          m.ticket = null;
          write(pend.n, !!(m.unsent.length || m.wait?.length));
        }
        m.ended(t.write);
      },
    );
  const armReady = () => {
    Out.push(() => {
      if (m.waiting || !m.unsent.length || m.gone) return;
      m.waiting = true;
      data.ready(() => {
        m.waiting = false;
        drainUnsent();
      });
    });
  };
  const drainUnsent = () => {
    while (!m.gone && m.unsent.length) {
      const entry = m.unsent[0];
      entry.stillWaiting = false;
      const outcome = {};
      const ok = Origin.as(entry.cause, () =>
        commit(() => {
          if (m.gone || m.unsent[0] !== entry) return;
          m.unsent = m.unsent.slice(1);
          M(m, entry.source, entry.args, entry);
        }, `data ready ${name}`, undefined, false, outcome),
      );
      if (entry.stillWaiting) break;
      if (ok === false) {
        beforeCommitWrite(bitMask(m.bit));
        const e = outcome.error;
        m.unsent = m.unsent.filter(x => x !== entry);
        if (concludes(entry))
          write(fail.n, [e?.reason || failureCode(e), String(e?.message ?? e), e?.reason || '']);
        write(pend.n, pendingNow());
        m.ended(entry.write);
        say(`send ${name} failed: ${e?.message ?? e}; it ends unsent`);
        Origin.as(entry.cause, () => recommit(() => {}, `a failed queued send`));
      }
    }
  };
  Object.assign(m, {
    // A queue's or a parallel mutation's assignment forgets nothing (LLP 1092 D4, LLP 1161.000 D4).
    forget(undo) {
      undo?.push([fail.n, fail.n.v]);
      write(fail.n, null);
      if (!keeps() && (m.ticket || m.unsent.length)) {
        if (m.ticket) {
          Invocation.letGo(m.ticket, true);
          say(`forget ticket ${m.ticket.id} (${name})`);
          m.ticket = null;
        }
        m.unsent = [];
        undo?.push([pend.n, pend.n.v]);
        write(pend.n, false);
      }
      if (!keeps()) shown(Ov.endPending(m), undo);
    },
    // its send in flight ended without landing: whether a write showed (the caller's commit publishes it)
    ended(write) {
      const re = Ov.end(m, write);
      if (re) shown(re);
      return !!re;
    },
    send(source, args, undo, own) {
      const retrying = own && typeof own === 'object' ? own : null;
      // the 65th in flight refuses (LLP 1161.000 D2); `at`, its place in send order
      if (!retrying && m.parallel && m.tickets.length + m.unsent.length >= BOUND)
        throw new Refusal(`QueueFull { mutation: ${JSON.stringify(name)} }`);
      const at = retrying ? retrying.send : m.parallel ? ++m.sends : 0;
      // its write shows from here (a queue's next was accepted as it began to wait)
      if (!own) shown(Ov.accept(m, source, args), undo);
      // A queue's send waits unless the mutation is free; `own` is a `next`'s, whose ask refusing drops it
      // (LLP 1092 D3).
      if (m.wait && !own && Sched.hold(m, source, args, undo)) return;
      const writeId = retrying ? retrying.write : Ov.asked(m);
      undo.push([fail.n, fail.n.v]);
      write(fail.n, null);
      const prevSent = !globalThis.__exactProduction ? Mutations.sent?.[source] : undefined;
      let a;
      try {
        a = ask(source, args, name, m, undefined, m, at);
        if (a && !('v' in a || a.req || a.promise || a.stream))
          throw new Refusal(`${name}: its source is not ready`);
        if (a && 'v' in a && type && !conforms(a.v, type, [0], m.checked))
          throw new Refusal(`${name}: the answer does not conform to its shape`);
      } catch (e) {
        if (e instanceof Refusal || e?.refuse || e?.kind === 'UnknownSource') {
          if (own === true) Sched.own = e;
          throw e;
        }
        if (!retrying) m.forget(undo);
        m.ended(writeId);
        undo.push([pend.n, pend.n.v]);
        write(pend.n, pendingNow());
        concludes({ send: at });
        const reason = failureReason(e);
        undo.push([fail.n, fail.n.v]);
        write(fail.n, [reason || failureCode(e), String(e?.message ?? e), reason]);
        say(`send ${name} failed: ${e?.message ?? e}; it ends unsent`);
        failedAsk('mutation', name, source, failureCode(e), false, () => fail.n.v != null);
        return;
      }
      // A send made before its data module has loaded waits for `data.ready`, pending, as the runner's `unsent`
      // does (commit.rs), instead of refusing the whole action.
      if (!a) {
        m.requests--;
        if (!globalThis.__exactProduction && Mutations.sent) {
          if (prevSent) Mutations.sent[source] = prevSent;
          else delete Mutations.sent[source];
        }
        if (retrying) {
          retrying.stillWaiting = true;
          m.unsent = [retrying, ...m.unsent];
        } else {
          const cause = Origin.cause();
          const entry = {
            source,
            args,
            write: writeId,
            send: at,
            cause,
            get invocation() { return this.cause.owner; },
          };
          if (!keeps()) {
            if (m.ticket) {
              Invocation.letGo(m.ticket, true);
              say(`forget ticket ${m.ticket.id} (${name})`);
              m.ticket = null;
            }
            m.unsent = [entry];
          } else {
            m.unsent = [...m.unsent, entry];
          }
        }
        undo.push([pend.n, pend.n.v]);
        write(pend.n, true);
        armReady();
        return;
      }
      Out.push(...(a.effects ?? []));
      if ('v' in a) {
        m.checked = a.v;
        Ov.land(m, a.v, writeId);
        // answered at once, it replaces one still in flight (newest wins): the older reply is not wanted
        if (!retrying) m.forget(undo);
        else if (!keeps() && m.ticket) {
          Invocation.letGo(m.ticket, true);
          say(`forget ticket ${m.ticket.id} (${name})`);
          m.ticket = null;
        }
        if (concludes({ send: at })) landWrite(a.v, undo);
        // update pending (e.g. a queue or parallel send with more still waiting/in flight)
        const still = pendingNow();
        if (pend.n.v !== still) {
          undo.push([pend.n, pend.n.v]);
          write(pend.n, still);
        }
      } else {
        const cause = Origin.cause();
        const t = {
          id: ++Ticket,
          name: m.name,
          owner: m,
          cause,
          get invocation() { return this.cause.owner; },
          source,
          args,
          req: a.req && { ...a.req, origin: cause.origin },
          promise: a.promise,
          call: a.call,
          stream: a.stream,
          write: writeId,
          send: at,
        };
        if (t.call) t.call.ticket = t;
        if (m.parallel) m.tickets = [...m.tickets, t];
        else {
          Invocation.letGo(m.ticket, true);
          m.ticket = t;
          if (!keeps()) m.unsent = [];
        }
        undo.push([pend.n, pend.n.v]);
        write(pend.n, true);
        send(t, land(t));
      }
      // answered at once, it has landed: what it changes is forced (commit.rs `landed_now`)
      if ('v' in a) for (const r of refreshes) R(r.r);
    },
  });
  m.p = () => pend();
  m.f = () => fail() != null;
  m.e = () => fail();
  return m;
}
export function M(m, source, args, own) {
  Sends.push([m, source, args, own]);
}
/** Arm only a live handler. The admission commit owns its reply and cause. */
function armThen(m, reply, seq, at, cause) {
  if (m.gone || !m.then || seq < (m.armedSeq ?? 0)) return;
  m.armedSeq = seq;
  m.due = at;
  m.thenCause = cause;
  if (m.thenReply) m.reply = reply;
}

const isHeld = m => m && (m.running != null || m.arming?.length);

function heldDeadline(m) {
  if (!isHeld(m)) return;
  const at = Math.min(m.due, m.running ?? Infinity);
  return m.arming?.reduce((at, pending) => Math.min(at, pending), at) ?? at;
}

// Installed by `mut()` so plans without mutations omit continuation scheduling (LLP 1047.002 D1).
const MutOps = {
  isHeld,
  heldDeadline,
  mutationHeld: to => Mutations.some(m => heldDeadline(m) <= to),
  refuseHeld() {
    say('refused advance: a mutation awaits a deferred tree update');
    return journal.at(-1);
  },
  timerBeforeHeld(heldAt, wallNow) {
    return (timer, wake) => (heldAt > wallNow && wake < heldAt) || timerExecution(timer, true) < heldAt;
  },
  // Real `mut()` entries only (skip midi/transport pseudo-mutations); an instance's come and go with it (`ownMut`).
  save: () =>
    Mutations.filter(m => m.pend).map(m => [
      m, m.ticket, m.tickets, m.unsent, m.concluded, m.sends, m.due, m.thenCause, m.reply,
    ]),
  restore(held) {
    for (const [m, ...h] of held) [m.ticket, m.tickets, m.unsent, m.concluded, m.sends, m.due, m.thenCause, m.reply] = h;
  },
  holdLanded(landed) {
    if (!landed.length) return;
    landed.at = armedAt();
    for (const entry of landed) {
      const [m] = entry;
      entry[2] = m.landSeq = (m.landSeq ?? 0) + 1;
      // Publication can synchronously dispatch an input before the new reply supersedes the old one.
      (m.arming ??= []).push(landed.at);
    }
  },
  settleLanded(landed, arm, cause) {
    if (!landed.length) return;
    for (const [m, reply, seq] of landed) {
      if (m.arming) {
        const index = m.arming.indexOf(landed.at);
        if (index >= 0) m.arming.splice(index, 1);
        if (!m.arming.length) m.arming = null;
      }
      if (arm) armThen(m, reply, seq, landed.at, cause);
    }
    landed.length = 0;
    Sh?.wakeInputs?.();
    if (!clock.agent) drive();
  },
  fireThen(then, wall, at, run) {
    const reply = then.reply, cause = then.thenCause;
    const due = wall ? at : clock.now;
    const finish = (then.queue || Sh) && ((applied, afterCommands) => {
      then.running = null;
      if (then.queue) {
        // The published tree can receive focus while the next send still waits for the commands.
        const release = () => Sched.continued(then, due);
        if (applied) afterCommands(release); else release();
      }
      Sh?.wakeInputs?.();
      if (!clock.agent) drive();
    });
    then.reply = undefined;
    if (finish) then.running = due;
    if (then.queue) then.finishing = true;
    try {
      return run(() => Origin.as(cause ?? Origin.none(), () => commit(
        then.thenReply ? () => then.then(reply) : then.then,
        `${then.name} then`,
        finish,
      )));
    } catch (e) {
      then.running = null;
      then.finishing = false;
      throw e;
    }
  },
};
/** Whether resource `r` should refresh on resume edge `reason` given its declarative `r.resume` policy. */
export function shouldRefreshOnResume(r, reason, now = clock.agent ? clock.now : performance.now()) {
  const policy = r?.resume;
  if (!policy || policy === 'never' || r.gone || r.asleep) return false;
  if (policy === 'bfcache') return reason === 'bfcache';
  if (typeof policy === 'number') return policy >= 0 && (r.settledAt == null || now - r.settledAt >= policy);
  if (typeof policy === 'object') {
    if (policy.bfcache && reason === 'bfcache') return true;
    const ms = policy.staleAfter;
    if (typeof ms === 'number' && ms >= 0) return r.settledAt == null || now - r.settledAt >= ms;
  }
  return false;
}
/** Refresh every live resource whose resume freshness policy triggers, in one coalesced commit. */
export function refreshOnResume(reason) {
  const now = clock.agent ? clock.now : performance.now();
  const stale = Resources.filter(r => shouldRefreshOnResume(r, reason, now));
  if (!stale.length) return false;
  return recommit(() => {
    for (const r of stale) R(r);
  }, 'resume');
}
