import { test } from 'bun:test';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { installBrowserRunner } from './adoption-oracle-browser.mjs';
import { runBrowserDifftest } from './browser-difftest.mjs';

// L2 of expo/exact#3068. Each case uses separate serve, adopt and fresh documents.
const ROOT = resolve(import.meta.dir, '../..');

const DEFAULT_SEED = Number(process.env.ORACLE_SEED ?? 0x30682026) >>> 0;
const LATER_COMMITS = 3;
const CASE_COUNTS = {
  equal: 40,
  'list-shrunk': 20,
  'list-grown': 20,
  'list-emptied': 20,
  mixed: 20,
  'parser-and-host-nodes': 10,
  'same-arm': 1,
  'waiting-row-replay': 3,
  'archive-becomes-delete': 4,
  'virtual-row-update': 1,
  probe: 5,
  skipped: 1,
};

// O1 and O2 compare comment positions, while served and fresh markers may
// carry different data. LLP 1048.000 D6 also allows a served replay marker,
// paint summary and inline isolation declaration retained on the original element.
// Each virtual row's data-view must resolve to that row in its own realm.

// Known origin/main adoption defects (expo/exact#3068). Each entry names the
// probe, what fails today, and which landing removes it from this skip list.
// Set ORACLE_ENABLE=<name>[,<name>...] or ORACLE_ENABLE=all to run skipped classes.
const SKIPPED_CLASSES = {
  'markdown-children': {
    landing: 'Markdown children fix before 5',
    description: 'Markdown with children mounts pieces alongside the authored children.',
  },
  'bound-text-anchors': {
    landing: 'bound-text fix before 5',
    description: 'A bound text write removes the anchors of an empty region.',
  },
  'stale-virtual-window': {
    landing: 'virtual window fix before 5',
    description: 'A served virtual window keeps its keyed rows when the client has none.',
  },
  'virtual-window-shells': {
    landing: 'virtual window fix before 5',
    description: 'A served spacer and underflow slack keep an unchanged virtual window from adopting.',
  },
  'waiting-row-head': {
    landing: 'waiting-row head settlement fix',
    description: 'Found by oracle (host/web-js/mount.js:568-582): slice() runs Paint.flush() after adoptLazy but never drains After, so a head in a waiting row does not publish until a later commit.',
  },
};

const ENABLED_OVERRIDE = new Set(
  (process.env.ORACLE_ENABLE ?? '').split(',').map(s => s.trim()).filter(Boolean),
);
const isSkipped = name =>
  Object.hasOwn(SKIPPED_CLASSES, name) && !ENABLED_OVERRIDE.has('all') && !ENABLED_OVERRIDE.has(name);

// Pre-built Markdown piece payloads (navigation/markup.js renderMarkup format),
// loaded into globalThis.__exactMarkdownBuilt in every realm so Markdown leaves
// render synchronously without fetching markdown.wasm.
const MD_CORPUS = [
  ['**bold**', JSON.stringify([['bold', 1, 700, 0, '']])],
  ['*italic*', JSON.stringify([['italic', 1, 0, 1, '']])],
  ['code and [ref](/x)', JSON.stringify([['code and ', 1, 0, 2, ''], ['ref', 1, 0, 8, '/x']])],
  ['plain text', JSON.stringify([['plain text', 1, 0, 0, '']])],
];
const MD_KEYS = MD_CORPUS.map(([src]) => src);
const MD_BUILT_DATA = MD_CORPUS.map(([src, pieces]) => [src, '', '', pieces]);


function makeRng(seed) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return {
    next,
    int: (lo, hi) => lo + Math.floor(next() * (hi - lo + 1)),
    pick: arr => arr[Math.floor(next() * arr.length)],
    chance: p => next() < p,
  };
}


const CONTAINER_TAGS = ['div', 'section', 'article'];
const INLINE_LEAF_TAGS = ['span', 'b', 'em', 'strong'];
const BLOCK_LEAF_TAGS = ['div', 'p', 'span', 'b'];

const elem = (id, tag, opts = {}) => ({
  kind: 'elem',
  id,
  tag,
  text: opts.text ?? null,
  boundText: opts.boundText ?? null,
  useBound: !!opts.useBound,
  bindRow: !!opts.bindRow,
  paintBox: !!opts.paintBox,
  svg: !!opts.svg,
  surface: !!opts.surface,
  markdown: opts.markdown ?? null,
  attrs: opts.attrs ?? null,
  children: opts.children ?? [],
});
const button = (id, label, opts = {}) => ({
  kind: 'button',
  id,
  label,
  bindRow: !!opts.bindRow,
  testId: opts.testId ?? null,
});
const input = (id, opts = {}) => ({
  kind: 'input',
  id,
  testId: opts.testId ?? null,
});
const mdNode = (id, slot) => ({ kind: 'md', id, slot });
const headNode = (id, slot, bindRow = false) => ({ kind: 'head', id, slot, bindRow });
const ifNode = (id, slot, a0, a1, forKey = null) => ({ kind: 'if', id, slot, a0, a1, forKey });
const matchNode = (id, slot, a0, a1) => ({ kind: 'match', id, slot, a0, a1 });
const forNode = (id, slot, row, forKey = null) => ({ kind: 'for', id, slot, forKey, row });

const emptyState = () => ({ bools: [], opts: [], lists: [], texts: [], mds: [], titles: [] });
const cloneState = structuredClone;
const stateField = { bool: 'bools', opt: 'opts', list: 'lists', text: 'texts', md: 'mds', title: 'titles' };
const statesEqual = (a, b) => JSON.stringify(a) === JSON.stringify(b);

