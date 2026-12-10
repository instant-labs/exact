// A body built when it is first needed (`defer`) in a module of its own. The emitter writes such a body as the
// closure of an `lv(e, when, () => { … }, <node>)` call (emit.rs, document.js `lv`), `<node>` its plan node; a
// production build moves each closure's body into `view-e<node>.js` beside the app's module, which the page fetches
// only when the body is first needed, and leaves `lv(e, when, m => m.v([…]), <node>, q => import(q ? <its URL> + q :
// "./view-e<node>.js"))` in its place. The module is named by the plan node, not by the element's name, which a
// shared mount function makes its own (`v0`). All of a body's code is in its closure: hoist.rs lifts a large arm inside
// it to the closure's start, not out of it, as the emitter marks the closure a top of its own (`hoist::TOP`). Every name
// the body reads from outside it (the runtime's functions, a slot, a derive, an action, a row's getter, the element it is
// built in) is handed to it in one list when it is built, so the view's module imports nothing: a module it imported
// would be one the app's module shares with it, which the bundler would move out of the app's module into a chunk of
// its own that the page then fetches before its first result. A body inside a body is moved in turn when its view's
// module is built.
//
// A declaration that only the body reads moves with it (`owned`): an action, a helper, a constant table that nothing
// else in the module reads stays out of the page's first script. See `owned` for the rule and where each goes.

import { rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, resolve } from 'node:path';
import { parseSync } from 'rolldown/utils';

/** The names a binding pattern declares. */
function bound(pattern, names) {
  if (!pattern) return names;
  switch (pattern.type) {
    case 'Identifier': names.push(pattern.name); break;
    case 'ObjectPattern': for (const p of pattern.properties) bound(p.type === 'RestElement' ? p.argument : p.value, names); break;
    case 'ArrayPattern': for (const p of pattern.elements) bound(p, names); break;
    case 'RestElement': bound(pattern.argument, names); break;
    case 'AssignmentPattern': bound(pattern.left, names); break;
  }
  return names;
}

const FUNCTIONS = new Set(['FunctionDeclaration', 'FunctionExpression', 'ArrowFunctionExpression']);
const BLOCKS = new Set(['BlockStatement', 'ForStatement', 'ForInStatement', 'ForOfStatement', 'SwitchStatement', 'StaticBlock']);
const EXPORTS = new Set(['ExportNamedDeclaration', 'ExportDefaultDeclaration']);

/** A statement list's own `let`, `const`, classes and functions. */
function lexical(statements, names) {
  for (const s of statements) {
    if (s.type === 'VariableDeclaration' && s.kind !== 'var') for (const d of s.declarations) bound(d.id, names);
    if ((s.type === 'ClassDeclaration' || s.type === 'FunctionDeclaration') && s.id) names.push(s.id.name);
  }
}

/** Every `var` inside `n`, not inside a function of its own. */
function vars(n, names) {
  if (!n || typeof n !== 'object') return;
  if (Array.isArray(n)) return n.forEach(c => vars(c, names));
  if (FUNCTIONS.has(n.type)) return;
  if (n.type === 'VariableDeclaration' && n.kind === 'var') for (const d of n.declarations) bound(d.id, names);
  for (const [k, c] of Object.entries(n)) if (k !== 'type' && k !== 'start' && k !== 'end') vars(c, names);
}

/** The names a scope node declares itself: a function's parameters and `var`s, a block's own lexical names, a
 * module's imports and its own and its exports' declarations. */
function declared(node) {
  const names = [];
  if (FUNCTIONS.has(node.type)) {
    for (const p of node.params) bound(p, names);
    if (node.type === 'FunctionExpression' && node.id) names.push(node.id.name);
    vars(node.body, names);
  } else if (node.type === 'Program') {
    for (const s of node.body) if (s.type === 'ImportDeclaration') for (const spec of s.specifiers) names.push(spec.local.name);
    const own = node.body.map(s => (EXPORTS.has(s.type) && s.declaration ? s.declaration : s));
    lexical(own, names);
    vars(own, names);
  } else if (node.type === 'CatchClause') {
    bound(node.param, names);
  } else if (node.type === 'BlockStatement' || node.type === 'StaticBlock') {
    lexical(node.body, names);
  } else if (node.type === 'SwitchStatement') {
    for (const c of node.cases) lexical(c.consequent, names);
  } else {
    const head = node.init ?? node.left;
    if (head?.type === 'VariableDeclaration' && head.kind !== 'var') for (const d of head.declarations) bound(d.id, names);
  }
  return names;
}

