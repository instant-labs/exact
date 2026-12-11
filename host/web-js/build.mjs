import { bundledAsset, grantWords, trimGrant, knownFolderPath, timeoutRefusal, keepaliveRefusal } from '../web/grant-admission.js';
import { asyncContext, bundleOptions, lowered, webImplementations } from '../../js/bake/src/typescript.mjs';
import { webPackageEntries } from '../../js/bake/src/package-config.mjs';
import { buildPageFiles, renderEntryPages, writeCrawlerFiles } from '../web/crawl.mjs';
import { launchModules, moduleRoster } from '../../scripts/launch-modules.mjs';
import { WEB_AUTH_CALLBACK, authCallbackPath } from '../../scripts/links.mjs';
import { cargoEnvironment, checkModuleRoster, hatchWords, injectedProfiles, moduleDirectory, readManifest, resolveApp, webAppManifest, webToolchainEnv } from '../../scripts/app.mjs';
import { webRendererHost, rustDataOf } from '../../scripts/app-shells.mjs';
import { namesApp } from '../../scripts/variants.mjs';
import { runnerOwnedSource } from '../../scripts/source-compat.mjs';
import { webIconLinks, webThemeColors } from '../../scripts/app-icons.mjs';
import { webAudioSession, webCspFile, webHead } from '../../scripts/web-head.mjs';
import { installedFileDependencies } from '../../scripts/file-dependencies.mjs';
// The web build's JS target: `bun host/web-js/build.mjs <app> [--plan <baked app.plan>] [--out <dir>]`.
// exact-web-js compiles the Contract or a baked plan with build-time answers to app.js and app.css.
// Rolldown bundles the interactive entry with the runtime. The shell includes the host’s base sheet,
// the app’s static classes and module preloads, so a served page fetches its entry as the document streams.
// Rust data can load after first pixel, and the agent adapter loads only under `?agent`.
import { spawn, spawnSync } from 'node:child_process';
import { sourceDateEpoch, sourceProvenance } from '../../scripts/install-page.mjs';
import { createHash } from 'node:crypto';
import { appendFileSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, isAbsolute, posix, relative, resolve, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { brotliCompressSync, constants } from 'node:zlib';
import '../../scripts/installed.mjs';
import { transformSync, parseSync, Visitor } from 'rolldown/utils';
import { copyGpuCache } from './gpu-cache.mjs';
import { deferredViewsPlugin, writeDeferredViews } from './defer-split.mjs';
import { absent, analyze, planRules, rootOf, tokens as pageTokens, written } from './page-style.mjs';
import { writers } from './writers.mjs';
import { namesFetchOptions } from './stream-names.mjs';
import { applySiteBase, bindRuntimeConstants, bundleHostModule, chunkPreparation, copyBytes, developmentSecretPrefix, developmentStatePrefix, leftOut, localImports, mainBootWaits, NOOP_THEME_COLOR, releaseAuthReturnKey, releaseSecretPrefix, releaseStatePrefix, stageHostGlue, startPreloads, themeColorInert, warmChunks, writeFalse } from './glue.mjs';
import { gateAgent } from './agent-gate.mjs';
import { collectMediaAssetHashes, contentName, contentNames, createAssetHasher, deferredChunks, emitBakedMarkdown, inlineScript, languageHead, noopAssetHasher, reachableChunks, rewriteCssAssets, rewriteHtmlHrefAssets, rewriteManifestAssets, rewriteSoundTable, runtimeManualChunks, splitLanguages } from './content-names.mjs';
import { targetsWeb } from '../../scripts/app-cli.mjs';
import { bakeRustPlan, buildEditor, buildFlow, buildMarkdown, buildModule, buildMotion, stageBakePlans, moduleSources, undeclaredRustData, fresh, recordFrameAssets, frameAnswer, frameFixture, frameURL, leafTaken, givenModule, moduleGrants, moduleHostImports, mountResolver, prepareWebSources, resolveTypeScriptMounts, stageTypeScript, webCompiler, inspectHooked, withInspectHooks, withoutDev, withRuntimeStamp, sizeWarning, entrySizeReport } from './module.mjs';
import { developmentStore, developmentStoreName } from '../../scripts/agent-launch.mjs';
import { invalidatePackageOriginCache, productionManifestImports, settingLines } from '../../js/bake/src/__exact_env.mjs';
import { createBuildCache, createVirtualGen, readHostText } from './build-cache.mjs';
import { colorSchemeMeta, interfaceStyle, launchBackground, launchSplash, schemeHead, withInterfaceStyle, withLook } from '../web/look.mjs';
import { assetNames, packageStaticTrees } from '../web/serve.mjs';
import { servedAssetNames } from './dev-gallery.mjs';
import { writeStream } from '../../scripts/paths.mjs';
import { prepareWebOutput, requireWebInputs, requireWebOutput, resolveOutputParent, siteSourceMap, webBuildPath, webPathArgument } from '../../scripts/web-build.mjs';
const here = dirname(fileURLToPath(import.meta.url)), root = resolve(here, '../..');
let importNonce = 0;
export class BuildExit extends Error { constructor(code = 0) { super(); this.code = code; } }
export async function runBuild(args = process.argv.slice(2), runtimeCtx = {}) {
let scratchOut = null;
const cleanScratch = () => { if (scratchOut) { rmSync(scratchOut, { recursive: true, force: true }); scratchOut = null; } }, exit = (code = 0) => { cleanScratch(); throw new BuildExit(code); };
const flushOut = (stream, text) => !text?.length ? Promise.resolve() : runtimeCtx.inProcess ? (stream.write(text), Promise.resolve()) : writeStream(stream, text);
const outLine = (text) => flushOut(process.stdout, `${text}\n`), errLine = (text) => flushOut(process.stderr, `${text}\n`);
const fail = async (text, code = 1) => { await errLine(text); exit(code); };
invalidatePackageOriginCache();
const buildCache = runtimeCtx.cache ?? createBuildCache(root, process.env);
const cachedHost = (name, opts) => buildCache.bundleHostModule(name, opts, () => bundleHostModule(root, name, opts));
// As with EXACT_APP_DIR, the app's path leaves its build products outside the source directory.
const given = args[0] && /[\\/]|^\.\.?$/.test(args[0]) ? resolve(args[0]) : null;
if (given) process.env.EXACT_APP_DIR = given;
const app = given ? basename(given) : args[0];
const buildEpoch = sourceDateEpoch(process.env);
const opt = (name) => { const i = args.indexOf(name); return i < 0 ? null : args[i + 1]; };
if (!app) await fail('usage: bun host/web-js/build.mjs <app> [--plan <app.plan> | --contract <file> | --frame <file>] [--out <dir>] [--inline] [--profile] [--sizes [--json]] [--render rust|js|none] [--page-sources skip] [--check [--native]]', 2);
const callerCwd = process.cwd();
const appDir = process.env.EXACT_APP_DIR ? resolve(process.env.EXACT_APP_DIR) : resolve(root, 'apps', app);
const pathOption = (flag, base = callerCwd) => webPathArgument(args, base, flag);
// `--frame` names a file inside the owning app (docs/contract-for-agents.md); the other path flags resolve from the caller.
const inputFlags = { '--plan': pathOption('--plan'), '--contract': pathOption('--contract'), '--data': pathOption('--data'), '--frame': pathOption('--frame', appDir) };
const planPath = inputFlags['--plan']?.path, contractPath = inputFlags['--contract']?.path;
const dataPath = inputFlags['--data']?.path, frame = inputFlags['--frame']?.path;
const defaultOut = frame ? resolve('/tmp/exact-web-js-frames', createHash('sha256').update(frame).digest('hex')) : `/tmp/exact-web-js-dist/${app}`;
const rawOutput = pathOption('--out') ?? webBuildPath(callerCwd, defaultOut), output = { arg: rawOutput.arg, path: resolveOutputParent(rawOutput.path) }, out = output.path;
requireWebOutput(output, inputFlags);
// Before anything reads a package: the dev loop runs this build directly, not through resolveApp (#115).
try { installedFileDependencies(appDir); } catch (error) { await fail(`error: ${error.message}`, 1); }
const manifest = readManifest(appDir, app);
const prepare = chunkPreparation(manifest.host?.web);
const servedFrame = frame && args.includes('--serve-frame');
const siteBase = servedFrame ? frameURL(basename(frame, '.contract')) + '/' : manifest.host?.web?.base ?? "/";
if (siteBase !== "/" && planPath) throw new Error("host.web.base: native update bakes require /; build the standalone JS site without --plan");
// Bun's runtime transpiler cache keys a module by its text and keeps the
// imports this build's mount resolver gives it (below), so the same file at
// another place (a second checkout, a moved mount) would resolve back into
// the first. A build through mounts runs without that cache: it starts again
// that way before it touches anything.
if (process.env.BUN_RUNTIME_TRANSPILER_CACHE_PATH !== '0') {
  const mounts = manifest.typescript?.sources ?? {};
  if (Object.keys(mounts).length) {
    const again = spawnSync(process.execPath, [resolve(here, 'build.mjs'), ...args], { stdio: 'inherit', env: { ...process.env, BUN_RUNTIME_TRANSPILER_CACHE_PATH: '0' } });
    exit(again.status ?? 1);
  }
}
// Delivery supplies a plan to carry the bake's origin files and head links into the release (LLP 1071 §7).
// A standalone release compiles the app's own Contract and writes its web manifest (LLP 1153 D3.6).
const production = args.includes('--production');
// What this build is, for exactDelivery(): the version the build names, and whether it is a production one (`--production`).
const version = { version: process.env.EXACT_VERSION ?? '', buildNumber: process.env.EXACT_BUILD_NUMBER ?? '', production };
if (frame && (production || planPath || contractPath || dataPath)) await fail('--frame takes one app-owned Contract file for a development build', 2);
const profile = args.includes('--profile') || process.env.EXACT_TRACE === '1';
const sizes = args.includes('--sizes');
const sizesJson = sizes && args.includes('--json');
// `--dev` (host/web-js/dev.mjs) links the typed state checkpoint hooks.
const devReload = args.includes('--dev') || !!servedFrame;
if (production && devReload) await fail('--production and --dev are mutually exclusive', 2);
if (production && (process.env.EXACT_UPDATE_TRUST ?? 'production') !== 'production') await fail(`--production builds under EXACT_UPDATE_TRUST=production, not ${process.env.EXACT_UPDATE_TRUST}`, 2);
if (production) process.env.EXACT_UPDATE_TRUST = 'production';
// `--check` (`exact.mjs contract build app.contract`): this target's compile of the plan and app.ts's type check, saying nothing else.
const checkOnly = args.includes('--check');
// `--native`, with `--check`: the check of a plan the web does not build (a widget's, a terminal's), the one an app the
// web does not ship gets.
if (args.includes('--native') && !checkOnly) await fail('--native requires --check', 2);
// The wrapper's --check compiles the plan to select artifacts, without building them or checking TypeScript.
const prerequisitesOnly = args.includes('--prerequisites');
const revision = production ? null : runtimeCtx.provenance ? Promise.resolve(runtimeCtx.provenance) : sourceProvenance(appDir);
requireWebInputs(inputFlags);
const workOut = prepareWebOutput(output, inputFlags, { checkOnly: checkOnly || prerequisitesOnly }), gen = resolve(workOut, '.gen');
if (workOut !== out) { scratchOut = workOut; process.once('exit', cleanScratch); }
mkdirSync(gen);
const planFile = resolve(gen, 'app.plan'), input = planPath ? planFile : contractPath ?? resolve(appDir, 'app.contract');
const manifestNotes = [];
// The selected variant's name and icons (LLP 1030.008 D9); its development store is its own.
const selected = manifest.variants ? readManifest(appDir, app) : manifest, resolvedAppId = opt('--resolved-app-id') ?? selected.app.id, runtimeAppId = production ? selected.app.id : resolvedAppId;
const webManifest = webAppManifest(selected, selected.app?.name ?? selected.name, manifestNotes, appDir);
if (manifestNotes.length) await flushOut(process.stdout, `${manifestNotes.join('\n')}\n`);
// Rust data: the app's own module (`rust.module`), or a module generated
// from the source app.json's `rust.data` names (host/web-js/module.mjs).
const rustData = rustDataOf(manifest);
const rust = !!manifest.rust?.module || !!rustData;
const undeclared = !rust && undeclaredRustData(app, appDir, manifest);
if (undeclared) await fail(undeclared, 1);
// A Rust worker is native only (LLP 1027.002 §7): on the web the Rust source runs inline, and the build says so.
if (rust && (process.env.EXACT_RUST_PLACEMENT ?? manifest.rust?.platforms?.web?.placement ?? manifest.rust?.placement) === 'worker') {
  await errLine(`warning: ${appDir}: rust.placement worker runs inline on web: a Rust worker is native only (LLP 1027.002 §7)`);
}
// A TypeScript source (`app.ts`) runs in the page, bundled with it; beside a
// Rust one (LLP 1027.002), the Rust module answers what it owns and the
// TypeScript module the rest (ts-data.js, rust-data.js). A synthetic plan
// over another app's sources (`--data`) asks the Rust module only.
const ts = existsSync(resolve(appDir, 'app.ts')) && !(rust && dataPath); if (!ts && !existsSync(resolve(appDir, 'app.ts'))) rmSync(resolve(appDir, '.exact/typescript-inputs.json'), { force: true });
const fixture = frameFixture(appDir, frame);
if (fixture && !ts) await fail(`error: ${fixture} supplies TypeScript answers and needs the app's app.ts`, 1);
const appTypes = ts && (frame || (contractPath && !planPath && !dataPath && input !== resolve(appDir, 'app.contract')));
const mixed = rust && ts;
// The manifest's `typescript.sources` mounts (js/bake/src/lib.rs `mounts`):
// `./<name>/…` from the app's own modules resolves into that directory in
// every load this build makes (the module read below, the server and page
// bundles), as the type check's capture lays it out.
// Resolve relative mounts from app.json's directory and name that base when a mount is missing.
let tsMounts;
try { tsMounts = resolveTypeScriptMounts(appDir, manifest); }
catch (e) { await fail(`error: ${e.message}`, 1); }
// A checkout without the Snapback client has no driver for an app to mount.
const snapbackDriver = existsSync(resolve(root, 'snapback4/ts')) ? realpathSync.native(resolve(root, 'snapback4/ts')) : null;
if (tsMounts.some(([, dir]) => dir === snapbackDriver) && !existsSync(resolve(appDir, 'assets/snapback4.wasm'))) {
  await errLine(`warning: the app mounts Snapback's driver, and assets/snapback4.wasm, the device it loads by default, is missing (the page will fail with HTTP 404 for /assets/snapback4.wasm). From the app's directory: node ${resolve(root, 'snapback4/web/build.mjs')} assets/snapback4.wasm`);
}
const within = (path, dir) => path === dir || path.startsWith(dir + sep);
// A classic host script the build copies as it is (`audio-session.js`, `auth-callback.js`), gated in a release as the
// `.gen` loop gates the rest (LLP 1069.007 D2)
const hostCopy = path => production ? gateAgent(readFileSync(resolve(root, path), 'utf8'), basename(path), { sourceType: 'script' }) : readFileSync(resolve(root, path));
const mounted = mountResolver(appDir, tsMounts);
const devLogic = [];
// Native modules (LLP 1024): the app's module artifact, `modules/web/` beside
// the page as `modules/`, with the web host's adapter (native.js).
const pageModuleEntry = resolve(moduleDirectory(appDir, 'web'), 'index.js');
const pageModules = existsSync(pageModuleEntry);
// The page module's container, app and window hatches (LLP 1075.003.000 §3.7, 1075.003.000.001 §2.1): their glue loads
// only for a page module that exports one. Bun’s parser finds the hatch names;
// an `export *` may export one.
const pageSource = pageModules ? readFileSync(pageModuleEntry, 'utf8') : '';
const pageExports = pageModules ? new Bun.Transpiler({ loader: 'js' }).scan(pageSource) : { exports: [], imports: [] };
const containerHatches = pageExports.exports.some(n => ['navigation', 'route', 'routeEnded', 'tabs', 'app', 'appEnded', 'window', 'windowEnded'].includes(n))
  || /\bexport\s*\*\s*from\b/.test(pageSource);
// Package registries declare their surfaces; the primary's are read from its compiled module.
const { gpuModules, webGpuArtifacts, copyShaders, shaderWatchRoots } = await import('../../scripts/app.mjs');
const { gpuView, gpuWorkspaceInputs, unregisteredSurfaces } = await import('../../scripts/app-shells.mjs');
const declaredGpu = gpuModules(manifest, 'web');
let gpuTarget = null;
const appTarget = () => gpuTarget ??= resolveApp(app);
const hasOwnGpu = (existsSync(resolve(appDir, 'gpu/Cargo.toml')) || existsSync(resolve(appDir, 'gpu/src/lib.rs'))) && appTarget().hasGpu;
const hasGpuArtifacts = hasOwnGpu || declaredGpu.length > 0;
const frameGpuCrates = [];
let gpuSurfaces = hasOwnGpu ? null : [];
if (hasGpuArtifacts && prerequisitesOnly) webGpuArtifacts(appTarget(), null, { check: true });
if (hasGpuArtifacts && !checkOnly && !prerequisitesOnly) {
  const target = appTarget(), cache = resolve(target.target, 'web-js-gpu', target.name);
  const crates = [...(hasOwnGpu ? [['gpu', target.crate('gpu')]] : []),
    ...declaredGpu.map(({ name }) => [`gpu/${name}`, target.crate(`gpu-${name}`)])];
  if (servedFrame) frameGpuCrates.push(...crates.map(([, crate]) => crate));
  const gpuInputs = shaderWatchRoots(target).filter(existsSync);
  try {
    for (const module of [...(hasOwnGpu ? [null] : []), ...declaredGpu]) {
      gpuInputs.push(...gpuWorkspaceInputs(gpuView(target, module)));
      if (module?.package) gpuInputs.push(module.declaration, resolve(module.root, module.crate, 'Cargo.lock'));
    }
    const roster = JSON.stringify(crates);
    copyGpuCache(cache, out, {
      fresh: dir => existsSync(resolve(dir, '.modules.json')) && readFileSync(resolve(dir, '.modules.json'), 'utf8') === roster && crates.every(([stem, crate]) => fresh(resolve(dir, `${stem}_bg.wasm`), resolve(target.target, 'wasm32-unknown-unknown/web', `${crate.replace(/-/g, '_')}.d`), gpuInputs)),
      build: stage => {
        const gpu = webGpuArtifacts(target, stage, { cargo: true });
        if (!gpu.built) throw new Error(gpu.note);
        copyShaders(target, resolve(stage, 'shaders'));
        writeFileSync(resolve(stage, '.modules.json'), roster);
      },
    });
    if (hasOwnGpu) {
      const glue = await import(pathToFileURL(resolve(out, 'gpu.js')).href + `?n=${++importNonce}`);
      glue.initSync({ module: readFileSync(resolve(out, 'gpu_bg.wasm')) });
      if (typeof glue.gpu_surfaces !== 'function') throw new Error(`${target.crate('gpu')}: its module exports no gpu_surfaces (exact_gpu::module!)`);
      gpuSurfaces = JSON.parse(glue.gpu_surfaces());
    }
  } catch (error) { await fail(`${app}: ${error.message}`, 1); }
}
gpuSurfaces = [...gpuSurfaces ?? [], ...declaredGpu.flatMap(m => m.surfaces)];
// A Rust module says whether it draws only when it loads. With none, an omitted package surface needs either the
// app's GPU module or app.ts's resolved `draw` export; otherwise the compiler leaves it undrawn (LLP 1153.003 D5.8).
const unregistered = rust ? [] : unregisteredSurfaces(manifest, 'web').filter(name => !gpuSurfaces.includes(name));
// The compiler, run as its built binary when nothing it was built from
// changed (module.mjs `fresh`; `cargo run`'s own check costs ~0.4 s an edit),
// or as the one another checkout of this machine built from these sources.
// Where only Cargo could build it and Rust is missing, said as that, not as a failed check (LLP 1174 D5).
const rustMissing = async (error) => { if (!error.rustMissing) throw error; const lines = []; error.say(undefined, undefined, line => lines.push(`${line}\n`)); await flushOut(process.stderr, lines.join('')); exit(process.exitCode || 1); };
let compiler;
try { compiler = runtimeCtx.compiler ?? webCompiler(checkOnly ? { sayKept() {} } : undefined); } catch (error) { await rustMissing(error); }
let planCosts = ''; // the compiler's line of plan code by component, for the size warning at the end
const webTarget = !args.includes('--native') && targetsWeb(selected, appDir);
const entryArgs = planPath ? ['--entries', resolve(gen, 'entry-plans')] : [];
async function compilePlan(undrawn, source = input, answers = null, writeTypes = appTypes) {
  rmSync(resolve(gen, 'canvas2d.flag'), { force: true });
  const planKey = !sizes ? buildCache.planKey({ compiler, manifest, source, appDir, frame: frame && source === input ? frame : null, writeTypes, production, devReload, checkOnly, webTarget, gpuSurfaces, undrawn, answers }) : null;
  const hit = buildCache.restorePlan(planKey, gen);
  if (hit) {
    if (!checkOnly) { await flushOut(process.stdout, hit.stdout); planCosts = /^ *own plan code by component[^\n]*/m.exec(hit.stdout)?.[0].trim() ?? planCosts; }
    if (hit.stderr && !checkOnly) await flushOut(process.stderr, hit.stderr);
    return;
  }
  const compileArgs = [checkOnly && !webTarget ? 'declarations' : 'js', source, '-o', gen, '--app', appDir, ...entryArgs, ...(frame && source === input ? ['--frame', frame] : []), ...(answers ? ['--answers', answers] : []), ...(writeTypes ? ['--app-types'] : []), ...(production ? [] : ['--sites']), ...(devReload ? ['--dev-reload'] : []), ...(sizes ? ['--sizes'] : [])];
  const gpuStr = (gpuSurfaces ?? []).join(','), undrawnStr = undrawn.join(',');
  let result = runtimeCtx.compileServer ? await runtimeCtx.compileServer.compile(compiler, process.env, compileArgs, { gpuSurfaces: gpuStr, unregisteredSurfaces: undrawnStr }).catch(() => null) : null;
  if (!result) {
    result = spawnSync(compiler.cmd, [...compiler.pre, ...compileArgs], { cwd: root, stdio: ['ignore', 'pipe', 'pipe'], encoding: 'utf8', maxBuffer: 64 << 20, env: { ...compiler.env, EXACT_JS_GPU_SURFACES: gpuStr, EXACT_JS_UNREGISTERED_SURFACES: undrawnStr } });
  }
  if (!checkOnly) { await flushOut(process.stdout, result.stdout ?? ''); planCosts = /^ *own plan code by component[^\n]*/m.exec(result.stdout ?? '')?.[0].trim() ?? planCosts; }
  if (result.stderr && (!checkOnly || result.status !== 0)) await flushOut(process.stderr, result.stderr);
  if (result.status !== 0) exit(result.status ?? 1);
  compiler.done();
  buildCache.savePlan(planKey, { gen, appDir, manifest, stdout: result.stdout ?? '', stderr: result.stderr ?? '' });
}
let stagedBake = null;
if (planPath) try { stagedBake = stageBakePlans(planPath, gen, { production, origin: manifest.app?.origin }); } catch (error) { await fail(error.message, 1); }
await compilePlan(ts ? [] : unregistered);
// The compiler's output is the app's own code (`app.js`, `names.js`), as are the copies made of it, but for a host
// file it writes (`paint.js`); every other file the build puts in `.gen` is the host's
const appFiles = new Set(readdirSync(gen).filter(f => f.endsWith('.js') && !existsSync(resolve(here, f)) && !existsSync(resolve(root, 'host/web', f))));
const leaves = [['markdown', buildMarkdown, 'markdown.wasm'], ['motion', buildMotion, 'motion.wasm'], ['editor', buildEditor, 'markup-editor.wasm'], ['flow', buildFlow, 'textflow.wasm']]
  .filter(([flag]) => existsSync(resolve(gen, `${flag}.flag`)));
if (!checkOnly || prerequisitesOnly || mixed) {
  // Not for a leaf built and fresh, or a tool set's (LLP 1174 D5). A check of a mixed app builds its Rust module.
  if (rust || leaves.some(([flag]) => !leafTaken(flag))) webToolchainEnv(process.env);
  if (prerequisitesOnly) exit(0);
}
// The checked capture of app.ts and what it imports (typecheck, below): the
// page and its server render bundle it, never the app's own directory.
let tsStage = resolve(realpathSync.native(gen), 'typescript'), pageAppTs = resolve(tsStage, fixture ? '__exact_frame.ts' : 'app.ts');
// App generation may create files imported by app.ts: an authored web crate's build script runs first.
try { if (ts) prepareWebSources(appDir, manifest, app); }
catch (e) { await fail(e.message, 1); }
// Stage a production bake's `rust/` directory into `out/rust` once so every read inspects the copy the page ships.
const bakeRust = !checkOnly && production && planPath && existsSync(resolve(gen, 'entry-plans', 'rust')), shippedWasm = resolve(out, 'rust/wasm/app.module.wasm');
if (bakeRust) copyBytes(resolve(gen, 'entry-plans', 'rust'), resolve(out, 'rust'));
let rustModule; const builtModule = () => rustModule ??= (bakeRust && existsSync(shippedWasm) ? shippedWasm : null)
  ?? givenModule(dataPath, planPath && (production ? resolve(gen, 'entry-plans') : dirname(planPath)), production, gen)
  ?? buildModule(app, resolve(gen, 'rust-module'), existsSync(resolve(gen, 'canvas2d.flag')), appDir, { dev: devReload || checkOnly });
// Beside app.ts, RUST_SOURCES (logic/abi/src/sources.rs) are Rust's and the rest are app.ts's (LLP 1153.003 D2);
// read from the module copy directly without a host bake.
let rustSources = null, rustSourcesSha = null;
if (mixed) {
  resolveApp(appDir).rust(); // the workspace an app's own module crate may join, written and its lock checked
  try { const srcWasm = builtModule(); rustSourcesSha = moduleHostImports(srcWasm).sha256; rustSources = await moduleSources(srcWasm, readManifest(appDir, app)); } catch (error) { await fail(`${app}: ${error.message}`, 1); }
  if (!rustSources) await fail(`${app}: its Rust module beside app.ts does not say which sources it answers: add \`exact_logic_abi::export_sources!(<data crate>::RUST_SOURCES);\` to the crate rust.module.package names`, 1);
  const r = spawnSync(compiler.cmd, [...compiler.pre, 'declarations', input.endsWith('.plan') ? input : resolve(gen, 'app.plan'), '-o', gen, '--app', appDir, ...entryArgs, '--rust-sources', JSON.stringify(rustSources), ...(appTypes ? ['--app-types'] : [])], { cwd: root, stdio: ['ignore', 'inherit', 'inherit'], env: compiler.env });
  if (r.status !== 0) exit(r.status ?? 1);
}
// `app.ts` is captured and type-checked as the native bake does it: the
// same configuration and check (js/bake/src/typescript.mjs) over the same
// capture and entry, against this plan's declarations, so an app.ts the web
// builds is one every host builds, refused with the same diagnostics (calc
// F2, calendar F9/F11). The type check drains before Rolldown bundles
// the capture, then both errors report together. The capture is the module's one graph: its
// syntax answers appId and grants (`staticFacts`), its bundle the exports, and the page
// and server bundles replay its resolutions (`replayCaptured`): no app or
// package code runs in this process. Under `--data` (a conformance fixture's synthetic plan over
// another app's sources) it is captured but not checked: against the
// fixture's declarations every source that app answers is unknown.
// The check's errors, then its warnings: what `contract build` and a drive's summary read, warnings after refusals.
const sayWarnings = (warnings) => warnings?.length ? flushOut(process.stderr, `${warnings.join('\n')}\n`) : Promise.resolve();
const captured = ts ? await typecheck(!dataPath).catch(async (error) => {
  await errLine(error.code === 'backend-selection' ? `error [backend-selection]: ${error.message}`
    : `error: ${app}: ${error.message ?? error}`);
  await sayWarnings(error.warnings);
  exit(1);
}) : null;
if (captured?.stageDir) { tsStage = captured.stageDir; pageAppTs = resolve(tsStage, fixture ? '__exact_frame.ts' : 'app.ts'); }
if (checkOnly) {
  const typeError = await captured?.typed;
  if (typeError) await errLine(`${String(typeError.message ?? typeError).trimEnd()}\nerror: ${app}: app.ts failed the type check every host's build runs`);
  await sayWarnings(captured?.warnings);
  exit(typeError ? 1 : 0);
}
// Each setting the app-local modules read, as inlined, and its source (`configure`; LLP 1153 D4).
if (ts) { const lines = settingLines(JSON.parse(readFileSync(resolve(tsStage, '__exact_env.json'), 'utf8'))); if (lines.length) await flushOut(process.stdout, `${lines.join('\n')}\n`); }
// The Contract supplies the types needed to resolve app.ts's exports. Emit from that same plan once those exports
// are known, so re-exports without `draw` leave omitted package surfaces undrawn without recompiling the Contract.
if (ts && unregistered.length && !captured.facts.exported.includes('draw')) {
  await compilePlan(unregistered, planFile);
}
// A page over a Rust module alone shows its first frame before the module loads (`load`, below), so it is emitted
// from the plan with what the module answers now; beside app.ts, Rust-owned `else` rows validate through both providers (expo/exact#3608).
// Keep the unbaked compiled module (`app.server.js`) for server renders so `render=build` and `render=request` execute
// Rust `else` sources and resources live rather than inheriting client-baked 0-arg `initial` answers.
let serverApp = './app.js';
if (rust && !planPath) {
  const baked = await bakeRustPlan({
    app, planFile, gen, out, builtModule, selected, runtimeAppId,
    production, devReload, mixed, rustSources, tsStage, version,
  }).catch(rustMissing);
  if (baked) {
    copyBytes(resolve(gen, 'app.js'), resolve(gen, 'app.server.js'));
    appFiles.add('app.server.js');
    serverApp = './app.server.js';
    await compilePlan([], baked.plan, baked.answers, false);
  }
}
const plan = readFileSync(resolve(gen, 'app.js'), 'utf8'), contentFiles = {};
const planLang = existsSync(resolve(gen, 'lang.txt')) ? readFileSync(resolve(gen, 'lang.txt'), 'utf8').trim() : '';
let parsedPlanCache = null;
const parsedPlan = () => (parsedPlanCache ??= parseSync('app.js', plan));
const languages = plan.includes('strings([[') ? splitLanguages(plan, contentFiles, out, parsedPlan()) : null;
if (!servedFrame) packageStaticTrees(appDir, out, ['assets', 'deck']);
if (ts) for (const { name, path, file } of (await import(resolve(root, 'js/bake/src/typescript.mjs'))).capturedAssets(tsStage)) copyBytes(file, resolve(out, 'assets', name, path));
// The page's web-served files under `assets/`, before any is hashed: what a package's `context.asset` answers from
// (modules.js, LLP 1067.001 D5). A frame serves the app's own as its server reads them, a build every name not dot-prefixed.
const appAssets = [...new Set([...(servedFrame ? servedAssetNames(appDir) : []), ...assetNames(out, ['assets'], name => !name.startsWith('.'))])].map(name => name.slice('assets/'.length));
const assets = servedFrame ? noopAssetHasher() : createAssetHasher(out, contentFiles);
writeFileSync(resolve(out, 'manifest.json'), JSON.stringify(rewriteManifestAssets(webManifest, assets, siteBase), null, 2) + '\n');
const vgen = createVirtualGen(root, here, gen, !buildCache.disabled);
const hostSrc = p => readHostText(p, !buildCache.disabled);
const runtime = ['rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js', 'yield.js', 'read-mask.js', 'commit-phase.js', 'strings.js', 'request-send.js', 'presence-bindings.js', 'rows.js', 'resource-inspection.js', 'rt-link.js', 'generation-reload.js', 'elements.js', 'editor.js', 'live-time.js', 'font-family.js', 'control-font-size.js', 'observers.js', 'grid.js', 'overlay.js', 'roster.js', 'router.js', 'route-pattern.js', 'document-places.js', 'schedule.js', 'each.js', 'timer-waits.js', 'timer-observations.js', 'budget.js', 'shape.js', 'pointer.js', 'document.js', 'document-scroll.js', 'head-tags.js', 'theme-color.js', 'media.js', 'links.js', 'commands.js', 'focus.js', 'backdrop.js', 'persist.js', 'chosen.js', 'modes.js', 'follow.js', 'zoom.js', 'portal.js', 'beat.js', 'regions.js', 'declarations.js', 'said.js', 'held.js', 'uploads.js', 'lower.js'];
if (languages) runtime.push('language-assets.js', 'chosen-language.js', 'fetch-table.js', 'sha256.js');
if (profile) runtime.push('trace.js');
const stageJs = (from, to = from) => vgen.stageJs(from, to);
for (const f of runtime) stageJs((f === 'timer-observations.js' || f === 'sha256.js') ? '../web/' + f : f, f);
if (production) vgen.write('resources.js', vgen.read('resources.js').replace("import { takeSourceFault, takeSourceAnswer } from './faults.js';", 'const takeSourceFault = () => null, takeSourceAnswer = () => null;'));
// Specialize the URL boundaries only. Root builds keep the ordinary runtime's bytes.
if (siteBase !== '/') vgen.applySiteBase(siteBase, runtime);
const mediaHashes = plan.includes('assets/') ? collectMediaAssetHashes(plan, assets, parsedPlan()) : null;
const releasePrefix = production ? releaseStatePrefix(resolvedAppId) : null, releaseSecret = production ? releaseSecretPrefix(resolvedAppId) : null, releaseAuthReturn = production ? releaseAuthReturnKey(resolvedAppId) : null;
vgen.bindConstants([['document.js', 'ORIGIN', manifest.app?.origin], ['elements.js', 'ASSET_HASHES', mediaHashes],
  ['rt.js', 'RELEASE_STATE', releasePrefix], ['rt.js', 'RELEASE_SECRET', releaseSecret]]);
// The live table's runtime is the dev loop's build's alone.
if (!devReload) vgen.write('modes.js', withoutDev(hostSrc(resolve(here, 'modes.js'))));
// Inspect mode's hooks in the runtime are the dev loop's build's alone (module.mjs `withInspectHooks`).
if (devReload) for (const f of inspectHooked) vgen.write(f, withInspectHooks(f, hostSrc(resolve(here, f))));
const planWriters = writers(plan, [], { data: !planPath && Array.isArray(manifest.data) ? manifest.data : null, parsed: parsedPlan() });
// A native module's names and extensions (modules.js, LLP 1133.002 D13), the app's web launch services, and whether
// external code can write inside `#exact-root` (which keeps every plan-gated path live).
const moduleFlag = existsSync(resolve(gen, 'modules.flag')) ? JSON.parse(readFileSync(resolve(gen, 'modules.flag'), 'utf8')) : { extensions: {}, sources: [] };
const launchWeb = launchModules(appDir, manifest, ['web']);
const otherWriter = pageModules ? 'its page module (modules/web/index.js), which hatches go through,'
  : launchWeb.length ? `its launch service ${launchWeb[0].name}`
  : Object.keys(moduleFlag.extensions).length ? `its native module ${Object.keys(moduleFlag.extensions)[0]}'s view` : null;
// A plan with no route rendered at build, per request or cached, nor a not-found one, is only served its shell (serve.rs).
const { planRouteTable } = await import('../web/serve.mjs'), planRoutes = planRouteTable(readFileSync(planFile)), documents = planRoutes.some(r => r.notfound || r.render !== 'client');
const hasLists = !!(otherWriter || plan.includes('import"./list-items.js";') || plan.includes('./list.js')), hasTaskRegions = !!(otherWriter || plan.includes('ownedTasks'));
const hasScrollCommands = !!(otherWriter || hasLists || /\bscroll(?:IntoView|By)\b/.test(plan)), hasFullscreen = !!(otherWriter || /\brequestFullscreen\b/.test(plan));
const hasDocumentScroll = !!(otherWriter || plan.includes('./document-scroll.js')), hasMenuRoles = !!(otherWriter || hasLists || !existsSync(resolve(gen, 'input.flag')) || !readFileSync(resolve(gen, 'input.flag'), 'utf8').split('\n').includes('ROVING'));
const hasDynamicRole = !!(otherWriter || /,"role",|,"(link|combobox)"\)/.test(plan));
const flagFalse = (file, pairs) => { const off = pairs.filter(([, on]) => !on).map(([k]) => k); if (off.length) vgen.write(file, writeFalse(vgen.read(file), `host/web-js/${file}`, off)); };
flagFalse('tree.js', [['GPU_PLACEMENT', hasGpuArtifacts], ['LINK_HREFS', planWriters.writes('a:href')], ['DOCUMENTS', documents], ['LISTS', hasLists], ['STATIC_STYLE', plan.includes('"style":')], ['SCROLL_DOCUMENT', hasDocumentScroll], ['MENU_ROLES', hasMenuRoles], ['DYNAMIC_ROLE', hasDynamicRole]]);
flagFalse('mount.js', [['DOCUMENTS', documents], ['LISTS', hasLists], ['TASK_REGIONS', hasTaskRegions]]);
flagFalse('commands.js', [['MARKUP_EDITOR', !!(otherWriter || existsSync(resolve(gen, 'editor.flag')))]]);
const hasAutofocus = !!(otherWriter || planWriters.writes('a:autofocus')), bootAutofocus = documents && hasAutofocus, earlyFocus = documents && (hasAutofocus || /\bonFocus(?:Within)?\b/.test(plan));
flagFalse('focus.js', [['AUTOFOCUS', hasAutofocus], ['BOOT_AUTOFOCUS', bootAutofocus], ['EARLY_FOCUS', earlyFocus]]);
// Canvas 2D surfaces (a loaded chunk: this runtime's engine over the web host's own replayer) are drawn by the Rust
// data module, or by a TypeScript source's `draw` in the page (ts-draw.js, in the same chunk).
const canvas2d = existsSync(resolve(gen, 'canvas2d.flag'));
// The generated modules name what they import by a path relative to themselves, so the build's output does not
// depend on the directory it was built in.
const fromGen = (path) => `./${relative(realpathSync(gen), path).split(sep).join('/')}`;
// `exactTime`: the runner's reserved source (runner/src/time.rs), answered before the app's, as the web host tells the
// wasm runner (navigation.js). The whole map: its type strings hold braces, so a source sorted before it (`advance`, a
// nested shape) once hid `exactTime` and its app could not boot.
const sources = JSON.parse(plan.match(/export const sources=(\{.*?\});export const wait=/)?.[1] ?? '{}');
// A source a data module answers: not runner-owned, nor a native module's.
const asks = Object.keys(sources).some(name => !runnerOwnedSource(name) && !moduleFlag.sources.includes(name));
// A Rust data module is called only for a source the plan asks or a canvas it draws (rust-data.js `install`), so a
// production page whose plan does neither does not link it, nor the grant parser it would bring (LLP 1047.002 D3).
// A development page links it (LLP 1047 D7).
const rustLinked = rust && (!production || asks || canvas2d);
const hasStoreWrites = !production || ts || rustLinked || !!otherWriter;
const hasToolProvenance = !production || !!otherWriter || plan.includes('./calls.js') || plan.includes('./modules.js');
const hasProvenance = hasToolProvenance || ts || rustLinked || plan.includes('./fetches.js');
flagFalse('rt.js', [['LISTS', hasLists], ['SCROLL_COMMANDS', hasScrollCommands], ['FULLSCREEN_COMMAND', hasFullscreen], ['STORE_WRITES', hasStoreWrites]]);
flagFalse('resources.js', [['STORE_WRITES', hasStoreWrites]]);
flagFalse('clock.js', [['PROVENANCE', hasProvenance], ['TOOL_PROVENANCE', hasToolProvenance]]);
if (themeColorInert({ otherWriter, plan, planCss: readFileSync(resolve(gen, 'app.css'), 'utf8'), planPath, production, stagedBake, manifest, webThemeColors, webHead })) { vgen.write('theme-color.js', NOOP_THEME_COLOR); flagFalse('said.js', [['THEME_COLOR', false]]); flagFalse('document.js', [['THEME_COLOR', false]]); if (!languages && plan.includes('syncThemeColor();')) writeFileSync(resolve(gen, 'app.js'), plan.replace('syncThemeColor();', '')); }
// The arms sheet's host stamp (lower.js, LLP 1071.001 part B): a digest of the runtime array above as copied (the mode
// and inspect transforms included), lower.js's own unstamped source among it; not the files copied after this.
{ const lower = hostSrc(resolve(here, 'lower.js')); vgen.write('lower.js', withRuntimeStamp(lower, runtime.map(f => ({ path: f, text: f === 'lower.js' ? lower : vgen.read(f) })))); }
vgen.stageCopy(resolve(here, 'canvas2d.js'), 'canvas2d.js');
// An image's pictures in the browser's floating window, loaded on first use (commands.js, LLP 1042 §9).
vgen.stageCopy(resolve(here, 'picture-in-picture.js'), 'picture-in-picture.js');
const time = Object.hasOwn(sources, 'exactTime');
// Done once ahead of the first render (mount.js `ahead`): the first `Intl` read, the safe-area probe. `symbolsFirst`: the plan binds an image's source, and `exact.ready` is its first render's wait for symbols.js (image-source.js `first`).
// `pictures`: the plan links an image module. Such a plan's first render takes `ahead`'s task whatever work that has: started in the task that swaps a served page's sheet for the plan's, it would hold the restyle the swap asks for.
const symbolsFirst = plan.includes('export{first}from"./image-source.js"'), pictures = /from"\.\/(symbols|image-pass)\.js"/.test(plan), once = [time && 'reportPlace', /"safeArea[A-Z]/.test(plan) && 'environment'].filter(Boolean);
if (Object.keys(moduleFlag.extensions).length) {
  const entries = webPackageEntries(appDir, moduleFlag.extensions, production, m => console.warn(`${app}: ${m}`));
  for (const [extension, code] of entries) vgen.write(`ext-${extension}.js`, code);
}
// A file input, `saveFile` or `share` (files.js), registered before any press.
const files = existsSync(resolve(gen, 'files.flag'));
// A declared sound or a sound command (sounds.js, LLP 1096 D5): the flag is the plan's table.
const soundTable = existsSync(resolve(gen, 'sounds.flag')) ? rewriteSoundTable(readFileSync(resolve(gen, 'sounds.flag'), 'utf8'), assets) : null;
// `wakelock` on any element (wakelock.js, LLP 1125 D11).
const wakelock = existsSync(resolve(gen, 'wakelock.flag'));
// A node with `draggable` (drag.js, LLP 1094.000 D2, D3).
const drag = existsSync(resolve(gen, 'drag.flag'));
// The kernel's colour roles as the page writes each, which a drag's formatted text names (drag.js, D19).
const dragRoles = drag ? JSON.stringify(JSON.parse(readFileSync(resolve(gen, 'drag.flag'), 'utf8') || '{}').roles ?? {}) : '{}';
// `orientationlock` on any element (orientationlock.js, LLP 1133.029 D7).
const orientationlock = existsSync(resolve(gen, 'orientationlock.flag'));
// A dialog, an alertdialog, a menu or a popover (prompt-glue.js, alert-message.js, menu-rows.js; LLP 1047.002 D1).
const dialogs = existsSync(resolve(gen, 'dialogs.flag'));
async function typecheck(checking) {
  if (fixture && existsSync(resolve(appDir, '__exact_frame.ts'))) throw new Error('__exact_frame.ts is reserved for the preview frame');
  const { configure, check, capturedSources, effectiveGrants, valueExports, CODE_WARNINGS } = await import(resolve(root, 'js/bake/src/typescript.mjs'));
  const libraries = resolve(dirname(fileURLToPath(import.meta.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`))), 'lib');
  const declarations = readFileSync(resolve(gen, 'app.contract.d.ts'), 'utf8');
  // Checks keep declarations in their stage (LLP 1172.010 E11). An ordinary
  // development build of the app's own entry also refreshes the editor's copy. An alternate entry keeps its types in the stage.
  if (checking && !production && !appTypes && process.env.EXACT_WEB_TYPES !== 'private') {
    const beside = resolve(appDir, 'app.contract.d.ts');
    const before = existsSync(beside) ? readFileSync(beside, 'utf8') : null;
    if (before !== declarations) {
      writeFileSync(beside, declarations);
      await errLine(`app.contract.d.ts: ${before === null ? 'written' : 'regenerated, since a source\'s signature changed'} (the types app.ts imports)`);
    }
  }
  const stage = resolve(gen, 'typescript'), output = realpathSync.native(out);
  const answerType = appTypes ? readFileSync(resolve(gen, 'entry-answer.ts'), 'utf8') : "import type { TypeScriptAnswer } from './app.contract.d.ts';";
  const tsCacheKey = buildCache.typecheckKey({ appDir, manifest, tsMounts, output, fixture, declarations, answerType, checking, production, runtimeAppId, target: checkOnly && !webTarget ? null : 'web', appTypes, devReload, libraries });
  const tsHit = buildCache.restoreTypecheck(tsCacheKey, { tsStage, gen, devReload, appDir, copyFull: mixed || !devReload, checkOnly });
  if (tsHit) return tsHit;
  const real = stageTypeScript(appDir, stage, { manifest, mounts: tsMounts, output, fixture, declarations, target: checkOnly && !webTarget ? null : 'web', privateInputs: !!appTypes });
  // The bake's optional data exports (js/bake/src/lib.rs `OPTIONAL_ENTRY`).
  // The web host supplies its own Canvas 2D seam.
  const optional = "import type { Overlay } from './app.contract.d.ts';\ntype Optional<K extends string> = K extends keyof typeof app ? (typeof app)[K] : undefined;\nexport const overlay: Overlay | undefined = (app as { overlay?: unknown }).overlay as Optional<'overlay'>;\nexport const tools = (app as { tools?: unknown }).tools as Optional<'tools'>;\n";
  const id = runtimeAppId; // The page's id is the resolved app id; app.ts's own is checked against it below.
  if (fixture) writeFileSync(pageAppTs, frameAnswer(fixture, answerType));
  const provider = fixture ? './__exact_frame' : './app';
  writeFileSync(resolve(stage, '__exact_entry.ts'), `import * as app from '${provider}';\n${answerType}\nexport const appId: string = ${JSON.stringify(id)};\nexport const grants: string = app.grants;\nexport const answer: TypeScriptAnswer = app.answer;\n` + optional
    + "export const draw: ((...call: never) => unknown) | undefined = (app as { draw?: unknown }).draw as Optional<'draw'>;\nexport const surfaces = (app as { surfaces?: unknown }).surfaces as Optional<'surfaces'>;\n");
  if (real !== tsStage) throw new Error(`the TypeScript stage moved: ${real}`);
  const { rolldown } = await import('rolldown');
  const metadata = await configure(real, false, parseSync, true, rolldown, basename(pageAppTs), production);
  const backendWarning=JSON.parse(readFileSync(resolve(real,'__exact_backend.json'),'utf8')).warning;
  if (backendWarning) await errLine(`warning: ${backendWarning}`);
  let devTrees = [], devShallow = [];
  if (devReload) {
    const read = JSON.parse(readFileSync(resolve(real, '__exact_declarations.json'), 'utf8')).packages;
    devTrees.push(...read.map(([, , dir]) => dir));
    devShallow.push(...read.map(([, installed]) => [dirname(installed), basename(installed)]));
    const listed = resolve(gen, 'dev-sources.json');
    const sources = existsSync(listed) ? JSON.parse(readFileSync(listed, 'utf8')) : {};
    sources.trees = [...new Set([...(sources.trees ?? []), ...devTrees])];
    sources.shallow = [...(sources.shallow ?? []), ...devShallow];
    writeFileSync(listed, JSON.stringify(sources));
  }
  // The clock, randomness and timers, refused at build in the modules
  // app.ts reaches, as the native bake's bundler refuses them
  // (js/bake/src/typescript.mjs `ambientRefusals`). A graph that does not
  // bundle from the capture is refused, as the native bake refuses it.
  // Both run, and every diagnostic is reported, as the resident compiler joins them.
  const why = [];
  // Whether a module can ask for streams, held fetches, or file-body downloads (LLP 1047.003 D5).
  let streams = false, held = false, bodyTo = false;
  const streamNames = { name: 'stream-names', transform(code, id) { const o = namesFetchOptions(code, id); streams ||= o.streams; held ||= o.held; bodyTo ||= o.bodyTo; return null; } };
  const typed = checking ? check(real, resolve(libraries, 'tsc'), libraries).then(() => null, error => error) : Promise.resolve(null);
  await typed;
  let failed;
  rmSync(resolve(real, CODE_WARNINGS), { force: true });
  try {
    const bundle = await rolldown({ ...bundleOptions, cwd: real, input: resolve(real, '__exact_entry.ts'), tsconfig: resolve(real, '__exact_tsconfig.json'),
      logLevel: 'silent', plugins: [capturedSources(real, why), streamNames] });
    try { await bundle.generate({ format: 'esm' }); } finally { await bundle.close(); }
  } catch (error) { failed = error; }
  // Each use of `Function` or `eval`, whose code from a string throws on every host (js/bake/src/__exact_portable.mjs):
  // a diagnostic in the compiler's form, as `contract build` and a drive's summary read it, said after any error.
  let warnings = [];
  try { warnings = JSON.parse(readFileSync(resolve(real, CODE_WARNINGS), 'utf8')); } catch { /* a bundle that failed may have written none */ }
  if (failed || why.length) {
    const errors = [failed, ...why.map(line => new Error(line)), await typed].filter(Boolean);
    throw Object.assign(new Error(errors.map(e => e.message ?? String(e)).join('\n')), { warnings });
  }
  const { names: exported, appId } = await valueExports(real, libraries, metadata);
  if (devReload) {
    const listed = resolve(gen, 'dev-sources.json');
    const sources = existsSync(listed) ? JSON.parse(readFileSync(listed, 'utf8')) : {};
    const packages = JSON.parse(readFileSync(resolve(real, '__exact_packages.json'), 'utf8')).packages;
    const pkgTrees = packages.map(([, dir]) => dir), pkgShallow = packages.flatMap(([, , installed]) => installed.map(path => [dirname(path), basename(path)]));
    devTrees = [...new Set([...devTrees, ...pkgTrees])]; devShallow.push(...pkgShallow);
    sources.trees = [...new Set([...(sources.trees ?? []), ...pkgTrees])];
    sources.shallow = [...(sources.shallow ?? []), ...pkgShallow];
    writeFileSync(listed, JSON.stringify(sources));
  }
  const facts = { grants: effectiveGrants(real, parseSync), appId, exported, streams, held, bodyTo };
  if ((await typed) === null) buildCache.saveTypecheck(tsCacheKey, { tsStage: real, appDir, facts, warnings, backendWarning, devTrees, devShallow });
  return { facts, typed, warnings };
}
const tsDraws = canvas2d && captured?.facts.exported.includes('draw');
// A Rust module says whether it draws only when it loads (canvas2d.js says so then); with none, a surface no GPU module
// registers and app.ts does not draw would stay blank.
if (canvas2d && !rust && !tsDraws && gpuSurfaces) {
  const names = readFileSync(resolve(gen, 'canvas2d.flag'), 'utf8').split('\n').filter(Boolean);
  await fail(`${app}: nothing draws the canvas surface${names.length === 1 ? '' : 's'} ${names.join(', ')}: ${hasOwnGpu ? `the GPU module registers ${gpuSurfaces.join(', ') || 'no surface'}` : 'the app has no GPU module'}, and ${ts ? 'app.ts exports no `draw`' : 'it has no data source to draw on Canvas 2D'}`, 1);
}
if (tsDraws) vgen.write('ts-draw.js', hostSrc(resolve(here, 'ts-draw.js')).replace('__APP_TS__', fromGen(pageAppTs)).replace('__RECORDER__', fromGen(resolve(root, 'canvas/recorder.js'))));
if (tsDraws) vgen.write('path2d.js', 'export const browserPath2D = globalThis.Path2D;\n');
vgen.write('draw.js', tsDraws ? "export { drawer } from './ts-draw.js';\n" : 'export const drawer = null;\n');
const normalizeGrants = async (label, spec, stem) => {
  let set;
  try {
    set = buildCache.normalizeGrants(compiler, spec, () => {
      const file = resolve(gen, `${stem}.grants`);
      writeFileSync(file, spec);
      const result = spawnSync(compiler.cmd, [...compiler.pre, 'normalize-grants', file], { cwd: root, encoding: 'utf8', env: compiler.env });
      if (result.status !== 0) throw { failed: result };
      return JSON.parse(result.stdout);
    });
  } catch (e) { if (e?.failed) await fail(e.failed.stderr, e.failed.status ?? 1); throw e; }
  if (set.error) throw new Error(`grant-parse: ${label}: ${set.error}`);
  return set;
};
const tsModule = captured?.facts ?? null;
const grants = ts ? tsModule.grants : '';
// What the native bake refuses of the module (js/bake/src/lib.rs `bake_in`,
// bake/src/receipt.rs), refused here as well, so the web loop fails where a
// native build would (files diary F13).
if (ts) {
  const resolved = runtimeAppId === selected.app.id ? selected : { ...selected, app: { ...selected.app, id: runtimeAppId } };
  const problems = [
    ...['__exact_backend_source.json', '__exact_backend.json', '__exact_code_warnings.json', '__exact_packages.json', '__exact_entry.ts', '__exact_tsconfig.json', '__exact_config.mjs', '__exact_binding.mjs', '__exact_env.mjs', '__exact_launch_setting.mjs', '__exact_portable.mjs', '__exact_facts.mjs', '__exact_grants.json', '__exact_env.json', '__exact_env_values.json', '__exact_paths.json', '__exact_declarations.json', '__exact_canvas.js', '__exact_canvas.d.ts', 'app.js']
      .filter(name => existsSync(resolve(appDir, name))).map(name => `${name} is reserved for the producer`),
    // The launch module's name (LLP 1153.002) with any extension, or a directory, as the native bake refuses it.
    ...readdirSync(appDir).filter(name => name === '__exact_launch' || name.startsWith('__exact_launch.')).map(name => `${name}: __exact_launch is the producer's launch module; rename it`),
    ...tsModule.exported.includes('draw') !== tsModule.exported.includes('surfaces') ? ['app.ts exports `draw` and `surfaces` together, or neither (LLP 1056 D1)'] : [],
    ...!namesApp(tsModule.appId, resolved) ? [`app.ts's appId is ${JSON.stringify(tsModule.appId)}, but app.json's "app": { "id" } is ${JSON.stringify(resolved.variant?.base ?? resolved.app.id)} (its top-level "id" is the web manifest's, another field)${resolved.variant ? ` and its variant ${resolved.variant.name}'s is ${JSON.stringify(resolved.app.id)}: export either id` : ': export that id'}, or none`] : [],
  ];
  if (problems.length) await fail(problems.map(p => `error: ${p}`).join('\n'), 1);
}
const tsGrantSet = await normalizeGrants(ts ? 'app.ts' : 'TypeScript', grants, 'typescript');
let moduleStorage = false, rustGrants = '', rustHost = { loader: 'rust-data.js', clock: false }, rustGrantSet = await normalizeGrants('Rust module', '', 'rust');
if (rustLinked) {
  if (builtModule() !== shippedWasm) { mkdirSync(resolve(out, 'rust/wasm'), { recursive: true }); copyBytes(builtModule(), shippedWasm); }
  rustHost = moduleHostImports(shippedWasm);
  if (rustSourcesSha && rustHost.sha256 !== rustSourcesSha) throw new Error(`${app}: the Rust module changed after its source list was read: build again`);
  if (devReload) devLogic.push(['rust', rustHost.sha256]);
  rustGrants = await moduleGrants(shippedWasm, { production });
  rustGrantSet = await normalizeGrants(ts ? 'Rust module' : 'app', rustGrants, 'rust');
  moduleStorage = rustGrantSet.entries.some(([, , grant]) => ['fs-read', 'fs-write', 'sqlite-open'].includes(grant?.[0]));
}
// The granted secrets: a launch whose store holds one passes over a store reader's build-time answer (store-reader.js).
// A page whose app grants none ships none of it. Plain two-word `secret.keep <name>` lines are recorded separately for
// authored-test seeding (LLP 1018.000 D2), excluding presence-locked grants.
const secretNames = [...new Set([...tsGrantSet.entries, ...rustGrantSet.entries].filter(([, , grant]) => grant?.[0] === 'secret-keep').map(([, , grant]) => grant[1]))];
const plainSecretNames = [...new Set([...tsGrantSet.entries, ...rustGrantSet.entries].map(([, source]) => grantWords(source)).filter(w => w.length === 2 && w[0] === 'secret.keep').map(w => w[1]))];
vgen.write('admission-data.js', `import {createGrantSet} from './admission.js';export const tsGrantSet=createGrantSet(${JSON.stringify(tsGrantSet)}),rustGrantSet=createGrantSet(${JSON.stringify(rustGrantSet)}),plainSecretGrants=${JSON.stringify(plainSecretNames)};\n`);
if (launchWeb.length) {
  const marks = hostSrc(resolve(here, 'marks.js'));
  vgen.write('marks.js', siteBase === '/' ? marks : marks.replace('function route(url) {', `import { appLocation } from './site.js';\nfunction route(url) {\n  url = appLocation(url);`));
}
// Held fetches and fetches tied to no answer (LLP 1016.000 D9): ts-fetch.js counts them through held.js, which it
// does not import. Each entry imports this first, so a fetch an app module makes as it loads is counted too.
if (ts) vgen.write('held-hooks.js', "import { answering } from './ts-fetch.js'; import { heldReply, looseFetch, notifySettle } from './held.js'; Object.assign(answering, { loose: looseFetch, heldReply }); if (globalThis.__exactRender) answering.onSettle = notifySettle;\n");
const rustAdmissionImports = rustLinked ? ["import { setAppGrantSet } from './admission.js'; import { tsGrantSet, rustGrantSet } from './admission-data.js';"] : [];
const rustAdmission = rustLinked ? [
  'data.grants = setAppGrantSet(tsGrantSet, rustGrantSet);',
] : [];
// The web host's base stylesheet, as its build writes it (comments out).
// Whitespace before a `:` stays: in a selector it is a descendant's pseudo-class.
// In the build's look (LLP 1115.000 D4 part B; host/web/look.mjs): the shell's own sheet, or the neutral one after it.
// A fixed `userInterfaceStyle` is the root's `color-scheme` there, and the head's meta below.
const shell = withInterfaceStyle(withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')), interfaceStyle(manifest));
const base = shell.match(/<style>([\s\S]*?)<\/style>/)[1]
  .replace(/\/\*[\s\S]*?\*\//g, '').replace(/\s*\n\s*/g, '').replace(/\s*([{};,>])\s*/g, '$1').replace(/:\s+/g, ':').replace(/;}/g, '}');
const compiled = rewriteCssAssets(readFileSync(resolve(gen, 'app.css'), 'utf8'), assets);
// The declared faces, which app.css begins with (src/faces.rs), are a sheet of their own in the shell's head, which
// every page composed over the shell keeps, and are in no sheet a rendered page swaps (main.js, below). A rule added
// once the page has loaded is a new face to Chromium, which asks for its file again and decides `font-display:
// optional` again: text in the font falls back for the page view where a host revalidates the file or sends it
// uncached, and text in the fallback, its file late, turns to the font where the file is cached (expo/exact#3490).
const faces = /^(?:@font-face\{(?:[^}"]|"(?:[^"\\]|\\.)*")*\})*/.exec(compiled)[0], css = compiled.slice(faces.length);
if (css.includes('@font-face{') && analyze(css).some(([, rule]) => rule.startsWith('@font-face{'))) throw new Error('host/web-js/build.mjs: app.css no longer begins with its @font-face rules');
// The build's own files named by their content (LLP 1153.004, content-names.mjs). The launch services first: main.js,
// below, names them, and a copied file never does (checked where the copies are named). The sheet's name is known
// only once `cutSheet`, below, has cut it as the entry renders; until then main.js names it `__EXACT_SHEET__`.
const services = launchWeb.map(m => [`launch/${m.name}/service.js`, readFileSync(m.web)]);
for (const [name, bytes] of services) contentFiles[name] = contentName(name, bytes);
// A source granted `auth.session` signs in through the system browser (auth.js, LLP 1069.006), as
// `@exact/sign-in` does for one granted `auth.apple` or `auth.google` (LLP 1133.014 D8).
const auth = tsGrantSet.entries.some(([, source]) => ['auth.session', 'auth.apple', 'auth.google'].includes(grantWords(source)[0]));
// The TypeScript seam (ts-data.js, ts-fetch.js, admission.js, app.ts and what they bring) is a chunk loaded at the
// page's first ask (LLP 1047.003 D6), where the build proves only a resource's ask reaches it: a production page whose
// plan sends nothing, whose app.ts exports no tools, overlay or draw, beside no Rust module, page module or sign-in,
// and with pages made at build to start from. A page with no checkpoint (a shell) loads it before its first render.
const exportedNames = captured?.facts.exported ?? [];
// A plan that reads the viewport reads the keyboard's height as its first render starts (facts.js `layoutFacts`), which
// brings layout up to date: after a served page's sheet is swapped for the plan's, that is the whole page's restyle.
// The read is made once ahead, so the restyle is that task's. The safe-area probe, where the plan has one, is such a read.
if (documents && Object.hasOwn(sources, 'exactViewport') && !once.includes('environment')) once.push('keyboardInset');
const seamLazy = production && ts && !existsSync(resolve(gen, 'sends.flag')) && !rust && !pageModules && !auth
  && !['tools', 'overlay', 'draw'].some(name => exportedNames.includes(name)) && !args.includes('--inline') && opt('--render') !== 'none'
  && JSON.parse(readFileSync(resolve(gen, 'pages.json'), 'utf8')).length > 0;
// The chunks main.js fetches together once idle, for a page whose sources stream (glue.mjs `warmChunks`).
const warm = warmChunks(prepare, !!captured?.facts.streams);
vgen.write('main.js', [
  ...(profile ? ["import { installTrace } from './trace.js'; installTrace();"] : []),
  ...(documents ? ["import './page-checkpoint.js';"] : []), ...(ts && !seamLazy ? ["import './held-hooks.js';"] : []),
  ...(ts || rustLinked ? ["import './store.js';"] : []), // the store's persistence, for the only code that uses it
  ...(!ts && rustLinked ? ["import { canvasCommitted } from './rt.js'; import { rt as Link } from './rt-link.js'; Link.canvasCommitted = canvasCommitted;"] : []), // a Rust request's canvas capture (admission.js; ts-link.js for app.ts)
  ...(rustHost.clock ? ["import './rust-link.js';"] : []), // what answers the clock and the seed a Rust module imports (rust-host.js)
  `import app, { sources, wait${symbolsFirst ? ', first' : ''} } from './app.js';`, ...(once.some(piece => piece !== 'reportPlace') ? [`import { ${once.filter(piece => piece !== 'reportPlace')} } from './navigation.js';`] : []),
  ...(devReload ? ["import { prepareDev } from './checkpoint.js';", "const finishDev = prepareDev();"] : []),
  ...(files ? ["import './files.js';"] : []),
  ...(soundTable ? [`import { install as sounds } from './sounds.js'; sounds(${soundTable});`] : []),
  ...(wakelock ? ["import { install as wakelock } from './wakelock.js'; wakelock();"] : []),
  ...(drag ? [`import { install as drag } from './drag.js'; import { PropHooks as dragHooks, say as dragSay } from './rt.js'; drag({ PropHooks: dragHooks, say: dragSay, roles: ${dragRoles} });`] : []),
  ...(orientationlock ? ["import { install as orientationlock } from './orientationlock.js'; orientationlock();"] : []),
  // Dialogs' and popovers' openings ordered, popovers placed and a dismissed one kept for its exit (navigation.js),
  // ahead of the menu rows' listeners below, as the wasm host's glue.js orders them; a hatch's field composing
  // (hatches.js).
  ...(dialogs || pageModules ? ["import { dismissalLeaves, placePopovers, stampOpenings } from './navigation.js'; import { Hooks as popoverHooks, say as popoverSay } from './rt.js'; stampOpenings(); placePopovers(popoverSay); popoverHooks.dismissalLeaves = dismissalLeaves;"] : launchWeb.length || Object.keys(moduleFlag.extensions).length ? ["import { stampOpenings } from './navigation.js'; stampOpenings();"] : []), ...(pageModules ? ["import { watchComposing } from './hatches.js'; watchComposing();"] : []),
  // A prompt's Return, a grouped alert's message box and a menu row's popover (host/web): glue a plan with a dialog, an
  // alert, a menu or a popover needs on the page; until LLP 1047.002 commands.js carried them for every page.
  ...(dialogs ? ["import './prompt-glue.js'; import './alert-message.js'; import './menu-rows.js'; globalThis.exact?.menuRows?.();"] : []),
  // What this entry names from the runtime is what the bundle keeps (LLP 1047.002 D4). A production page names what
  // its own lines below use and what production glue reads from `globalThis.exact` (`journal`, `clock`: arrange.js;
  // `views`: media-glue.js; `viewId`: navigation.js; `After`: motion.js); the agent adapter, inspect and the dev
  // loop read the rest, so a development page names them too.
  `import { data, journal, clock, inflight, Views, viewId, After${pageModules && !ts ? ', painted' : ''}${once.length || pictures ? ', ahead' : ''}${production ? '' : ', commit, Resources, DEVELOPMENT_STORE, statePrefix, secretPrefix, agentMode, advance, heldAsks, heldReplies, Mutations, writeRecords, goTo'} } from './rt.js';`,
  ...(!production ? [`if (DEVELOPMENT_STORE) globalThis.__exactSeedStored?.(statePrefix(), secretPrefix(), ${JSON.stringify(plainSecretNames)});`] : []),
  `data.appId = ${JSON.stringify(runtimeAppId)};`,
  ...(secretNames.length ? [`import { install as secrets } from './store-reader.js'; secrets(${JSON.stringify(secretNames)});`] : []),
  ...(production ? [] : ["import { develop } from './perf.js';"]),
  // A data module's answers, watched from before the app asks (seam.js).
  ...(production || !asks ? [] : ["import { seam } from './perf.js';", 'seam();']),
  ...(time ? ["import { installExactTime } from './facts.js'; import { reportPlace } from './navigation.js'; installExactTime();"] : []),
  ...(ts ? ["import './ts-link.js';", ...(!production ? ["import './ts-seed.js';"] : []), ...(seamLazy ? [
    "import { seam } from './ts-load.js';",
    'const loadSeam = seam(data, inflight, journal, clock);',
  ] : [`import { install as ts${production ? '' : ', watchState'} } from './ts-data.js';`, `ts(data, ${JSON.stringify(rustSources)}${pageModules ? ", () => import('./native.js')" : ''});`, "import { answering } from './ts-fetch.js';"])] : []),
  // File commands can run before the lazy Rust module has loaded.
  ...rustAdmissionImports, ...rustAdmission,
  // Before the first render, whose hatched nodes read them (hatches.js `ht`, `page`): the hatch words the web handles,
  // when app.json gives words their platforms (LLP 1075.003.000.001 §4.3, §5: a word it leaves out is shown and never
  // called), and whether the app has a page module at all (none: no module artifact is asked for).
  `const exact = Object.assign(globalThis.exact ??= {}, { ${[ts && !production && 'watchState', manifest.open_url?.schemes?.length && `openSchemes: ${JSON.stringify(manifest.open_url.schemes)}`, hasGpuArtifacts && `compat: { inputs: { gpuModules: ${JSON.stringify(Object.fromEntries(declaredGpu.map(m => [m.name, m.surfaces])))} } }, production: ${production}`, `pageModule: ${pageModules}`, manifest.hatches && !Array.isArray(manifest.hatches) && `hatchWords: ${JSON.stringify(hatchWords(manifest, 'web'))}`].filter(Boolean).join(', ')} });`,
  // Launch marks install before the app boots; marks.js loads the services after startup.
  ...(launchWeb.length ? ["import { install as launchMarks } from './marks.js';", `const marks = launchMarks(${JSON.stringify(launchWeb.map(m => ({ name: m.name, url: `./${contentFiles[`launch/${m.name}/service.js`]}`, config: { ...(manifest.moduleConfig?.[m.name] ?? {}), 'app.CFBundleIdentifier': manifest.app?.id, 'app.CFBundleName': manifest.app?.name, 'app.CFBundleShortVersionString': manifest.version, 'fact.development': !production } })))});`] : []),
  ...(languages ? [`import {languageTables} from './app.js'; import {prepareLanguages, renderedAnswers} from './language-assets.js'; const inLanguage = prepareLanguages(languageTables, ${args.includes('--inline') ? 'document.baseURI' : 'import.meta.url'});`] : []),
  "const finish = state => {",
  ...(launchWeb.length ? ["  marks.mounted();"] : []), ...(pageModules && !ts ? ["  if (typeof requestAnimationFrame === 'function') painted().then(() => import('./native.js')).then(m => m.pageModule({ changed() {}, agent: clock.agent, now: () => clock.now })).catch(e => journal.push(`t=${clock.now} native: ${e.message}`)); // with no app.ts to connect the page module (ts-data.js)"] : []),
  ...(devReload ? ["  finishDev(); globalThis.__exactDevFirstCommit?.();"] : []),
  `  Object.assign(exact, { ready: true, journal, clock, views: Views, viewId, After${production ? '' : ', advance, commit, data, state, inflight, heldAsks, heldReplies, resources: Resources, mutations: Mutations, writes: writeRecords'} });`,
  // A development page counts its work and samples its frames (LLP 1079); the agent adapter, only when the agent drives it,
  // else its passive reads, which the dev loop's attach bridge loads once a person allows an agent (LLP 1012.000 D2).
  // The served plan's digest, which a development page's `perf` names (LLP 1079 D2).
  ...(production ? [] : [`  exact.plan = ${JSON.stringify(createHash('sha256').update(readFileSync(planFile)).digest('hex'))};`, "  exact.goTo = goTo;", "  develop(exact).catch(console.error);", "  if (clock.agent) exact.ready = import('./agent.js').then(m => m.install(exact));", "  else exact.attachReads = () => import('./agent.js').then(m => m.install(exact, { passive: true }));"]),
  ...(containerHatches ? ["  requestAnimationFrame(() => requestAnimationFrame(() => import('./hatches.js').then(m => m.containers())));"] : []),
  // With languages, `go` starts the app in its language, once (language-assets.js): the stream's chunks warm from the start.
  ...(warm.length && languages ? [`  requestAnimationFrame(() => (globalThis.requestIdleCallback ?? setTimeout)(() => { ${warm.map(f => `import('${f}').catch(() => {});`).join(' ')} }));`] : []),
  symbolsFirst ? "  const owed = first(); if (owed) { const was = exact.ready; exact.ready = owed.then(() => was === true ? (exact.ready = true) : was); } booted?.(exact.ready);" : "  booted?.(exact.ready);",
  "};",
  "const start = defer => { const out = app(defer, { asyncBoot: true }); if (out && typeof out.then === 'function') { if (!booted) exact.ready = new Promise((r, j) => { booted = r; bootFailed = j; }); return out.then(state => { if (state !== null) finish(state); }); } if (out !== null) finish(out); };",
  // Plan faces (`ExactPlanStack<n>`, src/faces.rs, boot-fonts.js) wait up to 100 ms before the first render,
  // matching the wasm host's barrier (glue.js prepareFonts); while boot waits, `exact.ready` is a promise.
  ...(faces ? [`import { waitForFaces${documents ? ', beforeSheetSwap' : ''} } from './boot-fonts.js';`, 'const fonts = waitForFaces();'] : []),
  ...(existsSync(resolve(gen, 'markdown.flag')) ? ["import { loadBakedMarkdown } from './markdown.js';", 'const mdData = loadBakedMarkdown();'] : []),
  `let booted, bootFailed;${faces ? ' exact.ready = new Promise((r, j) => { booted = r; bootFailed = j; });' : ''}`,
  // What armed itself at module load (sounds' output, a native page module's connection) reads `clock.agent` in a
  // callback that a font wait lets run before the first render, where `mount` sets it: set it now. A production page
  // never enters agent mode (LLP 1069.007 D2): its entry leaves `clock.agent` false here and below, and holds no early
  // animation.
  ...(production || !faces ? [] : ["clock.agent = agentMode();"]),
  // A rendered page's sheet holds only its matched rules (LLP 1048.007 D4): fetch `style.css` at boot (high
  // priority, `media: 'not all'`, setting the sheet's media so WebKit never re-fetches `no-store`); on WebKit,
  // disable errored plan faces and defer the swap until face cleanup finishes (expo/exact#3657).
  ...(documents ? ["const doc = typeof document === 'object' && document, page = doc && doc.querySelector('style[data-exact-page]');",
  `const sheet = page && new Promise(r => { const l = Object.assign(doc.createElement('link'), { rel: 'stylesheet', media: 'not all', fetchPriority: 'high', href: './__EXACT_SHEET__' }); l.onload = ${faces ? "() => (l.sheet ? beforeSheetSwap(fonts, () => { if (l.sheet) { l.sheet.media.mediaText = 'all'; page.remove(); } r(); }) : r())" : "() => { if (l.sheet) { l.sheet.media.mediaText = 'all'; page.remove(); } r(); }"}; l.onerror = r; ${faces ? 'beforeSheetSwap(fonts); ' : ''}page.before(l); });`,
  // A waiting page's answers past 1 KB are named, not held (LLP 1048.007 D10): the capture script fetched them as it
  // imported this; the first render waits for them. Where they do not come (no longer kept, a failed fetch, a body
  // that cannot be read) the element stays empty, and the page is built afresh (page-checkpoint.js `read`).
  `const named = doc && doc.querySelector('script[type=\"application/vnd.exact.checkpoint\"]${languages ? '' : '[data-src]'}');`,
  languages ? "const answers = named && renderedAnswers(named);" : "const answers = named && (exact.answers ?? fetch(named.dataset.src).then(r => r.ok ? r.text() : null).catch(() => null)).then(t => { if (t) named.textContent = t; });"] : []),
  // Agent random streams initialize synchronously in ts-seed.js before app.ts evaluates (LLP 1195.000 D2.5). The source
  // types decode a launch or checkpoint `answer source` (faults.js `takeSourceAnswer`), so the first render waits for
  // them past the language deadline; outside the agent `seeded` is null and adds no wait.
  ...(production ? [] : [`const seeded = agentMode() && (new URL(location.href).searchParams.has('failFetch')${documents ? " || doc && !!doc.querySelector('script[type=\"application/vnd.exact.checkpoint\"]')" : ''}) ? import('./agent-names.js').then(m => { globalThis.__exactSourceTypes = m.sourceTypes; }) : null;`]),
  // The language deadline bounds the waits, not the one-time work, which then has its own task with the sheets there are.
  ...mainBootWaits({ faces, documents, production, hasMd: existsSync(resolve(gen, 'markdown.flag')), languages, once, pictures }),
  // Under the agent, an animation the first renders start (an indeterminate progress's turn) is held at the clock it
  // began at after each commit, before a frame shows it, until agent.js, which loads after the first render, takes it
  // (its `register`): never left on the browser's clock, nor turned on the compositor first (LLP 1069.001: a spinner
  // follows the agent's clock), as the wasm host holds each commit's at once.
  ...(production ? [] : ["if (agentMode()) { const early = exact.early = new WeakMap(); After.push(exact.holdEarly = () => { let held = false; for (const a of document.getAnimations()) if (!early.has(a) && !globalThis.__exactClipPrecedence?.isShadow(a) && a.id !== '__exact_clip_shadow' && a.playState === 'running' && a.timeline instanceof DocumentTimeline) { early.set(a, clock.now); a.pause(); a.currentTime = 0; held = true; } if (held) globalThis.__exactClipPrecedence?.sync(); }); }"]),
  ...(rustLinked ? [
    // Rust data: loaded after first pixel, asked synchronously once ready; a plan with a resource that has no compiled
    // value waits for it. Counted in flight, so `clock settle` waits for the source to be ready.
    // One that did not load (its chunk, its fetch, its binding) is said once in the journal, as LLP 1027.007 §5 has
    // a failed load reported once. Once the app has started, with what the module owns not ready (its compiled
    // value or placeholder shown), each such source fails when asked, as one whose call failed (LLP 1071 §7): the
    // resource keeps what it shows and `failed` is true. A mixed app starts anyway, app.ts answering the rest.
    "let unloaded = null;",
    `const load = () => import('./${rustHost.loader}')` + ".then(m => m.install(data, sources)).catch(e => { unloaded = `the Rust module did not load: ${e?.message ?? e}`; journal.push(`t=${clock.now} ${unloaded}`); }).finally(() => inflight.n--);",
    ts
      ? "const fail = () => { if (!unloaded) return; const ts = data.ts, owns = data.rustSources; data.answer = (source, ...a) => { if (!ts || owns.has(source)) throw new Error(unloaded); return ts(source, ...a); }; for (const f of data.q.splice(0)) f(); };"
      : "const fail = () => { if (!unloaded) return; data.answer = () => { throw new Error(unloaded); }; for (const f of data.q.splice(0)) f(); };",
    "inflight.n++;",
    // Required Wasm (`wait` or mixed) stays outside `languageLaunch.deadline`: starting before it installs would fail unresolved `else` rows.
    // On an unawaited launch, a required fallback cache miss defers mounting until Wasm installs (`data.deferBoot`).
    mixed
      ? "load().then(() => go(() => { const r = start(); return r?.then ? r.then(fail) : fail(); }));"
      : `if (typeof wait === 'function' ? wait() : wait) load().then(() => go(() => { const r = start(); return r?.then ? r.then(fail) : fail(); })); else go(() => { let deferred = null; data.deferBoot = true; let r; try { r = start(resume => { deferred = load().then(() => { fail(); finish(resume()); return exact.ready; }); if (!booted) { exact.ready = deferred;${production ? '' : ' clock.agent = agentMode();'} } }); } finally { data.deferBoot = false; } const afterStart = () => { if (deferred) return deferred; requestAnimationFrame(() => setTimeout(() => load().then(fail))); }; return r?.then ? r.then(afterStart) : afterStart(); });`,
  ] : [seamLazy ? `if (typeof document === 'object' && !document.querySelector('script[type="application/vnd.exact.checkpoint"]')) ${languages ? "go(start, loadSeam());" : "loadSeam().then(() => go(start));"} else go(start);` : 'go(start);']),
  // Build-split chunks no head preloads run when a piece is first used, which may be offline. The entry prepares them
  // as it starts: a `modulepreload` each, not run, at low priority behind the sheet and the fonts its first render
  // waits for (asked for above), leaving authored `import()` chunks to load on demand (LLP 1047.003 D3, expo/exact#2314).
  // A document that waited for the reader (no preload in its head) prepares them the same way.
  // `prepareChunks`, below, writes their names here as Rolldown renders the entry.
  ...(prepare === 'all' ? [`for (const name of __EXACT_DEFERRED_CHUNKS__) document.head.append(Object.assign(document.createElement('link'), { rel: 'modulepreload', fetchPriority: 'low', href: new URL(name, import.meta.url).href }));`] : []),
  // `"used"`: none is prepared. A page whose sources stream fetches the stream's chunks together once idle after its first
  // render (glue.mjs `warmChunks`), so its first stream waits on no code; a failed fetch is the stream's to report.
  ...(warm.length && !languages ? [`go(() => requestAnimationFrame(() => (globalThis.requestIdleCallback ?? setTimeout)(() => { ${warm.map(f => `import('${f}').catch(() => {});`).join(' ')} })));`] : []),
].join('\n'));
for (const f of ['agent.js', 'boot-fonts.js', 'check.js', 'perf.js', 'seam.js', 'ts-seed.js', 'rust-data.js', 'rust-host.js', 'rust-link.js', 'canvas-capture.js', 'list.js', 'list-reveal.js', 'list-slack.js', 'list-visible.js', 'list-text.js', 'served-keys.js', 'facts.js', 'output.js', 'store.js', 'fetches.js', 'modules.js', 'declared-values.js', 'permissions.js', 'sheets.js', 'samples.js', 'wakes.js', 'reach.js', 'devices.js', 'members.js', 'arrival.js', 'calls.js', 'update.js', 'spans.js', 'package-session.js', 'views.js', 'pictures.js', 'markdown.js', 'image-link.js', 'symbols-link.js', 'symbols.js', 'image-source.js', 'image-pass.js', 'motion.js', 'drag-target.js', 'transform.js', 'svg-transform.js', 'dataset.js', 'format.js', 'format-locale.js', 'hatches.js', 'arrange.js', 'reorder.js', 'flow.js', 'native.js', 'shared.js', 'store-reader.js', 'iframes.js', 'list-items.js', 'button-fill.js']) stageJs(f);
vgen.bindConstants([['modules.js', 'APP_ASSETS', appAssets]]);
const checkpointSource = hostSrc(resolve(here, 'page-checkpoint.js')), checkpointFaultImport = "import { checkpointFaults } from '../web/faults.js';";
if (!checkpointSource.includes(checkpointFaultImport)) throw new Error('page-checkpoint.js no longer imports checkpointFaults');
const checkpointFlags = [...!pageModules ? ['PAGE_MODULE'] : [], ...!bootAutofocus ? ['BOOT_AUTOFOCUS'] : [], ...!earlyFocus ? ['EARLY_FOCUS'] : []];
const checkpointCode = production ? checkpointSource.replace(checkpointFaultImport, 'const checkpointFaults = () => [];') : checkpointSource;
vgen.write('page-checkpoint.js', localImports(checkpointFlags.length ? writeFalse(checkpointCode, 'host/web-js/page-checkpoint.js', checkpointFlags) : checkpointCode));
// The behaviours a flag says the plan cannot use (input.flag, navigation.flag; LLP 1047.002 D2.1, D4.2), which the page
// leaves out (glue.mjs `leftOut`); `left-out.json` names them for the hourly check (conform-cut.mjs).
// A page module only (a launch service's or a native module's view keeps every behaviour): app.json's word that it draws
// no navigation structure.
const planDrawsNavigation = !!pageModules && !launchWeb.length && !Object.keys(moduleFlag.extensions).length
  && manifest.host?.web?.pageModuleDrawsNavigation === false;
const unusedOf = flag => leftOut(flag, readFileSync(resolve(gen, flag), 'utf8'), otherWriter, planDrawsNavigation);
const unusedNav = unusedOf('navigation.flag'), unusedInput = unusedOf('input.flag'), hasScrollLock = !!(otherWriter || dialogs || !unusedNav.includes('SHEETS') || hasLists || languages || plan.includes('presence-glue.js') || plan.includes('"inert"') || plan.includes('shared.js'));
writeFileSync(resolve(gen, 'left-out.json'), JSON.stringify([...unusedNav, ...unusedInput, ...hasScrollLock ? [] : ['SCROLL_LOCK']]));
// The web host's own pieces the runtime loads (glue.mjs).
vgen.stageHostGlue([...unusedInput, ...unusedNav.includes('NAV_ROOTS') ? ['NAV_ROOTS'] : []]);
vgen.bindConstants([['auth-glue.js', 'RELEASE_AUTH_RETURN', releaseAuthReturn]]);
// The input piece imports the dialog glue for the wasm host; this page imports it where the plan has a dialog (main.js,
// above).
{
  const lines = ['import "./prompt-glue.js";', 'import "./alert-message.js";'], code = vgen.read('input-glue.js');
  for (const line of lines) if (!code.includes(line)) throw new Error(`host/web/input-glue.js: build.mjs replaces a line it no longer has: ${line}`);
  vgen.write('input-glue.js', lines.reduce((text, line) => text.replace(line, ''), code));
}
// Keep navigation one runtime module and admission a separate lazy module on the JS target.
vgen.write('navigation.js', await cachedHost('navigation.js', { grants: true, production, hrefBase: siteBase, unused: hasScrollLock ? unusedNav : [...unusedNav, 'SCROLL_LOCK'] }));

const [grantModule, networkModule] = await Promise.all([
  import('../web/grant-admission.js'),
  import('../web/navigation/network.js'),
]);
const networkNames = Object.keys(grantModule)
  .filter(name => name in networkModule && Object.is(grantModule[name], networkModule[name]));
const grantNames = Object.keys(grantModule).filter(name => !networkNames.includes(name));
vgen.write('grant-network.js', await cachedHost('navigation/network.js', { production }));
// A production page whose every grant set is empty (no TypeScript grant, no Rust module, no native module, no page
// module, no declared source) admits nothing, and says so without the parser (LLP 1047.002 D3): each export of admission answers as it
// does for the empty set the compiler normalized (`admission-data.js` holds the same one), and the parser is not
// linked. A name admission exports that this table lacks fails the build, so a new check is answered here before a
// page ships without it. Development pages keep the parser (LLP 1047 D7).
// A source declared in Contract carries its origin as its grant (fetches.js, LLP 1162.001 D3).
const declared = plan.includes('from"./fetches.js"');
const admitsNothing = production && !tsGrantSet.error && tsGrantSet.entries.length === 0 && !rustLinked && !Object.keys(moduleFlag.extensions).length && !pageModules && !declared;
const fetchSelfGranted = [tsGrantSet, rustGrantSet].some(set => set.entries?.some(([, , grant]) => grant?.[0] === 'fetch-self'));
const netGranted = [tsGrantSet, rustGrantSet].some(set => (set.entries ?? []).some(([, , grant]) => /^(fetch|websocket)(-|$)/.test(grant?.[0] ?? '')));
const streams = !!captured?.facts.streams, held = !!captured?.facts.held, bodyTo = !!captured?.facts.bodyTo;
const fetchRefused = production && ts && !netGranted && !streams && !held && !bodyTo;
const emptyGrantAdmission = () => {
  const answers = {
    bundledAsset: bundledAsset.toString(), trimGrant: trimGrant.toString(), grantWords: grantWords.toString(), knownFolderPath: knownFolderPath.toString(), timeoutRefusal: timeoutRefusal.toString(), keepaliveRefusal: keepaliveRefusal.toString(),
    createGrantSet: '() => EMPTY', scopedGrantSet: '() => EMPTY', unionGrantSets: '() => EMPTY',
    grantError: '() => null', rawGrantText: "() => ''", hasGrant: '() => false',
    sameOriginRequest: 'request => request', fetchConnectSrc: '() => null', admitsFetchHop: '() => false', isSelfGrant: '() => false', selfWithoutPage: '() => false', admittingGrant: '() => null', admitsNetwork: '() => false', admitsSecret: '() => false', coversPath: '() => false',
    // Scoped to any source name, the empty set declares what it declares whole: nothing.
    sameGrantDeclaration: "(set, source) => typeof source === 'string'",
    // No grant admits a WebSocket stream, so no protocol is ever offered to one.
    socketProtocols: "(value) => { if (value === undefined) return []; throw new TypeError('exactProtocols: no grant admits a WebSocket stream'); }",
  };
  const missing = grantNames.filter(name => !(name in answers));
  if (missing.length) throw new Error(`host/web/grant-admission.js: admission exports ${missing.join(', ')}, which build.mjs's empty-set admission does not answer`);
  return ['// Generated: the grant admission of a page that admits nothing (LLP 1047.002 D3). Every set is the empty set the compiler normalized.',
    `const EMPTY = /* @__PURE__ */ Object.freeze({ ...${JSON.stringify(tsGrantSet)}, entries: /* @__PURE__ */ Object.freeze([]) });`,
    ...grantNames.map(name => `export const ${name} = ${answers[name]};`),
    ...(networkNames.length ? [`export { ${networkNames.join(', ')} } from './grant-network.js';`] : [])].join('\n');
};
// The agent adapter reads its own copies of the modules it shares with the
// entry: a module lives in one chunk, so what only the agent reads from
// navigation.js (the environment and page observations) or names.js
// (every slot's type) would otherwise ride in every page's entry module.
vgen.stageCopy(resolve(root, 'host/web/frame-messages.js'), 'frame-messages.js');
for (const f of ['navigation.js', 'names.js']) {
  vgen.write('agent-' + f, vgen.read(f));
  if (appFiles.has(f)) appFiles.add('agent-' + f);
}
vgen.write('agent.js', localImports(hostSrc(resolve(here, 'agent.js')).replace("from './names.js'", "from './agent-names.js'").replace("from './navigation.js'", "from './agent-navigation.js'")));
if (siteBase !== '/' && auth) throw new Error('host.web.base: auth callbacks currently require /; remove the base or use an app without auth.session, auth.apple or auth.google');
const authCallback = authCallbackPath(manifest);
// The callback page is a file at its path, which a server answers before any route: a route there would never be
// drawn, and one under it would need the file to be a directory. A parameter's page made at build is a file the
// tree check (below) finds.
if (authCallback !== WEB_AUTH_CALLBACK) {
  if (siteBase !== '/') throw new Error('host.web.authCallback: a callback path requires a root host.web.base');
  const { matchPattern, canonical } = await import('./route-pattern.js');
  for (const path of [authCallback, `${authCallback}.js`]) {
    const at = matchPattern(planRoutes, canonical(path));
    if (at >= 0) throw new Error(`host.web.authCallback: route ${planRoutes[at].name} ("${planRoutes[at].pattern}") matches ${path}, where the build writes the sign-in callback page; choose a path no route matches`);
  }
  const page = authCallback.slice(1).split('/');
  const under = planRoutes.find(r => {
    const route = canonical(r.pattern).slice(1).split('/');
    return !r.notfound && route.length > page.length && page.every((s, k) => route[k] === s);
  });
  if (under) throw new Error(`host.web.authCallback: route ${under.name} ("${under.pattern}") lies under ${authCallback}, which the build writes as the sign-in callback page's file; choose a path no route lies under`);
}
// A page whose modules never spell `exactStream` is built without the stream reader (LLP 1047.003 D5): its fetch
// refuses the option by name, and `opener` loads no chunk. An upload is a stream (`exactUploadProgress`, LLP 1016.000
// D10), so neither makes one: rt.js keeps its empty ledger and uploads.js is not linked (LLP 1047.002 D3).
const STREAM_REFUSAL = 'fetch() with exactStream: no module app.ts reaches spells exactStream, so this page was built without the stream reader; write exactStream by name where the options are made';
const refusalLine = 'export const STREAM_REFUSAL = null;', streamImport = "import('./ts-stream.js')";
const uploadsImport = "import { ledger, requestKey } from './uploads.js';";
// A production page whose sources hold no storage grant (the kinds ts-data.js `storageOf` admits) keeps its refusals
// alone: the adapters, the SQLite handles and the topics a write tells the app's other tabs are not linked (LLP
// 1047.002 D3).
const storageGrants = tsGrantSet.entries.some(([, , grant]) => ['fs-read', 'fs-write', 'sqlite-open'].includes(grant?.[0]));
const storageFlag = 'const STORAGE_GRANTED = true;';
const tsData = localImports(hostSrc(resolve(here, 'ts-data.js')));
for (const line of [uploadsImport, storageFlag, streamImport]) if (!tsData.includes(line)) throw new Error(`host/web-js/ts-data.js: build.mjs replaces a line it no longer has: ${line}`);
if (ts) vgen.write('ts-data.js', localImports((seamLazy ? "import './held-hooks.js';\n" : '') + tsData.replace("'__APP_TS__'", () => JSON.stringify(fromGen(pageAppTs)))
  .replace(uploadsImport, streams ? uploadsImport : "import { data as runtime } from './rt.js'; const ledger = runtime.uploads, requestKey = () => undefined;")
  .replace(streamImport, streams ? streamImport : 'Promise.reject(new Error("this page was built without the stream reader"))')
  .replace(storageFlag, production && !storageGrants ? 'const STORAGE_GRANTED = false;' : storageFlag)
  .replace('const appId = source.appId;', `const appId = ${JSON.stringify(runtimeAppId)};`)
  .replace('__AUTH_IMPORT__', auth ? "import { install as signIn } from './auth.js';" : '')
  .replace('__AUTH_INSTALL__', auth ? `signIn(${JSON.stringify(grants)}, () => asking || authCall()?.name || '', authCall${authCallback === WEB_AUTH_CALLBACK ? '' : `, ${JSON.stringify(authCallback)}`});` : '')
  .replace("'__FETCH_MODULE__'", JSON.stringify(fetchRefused ? './ts-fetch-refused.js' : './ts-fetch-live.js'))));
vgen.write('grant-admission.js', admitsNothing ? emptyGrantAdmission() : await cachedHost('grant-admission.js', { production }));
// With nothing admitted no request leaves the page's origin, so the driver's faults (LLP 1103), which fail a request
// that would have gone out, have nothing to fail: `fetchWith` keeps its asset path and loses faults.js.
// Likewise the local network's reach and redirect gates (address-space.js, LLP 1133.036 D6), which check a tool's, a
// wake's or the device's request and pass the app's: with no module there is no origin but the app.
let admission = hostSrc(resolve(here, 'admission.js'));
// Bundled fetches use the document's asset base, including its generation,
// while the authored /assets/ path still qualifies without a network grant.
if (siteBase !== '/') admission = admission.replace('new URL(String(input), globalThis.location?.href)',
  `new URL(String(input).slice(1), globalThis.document?.baseURI ?? new URL(${JSON.stringify(siteBase)}, globalThis.location?.href))`);
const stubbed = [
  ["import { answeredFetch, captureSyncRequest, countFault, countHoldTimeout, delayFixture, faultMessage, matchFault, matchHold, nextFetchSeq, parkFetch, recordFetch } from '../web/faults.js';", "const matchFault = () => false, matchHold = () => false, parkFetch = () => {}, countFault = () => {}, countHoldTimeout = () => {}, delayFixture = () => {}, faultMessage = () => '', answeredFetch = () => null, captureSyncRequest = () => null, nextFetchSeq = () => 0, recordFetch = () => null;"],
  ["import { redirectFor, reachRefusal, UNATTRIBUTED } from '../web/address-space.js';", "const redirectFor = (origin, redirect) => redirect, reachRefusal = () => null, UNATTRIBUTED = 'unattributed';"],
].reduce((text, [line, stub]) => {
  if (!admission.includes(line)) throw new Error(`host/web-js/admission.js: build.mjs replaces a line it no longer has: ${line}`);
  return admitsNothing ? text.replace(line, stub) : text;
}, admission);
vgen.write('admission.js', localImports(stubbed));
// A production page whose sources hold no network grant binds their `fetch` to the app's own assets and the refusal by
// name (LLP 1047.002 D3): `fetchWith` admits an asset GET and refuses the rest for the empty network set, counted on its
// answer as any fetch is (`ordinary`), so ts-fetch.js's request paths (options, streams, uploads, bodies from files) are
// never linked. The realm it binds (the clock, the timers, the refused globals) stays with the module.
if (fetchRefused) vgen.write('ts-fetch-refused.js', [
  '// Generated: `fetch` for sources with no network grant (LLP 1047.002 D3): the app\'s own assets, else the refusal by name.',
  "import { fetchWith } from './admission.js'; import { ordinary, owned, fetchReply, STREAM_REFUSAL, useFetch } from './ts-fetch.js'; import { tsGrantSet } from './admission-data.js';",
  `const optErr = i => i?.exactStream !== undefined ? STREAM_REFUSAL : i?.exactStreamOpen !== undefined && i.exactStreamOpen !== false ? (i.exactStreamOpen === true ? "exactStreamOpen reports an HTTP stream's response head on open: give exactStream too" : "exactStreamOpen is true or false") : i?.exactHeld !== undefined && i.exactHeld !== false ? (i.exactHeld === true ? "fetch() with exactHeld: no module app.ts reaches spells exactHeld; write exactHeld by name where the options are made" : "exactHeld is true or false") : i?.exactBodyTo !== undefined ? "fetch() with exactBodyTo: no module app.ts reaches spells exactBodyTo; write exactBodyTo by name where the options are made" : null; export const fetch = (input, init) => { const e = optErr(init); return e ? owned(Promise.reject(new TypeError(e))) : fetchReply(ordinary(() => fetchWith(tsGrantSet, input, init))); }; useFetch(fetch);`, ''].join('\n'));
const tsFetch = hostSrc(resolve(here, 'ts-fetch.js'));
if (!tsFetch.includes(refusalLine)) throw new Error(`host/web-js/ts-fetch.js: build.mjs replaces a line it no longer has: ${refusalLine}`);
vgen.write('ts-fetch.js', streams ? tsFetch : tsFetch.replace(refusalLine, `export const STREAM_REFUSAL = ${JSON.stringify(STREAM_REFUSAL)};`));
for (const f of ['ts-body-from.js', 'ts-fetch-live.js', 'ts-link.js', 'ts-load.js', 'ts-stream.js', 'ts-sqlite.js', 'auth.js', 'files.js', 'url.js', 'sounds.js', 'wakelock.js', 'drag.js', 'drag-html.js', 'drag-css.js', 'orientationlock.js', 'transport.js', 'clockin.js', 'midi.js']) stageJs(f);
// The server bundle a JavaScript render runs (render.mjs), one script per VM context.
let renderOrigin;
try { const u = new URL(manifest.app?.origin); if (['http:', 'https:'].includes(u.protocol)) renderOrigin = u.origin; } catch { /* No configured origin. */ }
vgen.write('main-server.js', [
  ...(ts ? ["import './held-hooks.js';"] : []),
  `import app${rustLinked || declared ? `, { ${[rustLinked && 'sources', declared && 'prepareSources'].filter(Boolean).join(', ')} }` : ''} from '${serverApp}';`,
  ...(soundTable ? [`import { install as sounds } from './sounds.js'; sounds(${soundTable});`] : []),
  // A drag's data is admitted before the page is written, as the browser entry admits it (drag.js).
  ...(drag ? [`import { install as drag } from './drag.js'; import { PropHooks as dragHooks, say as dragSay } from './rt.js'; drag({ PropHooks: dragHooks, say: dragSay, document: null, roles: ${dragRoles} });`] : []),
  "import { data, clock, inflight, Resources, Mutations, routeAt, Head, canSetStatus, resolvedLanguage, res, commit, refused, Hooks } from './rt.js'; import { answersAtWork, looseOut, waitForSettle } from './held.js';",
  "import { types, sourceTypes, pages, viewportMedia, activation, markdownPaths } from './names.js';",
  "import { segmentOf } from './route-pattern.js';",
  ...(siteBase === '/' ? [] : ["import { appLocation } from './site.js';"]),
  ...(existsSync(resolve(gen, 'markdown.flag')) ? ["import { compileReaders } from './markdown.js';", 'globalThis.__markdown = () => compileReaders(markdownPaths, planResources.map(g => g.r));'] : []),
  "import { viewportFacts } from './facts.js'; import { answers } from './checkpoint.js';",
  ...(production ? [] : ["import { sourceFaultSpec, hasSourceRule } from './faults.js';"]),
  `import { markBars, ${dialogs ? 'markMenuItems, ' : ''}routeTitle } from './navigation.js';`,
  "import { markRoutes, shownViews } from './document.js';",
  ...(ts ? ["import './ts-link.js';", "import { unfinishedIO } from './ts-fetch.js';"] : []),
  ...(rustHost.clock ? ["import './rust-link.js';"] : []),
  ...(rustLinked ? [`import { install } from './${rustHost.loader}';`] : []),
  ...rustAdmissionImports,
  // `exactTime` is a fact of the reader's device, which a render has not got: it answers as the runner does before a
  // host says the date (runner/src/time.rs, as the Rust renderer does), the unknown date in UTC, never the app's
  // source (LLP 1039 D1). The runtime answers the reader's when it adopts the page.
  ...(time ? [
    "import { resolvedLocale } from './rt.js'; import { timeFields } from './facts.js';",
    "data.reserved = { exactTime: (_, a, name) => timeFields(name, { epochAtZero: 0, utcOffset: 0, locale: 'en-US', timeZone: 'UTC', seed: 0, formatLocale: 'en-US', resolvedLocale: resolvedLocale() }) };",
  ] : []),
  // Two steps, so a server can send the page's head between them
  // (render.mjs): the app starts and names its route, then settles.
  `globalThis.__exactRenderOrigin = ${JSON.stringify(renderOrigin)}; globalThis.__exactPages = pages;${production ? '' : ' globalThis.__exactSourceTypes = sourceTypes;'}`,
  'let t0, route, planResources;',
  'const prepare = async () => {',
  ...(ts ? [`  (await import('./ts-data.js')).install(data, ${JSON.stringify(rustSources)});`] : []),
  ...rustAdmission,
  ...(rustLinked ? ['  await install(data, sources, async p => __files(p));'] : []),
  ...(declared ? ['  prepareSources();'] : []),
  '};',
  // Enumeration asks only its source, through the resource executor, with no app boot (LLP 1048.000 D2).
  // Its answer is each value with its location, the value a path segment as `path(…)` makes it, or why the route's
  // pattern can't hold it.
  'globalThis.__pages = async (pattern, source, args, deadline) => {',
  '  const end = performance.now() + deadline;',
  '  await prepare();',
  // A parse that immediately asks again must meet the bound on every turn (host/render/src/pages.rs).
  '  const parse = data.parse;',
  '  if (parse) data.parse = (...args) => { if (performance.now() >= end) throw new Error("it didn\'t answer before the deadline"); return parse(...args); };',
  '  let listed;',
  '  if (commit(() => { listed = res("pages", source, () => args, undefined, undefined, "[s", []); listed(); }, "pages") === false) throw refused();',
  '  const r = listed.r;',
  '  const pageRefusal = () => r.ticket?.refused ?? r.ticket?.call?.refused ?? r.ticket?.ctl?.refused;',
  '  await waitForSettle(() => r.settled !== undefined || !!r.failed || !!pageRefusal(), end);',
  '  if (r.settled === undefined && !r.failed) {',
  '    const why = pageRefusal();',
  '    throw new Error(why ? String(why) : "it didn\'t answer before the deadline");',
  '  }',
  '  if (r.failed) throw new Error(r.error);',
  "  return r.value.map(value => { try { return { value, location: pattern.split('/').map(s => s[0] === ':' ? segmentOf(value) : s).join('/') }; } catch (error) { return { value, error: error?.message ?? String(error) }; } });",
  '};',
  'globalThis.__start = async () => {',
  '  t0 = performance.now();',
  '  await prepare();',
  // Types and Markdown paths index the declared resources. Resources holds list members instead of their aggregate.
  '  planResources = app()[2];',
  siteBase === '/' ? '  route = routeAt(location.pathname + location.search);' : '  route = routeAt(appLocation(location.pathname + location.search));',
  '  const [render, activate] = pages[route] ?? ["build", "inferred"];',
  // `language`: the resolved table's `lang` and `dir`, else the plan's `manifest_lang()` and `ltr`, which the page's head carries (render.mjs `headOf`).
  `  return { activate: ["idle", "interaction", "never", "eager"].includes(activate) ? activate : "inferred", policy: render, notfound: !!pages[route]?.[2], readsViewport: activation.viewport, viewportFields: activation.viewportFields ?? [], readsInput: activation.input, canSetStatus: canSetStatus(), language: resolvedLanguage() ?? [${JSON.stringify(planLang || webManifest.lang)}, "ltr"], wakeFullscreen: viewportMedia.some(([q]) => q === "fullscreen") };`,
  '};',
  // A render waits for work in flight, as the render host settles (host/render/src/lib.rs `settle`, LLP 1048.000 D9):
  // requests and streams before their first message (`inflight`), a source not ready yet, an answer's I/O and timers
  // (`answersAtWork`), a fetch tied to no answer. An answer waiting on nothing the render runs stays pending. A page
  // that can declare a status also waits for work a let-go answer or one past its answer still has out.
  'globalThis.__render = async (deadline, waitStatus = true) => {',
  '  const end = t0 + deadline;',
  `  const unfinished = () => answersAtWork(true)${ts ? ' || unfinishedIO()' : ''};`,
  // A stream or long poll holds the page until its first message, as on the render host (runner.rs `in_flight`): a long
  // poll's reply that carries none (a 204, a 503 to wait out) takes it out of `inflight`, for clocks, but not here.
  // A stream refused storage or visitor credentials started no request, and holds nothing.
  '  const unmessaged = t => !!t && (!!t.stream || !!t.req?.stream) && !t.messages && !t.closed && !t.refused && !t.ctl?.refused;',
  '  const outstanding = () => inflight.n > 0 || Resources.some(r => r.waiting || (r.pending() && unmessaged(r.ticket))) || answersAtWork() || looseOut() || (waitStatus && unfinished());',
  '  await waitForSettle(() => !outstanding(), end, true);',
  '  markBars(document.getElementById("exact-root")); // the bars the glue marks, so their symbols are the size they will be',
  '  markRoutes(document.getElementById("exact-root")); Hooks.documentScroll?.mark(); // a hidden route\'s page scroller is off the page',
  // The page carries the roles menu-rows.js gives where the page loads it.
  ...(dialogs ? ['  markMenuItems(document.getElementById("exact-root"));'] : []),
  '  const hero = document.heroPreload(); // before the root is written: it marks the hero <img>',
  '  const root = document.getElementById("exact-root");',
  '  return { root: document.rootHTML(resolvedLanguage()?.[1]), held: document.heldHTML(resolvedLanguage()?.[1]), hero, views: shownViews(), title: Head.headTitle ?? routeTitle(root), description: Head.headDescription, image: Head.headImage, canonical: Head.headCanonical, robots: Head.headRobots, themeColor: Head.headThemeColor, url: Head.headUrl, languages: Head.headLanguages, locale: Head.headLocale, imageType: Head.headImageType, imageWidth: Head.headImageWidth, imageHeight: Head.headImageHeight,',
  // The manifest's origin, against which a crawler's URLs are made absolute (page.rs `page_head`).
  `    origin: ${JSON.stringify(manifest.app?.origin ?? null)}, status: Head.headStatus ?? null, time: clock.now, ...answers(planResources, types[2], sourceTypes${production ? '' : ', sourceFaultSpec, hasSourceRule'}),`,
  // Each resource whose source failed, with its message: the server's log names it (render.mjs), as the page cannot.
  '    failed: Resources.filter(r => r.failed).map(r => `${r.name}: ${r.error}`),',
  // Each pending resource deferred to the reader's device, by its request or call, for the log.
  '    refused: Resources.filter(r => r.pending() && (r.ticket?.refused || (r.ticket?.call ?? r.ticket?.ctl)?.refused)).map(r => [r.name, r.ticket.refused ?? (r.ticket.call ?? r.ticket.ctl).refused]),',
  // `continuing`: work that outlives the render, whatever it waited for (a page with no status does not wait for an
  // answered source's I/O): the client asks every answer again (render.mjs `revalidate`). The answers the client asks
  // again one at a time are in `answers`' `open` (checkpoint.js).
  '    pending: Resources.filter(r => r.pending()).map(r => r.name), outstanding: outstanding(), continuing: outstanding() || unfinished(), scrollDocument: document.documentElement.hasAttribute("data-scrolldocument"), render: performance.now() - t0,',
  // What an inferred activation reads (LLP 1048.007 D1): what is still due, the sources read, the viewport's comparisons as the render saw them.
  '    due: clock.timers.length > 0 || Mutations.some(m => m.due < Infinity || m.next < Infinity), activation, zoned: !!globalThis.__exactZone,',
  // Only a TypeScript source is held to no clock and no Math.random (ts-fetch.js): a Rust module's page is never kept.
  `    rust: ${rustLinked},`,
  '    wake: viewportMedia.map(([query, holds]) => [query, holds(viewportFacts())]) };',
  '};',
].join('\n'));
vgen.stageCopy(resolve(here, 'checkpoint.js'), 'checkpoint.js');
// A release admits no agent mode (LLP 1069.007 D2); development apps scope their storage by resolved app id.
vgen.transformAll((f, code) => production ? gateAgent(code, f, { host: !appFiles.has(f) }) : developmentStore(code, resolvedAppId));
vgen.flushPinned();
// A build that renders nothing (the dev loop's) makes no server bundle. Pages render with the app's native render
// entry where it has one (`<app>-render`, in an authored crate) and the site is at `/`, else under Bun (LLP 1153 D3.5).
const renderBin = `${app}-render`;
const renderAt = webRendererHost(appDir, renderBin);
const how = opt('--render') ?? (renderAt && siteBase === '/' ? 'rust' : 'js');
if (siteBase !== '/' && how === 'rust') throw new Error('host.web.base: the Rust renderer requires /; use --render js or --render none');
// Inject only into the app's module graph (the capture, under gen), never the copied host runtime. Oxc resolves
// lexical bindings, so an authored local `fetch` stays local.
const generatedRoots = [...new Set([gen, realpathSync.native(gen), ...(workOut === out ? [resolve(rawOutput.path, '.gen')] : [])])];
const inside = (path, root) => { const child = relative(root, path); return child === '' || !isAbsolute(child) && child !== '..' && !child.startsWith('..' + sep); };
const ownGeneratedModule = id => typeof id === 'string' && isAbsolute(id) && generatedRoots.some(root => inside(id, root) && !inside(id, resolve(root, 'typescript')));
// Both bundles lower `async` so an answer's context survives its awaits (`asyncContext`, LLP 1133.002 D14). Rolldown supplies
// every helper the lowering emits. A native module's web implementation is the page's, as an app's own page module is.
const implementationRoots = [...webImplementations(appDir, moduleFlag.extensions).values()].map(at => dirname(realpathSync.native(at)));
const scopedModule = (code, id) => {
  if (!ts || !isAbsolute(id) || !/\.[cm]?[jt]sx?$/.test(id)) return null;
  if (ownGeneratedModule(id)) return null;
  if (implementationRoots.some(root => inside(id, root) || inside(realpathSync.native(id), root))) return null;
  // And ts-fetch.js's bindings: the clock and Math.random refused by name (LLP 1027.000 D3), an answer's own timers
  // (D1) with every other timer refused, the scheduler's yield (LLP 1141.001 D10), the browser's own I/O refused,
  // as the wasm target's realm refuses it, and code from a string, which throws as on Hermes (`eval`, which no
  // import may bind, is imported under a fresh name below).
  const bound = ['fetch', 'Date', 'Math', 'Intl', 'setTimeout', 'setInterval', 'requestAnimationFrame', 'requestIdleCallback',
    'clearTimeout', 'clearInterval', 'cancelAnimationFrame', 'cancelIdleCallback', 'performance', 'scheduler', 'process', 'crypto', 'AbortSignal',
    'Function', 'Promise', 'queueMicrotask', 'Response', 'Request', 'exactHost', 'exactProcess'];
  // The DOM, unshimmed Node globals, and absent I/O constructors match Hermes (LLP 1195.000 D1.3, D1.4).
  const absent = ['window', 'self', 'frames', 'parent', 'top', 'opener', 'document', 'navigator', 'location', 'history', 'localStorage', 'sessionStorage',
    'indexedDB', 'HTMLElement', 'Element', 'getComputedStyle', 'customElements', 'alert', 'Buffer', 'global', 'XMLHttpRequest', 'WebSocket', 'EventSource'];
  // The stage's normalized configuration, never one found beside the file: a
  // mount's own `tsconfig.json` may extend a file outside the mount.
  const transformed = transformSync(id, code, { tsconfig: resolve(tsStage, '__exact_tsconfig.json'),
    ...lowered, helpers: { mode: 'Runtime' } });
  if (transformed.errors.length) throw new Error(transformed.errors.map(e => e.message).join('\n'));
  // Choose the alias after JSX lowering, which turns tags and pragma references into identifiers.
  const names = new Set();
  new Visitor({ Identifier: node => names.add(node.name) }).visit(parseSync(id, transformed.code).program);
  let evalName = '__exact_eval';
  for (let suffix = 1; names.has(evalName); suffix++) evalName = `__exact_eval${suffix}`;
  // `define` makes a free `eval` (`eval(…)`, `(0, eval)(…)`) this fresh name, which inject imports as ts-fetch.js's
  // stand-in: an import, so a parameter or local named `globalThis` cannot stand between. Rolldown's type comment says
  // define runs after inject; in one transform as here (rolldown 1.2.9), inject still imports the name define wrote.
  // Pinned by host/web-js/build.test.mjs "a page rendered at build runs no code from a string…".
  const result = transformSync(id, transformed.code, { tsconfig: false, define: { eval: evalName, 'import.meta.exactPageAdmits': 'undefined' }, inject: { ...Object.fromEntries(bound.map(name => [name, [resolve(gen, name === 'fetch' && fetchRefused ? 'ts-fetch-refused.js' : 'ts-fetch.js'), name]])),
    ...Object.fromEntries(absent.map(name => [name, [resolve(gen, 'ts-fetch.js'), 'absent']])),
    [evalName]: [resolve(gen, 'ts-fetch.js'), 'eval'], globalThis: [resolve(gen, 'ts-fetch.js'), 'appGlobal'] } });
  if (result.errors.length) throw new Error(result.errors.map(e => e.message).join('\n'));
  return result.code;
};
// Both bundles take app.ts and its packages from the checked capture alone.
const replay = ts ? (await import(resolve(root, 'js/bake/src/typescript.mjs'))).replayCaptured(tsStage,
  generatedRoots.flatMap(root => ['ts-fetch.js', fetchRefused ? 'ts-fetch-refused.js' : 'ts-fetch-live.js'].map(name => resolve(root, name)))) : null;
// Optional hooks keep their static accesses for tree-shaking. Only generated glue suppresses their missing-export warnings.
const optionalHookWarning = (id, message) => generatedRoots.some(root => id === resolve(root, 'ts-data.js'))
  && /Import ["`](?:kept|overlay|tools)["`] will always be undefined because there is no matching export/.test(message);
const { rolldown, RolldownMagicString } = await import('rolldown');
const escRe = s => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const ownGenIdRe = new RegExp(`^(?:${generatedRoots.map(escRe).join('|')})[\\\\/][^\\\\/]+$`);
const filteredContentNames = () => {
  const names = Object.keys(contentFiles);
  if (!names.length) return [];
  const plugin = contentNames(contentFiles, exactModule);
  return plugin.transform ? [{ name: plugin.name, transform: { filter: { code: names }, handler: plugin.transform } }] : [];
};
const scopedPlugins = () => [vgen.plugin(), ...(replay ? [replay.rolldown] : []),
  { name: 'exact-mounts', resolveId: (source, importer) => ownGeneratedModule(importer) ? null : mounted(source, importer), load: production ? productionManifestImports(appDir) : undefined },
  // Under an `--out` inside the app, the nearest package.json to Exact's modules is the app's, whose `"sideEffects": false`
  // would drop each one a bundle imports only to run (ts-link.js). A hook's `true` has Rolldown read the module's own
  // statements whatever a package says; `treeshake.moduleSideEffects` would also hold one imported and unused (faults.js).
  { name: 'exact-own-effects', transform: { filter: { id: ownGenIdRe }, handler: (_code, id) => ownGeneratedModule(id) ? { moduleSideEffects: true } : null } },
  ...(ts ? [{ name: 'source-grants', transform: { filter: { id: /\.[cm]?[jt]sx?$/ }, handler: scopedModule } }, asyncContext()] : [])];
const onLog = (level, log) => {
  if (level === 'warn' && log.code === 'IMPORT_IS_UNDEFINED' && optionalHookWarning(log.id, log.message)) return;
  console.error(log.message);
};
// The renderer uses vm.Script, which cannot parse import.meta. Inline dynamic imports into its single script.
const markdownReaders = existsSync(resolve(gen, 'markdown.flag'));
const { choosesScheme, persisted = [[], []], commitTraps = false, offersTools = false } = await import(pathToFileURL(resolve(gen, 'names.js')).href + `?n=${++importNonce}`);
const versionDefines = { 'globalThis.__exactFetchSelf': String(fetchSelfGranted), 'globalThis.__exactVersion': JSON.stringify(version.version), 'globalThis.__exactBuildNumber': JSON.stringify(version.buildNumber), 'globalThis.__exactProduction': JSON.stringify(version.production), 'globalThis.__exactCommitTraps': String(commitTraps), 'globalThis.__exactProfile': String(profile) };
const literalModuleURLs = code => [...code.matchAll(/new\s+URL\(\s*['"]([^'":/#][^'"]*)['"]\s*,\s*import\.meta\.url\s*\)/g)].map(match => match[1]);
const moduleImports = code => new Bun.Transpiler({ loader: 'js' }).scanImports(code).map(entry => entry.path).filter(path => path.startsWith('.'));
const publicDependency = (from, specifier) => posix.resolve('/', posix.dirname(from), specifier).slice(1);
// The files the build copies for `roots` and their imports: each one's name, the bytes it is written with, and the
// names it gives other files. A dependency with no source here is one the build writes itself (checked when written).
async function lazyModules(roots, omit = []) {
  const { webHostFiles } = await import('../../scripts/app.mjs');
  // These modules were built for this JS runtime and have already passed its
  // production gate. The wasm inventory belongs to a different build.
  const inventory = { ...webHostFiles(),
    'navigation.js': resolve(gen, 'navigation.js'), 'grant-admission.js': resolve(gen, 'grant-admission.js'), 'grant-network.js': resolve(gen, 'grant-network.js'),
    ...(hasGpuArtifacts ? { 'gpu-glue.js': resolve(gen, 'gpu-glue.js'), ...(declaredGpu.length ? { 'gpu-modules.js': resolve(gen, 'gpu-modules.js') } : {}) } : {}),
  }, queue = roots.map(name => ({ name, source: inventory[name] })), planned = new Map();
  while (queue.length) {
    const { name, source } = queue.shift();
    if (planned.has(name)) continue;
    if (!source) { planned.set(name, { bytes: null, names: [] }); continue; }
    const from = resolve(root, source), code = name.endsWith('.js') || name.endsWith('.mjs') ? readFileSync(from, 'utf8') : null;
    // The adapters' own storage-environment.js names the app's development store, as the page's chunk does (above).
    // A package's file is no host file (`host: false`): the gate holds Exact's own code
    const bytes = code == null ? readFileSync(from) : within(from, gen) ? code
      : production ? gateAgent(code, name, { host: !relative(root, from).split(sep).includes('node_modules') }) : developmentStore(code, resolvedAppId);
    const names = [];
    if (code != null) for (const specifier of [...moduleImports(code), ...literalModuleURLs(code)]) {
      const dependency = publicDependency(name, specifier);
      if (omit.includes(dependency)) continue;
      if (dependency.startsWith('..')) throw new Error(`${name}: lazy dependency leaves the build root: ${specifier}`);
      const sibling = resolve(dirname(from), specifier);
      names.push(dependency);
      queue.push({ name: dependency, source: inventory[dependency] ?? (existsSync(sibling) ? sibling : null) });
    }
    planned.set(name, { bytes, names });
  }
  return planned;
}
// Write `planned` (lazyModules), each file under its content name if it has one.
function writeLazyModules(planned) {
  for (const [name, { bytes }] of planned) {
    if (bytes == null) {
      if (!existsSync(resolve(out, name))) throw new Error(`lazy module dependency ${name} has no build source`);
      continue;
    }
    const to = resolve(out, contentFiles[name] ?? name);
    mkdirSync(dirname(to), { recursive: true }); writeFileSync(to, bytes);
  }
}

// The web host's own picker and storage adapters beside the page, fetched on
// first use (files.js; a source's `storage`, ts-data.js and rust-data.js; an
// `app:/` image's file, symbols.js, or media element's, media.js; a module
// implementation's files, modules.js; a module view's `app:/` file, native.js):
// what host/web/build.mjs ships.
const extensionFiles = Object.keys(moduleFlag.extensions).length > 0;
const storageLazy = files || moduleStorage || extensionFiles || pageModules || storageGrants ? await lazyModules(
  ['symbols.js', files && 'files.js', (moduleStorage || storageGrants) && 'admission.js', storageGrants && 'ts-data.js',
    extensionFiles && 'modules.js', (pageModules || extensionFiles) && 'native.js'].filter(Boolean)
    .flatMap(seed => literalModuleURLs(vgen.read(seed))).map(specifier => specifier.replace(/^\.\//, ''))) : null;
// gpu-glue.js names itself (its timing filter) and the GPU files it loads by names it makes: none of them is renamed.
if (hasGpuArtifacts) {
  vgen.write('gpu-glue.js', await cachedHost('gpu-glue.js', { production }));
  if (declaredGpu.length) vgen.write('gpu-modules.js', await cachedHost('gpu-modules.js', { production }));
  vgen.flushPinned();
}
const gpuLazy = hasGpuArtifacts ? await lazyModules(['gpu-glue.js', ...(declaredGpu.length ? ['gpu-modules.js'] : [])],
  manifest.game?.render?.workers === true ? [] : ['gpu-jobs.js']) : null;
const copiedNames = new Set([...storageLazy?.values() ?? [], ...gpuLazy?.values() ?? []].flatMap(file => file.names));
// The leaf modules the plan uses, built at once: Markdown's pieces, the
// motion engine (host/web-js/motion), the Markdown editor's rules
// (exact-markdown-editor) and the exclusions walker (exact-textflow's
// `textflow-web`), each beside its chunk.
const leafFiles = await Promise.all(leaves.map(async ([, build, name]) => [name, readFileSync(await build())])).catch(rustMissing);
// The rest of the build's own files named by their content, before the code that names them is bundled, so that each
// chunk's name covers the names it holds. A file a copied file names keeps its name.
for (const name of ['style.css', ...services.map(([name]) => name)]) {
  if (copiedNames.has(name)) throw new Error(`host/web-js/build.mjs: a copied file names ${name}, which main.js names by its content`);
}
const named = (name, bytes) => copiedNames.has(name) ? name : contentFiles[name] = contentName(name, bytes);
const audioSession = manifest.audio_session ? [['audio-session.js', hostCopy('host/web/audio-session.js')]] : [];
const bindPlan = rust ? readFileSync(resolve(gen, 'app.bind.plan')) : null;
if (bindPlan && bindPlan.length + 9 > (16 << 20)) throw new Error(`app.bind.plan is ${bindPlan.length} bytes, exceeding the 16 MiB Rust logic ABI bind limit`);
for (const [name, bytes] of [
  ...leafFiles,
  // The module binds with the plan's source declarations, not UI tables or baked answers.
  ...(bindPlan ? [['app.bind.plan', bindPlan]] : []),
  ...audioSession,
  // Launch modules' web services, which marks.js imports after startup.
  ...services,
]) {
  const to = resolve(out, named(name, bytes));
  mkdirSync(dirname(to), { recursive: true });
  writeFileSync(to, bytes);
}
// The copies, which writeLazyModules writes below under the names given here.
for (const [name, { bytes }] of storageLazy ?? []) if (bytes != null) named(name, bytes);
// Exact's own modules, where the bundles rewrite a quoted old name: not the app's TypeScript or the compiled contract,
// whose strings are the author's.
const exactModule = id => generatedRoots.some(root => inside(id, root) && id !== resolve(root, 'app.js') && id !== resolve(root, 'app.server.js')) && !inside(id, tsStage);
// The sheet (LLP 1047.003 D1): the whole sheet's rules but those that need, inside `#exact-root`, a tag or an
// attribute that neither the compiled plan nor Exact's code the page runs writes (page-style.mjs `absent`,
// writers.mjs). That code is Exact's modules that Rolldown puts in either bundle, read as staged (the app's
// TypeScript reaches no DOM: `scopedModule`), the files copied beside the page, and the development inspector the dev
// loop serves beside it, read in every build. A page with an `otherWriter` keeps every rule, and the build says so.
const shipped = [];
const baseRules = base && (base.endsWith('}') || base.endsWith(';')) ? buildCache.analyzeBaseCss(base, () => analyze(base)) : null;
let rules = baseRules ? [...baseRules, ...analyze(css)] : analyze(base + css), sheet = base + css, unused = new Set(), sheetNote = null;
function cutSheet(chunks) {
  if (otherWriter) sheetNote = `style.css keeps every rule (${(Buffer.byteLength(sheet) / 1024).toFixed(1)} KB): ${otherWriter} may write any element inside #exact-root (LLP 1047.003 D1)`;
  else {
    const modules = [...new Set([...shipped, ...chunks].flatMap(chunk => Object.keys(chunk.modules)))].filter(exactModule);
    const copied = [...storageLazy ?? [], ...gpuLazy ?? []].map(([name, { bytes }]) => [name, bytes]).concat(leafFiles, audioSession)
      .filter(([name, bytes]) => name.endsWith('.js') && bytes != null).map(([name, bytes]) => [name, String(bytes)]);
    const inspector = ['inspect-dev.js', hostSrc(resolve(root, 'host/web-js/inspect-dev.js'))];
    unused = absent(rules, writers(plan, [...modules.map(id => [relative(gen, id), vgen.readById(id)]), ...copied, inspector], { fileCache: buildCache.writerFile, planned: planWriters.planned }).writes);
    rules = planRules(rules, unused);
    sheet = written(rules);
  }
  return contentFiles['style.css'] = contentName('style.css', sheet);
}
if (how !== 'none' || markdownReaders) {
  const b = await rolldown({ ...bundleOptions, input: resolve(gen, 'main-server.js'), tsconfig: ts ? resolve(tsStage, '__exact_tsconfig.json') : false,
    transform: { ...bundleOptions.transform, define: { ...bundleOptions.transform.define, ...versionDefines, 'globalThis.__exactRender': 'true', 'import.meta.exactPageAdmits': 'globalThis.fetch.admitsPageOrigin', 'import.meta.url': JSON.stringify(pathToFileURL(resolve(out, 'app.js')).href) } },
    plugins: [...scopedPlugins(), ...filteredContentNames()], logLevel: 'warn', onLog });
  try { shipped.push(...(await b.write({ file: resolve(gen, 'server.js'), format: 'iife', codeSplitting: false })).output.filter(file => file.type === 'chunk')); }
  finally { await b.close(); }
}
if (languages) {
  writeFileSync(resolve(gen, 'app.js'), languages.page);
  vgen.append('strings.js', '\nexport { LocaleSlot };\n');
  vgen.append('mount.js', '\nexport { adoptAll };\n');
}
// The page's module and its chunks: Rolldown, the repo's app bundler, whose
// minifier leaves the entry 6–10% smaller than Bun's after brotli (RealWorld
// 25.8 → 23.6 KB, the feed bench's 30.9 → 27.9, the grid's 19.3 → 18.1),
// bytes a page downloads before its runtime is up.
const preloadModules = [];
let seamChunk = null, storeKeyChunk = null, symbolsChunk = null, preparedChunks = [], deferredCount = 0, emittedChunkNames = [];
// The chunks the entry prepares as it starts (main.js, above): non-eager build splits and the chunks they statically
// import, never chunks reached only from authored `import()`s (LLP 1047.003 D3, expo/exact#2314). Their names, and
// the sheet's, are written into the entry as Rolldown renders it, before it is minified and named, so the entry's
// bytes, and any name made from them, cover them. Rolldown has rendered every chunk's modules by then.
const pageEntry = chunk => chunk.isEntry && chunk.facadeModuleId === resolve(gen, 'main.js');
const prepareChunks = { name: 'exact-prepare-chunks', renderChunk(code, chunk, _options, meta) {
  if (!pageEntry(chunk)) return null;
  const deferred = prepare === 'all' ? deferredChunks(chunk.fileName, meta.chunks, ownGeneratedModule, id => this.getModuleInfo(id)) : null;
  deferredCount = deferred?.length ?? 0;
  const edits = new RolldownMagicString(code), sheetName = cutSheet(Object.values(meta.chunks)); // cut either way; named only by a rendered page's entry
  for (const [place, value] of [...(deferred ? [['__EXACT_DEFERRED_CHUNKS__', JSON.stringify(deferred)]] : []), ...(documents ? [['__EXACT_SHEET__', sheetName]] : [])]) {
    const at = code.indexOf(place);
    if (at < 0 || code.indexOf(place, at + place.length) >= 0) throw new Error(`host/web-js/build.mjs: the entry has no one place for ${place}`);
    edits.overwrite(at, at + place.length, value);
  }
  return sizes ? { code: edits.toString(), map: edits.generateMap({ source: chunk.fileName, hires: 'boundary', includeContent: false }).toString() } : edits.toString();
}, generateBundle(_, bundle) {
  if (!production) return;
  const emitted = Object.fromEntries(Object.entries(bundle).filter(([, file]) => file.type === 'chunk'));
  const entry = Object.values(emitted).find(pageEntry);
  preparedChunks = entry && prepare === 'all' ? deferredChunks(entry.fileName, emitted, ownGeneratedModule, id => this.getModuleInfo(id)) : [];
} };
let nativeChunk = null;
{
  const b = await rolldown({ ...bundleOptions, input: resolve(gen, 'main.js'), tsconfig: ts ? resolve(tsStage, '__exact_tsconfig.json') : false, transform: { ...bundleOptions.transform, define: { ...bundleOptions.transform.define, ...versionDefines, 'import.meta.exactPageAdmits': 'undefined', 'globalThis.__exactRender': 'false' } },
    plugins: [...(production && !devReload && !args.includes('--inline') ? [deferredViewsPlugin(gen, generatedRoots)] : []), ...scopedPlugins(), ...filteredContentNames(), prepareChunks, ...(args.includes('--inline') ? [inlineScript()] : [])], logLevel: 'warn', onLog });
  let sizeReport = null;
  const built = await b.write({ dir: out, format: 'esm', minify: process.env.EXACT_NO_MINIFY !== '1',
    ...(sizes ? { sourcemap: 'hidden', sourcemapExcludeSources: true, plugins: [{ name: 'exact-launch-sizes', generateBundle(_, bundle) {
      for (const chunk of Object.values(bundle)) if (chunk.type === 'chunk') {
        if (pageEntry(chunk)) sizeReport = entrySizeReport(chunk, out);
        delete bundle[chunk.sourcemapFileName];
      }
    } }] } : {}), comments: false, entryFileNames: 'app-[hash].js', chunkFileNames: '[name]-[hash].js',
    // The seam's chunk and split runtime chunk too (LLP 1047.003 D6, LLP 1213 D1): a page loads them at once.
    postBanner: (chunk) => pageEntry(chunk) || chunk.name === 'runtime' || chunk.moduleIds.includes(resolve(gen, 'ts-data.js')) ? '//# allFunctionsCalledOnLoad' : undefined,
    // An `--inline` build is one bundle; non-inline builds split the stable runtime into its own chunk (LLP 1213 D1).
    ...runtimeManualChunks({ inline: args.includes('--inline'), devReload, ts, pageAppTs, planLength: plan.length, ownGeneratedModule, gen }) });
  writeDeferredViews(gen, built.output);
  if (sheetNote) await outLine(sheetNote);
  if (sizeReport) await outLine(sizeReport);
  if (devReload && ts) for (const chunk of built.output.filter(file => file.type === 'chunk' && Object.keys(file.modules).includes(pageAppTs))) {
    devLogic.push(['typescript', createHash('sha256').update(readFileSync(resolve(out, chunk.fileName))).digest('hex')]);
  }
  const chunks = new Map(built.output.filter(file => file.type === 'chunk').map(file => [file.fileName, file]));
  const entry = built.output.find(file => file.type === 'chunk' && pageEntry(file));
  preloadModules.push(...reachableChunks([entry.fileName], name => chunks.get(name)?.imports));
  // The shell, which cannot paint before the seam answers, preloads it too, marked so a page made from the shell does not (LLP 1047.003 D6,
  // page.rs `ASKS`), and symbols.js alike, fetched for a source that names a symbol and run when one does (`symbolsFirst`). The store's key is in a chunk of its own, which a file grant's head names.
  [seamChunk, storeKeyChunk, symbolsChunk] = ['ts-data.js', 'storage-environment.js', 'symbols.js'].map(f => built.output.find(file => file.type === 'chunk' && !preloadModules.includes(file.fileName) && file.moduleIds.includes(resolve(gen, f)))?.fileName ?? null);
  // The entry under the name it had, and each chunk, which had no other, under its own.
  emittedChunkNames = [...chunks.keys()];
  for (const name of chunks.keys()) contentFiles[name === entry.fileName ? 'app.js' : name] = name;
  // What ts-data.js loads the page module's host with after first paint (`pageModule`).
  nativeChunk = built.output.find(file => file.type === 'chunk' && file.facadeModuleId === resolve(gen, 'native.js'))?.fileName ?? null;
  // The entry's (and split runtime's) bytes by source module, as Rolldown rendered them before minification (shares,
  // not a ledger), for `scripts/metrics.mjs --web-bytes` (LLP 1047.002 D5): what of the runtime an app's plan reached.
  const moduleName = (id) => { const name = relative(gen, id); return name.startsWith('..') ? basename(id) : name; };
  const eagerModules = preloadModules.flatMap(f => Object.entries(chunks.get(f)?.modules ?? {}));
  writeFileSync(resolve(gen, 'modules.json'), JSON.stringify(Object.fromEntries(eagerModules.map(([id, m]) => [moduleName(id), m.renderedLength]).filter(([, n]) => n > 0).sort((a, b) => b[1] - a[1]))));
  // Compress each tree-shaken module in the launch closure alone for attribution (LLP 1172.011 E1). These shares do
  // not add up to a chunk: its minifier and compressor also share names and strings across modules.
  if (production) {
    if (preparedChunks.length !== deferredCount) throw new Error(`host/web-js/build.mjs: prepared chunk count changed (${deferredCount} -> ${preparedChunks.length})`);
    const launch = new Set([...preloadModules, ...preparedChunks]), moduleBytes = {};
    for (const chunk of built.output.filter(file => file.type === 'chunk' && launch.has(file.fileName))) {
      moduleBytes[chunk.fileName] = Object.fromEntries(Object.entries(chunk.modules).filter(([, m]) => m.renderedLength > 0).map(([id, m]) => {
        const code = Buffer.from(transformSync('module.js', m.code, { minify: true }).code);
        return [moduleName(id), brotliCompressSync(code, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: code.length } }).length];
      }));
    }
    writeFileSync(resolve(gen, 'module-bytes.json'), JSON.stringify(moduleBytes));
  }
  await b.close();
}

// The host bootstrap can restore appearance while the app module waits for activation.
const headStatePrefix = releasePrefix ?? developmentStatePrefix(developmentStoreName(resolvedAppId)), headSecretPrefix = releaseSecret ?? developmentSecretPrefix(developmentStoreName(resolvedAppId)), schemeKey = headStatePrefix + '#scheme';
const schemeMeta = schemeHead(choosesScheme ? schemeKey : null, { development: !production });
// A development build admits agent mode (LLP 1069.007 D2) and says so before the title, which both renderers keep: the capture script, the same
// text in every build, starts a page that waits for the reader under `?agent` only then, and connects the page module the head names (`exact-native`).
const agentMeta = production ? '' : '<meta name="exact-agent" content="admitted">\n';
const attr = (t) => String(t).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');
const [persistedApp, persistedWindow] = persisted, hasSecrets = secretNames.length > 0;
// Rendered pages waiting for interaction wake when any declared persisted slot or kept secret is stored (LLP 1048.003 D5, LLP 1116 D5).
const stateMeta = persistedApp.length || persistedWindow.length || hasSecrets
  ? `<meta name="exact-state" content="${attr(headStatePrefix)}"${persistedApp.length ? ` data-app="${attr(persistedApp.join(' '))}"` : ''}${persistedWindow.length ? ` data-window="${attr(persistedWindow.join(' '))}"` : ''}${hasSecrets ? ` data-secret="${attr(headSecretPrefix)}"` : ''}>\n`
  : '';
const webmcpMeta = offersTools ? '<meta name="exact-webmcp">\n' : '';
// The manifest's favicons and Apple touch icon, else the shell's default favicon (LLP 1163 D7).
const icon = rewriteHtmlHrefAssets(webIconLinks(manifest, appDir, shell.match(/<link rel="icon"[^>]*>/)[0]), assets);
const viewport = existsSync(resolve(gen, 'viewport.txt')) ? readFileSync(resolve(gen, 'viewport.txt'), 'utf8') : 'width=device-width, initial-scale=1';
// Declared fonts: a preload each, from the head (LLP 1019; the faces are `faces`, above).
const fonts = existsSync(resolve(gen, 'preloads.html')) ? rewriteHtmlHrefAssets(readFileSync(resolve(gen, 'preloads.html'), 'utf8'), assets) : '';
// modulepreload fills the document's module map without evaluating the pieces that import() activates later, even when
// HTTP caching is disabled. A page with a file grant preloads what its first read loads (ts-data.js `files`).
const storagePreloads = tsGrantSet.entries.some(([, , grant]) => ['fs-read', 'fs-write'].includes(grant?.[0])) ? [storeKeyChunk, ...['storage-fs.js', 'storage-environment.js', 'grant-admission.js'].map(f => contentFiles[f] ?? f)].filter(f => f && f !== seamChunk && !preloadModules.includes(f)) : [];
if (storageGrants && pageModules && !nativeChunk) throw new Error('build.mjs: the bundle has no chunk of native.js, which ts-data.js loads at start');
const modulePreload = f => `<link rel="modulepreload" href="./${f}">\n`;
const splash = launchSplash(manifest, appDir, out, contentFiles);
const preloads = fonts + splash.preloads + preloadModules.filter(f => !args.includes('--inline') || f !== contentFiles['app.js']).map(modulePreload).join('')
  // A storage page's other start files, ahead of its storage modules (glue.mjs `startPreloads`), under the names the
  // build gave them (routes.json `files`).
  + (args.includes('--inline') ? '' : startPreloads({ storage: storageGrants, native: pageModules && `./${nativeChunk}`, pageModule: pageModules,
    named: f => `./${contentFiles[f.slice(2)] ?? f.slice(2)}` }))
  + storagePreloads.map(modulePreload).join('') + [seamChunk, symbolsFirst && symbolsChunk].filter(Boolean).map(f => `<link rel="modulepreload" href="./${f}" data-exact-asks>\n`).join('');
// A rendered page carries only the rules its document can match (page-style.mjs, LLP 1048.007 D4); the runtime adds
// the sheet before its first render (main.js). A renderer reads each rule's first three fields (page.rs); the cut's
// tokens are for the checks that no element inside the root has one (conform.mjs, document-checkpoints.test.mjs).
writeFileSync(resolve(out, contentFiles['style.css']), sheet);
writeFileSync(resolve(gen, 'page-style.json'), JSON.stringify(rules.map(rule => rule.slice(0, 3))));
writeFileSync(resolve(gen, 'sheet-cut.json'), JSON.stringify([...unused].sort()));
if (sizesJson) {
  const brotli11 = buf => brotliCompressSync(buf, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: buf.length } }).length;
  const entryFile = contentFiles['app.js'];
  const entryBuf = readFileSync(resolve(out, entryFile));
  const sheetFile = contentFiles['style.css'];
  const sheetBuf = Buffer.from(sheet);
  const deferred = emittedChunkNames
    .filter(name => name !== entryFile)
    .map(file => {
      const buf = readFileSync(resolve(out, file));
      return { file, bytes: buf.length, brotliBytes: brotli11(buf) };
    });
  const profileLeakRe = /__exactTrace(?:Hooks)?|Exact Runtime/;
  const zeroProfileLeak = !profile && emittedChunkNames.every(file => !profileLeakRe.test(readFileSync(resolve(out, file), 'utf8')));
  writeFileSync(resolve(out, '.exact-sizes.json'), JSON.stringify({
    entry: entryFile,
    entryBytes: entryBuf.length,
    entryBrotliBytes: brotli11(entryBuf),
    sheet: sheetFile,
    sheetBytes: sheetBuf.length,
    sheetBrotliBytes: brotli11(sheetBuf),
    deferredChunks: deferred,
    profile,
    zeroProfileLeak,
  }, null, 2) + '\n');
}
// The app's part of the render server's CSP (LLP 1048.000 D11), which it reads at start.
const storeKey = headStatePrefix + '#locale';
const languageScript = languages ? await languageHead(gen, languages.names, languages.choosesLocale ? storeKey : null, contentFiles['app.js'], [vgen.plugin()]) : '';
const cspFile = webCspFile(manifest);
if (cspFile) writeFileSync(resolve(gen, 'csp.json'), cspFile);
// app.json's `host.web.head` goes after the sheet, where no search for the shell's places (its sheet, preloads and
// title) can find a tag in an entry's text; every page composed over the shell keeps it (LLP 1048.000 D3).
const headLinks = production ? (planPath ? stagedBake.links : ['<link rel="manifest" href="./manifest.json">']).map(l => l + '\n').join('') : '';
writeFileSync(resolve(out, 'index.html'), `<!doctype html>
<html lang="${attr(planLang || webManifest.lang)}">
<meta charset="utf-8">
<base href="${siteBase}">
${agentMeta}${pageModules ? '<meta name="exact-native" content="./modules/index.js">\n' : ''}${schemeMeta}${stateMeta}${webmcpMeta}<title>${attr(manifest.name)}</title>
<meta name="viewport" content="${viewport}">
${headLinks}${!planPath ? webThemeColors(manifest).map(l => l + '\n').join('') : ''}${colorSchemeMeta(interfaceStyle(manifest))}${icon}
${preloads}${faces && `<style data-exact-faces>${faces}</style>\n`}<style>${sheet}${launchBackground(manifest)}${splash.css}</style>
${languageScript}${webHead(manifest)}<div id="exact-root"${manifest.audio_session ? ` data-audio-session="${manifest.audio_session}"` : ''}></div>
${webAudioSession(manifest, contentFiles['audio-session.js'])}${args.includes('--inline')
  // The entry, marked so a renderer finds it (page.rs `js_entry`); an inline one names the external one, which a rendered
  // page's capture script imports.
  ? `<script type="module" data-entry="./${contentFiles['app.js']}">${readFileSync(resolve(out, contentFiles['app.js']), 'utf8')}</script>`
  : `<script type="module" data-entry src="./${contentFiles['app.js']}"></script>`}
`);
if (production && planPath) {
  const bake = dirname(planPath);
  for (const f of ['manifest.json', 'robots.txt', 'sitemap.xml', '.well-known', '.exact']) if (existsSync(resolve(bake, f))) copyBytes(resolve(bake, f), resolve(out, f));
  for (const f of ['exact.json', 'assets.json', 'module']) if (existsSync(resolve(gen, 'entry-plans', f))) copyBytes(resolve(gen, 'entry-plans', f), resolve(out, f));
  // The page links what the module read above imports, so a bake whose module changed since is refused.
  if (rustLinked && moduleHostImports(shippedWasm).sha256 !== rustHost.sha256) throw new Error(`${app}: the bake's Rust module changed while this build read it: build again`);
  if (existsSync(resolve(out, 'manifest.json'))) writeFileSync(resolve(out, 'manifest.json'), JSON.stringify(rewriteManifestAssets(JSON.parse(readFileSync(resolve(out, 'manifest.json'), 'utf8')), assets, siteBase), null, 2) + '\n');
}
// The web's auth callback page's client metadata (the page itself is written last, below).
if (auth) {
  const { authClientMetadata } = await import('../../scripts/app.mjs');
  const callbacks = tsGrantSet.entries.map(([, source]) => source).filter(l => l.startsWith('auth.callback ')).map(l => trimGrant(l.slice(14)));
  const docs = authClientMetadata({ origin: manifest.app?.origin ?? null, displayName: manifest.app?.name ?? manifest.name, manifest }, callbacks);
  if (Object.keys(docs).length) mkdirSync(resolve(out, '.exact/auth'), { recursive: true });
  for (const [name, doc] of Object.entries(docs)) writeFileSync(resolve(out, `.exact/auth/${name}.json`), JSON.stringify(doc, null, 2) + '\n');
}
// A production bake supplies the complete association files, including credentials. Otherwise derive the link
// files from this build's manifest and callbacks (LLP 1038 D8; LLP 1030 D1).
if (!(production && planPath)) {
  const { writeLinkFiles } = await import('../web/association.mjs');
  const grants = [tsGrantSet, rustGrantSet].flatMap((set) => (set.entries ?? []).map(([, source]) => source));
  const callbacks = grants.filter((l) => l.startsWith('auth.callback ')).map((l) => trimGrant(l.slice(14)));
  const linkLines = writeLinkFiles(out, { manifest, id: manifest.app.id, origin: manifest.app.origin ?? null }, { callbacks, webManifest });
  if (linkLines.length) await flushOut(process.stderr, `${linkLines.join('\n')}\n`);
}
// The app's GPU module (LLP 1009 D2), built here as the wasm target's build
// makes it, with the web host's glue: a loaded capability.
// Built again only when something a module was built from changed (Cargo's
// dep-info, module.mjs `fresh`): the bindings and wasm-opt with it.
if (gpuLazy) writeLazyModules(gpuLazy);
if (pageModules) {
  const modules = resolve(out, 'modules');
  copyBytes(moduleDirectory(appDir, 'web'), modules);
  // The artifact may import helpers or load data at stable URLs. Hash the copied tree the page loads: its files, never a link, which the server sends nothing for.
  if (devReload) {
    const files = [];
    const visit = dir => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const file = resolve(dir, entry.name);
        if (entry.isDirectory()) visit(file);
        else if (entry.isFile()) files.push([relative(modules, file).split(sep).join('/'), createHash('sha256').update(readFileSync(file)).digest('hex')]);
      }
    };
    visit(modules);
    devLogic.push(['native', createHash('sha256').update(JSON.stringify(files.sort(([a], [b]) => a.localeCompare(b)))).digest('hex')]);
  }
}
if (servedFrame) await recordFrameAssets(gen, appDir, manifest, rustLinked && builtModule(), frameGpuCrates);
if (devReload) writeFileSync(resolve(out, '.exact-dev-logic.json'), JSON.stringify({ version: 1, modules: devLogic.sort(([a], [b]) => a.localeCompare(b)) }) + '\n');
if (storageLazy) writeLazyModules(storageLazy);
// The plan beside the pages: a render server (either renderer) reads it, and entry plans stay beside it for --plan rebuilds.
copyBytes(planFile, resolve(out, 'app.plan'));
const entryDir = planPath ? resolve(gen, 'entry-plans') : gen;
for (const f of ['plans', 'activities']) if (existsSync(resolve(entryDir, f))) copyBytes(resolve(entryDir, f), resolve(out, f));
writeFileSync(resolve(out, 'app.version.json'), JSON.stringify(version) + '\n');
// A development build's source map for that plan, for the agent driver only (LLP 1012.001.000 D6): never in a
// production build, never a stale one. It names the files .gen's map gives by path (siteSourceMap).
rmSync(resolve(out, 'app.plan.map.json'), { force: true });
if (!production && !planPath && existsSync(resolve(gen, 'app.plan.map.json'))) writeFileSync(resolve(out, 'app.plan.map.json'), siteSourceMap(readFileSync(resolve(gen, 'app.plan.map.json'))));
// The install pages and their data (LLP 1030.003 D6a), as the wasm build
// writes them (a release over a bake carries its bake's, above). The build is
// named by the program's bytes: the plan and the page's module.
if (!production || !planPath) {
  const [{ readManifest }, { writeInstallPages }] = await Promise.all([import('../../scripts/app.mjs'), import('../../scripts/install-page.mjs')]);
  // A release is `--production`'s, so otherwise this is a development build
  // whatever the shell's EXACT_UPDATE_TRUST; with no bake receipt its reach is unknown.
  const [source, changes] = await revision ?? [null, null];
  const id = createHash('sha256').update(readFileSync(resolve(out, 'app.plan'))).update(readFileSync(resolve(out, contentFiles['app.js']))).digest('hex');
  writeInstallPages(out, readManifest(appDir, app), { id, source, dirty: changes === null ? null : !!changes, builtAt: production ? null : (buildEpoch ?? new Date()).toISOString(),
    mode: production ? 'Release build' : 'Development build' });
}
// The type check, which ran while the page bundled: its diagnostics are the
// native bake's (host/web/build.mjs keeps them in its summary).
const typeError = await captured?.typed;
if (typeError) await errLine(`${typeError.message ?? typeError}\nerror: ${app}: app.ts failed the type check every host's build runs`);
await sayWarnings(captured?.warnings);
if (typeError) exit(1);
// Pages at build (LLP 1048.000): `--render rust` (the default where the app
// has one) runs the app's native render entry (`<app>-render`, exact_render)
// over this shell; `--render js` runs this runtime under Bun (render.mjs).
// Either page adopts. `--render none` renders nothing: the dev loop's, where
// every route is the shell and the page builds itself (a render entry
// rebuilds on every Contract edit, since its crate bakes the plan).
// EXACT: `--page-sources skip`: a route's `pages=` source is another renderer's, a build system's that draws those
// pages itself, so neither renderer here asks it (render.mjs reads the same list); every other page, the not-found
// page among them, is drawn as before.
if (opt('--page-sources') === 'skip') {
  const listed = JSON.parse(readFileSync(resolve(gen, 'pages.json'), 'utf8'));
  writeFileSync(resolve(gen, 'pages.json'), JSON.stringify(listed.filter(route => !route.source)));
}
const pages = JSON.parse(readFileSync(resolve(gen, 'pages.json'), 'utf8'));
// The shell, before a rendered home page replaces index.html: what a host
// serves for a route with no page of its own, and what a page is composed
// over (a render server's, too). And the route table a host serves by
// (LLP 1153 D3: host/web/serve.mjs `buildTreeFile` applies it).
copyBytes(resolve(out, 'index.html'), resolve(out, 'shell.html'));
const routes = planRoutes.map(({ name, pattern, render, activate, notfound }) => ({ name, pattern, render, ...(activate ? { activate } : {}), notfound }));
// And the files named by their content, which a host may keep for good (LLP 1153.004 D4, D6).
// A server answers the callback page with its headers (host/web/serve.mjs `authCallbackHeaders`) at the path it names.
writeFileSync(resolve(out, 'routes.json'), JSON.stringify({ ...(siteBase === '/' ? {} : { base: siteBase }), origin: renderOrigin, routes, files: contentFiles, ...(mediaHashes ? { mediaAssets: mediaHashes } : {}), ...(auth && authCallback !== WEB_AUTH_CALLBACK ? { authCallback } : {}) }, null, 2) + '\n');
const webTags = moduleRoster(manifest.modules).tagsFor('web');
if (webTags.length) {
  const { webModuleTags } = await import('./module.mjs');
  const tags = await webModuleTags(out, siteBase, webTags, production);
  if (tags) checkModuleRoster(webTags, tags, 'web', production);
}
// Compile known reader text even when the development build emits only a shell.
if (markdownReaders) {
  const { boundedMarkdown, markdownAt, renderer } = await import('./render.mjs');
  const { kept: prepared, bytes, left } = boundedMarkdown(await renderer(out, { closed: true }).markdown(), 256 * 1024);
  emitBakedMarkdown({ out, app, prepared, bytes, inline: args.includes('--inline'), contentFiles, markdownAt });
  if (left) await outLine(`${app}: ${left} Markdown sources past 256 KB are left to the parser`);
}
if (pages.length && !opt('--render') && how === 'js') await outLine(renderAt
  ? `${app}: ${renderBin} renders only a site at /, so its pages under ${siteBase} render under Bun (--render js)`
  : `${app}: no ${renderBin} entry, so its pages render under Bun (--render js)`);
if (pages.length && how === 'rust') {
  const bin = renderBin;
  if (!renderAt) await fail(`--render rust: ${app} has no ${bin} entry; use --render js`, 1);
  const plan = resolve(out, 'app.plan');
  // The render entry runs here as a build tool, in the app's own workspace and target (an authored app outside the
  // repository has its own, LLP 1153 D1.4): the development profile, which the Linux host an agent drives shares.
  const renderApp = resolveApp(appDir);
  const r = spawnSync('cargo', ['run', ...injectedProfiles(renderApp), '--profile', 'host-dev', '-q', '-p', `${app}-${renderAt}`, '--bin', bin, '--', '--plan', plan, '--name', manifest.name, ...(manifest.app?.origin ? ['--origin', manifest.app.origin] : []), '--shell', resolve(out, 'index.html'), '--build'],
    { cwd: renderApp.workspace, encoding: 'utf8', maxBuffer: 256 << 20, env: cargoEnvironment({ ...process.env, TZ: 'UTC', CARGO_TARGET_DIR: renderApp.target, EXACT_UPDATE_TRUST: 'development', EXACT_WEB_RENDER_TOOL: '1' }) });
  let docs;
  try { docs = renderEntryPages(bin, r); } catch (e) { await fail(e.message, 1); }
  const files = buildPageFiles(out, docs, routes);
  for (const [i, doc] of docs.entries()) {
    const file = files[i];
    mkdirSync(dirname(resolve(out, file)), { recursive: true });
    writeFileSync(resolve(out, file), doc.page);
  }
  writeCrawlerFiles(out, docs, manifest.app?.origin, routes);
  await outLine(`${out}: ${pages.length} pages rendered by ${bin}`);
} else if (pages.length && how === 'js') {
  const r = spawnSync('bun', [resolve(here, 'render.mjs'), out, '--build'], { cwd: root, stdio: 'inherit', env: { ...process.env, TZ: 'UTC' } });
  if (r.status !== 0) exit(1);
} else if (how !== 'none' && routes.length) {
  writeCrawlerFiles(out, [], null, routes, siteBase); // robots.txt alone: no page made at build to list
}
// A page made at build holds the plan's own elements, as a renderer wrote them. One with a tag or an attribute the
// sheet was cut for means writers.mjs missed a writer, and the page would show that element unstyled. Only the root
// is read: a head entry's script may spell any tag.
const lost = !unused.size || how === 'none' ? [] : readdirSync(out, { recursive: true, withFileTypes: true }).filter(e => e.isFile() && e.name.endsWith('.html')).flatMap(entry => {
  const path = resolve(entry.parentPath, entry.name), cut = [...pageTokens(rootOf(readFileSync(path, 'utf8')))].filter(t => unused.has(t));
  return cut.length ? [`error: ${relative(out, path)} has ${cut.join(', ')}, which the sheet's rules were left out for (host/web-js/writers.mjs)`] : [];
});
if (lost.length) await fail(lost.join('\n'), 1);
// The web's auth callback page (host/web/build.mjs does the same for the wasm target), after every other file, so a
// moved one is checked against the whole tree: it may neither replace a file or directory nor lie under a file.
if (auth) {
  // The page loads its script beside it by its own name: `./callback.js` at Exact's path.
  const page = readFileSync(resolve(root, 'host/web/auth-callback.html'), 'utf8');
  if (!page.includes('<script src="./callback.js">')) throw new Error('host/web/auth-callback.html: build.mjs names its script, which it no longer loads');
  if (authCallback !== WEB_AUTH_CALLBACK) for (const path of [authCallback, `${authCallback}.js`]) {
    const parts = path.slice(1).split('/');
    const clash = parts.map((_, k) => parts.slice(0, k + 1).join('/')).find((at, k) => {
      const found = statSync(resolve(out, at), { throwIfNoEntry: false });
      return found && (k === parts.length - 1 || !found.isDirectory());
    });
    if (clash) throw new Error(`host.web.authCallback: the build writes /${clash}, so the sign-in callback page's ${path} cannot be written; choose a path outside the build's files`);
  }
  mkdirSync(dirname(resolve(out, authCallback.slice(1))), { recursive: true });
  writeFileSync(resolve(out, authCallback.slice(1)), page.replace('./callback.js', `./${basename(authCallback)}.js`));
  writeFileSync(resolve(out, `${authCallback.slice(1)}.js`), (code => releaseAuthReturn ? code.replace('const RELEASE_AUTH_RETURN = null;', () => `const RELEASE_AUTH_RETURN = ${JSON.stringify(releaseAuthReturn)};`) : code)(hostCopy('host/web/auth-callback.js')));
}
const builtBytes = statSync(resolve(out, contentFiles['app.js'])).size;
await outLine(`${out}: ${contentFiles['app.js']} ${builtBytes} B, built`);
const large = sizeWarning(contentFiles['app.js'], builtBytes, planCosts); if (large) await errLine(large);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { await runBuild(process.argv.slice(2)); }
  catch (e) { if (e instanceof BuildExit) process.exitCode = e.code; else throw e; }
}
