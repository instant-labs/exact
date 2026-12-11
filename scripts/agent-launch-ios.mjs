import { createHash } from 'node:crypto';
import { resolve } from 'node:path';
import { filesystemLock } from './filesystem.mjs';
import { simulatorTempDirectory } from '../host/apple/devices.mjs';

const simulatorLock = (key) => createHash('sha256').update(JSON.stringify(key)).digest('hex') + '/.lock';
const simulatorLockDir = () => resolve(simulatorTempDirectory(), 'exact-ios-drives');
export const simulatorDisplayLockPath = udid => resolve(simulatorLockDir(), simulatorLock(['display', udid]));
/** Runs `fn` holding the simulator lock `key`, trying again every 100 ms while another process holds it: `waiting`
 *  is called at the first refusal, and after `timeout` the error says `busy(seconds)`. */
async function holdSimulator(key, fn, { directory, timeout, busy, waiting = () => {} }) {
  const path = simulatorLock(key), started = Date.now();
  for (let refused = false; ; refused = true) {
    let entered = false;
    try { return await filesystemLock(directory, path, () => { entered = true; return fn(); }); }
    catch (error) {
      if (entered || !error.message.includes('stream is locked by another publisher')) throw error;
      if (Date.now() - started >= timeout) throw new Error(busy(timeout / 1000));
      if (!refused) waiting();
      await new Promise(resolve => setTimeout(resolve, 100));
    }
  }
}

/** One simulator's display, across every drive and checkout: a capture that reads it (`withDisplay`) holds it, and so
 *  does a launch, which brings its app to the front over another drive's. Runs `fn` holding it. */
export async function simulatorDisplay(udid, fn, { directory = simulatorLockDir(), timeout = 60000 } = {}) {
  return holdSimulator(['display', udid], fn, { directory, timeout, busy: (s) => `simulator ${udid}'s display busy: another drive still held it after ${s}s` });
}

/** Runs `fn`, an install or a launch outside a drive (`exact.mjs ios`), holding the lock of each of `bundles` on the
 *  simulator. A drive holds its app's from launch to close (`exclusiveIOS`), and an install over that app, or another
 *  launch of it, ends it under the drive: another checkout of the app (a git worktree) has the same bundle id. */
export async function simulatorApps(udid, bundles, fn, { name = udid, directory = simulatorLockDir(), timeout = 60000 } = {}) {
  const [bundle, ...rest] = bundles;
  if (!bundle) return fn();
  return holdSimulator([udid, bundle], () => simulatorApps(udid, rest, fn, { name, directory, timeout }), {
    directory, timeout,
    waiting: () => console.error(`waiting for the drive of ${bundle} on ${name} to end before installing over it`),
    busy: (s) => `${name} still runs a drive of ${bundle} after ${s}s: install when it ends, or on another simulator (--sim <udid|name>, or EXACT_SIM)`,
  });
}

/** The simulator has one running process per bundle id, across every checkout.
 * Hold an OS lock through launch and close; a crashed driver releases it through
 * the helper's stdin. Permanent lock files avoid unlink/reacquire races. */
export async function exclusiveIOS(udid, bundle, launch, { directory = simulatorLockDir(), timeout = 60000 } = {}) {
  const path = simulatorLock([udid, bundle]);
  const started = Date.now();
  let release, holding;
  for (;;) {
    let acquired;
    const ready = new Promise(resolve => { acquired = resolve; });
    const done = new Promise(resolve => { release = resolve; });
    holding = filesystemLock(directory, path, async () => { acquired(); await done; });
    try { await Promise.race([ready, holding]); break; }
    catch (error) {
      if (!error.message.includes('stream is locked by another publisher')) throw error;
      if (Date.now() - started >= timeout) throw new Error(`iOS drive busy for ${bundle} on ${udid}: another drive still owns this simulator app after ${timeout / 1000}s`);
      await new Promise(resolve => setTimeout(resolve, 100));
    }
  }
  const unlock = async () => { release(); await holding; };
  try {
    const carrier = await launch(), close = carrier.close.bind(carrier);
    let closed;
    carrier.close = () => closed ??= (async () => { try { await close(); } finally { await unlock(); } })();
    return carrier;
  } catch (error) { await unlock(); throw error; }
}
