// Stand-ins for the JS runtime's modules a test does not load. Each exports every name the test's real modules take
// from it, read from their source, so a name the runtime comes to import cannot leave a stand-in short ("export
// 'svgGeometry' not found") and fail every test in the file.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import '../../../scripts/installed.mjs';
import { parseSync } from 'rolldown/utils';
import { localImports } from '../../web-js/glue.mjs';
import { walkPattern } from './free-references.mjs';

const WEB_JS = resolve(import.meta.dirname, '../../web-js');
const WEB = resolve(WEB_JS, '../web');
const SIBLING = /^\.\/([\w-]+\.js)$/;
// These pure helpers keep their promise and cache contracts even beside inert modules.
export const ALWAYS_REAL = ['load-once.js'];
// Pure zero-dependency JS runtime helpers that staged runtime modules require to run for real.
const RUNTIME_ALWAYS_REAL = new Set(['yield.js', 'read-mask.js', 'commit-phase.js']);
// URL helpers bundled into navigation.js in builds (glue.mjs `localImports`).
const NAVIGATION_URL_HELPERS = new Set([
  'authoredHref', 'canonical', 'cleanURL', 'dec', 'enc', 'fragmentOf', 'htmlAnchor', 'leavesApp', 'linkDestination',
  'linkHref', 'locationOf', 'mountedHref', 'refreshLinkHref', 'refreshLinkHrefs', 'withBase', 'writeLinkHref',
]);

export const hostHelperSource = file => readFileSync(resolve(WEB, file), 'utf8');

/** The pure host helpers beside a manually copied runtime. */
export function stageHostHelpers(dir) {
  for (const file of ALWAYS_REAL) writeFileSync(resolve(dir, file), hostHelperSource(file));
}
// An app's Rust module for a test that stubs its instance: the module with no sections, which rust-data.js's `install`
// compiles and finds no import in, and a loader of it with an empty bind plan.
export const EMPTY_WASM = Uint8Array.of(0, 0x61, 0x73, 0x6d, 1, 0, 0, 0);
export const loadEmpty = async path => path.endsWith('.wasm') ? EMPTY_WASM : new ArrayBuffer(0);
// Names whose do-nothing function would break their caller: `router.js` spreads `launchVisits()`'s list, and
// mount.js iterates `checkpointFaults()`'s.
const VALUES = { 'navigation.js': { launchVisits: '() => []' }, 'faults.js': { checkpointFaults: '() => []', takeSourceFault: '() => null', takeSourceAnswer: '() => null' } };

/** `file` of host/web-js as a stage holds it: its imports of the web host's modules (`../web/…`) point beside it, where
 * the stage puts each as it does a sibling, real or a stand-in. A module that only forwards the web host's module of
 * its own name is that module, as the build copies it. */
export function runtimeSource(file) {
  if (ALWAYS_REAL.includes(file)) return hostHelperSource(file);
  const source = readFileSync(resolve(WEB_JS, file), 'utf8');
  const forwarded = new RegExp(`^export \\* from (['"])\\.\\./web/${file}\\1;?$`).test(source.trim());
  return localImports(forwarded ? readFileSync(resolve(WEB, file), 'utf8') : source);
}

const identName = node => node?.name ?? node?.value;

function resolveModuleFile(file) {
  const inJs = resolve(WEB_JS, file);
  if (existsSync(inJs)) {
    const source = readFileSync(inJs, 'utf8');
    const forwarded = new RegExp(`^export \\* from (['"])\\.\\./web/${file}\\1;?$`).test(source.trim());
    return forwarded ? resolve(WEB, file) : inJs;
  }
  const inWeb = resolve(WEB, file);
  return existsSync(inWeb) ? inWeb : null;
}

function exportedFromPath(path, seen = new Set()) {
  const names = new Set();
  let hasDefault = false;
  if (!path || seen.has(path) || !existsSync(path)) return { names, hasDefault };
  seen.add(path);
  const body = parseSync(path, readFileSync(path, 'utf8')).program.body;
  for (const entry of body) {
    if (entry.type === 'ExportDefaultDeclaration') {
      hasDefault = true;
    } else if (entry.type === 'ExportNamedDeclaration') {
      if (entry.declaration) {
        const decl = entry.declaration;
        if ((decl.type === 'FunctionDeclaration' || decl.type === 'ClassDeclaration') && decl.id) names.add(decl.id.name);
        else if (decl.type === 'VariableDeclaration') for (const d of decl.declarations) walkPattern(d.id, n => names.add(n));
      }
      for (const s of entry.specifiers ?? []) {
        const exp = identName(s.exported);
        if (exp === 'default') hasDefault = true;
        else if (exp) names.add(exp);
      }
    } else if (entry.type === 'ExportAllDeclaration') {
      if (entry.exported) {
        const exp = identName(entry.exported);
        if (exp === 'default') hasDefault = true;
        else if (exp) names.add(exp);
      } else if (entry.source?.value?.startsWith('.')) {
        const target = resolve(dirname(path), entry.source.value);
        for (const n of exportedFromPath(target, seen).names) names.add(n);
      }
    }
  }
  return { names, hasDefault };
}

