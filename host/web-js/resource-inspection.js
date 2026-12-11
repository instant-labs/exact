// Development observations (LLP 1142 D9). None of these identifiers decide
// whether a value or a ticket can be reused.
import { equal } from './shape.js';

let memberIds, nextMemberId = 0;
// A member's runtime identity survives reordering; opaque ids expose no request arguments or keys.
export function resourceKey(r) {
  if (!r.member) return r.name;
  memberIds ??= new WeakMap();
  if (!memberIds.has(r)) memberIds.set(r, ++nextMemberId);
  return `${r.name}[${memberIds.get(r)}]`;
}

// Called after a successful commit: a refused settlement spends no diagnostic.
export function retainedAnswer(r, say) {
  if (r.reportedPreviousAnswer || r.gone || r.asleep || r.placeholder || r.settled === undefined || r.asked === undefined || equal(r.settled, r.asked)) return;
  r.reportedPreviousAnswer = true;
  say(`resource ${r.name} shows its answer for previous arguments (LLP 1016 D3)`);
}

export function resourceInspection(enabled, now) {
  let serial = 0;
  const since = enabled ? now() : null;
  return {
    track(r, fallback, pending) {
      if (!enabled) return;
      r.inspection = { request: null, successful: null, displayed: null, fallback, placeholder: false };
      r.observation = resource => {
        const d = r.inspection;
        return { resource, source: r.source, requestGeneration: d.request,
          lastSuccessfulGeneration: d.successful, displayedGeneration: d.displayed,
          pending: pending(),
          displayed: d.fallback ? 'fallback' : d.displayed !== null && d.displayed === d.request ? 'current' : 'retained',
          argumentsEqual: d.fallback || r.settled === undefined || r.asked === undefined ? null : equal(r.settled, r.asked),
          placeholder: d.placeholder, keptSeed: false, keptSeedSupported: false };
      };
      r.resourcesMeasuredFrom = since;
    },
    // `asks`: how often its source was asked, which `perf` reports (LLP 1146 D3); kept off `inspection`, which a refused commit puts back.
    begin(r) { if (r.inspection) { r.inspection.request = ++serial; r.asks = (r.asks ?? 0) + 1; } },
    placeholder(r) { if (r.inspection) r.inspection.placeholder = true; },
    // a build-time answer shown again in its placeholder's place (resources.js)
    stoodIn(r) { if (r.inspection) r.inspection.placeholder = false; },
    take(r, generation = r.inspection?.request) {
      if (r.inspection) Object.assign(r.inspection, { successful: generation, displayed: generation, fallback: false, placeholder: false });
    },
    fail(r) {
      if (!enabled) return;
      const at = now(), f = r.failures ??= { count: 0, first: at, last: at };
      f.count++; f.last = at;
    },
  };
}

export function sameBytes(a, b) {
  if (a === b) return true;
  if (!a || !b || a.byteLength !== b.byteLength) return false;
  const bytes = value => value instanceof Uint8Array ? value : new Uint8Array(value);
  const right = bytes(b);
  return bytes(a).every((byte, i) => byte === right[i]);
}

export function renderInputs(inputs, owner) {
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

/** Whether resource `r` should refresh on resume edge `reason` given its declarative `r.resume` policy. */
export function shouldRefreshPolicy(r, reason, now) {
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