function makeBuilder(rng, opts = {}) {
  let nextId = 1;
  const state = emptyState();
  const id = () => nextId++;
  const addBool = v => (state.bools.push(v), state.bools.length - 1);
  const addOpt = v => (state.opts.push(v), state.opts.length - 1);
  const addList = items => (state.lists.push([...items]), state.lists.length - 1);
  const addText = v => (state.texts.push(v), state.texts.length - 1);
  const addMd = v => (state.mds.push(v), state.mds.length - 1);
  const addTitle = v => (state.titles.push(v), state.titles.length - 1);

  const allowTextBefore = !!opts.allowTextBefore;
  const allowNoSecondArmFalse = !!opts.allowNoSecondArmFalse;
  const allowHeadInRow = opts.allowHeadInRow !== false;

  function makeLeaf(phrasing, inRow, inMatch) {
    const canHead = !inRow || allowHeadInRow;
    const roll = rng.next();
    if (!phrasing && roll < 0.14) return mdNode(id(), addMd(rng.pick(MD_KEYS)));
    if (canHead && roll < 0.24) return headNode(id(), addTitle(`T${nextId}`), inRow && rng.chance(0.5));
    if (roll < 0.42) {
      return button(id(), `B${nextId}`, {
        bindRow: inRow && rng.chance(0.7),
        testId: rng.chance(0.5) ? `btn-${nextId}` : null,
      });
    }
    if (roll < 0.52) return input(id(), { testId: rng.chance(0.5) ? `inp-${nextId}` : null });
    const tag = rng.pick(phrasing ? INLINE_LEAF_TAGS : BLOCK_LEAF_TAGS);
    if (inMatch && rng.chance(0.45)) return elem(id(), tag, { useBound: true });
    if (inRow && rng.chance(0.5)) return elem(id(), tag, { bindRow: true });
    if (rng.chance(0.5)) return elem(id(), tag, { boundText: addText(`t${nextId}`) });
    return elem(id(), tag, {
      text: `s${nextId}`,
      paintBox: !phrasing && tag === 'div' && rng.chance(0.25),
      attrs: rng.chance(0.3) ? { 'data-tag': `v${nextId}` } : null,
    });
  }

  function makeNode(depth, phrasing, inRow, inMatch) {
    if (depth <= 0) return makeLeaf(phrasing, inRow, inMatch);
    const roll = rng.next();
    if (roll < 0.25) {
      const noSecond = rng.chance(0.35);
      const initial = noSecond && !allowNoSecondArmFalse ? true : rng.chance(0.5);
      const a0 = makeChildren(depth - 1, phrasing, inRow, inMatch, 1, 2);
      const a1 = noSecond ? null : (rng.chance(0.2) ? [] : makeChildren(depth - 1, phrasing, inRow, inMatch, 1, 2));
      return ifNode(id(), addBool(initial), a0, a1);
    }
    if (roll < 0.45) {
      const noSecond = rng.chance(0.3);
      const initial = noSecond && !allowNoSecondArmFalse ? `m${nextId}` : (rng.chance(0.5) ? `m${nextId}` : null);
      const a0 = makeChildren(depth - 1, phrasing, inRow, true, 1, 2);
      const a1 = noSecond ? null : makeChildren(depth - 1, phrasing, inRow, inMatch, 1, 2);
      return matchNode(id(), addOpt(initial), a0, a1);
    }
    if (roll < 0.72) {
      const count = rng.int(0, 3);
      const prefix = `k${state.lists.length}_`;
      const items = Array.from({ length: count }, (_, i) => `${prefix}${i}`);
      const slot = addList(items);
      const multi = rng.chance(0.45);
      const row = makeRowNodes(depth - 1, phrasing, multi, inMatch);
      return forNode(id(), slot, row);
    }
    if (roll < 0.88 && !phrasing) {
      const hasLead = allowTextBefore && rng.chance(0.35);
      const tag = hasLead && rng.chance(0.5) ? 'p' : rng.pick(CONTAINER_TAGS);
      return elem(id(), tag, {
        text: hasLead ? `Lead${nextId}` : null,
        paintBox: tag === 'div' && rng.chance(0.2),
        children: makeChildren(depth - 1, tag === 'p', inRow, inMatch, 1, 3),
      });
    }
    return makeLeaf(phrasing, inRow, inMatch);
  }

  function makeRowNodes(depth, phrasing, multi, inMatch) {
    if (!multi) {
      if (depth > 0 && !phrasing && rng.chance(0.55)) {
        return [elem(id(), rng.pick(CONTAINER_TAGS), { children: makeChildren(depth - 1, false, true, inMatch, 1, 2) })];
      }
      return [makeLeaf(phrasing, true, inMatch)];
    }
    const n = rng.int(2, 3);
    const out = [];
    for (let i = 0; i < n; i++) out.push(makeLeaf(phrasing, true, inMatch));
    return out;
  }

  function makeChildren(depth, phrasing, inRow, inMatch, minCount, maxCount) {
    const count = rng.int(minCount, maxCount);
    const out = [];
    for (let i = 0; i < count; i++) out.push(makeNode(depth, phrasing, inRow, inMatch));
    return out;
  }

  return { state, id, addBool, addOpt, addList, addText, addMd, addTitle, makeLeaf, makeNode, makeChildren };
}

function makeLaterCommits(rng, clientState, count = LATER_COMMITS) {
  const cur = cloneState(clientState);
  const commits = [];
  let seq = 0;
  for (let step = 0; step < count; step++) {
    const ops = [];
    const available = ['lists', 'bools', 'opts', 'texts', 'mds', 'titles'].filter(k => cur[k].length);
    if (!available.length) break;
    const opCount = rng.int(1, Math.min(2, available.length));
    for (let j = 0; j < opCount; j++) {
      const k = rng.pick(available);
      seq++;
      if (k === 'bools') {
        const slot = rng.int(0, cur.bools.length - 1);
        cur.bools[slot] = !cur.bools[slot];
        ops.push({ kind: 'bool', slot, value: cur.bools[slot] });
      } else if (k === 'opts') {
        const slot = rng.int(0, cur.opts.length - 1);
        cur.opts[slot] = cur.opts[slot] == null ? `v${seq}` : (rng.chance(0.6) ? null : `v${seq}`);
        ops.push({ kind: 'opt', slot, value: cur.opts[slot] });
      } else if (k === 'texts') {
        const slot = rng.int(0, cur.texts.length - 1);
        cur.texts[slot] = `u${seq}`;
        ops.push({ kind: 'text', slot, value: cur.texts[slot] });
      } else if (k === 'mds') {
        const slot = rng.int(0, cur.mds.length - 1);
        cur.mds[slot] = rng.pick(MD_KEYS);
        ops.push({ kind: 'md', slot, value: cur.mds[slot] });
      } else if (k === 'titles') {
        const slot = rng.int(0, cur.titles.length - 1);
        cur.titles[slot] = `H${seq}`;
        ops.push({ kind: 'title', slot, value: cur.titles[slot] });
      } else {
        const slot = rng.int(0, cur.lists.length - 1);
        const list = [...cur.lists[slot]];
        const action = rng.int(0, 4);
        if (action === 0 || list.length === 0) list.push(`c${seq}`);
        else if (action === 1) list.unshift(`c${seq}`);
        else if (action === 2) list.splice(rng.int(0, list.length - 1), 1);
        else if (action === 3 && list.length >= 2) list.reverse();
        else list.length = 0;
        cur.lists[slot] = list;
        ops.push({ kind: 'list', slot, value: [...list] });
      }
    }
    commits.push(ops);
  }
  return commits;
}