function parsedBindings(file) {
  const bindings = [], sideEffects = [];
  const body = parseSync(file, runtimeSource(file)).program.body;
  for (const entry of body) {
    const match = entry.source?.value && SIBLING.exec(entry.source.value);
    if (!match) continue;
    const from = match[1];
    if (entry.type === 'ImportDeclaration') {
      if (!entry.specifiers.length) {
        sideEffects.push(from);
        continue;
      }
      for (const s of entry.specifiers) {
        if (s.type === 'ImportSpecifier') bindings.push({ name: identName(s.imported), local: s.local.name, from });
        else if (s.type === 'ImportDefaultSpecifier') bindings.push({ name: 'default', local: s.local.name, from });
        else if (s.type === 'ImportNamespaceSpecifier') bindings.push({ name: '*', local: s.local.name, from });
      }
    } else if (entry.type === 'ExportNamedDeclaration') {
      for (const s of entry.specifiers ?? []) bindings.push({ name: identName(s.local), local: null, from });
    } else if (entry.type === 'ExportAllDeclaration') {
      bindings.push({ name: '*', local: null, from, namespace: Boolean(entry.exported) });
    }
  }
  return { bindings, sideEffects };
}

/** Each binding `file` of host/web-js imports or re-exports from a sibling module: the name the module exports
 * (`'default'` for a default import, `'*'` for `export *` or a namespace import), the name `file` binds it to
 * (null for a re-export, which binds none), and the module. */
export function imports(file) {
  return parsedBindings(file).bindings;
}

/** Each module the `real` files of host/web-js import from and `real` does not hold, as a stand-in's source;
 * ALWAYS_REAL keeps its implementation. A name
 * is a function that does nothing, so a class can extend it too (rt.js extends shape.js's `Refusal`); `given` maps a
 * module to names whose values it states as source text, exported whether or not `real` imports them. */
export function standIns(real, given = {}) {
  const taken = new Map(Object.keys(given).map(file => [file, new Set()]));
  const ensure = file => {
    let set = taken.get(file);
    if (!set) taken.set(file, set = new Set());
    return set;
  };
  for (const file of real) {
    const { bindings, sideEffects } = parsedBindings(file);
    for (const { name, local, from, namespace } of bindings) {
      if (real.includes(from)) continue;
      const set = ensure(from);
      if (name === '*') {
        const mod = exportedFromPath(resolveModuleFile(from));
        for (const n of mod.names) set.add(n);
        if ((local !== null || namespace) && mod.hasDefault) set.add('default');
      } else {
        set.add(name);
      }
    }
    // A module imported for its side effects alone (native.js's `import './native-glue.js'`): an empty stand-in.
    for (const from of sideEffects) if (!real.includes(from)) ensure(from);
  }
  let needsUrls = false;
  const sources = new Map([...taken].map(([file, names]) => {
    if (RUNTIME_ALWAYS_REAL.has(file) && !(file in given)) return [file, runtimeSource(file)];
    const stated = { ...VALUES[file], ...given[file] };
    const lines = Object.entries(stated).map(([n, value]) => n === 'default' ? `export default ${value};` : `export const ${n} = ${value};`);
    const urls = file === 'navigation.js' ? [...names].filter(n => !(n in stated) && NAVIGATION_URL_HELPERS.has(n)) : [];
    if (urls.length) {
      needsUrls = true;
      lines.push(`export { ${urls.join(', ')} } from './navigation-urls.js';`);
    }
    for (const n of names) {
      if (n in stated || (file === 'navigation.js' && NAVIGATION_URL_HELPERS.has(n))) continue;
      lines.push(n === 'default' ? 'export default function () {}' : `export function ${n}() {}`);
    }
    return [file, lines.join('\n')];
  }));
  for (const file of ALWAYS_REAL) sources.set(file, hostHelperSource(file));
  if (needsUrls) sources.set('navigation-urls.js', hostHelperSource('navigation/urls.js'));
  return sources;
}

/** The `real` files of host/web-js in `dir`, each as `runtimeSource` gives it, beside stand-ins for what they import
 * and what the files `own` import, which the caller writes itself. */
export function stageRuntime(dir, real, given = {}, own = []) {
  for (const [file, source] of standIns([...real, ...own], given)) writeFileSync(resolve(dir, file), source);
  for (const file of real) writeFileSync(resolve(dir, file), runtimeSource(file));
}