/**
 * Walks `root`: `ref(identifier, scopes, write)` at each name it reads or writes, `scopes` the scopes around it, outermost
 * first, each `{ node, names }`; `enter(node, scopes)` at each node, inside the scope it opens.
 */
function walk(root, ref, enter = () => {}) {
  const visit = (n, scopes) => {
    if (!n || typeof n !== 'object') return;
    if (Array.isArray(n)) return n.forEach(c => visit(c, scopes));
    if (n.type === 'Program' || FUNCTIONS.has(n.type) || BLOCKS.has(n.type) || n.type === 'CatchClause') scopes = [...scopes, { node: n, names: new Set(declared(n)) }];
    enter(n, scopes);
    switch (n.type) {
      case 'Identifier':
        return ref(n, scopes, false);
      case 'MemberExpression':
        visit(n.object, scopes);
        if (n.computed) visit(n.property, scopes);
        return;
      case 'Property':
      case 'MethodDefinition':
      case 'PropertyDefinition':
        if (n.computed) visit(n.key, scopes);
        visit(n.value, scopes);
        return;
      case 'LabeledStatement': return visit(n.body, scopes);
      case 'BreakStatement':
      case 'ContinueStatement':
      case 'MetaProperty':
      case 'ImportDeclaration':
        return;
      case 'ExportNamedDeclaration':
        if (n.source) return;
        break;
      case 'ExportSpecifier':
        return visit(n.local, scopes);
      case 'AssignmentExpression':
        target(n.left, scopes);
        return visit(n.right, scopes);
      case 'UpdateExpression':
        return target(n.argument, scopes);
      case 'ForInStatement':
      case 'ForOfStatement':
        if (n.left.type === 'VariableDeclaration') visit(n.left, scopes);
        else target(n.left, scopes);
        visit(n.right, scopes);
        return visit(n.body, scopes);
      case 'VariableDeclarator':
        // its names are its scope's; a pattern's defaults and computed keys are read
        visitPattern(n.id, scopes);
        return visit(n.init, scopes);
    }
    if (FUNCTIONS.has(n.type)) {
      for (const p of n.params) visitPattern(p, scopes);
      return visit(n.body, scopes);
    }
    if (n.type === 'CatchClause') return visit(n.body, scopes);
    for (const [k, c] of Object.entries(n)) if (k !== 'type' && k !== 'start' && k !== 'end' && k !== 'id') visit(c, scopes);
    // a class or function expression's own name is no read; any other node's `id` is
    if (n.id && !['ClassDeclaration', 'ClassExpression'].includes(n.type)) visit(n.id, scopes);
  };
  const visitPattern = (p, scopes) => {
    if (!p) return;
    if (p.type === 'AssignmentPattern') { visitPattern(p.left, scopes); return visit(p.right, scopes); }
    if (p.type === 'ObjectPattern') for (const q of p.properties) { if (q.computed) visit(q.key, scopes); visitPattern(q.type === 'RestElement' ? q.argument : q.value, scopes); }
    if (p.type === 'ArrayPattern') for (const q of p.elements) visitPattern(q, scopes);
    if (p.type === 'RestElement') visitPattern(p.argument, scopes);
  };
  // What an assignment writes: its names are written, a member's object and a default are read.
  const target = (p, scopes) => {
    if (!p) return;
    switch (p.type) {
      case 'Identifier': return ref(p, scopes, true);
      case 'ParenthesizedExpression': return target(p.expression, scopes);
      case 'AssignmentPattern': target(p.left, scopes); return visit(p.right, scopes);
      case 'ObjectPattern':
        for (const q of p.properties) { if (q.computed) visit(q.key, scopes); target(q.type === 'RestElement' ? q.argument : q.value, scopes); }
        return;
      case 'ArrayPattern': for (const q of p.elements) target(q, scopes); return;
      case 'RestElement': return target(p.argument, scopes);
      default: return visit(p, scopes);
    }
  };
  visit(root, []);
}

/** Every name `root` reads that it does not declare, in the order first read. */
export function freeNames(root) {
  const free = new Set();
  walk(root, (id, scopes) => { if (!scopes.some(s => s.names.has(id.name))) free.add(id.name); });
  return [...free];
}

/** The local name the module imports the runtime's `lv` under, if it does. */
function lvName(program) {
  for (const s of program.body) {
    if (s.type !== 'ImportDeclaration' || s.source.value !== './rt.js') continue;
    for (const spec of s.specifiers) if (spec.type === 'ImportSpecifier' && (spec.imported.name ?? spec.imported.value) === 'lv') return spec.local.name;
  }
  return null;
}

