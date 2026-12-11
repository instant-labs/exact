// A page the build rendered (LLP 1048.000 D6, 1a), and the head's fields at
// runtime (LLP 1048.003 D1). Loaded after paint, only by a page that carries
// a checkpoint or a runtime that sends a `head` op.
//
// The document remains visible while its runtime loads and adopts it. Idle
// pages download their wasm from first paint (the capture script) and start
// after load or on input; interaction pages start on a handler's intent or
// when a device has kept sign-in state. Real links work immediately.
// Discrete edits and actions replay once, in order, on matching controls. An
// active IME composition keeps the document in place through compositionend.
const AGENT_ADMITTED = true; // false in a release, as the release gate writes it (agent-gate.mjs, LLP 1069.007 D2)

const IDLE_FALLBACK_MS = 200;
// A keydown or keyup as kind 6's or 43's payload, as glue.js's `keyChord` writes it.
const keyChord = e => (e.shiftKey ? "Shift+" : "") + (e.ctrlKey ? "Control+" : "") + (e.altKey ? "Alt+" : "") + (e.metaKey ? "Meta+" : "") + e.key + "\n" + (/^[A-Za-z0-9]*$/.test(e.code ?? "") ? e.code ?? "" : "") + "\n" + !!e.repeat + "\n" + !!(e.isComposing || e.keyCode === 229 || e.key === "Process");

// Twin of navigation.js's inertAncestor: this boot entry must stay import-free.
function inertAncestor(el) {
  for (let node = el; node; node = node.parentElement) {
    if (node.hasAttribute("inert")) return node;
    if (node.localName === "dialog" && node.matches(":modal")) return null;
  }
  return null;
}

// The runtime's first loads after it boots, fetched beside its wasm: each
// would otherwise wait for the one before it, a round trip apiece (0.45 s of
// RealWorld's first press on a slow phone). A checkpoint whose logic answered
// names a data module: its realm's glue and prelude, and the reader of its
// fetches' bodies. On an idle page they start when this evaluates, the wasm
// being in flight from the first paint; on an interaction page, after intent
// and any named checkpoint's answers arrive.
function preloadRuntime(checkpoint) {
  const logic = /"logic":(null|"(?:[^"\\]|\\.)*")/.exec(checkpoint?.textContent ?? "")?.[1];
  const files = ["./input-glue.js"];
  if (!(AGENT_ADMITTED && ["", "1"].includes(new URL(globalThis.performance?.getEntriesByType?.("navigation")[0]?.name ?? location.href).searchParams.get("agent")))) files.push("./timer-glue.js");
  if (logic && logic !== "null") files.push("./module-glue.js", "./http-body.js", "./module-binary.js", "./module-prelude.js");
  let glue;
  for (const file of files) {
    const link = document.createElement("link");
    link.href = new URL(file, import.meta.url).href;
    // module-glue reads the prelude and its byte helpers with `fetch`; the rest are imported.
    if (file !== "./module-prelude.js" && file !== "./module-binary.js") {
      link.rel = "modulepreload";
      if (file === "./module-glue.js") glue = link;
      document.head.append(link);
      continue;
    }
    // The prelude and its helpers follow module-glue, their reader: all of
    // these beside the wasm would take the six connections an HTTP/1.1 origin gets, and a link
    // tapped then would wait for one to close.
    link.rel = "preload"; link.as = "fetch"; link.crossOrigin = "";
    const append = () => document.head.append(link);
    glue.addEventListener("load", append, { once: true });
    glue.addEventListener("error", append, { once: true });
  }
}

