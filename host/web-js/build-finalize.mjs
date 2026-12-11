import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, posix, relative, resolve, sep } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { developmentStore } from '../../scripts/agent-launch.mjs';
import { gateAgent } from './agent-gate.mjs';

export const literalModuleURLs = code => [...code.matchAll(/new\s+URL\(\s*['"]([^'":/#][^'"]*)['"]\s*,\s*import\.meta\.url\s*\)/g)].map(match => match[1]);
const moduleImports = code => new Bun.Transpiler({ loader: 'js' }).scanImports(code).map(entry => entry.path).filter(path => path.startsWith('.'));
const publicDependency = (from, specifier) => posix.resolve('/', posix.dirname(from), specifier).slice(1);

export async function collectLazyModules(roots, omit, { root, gen, hasGpuArtifacts, declaredGpu, production, resolvedAppId, within }) {
  const { webHostFiles } = await import('../../scripts/app.mjs');
  const inventory = { ...webHostFiles(),
    'navigation.js': resolve(gen, 'navigation.js'), 'grant-admission.js': resolve(gen, 'grant-admission.js'), 'grant-network.js': resolve(gen, 'grant-network.js'),
    ...(hasGpuArtifacts ? { 'gpu-glue.js': resolve(gen, 'gpu-glue.js'), ...(declaredGpu.length ? { 'gpu-modules.js': resolve(gen, 'gpu-modules.js') } : {}) } : {}),
  }, queue = roots.map(name => ({ name, source: inventory[name] })), planned = new Map();
  while (queue.length) {
    const { name, source } = queue.shift();
    if (planned.has(name)) continue;
    if (!source) { planned.set(name, { bytes: null, names: [] }); continue; }
    const from = resolve(root, source), code = name.endsWith('.js') || name.endsWith('.mjs') ? readFileSync(from, 'utf8') : null;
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

export function writePlannedLazyModules(planned, out, contentFiles) {
  for (const [name, { bytes }] of planned) {
    if (bytes == null) {
      if (!existsSync(resolve(out, name))) throw new Error(`lazy module dependency ${name} has no build source`);
      continue;
    }
    const to = resolve(out, contentFiles[name] ?? name);
    mkdirSync(dirname(to), { recursive: true }); writeFileSync(to, bytes);
  }
}

export function writeSizesJson({ out, contentFiles, sheet, emittedChunkNames, profile }) {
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
