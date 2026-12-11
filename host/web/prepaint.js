// Work owed before the next paint, run once the browser has laid that frame out, whichever task or callback owed it.
// A resize observation, armed while work is owed, is delivered in that step of the frame (HTML's "update the
// rendering": after the animation frame callbacks and layout, before paint), where a layout read costs no style pass of
// its own. A `requestAnimationFrame` asked for inside a frame callback would run a frame late, after a paint.
//
// Work owed inside another resize observer's callback (a list measuring its rows) arms the observation in the middle of
// that step. The browser then delivers, in further rounds of the same step, only observations of elements deeper in the
// tree than the round before (Resize Observer, "gather active observations at depth"); a shallower one is skipped to the
// next frame and reported as "loop completed with undelivered notifications". So the observed element is the leaf of a
// chain deeper than any page's tree, in a closed shadow root no query of the page reaches: it is delivered in the same
// step, wherever the work was owed.
//
// Work owed after this module's own delivery in a frame (a commit its work started, in a microtask) cannot be delivered
// in that step again, at the same depth: it runs as it is owed until the frame has painted, which a message posted from
// the delivery marks (a task, which runs after the frame's rendering).
const Owed = [];
let Observer = null, Leaf = null, Flushing = false, Delivered = false, Painted = null;
/** The message that marks a frame painted: posted from the delivery, received as a task after the frame's rendering. */
const painted = () => {
  if (!Painted) {
    Painted = new MessageChannel();
    Painted.port1.onmessage = () => { Delivered = false; };
  }
  Painted.port2.postMessage(0);
};
/** Deeper than the elements of any page an observer watches. */
const DEPTH = 256;

/** Whether this realm paints frames whose layout step can run owed work. */
export const paints = () => typeof ResizeObserver === 'function' && typeof document === 'object' && !globalThis.__exactRender;

/** The observed leaf: a 1px box at the end of the chain, out of sight and of the page's layout. */
const leaf = () => {
  if (Leaf?.isConnected) return Leaf;
  const host = document.createElement('exact-prepaint');
  host.style.cssText = 'position:fixed;top:0;left:0;width:0;height:0;overflow:hidden;visibility:hidden;pointer-events:none;contain:strict';
  let parent = host.attachShadow({ mode: 'closed' });
  for (let i = 0; i < DEPTH; i++) {
    const box = document.createElement('div');
    parent.append(box);
    parent = box;
  }
  parent.style.cssText = 'width:1px;height:1px';
  // In the body, not after it: a new child of the root restyles the whole document where a sheet matches on the root's
  // children or with `:has()`, as the page's sheets do, and the boot's first read of layout took that restyle.
  (document.body ?? document.documentElement).append(host);
  return Leaf = parent;
};

/** Runs `f` before the next paint, after its layout: at once when called from work this module is running. */
export function beforePaint(f) {
  if (Flushing || Delivered) return f();
  Owed.push(f);
  if (Owed.length > 1) return;
  Observer ??= new ResizeObserver(() => {
    Observer.disconnect();
    Delivered = true;
    painted();
    Flushing = true;
    try { for (const g of Owed.splice(0)) { try { g(); } catch (e) { reportError(e); } } } finally { Flushing = false; }
  });
  Observer.observe(leaf());
}