function generateScenario(rng, className, caseIndex = 0) {
  if (className === 'same-arm') {
    const b = makeBuilder(rng);
    const opt = b.addOpt(`served-${rng.int(1, 100)}`), text = b.addText('Hidden');
    const nodes = [
      matchNode(b.id(), opt, [elem(b.id(), 'b', { text: 'Shown' })], [elem(b.id(), 'b', { boundText: text })]),
      button(b.id(), 'Save'),
      elem(b.id(), 'div', { surface: true }),
    ];
    const server = cloneState(b.state), client = cloneState(server);
    client.opts[opt] = 'client';
    return { nodes, server, client, earlyAct: { kind: 'click', targetIndex: 0 }, commits: [
      [{ kind: 'text', slot: text, value: 'Updated while hidden' }],
      [{ kind: 'opt', slot: opt, value: null }],
      [{ kind: 'opt', slot: opt, value: 'back' }],
    ] };
  }
  if (['parser-and-host-nodes', 'markdown-children', 'bound-text-anchors', 'waiting-row-replay',
    'archive-becomes-delete', 'stale-virtual-window', 'virtual-window-shells', 'virtual-row-update'].includes(className)) {
    let nestedKeySlot;
    const b = makeBuilder(rng);
    let nodes, earlyAct, clientEdit, firstCommit, deferRows, impliedBody, virtual;
    switch (className) {
      case 'parser-and-host-nodes': {
        const keys = [1e21, -2.5, '1e+21', rng.int(3, 10)];
        const slot = b.addList(keys);
        const row = elem(b.id(), 'tr', { children: [elem(b.id(), 'td', { bindRow: true })] });
        nodes = [
          elem(b.id(), 'table', { children: [
            elem(b.id(), 'tbody', { children: [
              elem(b.id(), 'tr', { children: [elem(b.id(), 'th', { text: 'Key' })] }),
              forNode(b.id(), slot, [row]),
            ] }),
          ] }),
          elem(b.id(), 'p', { text: ' leading  ', children: [elem(b.id(), 'em', { text: 'text' })] }),
          elem(b.id(), 'select', { children: [
            elem(b.id(), 'option', { text: 'One' }),
            elem(b.id(), 'option', { text: 'Two', attrs: { selected: '' } }),
          ] }),
          elem(b.id(), 'textarea', { text: '<!--literal--> & text' }),
          elem(b.id(), 'svg', { svg: true, attrs: { viewBox: '0 0 10 10' }, children: [
            elem(b.id(), 'linearGradient', { svg: true, children: [elem(b.id(), 'stop', { svg: true })] }),
          ] }),
          elem(b.id(), 'div', { attrs: { 'data-exact-list': '' }, children: [
            forNode(b.id(), slot, [elem(b.id(), 'span', { bindRow: true })]),
          ] }),
          elem(b.id(), 'div', { surface: true, children: [elem(b.id(), 'span', { text: 'Overlay' })] }),
          input(b.id()),
        ];
        impliedBody = true;
        firstCommit = { kind: 'list', slot, value: [...keys].reverse() };
        break;
      }
      case 'markdown-children': {
        const slot = b.addMd(rng.pick(MD_KEYS));
        nodes = [elem(b.id(), 'div', { markdown: slot, children: [elem(b.id(), 'span', { text: 'authored' })] })];
        break;
      }
      case 'bound-text-anchors': {
        const text = b.addText(''), list = b.addList([]);
        nodes = [elem(b.id(), 'p', { boundText: text, children: [
          forNode(b.id(), list, [elem(b.id(), 'span', { bindRow: true })]),
        ] })];
        firstCommit = { kind: 'text', slot: text, value: 'Updated' };
        break;
      }
      case 'archive-becomes-delete':
      case 'waiting-row-replay': {
        const slot = b.addList(['first', 'waiting']), flag = b.addBool(true);
        const wrongAction = className === 'archive-becomes-delete';
        const changeKeys = wrongAction && caseIndex >= 2;
        const edit = !wrongAction && caseIndex === 2;
        const arm = (tag, label) => [elem(b.id(), tag, { children: [
          wrongAction && !changeKeys
            ? button(b.id(), caseIndex === 1 ? 'Confirm' : label, { testId: 'confirm' })
            : elem(b.id(), 'span', { text: label }),
        ] })];
        const row = [ifNode(b.id(), flag, arm('div', 'Archive'), arm('section', 'Delete'), 'waiting')];
        if (changeKeys) {
          nestedKeySlot = b.addList(['a', 'b']);
          row.unshift(forNode(b.id(), nestedKeySlot, [button(b.id(), 'Remove', { testId: 'remove' })], 'waiting'));
        } else if (!wrongAction) {
          row.unshift(edit ? input(b.id(), { testId: 'draft' }) : button(b.id(), 'Save', { testId: 'save' }));
        }
        nodes = [forNode(b.id(), slot, [elem(b.id(), 'article', { children: row })])];
        clientEdit = { kind: 'bool', slot: flag, value: false };
        earlyAct = edit ? { kind: 'input', targetIndex: 1, text: 'early-edit' }
          : { kind: 'click', targetIndex: wrongAction ? 1 : caseIndex };
        deferRows = true;
        break;
      }
      case 'stale-virtual-window':
      case 'virtual-row-update':
      case 'virtual-window-shells': {
        const stale = className === 'stale-virtual-window';
        const update = className === 'virtual-row-update';
        nodes = update
          ? [
            { kind: 'virtual', id: b.id(), slot: b.addList(['live']), slack: false,
              row: [elem(b.id(), 'span', { bindRow: true })] },
            { kind: 'virtual', id: b.id(), slot: b.addList(['opt-live']), slack: false, attrs: { role: 'listbox' },
              row: [elem(b.id(), 'span', { bindRow: true, attrs: { role: 'option' } })] },
          ]
          : (stale ? [['live']] : [[1e21, 2, 3, 4], ['short']]).map((keys, index) => ({
            kind: 'virtual', id: b.id(), slot: b.addList(keys), slack: index === 1,
            row: [elem(b.id(), 'span', { bindRow: true })],
          }));
        if (stale) clientEdit = { kind: 'list', slot: 0, value: [] };
        if (update) firstCommit = [{ kind: 'list', slot: 0, value: ['next'] }, { kind: 'list', slot: 1, value: ['opt-next'] }];
        virtual = true;
        break;
      }
    }
    const server = cloneState(b.state), client = cloneState(server);
    if (clientEdit) client[stateField[clientEdit.kind]][clientEdit.slot] = clientEdit.value;
    // Both acts target a. The first client removes it, while the second moves it past b.
    if (nestedKeySlot !== undefined) client.lists[nestedKeySlot] = caseIndex === 2 ? ['b', 'c'] : ['b', 'a'];
    const afterFirst = cloneState(client);
    const firstOps = Array.isArray(firstCommit) ? firstCommit : firstCommit ? [firstCommit] : null;
    if (firstOps) for (const op of firstOps) afterFirst[stateField[op.kind]][op.slot] = op.value;
    const commits = firstOps ? [firstOps, ...makeLaterCommits(rng, afterFirst, 2)] : makeLaterCommits(rng, client);
    return { nodes, server, client, commits, earlyAct, deferRows, impliedBody, virtual, draftTarget: impliedBody };
  }

  if (className === 'equal') {
    const deferRows = rng.chance(0.35);
    const b = makeBuilder(rng, {
      allowTextBefore: !isSkipped('P5'),
      allowNoSecondArmFalse: !isSkipped('P10c'),
      allowHeadInRow: !(deferRows && isSkipped('waiting-row-head')),
    });
    const rootChildren = b.makeChildren(2, false, false, false, 2, 4);
    rootChildren.push(input(b.id(), { testId: rng.chance(0.5) ? 'draft' : null }));
    rootChildren.push(button(b.id(), 'Act', { testId: 'act' }));
    if (deferRows) {
      const slot = b.addList(['w0', 'w1', 'w2']);
      rootChildren.unshift(forNode(b.id(), slot, [elem(b.id(), 'div', { children: [b.makeLeaf(false, true, false)] })]));
    }
    const server = cloneState(b.state), client = cloneState(b.state);
    const earlyInput = rng.chance(0.25);
    return {
      nodes: [elem(b.id(), 'div', { children: rootChildren })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows,
      usePaint: rng.chance(0.4),
      draftTarget: !earlyInput,
      earlyAct: earlyInput
        ? { kind: 'input', targetIndex: rng.int(0, 7), text: 'early-edit' }
        : { kind: 'click', targetIndex: rng.int(0, 15) },
    };
  }

  if (['list-shrunk', 'list-grown', 'list-emptied', 'O4-rebuild-region'].includes(className)) {
    const b = makeBuilder(rng, {
      allowTextBefore: !isSkipped('P5'),
      allowNoSecondArmFalse: !isSkipped('P10c'),
    });
    const mode = className === 'O4-rebuild-region' ? rng.pick(['list-shrunk', 'list-grown']) : className;
    const serverLen = mode === 'list-shrunk' ? rng.int(2, 4) : mode === 'list-emptied' ? rng.int(1, 3) : rng.int(0, 2);
    const listSlot = b.addList(Array.from({ length: serverLen }, (_, i) => `r${i}`));
    const multi = rng.chance(0.4);
    const row = multi
      ? [button(b.id(), 'Pick', { bindRow: true }), elem(b.id(), 'span', { bindRow: true })]
      : [elem(b.id(), rng.pick(CONTAINER_TAGS), {
          children: [button(b.id(), 'Pick', { bindRow: true }), ...(rng.chance(0.5) ? [b.makeLeaf(false, true, false)] : [])],
        })];
    const children = [
      b.makeNode(1, false, false, false),
      elem(b.id(), 'div', { children: [forNode(b.id(), listSlot, row)] }),
      ...(className === 'O4-rebuild-region' ? [elem(b.id(), 'div', { surface: true })] : []),
      input(b.id(), { testId: rng.chance(0.5) ? 'sib-input' : null }),
      button(b.id(), 'Sib', { testId: 'sib-btn' }),
    ];
    const server = cloneState(b.state), client = cloneState(b.state);
    if (mode === 'list-emptied') client.lists[listSlot] = [];
    else if (mode === 'list-shrunk') client.lists[listSlot] = server.lists[listSlot].slice(0, rng.int(1, serverLen - 1));
    else {
      const extra = Array.from({ length: rng.int(1, 2) }, (_, i) => `g${i}`);
      client.lists[listSlot] = rng.chance(0.5) ? [...server.lists[listSlot], ...extra] : [...extra, ...server.lists[listSlot]];
    }
    return {
      nodes: [elem(b.id(), 'div', { children })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows: false,
      usePaint: rng.chance(0.35),
      draftTarget: true,
      earlyAct: ['list-emptied', 'O4-rebuild-region'].includes(className) ? null : { kind: 'click', targetIndex: rng.int(0, 15) },
    };
  }

  if (className === 'P4') {
    // List 1 (whose row is an if or multi-root) shrinks/empties while adjacent list 2 grows ([]->[B]) before a footer.
    const b = makeBuilder(rng);
    const emptyFirst = caseIndex === 0 || rng.chance(0.5);
    const list1 = b.addList(emptyFirst ? ['A'] : ['keep', 'A']);
    const list2 = b.addList([]);
    const flag = b.addBool(true);
    const useIfRow = caseIndex === 0 ? true : rng.chance(0.65);
    const row1 = useIfRow
      ? [ifNode(b.id(), flag, [elem(b.id(), 'span', { text: 'A' })], [])]
      : [elem(b.id(), 'span', { text: 'A1' }), elem(b.id(), 'b', { text: 'A2' })];
    const row2 = useIfRow
      ? [elem(b.id(), 'span', { text: 'B' })]
      : [elem(b.id(), 'span', { text: 'B1' }), elem(b.id(), 'b', { text: 'B2' })];
    const children = [forNode(b.id(), list1, row1), forNode(b.id(), list2, row2), elem(b.id(), 'span', { text: 'end' })];
    if (rng.chance(0.5)) children.unshift(b.makeLeaf(false, false, false));
    const server = cloneState(b.state), client = cloneState(b.state);
    client.lists[list1] = emptyFirst ? [] : ['keep'];
    client.lists[list2] = ['B'];
    return {
      nodes: [elem(b.id(), 'div', { children })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows: false,
      usePaint: false,
      draftTarget: false,
      earlyAct: null,
    };
  }

  if (className === 'P4b') {
    const b = makeBuilder(rng);
    const list1 = b.addList(['a', 'stale']), list2 = b.addList(['c']), tag = rng.pick(['div', 'span']);
    const children = [
      forNode(b.id(), list1, [elem(b.id(), tag, { text: 'stale' })]),
      forNode(b.id(), list2, [elem(b.id(), tag, { text: 'fresh' })]),
    ];
    if (rng.chance(0.5)) children.push(b.makeLeaf(false, false, false));
    const server = cloneState(b.state), client = cloneState(b.state);
    client.lists[list1] = ['a'];
    client.lists[list2] = ['c', 'd'];
    return {
      nodes: [elem(b.id(), 'div', { children })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows: false,
      usePaint: false,
      draftTarget: false,
      earlyAct: null,
    };
  }

  if (className === 'P5') {
    const b = makeBuilder(rng);
    const kind = caseIndex === 0 ? 0 : rng.int(0, 3);
    let child, commits;
    if (kind === 0) {
      const listSlot = b.addList(caseIndex === 0 || rng.chance(0.6) ? [] : ['a']);
      child = forNode(b.id(), listSlot, [elem(b.id(), 'span', { bindRow: true })]);
      commits = [[{ kind: 'list', slot: listSlot, value: [...b.state.lists[listSlot], 'x'] }]];
    } else if (kind === 1) {
      const boolSlot = b.addBool(false);
      child = ifNode(b.id(), boolSlot, [elem(b.id(), 'span', { text: 'on' })], []);
      commits = [[{ kind: 'bool', slot: boolSlot, value: true }]];
    } else if (kind === 2) {
      const optSlot = b.addOpt(null);
      child = matchNode(b.id(), optSlot, [elem(b.id(), 'span', { useBound: true })], []);
      commits = [[{ kind: 'opt', slot: optSlot, value: 'v1' }]];
    } else {
      const titleSlot = b.addTitle('LeadHead');
      child = headNode(b.id(), titleSlot, false);
      commits = [[{ kind: 'title', slot: titleSlot, value: 'UpdatedHead' }]];
    }
    const holder = elem(b.id(), rng.pick(['p', 'div']), { text: 'Title', children: [child] });
    const server = cloneState(b.state), client = cloneState(b.state);
    return {
      nodes: [elem(b.id(), 'div', { children: [holder, input(b.id(), { testId: 'draft' })] })],
      server,
      client,
      commits: [...commits, ...makeLaterCommits(rng, client, 2)],
      deferRows: false,
      usePaint: false,
      draftTarget: true,
      earlyAct: null,
    };
  }

  if (className === 'P6') {
    const b = makeBuilder(rng);
    const keys = rng.chance(0.5) ? ['A', 'B'] : ['A', 'B', 'C'];
    const listSlot = b.addList(keys);
    const server = cloneState(b.state), client = cloneState(b.state);
    client.lists[listSlot] = [...keys.slice(1), keys[0]];
    return {
      nodes: [elem(b.id(), 'div', { children: [forNode(b.id(), listSlot, [button(b.id(), 'Row', { bindRow: true })])] })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows: false,
      usePaint: false,
      draftTarget: false,
      earlyAct: { kind: 'click', targetIndex: 0 },
    };
  }

  if (className === 'P9') {
    const b = makeBuilder(rng);
    const useMatch = caseIndex === 0 ? false : rng.chance(0.4);
    const variant = caseIndex < 3 ? caseIndex : rng.int(0, 2);
    const a0 = variant === 2 ? [button(b.id(), 'Archive')] : [elem(b.id(), 'b', { text: 'yes' })];
    const a1 = variant === 1 ? [] : variant === 2 ? [button(b.id(), 'Delete')] : [elem(b.id(), 'b', { text: 'no' })];
    const slot = useMatch ? b.addOpt('v') : b.addBool(true);
    const region = useMatch ? matchNode(b.id(), slot, a0, a1) : ifNode(b.id(), slot, a0, a1);
    const children = [region, ...(rng.chance(0.5) ? [b.makeLeaf(false, false, false)] : [])];
    const server = cloneState(b.state), client = cloneState(b.state);
    if (useMatch) client.opts[slot] = null;
    else client.bools[slot] = false;
    return {
      nodes: [elem(b.id(), 'div', { children })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows: false,
      usePaint: false,
      draftTarget: false,
      earlyAct: variant === 2 ? { kind: 'click', targetIndex: 0 } : null,
    };
  }

  if (className === 'P10c') {
    const b = makeBuilder(rng);
    const useMatch = rng.chance(0.4);
    const slot = useMatch ? b.addOpt(null) : b.addBool(false);
    const a0 = [elem(b.id(), 'span', { text: 'x' })];
    const region = useMatch ? matchNode(b.id(), slot, a0, null) : ifNode(b.id(), slot, a0, null);
    const server = cloneState(b.state), client = cloneState(b.state);
    const flipOp = useMatch ? { kind: 'opt', slot, value: 'v1' } : { kind: 'bool', slot, value: true };
    return {
      nodes: [elem(b.id(), 'div', { children: [region, elem(b.id(), 'span', { text: 'r' })] })],
      server,
      client,
      commits: [[flipOp], ...makeLaterCommits(rng, client, 2)],
      deferRows: false,
      usePaint: false,
      draftTarget: false,
      earlyAct: null,
    };
  }

  if (className === 'P11') {
    const b = makeBuilder(rng);
    const outerSlot = b.addList(['r0', 'r1', ...(rng.chance(0.5) ? ['r2'] : [])]);
    const innerSlot = b.addList(['keep', 'stale']);
    const innerList = forNode(b.id(), innerSlot, [elem(b.id(), 'span', { bindRow: true })], 'r1');
    const outerList = forNode(b.id(), outerSlot, [elem(b.id(), 'section', { children: [innerList] })]);
    const server = cloneState(b.state), client = cloneState(b.state);
    client.lists[innerSlot] = ['keep'];
    return {
      nodes: [elem(b.id(), 'div', { children: [outerList] })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows: true,
      usePaint: false,
      draftTarget: false,
      earlyAct: null,
    };
  }

  if (className === 'P13') {
    const b = makeBuilder(rng);
    const list1 = b.addList(['a', 'b']), list2 = b.addList(['c']);
    const children = [
      forNode(b.id(), list1, [button(b.id(), 'L1', { bindRow: true })]),
      forNode(b.id(), list2, [button(b.id(), 'L2', { bindRow: true })]),
    ];
    const server = cloneState(b.state), client = cloneState(b.state);
    client.lists[list1] = ['a'];
    client.lists[list2] = ['b', 'c'];
    return {
      nodes: [elem(b.id(), 'div', { children })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows: false,
      usePaint: false,
      draftTarget: false,
      earlyAct: { kind: 'click', targetIndex: 1 },
    };
  }

  if (className === 'waiting-row-head') {
    const b = makeBuilder(rng);
    const listSlot = b.addList(['w0', 'w1', ...(rng.chance(0.5) ? ['w2'] : [])]);
    const titleSlot = b.addTitle('RowHead');
    const row = [elem(b.id(), 'div', { children: [headNode(b.id(), titleSlot, true)] })];
    const server = cloneState(b.state), client = cloneState(b.state);
    return {
      nodes: [elem(b.id(), 'div', { children: [forNode(b.id(), listSlot, row)] })],
      server,
      client,
      commits: makeLaterCommits(rng, client),
      deferRows: true,
      usePaint: false,
      draftTarget: false,
      earlyAct: null,
    };
  }

  // General mixed generator: draws from every currently-enabled class so removing
  // entries from SKIPPED_CLASSES widens mixed fuzzing automatically.
  const pool = ['equal', 'list-shrunk', 'list-grown'];
  for (const name of ['list-emptied', 'P4', 'P4b', 'P5', 'P6', 'P9', 'P10c', 'P11', 'P13', 'waiting-row-head']) {
    if (!isSkipped(name)) pool.push(name);
  }
  return generateScenario(rng, rng.pick(pool), caseIndex);
}


function formatNodes(nodes, indent = '  ') {
  const lines = [];
  for (const n of nodes) {
    if (n.kind === 'elem') {
      const bits = [];
      if (n.text != null) bits.push(`text=${JSON.stringify(n.text)}`);
      if (n.boundText != null) bits.push(`bound=texts[${n.boundText}]`);
      if (n.useBound) bits.push('bound=match');
      if (n.bindRow) bits.push('bound=row');
      if (n.paintBox) bits.push('paintBox');
      if (n.markdown !== null) bits.push('markdown=mds[' + n.markdown + ']');
      if (n.svg) bits.push('svg');
      if (n.surface) bits.push('surface');
      if (n.attrs) bits.push(`attrs=${JSON.stringify(n.attrs)}`);
      lines.push(`${indent}<${n.tag}>${bits.length ? ` (${bits.join(', ')})` : ''}`);
      if (n.children.length) lines.push(...formatNodes(n.children, indent + '  '));
    } else if (n.kind === 'button') {
      lines.push(`${indent}<button> (${n.bindRow ? `bound=${n.label}:row` : `text=${JSON.stringify(n.label)}`}${n.testId ? `, testId=${n.testId}` : ''})`);
    } else if (n.kind === 'input') {
      lines.push(`${indent}<input>${n.testId ? ` (testId=${n.testId})` : ''}`);
    } else if (n.kind === 'md') {
      lines.push(`${indent}markdown (mds[${n.slot}])`);
    } else if (n.kind === 'head') {
      lines.push(`${indent}head (titles[${n.slot}]${n.bindRow ? ':row' : ''})`);
    } else if (n.kind === 'if') {
      lines.push(`${indent}if bools[${n.slot}]${n.forKey ? ' (only outer row ' + JSON.stringify(n.forKey) + ')' : ''}`, ...formatNodes(n.a0, indent + '  '));
      if (n.a1 !== null) lines.push(`${indent}else`, ...(n.a1.length ? formatNodes(n.a1, indent + '  ') : [`${indent}  (empty)`]));
      else lines.push(`${indent}(no else)`);
    } else if (n.kind === 'match') {
      lines.push(`${indent}match opts[${n.slot}]`, `${indent}  some(v):`, ...formatNodes(n.a0, indent + '    '));
      if (n.a1 !== null) lines.push(`${indent}  none:`, ...(n.a1.length ? formatNodes(n.a1, indent + '    ') : [`${indent}    (empty)`]));
      else lines.push(`${indent}  (no none arm)`);
    } else if (n.kind === 'for' || n.kind === 'virtual') {
      lines.push(`${indent}${n.kind} lists[${n.slot}]${n.slack ? ' (100 px viewport)' : ''}${n.forKey ? ` (only outer row ${JSON.stringify(n.forKey)})` : ''}`);
      lines.push(...formatNodes(n.row, indent + '  '));
    }
  }
  return lines;
}

function usedSlots(nodes) {
  const used = { bools: new Set(), opts: new Set(), lists: new Set(), texts: new Set(), mds: new Set(), titles: new Set() };
  const walk = list => {
    for (const n of list) {
      if (n.kind === 'elem') {
        if (n.boundText !== null) used.texts.add(n.boundText);
        if (n.markdown !== null) used.mds.add(n.markdown);
        walk(n.children);
      }
      else if (n.kind === 'md') used.mds.add(n.slot);
      else if (n.kind === 'head') used.titles.add(n.slot);
      else if (n.kind === 'if') { used.bools.add(n.slot); walk(n.a0); if (n.a1) walk(n.a1); }
      else if (n.kind === 'match') { used.opts.add(n.slot); walk(n.a0); if (n.a1) walk(n.a1); }
      else if (n.kind === 'for' || n.kind === 'virtual') { used.lists.add(n.slot); walk(n.row); }
    }
  };
  walk(nodes);
  return used;
}

function compactState(state, used) {
  const out = {};
  for (const k of ['bools', 'opts', 'lists', 'texts', 'mds', 'titles']) {
    const entries = [...used[k]].sort((a, b) => a - b).map(i => [i, state[k][i]]);
    if (entries.length) out[k] = Object.fromEntries(entries);
  }
  return out;
}

function formatFailure(meta, scenario, failure) {
  const used = usedSlots(scenario.nodes);
  const lines = [
    `Oracle failure [${failure.invariant}] (seed=0x${meta.seed.toString(16)}, case=${meta.index}, class=${meta.className})`,
    `  Reason: ${failure.message}`,
  ];
  if (failure.detail) lines.push(`  Detail: ${failure.detail}`);
  lines.push('  Minimized plan:', ...formatNodes(scenario.nodes, '    '));
  lines.push(`  Server state: ${JSON.stringify(compactState(scenario.server, used))}`);
  lines.push(`  Client state: ${JSON.stringify(compactState(scenario.client, used))}`);
  if (scenario.commits.length) lines.push('  Commits: ' + JSON.stringify(scenario.commits));
  const flags = [];
  if (scenario.deferRows) flags.push('deferRows=' + scenario.deferRows);
  if (scenario.impliedBody) flags.push('impliedBody=true');
  if (scenario.virtual) flags.push('virtual=true');
  if (scenario.usePaint) flags.push('usePaint=true');
  if (scenario.draftTarget) flags.push('draftTarget=true');
  if (scenario.earlyAct) flags.push(`earlyAct=${JSON.stringify(scenario.earlyAct)}`);
  if (flags.length) lines.push(`  Flags: ${flags.join(', ')}`);
  return lines.join('\n');
}


function nodeLists(nodes) {
  // Each entry carries `{ list, min }` so shrinking never leaves a degenerate
  // zero-node root, `for` row, or `if`/`match` primary arm.
  const out = [{ list: nodes, min: 1 }];
  const walk = list => {
    for (const n of list) {
      if (n.kind === 'elem') { out.push({ list: n.children, min: 0 }); walk(n.children); }
      else if (n.kind === 'if' || n.kind === 'match') {
        out.push({ list: n.a0, min: 1 }); walk(n.a0);
        if (n.a1) { out.push({ list: n.a1, min: 0 }); walk(n.a1); }
      } else if (n.kind === 'for' || n.kind === 'virtual') { out.push({ list: n.row, min: 1 }); walk(n.row); }
    }
  };
  walk(nodes);
  return out;
}

const MAX_SHRINK_EVALS = 80;

async function minimizeScenario(runCase, scenario, initialFailure, className) {
  let best = structuredClone(scenario), bestFailure = initialFailure, evals = 0;
  const targetInvariant = initialFailure.invariant;

  const tryCandidate = async candidate => {
    if (evals >= MAX_SHRINK_EVALS) return false;
    const used = usedSlots(candidate.nodes);
    // Keep the defining transition when a simpler defect would produce the same invariant.
    if (['P4', 'P4b', 'P13', 'virtual-window-shells'].includes(className) && used.lists.size < 2) return false;
    if (className === 'P9' && !candidate.nodes.some(function hasTwoArms(node) {
      return (node.a0?.length && node.a1?.length) || node.children?.some(hasTwoArms);
    })) return false;
    if (className === 'O4-rebuild-region' && (!candidate.draftTarget ||
      !nodeLists(candidate.nodes).some(({ list }) => list.some(node => node.kind === 'input')))) return false;
    if (className === 'markdown-children' && !candidate.nodes[0]?.children?.length) return false;
    if (className === 'virtual-window-shells' && candidate.server.lists[0].length <= 2) return false;
    candidate.commits = candidate.commits.map(ops => ops.filter(op => used[stateField[op.kind]].has(op.slot)));
    evals++;
    const res = await runCase(candidate);
    if (!res.ok && res.invariant === targetInvariant && res.check === initialFailure.check) { best = candidate; bestFailure = res; return true; }
    return false;
  };

  if (best.commits.length) {
    const zero = structuredClone(best);
    zero.commits = [];
    if (!(await tryCandidate(zero))) {
      for (let len = 1; len < best.commits.length; len++) {
        const cut = structuredClone(best);
        cut.commits = cut.commits.slice(0, len);
        if (await tryCandidate(cut)) break;
      }
    }
  }

  for (const [key, off] of [['usePaint', false], ['deferRows', false], ['draftTarget', false], ['earlyAct', null]]) {
    if (best[key]) {
      const cand = structuredClone(best);
      cand[key] = off;
      await tryCandidate(cand);
    }
  }

  for (let round = 0; round < 4 && evals < MAX_SHRINK_EVALS; round++) {
    let progressed = false;

    const listsCount = nodeLists(best.nodes).length;
    for (let li = 0; li < listsCount && evals < MAX_SHRINK_EVALS; li++) {
      let idx = 0;
      while (evals < MAX_SHRINK_EVALS) {
        const curLists = nodeLists(best.nodes);
        if (li >= curLists.length || idx >= curLists[li].list.length) break;
        if (curLists[li].list.length <= curLists[li].min) break;
        const cand = structuredClone(best);
        nodeLists(cand.nodes)[li].list.splice(idx, 1);
        if (await tryCandidate(cand)) progressed = true;
        else idx++;
      }
    }

    for (let li = 0; evals < MAX_SHRINK_EVALS; li++) {
      if (li >= nodeLists(best.nodes).length) break;
      let idx = 0;
      while (evals < MAX_SHRINK_EVALS) {
        const listsNow = nodeLists(best.nodes);
        if (li >= listsNow.length || idx >= listsNow[li].list.length) break;
        const n = listsNow[li].list[idx];
        if (n.kind === 'elem' && n.text == null && n.children.length > 0 && !n.paintBox && !n.attrs && !n.surface && n.markdown === null && n.boundText === null) {
          const cand = structuredClone(best);
          const target = nodeLists(cand.nodes)[li].list;
          target.splice(idx, 1, ...target[idx].children);
          if (await tryCandidate(cand)) { progressed = true; continue; }
        }
        idx++;
      }
    }

    const used = usedSlots(best.nodes);
    for (const slot of used.lists) {
      if (evals >= MAX_SHRINK_EVALS) break;
      // Try dropping a key shared by server and client (keeps reorders minimal, e.g. [A,B,C]->[A,B]).
      for (const k of [...best.server.lists[slot]]) {
        if (evals >= MAX_SHRINK_EVALS) break;
        const si = best.server.lists[slot].indexOf(k), ci = best.client.lists[slot].indexOf(k);
        if (si >= 0 && ci >= 0 && best.server.lists[slot].length > 1 && best.client.lists[slot].length > 1) {
          const cand = structuredClone(best);
          cand.server.lists[slot].splice(si, 1);
          cand.client.lists[slot].splice(ci, 1);
          if (await tryCandidate(cand)) { progressed = true; break; }
        }
      }
      for (const side of ['server', 'client']) {
        if (evals >= MAX_SHRINK_EVALS) break;
        if (side === 'server' && best.server.lists[slot].length > 1) {
          const cand = structuredClone(best);
          cand.server.lists[slot].pop();
          if (await tryCandidate(cand)) progressed = true;
        } else if (side === 'client' && best.client.lists[slot].length > 1) {
          const cand = structuredClone(best);
          cand.client.lists[slot].pop();
          if (await tryCandidate(cand)) progressed = true;
        }
      }
    }

    if (!progressed) break;
  }

  return { minimized: best, failure: bestFailure, evals };
}


function realmHtml(mode) {
  const cpImport = mode === 'adopt' ? "import '/host/web-js/page-checkpoint.js';\n" : '';
  const serveImports = mode === 'serve'
    ? "import { headTags } from '/host/web-js/head-tags.js';\nimport { pageSaid } from '/host/web-js/navigation.js';\n" : '';
  const serveExport = mode === 'serve' ? ', headTags, pageSaid' : '';
  // A served page carries sharing tags even when its plan has no active head.
  const defaultHead = [
    '<title>Oracle</title>',
    '<meta property="og:type" content="website" data-exact-head>',
    '<meta property="og:site_name" content="Oracle" data-exact-head>',
    '<meta property="og:title" content="Oracle" data-exact-head>',
    '<meta name="twitter:card" content="summary" data-exact-head>',
    '<meta name="twitter:title" content="Oracle" data-exact-head>',
  ].join('');
  const head = mode === 'adopt' ? '<!--oracle-head-->' : defaultHead;
  return `<!doctype html><html><head>${head}</head><body><div id="exact-root"><!--oracle-root--></div><script type="module">
${cpImport}${serveImports}import * as rt from '/host/web-js/rt.js';
import { paintUse } from '/host/web-js/paint.js';
import '/host/web-js/list-items.js';
import { vl } from '/host/web-js/list.js';
window.__oracle = { rt, paintUse, vl${serveExport} };
</script></body></html>`;
}

async function openOracleSession(engine) {
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const url = new URL(request.url);
      const path = url.pathname;
      if (path === '/favicon.ico') return new Response(null, { status: 204 });
      if (path === '/') return new Response('<!doctype html><html><body></body></html>', { headers: { 'content-type': 'text/html' } });
      if (path.endsWith('/names.js')) {
        return new Response('export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};', {
          headers: { 'content-type': 'text/javascript', 'cache-control': 'public, max-age=3600' },
        });
      }
      const local = path.startsWith('/host/') ? resolve(ROOT, '.' + path) : resolve(ROOT, 'host', path.slice(1));
      const file = existsSync(local) ? local : resolve(ROOT, 'host/web-js', path.split('/').pop());
      const actual = existsSync(file) ? file : resolve(ROOT, 'host/web', path.split('/').pop());
      return new Response(hostFixtureFile(actual), {
        headers: { 'content-type': path.endsWith('.css') ? 'text/css' : 'text/javascript', 'cache-control': 'public, max-age=3600' },
      });
    },
  });
  let browser;
  try {
    browser = await suiteBrowser(engine);
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.bringToFront();
    const realmDocuments = Object.fromEntries(['serve', 'fresh', 'adopt'].map(mode => [mode, realmHtml(mode)]));
    await page.evaluate(installBrowserRunner, { mdBuiltData: MD_BUILT_DATA, realmDocuments, stateField });
    const runCase = (scenario, options) => page.evaluate(([s, o]) => globalThis.__runOracleCase(s, o), [scenario, options]);
    return { server, browser, runCase };
  } catch (error) {
    await browser?.close();
    server.stop(true);
    throw error;
  }
}

async function runClass(engine, className, count, seedOffset) {
  const { runCase, browser, server } = await openOracleSession(engine);
  const seed = (DEFAULT_SEED + seedOffset) >>> 0, rng = makeRng(seed);
  const scenarios = Array.from({ length: count }, (_, idx) => generateScenario(rng, className, idx));
  const failures = new Map();
  try {
    for (const [index, scenario] of scenarios.entries()) {
      const check = async candidate => {
        try {
          return await runCase(candidate, {
            statesEqual: statesEqual(candidate.server, candidate.client),
            className,
            localFallback: className === 'O4-rebuild-region' || !Object.hasOwn(SKIPPED_CLASSES, 'O4-rebuild-region'),
          });
        } catch (error) {
          return { ok: false, invariant: 'runtime', check: error.message, message: error.message };
        }
      };
      const result = await check(scenario);
      const signature = `${result.invariant}/${result.check ?? ''}`;
      if (!result.ok && !failures.has(signature)) {
        const { minimized, failure } = await minimizeScenario(check, scenario, result, className);
        failures.set(signature, formatFailure({ seed, index, className }, minimized, failure));
      }
    }
  } finally {
    await browser.close();
    server.stop(true);
  }
  if (failures.size) throw new Error([...failures.values()].join('\n\n'));
}

const engines = ['chromium', 'firefox', 'webkit'];
const engineTest = await engineTests(engines);

function classTest(name, count, seedOffset) {
  if (isSkipped(name)) {
    const { landing, description } = SKIPPED_CLASSES[name];
    test.skip(`[${name}, enabled by ${landing}] ${description}`, () => {});
    return;
  }
  for (const engine of engines) {
    engineTest[engine](`${engine} [${name}] adoption oracle (${count} seeded cases)`,
      () => runClass(engine, name, count, seedOffset), 60_000);
  }
}

// Enabled on origin/main today.
classTest('equal', CASE_COUNTS.equal, 1);
classTest('list-shrunk', CASE_COUNTS['list-shrunk'], 2);
classTest('list-grown', CASE_COUNTS['list-grown'], 3);
classTest('list-emptied', CASE_COUNTS['list-emptied'], 101);
classTest('mixed', CASE_COUNTS.mixed, 4);
classTest('parser-and-host-nodes', CASE_COUNTS['parser-and-host-nodes'], 5);
classTest('same-arm', CASE_COUNTS['same-arm'], 6);
classTest('waiting-row-replay', CASE_COUNTS['waiting-row-replay'], 7);
classTest('archive-becomes-delete', CASE_COUNTS['archive-becomes-delete'], 115);
classTest('virtual-row-update', CASE_COUNTS['virtual-row-update'], 8);
classTest('P4', CASE_COUNTS.probe, 102);
classTest('P4b', CASE_COUNTS.probe, 103);
classTest('P5', CASE_COUNTS.probe, 104);
classTest('P9', CASE_COUNTS.probe, 105);
classTest('P10c', CASE_COUNTS.probe, 106);
classTest('P11', CASE_COUNTS.probe, 107);
classTest('P13', CASE_COUNTS.probe, 108);
classTest('P6', CASE_COUNTS.probe, 109);

// Known origin/main defect classes (skipped until their enabling landing removes them from SKIPPED_CLASSES).
classTest('O4-rebuild-region', CASE_COUNTS.skipped, 110);
classTest('waiting-row-head', CASE_COUNTS.skipped, 111);
classTest('markdown-children', CASE_COUNTS.skipped, 112);
classTest('bound-text-anchors', CASE_COUNTS.skipped, 113);
classTest('stale-virtual-window', CASE_COUNTS.skipped, 114);
classTest('virtual-window-shells', CASE_COUNTS.skipped, 116);

// Contract property oracle hook: verify `always` and `expect` invariants agree across adopted and fresh renders.
for (const engine of ['chromium', 'webkit']) {
  engineTest[engine](`${engine} [contract-properties] adopted vs fresh property bridge`, async () => {
    const res = await runBrowserDifftest({
      engine,
      propertySource: 'always "oracle bounds"\n  count >= 0\n  count is whole\n  itemCount >= 2\nexpect slots.count == 2\n',
    });
    if (!res.passed) {
      throw new Error(`contract-properties failed on ${engine}: ${JSON.stringify({ parityDiffs: res.parityDiffs, adopted: res.adoptedReport.failures, fresh: res.freshReport.failures })}`);
    }
  }, 60_000);
}
