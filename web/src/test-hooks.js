function $testCall(name, args, run) {
  const hook = globalThis.__exactSourceCall;
  return hook ? hook(name, structuredClone(args), run) : run();
}
// Leaves the page's own caches as they are.
function $testValue(run) {
  const kept = [...deriveCache];
  /*scope.open*/
  try { return run(); }
  catch { return undefined; }
  finally {
    /*scope.close*/
    deriveCache.clear();
    for (const [key, entry] of kept) deriveCache.set(key, entry);
  }
}
{
  const values = {/*values*/};
  const has = name => Object.hasOwn(values, name);
  const persisted = typeof PERSIST_SLOTS === 'undefined' ? [] : PERSIST_SLOTS;
  globalThis.__exactTest = {
    has,
    read: name => has(name) ? structuredClone(values[name]()) : undefined,
    persistKeys: Object.fromEntries(persisted.map(([i, key]) => [hostSlots[i], key])),
    // The rows after the declared resources are individual members of keyed resources.
    pending: () => hostTargets[0].filter((_, i) => resources[i].pending || resources[i].pendingMore).length,
  };
}
