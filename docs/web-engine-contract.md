# Web Engine Target Contract (Chromium Blink/V8 and WebKit WebCore/JSC)

This document specifies the machine-checked invariants that Exact's web compiler (`host/web-js/src/`) and browser runtime (`host/web-js/`, `host/web/`) maintain for Chromium (Blink/V8) and WebKit (WebCore/JSC). Each invariant entry declares a `Binds:` line giving exact thresholds or boolean requirements (`key = value` or `key <= ceiling`), parsed and enforced statically by `scripts/web-engine-contract.mjs`, tested in `scripts/web-engine-contract.test.mjs`, verified on compiled output by `host/web-js/src/engine_contract_tests.rs`, and cross-checked in real Chromium by `host/web-js/engine-oracle.mjs`.

Ratcheted ceilings (`<=`) fail both on growth and when left unlowered after removals, following `scripts/seam-ratchets.mjs`. All invariants are stated over the web platform's observable contracts and engine scheduling/invalidation boundaries without encoding C++ engine internals.

## Target Invariants

### `base-sheet-style-invalidation`
Binds: `base-sheet.style-attr-selectors <= 0`, `base-sheet.has-selectors <= 59`.

WebCore's `StyleSharingResolver` disables style sharing on elements carrying inline `style` attributes, Blink's `StyleInvalidator` triggers subtree invalidation for `[style*=]` and `:has()` selectors across DOM insertions, and strict `style-src 'self'` CSP forbids served inline `style="..."` attributes. Base stylesheets (`host/web/neutral.css`) must never introduce new `[style*=]`/`[style$=]` attribute selectors or `:has()` selectors; existing entries are ratcheted strictly downward toward zero as inline styles and structural `:has()` rules are migrated to static classes and data attributes.

### `preload-hero-images`
Binds: `preload.img-decoding-before-src = 1`, `preload.literal-img-attrs = 1`.

Both Blink's and WebKit's `HTMLPreloadScanner` discover critical hero `<img>` requests directly from early served HTML tokens before JavaScript parses or executes. Static `image` nodes must emit `decoding` ahead of literal `src` in `host/web-js/src/rows.rs` (`attributes`) and preserve literal `src` and intrinsic dimension attributes (`width`, `height`) on `<img>` elements rather than deferring static hero URLs behind runtime hydration.

### `commit-phase-isolation`
Binds: `commit.ordered-phases = 1`, `commit.rt-uses-pipeline = 1`, `commit.mount-uses-slice = 1`.

Interleaving DOM writes with layout queries (`offsetHeight`, `getBoundingClientRect`, `getComputedStyle`) forces synchronous layout (`ForcedReflow`) in both Blink and WebCore. All web commit work must route through `host/web-js/commit-phase.js` in strict monotonic phase order (`PHASE_PRE_READ` -> `PHASE_WRITE` -> `PHASE_POST_LAYOUT_WRITE` -> `PHASE_POST_MEASURE` -> `PHASE_FOCUS_AND_COMMANDS` -> `PHASE_OBSERVE`): `host/web-js/rt.js` runs commits through `runCommitPhases`, and `host/web-js/mount.js` settles adoption slices through `runSlice`. Formal phase isolation is proved in `semantics/Contract/CommitPhases.lean`.

### `monomorphic-object-shapes`
Binds: `shapes.runtime-state-delete = 0`, `shapes.emitted-delete = 0`, `shapes.positional-records = 1`.

V8 hidden classes (Maps) and JavaScriptCore Structures stay monomorphic only when hot-path state, signal, and row objects are initialized with a consistent field shape and never transition into dictionary mode via the `delete` operator. Core reactive/commit runtime modules (`rt.js`, `commit-phase.js`, `read-mask.js`, `paint.js`, `yield.js`, `shape.js`) and emitted JS from `host/web-js/src/{code,emit,regions}.rs` must contain zero property `delete` operations; compiled Exact records emit dense positional arrays (`Opcode::Record` / `Opcode::Field` indexed by slot position) in declared schema order. State-shape invariance across all reachable transitions is proved in `semantics/Contract/CommitPhases.lean`.

### `bfcache-pagecache-eligibility`
Binds: `bfcache.unload-listeners = 0`, `bfcache.pagehide-lifecycle = 1`, `bfcache.websocket-abort-teardown = 1`.

Registering an `unload` handler disqualifies pages from Chromium's Back/Forward Cache (BFCache) and WebKit's PageCache, and open WebSocket connections block BFCache unless torn down cleanly. Production browser code under `host/web-js/` and `host/web/` must register zero `unload` listeners (`addEventListener('unload', ...)` or `.onunload =`), manage lifecycle cleanup and restore via `pagehide`/`pageshow`, and wire every `new WebSocket(...)` site to abort/close teardown.