const within = (n, outer) => outer.start <= n.start && n.end <= outer.end;
const innermost = (scopes, name) => scopes.findLast(s => s.names.has(name)) ?? null;
const unwrap = e => (e?.type === 'ParenthesizedExpression' ? unwrap(e.expression) : e);

/**
 * The declarations each deferred body owns (`calls`, its `lv` calls): those that move into the body's module, by the
 * binding each declares. A declaration moves when every read of its name in the module is inside that one body, or
 * inside another declaration that moves with it; when nothing writes its name; and when making it has no effect: a
 * function, a literal table (numbers, strings, regular expressions, arrays and objects of them), the runtime's `act`
 * of a function, or an arrow called at once that returns one of these. It may read a name the body is handed only when
 * nothing writes that name and the body sees the same binding by it. A statement `name.key = <one of these>` beside
 * it (an action's `a.n = "pick"`) moves with it.
 *
 * Each goes where it is made as often as before. One at the module's top (a table, a `$$m` map) is made once: at the
 * view's top when it reads nothing it would be handed (`top`), else once at the first build (`memo`: `let x;` at the
 * view's top, `x ??= (<its value>);` in the body), as what it reads is the module's and the same at every build; a
 * function declared there that reads a handed name stays. One inside a function (an action, made once a page) is made
 * at each build of the body (`build`), as it reads that call's names; an action has no identity a page reads.
 */
