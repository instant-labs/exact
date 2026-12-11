// The web host's own modules the JS target's runtime loads, copied beside it,
// and the rewrites that point the runtime's `../web/…` imports at those copies.
// One list for every runtime staged from host/web-js: a page (build.mjs) and
// the differential driver's headless runtime (semantics/difftest/js/drive.mjs),
// which lost the bundle when it kept a list of its own (intersect-glue.js,
// 2026-10-12). The async lane's `difftest-js` inputs read it too.
import { lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, readlinkSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, relative, resolve } from 'node:path';

export const HOST_WEB_GLUE = [
  // Loaded after first paint: motion.js, a pan, `select`, text flow, rt.js `pr`, native.js, rt.js `geo`, media.js, sounds.js; wakelock.js imports wakelock-glue.js, orientationlock.js orientationlock-glue.js.
  'load-once.js', 'frames.js', 'motion-glue.js', 'touch-action.js', 'group-glue.js', 'input-glue.js', 'shortcut-keys.js', 'agent-input.js', 'markup-editor.js', 'atoms.js', 'decorations.js', 'textflow-glue.js', 'timer-glue.js', 'timer-waits-glue.js', 'timer-observations.js',
  'presence-glue.js', 'native-glue.js', 'geometry-glue.js', 'resize-glue.js', 'intersect-glue.js', 'media-glue.js',
  'sound-glue.js', 'midi-glue.js', 'prompt-glue.js', 'alert-message.js', 'wakelock-glue.js', 'orientationlock-glue.js', 'menu-rows.js',
  // Virtualized lists' browser half; animated images on the agent's clock (agent.js only); Canvas 2D's replayer.
  'collection-glue.js', 'list-selection.js', 'image-glue.js', 'canvas2d-glue.js',
  // An iframe's navigation records and commands (commands.js, rt.js `onFrameNavigation`; LLP 1020.002).
  'frame-navigation.js', 'frame-messages.js', 'symbol-geometry.js',
  // The agent's seeded TypeScript streams (ts-seed.js).
  'agent-stream.js', 'agent-parameters.js',
  // Sign-in, storage, request bodies, injected faults and the local network's spaces (ts-data.js, auth.js, admission.js, agent.js, modules.js).
  'auth-glue.js', 'storage-environment.js', 'http-body.js', 'faults.js', 'address-space.js',
  // The scroll to a location's fragment, at its first (router.js; LLP 1153 D5).
  'fragment.js',
  'dom-intrinsics.js', 'drag-accept.js', 'drag-out.js', 'drag-input.js', 'drag-in.js', 'page-drag.js',
  // Work owed before the next paint, after its layout (presence-glue.js).
  'prepaint.js',
];

export const releaseStatePrefix = appId => {
  if (typeof appId !== 'string' || !appId) throw new Error('releaseStatePrefix requires a non-empty app ID');
  return `exact.app/${encodeURIComponent(appId)}/state.`;
};

export const developmentStatePrefix = digest => {
  if (typeof digest !== 'string' || !digest) throw new Error('developmentStatePrefix requires a non-empty digest');
  return `exact.state.@${digest}/`;
};

export const releaseSecretPrefix = appId => {
  if (typeof appId !== 'string' || !appId) throw new Error('releaseSecretPrefix requires a non-empty app ID');
  return `exact.app/${encodeURIComponent(appId)}/secret.`;
};

export const developmentSecretPrefix = digest => {
  if (typeof digest !== 'string' || !digest) throw new Error('developmentSecretPrefix requires a non-empty digest');
  return `exact.secret.@${digest}/`;
};

export const releaseAuthReturnKey = appId => {
  if (typeof appId !== 'string' || !appId) throw new Error('releaseAuthReturnKey requires a non-empty app ID');
  return `exact.app/${encodeURIComponent(appId)}/auth.return`;
};

export function bindRuntimeConstants(dir, bindings) {
  for (const [file, name, value] of bindings) {
    if (!value) continue;
    const path = resolve(dir, file), source = readFileSync(path, 'utf8');
    const declaration = `const ${name} = null;`;
    if (!source.includes(declaration)) throw new Error(`${file}: missing runtime constant ${name}`);
    writeFileSync(path, source.replace(declaration, () => `const ${name} = ${JSON.stringify(value)};`));
  }
}

