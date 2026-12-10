// A deferred body's own module (defer-split.mjs): the names it reads from outside it, and a split module that builds
// what the whole one built.

import { describe, expect, test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parseSync } from 'rolldown/utils';

import { freeNames, splitDeferred } from './defer-split.mjs';
import { webCompiler } from './module.mjs';

const closure = code => {
  const { program } = parseSync('a.js', `(${code})`);
  return program.body[0].expression;
};

describe('the names a body reads from outside it', () => {
  test('are its reads, less what it and its functions and blocks declare', () => {
    expect(freeNames(closure('()=>{const e2=h(e1,"a");each(e2,s_3,(i4,x4)=>x4.k,(p,i4,x4)=>{h(p,"b",x4.y,i4)});}'))).toEqual(['h', 'e1', 'each', 's_3']);
  });
  test('not a property, a key or a label, but a shorthand property and a computed key', () => {
    expect(freeNames(closure('()=>{a.b;({c:1,d,[k]:2});out:for(;;){break out}}'))).toEqual(['a', 'd', 'k']);
  });
  test("a block's let is its own, a function's var is the function's, and a catch names its error", () => {
    expect(freeNames(closure('()=>{{let x=1;x}x;function f(){var y;y}y;try{}catch(err){err}err;for(const i of list)i;i}'))).toEqual(['x', 'y', 'err', 'list', 'i']);
  });
  test("a pattern's defaults and computed keys are read, its names declared", () => {
    expect(freeNames(closure('()=>{const {a=dflt,[key]:b,...rest}=src;[a,b,rest]}'))).toEqual(['dflt', 'key', 'src']);
  });
});

const APP = [
  'import{h,each,lv}from"./rt.js";import{cc as join}from"./budget.js";',
  'export default function(out){const s_3=()=>["x","y"];const e1=h(out,"div");',
  'lv(e1,"open",()=>{const e2=h(e1,"ul");each(e2,s_3,(i,x)=>x,(p,i,x)=>{const e5=h(p,join("li-",x));lv(e5,"open",()=>{h(e5,"em")},5)})},1);}',
].join('');

/** Whether `code` parses as a module. */
const parses = code => parseSync('x.js', code).errors.length === 0;

/**
 * What `name` (one of `files`) builds, once every body it defers is built. Each run is in a directory of its own, whose
 * files are all there before the first import (a resolver may keep a directory's listing): a runtime that builds a body
 * at once, through its view's module when the build hands one, and keeps each build's promise, so the run reads the
 * tree once every body, a nested one too, is built.
 */
const run = async (name, files) => {
  const dir = mkdtempSync(join(tmpdir(), 'defer-split-'));
  writeFileSync(join(dir, 'rt.js'), [
    'export const h=(p,tag)=>{const e={tag,kids:[]};p.kids.push(e);return e};',
    'export const each=(p,s,key,row)=>s().forEach((x,i)=>row(p,i,x));',
    'export const loads=[];',
    // As rt.js `act`: a function that runs the action's body, and its handler maker.
    'export const act=f=>{const a=(...x)=>f(...x);a.t=g=>(...v)=>a(...g(),...v);return a};',
    // As document.js `lv`: a body's plan node, then the loader a split module adds.
    'export const lv=(e,when,build,node,load)=>{loads.push((async()=>build(await load?.()))())};',
  ].join('\n'));
  writeFileSync(join(dir, 'budget.js'), 'export const cc=(a,b)=>a+b;');
  for (const [file, code] of files) writeFileSync(join(dir, file), code);
  const { loads } = await import(pathToFileURL(join(dir, 'rt.js')).href);
  const out = { kids: [] };
  (await import(pathToFileURL(join(dir, name)).href)).default(out);
  while (loads.length) await Promise.all(loads.splice(0));
  return JSON.stringify(out);
};

/** `code` split, each view's module split in turn, as the build's plugin splits each: the files a page fetches. */
const splitAll = code => {
  const first = splitDeferred(code);
  const views = first.views.flatMap(v => {
    const inner = splitDeferred(v.code, v.name);
    return [[v.name, inner.code], ...inner.views.map(w => [w.name, w.code])];
  });
  return [['split.js', first.code], ...views];
};

