let $persistDiff = false;
const persistedValues = new Map();
const persistedDefaults = new Map();
function fitsSetting(text) {
  return text.length <= 16384 && new TextEncoder().encode(text).length <= 16384;
}
function persistHydrate(index, initial) {
  const row = PERSIST_SLOTS.find(r => r[0] === index);
  if (!row) return initial;
  persistedDefaults.set(index, initial);
  const [, key, decode, imports] = row;
  const stable = key.startsWith('exact:settings:');
  let value = initial;
  try {
    const storage = /*window{*/row[4] ? globalThis.sessionStorage : /*}else{*//*}window*/globalThis.localStorage;
    function decoded(raw, path, legacy = false) {
      if (raw === null || (stable && !legacy && !fitsSetting(raw))) return undefined;
      try {
        let item = JSON.parse(raw);
        /*legacy{*/for (const field of path) {
          if (item === null || typeof item !== 'object' || !Object.hasOwn(item, field)) return undefined;
          item = item[field];
        }/*}else{*//*}legacy*/
        const result = decode(item);
        if (result === undefined) return undefined;
        /*legacy{*/if (legacy && !fitsSetting(JSON.stringify(result))) return undefined;/*}else{*//*}legacy*/
        return result;
      } catch { return undefined; }
    }
    const current = storage.getItem(key);
    if (current !== null) {
      const choice = decoded(current, []);
      if (choice !== undefined) value = choice;
    } else if (stable) {
      let imported = decoded(storage.getItem(key + ':import'), []);
      /*legacy{*/if (imported === undefined) {
        for (const [source, path] of imports) {
          const candidate = decoded(storage.getItem(source), path, true);
          if (candidate === undefined) continue;
          imported = candidate;
          // A choice made concurrently by another page always owns the primary key.
          try { storage.setItem(key + ':import', JSON.stringify(candidate)); } catch {}
          break;
        }
      }/*}else{*//*}legacy*/
      if (imported !== undefined) value = imported;
    }
  } catch {}
  if (value !== initial) $persistDiff = true;
  persistedValues.set(index, JSON.stringify(value));
  return value;
}
function persistSave() {
  const values = read();
  for (const [index, key/*window{*/, , , perWindow/*}else{*//*}window*/] of PERSIST_SLOTS) {
    try {
      const json = JSON.stringify(values[index]);
      if (json === undefined) continue;
      if (key.startsWith('exact:settings:')) {
        if (!fitsSetting(json) || persistedValues.get(index) === json) continue;
      } else if (json.length > 65536 || persistedValues.get(index) === json) continue;
      /*window{*/(perWindow ? globalThis.sessionStorage : globalThis.localStorage)/*}else{*/globalThis.localStorage/*}window*/.setItem(key, json);
      persistedValues.set(index, json);
    } catch {}
  }
}
if (typeof globalThis.addEventListener === 'function') {
  globalThis.addEventListener('storage', event => {
    if (event.storageArea && event.storageArea !== globalThis.localStorage) return;
    const updates = [];
    for (const row of PERSIST_SLOTS) {
      /*window{*/if (row[4]) continue;/*}else{*//*}window*/
      const [index, key, decode] = row;
      if (event.key !== null && event.key !== key) continue;
      const stable = key.startsWith('exact:settings:');
      const raw = event.key === null ? null : event.newValue;
      let next;
      if (raw === null) {
        if (!persistedDefaults.has(index)) continue;
        next = persistedDefaults.get(index);
      } else {
        if (stable && !fitsSetting(raw)) continue;
        try {
          const decoded = decode(JSON.parse(raw));
          if (decoded === undefined) continue;
          next = decoded;
        } catch { continue; }
      }
      const json = JSON.stringify(next);
      if (json === undefined || persistedValues.get(index) === json) continue;
      updates.push([index, next, json]);
    }
    if (updates.length && typeof turn === 'function') {
      const prior = updates.map(([index]) => [index, persistedValues.get(index)]);
      for (const [index, , json] of updates) persistedValues.set(index, json);
      if (turn(() => { for (const [index, next] of updates) write(index, next); }) === 'CommitRefused') {
        for (const [index, old] of prior) persistedValues.set(index, old);
      }
    }
  });
}
