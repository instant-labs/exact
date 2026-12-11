#!/usr/bin/env bun
// Serve a web build for a browser — and, through exact.json, for a native
// client (LLP 1023 D1): the app's (`web-build`'s target/web-dist), or the
// directory named. LAN by default (D8); --loopback (or EXACT_LOOPBACK=1) binds
// 127.0.0.1 only, as the app's `serve` verb does unless given --lan.
// Usage: bun host/web/serve.mjs [<dir> | --origin <dir>] [--port <n>] [--loopback|--lan]
import { createServer } from 'node:http';
import { constants as zlib, createBrotliCompress, createGzip } from 'node:zlib';
import { createHash, randomBytes } from 'node:crypto';
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { arch, cpus, networkInterfaces, platform } from 'node:os';
import { basename, dirname, extname, isAbsolute, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { filesystem, filesystemRead, filesystemTree } from '../../scripts/filesystem.mjs';
import { withLock } from './build-lock.mjs';
import { linkedSourcesChanged } from '../../scripts/web-build.mjs';
import { canonicalBytes, readAssetIndex } from '../../scripts/deploy-signing.mjs';
import { WEB_AUTH_CALLBACK as AUTH_CALLBACK, authCallbackValid, callbackRoute, copyShaders, resolveApp, webDist, webHostFiles } from '../../scripts/app.mjs';
import { settingChanges } from '../../js/bake/src/__exact_env.mjs';
import { acceptsHTML, appDocumentPath, hasOriginStreams, prefersMarkdown, reservedPath, webRequestURL, parseWebRoot, sha256, webReleasePath, webRootPath } from '../../scripts/origin.mjs';
import { canonical, filePathOf, matchPattern, withoutBase, withBase } from '../web-js/route-pattern.js';
import { guardFlags } from '../../scripts/help.mjs';
import { slashRelative, within } from '../../scripts/paths.mjs';
import { webPathQuery } from './navigation/urls.js';
import { INSTALL_FILES, INSTALL_PUBLIC, installRoute, installNetworkPage } from '../../scripts/install-page.mjs';
import { compressible, acceptedEncodings, bodyDigest, byteRange, compressionCache, matchesETag, fileEncoding, compressPage } from './compression.mjs';
import { buildBase, foreignBeside, generationPath, keepGeneration, reapGenerations, servedFile, treeNames, withPageReferences } from './generations.mjs';
import { hostedPage, sendNoFile } from './hosting-rule.mjs';
import { builtFile } from '../web-js/content-names.mjs';

const PUBLIC_FILES = new Set([
  ...INSTALL_PUBLIC,
  ...Object.keys(webHostFiles()).map(name => '/' + name),
  '/app.js', '/app.hbc', '/app.module.json', '/app.plan', '/app.wasm', '/assets.json', '/exact.json',
  '/gpu.js', '/gpu_bg.wasm', '/markup-editor.wasm', '/textflow.wasm', '/index.html', '/manifest.json',
  '/shell.html', '/404.html', '/robots.txt', '/sitemap.xml',
  // The one dot path a static origin serves: the deep-link association
  // file the web build writes (LLP 1030 D1), read by Apple's CDN over HTTPS.
  '/.well-known/apple-app-site-association', '/.well-known/assetlinks.json',
]);
// `/gpu/`: each declared GPU module's wasm and its glue (LLP 1009 D6).
// `/stages/`: the core's staged capabilities, named by digest (LLP 1047.000).
// `/modules/`: the app's native-module web executor (LLP 1024 D3), page code.
const PUBLIC_TREES = ['/assets/', '/deck/', '/shaders/', '/rust/', '/gpu/', '/stages/', '/packages/', '/modules/', '/plans/', '/activities/'];
const REQUIRED_BUILD_FILES = ['app.plan', 'app.wasm', 'exact.json', 'glue.js', 'navigation.js', 'index.html', 'manifest.json'];
// An origin's update streams (LLP 1030.000 D7; `scripts/origin.mjs`):
// `.exact/blobs/<sha256>` and `.exact/<channel>/<compatibility id>/…` — the
// one dot path a client fetches. Inside it every other dot name (the
// stream's `.lock`) stays private.
const UPDATE_TREE = '/.exact/';

function staticRelative(name) {
  if (typeof name !== 'string' || !name || name.startsWith('/') || name.includes('\\') || name.includes('\0')) throw new Error(`not a relative static-file path: ${JSON.stringify(name)}`);
  if (name.split('/').some((part) => !part || part === '.' || part === '..')) throw new Error(`not a relative static-file path: ${JSON.stringify(name)}`);
  return name;
}

/** Read the live module only within its real directory, including through symlinks. */
export function readModuleFile(entry, pathname) {
  try {
    if (!entry || !pathname.startsWith('/modules/')) return null;
    const name = staticRelative(pathname.slice('/modules/'.length));
    if (!/^[\w./-]+\.js$/.test(name)) return null;
    const root = realpathSync(dirname(entry)), path = realpathSync(resolve(root, name));
    return path.startsWith(root + sep) ? readFileSync(path) : null;
  } catch { return null; }
}

// A live iframe can navigate long after its generation left the dev head.
// Keep those ordinary files outside rebuilt dist, without guessing client
// liveness. Quota exhaustion refuses publication instead of deleting readers.
export const DEV_GENERATION_CACHE_BYTES = 4 * 1024 * 1024 * 1024;
export const MODULE_FILES = { native: 'app.hbc', receipt: 'app.module.json', web: 'app.js' };
/** Verify one producer result before it enters a served generation. The
 * receipt is pairing metadata, never publisher authentication. */
export function moduleCards(files, appId) {
  const receipt = files.get(MODULE_FILES.receipt);
  if (!receipt || receipt.length > 1024 * 1024) throw new Error('missing or oversized module receipt');
  const meta = JSON.parse(receipt.toString('utf8'));
  if (meta.version !== 1 || (meta.abi !== 1 && meta.abi !== 2) || meta.appId !== appId || typeof meta.grants !== 'string'
      || !Number.isSafeInteger(meta.bytecodeVersion) || meta.bytecodeVersion <= 0) throw new Error('incompatible module receipt');
  for (const [key, name] of [['plan', 'app.plan'], ['module', 'app.hbc'], ['web', 'app.js']]) {
    const bytes = files.get(name), card = meta[key];
    if (!bytes || bytes.length > 32 * 1024 * 1024 || card?.file !== name || card.bytes !== bytes.length || card.sha256 !== sha256(bytes)) throw new Error(`module receipt does not pair ${name}`);
  }
  const hbc = files.get('app.hbc');
  if (hbc.length < 12 || hbc.readUInt32LE(8) !== meta.bytecodeVersion) throw new Error('incompatible module bytecode header');
  return Object.fromEntries(Object.entries(MODULE_FILES).map(([key, name]) => {
    const bytes = files.get(name);
    return [key, { bytes: bytes.length, sha256: sha256(bytes) }];
  }));
}
export function retainDevGeneration(cache, epoch, seq, files, quota = DEV_GENERATION_CACHE_BYTES, previousToken = null, batch = 64 * 1024 * 1024) {
  if (!/^[0-9a-f]{32}$/.test(epoch) || !Number.isSafeInteger(seq) || seq < 0) throw new Error('invalid dev generation identity');
  // The assets the index names are kept once, by digest, for every generation. One request cannot hold a large
  // generation: batches of new assets go first, each admitted with the bytes still to come (`reserve`).
  const root = resolve(cache), index = files.get('assets.json'), own = {}, fresh = new Map(), sent = [], kept = new Set(filesystem({ op: 'list', root, path: 'blobs' }) ?? []);
  const digests = new Map(index ? JSON.parse(index).assets.map((asset) => [asset.name, asset.sha256]) : []);
  for (const [name, bytes] of files) { const digest = digests.get(name); if (!digest) own[staticRelative(name)] = bytes; else if (!kept.has(digest)) fresh.set(digest, bytes); }
  let reserve = [...Object.values(own), ...fresh.values()].reduce((sum, bytes) => sum + bytes.length, 0), blobs = {}, pending = 0, result;
  const send = (more) => { reserve -= pending; result = filesystem({ op: 'retain', root, path: `${epoch}/${seq}`, quota, previousToken, blobs, reserve: more ? 0 : reserve, ...more }); previousToken = result.token; sent.push(...Object.keys(blobs)); blobs = {}; pending = 0; };
  try {
    for (const [digest, bytes] of fresh) { blobs[digest] = Buffer.from(bytes).toString('base64'); if ((pending += bytes.length) >= batch) send(); }
    send({ files: Object.fromEntries(Object.entries(own).map(([name, bytes]) => [name, Buffer.from(bytes).toString('base64')])) });
    return result;
  } catch (error) {
    // A refused publication's blobs that no published generation names are not left charged against the quota.
    if (sent.length) try { filesystem({ op: 'release', root, blobs: sent }); } catch (release) { error.message += `; its kept assets were not released: ${release.message}`; }
    if (error.message.includes('cache quota exceeded')) throw new Error(`dev generation cache is full: ${resolve(cache)}; close all pages and native dev connections before manually removing this cache, then restart the dev server`);
    throw error;
  }
}

/** The envelope is written last. An interrupted candidate has no public
 * namespace, and undeclared files never become routes through this cache. */
function* devGenerationRead(cache, pathname) {
  try {
    const match = /^\/__dev\/generation\/([0-9a-f]{32})\/([0-9]+)\/(.+)$/.exec(pathname);
    if (!match) return null;
    const name = staticRelative(decodeURIComponent(match[3]));
    if (!['app.plan', 'app.plan.map.json', 'assets.json', 'exact.json', ...Object.values(MODULE_FILES)].includes(name) && !PUBLIC_TREES.some((tree) => ('/' + name).startsWith(tree))) return null;
    const prefix = `${match[1]}/${match[2]}`;
    const raw = (yield { op: 'get', root: resolve(cache), path: `${prefix}/exact.json` });
    if (raw === null) return null;
    const envelopeBytes = Buffer.from(raw, 'base64');
    const envelope = JSON.parse(envelopeBytes.toString('utf8'));
    if (envelope.dev?.epoch !== match[1] || String(envelope.dev?.seq) !== match[2]) return null; if (name === 'exact.json') return { name, body: envelopeBytes };
    const moduleKey = Object.keys(MODULE_FILES).find(key => MODULE_FILES[key] === name);
    const rustCard = Object.values(envelope.rust ?? {}).flatMap(v => [v.receipt, v.module]).find(card => card.url?.endsWith('/' + name) || card.url === name);
    let card = name === 'app.plan.map.json' ? envelope.dev.sourceMap : name === 'app.plan' ? envelope.plan : name === 'assets.json' ? envelope.assets : moduleKey ? envelope.module?.[moduleKey] : rustCard;
    let path = `${prefix}/${name}`;
    if (!card && envelope.assets) { const index = (yield { op: 'get', root: resolve(cache), path: `${prefix}/assets.json` }); card = index !== null && readAssetIndex(envelope.assets, Buffer.from(index, 'base64')).find((asset) => asset.name === name); path = `blobs/${card?.sha256}`; }
    if (!card) return null;
    const value = (yield { op: 'get', root: resolve(cache), path });
    if (value === null) return null;
    const body = Buffer.from(value, 'base64');
    if (body.length !== card.bytes || sha256(body) !== card.sha256) return null;
    if (name === 'app.plan.map.json' && JSON.parse(body.toString('utf8')).digest !== envelope.plan?.sha256) return null;
    return { name, body };
  } catch { return null; }
}

export function readDevGeneration(cache, pathname) { return runReads(devGenerationRead(cache, pathname)); }
export function readDevGenerationAsync(cache, pathname) { return runReadsAsync(devGenerationRead(cache, pathname)); }

/** Static files other than Finder's `.DS_Store` metadata, sorted and refused
 * when the root or any entry is a symlink or another special filesystem object. */
export function listStaticFiles(source) {
  return Object.keys(filesystem({ op: 'names', root: resolve(source) }));
}

/** Open every component from owned directory handles; there is no path
 * validation/open gap for an intermediate-directory replacement to exploit. */
export function readStaticCandidate(source, name) {
  const bytes = filesystem({ op: 'get', root: resolve(source), path: staticRelative(name) });
  if (bytes === null) { const error = new Error(`static app file disappeared: ${name}`); error.code = 'ENOENT'; throw error; }
  return Buffer.from(bytes, 'base64');
}

/** Read a source candidate once, write it privately beside `target`, run an
 * optional validator over those exact bytes, then atomically replace the
 * served file. Any refusal leaves the last-good target untouched. */
export function installStaticCandidate(source, name, target, validate = null) {
  const bytes = readStaticCandidate(source, name);
  mkdirSync(dirname(target), { recursive: true });
  const candidate = resolve(dirname(target), `.candidate-${process.pid}-${randomBytes(4).toString('hex')}`);
  try {
    writeFileSync(candidate, bytes, { flag: 'wx' });
    if (validate) validate(candidate, bytes);
    renameSync(candidate, target);
    return bytes;
  } catch (error) {
    rmSync(candidate, { force: true });
    throw error;
  }
}

/** Merge every declared shader root before committing a dev candidate. A
 * deletion in one pack must not erase the other packs; duplicates refuse it. */
export function applyShaderTreeChange(app, target, validate = null) {
  const source = resolve(dirname(target), `.shader-packs-${process.pid}-${randomBytes(4).toString('hex')}`);
  mkdirSync(source, {recursive:true});
  try {
    copyShaders(app, source);
    return applyStaticTreeChange(source, target, validate);
  } finally { rmSync(source, {recursive:true,force:true}); }
}

function optionalInfo(path) {
  try { return lstatSync(path); }
  catch (error) { if (error.code === 'ENOENT') return null; throw error; }
}

/** Copy a tree when it is genuinely absent, while still sending a dangling
 * root link through the static-tree refusal. `existsSync` cannot make that
 * distinction and must not guard an app-visible copy. */
export function copyStaticTreeIfPresent(source, target) {
  return filesystem({ op: 'copy', root: resolve(source), target: resolve(target), optionalRoot: true }) === true;
}

/** Mirror one complete source tree into a live dist at startup. A missing
 * source removes the formerly served tree. A present tree is first copied
 * into a private sibling and only then replaces the target, so a refused
 * link or read race preserves the last-good tree. */
export function syncStaticTree(source, target, validate = null) {
  const sourcePath = resolve(source);
  const targetPath = resolve(target);
  const parent = dirname(targetPath);
  mkdirSync(parent, { recursive: true });
  const candidate = resolve(parent, `.candidate-tree-${process.pid}-${randomBytes(4).toString('hex')}`);
  const previous = resolve(parent, `.previous-tree-${process.pid}-${randomBytes(4).toString('hex')}`);
  try {
    if (!copyStaticTreeIfPresent(sourcePath, candidate)) {
      rmSync(targetPath, { recursive: true, force: true });
      return false;
    }
    if (validate) validate(candidate);
    if (optionalInfo(targetPath)) renameSync(targetPath, previous);
    try { renameSync(candidate, targetPath); }
    catch (error) {
      if (optionalInfo(previous)) renameSync(previous, targetPath);
      throw error;
    }
    rmSync(previous, { recursive: true, force: true });
    return true;
  } catch (error) {
    rmSync(candidate, { recursive: true, force: true });
    throw error;
  }
}

/** Package `appDir`'s static trees into `output`, checking every folder name once before any tree is replaced.
 * Each replaces `output`'s copy whole: dropped files, Finder `.DS_Store` metadata and absent trees are removed. */
export function packageStaticTrees(appDir, output, trees) {
  const names = Array.isArray(trees) ? [...trees] : null;
  if (!names || !names.every((tree) => typeof tree === 'string' && /^[A-Za-z0-9_-]+$/.test(tree))) throw new TypeError(`packageStaticTrees requires plain folder names: ${JSON.stringify(names ?? trees)}`);
  for (const tree of names) syncStaticTree(resolve(appDir, tree), resolve(output, tree));
}

const staticTreeSnapshot = (root) => filesystemTree(resolve(root)) ?? new Map();

/** Atomically reconcile a watched whole-tree creation/deletion and return
 * only changed leaf rows. Root events are common when Darwin removes a
 * watched directory, and are also how a previously absent tree first appears. */
export function applyStaticTreeChange(source, target, validate = null) {
  const before = staticTreeSnapshot(target);
  const present = syncStaticTree(source, target, validate);
  const after = staticTreeSnapshot(target);
  const names = [...new Set([...before.keys(), ...after.keys()])].sort();
  const files = [];
  for (const name of names) {
    const had = before.get(name), has = after.get(name);
    if (!has) files.push({ name, bytes: null, removed: true });
    else if (!had?.equals(has)) files.push({ name, bytes: has, removed: false });
  }
  return { present, files };
}

/** Reflect exact shader files through the dev loop's executable. */
export function reflectShaderFiles(files, reflectBin) {
  if (!files.length) return new Map();
  const result = spawnSync(reflectBin, ['digest', ...files], { encoding: 'utf8' });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error((result.stderr || result.stdout || `shader reflection exited ${result.status}`).trim());
  const out = new Map();
  for (const line of (result.stdout ?? '').trim().split('\n')) {
    const [name, digest, ...rest] = line.split(' ');
    if (!name) continue;
    if (digest === 'error') throw new Error(rest.join(' ') || `${name}: shader reflection failed`);
    out.set(name, digest);
  }
  if (out.size !== files.length) throw new Error(`shader reflection returned ${out.size} result${out.size === 1 ? '' : 's'} for ${files.length} files`);
  return out;
}

/** Reflect a complete shader tree. Any invalid or missing result rejects the
 * candidate before its tree swap. */
export function shaderInterfaceDigests(source, reflectBin) {
  const names = listStaticFiles(source).filter((name) => name.endsWith('.wgsl'));
  const reflected = reflectShaderFiles(names.map((name) => resolve(source, name)), reflectBin);
  const out = new Map();
  for (const name of names) {
    const stem = name.slice(0, -'.wgsl'.length);
    const key = basename(stem);
    const digest = reflected.get(key);
    if (!digest || out.has(stem)) throw new Error(`shader reflection did not identify ${name} uniquely`);
    out.set(stem, digest);
  }
  return out;
}

/** Map one recursive watch event, relative to a stable app root, onto the
 * configured static tree. A root or ancestor event has an empty `relative` path; a null
 * filename conservatively reconciles every tree. */
export function staticWatchChanges(watchRoot, trees, filename) {
  if (filename === null || filename === undefined || filename === '') return trees.map(([root, targetRoot]) => ({ root: resolve(root), targetRoot, relative: '', name: targetRoot, tree: true }));
  const path = resolve(watchRoot, String(filename));
  const watched = relative(resolve(watchRoot), path);
  if (watched === '..' || watched.startsWith(`..${sep}`) || isAbsolute(watched)) return [];
  const changes = [];
  for (const [tree, targetRoot] of trees) {
    const root = resolve(tree);
    const rel = relative(root, path);
    const descendant = relative(path, root);
    if (descendant !== '..' && !descendant.startsWith(`..${sep}`) && !isAbsolute(descendant)) {
      changes.push({ root, targetRoot, relative: '', name: targetRoot, tree: true });
    }
    else if (rel !== '..' && !rel.startsWith(`..${sep}`) && !isAbsolute(rel)) {
      const portable = rel.split(sep).join('/');
      changes.push({ root, targetRoot, relative: portable, name: `${targetRoot}/${portable}`, tree: false });
    }
  }
  return changes;
}

/** Poll only static paths: recursive filesystem notifications can arrive late.
 * Keep absent roots watched; directory changes discover new files. */
export function watchStaticTrees(watchRoot, trees, onChange) {
  const watched = new Map();
  const info = path => { try { return lstatSync(path, { bigint: true }); } catch { return null; } };
  function discover(path, paths) {
    paths.add(path);
    const current = info(path);
    if (!watched.has(path)) watched.set(path, current);
    try {
      if (current?.isDirectory()) {
        for (const name of readdirSync(path)) discover(resolve(path, name), paths);
      }
    } catch { /* The validated copy reports refusals; never follow a root link. */ }
  }
  function scan() {
    const paths = new Set();
    for (const [root] of trees) discover(resolve(root), paths);
    for (const path of watched.keys()) if (!paths.has(path)) watched.delete(path);
  }
  scan();
  const timer = setInterval(() => {
    const changes = [];
    let directories = false;
    for (const [path, previous] of watched) {
      const now = info(path);
      if (!['dev', 'ino', 'size', 'mtimeNs', 'ctimeNs'].some(key => now?.[key] !== previous?.[key])) continue;
      watched.set(path, now);
      const directory = now?.isDirectory() || previous?.isDirectory();
      directories ||= directory;
      for (const change of staticWatchChanges(watchRoot, trees, path)) {
        changes.push(directory ? { ...change, relative: '', name: change.targetRoot, tree: true } : change);
      }
    }
    if (directories) scan();
    for (const change of changes) onChange(change, 'change');
  }, 100);
  return { close() { clearInterval(timer); watched.clear(); } };
}

/** Apply one recursive-watch candidate. A missing leaf or directory removes
 * its complete served counterpart; every other refusal leaves it intact. */
export function applyStaticChange(source, name, target, validate = null) {
  try { return { bytes: installStaticCandidate(source, name, target, validate), removed: false }; }
  catch (error) {
    if (error.code !== 'ENOENT' && error.code !== 'ENOTDIR') throw error;
    let removedFiles = [''];
    const targetInfo = optionalInfo(resolve(target));
    if (targetInfo?.isDirectory()) {
      const files = listStaticFiles(target);
      removedFiles = files.length ? files : [''];
    }
    rmSync(target, { recursive: true, force: true });
    return { bytes: null, removed: true, removedFiles };
  }
}

/** Resolve one URL path to the current build, or to the stable previous tree
 * while build.mjs has renamed the current one aside. Generated top-level
 * files are explicit; app assets live only under the replaced trees, and an
 * origin's update streams under `.exact/`. Every other dot path and every
 * symlink are private, even when their target is inside a build. Returns
 * null for anything that must not be served. */
export function staticFile(dist, pathname) {
  let route;
  try { route = installRoute(decodeURIComponent(pathname === '/' ? '/index.html' : pathname)); }
  catch { return null; }
  if (!route.startsWith('/') || route.includes('\\') || route.includes('\0')) return null;
  const parts = route.split('/').filter(Boolean);
  const update = route.startsWith(UPDATE_TREE);
  if (parts.some((part, i) => part.startsWith('.') && !(update && i === 0)) && !PUBLIC_FILES.has(route)) return null;
  if (!PUBLIC_FILES.has(route) && !update && !PUBLIC_TREES.some((tree) => route.startsWith(tree))) return null;
  // A complete current build is authoritative even when it lacks an optional
  // route (notably GPU files). Consult previous only while the current root
  // itself is absent; otherwise two apps' artifacts could be mixed.
  // Asked again, three times at most, as buildTreeFile asks.
  for (let attempt = 0; attempt < 4; attempt++) {
    const was = buildRoot(dist);
    if (!was) continue;
    const { root } = was;
    try {
      const inside = path => {
        const child = relative(root, path);
        return child !== '' && child !== '..' && !child.startsWith(`..${sep}`) && !isAbsolute(child);
      };
      const path = resolve(root, '.' + route);
      if (!inside(path)) return null;
      const real = realpathSync(path);
      // Reject both a symlink file and a file reached through a symlink dir
      // (asked again only if the build moved meanwhile).
      if (real !== path || !inside(real) || !statSync(real).isFile()) { if (stillBuild(dist, was)) return null; continue; }
      return { path: real, route };
    } catch { if (stillBuild(dist, was)) return null; }
  }
  return null;
}

const sameFile = (a, b) => a.dev === b.dev && a.ino === b.ino;
const identity = (path) => statSync(path, { bigint: true });
/** The real path of the build at `dist` (of `.previous` while dist is absent
 * between two renames), or null to ask again: a build put in place as it was
 * looked up can resolve to where the old tree has just gone, so the path must
 * be dist itself (the same file, however its name is spelt). */
function buildRoot(dist) {
  let root;
  try { root = realpathSync(dist); } catch {
    try { root = realpathSync(`${dist}.previous`); return { root, at: identity(root) }; } catch { return null; }
  }
  try { const at = identity(root); return sameFile(at, identity(dist)) ? { root, at } : null; } catch { return null; }
}
/** Whether the build looked up as `was` is still the one there (a refusal
 * then stands; else the build moved meanwhile, and it is asked again). */
const stillBuild = (dist, was) => { const now = buildRoot(dist); return !!now && now.root === was.root && sameFile(now.at, was.at); };

/** Resolve and read together, retrying when a build rename moved the path
 * between those operations. The opened response is wholly old or wholly
 * new; a request never observes the rename window as a synthetic 404. */
function* publishedFile(dist, pathname, unread, head) {
  let route;
  try { route = installRoute(decodeURIComponent(pathname === '/' ? '/index.html' : pathname)); }
  catch { return null; }
  // Immutable generation URLs never consult the current pointer: readers
  // that already opened an older index keep all of that generation's files.
  // A release holds only what its publisher wrote (deploy.mjs `webRootFiles`:
  // a JS-target root adds its content-named chunks and pages), so any name
  // in it is public but a dot path the allowlist does not name.
  const releaseFile = (name) => PUBLIC_FILES.has('/' + name) || !name.split('/').some((part) => part.startsWith('.'));
  const release = /^\/\.exact\/root\/web\/releases\/([0-9a-f]{64})\/(.*)$/.exec(route);
  if (release) {
    const name = release[2] || 'index.html';
    if (!releaseFile(name)) return null;
    try { staticRelative(name); } catch { return null; }
    const rel = `${webReleasePath(release[1])}/${name}`;
    const body = (yield { op: 'get', root: resolve(dist), path: rel });
    return body === null ? null : { path: resolve(dist, rel), route: '/' + name, body: Buffer.from(body, 'base64'), immutable: true, published: true };
  }
  if (route.startsWith('/.exact/') && !INSTALL_PUBLIC.includes(route)) return undefined; // native heads/blobs and the web pointer
  let root = head?.root;
  if (root === undefined) {
    const raw = (yield { op: 'get', root: resolve(dist), path: webRootPath });
    root = raw === null ? null : parseWebRoot(Buffer.from(raw, 'base64'));
    if (head) head.root = root;
  }
  if (!root) return undefined; // a local build, not a deployed root
  const card = root.files.find((file) => '/' + file.name === route);
  if (!card || !releaseFile(card.name)) return null;
  const rel = `${webReleasePath(root.id)}/${card.name}`;
  const value = (yield { op: 'get', root: resolve(dist), path: rel });
  if (value === null) return unread;
  const body = Buffer.from(value, 'base64');
  if (body.length !== card.bytes || sha256(body) !== card.sha256) return unread;
  return { path: resolve(dist, rel), route, body, immutable: false, published: true, inventory: root.files };
}

/** The file at a path, or null. `unread` is the answer for a file that is there and was not read (a read that failed,
 * a published file that is not its card's bytes, a pointer that does not parse), for a caller that tells that from
 * a file that is absent. */
function* staticRead(dist, pathname, unread = null, head) {
  try {
    const published = yield* publishedFile(dist, pathname, unread, head);
    if (published !== undefined) return published;
  } catch { return unread; } // a malformed pointer or a failed read never falls back to stale files
  for (let attempt = 0; attempt < 4; attempt++) {
    // (staticFile asks again itself while a build is put in place.)
    const found = staticFile(dist, pathname);
    if (!found) return null;
    try {
      const bytes = (yield { op: 'get', root: dirname(found.path), path: basename(found.path) });
      if (bytes !== null) return { ...found, body: Buffer.from(bytes, 'base64') };
    }
    catch { /* retry against dist or dist.previous */ }
  }
  return unread;
}

// One route/integrity policy, driven synchronously by build tooling and through
// the resident asynchronous reader by HTTP. Read failures reenter the same guards.
export function readStaticFile(dist, pathname) { return runReads(staticRead(dist, pathname)); }
export function readStaticFileAsync(dist, pathname) { return runReadsAsync(staticRead(dist, pathname)); }
function runReads(reads) {
  let step = reads.next();
  while (!step.done) {
    try { step = reads.next(filesystem(step.value)); }
    catch (error) { step = reads.throw(error); }
  }
  return step.value;
}
async function runReadsAsync(reads) {
  let step = reads.next();
  while (!step.done) {
    try { step = reads.next(await filesystemRead(step.value)); }
    catch (error) { step = reads.throw(error); }
  }
  return step.value;
}

/** Every file a static web build is allowed to expose, relative to its root.
 * Private completion metadata and any unexpected top-level file are omitted.
 * Deploy imports this inventory, so serving and origin publication cannot
 * disagree about whether a build artifact is public. */
export function listPublicFiles(dist) {
  const root = resolve(dist);
  const out = [];
  for (const route of PUBLIC_FILES) if (staticFile(root, route)) out.push(route.slice(1));
  for (const asset of listAssets(root)) {
    if (!staticFile(root, `/${asset.name}`)) {
      throw new Error(`public web file is not safely readable: ${resolve(root, asset.name)}`);
    }
    out.push(asset.name);
  }
  for (const tree of ['rust', 'gpu', 'stages', 'packages', 'modules']) if (existsSync(resolve(root, tree))) for (const name of listStaticFiles(resolve(root, tree))) out.push(`${tree}/${name}`);
  return out.sort();
}

/** Digest cards for the complete public web build. The private completion
 * marker records these after every generated/optional artifact exists. */
export async function publicFileCards(dist) {
  return Promise.all(listPublicFiles(dist).map(async (name) => {
    const found = await readStaticFileAsync(dist, `/${name}`);
    if (!found) throw new Error(`public web file changed while inventorying: ${resolve(dist, name)}`);
    return { name, sha256: createHash('sha256').update(found.body).digest('hex'), bytes: found.body.length };
  }));
}

/** The manifest input identity a completed build records. Binding the whole
 * object means a name, icon, host card, or deploy-policy edit cannot reuse a
 * dist assembled from the prior app.json. */
export function appManifestDigest(app) {
  return createHash('sha256').update(JSON.stringify(app.manifest)).digest('hex');
}

function planAppId(bytes) {
  if (bytes.length < 36 || bytes.subarray(0, 4).toString() !== 'EXPL') return null;
  const idLen = bytes.readUInt32LE(32);
  if (idLen === 0 || 36 + idLen > bytes.length) return null;
  return bytes.subarray(36, 36 + idLen).toString('utf8');
}

// The schema defines the wire layout. The version's high bit requires expanded event records (LLP 1005 §3).
const planFormat = JSON.parse(readFileSync(new URL('../../plan/tables/format.json', import.meta.url), 'utf8'));
const planFormatDigest = createHash('sha256').update('EXACT.PLAN.FORMAT.SHA256.V1\0').update(canonicalBytes(planFormat)).digest().subarray(0, 8);
const planFormatVersion = bytes => bytes.readUInt32LE(4) & 0x7fff_ffff;

const routeBuffers = new WeakMap();
function planRoutes(bytes) {
  if (!routeBuffers.has(bytes)) {
    try { routeBuffers.set(bytes, planRouteTable(bytes)); } catch { routeBuffers.set(bytes, null); }
  }
  return routeBuffers.get(bytes);
}
/** A plan's route table for the hosting rule. A plan this server cannot parse (another format's) is `single`: it is
 * served as a host with a single fallback page serves a site (LLP 1153 D3.2). */
const routePlan = (bytes, read = {}) => { const routes = planRoutes(bytes); return { routes: routes ?? [], single: routes === null, ...read }; };
/** The ordered routes for routes.json (LLP 1153 D3), each with its declared activation, which a route that leaves it to
 * the renderer's inference has none of. An unknown plan format throws. */
export const planRouteTable = bytes => planRows(bytes, 'routes', ['name', 'pattern', 'render', 'activate', 'notfound'])
  .map(({ activate, ...route }) => (activate === 'inferred' ? route : { ...route, activate }));
/** The package views placed by this plan, including tags in conditional branches. */
export const planViewTable = bytes => planRows(bytes, 'views', ['tag', 'extension', 'package', 'displayed', 'binds']);

export function planRows(bytes, name, fields) {
  if (bytes.subarray(0, 4).toString() !== 'EXPL' || planFormatVersion(bytes) !== planFormat.formatVersion
    || !bytes.subarray(8, 16).equals(planFormatDigest)) throw new Error('unknown plan format');
  let at = 32;
  const take = n => { const start = at; at += n; if (at > bytes.length) throw new Error('truncated plan'); return start; };
  const u32 = () => bytes.readUInt32LE(take(4));
  const decoder = new TextDecoder('utf-8', { fatal: true });
  const string = (length = u32()) => decoder.decode(bytes.subarray(take(length), at));
  for (const { codec } of planFormat.header) if (codec === 'string') string(); else take(4);
  const count = u32(), strings = [], members = [], owners = [];
  for (let i = 0; i < count; i++) {
    const tag = u32();
    if (tag < 0x80000000) {
      strings.push(string(tag));
    } else {
      const owner = tag - 0x80000000, member = u32();
      if (owner > owners.length || member > members.length) throw new Error('unknown qualified plan name');
      if (member === members.length) members.push(string());
      if (owner === owners.length) owners.push(bytes.subarray(take(32), at).toString('hex'));
      strings.push(`${members[member]}#${owners[owner]}`);
    }
  }
  if (!name) return strings;
  take(u32()); // code pool
  take(u32()); // data pool
  const width = codec => {
    const kind = codec.split(':')[0];
    if (['u8', 'bool', 'enum'].includes(kind)) return 1;
    if (kind === 'u16') return 2;
    if (['u32', 'i32', 'str', 'idx', 'opt'].includes(kind)) return 4;
    if (['f64', 'range', 'code', 'bytes'].includes(kind)) return 8;
    throw new Error('unknown plan codec');
  };
  const rows = [];
  for (const table of planFormat.tables) {
    const count = u32(), size = table.fields.reduce((n, field) => n + width(field.codec), 0);
    const start = take(count * size);
    if (table.name !== name) continue;
    for (let i = 0; i < count; i++) {
      let offset = start + i * size;
      const row = {};
      for (const field of table.fields) {
        if (fields.includes(field.name)) {
          let value;
          if (field.codec === 'str') value = strings[bytes.readUInt32LE(offset)];
          else if (field.codec === 'bool') value = [false, true][bytes[offset]];
          else value = planFormat.enums[field.codec.slice(5)][bytes[offset]];
          if (value === undefined) throw new Error(`invalid ${name} ${field.name}`);
          row[field.name] = value;
        }
        offset += width(field.codec);
      }
      rows.push(row);
    }
  }
  if (at !== bytes.length) throw new Error('trailing plan bytes');
  return rows;
}
const servedRoutePlans = new Map();
const rememberRoutePlan = (key, entry) => {
  if (servedRoutePlans.size >= 32) servedRoutePlans.delete(servedRoutePlans.keys().next().value);
  servedRoutePlans.set(key, entry);
  return entry.plan;
};
function routeFileIdentity(dist, files) {
  const was = buildRoot(dist);
  if (!was) return null;
  const stamp = name => {
    try {
      const s = lstatSync(resolve(was.root, name), {bigint: true});
      return [s.dev, s.ino, s.size, s.mtimeNs, s.ctimeNs, s.mode].join(':');
    } catch (error) { if (error.code === 'ENOENT') return '-'; throw error; }
  };
  const stamps = files.map(stamp);
  return { key: [was.root, was.at.dev, was.at.ino, ...stamps].join('|'), missing: stamps.every(value => value === '-') };
}
/** The route table of a JS-target build, from the `routes.json` its build writes from the plan: `[]` for none, or
 * for one this does not parse (no route is then declared), and null when it cannot be read: a read that fails, or
 * a build that moves under it, is asked again, four times in all. Checked as `servedRoutePlan` checks a plan. */
function* servedRouteTable(dist) {
  const key = `routes:${resolve(dist)}`;
  for (let attempt = 0; attempt < 4; attempt++) {
    let identity, bytes;
    try {
      identity = routeFileIdentity(dist, ['routes.json'])?.key;
      if (!identity) return [];
      const cached = servedRoutePlans.get(key);
      if (cached?.identity === identity) return cached.plan;
      bytes = yield {op: 'get', root: resolve(dist), path: 'routes.json'};
      if (routeFileIdentity(dist, ['routes.json'])?.key !== identity) continue;
    } catch { continue; }
    let routes = [], kept = new Set(), callback = AUTH_CALLBACK;
    try {
      const table = bytes === null ? null : JSON.parse(Buffer.from(bytes, 'base64').toString('utf8'));
      if (Array.isArray(table?.routes) && table.routes.every((r) => typeof r?.pattern === 'string')) routes = table.routes.map((r) => ({pattern: r.pattern, notfound: r.notfound === true, render: r.render}));
      kept = new Set(Object.values(table?.files ?? {}).filter((name) => typeof name === 'string').map((name) => `/${name}`));
      if (authCallbackValid(table?.authCallback)) callback = table.authCallback;
    } catch { /* not a route table */ }
    return rememberRoutePlan(key, {identity, plan: routes, kept, callback});
  }
  return null;
}
/** The routes of the files the build at `dist` names by content (`routes.json` `files`, LLP 1153.004 D6), read with its
 * route table: a client may keep them for good; and the path of its sign-in callback page (`routes.json` `authCallback`). */
function* servedContentRoutes(dist) {
  yield* servedRouteTable(dist);
  return servedRoutePlans.get(`routes:${resolve(dist)}`) ?? { kept: new Set(), callback: AUTH_CALLBACK };
}
export const authCallbackHeaders = { 'cache-control': 'no-store', 'referrer-policy': 'no-referrer' }; // the sign-in callback's (LLP 1069.006 D4)
/** The route table a static root's plan declares, or `{ routes: [] }` where it has none (a local directory with no
 * plan, or a captured published inventory that lists none). Null for a plan that is there and was not read. A local
 * root checks the build and plan before and after the read: a producer may rewrite a local plan without replacing
 * its build directory. */
function* servedRoutePlan(dist, head) {
  if (head?.root) {
    const root = head.root, card = root.files.find((file) => file.name === 'app.plan');
    if (!card) return { routes: [] };
    const key = `plan:${resolve(dist)}:${root.id}:${card.sha256}`;
    const cached = servedRoutePlans.get(key);
    if (cached) return cached.plan;
    const plan = yield* staticRead(dist, '/app.plan', UNREAD, head);
    return !plan || plan === UNREAD ? null : rememberRoutePlan(key, { plan: routePlan(plan.body) });
  }
  const key = `plan:${resolve(dist)}`, files = ['app.plan'];
  for (let attempt = 0; attempt < 4; attempt++) {
    try {
      const snapshot = routeFileIdentity(dist, files);
      // No build root just now (one is being put in place): asked again.
      if (!snapshot) continue;
      if (snapshot.missing) return { routes: [] };
      const identity = snapshot.key, cached = servedRoutePlans.get(key);
      if (cached?.identity === identity) return cached.plan;
      const plan = yield* staticRead(dist, '/app.plan', null, head);
      if (routeFileIdentity(dist, files)?.key !== identity) continue;
      return plan ? rememberRoutePlan(key, { identity, plan: routePlan(plan.body) }) : null;
    } catch { return null; }
  }
  return null;
}

/** Whether the complete build at `dist` belongs to `app`. The completion
 * marker, public envelope, and named plan must all agree with the requested
 * manifest identity before dev starts that app's resident compiler. */
export async function builtAppMatches(dist, app) {
  try {
    if (!app?.id || !app?.displayName) return false;
    const root = realpathSync(dist);
    const markerPath = resolve(root, '.exact-build.json');
    if (realpathSync(markerPath) !== markerPath || !statSync(markerPath).isFile()) return false;
    const marker = JSON.parse(readFileSync(markerPath, 'utf8'));
    const js = marker.target === 'js';
    const files = js ? buildFileCards(root) : await publicFileCards(root);
    const names = new Set(files.map((file) => file.name));
    if ((js ? [...JS_BUILD_FILES, builtFile(root, 'app.js')] : REQUIRED_BUILD_FILES).some((name) => !names.has(name))) return false;
    if (!Array.isArray(marker.files) || marker.files.length !== files.length
      || files.some((file, i) => marker.files[i]?.name !== file.name
        || marker.files[i]?.sha256 !== file.sha256 || marker.files[i]?.bytes !== file.bytes
        || Object.keys(marker.files[i]).sort().join(',') !== 'bytes,name,sha256')) return false;
    const identity = marker.exactBuild === 1 && marker.app?.id === app.id
      && marker.app.name === app.displayName && marker.manifestSha256 === appManifestDigest(app);
    // A JS-target build (LLP 1071) has no envelope; its plan names the app.
    if (js) return identity && planAppId(readFileSync(resolve(root, 'app.plan'))) === app.id;
    const found = await readStaticFileAsync(dist, '/exact.json');
    const plan = await readStaticFileAsync(dist, '/app.plan');
    if (!found || !plan) return false;
    const envelope = JSON.parse(found.body.toString('utf8'));
    const digest = createHash('sha256').update(plan.body).digest('hex');
    return envelope.exact === 1 && envelope.app?.id === app.id
      && envelope.app.name === app.displayName && planAppId(plan.body) === app.id
      && envelope.plan?.url === './app.plan'
      && envelope.plan.sha256 === digest && envelope.plan.bytes === plan.body.length
      && identity;
  } catch { return false; }
}

// A JS-target build (LLP 1071, `host/web-js/build.mjs`) is whatever its
// bundler wrote — the entry and chunks, named by content (`routes.json`),
// pages at their locations — so the local tools list and serve it as a tree:
// every regular file whose path has no dot component, never through a
// symlink. Its completion marker (`host/web/build.mjs`) says `target: 'js'`.
const JS_BUILD_FILES = ['routes.json', 'app.plan', 'index.html'];
export function listBuildFiles(dist) {
  const root = realpathSync(dist), out = [];
  const walk = (sub) => {
    for (const entry of readdirSync(resolve(root, sub), { withFileTypes: true })) {
      if (entry.name.startsWith('.')) continue;
      const name = sub ? `${sub}/${entry.name}` : entry.name;
      if (entry.isDirectory()) walk(name);
      else if (entry.isFile()) out.push(name);
    }
  };
  walk('');
  return out.sort();
}
export const buildFileCards = (dist) => listBuildFiles(dist).map((name) => {
  const bytes = readFileSync(resolve(dist, name));
  return { name, sha256: sha256(bytes), bytes: bytes.length };
});
/** Publish a private stage on the same volume under `dist.lock` so concurrent builds stay whole.
 * A server can read `dist.previous` during the swap. */
export function replaceBuild(stage, dist, beforeSwap) {
  mkdirSync(dirname(dist), { recursive: true });
  withLock(`${dist}.lock`, () => {
    beforeSwap?.();
    // Before `.previous` goes: it may be the only tree left by a swap that
    // was killed between its renames.
    if (!realDirectory(stage)) throw new Error(`${stage}: no build to put in place`);
    const foreign = foreignBeside(dist);
    if (foreign) throw new Error(foreign);
    // No dist (that swap's state): the stage in place first, then `.previous` gone.
    if (!existsSync(dist)) {
      renameSync(stage, dist);
      // This swap did not move `.previous`; another process may have created it during the rename.
      const foreign = foreignBeside(dist);
      if (foreign) throw new Error(foreign);
      keepGeneration(`${dist}.previous`, dist);
      reapGenerations(dist);
      return;
    }
    rmSync(`${dist}.previous`, { recursive: true, force: true });
    // One step where the system has one: dist is the new tree from one
    // instant to the next, never absent, and the old tree is left at the
    // stage's path. Else two renames, between which a reader falls back to
    // `.previous`.
    // The build replaced is kept by its generation while its pages may still ask for its files (generations.mjs).
    if (realDirectory(dist) && exchangeDirectories(stage, dist)) { keepGeneration(stage, dist); reapGenerations(dist); return; }
    renameSync(dist, `${dist}.previous`);
    try { renameSync(stage, dist); }
    catch (error) { if (existsSync(`${dist}.previous`)) renameSync(`${dist}.previous`, dist); throw error; }
    keepGeneration(`${dist}.previous`, dist); reapGenerations(dist);
  });
}

const realDirectory = (path) => { try { return lstatSync(path).isDirectory(); } catch { return false; } };
let exchangeCall, exchangeSaid = false;
/** Whether builds are put in place in one step in directory `dir` (a
 * test's question): two directories made there and exchanged. */
export function directoryExchange(dir) {
  const a = resolve(dir, '.exchange-a'), b = resolve(dir, '.exchange-b');
  try { mkdirSync(a); mkdirSync(b); writeFileSync(resolve(a, 'a'), ''); return exchangeDirectories(a, b) && existsSync(resolve(b, 'a')); }
  finally { rmSync(a, { recursive: true, force: true }); rmSync(b, { recursive: true, force: true }); }
}
/** Exchange directories `a` and `b` in one step (macOS `renamex_np`
 * RENAME_SWAP, Linux `renameat2` RENAME_EXCHANGE): whether it was done.
 * Not where the system has none (another OS, a filesystem without it, a
 * runtime with no FFI), said once; the caller then renames twice. */
function exchangeDirectories(a, b) {
  if (exchangeCall === undefined) {
    exchangeCall = null;
    // EXACT_DIRECTORY_EXCHANGE=0 (a test's): the two renames.
    if (process.env.EXACT_DIRECTORY_EXCHANGE !== '0') try {
      const { dlopen, FFIType } = import.meta.require('bun:ffi');
      // A NUL-ended path, passed as the buffer itself (alive through the call).
      const path = (p) => Buffer.from(`${p}\0`);
      if (process.platform === 'darwin') {
        const { symbols } = dlopen('/usr/lib/libSystem.B.dylib', { renamex_np: { args: [FFIType.ptr, FFIType.ptr, FFIType.u32], returns: FFIType.i32 } });
        exchangeCall = (x, y) => symbols.renamex_np(path(x), path(y), 2) === 0;
      } else if (process.platform === 'linux') {
        // glibc's wrapper (2.28 on), else the system call by its number.
        try {
          const { symbols } = dlopen('libc.so.6', { renameat2: { args: [FFIType.i32, FFIType.ptr, FFIType.i32, FFIType.ptr, FFIType.u32], returns: FFIType.i32 } });
          exchangeCall = (x, y) => symbols.renameat2(-100, path(x), -100, path(y), 2) === 0;
        } catch {
          const number = { x64: 316, arm64: 276 }[process.arch];
          const { symbols } = dlopen('libc.so.6', { syscall: { args: [FFIType.i64, FFIType.i64, FFIType.ptr, FFIType.i64, FFIType.ptr, FFIType.u64], returns: FFIType.i64 } });
          if (number) exchangeCall = (x, y) => Number(symbols.syscall(number, -100, path(x), -100, path(y), 2)) === 0;
        }
      }
    } catch { exchangeCall = null; }
  }
  const done = exchangeCall?.(a, b) ?? false;
  if (!done && !exchangeSaid) { exchangeSaid = true; console.log(`${b}: not exchanged in one step (no exchange here, or refused on this volume), so put in place by two renames`); }
  return done;
}

/** Whether the build at `dist` is the JS target's. */
export function jsTargetBuild(dist) {
  try { return JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8')).target === 'js'; }
  catch { return false; }
}
/** A file of a JS-target build for a request path, by the hosting rule (LLP 1153 D3): the file, or a directory's
 * index.html (a page rendered at build); else, for an HTML navigation (`acceptsHTML`) whose path a route in the
 * build's `routes.json` matches, `shell.html`. With `miss`, a request the rule finds nothing for gets the build's
 * `404.html`, else, for a navigation to a page, the shell, whose client draws the notfound route; either marked
 * `status: 404`; and a navigation's other spelling of a page's path gets `status: 301` and the page's `location`. The
 * previous build answers during a rebuild's rename. */
export function buildTreeFile(dist, pathname, accept = '', { miss = false } = {}) { return runReads(treeFile(dist, pathname, accept, miss)); }
export function buildTreeFileAsync(dist, pathname, accept = '', { miss = false } = {}) { return runReadsAsync(treeFile(dist, pathname, accept, miss)); }
function* treeFile(dist, pathname, accept, miss) {
  let path;
  try { path = installRoute(decodeURIComponent(pathname)); } catch { return null; }
  // Hidden paths serve only a declared build page, the auth callback (LLP 1069.006 D4: `/.exact/auth/…`), the
  // install pages and their data (LLP 1030.003 D6a), or the deep-link association file (`PUBLIC_FILES`).
  if (!path.startsWith('/') || path.includes('\\') || path.includes('\0') || path.split('/').some(part => part === '.' || part === '..')) return null;
  const hidden = !PUBLIC_FILES.has(path) && path.replace(/^\/\.exact\/auth\//, '/').split('/').some(part => part.startsWith('.'));
  const navigation = acceptsHTML(accept);
  // Asked again, three times at most: a build put in place as it was looked up
  // moves the tree it resolved away under it (its files then resolve to
  // where the old tree went).
  for (let attempt = 0; attempt < 4; attempt++) {
    const was = buildRoot(dist);
    if (!was) continue;
    const { root } = was, prefix = root.endsWith(sep) ? root : root + sep;
    // A file's route is its path in the tree: `/oauth//callback` and `/oauth/callback/` are typed, cached and
    // marked as the callback page they resolve to.
    const file = (route) => {
      const at = resolve(root, '.' + route);
      try { if (at.startsWith(prefix) && realpathSync(at) === at && statSync(at).isFile()) return { path: at, route: '/' + at.slice(prefix.length).split(sep).join('/') }; } catch { /* none */ }
      return null;
    };
    const named = filePathOf(pathname).replace(/\/?$/, '/index.html'), decoded = path.replace(/\/?$/, '/index.html');
    let index = file(named);
    // A hidden path is only a build route's page, whose file keeps its escapes; an asset directory's is decoded.
    if (hidden || (!index && named !== decoded && !/%2f/i.test(pathname))) {
      const routes = yield* servedRouteTable(root);
      if (!stillBuild(dist, was)) continue;
      const built = routes?.[matchPattern(routes, canonical(pathname))]?.render === 'build';
      if (hidden) return built ? index : null;
      if (!built) index = file(decoded);
    }
    const exact = /%2f/i.test(pathname) ? null : file(path);
    if (exact) {
      const { kept, callback } = yield* servedContentRoutes(root);
      if (!stillBuild(dist, was)) continue;
      return { ...exact, ...(kept.has(exact.route) ? { immutable: true } : {}), ...(callbackRoute(exact.route, callback) ? { callback: true } : {}) };
    }
    const routes = navigation ? yield* servedRouteTable(root) : [];
    if (navigation && !stillBuild(dist, was)) continue;
    const result = yield* hostedPage(pathname, {
      navigation, miss, routes, index, renderRequests: true, file: function* (route) { return file(route); },
    });
    if (result || routes === null) return result;
    // None there: asked again only if the build moved meanwhile.
    if (stillBuild(dist, was)) return null;
  }
  return null;
}
/** Whether a request may be for a page: a browser's navigation, or one taking any type at a path naming no file. */
const asksPage = (req, pathname) => acceptsHTML(req.headers.accept) || (!!pathname && acceptsHTML(req.headers.accept, { wildcard: true }) && appDocumentPath(pathname));
/** A JS-target build's file for a request, from the build the page booted (generations.mjs): a document names its
 * generation in its base, and a path under one, or any path for a drive's `pinned` one, is read from that build. A
 * generation kept no more is 410, which the page's glue answers by loading the page again. With `pages` (`serve`'s
 * `workerPages`, LLP 1153 D3.4), a `render=request` or `cached` route's page is rendered for the request in place of
 * its shell. With `compression` (`serve`'s, `compressionCache`), it is a site's server: a page goes compressed as the
 * reader accepts, and a file as its warmed variant, revalidated by its ETag; else (the drivers, the dev server) every
 * response is identity and never kept. */
export async function serveBuildTree(dist, req, res, { base = buildBase(dist), pinned = null, pages = null, compression = null } = {}) {
  // The raw target is refused as serveStatic refuses it (an encoded dot
  // segment); a parsed URL would resolve one into another route.
  const target = webRequestURL(req.url);
  if (target && base !== '/' && target.pathname === base.slice(0, -1)) {
    res.writeHead(308, { location: base + target.search, 'cache-control': 'no-store' }); res.end(); return;
  }
  // Crawlers and association protocols discover these files at the origin root: a file there, never the site's page for a miss.
  if (target && base !== '/' && /^(?:\/\.well-known\/(?:apple-app-site-association|assetlinks\.json)|\/robots\.txt)$/.test(target.pathname)) {
    return serveStatic(dist, req, res, undefined, compression, { pages: false });
  }
  if (target && withoutBase(target.pathname, base) === null) { res.writeHead(404, { 'cache-control': 'no-store' }); res.end(); return; }
  const renderFailed = error => {
    console.error(`render ${target.pathname}: ${error.message}`);
    res.writeHead(500, { 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }); res.end('This page could not be rendered.\n');
  };
  // A waiting page's answers, kept by the renderer that made it (render.mjs `deferredAnswers`, LLP 1048.007 D10).
  let answers;
  try { answers = target && await pages?.answers?.(withoutBase(target.pathname, base)); } catch (error) { return renderFailed(error); }
  if (answers) return sendStaticBody(req, res, answers.body, { 'content-type': answers.status === 200 ? 'application/json' : 'text/plain; charset=utf-8', 'cache-control': answers.status === 200 ? 'private, max-age=3600, immutable' : 'no-store' }, answers.status);
  const under = target && generationPath(target.pathname, base), path = under?.path ?? (target && withoutBase(target.pathname, base)), prefix = under ? target.pathname.slice(0, -path.length) : base.slice(0, -1);
  const negotiated = !!target && under !== 'bad' && !extname(path), markdown = negotiated && prefersMarkdown(req.headers.accept) ? await servedFile(dist, `${prefix}${path.replace(/\/+$/, '') || '/index'}.md`, req.headers.accept, { pinned, base }) : null;
  let r = markdown?.status === 200 && markdown.route.endsWith('.md') ? markdown : target ? await servedFile(dist, target.pathname, req.headers.accept, { pinned, base }) : { status: 404 };
  // A request taking any type (curl's) is answered as a navigation where that is a page rendered for it, as any
  // server rendering pages answers it; a route the client draws stays a browser's.
  if (pages && target && r !== markdown && asksPage(req, path) && !acceptsHTML(req.headers.accept)) {
    const page = await servedFile(dist, target.pathname, 'text/html', { pinned, base });
    if (page.status === 301 || page.route === '/shell.html' && ['request', 'cached'].includes(page.render)) r = page;
  }
  if (markdown && r.status === 404 && (await servedFile(dist, target.pathname, 'text/html', { pinned, base })).status === 404) {
    const missing = await servedFile(dist, `${prefix}/404.md`, req.headers.accept, { pinned, base });
    if (missing.status === 200 && missing.route === '/404.md') r = { ...missing, status: 404 };
  }
  if (r.status === 301) return sendNoFile(req, res, target, r);
  if (r.status === 410) { res.writeHead(410, { 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }); res.end(`build generation ${r.id} is no longer kept here: load the page again\n`); return; }
  if (pages && [200, 404].includes(r.status) && r.route === '/shell.html' && ['request', 'cached'].includes(r.render) && ['GET', 'HEAD'].includes(req.method)) {
    let page = null;
    // A HEAD has no body to send the head of before the render.
    const header = (name) => (name === 'sec-fetch-dest' && req.method === 'HEAD' ? undefined : req.headers[name]);
    try { page = await pages(r.id, webPathQuery({ pathname: r.location ? withBase(r.location, base) : target.pathname, search: target.search, href: target.href }), header); }
    catch (error) { return renderFailed(error); }
    if (page) {
      const headers = { 'content-type': page.contentType ?? 'text/html; charset=utf-8', 'cache-control': page.cacheControl, ...(page.acceptCH ? { 'accept-ch': page.acceptCH } : {}), ...(page.retryAfter ? { 'retry-after': page.retryAfter } : {}), ...(page.serverTiming ? { 'server-timing': page.serverTiming } : {}) };
      // A page made for this request is compressed as it goes: brotli at quality 5 takes a few milliseconds for a
      // page and is a tenth of its size, which the reader's first paint waits on (LLP 1048.007 D6). A range counts the page's own bytes, as a file's.
      const accepted = compression ? acceptedEncodings(req.headers['accept-encoding']) : new Set();
      const encoding = !page.stream && page.status === 200 && byteRange(req) ? undefined : ['br', 'gzip'].find(name => accepted.has(name));
      const vary = [compression && 'Accept-Encoding', negotiated && 'Accept', ...(page.vary ?? '').split(', ').filter(v => v && v !== 'Accept-Encoding' && v !== 'Accept')].filter(Boolean).join(', ');
      if (page.stream) {
        // A navigation's head, sent before the render settles (LLP 1048.005), each part flushed through the encoder.
        res.writeHead(page.status, { ...headers, ...(vary ? { vary } : {}), ...(encoding ? { 'content-encoding': encoding } : {}) });
        const z = encoding === 'br' ? createBrotliCompress({ params: { [zlib.BROTLI_PARAM_QUALITY]: 5 } }) : encoding ? createGzip() : null;
        z?.pipe(res);
        // Read to its end even when the reader has gone: the render disposes its realm when it finishes.
        for await (const part of page.stream) if (!res.destroyed) await new Promise(ok => (z ? (z.write(part), z.flush(ok)) : res.write(part, ok)));
        if (z) z.end(); else res.end();
        return;
      }
      const body = compressPage(page.html, encoding);
      sendStaticBody(req, res, body, { ...headers, ...(vary ? { vary } : {}), ...(encoding ? { 'content-encoding': encoding } : {}) }, page.status);
      return;
    }
  }
  if (!r.body) return sendNoFile(req, res, target, r,
    async () => (await servedFile(dist, target.pathname, 'text/html', { pinned, base })).status);
  const type = webContentType(r.route, r.callback), callback = r.callback ? authCallbackHeaders : {}, file = Buffer.isBuffer(r.body) ? r.body : Buffer.from(r.body);
  const body = withPageReferences(file, r, target);
  if (!compression || r.status !== 200) { sendStaticBody(req, res, body, { 'content-type': type, 'cache-control': 'no-store', ...(negotiated ? { vary: 'Accept' } : {}), ...callback }, r.status); return; }
  const digest = bodyDigest(body);
  const visit = body !== file;
  const encoding = fileEncoding(req, compressible(type) && compression, digest, body, visit);
  const headers = { 'content-type': type, 'cache-control': r.immutable ? 'public, max-age=31536000, immutable' : 'no-cache', etag: `"${digest}${encoding ? `-${encoding}` : ''}"`,
    ...(compressible(type) || negotiated ? { vary: [negotiated && 'Accept', compressible(type) && 'Accept-Encoding'].filter(Boolean).join(', ') } : {}), ...(encoding ? { 'content-encoding': encoding } : {}), ...callback };
  if (matchesETag(req.headers['if-none-match'], headers.etag)) {
    const { 'content-type': _, 'content-encoding': __, ...validators } = headers;
    res.writeHead(304, validators); res.end(); return;
  }
  sendStaticBody(req, res, encoding ? (visit ? compressPage(body, encoding) : compression.get(digest, encoding)) : body, headers);
}

const assetTrees = (rust) => ['assets', 'deck', 'shaders', 'plans', 'activities', ...(rust ? ['rust'] : [])];

/** Capture every bundle asset tree through the owned filesystem reader. */
export function captureAssets(dir, rust = false) {
  const files = new Map();
  for (const tree of assetTrees(rust)) {
    for (const [relative, bytes] of filesystemTree(resolve(dir, tree)) ?? []) files.set(`${tree}/${relative}`, bytes);
  }
  return files;
}

/** Static builds and dev generations authenticate the same captured bytes. */
export function assetCards(files) {
  return [...files].map(([name, bytes]) => ({ name, url: `./${name}`, sha256: createHash('sha256').update(bytes).digest('hex'), bytes: bytes.length }))
    .sort((a, b) => Buffer.compare(Buffer.from(a.name), Buffer.from(b.name)));
}

/** Every regular file below `dir`'s `trees` whose every name there `keep` admits, through no symbolic link, named from `dir`. */
export function assetNames(dir, trees, keep = () => true) {
  const walk = (sub) => readdirSync(resolve(dir, sub), { withFileTypes: true }).flatMap((entry) => {
    const rel = `${sub}/${entry.name}`;
    return !keep(entry.name) ? [] : entry.isDirectory() ? walk(rel) : entry.isFile() ? [rel] : [];
  });
  return trees.filter((tree) => optionalInfo(resolve(dir, tree))?.isDirectory()).flatMap(walk);
}

/** Every file under assets/, deck/, shaders/ and plans/, sorted by name.
 * Read and digested here, one file at a time: a build of a large asset tree
 * must not pass every byte through the filesystem reader's reply. */
export function listAssets(dir, rust = false, extraTrees = []) {
  return assetNames(dir, [...assetTrees(rust), ...extraTrees]).map((name) => {
    const bytes = readFileSync(resolve(dir, name));
    return { name, url: `./${name}`, sha256: createHash('sha256').update(bytes).digest('hex'), bytes: bytes.length };
  }).sort((a, b) => Buffer.compare(Buffer.from(a.name), Buffer.from(b.name)));
}

/** A dev generation's identity (LLP 1007 §6): the SHA-256 of the canonical
 * JSON of its plan, asset, module and Rust cards, each by its name, digest
 * and length, assets in UTF-8 order, as a client checks it (host/web/dev.js
 * `fetchGeneration`), never by its url (an asset card captured from disk
 * carries one). */
export function devGenerationDigest(plan, assets, module = null, rust = null) {
  const card = ({ bytes, sha256 }) => ({ bytes, sha256 });
  return createHash('sha256').update(canonicalBytes({
    plan: card(plan), assets: assets.map(({ name, sha256, bytes }) => ({ name, sha256, bytes })).sort((a, b) => Buffer.compare(Buffer.from(a.name), Buffer.from(b.name))),
    ...(module ? { module: Object.fromEntries(Object.entries(module).map(([key, value]) => [key, card(value)])) } : {}),
    ...(rust ? { rust: Object.fromEntries(Object.entries(rust).map(([kind, v]) => [kind, { module: card(v.module), receipt: card(v.receipt), ...(kind !== 'wasm' ? { target: v.target } : {}) }])) } : {}),
  })).digest('hex');
}

/** The one web envelope producer for static builds and the live dev overlay.
 * App identity comes from the plan header; the human name comes from the
 * manifest's cross-platform `app.name`, never the internal crate slug. */
export function webEnvelope(app, bytes, assets, live = {}) {
  const appId = planAppId(bytes);
  if (!appId) throw new Error('the web envelope needs a valid Exact plan with a nonempty app id');
  if (appId !== app.id) throw new Error(`the web plan is for ${appId}, not manifest app ${app.id}`);
  return {
    exact: 1,
    app: { id: appId, name: app.displayName },
    plan: { url: './app.plan', sha256: createHash('sha256').update(bytes).digest('hex'), bytes: bytes.length,
      formatVersion: planFormatVersion(bytes), kernelSchema: bytes.readBigUInt64LE(16).toString(16).padStart(16, '0') },
    assets,
    ...live,
  };
}

/** The media type of each extension this server names. The render host names the same (`content_type`, host/render/src/files.rs). */
export const WEB_CONTENT_TYPES = {
  '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.mjs': 'text/javascript', '.json': 'application/json',
  '.txt': 'text/plain; charset=utf-8', '.md': 'text/markdown; charset=utf-8', '.xml': 'application/xml', '.wasm': 'application/wasm', '.plan': 'application/vnd.exact.plan',
  '.mp4': 'video/mp4', '.webm': 'video/webm', '.vtt': 'text/vtt', '.wav': 'audio/wav', '.mp3': 'audio/mpeg', '.m4a': 'audio/mp4', '.aac': 'audio/aac', '.ogg': 'audio/ogg', '.oga': 'audio/ogg',
  '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.pdf': 'application/pdf',
  '.svg': 'image/svg+xml', '.ttf': 'font/ttf', '.otf': 'font/otf', '.woff': 'font/woff', '.woff2': 'font/woff2', '.wgsl': 'text/wgsl',
  // A game's baked assets (game/README "Assets"): binary, and compressible. Warming brotli-11 variants of every family (rivals: 43 MiB)
  // takes CPU time at server start, off the request path; a request before its variant exists gets identity bytes.
  '.model': 'application/vnd.exact.model', '.tex': 'application/vnd.exact.texture',
};
export function webContentType(route, callback = false) { // the sign-in callback page or its script (LLP 1069.006 D4)
  if (route === '/exact.json') return 'application/vnd.exact.envelope+json';
  if (route === '/manifest.json') return 'application/manifest+json';
  if (route === '/.well-known/apple-app-site-association') return 'application/json';
  if (route === AUTH_CALLBACK || (callback && !route.endsWith('.js'))) return 'text/html';
  return WEB_CONTENT_TYPES[extname(route).toLowerCase()] ?? 'application/octet-stream';
}

/** Cache policy is enforced by the supported origin server, not metadata
 * dropped on the floor by a directory copy. Content-addressed files are
 * immutable; the update protocol's heads and pointers under `.exact/` are
 * never stored; every other name — the page, its install pages, a local
 * build's canonical files — is revalidated against its ETag each load. */
export function webCacheControl(found) {
  if (found.immutable || /^\/\.exact\/blobs\/[0-9a-f]{64}$/.test(found.route)
    || /^\/\.exact\/[^/.]+\/[^/.]+\/releases\/[^/.]+\.json$/.test(found.route)) return 'public, max-age=31536000, immutable';
  return found.route.startsWith(UPDATE_TREE) && !INSTALL_PUBLIC.includes(found.route) ? 'no-store' : 'no-cache';
}

/** Warm every compressible file the server will answer for: a local build's public files, a published root's current
 * release, or (`js`) every file a JS-target build's server sends by name, each as that server reads it. */
export { compressionCache };
export async function warmCompression(dist, compression, js = false) {
  let names = []; try { names = listPublicFiles(dist); } catch { /* none */ }
  if (js) names = [...new Set([...names, ...treeNames(dist)])];
  else if (!names.includes('app.wasm')) {
    try { names = parseWebRoot(readFileSync(resolve(dist, webRootPath))).files.map(card => card.name); } catch { return 0; }
  }
  let warmed = 0;
  await Promise.all(names.filter(name => compressible(webContentType('/' + name))).map(async name => {
    const found = await (js ? servedFile(dist, buildBase(dist) + name.split('/').map(encodeURIComponent).join('/')) : readStaticFileAsync(dist, '/' + name));
    if (found?.body && (found.status ?? 200) === 200) { await compression.warm(bodyDigest(found.body), Buffer.isBuffer(found.body) ? found.body : Buffer.from(found.body)); warmed++; }
  }));
  return warmed;
}

/** In place of a file that is there and was not read (`staticRead`). */
const UNREAD = new Error('a file that is there was not read');
// @ref LLP 1038 D7 — resolve exact files before negotiating a page or its native envelope.
/** A static root's answer for a request path, by the hosting rule (`hostedPage`): a published root's, or a build
 * directory's. `found` is the file to send with `status`, and null for an answer with no body (`sendNoFile`: `location`
 * with a 301, and `page` where a navigation here gets a page). `index`: the path is the app's document or one of its
 * locations, so the answer varies by `Accept`. The dev loop passes the plan it admitted and answers the envelope
 * itself (`liveEnvelope`). Without `pages` the answer is a file at the path or none. */
export async function readWebRequest(dist, pathname, accept = '', { admittedPlan, liveEnvelope = false, pages = true } = {}) {
  if (!webRequestURL(pathname)) return { found: null, index: false, status: 404 };
  // Capture the published head once so the file lookup, route plan, documents and envelope all read one release.
  const head = {};
  let found = await runReadsAsync(staticRead(dist, pathname, UNREAD, head));
  // A file that is there and was not read is no answer yet (503), and never another page in its place.
  const unread = found === UNREAD;
  if (unread) found = null;
  if (!pages) return { found, index: false, status: found ? 200 : unread ? 503 : 404 };
  if (!found && !unread && reservedPath(decodeURIComponent(pathname))) return { found: null, index: false, status: 404 };
  const navigation = acceptsHTML(accept), wantsEnvelope = accept.includes('application/vnd.exact.envelope+json');
  let index = pathname === '/' || pathname === '/index.html' || found?.route === '/index.html'
    || (!found && !unread && appDocumentPath(pathname, navigation));
  if (unread) return { found: null, index, status: 503 };
  // Dev generations can carry a plan newer than the build on disk.
  const routePlanHere = async () => admittedPlan === undefined ? runReadsAsync(servedRoutePlan(dist, head)) : admittedPlan === null ? { routes: [] } : routePlan(admittedPlan);
  let plan = null, page = false;
  if (!found && (navigation || wantsEnvelope) && !(index && wantsEnvelope)) {
    plan = await routePlanHere();
    // A plan that is there and was not read is no answer yet for a request its routes decide.
    if (!plan) return { found: null, index, status: 503 };
    // A declared route makes a dotted path a location: for a navigation as `appDocumentPath` says, and for a request
    // that takes the envelope alone where a route matches it.
    index ||= navigation ? appDocumentPath(pathname, true, plan.routes) : matchPattern(plan.routes, canonical(pathname)) >= 0;
  }
  if (index && wantsEnvelope) {
    if (liveEnvelope) return { found: null, index, status: 200, envelope: true };
    const release = found?.immutable && /^\/\.exact\/root\/web\/releases\/[0-9a-f]{64}\//.exec(decodeURIComponent(pathname));
    const route = release ? release[0] + 'exact.json' : '/exact.json';
    found = await runReadsAsync(staticRead(dist, route, UNREAD, head));
    if (found === UNREAD) return { found: null, index, status: 503 };
    // An envelope resolves against its response URL, not HTML's <base>.
    // A deep location must still name the root's payloads (1023 D2).
    if (found && !found.published && route === '/exact.json' && pathname !== '/' && pathname !== '/index.html') {
      const body = JSON.stringify(JSON.parse(found.body), (key, value) => {
        if (key !== 'url' || typeof value !== 'string') return value;
        const url = new URL(value, 'http://exact.invalid/');
        return url.origin === 'http://exact.invalid' ? url.pathname + url.search + url.hash : value;
      });
      found = { ...found, body: Buffer.from(body) };
    }
    return { found, index, status: found ? 200 : 404 };
  }
  if (!found) {
    // A document of the root: null where it has none, `UNREAD` where it is there and was not read.
    const document = function* (name) {
      const held = yield* staticRead(dist, name, UNREAD, head);
      return held === null && !head.root && existsSync(resolve(dist, name.slice(1))) ? UNREAD : held;
    };
    const rule = (asked) => hostedPage(pathname, { routes: plan?.routes ?? null, single: plan?.single, ...asked });
    let result;
    try {
      result = await runReadsAsync(rule({ navigation, miss: true, file: function* (route) {
        let held = yield* document(route);
        // A build that rendered no page, and a release published without its shell, have the shell as index.html.
        if (held === null && route === '/shell.html') held = yield* document('/index.html');
        if (held === UNREAD) throw UNREAD;
        if (!held) return null;
        // Native HTML discovery scans the alternate link without executing HTML, so at a location the link names
        // the envelope from the root: a published document's in its release, as `webRelease` writes index.html's.
        const body = held.body.toString().replace('href="./exact.json"', `href="${held.published ? '/' + webReleasePath(head.root.id) : ''}/exact.json"`);
        return { ...held, body: Buffer.from(body) };
      } }));
    } catch (error) { if (error !== UNREAD) throw error; return { found: null, index, status: 503 }; }
    if (result && !result.body) return { found: null, index, ...result };
    found = result;
    if (!found && !navigation) {
      // Whether a navigation here gets a page, for the server to say so to a request that does not ask for HTML.
      plan ??= await routePlanHere();
      page = !!plan && await runReadsAsync(rule({ navigation: true, miss: false, file: function* () { return {}; } })) !== null;
      index ||= page;
    }
  } else if (index && !found.published) {
    found = { ...found, body: Buffer.from(found.body.toString().replace('href="./exact.json"', 'href="/exact.json"')) };
  }
  return { found, index, page, status: found?.status ?? (found ? 200 : 404) };
}

/** The production directory origin and diagnostic server share actual HTTP
 * handling, including no-store deletions and the native envelope rung. */
// One byte range is enough for browser media seeking. Unknown/multipart ranges
// fall back to the full representation; If-Range without a validator does too.
// A `status` other than 200 (a 404's page) is sent whole.
export function sendStaticBody(req, res, body, headers = {}, status = 200) {
  const bytes = Buffer.isBuffer(body) ? body : Buffer.from(body);
  const size = bytes.length;
  const range = status === 200 && byteRange(req);
  const common = { ...headers, 'accept-ranges': 'bytes' };
  if (range) {
    const start = range[1] ? Number(range[1]) : Math.max(0, size - Number(range[2]));
    const end = range[1] && range[2] ? Math.min(size - 1, Number(range[2])) : size - 1;
    if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start >= size || end < start) {
      res.writeHead(416, { ...common, 'content-range': `bytes */${size}`, 'content-length': 0 }); res.end(); return;
    }
    res.writeHead(206, { ...common, 'content-range': `bytes ${start}-${end}/${size}`, 'content-length': end - start + 1 });
    res.end(bytes.subarray(start, end + 1)); return;
  }
  res.writeHead(status, { ...common, 'content-length': size });
  res.end(req.method === 'HEAD' ? undefined : bytes);
}

export async function serveStatic(dist, req, res, listener, compression = null, reading = {}) {
  const target = webRequestURL(req.url);
  if (!target) { res.writeHead(404, { 'cache-control': 'no-store' }); res.end(); return; }
  if (req.method !== 'GET' && req.method !== 'HEAD') { res.writeHead(405, { 'cache-control': 'no-store' }); res.end(); return; }
  const result = await readWebRequest(dist, target.pathname, req.headers.accept, reading);
  let { found, index, status } = result;
  if (!found) return sendNoFile(req, res, target, result, () => (result.page ? 200 : 404));
  const tree = found.path.endsWith(found.route.split('/').join(sep)) ? found.path.slice(0, -found.route.length) : null; // a release's or a build's: its routes.json names the callback
  if (tree && callbackRoute(found.route, (await runReadsAsync(servedContentRoutes(tree))).callback)) found = { ...found, callback: true };
  if (status === 404) return sendStaticBody(req, res, withPageReferences(found.body, found, target),
    { 'content-type': webContentType(found.route), 'cache-control': 'no-store', vary: 'Accept' }, status);
  let body = !found.immutable && INSTALL_FILES.includes(found.route) ? found.body.toString().replace('<!-- exact-serving -->Static hosting<!-- /exact-serving -->', found.published ? 'Hosted release' : 'Development server') : found.body;
  if (!found.immutable && !found.published && INSTALL_FILES.includes(found.route)) body = installNetworkPage(body, listener ?? {host:req.socket.localAddress,port:req.socket.localPort});
  const file = Buffer.isBuffer(body) ? body : Buffer.from(body);
  body = withPageReferences(file, found, target);
  const type = webContentType(found.route, found.callback), digest = bodyDigest(body);
  const compressed = compressible(type) && compression;
  const visit = body !== file;
  const encoding = fileEncoding(req, compressed, digest, body, visit);
  const vary = [index && 'Accept', compressed && 'Accept-Encoding'].filter(Boolean).join(', ');
  const headers = { 'content-type': type, 'cache-control': webCacheControl(found), etag: `"${digest}${encoding ? `-${encoding}` : ''}"`,
    ...(vary ? { vary } : {}), ...(encoding ? { 'content-encoding': encoding } : {}),
    ...(found.callback ? authCallbackHeaders : {}) };
  if (matchesETag(req.headers['if-none-match'], headers.etag)) {
    const { 'content-type': _, 'content-encoding': __, ...validators } = headers;
    res.writeHead(304, validators); res.end(); return;
  }
  sendStaticBody(req, res, encoding ? (visit ? compressPage(body, encoding) : compression.get(digest, encoding)) : body, headers);
}

/** `serve` with `args`, as its command line takes them; `js` and `workerPages` from a caller that knows them
 * (`render.mjs --serve`, whose module is still being evaluated and so cannot be imported here). */
export async function serve(args = process.argv.slice(2), { js = null, workerPages = null } = {}) {
  const argv = guardFlags('serve', [...args]);
  const value = (flag) => {
    const at = argv.indexOf(flag);
    if (at < 0) return null;
    if (!argv[at + 1] || argv[at + 1].startsWith('--')) { console.error(`serve: ${flag} needs a value`); process.exit(2); }
    return argv.splice(at, 2)[1];
  };
  const origin = value('--origin'), portFlag = value('--port');
  const named = argv.filter((a) => !a.startsWith('--'));
  if (named.length > 1 || origin && named.length) { console.error(`serve: one directory, a build or a published --origin, not ${[...named, origin].filter(Boolean).join(' and ')}`); return 2; }
  const dist = resolve(origin ?? named[0] ?? webDist());
  const settled = settleBuild(dist);
  if (settled) return settled;
  // A JS-target build (LLP 1071) is served as its tree. A published root is its pointer's release, whose page is the
  // JS target's or the wasm's.
  js ??= jsTargetBuild(dist);
  if (!js && !await readStaticFileAsync(dist, origin && existsSync(resolve(dist, webRootPath)) ? '/index.html' : '/app.wasm') && !(origin && !existsSync(resolve(dist, webRootPath)) && await hasOriginStreams(dist))) {
    // A build that is there but unreadable says why: the reader is a Cargo-built
    // helper, and "build first" misled when cargo was not on PATH (LLP 1054 O5).
    let why = null;
    if (existsSync(resolve(dist, 'app.wasm'))) {
      try { filesystem({ op: 'get', root: resolve(dist), path: 'app.wasm' }); } catch (error) { why = error.message; }
    }
    const build = process.env.EXACT_APP_DIR ? 'bun exact.mjs web-build' : 'bun host/web/build.mjs';
    console.error(why ? `${dist}/app.wasm is built but could not be read: ${why}` : `no build in ${dist}: run ${build} first, or serve a published --origin <dir>`);
    return 2;
  }
  // TODO(LLP 1153 D4): compare each setting app.json declares with the value the build inlined before serving.
  const loopback = !argv.includes('--lan') && (argv.includes('--loopback') || process.env.EXACT_LOOPBACK === '1');
  // `--port`, else `PORT`, which a host sets for `npm start` (LLP 1153.001 D3), else 8765.
  const portText = portFlag ?? process.env.PORT ?? null;
  const port = portText === null || portText === '' ? 8765 : Number(portText);
  if (!Number.isInteger(port) || port < 0 || port > 65535) { console.error(`serve: ${portFlag === null ? 'PORT' : '--port'} ${portText} is not a port`); return 2; }
  const host = loopback ? '127.0.0.1' : '0.0.0.0';
  const compression = compressionCache();
  const warming = warmCompression(dist, compression, js);
  const pages = js ? (workerPages ?? (await import('../web-js/render.mjs')).workerPages)(dist) : null;
  const rebuild = rebuildOnChange(dist);
  const server = createServer({ maxHeaderSize: 128 * 1024 }, async (req, res) => {
    const pathname = webRequestURL(req.url)?.pathname, path = pathname && withoutBase(pathname, js ? buildBase(dist) : '/');
    if (rebuild && path !== null && (asksPage(req, path) || (prefersMarkdown(req.headers.accept) && appDocumentPath(path ?? '')))) {
      const failed = await rebuild();
      if (failed) { res.writeHead(500, { 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' }); res.end(`The app's build failed, so this is the last build's page no more:\n\n${failed.slice(-6000)}`); return; }
    }
    return js ? serveBuildTree(dist, req, res, { pages, compression }) : serveStatic(dist, req, res, {host,port}, compression);
  });
  server.on('error', (error) => { console.error(error.code === 'EADDRINUSE' ? `serve: port ${port} is in use; --port <n> names another` : `serve: ${error.message}`); process.exit(1); });
  server.listen(port, host, () => {
    const base = js ? buildBase(dist) : '/';
    const urls = [`http://127.0.0.1:${server.address().port}${base}`];
    if (!loopback) {
      const priv = (a) => /^(192\.168\.|10\.|172\.(1[6-9]|2\d|3[01])\.)/.test(a);
      urls.push(...Object.values(networkInterfaces()).flat().filter((a) => a && !a.internal && a.family === 'IPv4').map((a) => a.address).sort((a, b) => priv(b) - priv(a)).map((a) => `http://${a}:${server.address().port}${base}`));
    }
    // Name the app, so a directory another build replaced is seen at once (LLP 1054 O5).
    let served = '';
    try { const { app } = JSON.parse(readFileSync(resolve(dist, js ? '.exact-build.json' : 'exact.json'), 'utf8')); served = ` ${app.name} (${app.id})${js ? ', the JS target' : ''}`; } catch { /* an older build has no envelope */ }
    console.log(urls.join('\n') + `\n  (serving${served} from ${dist}; ctrl-c to stop)`);
    if (rebuild) console.log('  (an edit to the app builds it again before the next page: leave this running and reload)');
    warming.then(n => console.log(`  (${n} files compressed: brotli and gzip)`));
    let rendered = [];
    try { rendered = JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8')).routes.filter((r) => r.render === 'request' || r.render === 'cached'); } catch { /* no route table */ }
    if (js && rendered.length && !existsSync(resolve(dist, '.gen/server.js'))) console.log(`  (${rendered.map((r) => r.pattern).join(', ')}: their shell, since this build has no server bundle to render them with; web-build makes one)`);
  });
  return 0;
}

/** The build in `dist` brought to this environment's settings (LLP 1153 D4): a setting it inlined that the
 * environment or the app's files now give another value is built again when the app's sources are beside the build,
 * and refused, naming the setting and both values, when they are not (a build copied elsewhere). 0 when it may be
 * served, else the exit code. */
function settleBuild(dist) {
  let marker;
  try { marker = JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8')); } catch { return 0; }
  if (!marker.env) return 0;
  const source = sourcesOf(dist, marker.app?.id), app = source?.dir;
  const env = source ? rebuildEnvironment(source, dist, marker.release) : process.env;
  const changed = settingChanges(marker.env, env, app);
  if (!changed.length) return 0;
  const said = (s) => (s ? s.source : 'unset');
  const what = changed.map(({ name, built, now }) => `import.meta.env.${name} was built from ${said(built)} and is ${said(now)} here`).join('; ');
  if (!app) {
    console.error(`${dist}: ${what}, and the app's sources are not beside this build to build it again: build it with these settings (bun exact.mjs web-build), or serve it with the ones it was built with`);
    return 2;
  }
  // A development build is built again only in its app's build directory, the one `serve` serves by default: built
  // again anywhere else, what the build keeps beside it (`<dist>.previous`, …) would be taken as its own and replaced.
  if (!marker.release && resolve(dist) !== webDist()) {
    console.error(`${dist}: ${what}, and a development build is built again only in its app's build directory: build it again (bun exact.mjs web-build), or serve it with the settings it was built with`);
    return 2;
  }
  console.error(`${dist}: ${what}: building it again`);
  // On the target it was built for (the JS target's marker says so; the wasm target's says no target), and as what it
  // was: a release site (`web-build --out`, its marker says so) is built again as one, into its directory; a
  // development build into its.
  const target = marker.target === 'js' ? [] : ['--wasm'], release = marker.release ? ['--out', dist] : [];
  const built = spawnSync(process.execPath, [fileURLToPath(new URL('./build.mjs', import.meta.url)), app, ...target, ...release],
    { stdio: 'inherit', env });
  return built.status === 0 ? 0 : built.status ?? 1;
}

/** The files of the app in `app` that a build of it into `out` reads: its files at any depth, but for what builds and
 * tools write (`out` and what is kept beside it, dependencies, Cargo's target directory, `target` or `CARGO_TARGET_DIR`
 * as resolveApp takes it, dot directories but `.env`s, generated types, test reports). `newest`: the latest modification
 * time among them. `digest`: of their paths, which a build's receipt records as `sources`, so that a file come or gone
 * since the build is a change whatever its time; it names no file. As real paths: the app may be named through a link. */
export function appSources(app, out, { stat = true } = {}) {
  const real = (p) => { try { return realpathSync(p); } catch { try { return resolve(realpathSync(dirname(p)), basename(p)); } catch { return resolve(p); } } };
  const SKIP = new Set(['node_modules', 'target', 'test-results', 'playwright-report']), cargo = process.env.CARGO_TARGET_DIR ? real(process.env.CARGO_TARGET_DIR) : null;
  let paths = [], newest = 0, root = real(app), output = real(out);
  const walk = (dir) => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const path = resolve(dir, e.name);
      if (SKIP.has(e.name) || (cargo && within(cargo, path)) || (e.name.startsWith('.') && !e.name.startsWith('.env')) || e.name.endsWith('.d.ts') || within(output, path) || path.startsWith(`${output}.`)) continue;
      if (e.isDirectory()) walk(path); else if (e.isFile()) { paths.push(slashRelative(root, path)); if (stat) newest = Math.max(newest, statSync(path).mtimeMs); }
    }
  };
  walk(root); return { newest, digest: sha256(Buffer.from(paths.sort().join('\n'))) };
}

/** For a build whose app's sources are beside it, as `settleBuild` builds a changed setting again: a function a
 * request for a page awaits (`asksPage`), which builds the site again once a source changed since the build or one
 * came or went (`appSources`), as a framework's dev server does, or once another build with other settings replaced it
 * (a test run's, for its own API), and answers the build's output when it failed (null when it built or nothing
 * changed). Null for a build without its sources (a site copied to a host), which is served as it is. `build` runs one
 * build and answers its exit code and output; a test gives its own.
 *
 * A build this server ran covers the sources as they were when it started, not when it wrote its receipt: a save
 * during the build is newer than the first and older than the second, so the server builds once more before the
 * requests waiting on it are answered. A build it did not run is taken to cover what its receipt's time does. */
export function rebuildOnChange(dist, build = null) {
  let marker;
  try { marker = JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8')); } catch { return null; }
  const source = sourcesOf(dist, marker.app?.id), app = source?.dir;
  if (!app || (!marker.release && resolve(dist) !== webDist())) return null;
  const env = rebuildEnvironment(source, dist, marker.release);
  const out = resolve(dist), receipt = () => { try { return statSync(resolve(dist, '.exact-build.json')).mtimeMs; } catch { return 0; } };
  const target = marker.target === 'js' ? [] : ['--wasm'], release = marker.release ? ['--out', dist] : [];
  build ??= () => new Promise((done) => {
    const child = spawn(process.execPath, [fileURLToPath(new URL('./build.mjs', import.meta.url)), app, ...target, ...release],
      { stdio: ['ignore', 'pipe', 'pipe'], env });
    let said = '';
    for (const stream of [child.stdout, child.stderr]) stream.on('data', (d) => { said += d; });
    child.on('close', (code) => done({ code, said }));
  });
  // `covered`: the newest source time the served build includes; `ours`: the receipt time this server's last build
  // wrote, which tells a receipt another build wrote apart.
  let covered = receipt(), ours = null, checked = 0, running = null;
  const newer = (sources) => sources.newest > (receipt() === ours ? covered : Math.max(covered, receipt()));
  const readMarker = () => {
    try { return JSON.parse(readFileSync(resolve(out, '.exact-build.json'), 'utf8')); } catch { return null; }
  };
  const linkedChanged = card => !card || linkedSourcesChanged(app, out, card.linkedSources);
  const again = async () => {
    for (;;) {
      const basis = appSources(app, out).newest, { code, said } = await build();
      if (code !== 0) { console.error(said.trimEnd()); return said; }
      covered = basis; ours = receipt();
      if (!newer(appSources(app, out)) && !linkedChanged(readMarker())) return null;
      console.log(`${app}: a source changed while it built: building it again`);
    }
  };
  return () => {
    if (running) return running;
    if (Date.now() - checked < 300) return null;
    checked = Date.now();
    const card = readMarker(), settings = settingChanges(card?.env ?? {}, env, app);
    const sources = appSources(app, out);
    // Older local release receipts did not record their package imports.
    const legacy = card?.release && card.target === 'js' && !('linkedSources' in card);
    if (!legacy && !settings.length && !newer(sources) && sources.digest === card?.sources && !linkedChanged(card)) return null;
    console.log(`${app}: ${settings.length ? `the build has other settings than this server (${settings.map((c) => c.name).join(', ')})` : 'a source changed since the build'}: building it again`);
    running = again().finally(() => { running = null; });
    return running;
  };
}

/** The directory of the app whose sources made the build in `dist` (its marker's app `id`), when they are beside it:
 * an `app.json` of that id, or of a variant with it (LLP 1030.008), above it, or the app whose own build directory it
 * is (an app of this checkout builds into host/web/dist); else null. */
function sourcesOf(dist, id) {
  if (!id) return null;
  for (let dir = dirname(dist); ; dir = dirname(dir)) {
    try {
      const { app, variants } = JSON.parse(readFileSync(resolve(dir, 'app.json'), 'utf8'));
      if (app?.id === id) return { dir };
      for (const [variant, row] of Object.entries(variants ?? {})) {
        if (app.id + row.idSuffix === id) return { dir, variant };
      }
    } catch { /* no app manifest here */ }
    if (dirname(dir) === dir) break;
  }
  try {
    const app = resolveApp();
    if (app.id === id && webDist() === dist) return { dir: app.dir, variant: app.manifest.variant?.name };
  } catch { /* no app resolves */ }
  return null;
}

/** A serve process can be started outside the build's shell. Its receipt selects the same
 * identity and settings for both the change check and the child that rebuilds the site. */
function rebuildEnvironment({ dir, variant }, dist, release) {
  return { ...process.env, EXACT_APP_DIR: dir, EXACT_VARIANT: variant ?? '', EXACT_VARIANT_APP: variant ? dir : '',
    ...(release ? {} : { EXACT_WEB_DIST: dist }) };
}

/** A development page's trace (LLP 1079 D5): ⌥⇧T posts its journal, frames and
 * `perf`; this adds what only the server knows — the build's identity, as
 * stress-metrics.mjs writes it, the plan's digest and its source map — and
 * writes it under the app's .exact/traces/ for `agent.mjs trace <file>`. */
export async function saveTrace(req, res, { app, dist, root }) {
  const reply = (status, body) => { res.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store' }); res.end(JSON.stringify(body)); };
  try {
    const parts = [];
    let bytes = 0;
    for await (const chunk of req) { if ((bytes += chunk.length) > 64 << 20) return reply(413, { error: 'a trace over 64 MiB' }); parts.push(chunk); }
    const trace = JSON.parse(Buffer.concat(parts).toString('utf8'));
    const git = (...args) => spawnSync('git', args, { cwd: root, encoding: 'utf8' }).stdout?.trim() ?? '';
    const planFile = resolve(dist, 'app.plan'), mapFile = `${planFile}.map.json`;
    const plan = existsSync(planFile) ? createHash('sha256').update(readFileSync(planFile)).digest('hex') : null;
    trace.identity = { ...trace.identity, app: app.name, trust: 'development', commit: git('rev-parse', 'HEAD'), working_tree: git('status', '--porcelain'), platform: platform(), arch: arch(), cpu: cpus()[0]?.model };
    trace.plan = trace.perf?.plan ?? plan;
    if (trace.perf && !trace.perf.plan) trace.perf.plan = plan;
    if (trace.plan === plan && existsSync(mapFile)) trace.map = JSON.parse(readFileSync(mapFile, 'utf8'));
    const dir = resolve(app.dir, '.exact', 'traces');
    mkdirSync(dir, { recursive: true });
    const path = resolve(dir, `trace-${new Date().toISOString().replace(/[:.]/g, '-')}.json`);
    writeFileSync(path, JSON.stringify(trace));
    console.log(`trace: ${path}`);
    reply(200, { path });
  } catch (error) { reply(400, { error: error.message }); }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = await serve();

export { alsoOnIPv6Loopback, listenDelay, freeOnIPv6Loopback, freePort, watchLauncher } from './listen.mjs';