function owned(program, calls, file) {
  const imports = new Map();
  for (const s of program.body)
    if (s.type === 'ImportDeclaration') for (const spec of s.specifiers) imports.set(spec.local.name, { from: s.source.value, name: spec.imported?.name ?? spec.imported?.value });
  // A view's module is handed the runtime's functions as the parameters of its `v`.
  const handedFn = file.startsWith('view-') ? program.body.find(s => s.type === 'ExportNamedDeclaration')?.declaration?.declarations?.[0]?.init : null;
  const bindings = new Map(), globals = new Map(), byId = new Map(), scopeOf = new Map(), chains = new Map();
  const bindingOf = (scope, name) => {
    const table = scope ? (bindings.get(scope) ?? bindings.set(scope, new Map()).get(scope)) : globals;
    if (!table.has(name)) table.set(name, { name, scope, refs: [], writes: 0 });
    return table.get(name);
  };
  const bodies = new Set(calls.flatMap(c => [c.arguments[2], c.arguments[2].body]));
  const statements = new Set();
  walk(program, (id, scopes, write) => {
    const b = bindingOf(innermost(scopes, id.name), id.name);
    b.refs.push(id);
    if (write) b.writes++;
    byId.set(id, b);
  }, (n, scopes) => {
    const own = scopes.at(-1);
    if (own?.node === n) scopeOf.set(n, own);
    // the scopes a closure's body sees, and those a statement of a list sees
    if (bodies.has(n)) chains.set(n, scopes);
    if (n.type === 'VariableDeclaration' || n.type === 'ExpressionStatement') chains.set(n, scopes);
    if (n.type === 'FunctionDeclaration') chains.set(n, scopes.slice(0, -1));
    if (n.type === 'Program' || n.type === 'BlockStatement') statements.add(n);
  });
  // The runtime's `act`, which makes an action of its function and does nothing else (rt.js).
  const act = id => {
    const b = byId.get(id);
    if (!b?.scope) return false;
    if (handedFn) return b.name === 'act' && b.scope.node === handedFn;
    const i = b.scope.node.type === 'Program' && imports.get(b.name);
    return !!i && i.from === './rt.js' && i.name === 'act';
  };
  const pure = e => {
    e = unwrap(e);
    switch (e?.type) {
      case 'Literal': case 'Identifier': case 'ArrowFunctionExpression': case 'FunctionExpression': return true;
      case 'TemplateLiteral': return e.expressions.length === 0;
      case 'ArrayExpression': return e.elements.every(x => x === null || (x.type !== 'SpreadElement' && pure(x)));
      case 'ObjectExpression': return e.properties.every(p => p.type === 'Property' && (!p.computed || unwrap(p.key).type === 'Literal') && pure(p.value));
      case 'UnaryExpression':
        if (['!', 'void', 'typeof'].includes(e.operator)) return pure(e.argument);
        return ['-', '+'].includes(e.operator) && unwrap(e.argument).type === 'Literal' && typeof unwrap(e.argument).value === 'number';
      case 'CallExpression': {
        if (e.optional || e.arguments.some(a => a.type === 'SpreadElement' || !pure(a))) return false;
        const f = unwrap(e.callee);
        if (f.type === 'Identifier') return act(f);
        return f.type === 'ArrowFunctionExpression' && f.expression && !f.async && f.params.every(p => p.type === 'Identifier') && pure(f.body);
      }
      default: return false;
    }
  };
  // Every declaration that could move: one `const` or `let` of a name, or a function, in a statement list. One that
  // holds a deferred body of its own stays, with the body, which is split where it is.
  const decls = new Map();
  const holdsBody = s => calls.some(c => within(c, s));
  for (const list of statements) {
    const scope = scopeOf.get(list);
    const top = list.type === 'Program';
    for (const s of list.body) {
      if (s.type === 'FunctionDeclaration' && s.id) decls.set(bindingOf(scope, s.id.name), { stmt: s, fn: true, top, pure: !holdsBody(s), attached: [] });
      if (s.type === 'VariableDeclaration' && s.kind !== 'var' && s.declarations.length === 1 && s.declarations[0].id.type === 'Identifier' && s.declarations[0].init) {
        const d = s.declarations[0];
        decls.set(bindingOf(scope, d.id.name), { stmt: s, init: d.init, fn: false, top, pure: pure(d.init) && !holdsBody(s), attached: [] });
      }
    }
    for (const s of list.body) {
      const e = s.type === 'ExpressionStatement' && unwrap(s.expression);
      const left = e?.type === 'AssignmentExpression' && e.operator === '=' && unwrap(e.left);
      if (left?.type !== 'MemberExpression' || left.object.type !== 'Identifier' || (left.computed && unwrap(left.property).type !== 'Literal') || !pure(e.right)) continue;
      const d = decls.get(byId.get(left.object));
      if (d && list.body.includes(d.stmt)) d.attached.push(s);
    }
  }
  // What each declaration reads from outside it, by binding.
  const reads = d => {
    const chain = chains.get(d.stmt), out = new Map();
    for (const part of [d.stmt, ...d.attached]) for (const name of freeNames(part)) out.set(name, bindingOf(innermost(chain, name), name));
    return out;
  };
  return calls.map(call => {
    const closure = call.arguments[2], chain = chains.get(closure.body) ?? chains.get(closure);
    const outside = chains.get(closure).slice(0, -1);
    // Every declaration the body reads, and each that one of them reads, in turn.
    const moving = new Map(), queue = freeNames(closure).map(name => bindingOf(innermost(outside, name), name));
    while (queue.length) {
      const b = queue.pop(), d = decls.get(b);
      if (!d || moving.has(b)) continue;
      d.reads ??= reads(d);
      moving.set(b, d);
      queue.push(...d.reads.values());
    }
    const form = new Map();
    for (let changed = true; changed;) {
      changed = false;
      const drop = b => { moving.delete(b); changed = true; };
      for (const [b, d] of moving) {
        const inside = id => within(id, closure) || [...moving.values()].some(e => [e.stmt, ...e.attached].some(s => within(id, s)));
        // The body must see it by its name, as it will once it is the view's (and a function's `arguments` would be
        // another's in the body).
        if (!d.pure || b.writes || !b.refs.every(inside) || innermost(chain, b.name) !== b.scope || d.reads.has('arguments')) { drop(b); continue; }
        // a name it reads that stays is handed to the body: one binding, the same at every build
        if (![...d.reads].every(([name, r]) => r === b || moving.has(r) || (!r.writes && innermost(chain, name) === r.scope))) drop(b);
      }
      // Where each goes: what a declaration at the module's top reads decides it.
      for (const [b, d] of moving) {
        let at = 'build';
        if (d.top) {
          const reads = [...d.reads.values()].filter(r => r !== b);
          // (a global `v` would be the view's own)
          at = reads.every(r => (!r.scope && r.name !== 'v') || (moving.has(r) && form.get(r) !== 'memo')) ? 'top' : 'memo';
          // a function or an attached statement can't wait for the first build
          if (at === 'memo' && (d.fn || d.attached.length)) { drop(b); continue; }
        }
        if (form.get(b) !== at) { form.set(b, at); changed = true; }
      }
      for (const b of form.keys()) if (!moving.has(b)) form.delete(b);
    }
    const sorted = [...moving].sort(([, a], [, b]) => a.stmt.start - b.stmt.start);
    return { closure, moved: sorted.map(([b, d]) => ({ name: b.name, at: form.get(b), ...d })) };
  });
}

/**
 * `code`'s deferred bodies moved out: the module with each `lv` call's closure replaced by its view's loader, and each
 * view's module by its file name. A loader given a query (`?retry=<n>`, document.js `fetched`) imports the view at
 * `retryURL(view)`, an expression of its URL (a bundler's, as the module's own name is the bundler's to change), plus
 * the query: a URL the engine has not failed to fetch.
 */