/** A stream's reader (ts-stream.js) and each module it imports statically that the runtime also loads on its own, so
 * the bundle makes a chunk of it (ts-body-from.js, ts-fetch.js's body from a file). Loaded by a first stream, each
 * waits for the one before it to arrive, a round trip apiece; a page that prepares only the chunks it uses
 * (`chunkPreparation`) and whose sources stream fetches them all at once. Pinned to ts-stream.js's imports by
 * stream-chunks.test.mjs. */
export const STREAM_CHUNKS = ['./ts-stream.js', './ts-body-from.js'];

/** app.json's `host.web.prepareChunks`. `"all"`, the default (LLP 1047.003 D3): the entry prepares each build-split
 * chunk its head does not preload as it starts (content-names.mjs `deferredChunks`), a low-priority `modulepreload`
 * each, so a piece first used offline is there. `"used"`: it prepares none, so a piece the app loads on use is fetched
 * when it is used, off the first result's path, and a page whose sources stream fetches the stream's chunks together
 * once idle after its first render. Any other value fails the build. */
export function chunkPreparation(web) {
  const mode = web?.prepareChunks ?? 'all';
  if (mode !== 'all' && mode !== 'used') throw new Error(`app.json host.web.prepareChunks: ${JSON.stringify(mode)} is "all" or "used"`);
  return mode;
}

/** The chunks a page fetches together once idle after its first render: the stream's, under `"used"`, for a page whose
 * sources stream. */
export const warmChunks = (mode, streams) => (mode === 'used' && streams ? STREAM_CHUNKS : []);

/** The shell's mark that a page whose head drops the shell's sheet names the whole sheet's file ahead, which its entry
 * fetches as it boots (build.mjs, the entry's `sheet`). Inert in the shell itself, which keeps its sheet; each renderer
 * writes it as a style preload (host/render/src/page.rs `push_low`, render.mjs `low`). */
export const sheetMark = (href = './style.css') => `<meta name="exact-sheet" content="${href}">\n`;
export const SHEET_MARK = sheetMark();

/** The head lines (build.mjs) of a page whose sources hold a storage grant, which reads its store as it starts, besides
 * the storage modules its first read loads (build.mjs `storagePreloads`): what it otherwise asks for only once its
 * script runs, the whole sheet, the page module's host (`native`, a chunk ts-data.js loads after first paint) and its
 * module (`pageModule`, which the capture script loads), each under the name the build gave it (`named`: a content
 * name, routes.json `files`). Named, each comes with the document (a renderer lowers their priority), and a host that
 * warms the page from its head takes them too. A page that reads no storage gets none, and its head does not change. */
export const startPreloads = ({ storage, native, pageModule, named = f => f }) => !storage ? ''
  : sheetMark(named('./style.css')) + [native, pageModule && './modules/index.js'].filter(Boolean).map(f => `<link rel="modulepreload" href="${f}">\n`).join('');

/** The behaviours that `flag`'s `text` says the plan cannot use (input.flag, navigation.flag; LLP 1047.002 D2.1, D4.2),
 * which the page leaves out. `otherWriter` names code other than the plan that writes inside #exact-root (a page module's
 * hatches, a launch service, a native module's view). It may write any element, so the page keeps every behaviour;
 * `planDrawsNavigation` is app.json's `host.web.pageModuleDrawsNavigation: false`, an app's word that its page module
 * draws no route, stack or sheet, which navigation's behaviours alone act on, so one the plan cannot reach is left out
 * then, and every input behaviour is still kept. */
export function leftOut(flag, text, otherWriter, planDrawsNavigation = false) {
  if (otherWriter && !(flag === 'navigation.flag' && planDrawsNavigation)) return [];
  return text.split('\n').filter(Boolean);
}

/** `code`, the source of `file`, with each constant in `names` that it declares true written false, so the bundler
 * drops what the constant gates; one it no longer declares fails the build by name. */
export function writeFalse(code, file, names) {
  for (const name of names) {
    const said = new RegExp(`(?<=\\bconst |, )${name} = true\\b`);
    if (!said.test(code)) throw new Error(`${file}: glue.mjs replaces a line it no longer has: ${name} = true`);
    code = code.replace(said, `${name} = false`);
  }
  return code;
}

export const NOOP_THEME_COLOR = '// Generated: theme-color.js can write nothing on this page (LLP 1047.002 D5.1).\nexport function syncThemeColor() {}\n';

