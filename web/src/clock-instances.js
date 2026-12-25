// A render can replace props and then fail. Keep its closures off the live clock
// until the view commits. Cached subtrees retain their previous registrations.
let clockRows = new Map(), clockDraft = new Map(), clockStaged;
if (!T.length) T.push({at: Infinity});
const rootRows = T.length;
function clockTask(identity, id, name, d, repeat, frame, paint, kv, dv, f) {
  const slot = clockRows.get(id)?.slot ?? {name, d, repeat, frame, paint, epoch: 0, k: null, at: Infinity};
  clockDraft.set(id, {identity, slot, kv, dv, f});
}

function clockStage() {
  const seen = routeSeen, staged = [];
  // Reading a gate must not retain a local that the new view released.
  routeSeen = typeof scopeNew === 'function' ? scopeNew() : new Set();
  try {
    for (const [id, row] of clockDraft) {
      if (!routeLocals.has(row.identity)) continue;
      const k = row.kv(), key = k === null ? null : JSON.stringify(k);
      const d = key !== null && key !== row.slot.k && row.dv ? clockDelay(row.dv()) : null;
      staged.push([id, row, key, d]);
    }
    return staged;
  } finally {
    routeSeen = seen;
  }
}

function clockApply(staged) {
  const n = c.now();
  T.length = rootRows;
  clockRows.clear();
  for (const [id, row, key, d] of staged) {
    const t = row.slot;
    if (!routeLocals.has(row.identity)) {
      clockDraft.delete(id);
      t.epoch++;
      continue;
    }
    clockRows.set(id, row);
    T.push(t);
    t.f = row.f;
    if (d !== null) t.d = d;
    if (key !== t.k) {
      if (t.frame) t.epoch++;
      t.k = key;
      t.at = key === null ? Infinity : n + t.d;
    }
  }
}

// One browser wake covers all due turns. Each commit can retire a later
// callback, change its arguments or arm a different task.
let clockRunning = false;
function clockLimit(task, fired) {
  if (fired < clockFireLimit) return;
  const count = T.filter(t => t.name === task.name).length;
  const owner = task.name ? ` for ${task.name} (${count} mounted instances)` : '';
  throw Error(`The clock reached ${clockFireLimit} fires${owner}. Gate the task with when or stagger its deadlines.`);
}
function clockRun(task, fire) {
  const through = c.now();
  clockRunning = true;
  try {
    for (let fired = 0; task.at <= through && !hidden && r.isConnected; fired++) {
      clockLimit(task, fired);
      fire(task);
      task = T.reduce((a, b) => b.at < a.at ? b : a);
    }
  } finally {
    clockRunning = false;
  }
}