export function splitDeferred(code, file = 'app.js', retryURL = view => JSON.stringify(`./${view.name}`)) {
  if (!code.includes('lv(')) return { code, views: [] };
  const { program, errors } = parseSync(file, code);
  if (errors.length) throw new Error(`defer-split: ${file} does not parse: ${errors[0].message}`);
  // In a view's module, the runtime's `lv` is one of the names it is handed.
  const lv = lvName(program) ?? (file.startsWith('view-') ? 'lv' : null);
  if (!lv) return { code, views: [] };
  const calls = [];
  const find = (n, inside) => {
    if (!n || typeof n !== 'object') return;
    if (Array.isArray(n)) return n.forEach(c => find(c, inside));
    const ours = n.type === 'CallExpression' && n.callee.type === 'Identifier' && n.callee.name === lv && n.arguments.length === 4
      && n.arguments[0].type === 'Identifier' && n.arguments[2].type === 'ArrowFunctionExpression' && n.arguments[2].params.length === 0
      && n.arguments[3].type === 'Literal' && Number.isInteger(n.arguments[3].value);
    // only the outermost: a body inside a body is its view's module's to move
    if (ours && !inside) calls.push(n);
    for (const [k, c] of Object.entries(n)) if (k !== 'type' && k !== 'start' && k !== 'end') find(c, inside || ours);
  };
  find(program, false);
  if (!calls.length) return { code, views: [] };
  const views = [], edits = [];
  const text = s => code.slice(s.start, s.end);
  owned(program, calls, file).forEach(({ closure, moved }, i) => {
    const node = calls[i].arguments[3];
    const name = `view-e${node.value}.js`;
    let head = '', handed = freeNames(closure), body = text(closure.body);
    if (moved.length) {
      const group = d => [d.stmt, ...d.attached].map(text).join('');
      const top = moved.filter(d => d.at === 'top'), memo = moved.filter(d => d.at === 'memo');
      const start = memo.map(d => `${d.name}??=(${text(d.init)});`).join('') + moved.filter(d => d.at === 'build').map(group).join('');
      const own = closure.body.type === 'BlockStatement' ? code.slice(closure.body.start + 1, closure.body.end - 1) : `return(${body});`;
      body = `{${start}${own}}`;
      const local = new Set([...top, ...memo].map(d => d.name));
      handed = freeNames(parseSync('view.js', `()=>${body}`).program.body[0].expression).filter(n => !local.has(n));
      head = top.map(group).join('') + (memo.length ? `let ${memo.map(d => d.name).join(',')};` : '');
      for (const d of moved) for (const s of [d.stmt, ...d.attached]) edits.push({ start: s.start, end: s.end, text: '' });
    }
    const view = { name, code: `${head}export const v=([${handed}])=>${body};\n` };
    views.push(view);
    edits.push({ start: closure.start, end: node.end,
      text: `m=>m.v([${handed}])` + code.slice(closure.end, node.end) + `,q=>import(q?${retryURL(view)}+q:${JSON.stringify(`./${name}`)})` });
  });
  let out = '', at = 0;
  for (const e of edits.sort((a, b) => a.start - b.start)) {
    out += code.slice(at, e.start) + e.text;
    // what moved from lines of its own takes the lines with it
    at = e.end + (!e.text && (!out || out.endsWith('\n')) && code[e.end] === '\n' ? 1 : 0);
  }
  out += code.slice(at);
  return { code: out, views };
}

/** Rolldown plugin splitting deferred view bodies into per-view chunks in production builds. */
export function deferredViewsPlugin(gen, generatedRoots) {
  return {
    name: 'deferred-views',
    transform(code, id) {
      if (!/^(app|view-[\w$]+)\.js$/.test(basename(id)) || !generatedRoots.includes(dirname(id))) return null;
      const split = splitDeferred(code, basename(id), view => {
        writeFileSync(resolve(gen, view.name), view.code);
        return `import.meta.ROLLUP_FILE_URL_${this.emitFile({ type: 'chunk', id: resolve(gen, view.name) })}`;
      });
      return split.views.length ? { code: split.code } : null;
    },
  };
}

/** Write `.gen/views.json` mapping plan node id -> chunk filename when deferred view chunks exist. */
export function writeDeferredViews(gen, output) {
  const views = Object.fromEntries(output
    .filter(file => file.type === 'chunk' && file.facadeModuleId && /^view-e\d+\.js$/.test(basename(file.facadeModuleId)))
    .map(file => [basename(file.facadeModuleId).match(/\d+/)[0], file.fileName]));
  const path = resolve(gen, 'views.json');
  if (Object.keys(views).length) writeFileSync(path, JSON.stringify(views));
  else rmSync(path, { force: true });
}