/** Whether `theme-color.js` can write no `<meta name="theme-color">` on this page (LLP 1047.002 D5.1): no head
 * declares `themeColor`, no external writer can mount one, and either the shell carries a manifest `theme_color`
 * (Level 2 never yields to the root canvas) or nothing sets `--exact-root-background`. */
export function themeColorInert({ otherWriter, plan, planCss, planPath, production, stagedBake, manifest, webThemeColors, webHead }) {
  if (otherWriter || plan.includes('"headThemeColor":')) return false;
  const hasManifest = planPath
    ? production && stagedBake.links.some(l => /^<meta\b[^>]*\bname="\s*theme-color\s*"/i.test(l))
    : webThemeColors(manifest).length > 0;
  if (hasManifest) return true;
  return !plan.includes('--exact-root-background') && !planCss.includes('--exact-root-background') && !webHead(manifest).includes('--exact-root-background');
}

/** Generate `main.js`'s boot-wait lines, omitting statically absent wait slots and single-use closures. */
export function mainBootWaits({ faces, documents, production, hasMd, languages, once, pictures }) {
  const base = [faces && 'fonts', documents && 'sheet', documents && 'answers', !production && 'seeded', hasMd && 'mdData'].filter(Boolean);
  const hasAhead = once.length || pictures;
  const all = [...base, !languages && hasAhead && 'prepared'].filter(Boolean);
  const readyGuards = [...base.filter(n => n !== 'fonts'), !languages && hasAhead && 'prepared', languages && 'inLanguage'].filter(Boolean);
  const langOuter = [documents && 'answers', !production && 'seeded', hasMd && 'mdData'].filter(Boolean);
  const langInner = [faces && 'fonts', documents && 'sheet', 'module'].filter(Boolean);
  return [
    ...(languages ? [`const aheadOf = ${hasAhead ? `waits => ahead([${once}], waits)` : '() => null'};`] : hasAhead ? [`const prepared = ahead([${once}], [${base}]);`] : []),
    ...(!faces && readyGuards.length ? [`if (${readyGuards.join(' || ')}) { exact.ready = new Promise((r, j) => { booted = r; bootFailed = j; });${production ? '' : ' clock.agent = agentMode();'} }`] : []),
    languages
      ? `const go = (f, module) => { const waits = Promise.all([${langOuter.join(', ')}${langOuter.length ? ', ' : ''}Promise.race([Promise.all([${langInner.join(', ')}]), exact.languageLaunch.deadline])]); return (aheadOf([waits]) ?? waits).then(() => inLanguage(f)).catch(e => { bootFailed?.(e); const l = exact.languageLaunch; l?.finish(); l?.report('adoption failed: ' + e, document.documentElement.lang); throw e; }); };`
      : all.length
        ? `const waits = [${all}].filter(Boolean), go = f => { if (waits.length) return Promise.all(waits).then(f).catch(e => { bootFailed?.(e); }); const r = f(); return r?.then ? r.catch(e => { bootFailed?.(e); }) : r; };`
        : 'const go = f => { const r = f(); return r?.then ? r.catch(e => { bootFailed?.(e); }) : r; };',
  ];
}

/** Copy the file or directory at `from` to `to` as files this build wrote: their bytes, never their mode. `cpSync`
 * keeps the mode, so from a checkout, an app or a bake that a build system holds read-only it leaves files the build
 * cannot rewrite or copy over, and directories its next run cannot clear. A directory merges into one already at `to`.
 * `from` itself is read through a link, so the copy of a file a checkout holds as a link is the build's own to
 * rewrite. A link inside a directory is copied as written and never followed: its target's bytes are not the tree's
 * to publish, and it may name nothing or a directory above itself. */
export function copyBytes(from, to, stat = statSync(from)) {
  if (stat.isSymbolicLink()) {
    mkdirSync(dirname(to), { recursive: true });
    rmSync(to, { recursive: true, force: true });
    symlinkSync(readlinkSync(from), to);
  } else if (stat.isDirectory()) {
    // A link left at `to` would take the directory's files to wherever it points.
    if (lstatSync(to, { throwIfNoEntry: false })?.isSymbolicLink()) rmSync(to);
    mkdirSync(to, { recursive: true });
    for (const name of readdirSync(from)) copyBytes(resolve(from, name), resolve(to, name), lstatSync(resolve(from, name)));
  } else {
    const bytes = readFileSync(from);
    mkdirSync(dirname(to), { recursive: true });
    rmSync(to, { force: true });
    writeFileSync(to, bytes);
  }
}