function documentBoot(options) {
  const root = options.root;
  let { views, dispatch, within, log = console.warn } = options;
  let holding = true, adopted, adopting = null, releaseAfterComposition = null, restoringFocus = false;
  const held = [], events = [], composing = new Set(), wakeOff = [];
  // A field's ended composition, recorded once its committing `input`s are (Firefox and WebKit send them after
  // compositionend, in its task), with the value they leave, and before any later event, as the runtime delivers it
  // (navigation/controls.js `compositionSession`). Release waits for it.
  const ending = new Map();
  const ended = el => {
    if (!ending.has(el)) return;
    const value = ending.get(el);
    ending.delete(el);
    enqueue(el, "compositionend", value);
  };
  const script = document.querySelector('script[type="application/vnd.exact.checkpoint"]');
  const interaction = script?.dataset.activate === "interaction";
  let start;
  const started = new Promise(resolve => { start = resolve; });
  const answers = started.then(async () => {
    if (!script?.dataset.src) return;
    script.textContent = await fetch(script.dataset.src).then(r => r.ok ? r.text() : "").catch(() => "");
  });
  const hears = (el, kind) => (el?.dataset.exactOn ?? "").split(" ").includes(kind);
  const hearsComposition = el => hears(el, "compositionstart") || hears(el, "compositionend");
  const identity = el => ({ id: Number(el.dataset.view), tag: el.localName,
    name: el.getAttribute("name"), test: el.getAttribute("data-testid"), type: el.getAttribute("type"),
    text: /^(input|textarea)$/.test(el.localName) ? null : el.textContent });
  // The views an event at `target` goes up through. A focus event's leave a moved view by its declaration (LLP 1013.002
  // D1), as the runtime's do once it holds the mover (wasm/input.js `declare`): the renderer writes that declaration
  // parent's view as `data-exact-declared`.
  const chain = (target, declared = false) => {
    const out = [];
    for (let el = target.closest("[data-view]"); el && root.contains(el); ) {
      out.push(el);
      const parent = declared && el.dataset.exactDeclared;
      el = parent ? root.querySelector(`[data-view="${parent}"]`) : el.parentElement?.closest("[data-view]");
    }
    return out;
  };
  const matches = (el, at, sameDispatch = false) => el && el.localName === at.tag && el.getAttribute("name") === at.name
    && el.getAttribute("data-testid") === at.test && el.getAttribute("type") === at.type
    && (sameDispatch || at.text === null || el.textContent === at.text);
  const usable = target => target instanceof Element && root.contains(target)
    && !inertAncestor(target) && !target.closest(":disabled,[disabled='true']");
  const menuOpen = el => { try { return el.matches(":popover-open"); } catch { return false; } };
  const closedMenuButton = el => {
    if (!el || el.localName !== "button" || el !== (el.getRootNode?.().activeElement ?? document.activeElement)
      || !root.contains(el) || el.isContentEditable || el.closest('[role="tablist"], [role="menu"], [data-exact-chooser]')
      || !el.isConnected || el.matches(":disabled")
      || el.closest('[aria-disabled="true"], [aria-disabled="false"]')?.getAttribute("aria-disabled") === "true"
      || inertAncestor(el) || el.checkVisibility?.({ visibilityProperty: true }) === false
      || (el.form && el.getAttribute("type")?.toLowerCase() !== "button")) return null;
    const byId = id => (id ? el.getRootNode().getElementById?.(id) ?? null : null);
    const commanded = "commandForElement" in el ? el.commandForElement : byId(el.getAttribute("commandfor"));
    const raw = commanded ? ("command" in el ? el.command : (el.getAttribute("command") ?? "").toLowerCase()) : "";
    const command = raw.startsWith("--") || /^(show|hide|toggle)-popover$/.test(raw) && commanded instanceof HTMLElement
      || /^(show-modal|close|request-close)$/.test(raw) && commanded instanceof HTMLDialogElement ? raw : "";
    if (command && command !== "show-popover" && command !== "toggle-popover") return null;
    const target = command ? commanded : ("popoverTargetElement" in el ? el.popoverTargetElement : byId(el.getAttribute("popovertarget")));
    const action = "popoverTargetAction" in el ? el.popoverTargetAction : (el.getAttribute("popovertargetaction") ?? "").toLowerCase();
    if (!command && action === "hide") return null;
    let anyOpen = false;
    try { anyOpen = !!root.querySelector?.(':is([role="menu"], [data-exact-chooser]):popover-open'); } catch {}
    return target?.isConnected && root.contains(target) && target.matches('[popover][role="menu"]')
      && !menuOpen(target) && !anyOpen && typeof target.showPopover === "function" ? target : null;
  };
  const pendingMenuKeys = [];
  let menuReplay = null, pendingMenuBubble = null;
  const deliverMenuKey = item => {
    if (menuReplay) menuReplay([item]);
    else pendingMenuKeys.push(item);
  };
  const armMenuArrow = (event, keyEvent) => {
    if ((event.key !== "ArrowDown" && event.key !== "ArrowUp")
      || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey
      || event.repeat || event.isComposing || event.keyCode === 229
      || event.defaultPrevented || event.target?.localName !== "button"
      || !root.contains(event.target)) return;
    if (pendingMenuBubble?.event.eventPhase === 0) {
      removeEventListener("keydown", pendingMenuBubble);
      pendingMenuBubble = null;
    }
    const after = ev => {
      if (ev !== event) {
        if (event.eventPhase === 0) {
          removeEventListener("keydown", after);
          if (pendingMenuBubble === after) pendingMenuBubble = null;
        }
        return;
      }
      removeEventListener("keydown", after);
      if (pendingMenuBubble === after) pendingMenuBubble = null;
      if (ev.defaultPrevented || !closedMenuButton(ev.target)) return;
      ev.preventDefault();
      if (holding) {
        events.push({ at: identity(ev.target), kind: "menuarrow", value: ev.key, scope: keyEvent, domEvent: ev, target: ev.target });
        start();
      } else {
        deliverMenuKey([ev, ev.target, false]);
      }
    };
    after.event = event;
    pendingMenuBubble = after;
    addEventListener("keydown", after);
  };
  const postMenuKey = event => { if (!holding) armMenuArrow(event, null); };
  const enqueue = (el, kind, value = "", scope = null) => {
    const event = { at: identity(el), kind, value, scope };
    const previous = events.at(-1);
    // Consecutive edits carry their latest value; action ordering is preserved.
    if ((kind === "input" || kind === "compositionupdate") && previous?.kind === kind && previous.at.id === event.at.id) events.pop();
    events.push(event); start();
  };
  const record = event => {
    if (!holding) return;
    const committing = event.type === "input" && ending.has(event.target) && /composition/i.test(event.inputType ?? "");
    if (committing) ending.set(event.target, event.target.value);
    else for (const el of [...ending.keys()]) ended(el);
    if (!usable(event.target)) return;
    const els = chain(event.target);
    if (event.type === "click") {
      // Real links navigate before activation, including modified clicks.
      if (event.button > 0 || event.target.closest("a[href]")) return;
      const el = els.find(el => hears(el, "press"));
      if (el) {
        const detail = event.detail ?? 0;
        const device = ["mouse", "pen", "touch"].includes(event.pointerType) ? event.pointerType : "";
        enqueue(el, "press", detail || device ? `0,0,,${detail},${device}` : "");
      }
    } else if (event.type === "input" || event.type === "change") {
      // HTML's two (LLP 1069.001 D4): `input` as the value moves, `change`
      // when it is committed; a checkbox's value is whether it is checked.
      const el = els.find(el => hears(el, event.type));
      if (el) enqueue(el, event.type, el.type === "checkbox" ? String(el.checked) : el.value);
      // A composing field's text, which its end passes if the app ends the composition as it replays, is kept though
      // the field hears no `input`. It is not dispatched.
      if (el !== event.target && composing.has(event.target) && hearsComposition(event.target)) enqueue(event.target, "compositionupdate", event.target.value);
      // A commit, not WebKit's deletion before it, ends the session.
      if (committing && !/^delete/i.test(event.inputType)) ended(event.target);
    } else if (event.type === "focusin" || event.type === "focusout") {
      const kind = event.type === "focusin" ? "focus" : "blur";
      if (hears(event.target, kind)) enqueue(event.target, kind);
      // `Event::focus_payload`'s parts. Its `within` is the runtime's, read for each listener as the event replays,
      // after the handlers before it: the related element is named by its view.
      const related = event.relatedTarget;
      const focus = { target: event.target?.id ?? "", related: related?.id,
        view: related instanceof Element && root.contains(related) ? related.closest("[data-view]")?.dataset.view : undefined };
      const scope = { exactStopped: false, preventDefault() {} };
      for (const el of chain(event.target, true)) if (hears(el, event.type)) enqueue(el, event.type, focus, scope);
    } else if (event.type === "keydown") {
      // One keydown's phases share cancellation; its default replays last.
      const keyEvent = { type: "keydown", exactStopped: false, defaultPrevented: false,
        identities: els.map(identity),
        preventDefault() { this.defaultPrevented = true; } };
      for (const el of [...els].reverse()) if (hears(el, "keycapture")) enqueue(el, "keycapture", keyChord(event), keyEvent);
      for (const el of els) {
        // The chord kind 6 carries, as glue.js's `keyChord` writes it.
        if (hears(el, "key")) enqueue(el, "key", keyChord(event), keyEvent);
      }
      for (const el of els) {
        if (hears(el, "submit") && el.localName !== "textarea" && event.key === "Enter" && !event.isComposing && event.keyCode !== 229) {
          event.preventDefault(); enqueue(el, "submit", "", keyEvent);
        }
      }
      armMenuArrow(event, keyEvent);
    } else if (event.type === "keyup") {
      // A key's release, kind 43, as glue.js's `keyup` sends it.
      for (const el of els) if (hears(el, "keyup")) enqueue(el, "keyup", keyChord(event));
    } else if (event.type === "compositionstart") {
      const el = event.target;
      composing.add(el); start();
      if (hearsComposition(el)) enqueue(el, "compositionstart", el.value);
    } else if (event.type === "compositionend") {
      const el = event.target;
      composing.delete(el);
      if (hearsComposition(el)) ending.set(el, el.value);
      setTimeout(() => {
        if (holding) ended(el);
        if (!composing.size && !ending.size && releaseAfterComposition) page.release(...releaseAfterComposition);
      }, 0);
    }
  };
  const intent = event => {
    if (!holding || !usable(event.target) || event.target.closest("a[href]")) return;
    if (chain(event.target).some(el => ["press", "input", "change", "focus", "blur", "focusin", "focusout", "key", "submit"].some(kind => hears(el, kind)))) start();
  };
  // Take over the inline listeners while the runtime loads. A detached anchor
  // can miss an address change, so refresh it again before a native link action.
  globalThis.exact?.taps?.(true);
  const links = new AbortController();
  const capture = { capture: true, signal: links.signal };
  const refreshLink = link => {
    if (!(link instanceof HTMLAnchorElement)) return;
    const authored = link.dataset.exactHref;
    if (!/^[\0- ]*[#?]/.test(authored)) return;
    if (location.pathname[0] === "/" && location.origin !== "null") {
      const url = new URL(authored, location.href);
      if (link.href !== url.href) link.href = url.href;
    } else if (link.getAttribute("href") !== authored) {
      link.setAttribute("href", authored);
    }
  };
  const linkAction = event => refreshLink(event.composedPath().find(node => node instanceof HTMLAnchorElement));
  for (const kind of ["click", "pointerover", "pointerdown", "auxclick", "contextmenu", "dragstart", "focusin"]) {
    globalThis.addEventListener?.(kind, linkAction, capture);
  }
  let lastAddress;
  const refreshLinks = () => {
    if (!holding) return;
    const address = location.href.split("#", 1)[0];
    if (lastAddress === address) return;
    lastAddress = address;
    document.querySelectorAll("a[data-exact-href]").forEach(refreshLink);
  };
  if (typeof location === "object") {
    globalThis.addEventListener?.("popstate", refreshLinks, capture);
    if (globalThis.navigation?.currentEntry) globalThis.navigation.addEventListener("currententrychange", refreshLinks, capture);
    else if (typeof history === "object") {
      for (const method of ["pushState", "replaceState"]) {
        const owner = Object.hasOwn(history, method) ? history : Object.getPrototypeOf(history);
        const descriptor = Object.getOwnPropertyDescriptor(owner, method);
        if (!descriptor?.writable || typeof descriptor.value !== "function") continue;
        const original = descriptor.value;
        const wrapped = function (...args) {
          const result = original.apply(this, args);
          if (this === history) refreshLinks();
          return result;
        };
        Object.defineProperty(owner, method, { ...descriptor, value: wrapped });
        links.signal.addEventListener("abort", () => {
          const current = Object.getOwnPropertyDescriptor(owner, method);
          if (current?.writable && current.value === wrapped) Object.defineProperty(owner, method, descriptor);
        }, { once: true });
      }
    }
    refreshLinks();
  }
  const kinds = ["click", "input", "change", "focusin", "focusout", "keydown", "keyup", "compositionstart", "compositionend"];
  for (const kind of kinds) root.addEventListener(kind, record, true);
  globalThis.exact ??= {};
  globalThis.exact.menuKeys?.();
  root.addEventListener("keydown", postMenuKey, true);
  globalThis.exact.menuKeys = replay => {
    root.removeEventListener("keydown", postMenuKey, true);
    if (pendingMenuBubble) { removeEventListener("keydown", pendingMenuBubble); pendingMenuBubble = null; }
    if (typeof replay === "function") menuReplay = replay;
    return pendingMenuKeys.splice(0);
  };
  for (const kind of ["pointerdown", "keydown", "focusin"]) root.addEventListener(kind, intent, true);
  // Opening a grouped alert or a menu is intent too, even by an invoker with no handler: the alert's message's Tab stop
  // and the menu's focus and arrows wait for the runtime (alert-message.js, menu-rows.js, input-glue.js)
  const wakes = el => el.matches?.('[popover][role="menu"]') || el.querySelector?.(':scope > [data-alertpart="message"]');
  root.addEventListener("beforetoggle", event => { if (holding && event.newState === "open" && wakes(event.target)) start(); }, true);
  if (root.querySelector('dialog[open] > [data-alertpart="message"]' + ((globalThis.CSS?.supports?.("selector(:popover-open)") ?? true) ? ', [popover][role="menu"]:popover-open' : ''))) start(); // one opened before this loaded
  // Both capture and the ordinary glue queue the browser event before this entry owns replay.
  for (const event of options.early?.splice(0) ?? []) {
    if (event.type === "click") {
      record(event);
    } else if ((event.key === "Enter" || event.key === " ") && event.target instanceof Element) {
      const target = event.target.closest("[data-exact-on~=press]");
      if (target && !target.matches("a,button,input,select,summary,textarea")) record({ type: "click", target });
    }
  }
  if (!interaction) {
    // Beside the wasm: now, when its download began at the first paint;
    // otherwise after the glue's own fetch, which it makes as this resolves.
    if (globalThis.exact.runtime) preloadRuntime(script); else started.then(() => setTimeout(() => preloadRuntime(script), 0));
    const go = () => { removeEventListener("pointerdown", go, true); removeEventListener("keydown", go, true); start(); };
    addEventListener("pointerdown", go, true); addEventListener("keydown", go, true);
    const idle = () => (globalThis.requestIdleCallback ?? (f => setTimeout(f, IDLE_FALLBACK_MS)))(go);
    if (document.readyState === "complete") idle(); else addEventListener("load", idle, { once: true });
  } else {
    // The server is anonymous. Kept device secrets and persisted state must still restore without a click.
    const stateMeta = document.head?.querySelector('meta[name="exact-state"]');
    const statePrefix = stateMeta?.content ?? "";
    const secretPrefix = stateMeta?.dataset.secret ?? "exact.secret.";
    const appSlots = statePrefix && stateMeta.dataset.app ? stateMeta.dataset.app.split(" ") : [];
    const windowSlots = statePrefix && stateMeta.dataset.window ? stateMeta.dataset.window.split(" ") : [];
    let hasKept = false;
    try {
      const store = globalThis.localStorage;
      for (let i = 0; i < store.length; i++) if (store.key(i)?.startsWith(secretPrefix)) { hasKept = true; break; }
      if (!hasKept) hasKept = appSlots.some(k => store.getItem(statePrefix + k) != null);
    } catch {}
    if (!hasKept && windowSlots.length) {
      try {
        const store = globalThis.sessionStorage;
        hasKept = windowSlots.some(k => store.getItem(statePrefix + "#window." + k) != null);
      } catch {}
    }
    if (hasKept) start();
    else {
      const full = JSON.parse(script?.dataset.wake || "[]").find(([q]) => q === "fullscreen");
      if (full) {
        const on = () => Boolean(document.documentElement && document.fullscreenElement === document.documentElement);
        if (on() !== full[1]) start();
        else {
          const fn = () => { if (on() !== full[1]) start(); };
          document.addEventListener("fullscreenchange", fn);
          wakeOff.push(() => document.removeEventListener("fullscreenchange", fn));
        }
      }
    }
  }
  // A composition replays through its field's session in the runtime (navigation/controls.js `compositionSession`),
  // open from its start, with what the app has heard of it, until its end. One the app ends as it replays (a handler,
  // the field's or another view's, takes the focus or the field's editing) ends there, as it would live, and one that
  // begins in a read-only field begins none; its recorded edits and end replay no more. If that end left the text the
  // app heard, the field's later events replay. Otherwise they were made over text the app refused and replay no more,
  // and once the replay is over the field shows the text the app heard, unless a handler wrote it a value. No
  // composition is in progress at release, so its session is not shut.
  const compositions = new Map();
  // A refused composition's field: the text the app heard of it, and whether its recorded end has passed.
  const refused = new Map();
  const refuse = (id, heard) => refused.set(id, { heard, ended: false });
  // While events replay: the focus moves that the handler of the event replaying commands (`page.aim`), and each field
  // a handler has written a value to (`page.wrote`).
  let aims = null, written = null;
  // `Event::focus_payload` for the listener `el`: the related element's mark is 2 when it is `el` or inside it.
  const focusPayload = (el, { target, related, view }) => `${new TextEncoder().encode(target).length}:${target}${
    related === undefined ? "0" : `${view !== undefined && within(el, views.get(Number(view))) ? 2 : 1}${related}`}`;
  const replay = event => {
    if (event.scope?.exactStopped && event.kind !== "submit" && event.kind !== "menuarrow") return;
    if (event.scope?.defaultPrevented && event.kind === "submit") return;
    if (event.kind === "menuarrow") {
      if (event.scope?.defaultPrevented) return;
      const targets = event.scope?.identities && (event.scope.targets ??= new Map(event.scope.identities
        .filter(at => matches(views.get(at.id), at)).map(at => [at.id, views.get(at.id)])));
      const tracked = Number.isFinite(event.at?.id);
      const el = tracked ? views.get(event.at.id) : (event.target?.isConnected && root.contains(event.target) ? event.target : null);
      if (el && (!tracked || ((!targets || targets.get(event.at.id) === el) && matches(el, event.at, !!targets))) && usable(el)) {
        deliverMenuKey([event.domEvent, el, false]);
      }
      return;
    }
    const at = event.at;
    const el = at && views.get(at.id);
    const refusal = refused.get(at?.id);
    if (refusal && /^(input|change|composition)/.test(event.kind)) {
      if (event.kind === "compositionend" && !refusal.ended) {
        refusal.ended = true;
        if (event.value === refusal.heard) refused.delete(at.id);
      }
      return;
    }
    const handles = kind => !!el?.exactHandlers?.includes(kind);
    // A composition's start and end are recorded for a field that hears either.
    const heard = /^composition/.test(event.kind) ? handles("compositionstart") || handles("compositionend") : handles(event.kind);
    // Validate the whole key path before its first action can change its text.
    // Later phases keep those elements; other queued events still check labels.
    const targets = event.scope?.identities && (event.scope.targets ??= new Map(event.scope.identities
      .filter(at => matches(views.get(at.id), at)).map(at => [at.id, views.get(at.id)])));
    if (!((!targets || targets.get(at.id) === el) && matches(el, at, !!targets) && heard && usable(el))) {
      return log(`document: an early ${event.kind} was dropped (view ${at.id} is not what received it)`);
    }
    const s = el.$compose;
    if (s && event.kind === "compositionstart") {
      s.pre = s.shut = false;
      // As live, a read-only field begins none, and takes none of its edits.
      if (el.readOnly) return refuse(at.id, event.value);
      s.open = true;
      compositions.set(at.id, s);
    }
    const session = s && compositions.get(at.id) === s && s.open ? s : null;
    // A key's payload is its chord, not the field's text.
    if (session && /^(compositionstart|compositionupdate|input)$/.test(event.kind)) session.heard = event.value;
    if (session && event.kind === "compositionend") { session.open = false; session.heard = undefined; compositions.delete(at.id); }
    // What the app has heard of each open composition before the handler runs.
    const focused = document.activeElement, known = new Map([...compositions].map(([id, s]) => [id, s.heard]));
    aims = [];
    if (handles(event.kind)) {
      const box = at.type === "checkbox";
      const value = event.kind === "focusin" || event.kind === "focusout" ? focusPayload(el, event.value) : event.value;
      dispatch(at.id, { press: 0, change: box ? 24 : 1, input: box ? 25 : 23, focus: 4, blur: 5, focusin: 46, focusout: 47, key: 6, keycapture: 44, keyup: 43, submit: 7, compositionstart: 74, compositionend: 75 }[event.kind], value ?? "", event.scope);
    }
    const moves = aims;
    aims = null;
    // A session the runtime closed as the handler ran (its field's blur) was ended by the app, and so was one whose
    // field the handler's focus commands took the focus from, as they did where the field held it when the event was
    // made: adoption, or the person, can have moved it since, and then they fire no blur there. The first move away
    // ends it, though a later one brings the focus back.
    for (const [id, open] of [...compositions]) {
      const field = views.get(id);
      const left = moves.some(([to, from]) => (to ? to !== field : from === undefined || from === field?.id));
      if (open.open && field && !left && usable(field) && !field.readOnly && (document.activeElement === focused || document.activeElement === field)) continue;
      compositions.delete(id);
      refuse(id, known.get(id));
      open.close();
      open.shut = false;
    }
  };
  const page = {
    started,
    connect(next) { ({ views, dispatch, within, log } = next); return page; },
    answers,
    get checkpoint() { return script?.textContent ? `${script.dataset.digest ?? ""}\n${script.textContent}` : ""; },
    get holding() { return holding; },
    get adopted() { return adopted; },
    get adopting() { return adopting; },
    get restoringFocus() { return restoringFocus; },
    hold(batch) { if (holding) held.push(batch); return holding; },
    /** A focus command moved the focus (navigation/focus.js `runFocusCommands`). */
    aim(to, from) { aims?.push([to, from]); },
    /** A batch wrote a value to the field `el` (wasm/views.js `writeValue`). */
    wrote(el) { written?.add(el); },
    /** `onAdopted` runs once the held batches are applied, which a composition can defer past this call. */
    release(apply, inputReady = Promise.resolve(), onAdopted = () => {}) {
      if (!holding) return;
      if (composing.size || ending.size) { releaseAfterComposition = [apply, inputReady, onAdopted]; return; }
      releaseAfterComposition = null;
      holding = false;
      links.abort();
      for (const kind of kinds) root.removeEventListener(kind, record, true);
      for (const kind of ["pointerdown", "keydown", "focusin"]) root.removeEventListener(kind, intent, true);
      for (const off of wakeOff.splice(0)) off();
      // Preserve edits and selection even when a digest mismatch replaces the DOM.
      const edits = [...root.querySelectorAll("input[data-view],textarea[data-view]")].map(el => ({
        at: identity(el), value: el.value, start: el.selectionStart, end: el.selectionEnd,
        direction: el.selectionDirection, focused: el === document.activeElement,
      }));
      const verdict = held[0]?.ops?.find(op => op.op === "adopt");
      adopted = verdict?.adopted === true;
      if (adopted) {
        adopting = new Map();
        for (const el of root.querySelectorAll("[data-view]")) adopting.set(Number(el.dataset.view), el);
      } else {
        if (verdict) log(`document: not adopted: ${difference(root, held[0])}`);
        root.replaceChildren();
      }
      for (const batch of held.splice(0)) apply(batch);
      adopting = null;
      onAdopted();
      // Once the caller's input is ready: until then the host holds every
      // control disabled (input waits for the handlers of the pieces the tree
      // uses, LLP 1047 D5), and a replay into one would be dropped. The caller
      // resolves it synchronously at readiness; a task would wait behind the
      // next frame.
      inputReady.then(() => {
        for (const edit of edits) {
          const el = views.get(edit.at.id);
          if (matches(el, edit.at) && events.some(event => /^(input|change|composition)/.test(event.kind) && event.at.id === edit.at.id)) el.value = edit.value;
        }
        written = new Set();
        for (const event of events.splice(0)) replay(event);
        for (const [id, { heard }] of refused) {
          const el = views.get(id);
          if (el && !written.has(el)) el.value = heard;
        }
        written = null;
        for (const edit of edits) {
          const el = views.get(edit.at.id);
          if (!matches(el, edit.at)) continue;
          if (edit.focused) {
            restoringFocus = true;
            try { el.focus({ preventScroll: true }); } finally { restoringFocus = false; }
          }
          // A handler can intentionally replace the value; never undo that result.
          if (el.value === edit.value && edit.start !== null) el.setSelectionRange(edit.start, edit.end, edit.direction);
        }
      });
    },
  };
  return page;
}

// Where the document and the runtime's first tree first differ, for the
// journal: the views in document order against the first batch's creates.
function difference(root, batch) {
  const els = [...root.querySelectorAll("[data-view]")];
  const creates = (batch.ops ?? []).filter((op) => op.op === "create");
  for (let i = 0; i < Math.max(els.length, creates.length); i++) {
    const el = els[i], op = creates[i];
    const tag = op && (op.tag === "canvas" ? "div" : op.tag);
    if (!el || !op || Number(el.dataset.view) !== op.id || el.localName !== tag) {
      return `node ${i}: the document has ${el ? `${el.localName} ${el.dataset.view}` : "nothing"}, the runtime ${op ? `${tag} ${op.id}` : "nothing"}`;
    }
  }
  return `the same ${els.length} views; a property or text differs`;
}

// A view's head as tags in the page's <head>, as a render writes them: what a share sheet, a bookmark or a crawler
// that runs the page reads. The import-free twin of host/web-js/head-tags.js, held to it by
// host/web/src/head_cases.tsv; this target mounts no app. `ORIGIN` is the manifest's, which the build writes.
const ORIGIN = null;
function headTags(head, title, name, location, origin) {
  const url = v => {
    if (!v) return null;
    v = v.replace(/^[\0- ]+|[\0- ]+$/g, "").replace(/[\t\n\r]/g, "");
    try { if (!["http:", "https:", "mailto:", "tel:"].includes(new URL(v, "https://render.invalid/").protocol)) return null; } catch { return null; }
    if (!origin || /^[a-z0-9+.-]+:/i.test(v) || v.startsWith("//")) return v;
    return origin.replace(/\/+$/, "") + (v.startsWith("/") ? "" : "/") + v;
  };
  // The page's other languages, as head-tags.js `languagePairs` reads them.
  const words = head.languages ? head.languages.split(/[\t\n\f\r ]+/).filter(Boolean) : [], seen = new Set(), languages = [];
  for (let i = 0; i + 1 < words.length; i += 2) {
    if (!seen.has(words[i].toLowerCase())) { seen.add(words[i].toLowerCase()); languages.push(["hreflang", words[i], url(words[i + 1])]); }
  }
  const description = head.description || null, canonical = url(head.canonical), image = url(head.image);
  return [
    ["name", "description", description], ["name", "robots", head.robots || null], ["rel", "canonical", canonical],
    ["property", "og:type", "website"], ["property", "og:site_name", name], ["property", "og:locale", head.locale || null],
    ["property", "og:title", title], ["property", "og:description", description],
    ["property", "og:url", url(head.url) ?? canonical ?? (origin ? url(location) : null)],
    ["property", "og:image", image],
    ["property", "og:image:type", image ? (head.imageType || null) : null],
    ["property", "og:image:width", image ? (head.imageWidth || null) : null],
    ["property", "og:image:height", image ? (head.imageHeight || null) : null],
    ["name", "twitter:card", image ? "summary_large_image" : "summary"],
    ["name", "twitter:title", title], ["name", "twitter:description", description], ["name", "twitter:image", image],
    ...languages,
  ].filter(tag => tag[2] != null);
}
// Strict LLP 1115 precedence for <meta name="theme-color"> (import-free twin of host/web-js/theme-color.js).
let themeBaseline = null, activeHeadTheme = null, watchingThemeScheme = false, themeInk = null;
function syncThemeColor(headColor) {
  if (headColor !== undefined) activeHeadTheme = headColor;
  if (!document.head) return;
  if (!themeBaseline) {
    themeBaseline = [];
    for (const el of [...document.head.querySelectorAll('meta[name="theme-color"]')]) {
      if (el.dataset?.exactTheme) continue;
      const saved = el.getAttribute("data-exact-media");
      themeBaseline.push({ el, media: saved !== null ? (saved || null) : el.getAttribute("media") });
    }
  }
  if (!watchingThemeScheme) {
    watchingThemeScheme = true;
    (globalThis.exact ??= {}).syncThemeColor = () => syncThemeColor();
    matchMedia?.("(prefers-color-scheme: dark)")?.addEventListener?.("change", () => syncThemeColor());
  }
  const toggleManifest = on => {
    for (const { el, media } of themeBaseline) {
      if (on) { el.removeAttribute("data-exact-media"); if (media == null) el.removeAttribute("media"); else el.setAttribute("media", media); }
      else { el.setAttribute("data-exact-media", media ?? ""); el.setAttribute("media", "not all"); }
    }
  };
  // Whether two colours are one however each is written, as a 2D context's fill style gives each back; it keeps its
  // value when given what it cannot read, so each is read over two others.
  const sameColor = (a, b) => {
    if (a === b) return true;
    // `getContext` gives null where no context can be made: colours written differently are then taken as different.
    const ink = typeof OffscreenCanvas === "function" ? (themeInk ??= new OffscreenCanvas(1, 1).getContext("2d")) : null;
    if (!ink) return false;
    const read = (color, over) => { ink.fillStyle = over; ink.fillStyle = color; return ink.fillStyle; };
    const fill = read(a, "#000");
    return fill === read(a, "#fff") && fill === read(b, "#000") && fill === read(b, "#fff");
  };
  const halvesOf = raw => {
    const m = /^\s*light-dark\((.*)\)\s*$/i.exec(raw);
    for (let i = 0, depth = 0; m && i < m[1].length; i++) {
      const c = m[1][i];
      if (c === "(") depth++; else if (c === ")") depth--;
      else if (c === "," && !depth) return [m[1].slice(0, i).trim(), m[1].slice(i + 1).trim()];
    }
    return null;
  };
  const writeDynamic = (kind, content, raw) => {
    const existing = [...document.head.querySelectorAll('meta[name="theme-color"][data-exact-theme]')];
    if (!content) { for (const el of existing) el.remove(); return; }
    // The tags stand while each gives the colour `raw` declares where the browser takes it: the one it takes now, the
    // first whose `media` matches, the colour resolved now, and the other of a rendered page's light and dark pair,
    // which it takes as soon as the system's scheme changes, its half of the declaration.
    const taken = existing.find(el => { const media = el.getAttribute("media"); return !media || matchMedia?.(media)?.matches; });
    const halves = existing.length === 2 && halvesOf(raw);
    if (taken?.dataset.exactTheme === kind && sameColor(taken.content, content)
      && existing.every(el => el === taken || halves && el.dataset.exactTheme === kind && sameColor(el.content, halves[el.getAttribute("media") ? 1 : 0]))) return;
    const el = existing[0] ?? document.createElement("meta");
    for (let i = 1; i < existing.length; i++) existing[i].remove();
    el.setAttribute("name", "theme-color");
    el.setAttribute("data-exact-theme", kind);
    el.removeAttribute("media");
    if (el.content !== content) el.content = content;
    if (!el.isConnected) document.head.prepend(el);
  };
  if (activeHeadTheme != null) {
    const css = String(activeHeadTheme).trim().replace(/(?<![\w-])(-exact-[a-z0-9-]+)/gi, "var(-$1)");
    const probe = document.createElement("meta");
    probe.style.color = css;
    if (probe.style.color) {
      document.head.append(probe);
      const resolved = getComputedStyle(probe).color;
      probe.remove();
      if (resolved) { toggleManifest(false); writeDynamic("head", resolved, css); return; }
    }
  }
  if (themeBaseline.length > 0) { writeDynamic(); toggleManifest(true); return; }
  const cs = getComputedStyle(document.documentElement), canvas = cs.getPropertyValue("--exact-root-background").trim();
  if (canvas && cs.backgroundColor) writeDynamic("canvas", cs.backgroundColor, canvas);
  else writeDynamic();
}
// The tags of the active head (`op`, the last `head` op's fields), the page's title, the app's name and the page's
// address (navigation.js `pageSaid`). The document's are those a renderer or this wrote, each `data-exact-head`: any
// other tag is a server's or the app's (`host.web.head`), and stays. Each is found by its name, wherever a server that
// rewrote the head left it, and a tag whose value alone differs is rewritten in place, so a head that still says what
// the page was served with is not written at all.
let headSaid = {}, headThemeSynced = false;
function documentHead([title, name, address], op) {
  if (op) {
    const prevTheme = headSaid.themeColor ?? null, nextTheme = op.themeColor ?? null;
    headSaid = op;
    if (!headThemeSynced || nextTheme !== prevTheme) {
      headThemeSynced = true;
      syncThemeColor(nextTheme);
    }
  }
  const tags = headTags(headSaid, title, name, address, ORIGIN), link = key => key === "rel" || key === "hreflang", value = key => link(key) ? "href" : "content";
  const head = document.head, own = [...head.querySelectorAll("[data-exact-head]")];
  const at = tags.map(([key, name]) => own.find(e => e.getAttribute(key) === name));
  if (own.length === tags.length && own.every(e => at.includes(e))) {
    tags.forEach(([key, , v], i) => { if (at[i].getAttribute(value(key)) !== v) at[i].setAttribute(value(key), v); });
    return;
  }
  const next = own.length ? own.at(-1).nextSibling : head.querySelector('meta[name="viewport"]')?.nextSibling ?? null;
  for (const e of own) e.remove();
  for (const [key, name, v] of tags) {
    const e = document.createElement(link(key) ? "link" : "meta");
    if (key === "hreflang") e.setAttribute("rel", "alternate");
    e.setAttribute(key, name); e.setAttribute(value(key), v); e.setAttribute("data-exact-head", "");
    head.insertBefore(e, next);
  }
}

globalThis.exact ??= {};
globalThis.exact.documentBoot = documentBoot;
globalThis.exact.documentHead = documentHead;

// On interaction pages this is the only initial script. It records intent before
// loading the ordinary host; no app code or runtime is fetched just for reading.
const checkpoint = document.querySelector('script[type="application/vnd.exact.checkpoint"]');
if (checkpoint?.dataset.activate === "interaction" && !globalThis.exact.documentPage) {
  const root = document.getElementById("exact-root");
  // The presses the page's capture script took before this ran come first.
  const page = globalThis.exact.documentPage = documentBoot({ root, early: globalThis.exact.taps?.() });
  page.started.then(() => requestAnimationFrame(() => requestAnimationFrame(() => {
    // The same parallel downloads as a client page, started only by intent;
    // the checkpoint names the build (page.rs).
    for (const [file, rel] of [[checkpoint.dataset.wasm ?? "./app.wasm", "preload"], ["./navigation.js", "modulepreload"]]) {
      const link = document.createElement("link"); link.rel = rel; link.href = new URL(file, import.meta.url).href;
      if (rel === "preload") { link.as = "fetch"; link.crossOrigin = ""; }
      document.head.append(link);
    }
    page.answers.then(() => preloadRuntime(checkpoint));
    const script = document.createElement("script");
    script.type = "module"; script.src = new URL("./glue.js", import.meta.url).href;
    script.onerror = () => { root.dataset.error = "The runtime could not load. Reload to retry; page links still work."; };
    document.head.append(script);
  })));
}