describe('a module split at its deferred bodies', () => {
  test('hands a body every name it reads from outside it, and its view imports nothing', () => {
    const { code, views } = splitDeferred(APP);
    // `s_3`, a function only the body reads, is the body's own now
    expect(code).toContain('lv(e1,"open",m=>m.v([h,e1,each,join,lv]),1,q=>import(q?"./view-e1.js"+q:"./view-e1.js"))');
    expect(code).not.toContain('"ul"');
    expect(views.map(v => v.name)).toEqual(['view-e1.js']);
    expect(views[0].code).toStartWith('export const v=([h,e1,each,join,lv])=>{const s_3=()=>["x","y"];');
    // the body inside it stays in its view, to move when the view's module is built
    expect(splitDeferred(views[0].code, 'view-e1.js').views.map(v => v.name)).toEqual(['view-e5.js']);
  });

  test('names each body by its plan node, though shared mount functions give their elements the same names', () => {
    // Shared mount functions name a function's elements v0, v1, ... whatever node they build (emit.rs `next_local_element`).
    const shared = [
      'import{h,lv}from"./rt.js";',
      'const m1=(p)=>{const v0=h(p,"div");lv(v0,"open",()=>{h(v0,"menu-a")},12)};',
      'const m2=(p)=>{const v0=h(p,"div");lv(v0,"shown",()=>{h(v0,"grid")},34)};',
      'export default function(out){m1(out);m2(out)}',
    ].join('');
    const { code, views } = splitDeferred(shared);
    expect(views.map(v => v.name)).toEqual(['view-e12.js', 'view-e34.js']);
    expect(views[0].code).toContain('"menu-a"');
    expect(views[1].code).toContain('"grid"');
    expect(code).toContain('import(q?"./view-e12.js"+q:"./view-e12.js")');
    expect(code).toContain('import(q?"./view-e34.js"+q:"./view-e34.js")');
    // the loader follows the plan node, which stays the call's fourth argument
    expect(code).toContain('lv(v0,"shown",m=>m.v([h,v0]),34,q=>import(');
  });

  test("fetches a retry at the URL the build gives its view, with the retry's query", () => {
    const { code } = splitDeferred(APP, 'app.js', v => `import.meta.ROLLUP_FILE_URL_${v.name.slice(5, -3)}`);
    expect(code).toContain('q=>import(q?import.meta.ROLLUP_FILE_URL_e1+q:"./view-e1.js")');
  });

  test('leaves a module with no deferred body as it is', () => {
    const plain = 'import{h}from"./rt.js";export default function(o){h(o,"div")}';
    expect(splitDeferred(plain)).toEqual({ code: plain, views: [] });
    // a function of its own named lv is no runtime's
    const own = 'const lv=(e,w,c)=>c();export default function(o){lv(o,"open",()=>{o.x=1},1)}';
    expect(splitDeferred(own).views).toEqual([]);
  });

  test('builds what the whole module built, once each body is due', async () => {
    const whole = await run('whole.js', [['whole.js', APP]]);
    expect(await run('split.js', splitAll(APP))).toBe(whole);
    expect(whole).toContain('li-y');
  });
});

// A module as the emitter writes one: constant tables at its top, and in its function the page's actions, each named
// after it is made (`a.n`), and a helper.
const OWNED = [
  'import{h,act,lv}from"./rt.js";import{cc}from"./budget.js";',
  // a table that reads nothing, one the first reads, one that reads an import, and one eager code reads
  'const $$s0=["menu-a","menu-b"];',
  'const $$m0=i=>$$s0[i];',
  'const $$m1=(M=>v=>cc(M,v))("row-");',
  'const $$m2=v=>v+"!";',
  'export default function(out){',
  'const a_0=act(x=>{out.picked=x});a_0.n="pick";',
  'const a_1=act(()=>{out.n=(out.n??0)+1});a_1.n="bump";',
  'const label=i=>$$m1($$m0(i));',
  'const e1=h(out,$$m2("menu"));',
  'h(out,"bump").press=a_1;',
  'lv(e1,"open",()=>{for(let i=0;i<2;i++){const e2=h(e1,label(i));e2.press=a_0.t(()=>[i])}},1);',
  '}',
].join('\n');