/** Copy the directory `from` into `to` as `copyBytes` copies it, each file by its bytes and each link as written, keeping
 * the paths under `from` that `filter` takes: for a test that stages the runtime as the build lays it out, without the
 * tests and the Rust sources beside it. */
export function copyTree(from, to, filter = () => true) {
  mkdirSync(to, { recursive: true });
  for (const name of readdirSync(from)) {
    const source = resolve(from, name);
    if (!filter(source)) continue;
    const stat = lstatSync(source);
    if (stat.isDirectory()) copyTree(source, resolve(to, name), filter);
    else copyBytes(source, resolve(to, name), stat);
  }
}

/** Copy the host/web glue from the repository at `root` into `dir`, the input piece without the wasm host's paths
 * (input-glue.js `WASM_HOST`, LLP 1047.002 D4.1): this runtime hears its own pointers and routes its own links. Nor
 * has it the behaviours `unused` names (input.flag, LLP 1047.002 D4.2), including `menu-rows.js`'s `ROVING` cut. */
export function stageHostGlue(root, dir, unused = []) {
  for (const f of HOST_WEB_GLUE) copyBytes(resolve(root, 'host/web', f), resolve(dir, f));
  const piece = resolve(dir, 'input-glue.js');
  writeFileSync(piece, writeFalse(readFileSync(piece, 'utf8'), 'host/web/input-glue.js', ['WASM_HOST', ...unused]));
  if (unused.includes('ROVING')) {
    const rows = resolve(dir, 'menu-rows.js');
    writeFileSync(rows, writeFalse(readFileSync(rows, 'utf8'), 'host/web/menu-rows.js', ['ROVING']));
  }
}

/**
 * The differential driver's runtime inputs, relative to the repository at `root`:
 * every host/web-js module, the glue, and navigation's source graph. The driver
 * bundles navigation and admission; the async lane's `difftest-js` watches these inputs.
 */
export function driverRuntime(root) {
  const own = readdirSync(resolve(root, 'host/web-js')).filter(f => f.endsWith('.js')).sort().map(f => `host/web-js/${f}`);
  return [...new Set([...own, ...HOST_WEB_GLUE.map(f => `host/web/${f}`),
    ...hostModuleSources(root, ['host/web/navigation.js'])])];
}

