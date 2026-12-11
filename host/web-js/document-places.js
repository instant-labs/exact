// Where a plain-window document app's move leaves the document (LLP 1153 D5 and D5.1 for a page with neither a
// navigation root nor `scroll document`, router.js `mirror`): its visits are drawn one at a time in the one document,
// none retained beneath, so the router's change says whether the document moves, and fragment.js moves it once the
// visit's content has arrived.

/** Whether a plain-window document app's change from the visit `shown` to `top` (router entries, `[id, name, url, tab,
 * params, fragment]`) moves the document: a Back or Forward (`traversal`) to another entry puts back the place that
 * entry had, and any other move to another path starts the document over; a move that changes only the query, as a
 * search's typing does, keeps it. A fragment scrolls by D5's own rule, before this one is asked. */
export const documentScrolls = (shown, top, traversal) =>
  traversal ? shown[0] !== top[0] || shown[2] !== top[2] || shown[5] !== top[5] : pathOf(shown[2]) !== pathOf(top[2]);

const pathOf = url => url.split("?")[0];