describe('the declarations a deferred body owns', () => {
  test('move into its module, and are handed to it no more', () => {
    const { code, views } = splitDeferred(OWNED);
    const [view] = views;
    expect(parses(code)).toBe(true);
    expect(parses(view.code)).toBe(true);
    // the action, its name, the helper and the tables only the body reads have left the page's module
    for (const gone of ['a_0', '"pick"', 'label', '$$s0', '$$m0', '$$m1', '"menu-a"', '"row-"']) expect(code).not.toContain(gone);
    expect(code).toContain('lv(e1,"open",m=>m.v([cc,act,out,h,e1]),1,');
    // what eager code reads stays: an action and a table
    expect(code).toContain('const a_1=act(()=>{out.n=(out.n??0)+1});a_1.n="bump";');
    expect(code).toContain('const $$m2=v=>v+"!";');
    // and what left lines of their own took the lines with it
    expect(code).toContain('import{cc}from"./budget.js";\nconst $$m2=v=>v+"!";\nexport default function(out){\nconst a_1=');
    // A table at the module's top is made once: at the view's top when it reads nothing it is handed, else at the
    // first build; the action and the helper, made once a page, are made at the body's build.
    expect(view.code).toStartWith('const $$s0=["menu-a","menu-b"];const $$m0=i=>$$s0[i];let $$m1;export const v=([cc,act,out,h,e1])=>{$$m1??=((M=>v=>cc(M,v))("row-"));const a_0=act(x=>{out.picked=x});a_0.n="pick";const label=i=>$$m1($$m0(i));for(');
  });

  test('build what the whole module built', async () => {
    const whole = await run('whole.js', [['whole.js', OWNED]]);
    expect(whole).toContain('row-menu-b');
    expect(await run('split.js', splitAll(OWNED))).toBe(whole);
  });

  test('stay where eager code or another body reads them', () => {
    const two = [
      'import{h,lv}from"./rt.js";',
      'const both=()=>"x";const eager=()=>"y";',
      'export default function(o){const e=h(o,eager());lv(e,"open",()=>{h(e,both());h(e,eager())},1);lv(e,"shown",()=>{h(e,both())},2)}',
    ].join('');
    const { code, views } = splitDeferred(two);
    expect(code).toContain('const both=()=>"x";const eager=()=>"y";');
    expect(views.map(v => v.code)).toEqual([
      'export const v=([h,e,both,eager])=>{h(e,both());h(e,eager())};\n',
      'export const v=([h,e,both])=>{h(e,both())};\n',
    ]);
  });

  test('stay when making them has an effect, something writes them, or the module exports them', () => {
    const kept = [
      'import{h,lv,f}from"./rt.js";',
      'const called=f();const made=new Map();const read=f.x;const spread=[...f];',
      'export const shared=()=>1;',
      'export default function(o){let set=()=>1;set=()=>3;let reset=()=>2;const n=act(()=>1);',
      'function row(p){lv(p,"open",()=>{h(p,"inner")},7)}',
      'lv(o,"open",()=>{h(o,called,made,read,spread,shared(),set(),reset=null,n);row(o)},1)}',
    ].join('');
    const { code, views } = splitDeferred(kept);
    expect(parses(code)).toBe(true);
    // a call of anything but the runtime's `act` (this `act` is no import), `new`, a property's read and a spread
    // have effects; an export is the module's; a `let` written anywhere would be another at each build; a function
    // that holds a deferred body is split where it is
    for (const stays of ['const called=f();', 'const made=new Map();', 'const read=f.x;', 'const spread=[...f];', 'export const shared=()=>1;',
      'let set=()=>1;', 'let reset=()=>2;', 'const n=act(()=>1);', 'function row(p){lv(p,"open",m=>m.v([h,p]),7,']) expect(code).toContain(stays);
    expect(views.map(v => v.name)).toEqual(['view-e7.js', 'view-e1.js']);
    expect(views[1].code).toStartWith('export const v=([h,o,called,made,read,spread,shared,set,reset,n,row])=>{');
  });

  test('stay when the body sees another binding by a name they read', () => {
    // `help` reads the module's `x`, and the body the function's: in the body, `help` would read the wrong one
    const shadowed = 'import{h,lv}from"./rt.js";const x="m";const help=()=>x;export default function(o,x){lv(o,"open",()=>{h(o,help(),x)},1)}';
    const { code, views } = splitDeferred(shadowed);
    expect(code).toContain('const help=()=>x;');
    expect(views[0].code).toBe('export const v=([h,o,help,x])=>{h(o,help(),x)};\n');
  });

  test('move on into a body inside the body when only it reads them', async () => {
    const nested = [
      'import{h,lv}from"./rt.js";',
      'export default function(o){const inner=()=>"em";const outer=()=>"ul";',
      'const e1=h(o,"div");lv(e1,"open",()=>{const e2=h(e1,outer());lv(e2,"open",()=>{h(e2,inner())},5)},1)}',
    ].join('');
    const { code, views } = splitDeferred(nested);
    expect(code).not.toContain('inner');
    expect(views[0].code).toStartWith('export const v=([h,e1,lv])=>{const inner=()=>"em";const outer=()=>"ul";');
    const deeper = splitDeferred(views[0].code, 'view-e1.js');
    expect(deeper.code).not.toContain('inner');
    expect(deeper.views[0].code).toBe('export const v=([h,e2])=>{const inner=()=>"em";h(e2,inner())};\n');
    expect(await run('split.js', splitAll(nested))).toBe(await run('whole.js', [['whole.js', nested]]));
  });
});

