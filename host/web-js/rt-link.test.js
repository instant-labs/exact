// rt-link.js's object is filled by hand: rt.js, ts-link.js and a few others put names on it, and lazy chunks read them
// off it at run time, where a name nobody put there is `undefined` and fails only on the page that calls it. This
// matches the names across the sources: every name a module reads off the link is one some module puts there, every
// name put there is read, and the link is used only in ways that say which names. Whether the module that puts a name
// is on the page that reads it is the browser tests' to show (watched-topics.test.mjs for ts-link.js).
import { expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseAst } from 'rolldown/parseAst';

const here = fileURLToPath(new URL('.', import.meta.url));
/** What `scan` finds. `reads`, `writes`: name -> the modules that read or write it; `unnamed`: a use of the link that
 * names nothing (passed on, spread, read by a computed key); `atLoad`: a name read outside every function, which
 * runs as the module loads. */
const found = () => ({ reads: new Map(), writes: new Map(), unnamed: [], atLoad: [] });
const add = (map, name, file) => map.set(name, [...(map.get(name) ?? []), file]);
const key = p => p.key?.name ?? p.key?.value;

/** The uses of the link in module `f`, whose source is `text`. */
function scan({ reads, writes, unnamed, atLoad }, f, text) {
  const ast = parseAst(text);
  const link = ast.body.filter(s => s.type === 'ImportDeclaration' && s.source.value === './rt-link.js')
    .flatMap(s => s.specifiers).find(s => s.imported?.name === 'rt')?.local.name;
  if (!link) return;
  const isLink = n => n?.type === 'Identifier' && n.name === link;
  const named = new Set(); // the link's identifiers in a use that says which names it reads or writes
  const put = new Set(); // the targets of plain assignments to the link, which read nothing (`??=` and its kind read)
  (function walk(n, inFunction = false) {
    if (!n || typeof n.type !== 'string' || n.type === 'ImportDeclaration') return;
    inFunction ||= /Function/.test(n.type);
    const read = name => { add(reads, name, f); if (!inFunction) atLoad.push(`${f} ${name}`); };
    if (n.type === 'AssignmentExpression' && n.left.type === 'MemberExpression' && isLink(n.left.object) && !n.left.computed) {
      add(writes, n.left.property.name, f);
      named.add(n.left.object);
      if (n.operator === '=') put.add(n.left);
    } else if (n.type === 'MemberExpression' && isLink(n.object) && !n.computed && !put.has(n)) {
      read(n.property.name);
      named.add(n.object);
    }
    const objectKeys = expr => {
      if (expr.type === 'ObjectExpression') {
        const names = [];
        for (const p of expr.properties) {
          if (p.type === 'SpreadElement') {
            const spread = objectKeys(p.argument);
            if (!spread) return null;
            names.push(...spread);
          } else {
            const name = key(p);
            if (!name) return null;
            names.push(name);
          }
        }
        return names;
      }
      if (expr.type === 'LogicalExpression' && expr.operator === '&&') return objectKeys(expr.right);
      if (expr.type === 'ConditionalExpression') {
        const a = objectKeys(expr.consequent), b = objectKeys(expr.alternate);
        return a && b ? [...a, ...b] : null;
      }
      return null;
    };
    if (n.type === 'CallExpression' && n.callee.type === 'MemberExpression' && n.callee.object.name === 'Object'
      && n.callee.property.name === 'assign' && isLink(n.arguments[0])) {
      const all = n.arguments.slice(1).map(objectKeys);
      if (all.every(Boolean)) {
        for (const names of all) for (const name of names) add(writes, name, f);
        named.add(n.arguments[0]);
      }
    }
    if (n.type === 'VariableDeclarator' && isLink(n.init) && n.id.type === 'ObjectPattern' && n.id.properties.every(key)) {
      for (const p of n.id.properties) read(key(p));
      named.add(n.init);
    }
    if (isLink(n) && !named.has(n)) unnamed.push(`${f} at offset ${n.start}`);
    for (const v of Object.values(n)) for (const c of Array.isArray(v) ? v : [v]) if (c && typeof c === 'object') walk(c, inFunction);
  })(ast);
}

const { reads, writes, unnamed, atLoad } = found();
for (const dir of [here, resolve(here, '../web')]) for (const f of readdirSync(dir)) {
  if (/\.m?js$/.test(f) && !/\.test\.m?js$/.test(f)) scan({ reads, writes, unnamed, atLoad }, f, readFileSync(resolve(dir, f), 'utf8'));
}

test('every name read off the runtime link is put there, and every name put there is read', () => {
  expect(reads.size).toBeGreaterThan(20);
  expect(reads.get('sourceChanged')).toContain('ts-data.js');
  expect(unnamed).toEqual([]);
  expect([...reads].filter(([name]) => !writes.has(name)).map(([name, by]) => `${name} (read by ${by.join(', ')})`)).toEqual([]);
  expect([...writes].filter(([name]) => !reads.has(name)).map(([name, by]) => `${name} (put by ${by.join(', ')})`)).toEqual([]);
});

// The link is filled by the app's chunk as it runs, and a bundler may give a module that reads it a chunk of its own,
// which the browser runs first (GitHub #3281): a name read as the module loads is then `undefined` for good.
// symbols.js sets its image hook as it loads, so it reads then, after symbols-link.js has filled the link: an app
// that imports it imports symbols-link.js first and no other module imports it statically, so it stays in the app's
// chunk; and image-source.js, which starts its import while the app's modules load where a served page shows a
// symbol, is imported by the app after symbols-link.js.
test('no module but symbols.js reads a name off the runtime link as it loads', () => {
  expect(atLoad.filter(read => !read.startsWith('symbols.js '))).toEqual([]);
});

// `rt.x ??= …` reads the name before it writes it, and a module that runs before the link is filled keeps its own
// fallback for good. No module holds one, so the check is shown a module that does.
test('a compound assignment to the link is a read as its module loads, and a plain assignment is not', () => {
  const fixture = found();
  scan(fixture, 'fixture.js', "import { rt } from './rt-link.js';\nconst hooks = (rt.Hooks ??= {});\nrt.After = [];\n");
  expect([fixture.atLoad, [...fixture.writes.keys()], fixture.unnamed]).toEqual([['fixture.js Hooks'], ['Hooks', 'After'], []]);
});

test('conditional object spreads in Object.assign record named writes, while unknown spreads are unnamed', () => {
  const ok = found();
  scan(ok, 'ok.js', "import { rt } from './rt-link.js';\nObject.assign(rt, { ...(globalThis.__exactRender && { renderHttp }), clock });\n");
  expect([[...ok.writes.keys()], ok.unnamed]).toEqual([['renderHttp', 'clock'], []]);

  const bad = found();
  scan(bad, 'bad.js', "import { rt } from './rt-link.js';\nObject.assign(rt, { ...extra });\n");
  expect(bad.unnamed.length).toBe(1);
});