/** A runtime module's imports from `../web/`, every one, pointed at the copies beside it. */
export const localImports = text => text.replace(/(\b(?:from|import)\s*\(?\s*)(['"])\.\.\/web\/((?:[\w-]+\/)*[\w-]+\.js)\2/g,
  (_, start, quote, file) => start + quote + './' + (file === 'navigation/urls.js' ? 'navigation.js' : file) + quote);

// @ref LLP 1043.000 §3 D7/D8 — one inventory for host builds, serving and fixtures.
// Groups preserve capability-based shipping; none of these imports enters boot.
// A group's files import statically only from it or base (web-host-groups.test.mjs): base's documents-glue.js
// reads storage-environment.js, so it ships in base, not only with storage.
const WEB_HOST_GROUPS = {
  base: ['load-once.js', 'glue.js', 'navigation.js', 'audio-session.js', 'frame-messages.js', 'frame-navigation.js', 'textflow-glue.js', 'timer-glue.js', 'timer-waits-glue.js', 'timer-observations.js', 'input-glue.js', 'shortcut-keys.js', 'agent-input.js',
    'http-body.js', 'grant-admission.js', 'faults.js', 'address-space.js', 'media-glue.js', 'dom-intrinsics.js', 'drag-accept.js', 'drag-out.js', 'drag-in.js', 'page-drag.js', 'list-selection.js', 'markup-editor.js', 'atoms.js', 'decorations.js', 'live-time-glue.js', 'document-glue.js',
    'motion-glue.js', 'touch-action.js', 'group-glue.js', 'collection-glue.js', 'canvas2d-glue.js', 'presence-glue.js', 'picker-glue.js',
    'documents-glue.js', 'storage-environment.js', 'auth-glue.js', 'image-glue.js', 'geometry-glue.js', 'resize-glue.js', 'intersect-glue.js', 'sound-glue.js', 'midi-glue.js', 'prompt-glue.js', 'alert-message.js', 'wakelock-glue.js', 'orientationlock-glue.js', 'menu-rows.js', 'fragment.js'],
  module: ['module-glue.js', 'module-worker.js', 'module-binary.js', 'module-prelude.js', 'agent-stream.js'],
  storage: ['storage-request.js', 'storage.js', 'storage-fs.js', 'storage-image.js', 'storage-sqlite.js',
    'storage-worker.js', 'sqlite3.mjs', 'sqlite3.wasm'],
  rust: ['rust-glue.js'],
  gpu: ['gpu-glue.js'],
  gpuModules: ['gpu-modules.js'],
  gpuJobs: ['gpu-jobs.js', 'gpu-jobs-worker.js'],
  native: ['native-glue.js'],
  // A development page's frame sampler (LLP 1079 D3); a production build ships none.
  development: ['frames.js'],
};

// Each built as one module. drag-out.js, faults.js, gpu-glue.js and gpu-modules.js carry the helpers they import, so
// they make no sub-import request and a retry from a fresh URL never reuses a browser-cached failed sub-import.
const HOST_ENTRIES = ['glue.js', 'navigation.js', 'drag-out.js', 'faults.js', 'gpu-glue.js', 'gpu-modules.js'];
const BUILT_HOST_FILES = [...HOST_ENTRIES, 'grant-admission.js', 'module-prelude.js'];

/** Public filename -> repo-relative source; omit groups to inventory every host file. */
export function webHostFiles(...groups) {
  return Object.fromEntries((groups.length ? groups : Object.keys(WEB_HOST_GROUPS))
    .flatMap(group => WEB_HOST_GROUPS[group]).map(name => [name,
      name === 'module-binary.js' ? 'js/src/binary.js'
        : name.startsWith('sqlite3.') ? 'node_modules/@sqlite.org/sqlite-wasm/dist/' + (name === 'sqlite3.mjs' ? 'index.mjs' : name)
          : BUILT_HOST_FILES.includes(name) ? 'target/web-host/' + name : 'host/web/' + name]));
}

/** The data module realm's prelude (LLP 1027 D1a): these scripts, in this order, after module-binary.js, as
 * js/build.rs joins them natively. The realm evaluates them as one script, `module-prelude.js`, whose hash the
 * served page's CSP names; each file is a script of its own whose prelude.js takes the parts the others leave. */
export const MODULE_PRELUDE = ['time.js', 'crypto.js', 'blob.js', 'module-work.js', 'fetch.js', 'auth.js', 'store.js', 'storage.js', 'reply.js', 'errors.js', 'prelude.js'].map(f => 'js/src/' + f);
/** `module-prelude.js`'s text, from the repository at `root`. */
export const modulePrelude = root => MODULE_PRELUDE.map(f => readFileSync(resolve(root, f), 'utf8')).join('\n');

/** The entry modules' static sources, for build invalidation. */
export function hostModuleSources(root, entries = HOST_ENTRIES.map(name => 'host/web/' + name)) {
  const pending = [...entries];
  const seen = new Set();
  const parser = new Bun.Transpiler({ loader: 'js' });
  while (pending.length) {
    const file = pending.pop();
    if (seen.has(file)) continue;
    seen.add(file);
    for (const request of parser.scanImports(readFileSync(resolve(root, file), 'utf8'))) {
      if (request.kind === 'import-statement') pending.push(relative(root, resolve(root, dirname(file), request.path)));
    }
  }
  return [...seen];
}

/** The data module realm's glue, `module-glue.js`, as one file at `file`. Its storage, filesystem and documents
 * adapters stay shared modules: Rust requests import them too, and must share the same filesystem mutation queues,
 * and the pickers' handles live in the page's one documents-glue.js. Only a release gates its sources: a development
 * build admits agent mode, so a drive keeps its seed and its scratch store (LLP 1069.007 D2). */
export async function bundleModuleGlue(root, file, { production, minify = true }) {
  const { rolldown } = await import('rolldown'), { gateAgent } = production ? await import('./agent-gate.mjs') : {};
  const bundle = await rolldown({ input: resolve(root, 'host/web/module-glue.js'), platform: 'browser', tsconfig: false,
    external: ['./storage-fs.js', './storage-sqlite.js', './documents-glue.js'],
    plugins: production ? [{ name: 'agent-gate', transform: (code, id) => ({ code: gateAgent(code, id) }) }] : [] });
  try { await bundle.write({ file, format: 'es', minify }); }
  finally { await bundle.close(); }
}

/** Bundle one host entry; the wasm glue keeps navigation as its other shipped module. `unused`: the navigation
 * behaviours the page leaves out (navigation.flag; LLP 1047.002 D2.1). */
export async function bundleHostModule(root, name, { grants = false, production = false, unused = [], packageViews = false, hrefBase = '/', releaseState = null } = {}) {
  const web = resolve(root, 'host/web');
  const externals = name === 'glue.js' ? ['navigation.js'] : name === 'gpu-glue.js' ? ['gpu-jobs.js', 'picker-glue.js'] : grants ? ['grant-admission.js'] : [];
  const { rolldown } = await import('rolldown'), { gateAgent } = production ? await import('./agent-gate.mjs') : {};
  const bundle = await rolldown({
    input: resolve(web, name),
    tsconfig: false,
    transform: { define: { HAS_PACKAGE_VIEWS: String(Boolean(packageViews)), PACKAGE_VIEW_OWNERS: JSON.stringify(packageViews || {}), EXACT_HREF_BASE: JSON.stringify(hrefBase), EXACT_RELEASE_STATE: JSON.stringify(releaseState) } },
    treeshake: name === 'gpu-glue.js' || name === 'gpu-modules.js',
    optimization: { inlineConst: false },
    plugins: [{
      name: 'host-module-boundary',
      transform(code, id) {
        if (id.endsWith('/host/web/navigation/routes.js')) code = writeFalse(code, 'host/web/navigation/routes.js', unused.filter(k => k !== 'SCROLL_LOCK'));
        if (id.endsWith('/host/web/navigation/scroll.js') && unused.includes('SCROLL_LOCK')) code = writeFalse(code, 'host/web/navigation/scroll.js', ['SCROLL_LOCK']);
        return production ? gateAgent(code, id) : code;
      },
      resolveId(source, importer) {
        if (!importer) return;
        const hit = externals.find(file => resolve(dirname(importer), source) === resolve(web, file));
        if (hit) return { id: './' + hit, external: true };
      },
    }],
  });
  try {
    const { output } = await bundle.generate({ format: 'es', comments: false });
    if (output.length !== 1) throw new Error(`${name}: expected one host module, got ${output.length}`);
    return output[0].code;
  } finally {
    await bundle.close();
  }
}

/** Build the host files consumed by the wasm build, servers and bare-plan fixtures. */
export async function buildHostGlue(root, { production = false, packageViews = false, out = resolve(root, 'target/web-host'), releaseState = null } = {}) {
  mkdirSync(out, { recursive: true });
  const stage = mkdtempSync(resolve(out, '.build-'));
  try {
    for (const name of HOST_ENTRIES) {
      writeFileSync(resolve(stage, name), await bundleHostModule(root, name, { production, packageViews, releaseState }));
    }
    // The shipped grant-admission.js asks navigation.js for every name: one it lacks unlinks each importer at run time.
    const names = Object.keys(await import(resolve(root, 'host/web/grant-admission.js')));
    const navigation = new Set(new Bun.Transpiler({ loader: 'js' }).scan(readFileSync(resolve(stage, 'navigation.js'), 'utf8')).exports);
    const missing = names.filter(name => !navigation.has(name));
    if (missing.length) throw new Error(`host/web/grant-admission.js exports ${missing.join(', ')}, which navigation.js does not re-export`);
    writeFileSync(resolve(stage, 'grant-admission.js'), `export { ${names.join(', ')} } from './navigation.js';\n`);
    writeFileSync(resolve(stage, 'module-prelude.js'), modulePrelude(root));
    // Readers may already have a published module open while another build finishes.
    for (const name of BUILT_HOST_FILES) {
      renameSync(resolve(stage, name), resolve(out, name));
    }
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
}

/** Specialize the staged runtime's URL boundaries for a non-root `siteBase` (`/sub/`). */
export function applySiteBase(gen, here, siteBase, runtime, io = null) {
  const read = io ? f => io.read(f) : f => readFileSync(resolve(gen, f), 'utf8');
  const write = io ? (f, s) => io.write(f, s) : (f, s) => writeFileSync(resolve(gen, f), s);
  write('site.js', readFileSync(resolve(here, 'site.js'), 'utf8').replace('__EXACT_SITE_BASE__', JSON.stringify(siteBase)));
  runtime.push('site.js');
  const edits = [
    ['rt.js', "export { animationClocks, launchVisits } from './navigation.js';", `export { animationClocks } from './navigation.js';
import { launchVisits as browserVisits } from './navigation.js';
import { appLocation } from './site.js'; export const launchVisits = () => browserVisits().map(appLocation);`],
    ['rt.js', 'export const launchLocation = pageLocation;', 'export const launchLocation = () => appLocation(pageLocation());'],
    ['router.js', 'import { canonical, fragmentOf,', 'import { fragmentOf,'],
    ['document.js', 'import { canonical } from "./route-pattern.js";', 'import { appLocation, siteCanonical as canonical } from "./site.js";'],
    ['router.js', 'export { canonical };', `import { canonical, appLocation, siteLocation } from './site.js';
export { canonical };`],
    ['router.js', 'let at = browserLocation();', 'let at = appLocation(browserLocation());'],
    ['router.js', 'index = matchPattern(Routes, url, (name, value) => { params[Names.indexOf(name)] = value; });', 'index = url.startsWith("/") ? matchPattern(Routes, url, (name, value) => { params[Names.indexOf(name)] = value; }) : -1;'],
    ['document.js', 'projectRoots(history, dispatchNavigation, say, After, hostBack, hostGo, routeMatches, canonical);',
      'projectRoots(history, (location, traversal) => dispatchNavigation(appLocation(location), traversal), say, After, hostBack, hostGo && ((location, traversal) => hostGo(appLocation(location), traversal)), routeMatches && (href => routeMatches(appLocation(href))), canonical);'],
    ['router.js', 'url: top[5] ? `${top[2]}#${top[5]}` : top[2]', 'url: siteLocation(top[5] ? `${top[2]}#${top[5]}` : top[2])'],
    ['router.js', '[e[0], e[2]]', '[e[0], siteLocation(e[2])]'],
    ['router.js', 'e && [e[0], e[5] ? `${e[2]}#${e[5]}` : e[2]]', 'e && [e[0], siteLocation(e[5] ? `${e[2]}#${e[5]}` : e[2])]'],
    ['router.js', 'const url = t && canonical(t.url)', 'const url = t && canonical(appLocation(t.url))'],
    ['router.js', '[...t.beneath.slice(held), [t.visit, url]]', '[...t.beneath.slice(held).map(([id, u]) => [id, u == null ? u : appLocation(u)]), [t.visit, url]]'],
    ['router.js', 'map(d => [d.url, d.tab])', 'map(d => [siteLocation(d.url), d.tab])'],
    ['router.js', 'const mapLaunched = list => list;', 'const mapLaunched = list => list?.map(e => e && { ...e, url: siteLocation(e.url), under: e.under.map(siteLocation) });'],
    ['router.js', 'projected(top[0], top[5] ? `${top[2]}#${top[5]}` : top[2])', 'projected(top[0], siteLocation(top[5] ? `${top[2]}#${top[5]}` : top[2]))'],
    ['router.js', 'sampleBefore(top_(r)[0], top_(r)[2])', 'sampleBefore(top_(r)[0], siteLocation(top_(r)[2]))'],
    ['router.js', 'linkDestination(a, shown[2])', 'linkDestination(a, siteLocation(shown[2]))'],
    // EXACT: a link asks `follows` at both of its entries, the router's click listener and navigation/routes.js through
    // `projectRoots` (router.js passes it as `routeMatches`), each with the page's address.
    ['router.js', '!follows(to, shown?.[2])', '!follows(appLocation(to), shown?.[2])'],
    ['router.js', 'canonical(stripShareIdParam(to)) === shown?.[2]', 'canonical(stripShareIdParam(appLocation(to))) === shown?.[2]'],
    ['router.js', 'const target = to + url.hash;', 'const target = appLocation(to + url.hash);'],
    ['elements.js', readFileSync(resolve(here, 'elements.js'), 'utf8').match(/let Release;[\s\S]*? : v;/)[0], `export { siteAsset as releaseAsset } from './site.js';`],
    ['document.js', 'const MOUNTED = null;', `import { siteHref as MOUNTED } from './site.js';`],
  ];
  for (const [file, from, to] of edits) {
    const source = read(file);
    if (!source.includes(from)) throw new Error(`${file} has no URL boundary to mount: ${from}`);
    write(file, source.replace(from, to));
  }
}