// The emitter's own output for an app (exact-web-js `js`, production): the module as the build's deferredViews plugin
// reads it.
const emitted = source => {
  const dir = mkdtempSync(join(tmpdir(), 'defer-split-app-'));
  writeFileSync(join(dir, 'app.contract'), source);
  const compiler = webCompiler();
  const run = spawnSync(compiler.cmd, [...compiler.pre, 'js', join(dir, 'app.contract'), '-o', join(dir, 'gen')],
    { cwd: join(dirname(fileURLToPath(import.meta.url)), '../..'), encoding: 'utf8', env: compiler.env });
  if (run.status !== 0) throw new Error(`exact-web-js js: ${run.stderr}`);
  return readFileSync(join(dir, 'gen', 'app.js'), 'utf8');
};

/** `rows` bound text rows under `indent`, together an arm's body of more than 4 KB, which hoist.rs lifts. */
const page = (indent, name, rows) => Array.from({ length: rows }, (_, j) => `${indent}text \`${name} row ${j}: \${n + ${j}}\` padding=${j % 7}\n`).join('');

describe("the emitter's module split at its deferred bodies", () => {
  // hoist.rs lifts an arm of 4 KB or more out of the arm around it, to the top of the view, but not out of a
  // deferred body: there it is lifted to the body's start, so it moves with the body into the body's module.
  test("moves a body's large arms into its module, and hands it no lifted arm", () => {
    const code = emitted(['component App', '  state n = 0', '  state xs = [0, 1, 2]', '  view', '    column',
      '      column defer="shown"', '        for x in xs key=x', '          column', '            if n > x', '              column',
      page('                ', 'deferred', 120).trimEnd(), '      for x in xs key=x', '        column', '          if n > x',
      '            column', page('              ', 'eager', 120)].join('\n'));
    const { code: app, views } = splitDeferred(code);
    expect(views.map(v => v.name)).toEqual([expect.stringMatching(/^view-e\d+\.js$/)]);
    expect(views[0].code).toContain('deferred row 0');
    // lifted, to the body's own start
    expect(views[0].code).toMatch(/const \$h\d+=/);
    expect(views[0].code.match(/^export const v=\(\[([^\]]*)\]\)=>/)[1].split(',').filter(n => /^\$h\d+$/.test(n))).toEqual([]);
    expect(app).not.toContain('deferred row');
    // Outside a deferred body, the arm is lifted normally: written after the body, it is declared before it.
    expect(app.indexOf('eager row 0')).toBeGreaterThan(-1);
    expect(app.indexOf('eager row 0')).toBeLessThan(app.indexOf('lv('));
  }, 60_000);

  test("moves an action only a body's presses run into its module, and keeps one the page's presses run", () => {
    const code = emitted(['component App', '  state n = 0', '  state picked = ""', '  view', '    column',
      '      button "More" press=bump', '      column id="menu" popover="auto" defer="open"', '        button "Pick" press=pick("a")',
      '        button "Also more" press=bump', '        text picked', '  action pick(x: string)', '    picked = x', '  action bump()',
      '    n = n + 1'].join('\n'));
    const { code: app, views } = splitDeferred(code);
    expect(parses(app) && parses(views[0].code)).toBe(true);
    expect(code).toContain('const a_0=act(');
    expect(app).not.toContain('const a_0=act(');
    expect(views[0].code).toContain('const a_0=act(');
    expect(app).toContain('const a_1=act(');
    expect(views[0].code).not.toContain('const a_1=act(');
  }, 60_000);
});
