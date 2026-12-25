import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { Readable } from 'node:stream';
import { cdpBrowser, chromium } from '../../tools/browser/launch.mjs';
import { routeScripts } from './support/route-scripts.mjs';
import { fixtureReady } from './support/browser.mjs';

const sizes = [0, 8, 64, 512];
const workSizes = [8, 64, 512];
const control = process.env.EXACT_TOKEN_EDIT_CONTROL === '1';
if (process.env.EXACT_TOKEN_EDIT_LARGE) workSizes.push(5000);
let browser, server, temp, fixture, transform;
let coldRequests = 0;
beforeAll(async () => {
  temp = process.env.EXACT_TOKEN_EDIT_SITE ?? mkdtempSync(resolve(tmpdir(), 'exact-token-edits-'));
  if (!process.env.EXACT_TOKEN_EDIT_SITE) {
    const child = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'token_edits'], {
      env: { ...process.env, CARGO_INCREMENTAL: '0', EXACT_TOKEN_EDIT_PUBLICATIONS: temp },
      stdout: 'inherit',
      stderr: 'inherit',
    });
    expect(await child.exited).toBe(0);
  }
  server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path.startsWith('/regions/')) return routeScripts().region(dirname(fixture), path);
      if (path === '/cold-start-rows') {
        coldRequests++;
        return Response.json([37]);
      }
      return new Response(transform ? transform(readFileSync(fixture, 'utf8')) : Bun.file(fixture), {
        headers: { 'content-type': 'text/html' },
      });
    },
  });
  browser = await cdpBrowser({needs: ['bfcache']});
}, workSizes.at(-1) === 5000 ? 900000 : 180000);

afterAll(async () => {
  await browser?.close();
  server?.stop(true);
  if (temp && !process.env.EXACT_TOKEN_EDIT_SITE) rmSync(temp, { recursive: true, force: true });
});

async function page(size, publication, check, cold = false, { inject, mutate, inspector = true } = {}) {
  const { targetId, sessionId } = await browser.page();
  const send = (method, params) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const answer = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (answer.exceptionDetails) throw Error(JSON.stringify(answer.exceptionDetails));
    return answer.result.value;
  };
  fixture = resolve(temp, String(size), publication, 'index.html');
  transform = mutate;
  const url = server.url.href;
  try {
    if (cold) await send('Emulation.setScriptExecutionDisabled', { value: true });
    if (inject) {
      await send('Page.enable', {});
      await send('Page.addScriptToEvaluateOnNewDocument', { source: inject });
    }
    const navigation = await send('Page.navigate', { url });
    expect(navigation.errorText).toBeUndefined();
    await fixtureReady({ evaluate }, 'edit fixture',
      `location.href===${JSON.stringify(url)}&&document.readyState==='complete'&&!!document.querySelector('[data-testid]')`);
    if (!cold && publication.startsWith('development')) {
      expect(await evaluate('!!document.body.sessionHost'), 'development session surface').toBe(inspector);
    }
    return await check(evaluate, send);
  } finally {
    transform = undefined;
    await browser.cdp.send('Target.closeTarget', { targetId });
  }
}

const observation = `(() => {
  const node = id => document.querySelector('[data-testid=' + id + ']');
  return {
    opacity: getComputedStyle(node('starter-primary')).opacity,
    count: node('starter-count').textContent,
    retained: document.querySelectorAll('[data-testid^=retained-]').length,
  };
})()`;
const tableFor = size => JSON.parse(readFileSync(resolve(temp, String(size), 'edit.json')));

// Classify against nodes captured before the edit, so the observer adds no attribute reads.
function countEdit(apply) {
  const retained = new Set(document.querySelectorAll('[data-testid^=retained-]'));
  const seen = new Set(), original = Element.prototype.getAttribute, query = Element.prototype.querySelectorAll;
  const dataset = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'dataset');
  const observer = new MutationObserver(() => {});
  observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ['style'] });
  const takeRecords = MutationObserver.prototype.takeRecords;
  let reads = 0, attributeReads = 0, drains = 0, queries = 0, matches = 0;
  Element.prototype.querySelectorAll = function(selector) {
    const nodes = query.call(this, selector);
    if (selector.startsWith('[data-site')) {
      queries++;
      matches += nodes.length;
    }
    return nodes;
  };
  MutationObserver.prototype.takeRecords = function () {
    if (this !== observer) drains++;
    return takeRecords.call(this);
  };
  Element.prototype.getAttribute = function (name) {
    attributeReads++;
    if (retained.has(this)) {
      seen.add(this);
      reads++;
    }
    return original.call(this, name);
  };
  Object.defineProperty(HTMLElement.prototype, 'dataset', {
    ...dataset,
    get() {
      if (retained.has(this)) seen.add(this);
      return dataset.get.call(this);
    },
  });
  const start = performance.now();
  let records;
  try {
    apply();
  } finally {
    records = observer.takeRecords();
    observer.disconnect();
    MutationObserver.prototype.takeRecords = takeRecords;
    Element.prototype.getAttribute = original;
    Element.prototype.querySelectorAll = query;
    Object.defineProperty(HTMLElement.prototype, 'dataset', dataset);
  }
  const writes = records.map(m => m.target.dataset.testid);
  return { visits: seen.size, reads, attributeReads, drains, queries, matches, writes, ms: performance.now() - start };
}

async function apply(size, mutate) {
  return page(size, 'development', async evaluate => {
    expect(await evaluate(observation)).toEqual({ opacity: '1', count: '0 actions', retained: size });
    const { styles, sites } = tableFor(size);
    const result = await evaluate(`(() => {
      const host = document.body.sessionHost, node = host.node('starter-primary');
      node.click();
      const applied = host.frame().at.applied;
      const work = (${countEdit})(() => {
        host.setTokens(${JSON.stringify(styles)}, ${JSON.stringify(sites)});
      });
      return { ...work,
        revision: host.frame().at.applied - applied, same: node === host.node('starter-primary') };
    })()`);
    expect(result.revision).toBe(1);
    expect(result.writes).toEqual(['starter-primary']);
    expect(result.same).toBe(true);
    expect(await evaluate(observation)).toEqual({ opacity: '0.8', count: '1 action', retained: size });
    await evaluate("document.body.sessionHost.node('starter-primary').click()");
    expect(await evaluate(observation)).toEqual({ opacity: '0.8', count: '2 actions', retained: size });
    return { size, ...result };
  }, false, {mutate});
}

function law(rows) {
  const extra = rows.filter(({visits, reads, attributeReads, drains, queries, matches}) =>
    visits || reads || attributeReads || drains || queries !== 1 || matches !== 1);
  expect(extra, 'edit work on unchanged rows').toEqual([]);
}

test('one changed node-style record visits only its mounted readers', async () => {
  const rows = [];
  for (const size of sizes) rows.push(await apply(size));
  console.info('TOKEN_EDIT_WORK=' + JSON.stringify(rows));
  law(rows);
}, 30000);

test('a changed keyed node-style record reaches its mounted readers', async () => {
  const work = [];
  for (const size of [8, 64, 512]) {
    const fixture = 'keyed-' + size, table = tableFor(fixture);
    await page(fixture, 'development', async evaluate => {
      const outcome = await evaluate(`(() => {
        const host = document.body.sessionHost, first = host.node('draft-0'), second = host.node('draft-1');
        const scroller = host.node('scroll-home');
        const click = id => host.node(id).click(), apply = () => host.setTokens(...${JSON.stringify([table.styles, table.sites])});
        const retained = document.querySelectorAll('[data-testid^=retained-]').length;
        click('remove');
        scroller.scrollTop = 4;
        const scrollBefore = scroller.scrollTop;
        const accepted = (${countEdit})(apply);
        const scrollAfter = scroller.scrollTop;
        const after = [first.isConnected, first.style.opacity, second.style.opacity];
        click('restore');
        return {retained, accepted, after, scrollBefore, scrollAfter,
          remounted: host.node('draft-0').style.opacity, same: second===host.node('draft-1')};
      })()`);
      expect(outcome.retained).toBe(size);
      expect(outcome.accepted.writes).toEqual(['draft-1']);
      expect(outcome.after).toEqual([false, '1', '0.8']);
      expect(outcome.scrollBefore).toBeGreaterThan(0);
      expect(outcome.scrollAfter).toBe(outcome.scrollBefore);
      expect(outcome.remounted).toBe('0.8');
      expect(outcome.same).toBe(true);
      work.push({ size, ...outcome.accepted });
    });
    for (const cold of [true, false]) {
      await page(fixture, 'release-edited', async evaluate => {
        const read = `[...document.querySelectorAll('[data-testid^=draft-]')].map(node=>getComputedStyle(node).opacity)`;
        expect(await evaluate(read)).toEqual(['0.8', '0.8']);
        if (!cold) {
          await evaluate("document.querySelector('[data-testid=remove]').click()");
          expect(await evaluate(read)).toEqual(['0.8']);
          await evaluate("document.querySelector('[data-testid=restore]').click()");
          expect(await evaluate(read)).toEqual(['0.8', '0.8']);
        }
      }, cold);
    }
  }
  console.info('TOKEN_EDIT_KEYED=' + JSON.stringify(work));
  law(work);
}, 30000);

test('a missing inspector script leaves the page interactive after the recovery reload', async () => {
  await page('keyed-512', 'development', async evaluate => {
    await fixtureReady({evaluate}, 'interactive without the inspector',
      "performance.getEntriesByType('navigation')[0].type==='reload'&&!!document.querySelector('[data-testid=remove]')?.onclick");
    expect(await evaluate(`(() => {
      const first = document.querySelector('[data-testid=draft-0]');
      document.querySelector('[data-testid=remove]').click();
      return [first.isConnected, !!document.querySelector('[style*="undefined"]'), self.activationErrors];
    })()`)).toEqual([false, false, []]);
  }, false, {
    inspector: false,
    inject: 'self.activationErrors=[]; addEventListener("error", e=>activationErrors.push(e.message))',
    mutate: html => html.replace(/src="\/regions\/[\w-]{43}\.js"/, 'src="/regions/missing.js"'),
  });
}, 30000);

test('invalid tables and a real document reload leave the edit unapplied', async () => {
  const { styles, sites } = tableFor(0);
  await page(0, 'development', async (evaluate, send) => {
    const attempts = await evaluate(`(() => {
      const host = document.body.sessionHost, node = host.node('starter-primary');
      const trace = () => host.styleTrace('starter-primary', 'opacity');
      const read = () => ({ applied: host.frame().at.applied, opacity: node.style.opacity, trace: trace() });
      const before = read(), styles = ${JSON.stringify(styles)}, sites = ${JSON.stringify(sites)};
      const attempt = table => {
        try { host.setTokens(table, sites); return { result: 'accepted', after: read() }; }
        catch (error) { return { result: error.message, after: read() }; }
      };
      addEventListener('pagehide', event => {
        sessionStorage.setItem('aborted-edit', JSON.stringify({ persisted: event.persisted, ...attempt(styles) }));
      }, { once: true });
      return { before, invalid: attempt({ ...styles, invalid: false }) };
    })()`);
    expect(attempts.invalid.result).toContain('Invalid development style table');
    expect(attempts.invalid.after).toEqual(attempts.before);
    await send('Page.reload');
    await fixtureReady({ evaluate }, 'reloaded page records aborted edit', "!!sessionStorage.getItem('aborted-edit')");
    const aborted = await evaluate("JSON.parse(sessionStorage.getItem('aborted-edit'))");
    expect(aborted.persisted).toBe(false);
    expect(aborted.result).toContain('The page has gone away');
    expect(aborted.after).toEqual(attempts.before);
  });
}, 30000);

test('throwing transactional setTokens leaves no wedged offer and allows a subsequent edit', async () => {
  const { styles, sites } = tableFor(0);
  await page(0, 'development', async evaluate => {
    const result = await evaluate(`(() => {
      const host = document.body.sessionHost, node = host.node('starter-primary');
      const styles = ${JSON.stringify(styles)}, sites = ${JSON.stringify(sites)};
      let restored = [];
      self.exactSessionRestore = receipt => restored.push(receipt);
      let firstError = null;
      try { host.setTokens({ ...styles, invalid: false }, sites, 1); }
      catch (error) { firstError = error.message; }
      const finished = host.finishEdit(1, false);
      const beforePageshow = restored.slice();
      dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
      const afterPageshow = restored.slice();
      host.setTokens(styles, sites, 2);
      const settled = host.finishEdit(2, true);
      return { firstError, finished, beforePageshow, afterPageshow, settled, opacity: node.style.opacity };
    })()`);
    expect(result.firstError).toContain('Invalid development style table');
    expect(result.finished).toBe('ignored');
    expect(result.beforePageshow).toEqual([]);
    expect(result.afterPageshow).toEqual([]);
    expect(result.settled).toBe('settled');
    expect(result.opacity).toBe('0.8');
  });
}, 30000);

test('an added retained-row walk fails the edit cost law', async () => {
  const loop='for(const node of r.querySelectorAll(selector)){';
  const row = await apply(64,html=>once(html,loop,
    'for(const row of r.querySelectorAll("[data-testid^=retained-]"))row.getAttribute("style");'+loop));
  expect(row.visits).toBe(64);
  expect(() => law([row])).toThrow('edit work on unchanged rows');
}, 30000);

test('edited development and release pages present the rebuilt value before and after activation', async () => {
  for (const size of sizes) {
    for (const publication of ['development-edited', 'release-edited']) {
      for (const cold of [true, false]) {
        await page(size, publication, async evaluate => {
          expect(await evaluate(observation)).toEqual({ opacity: '0.8', count: '0 actions', retained: size });
          if (!cold) {
            await evaluate("document.querySelector('[data-testid=starter-primary]').click()");
            expect(await evaluate(observation)).toEqual({ opacity: '0.8', count: '1 action', retained: size });
          }
        }, cold);
      }
    }
  }
}, 30000);

test('authored table markers survive a kept padding edit and a rebuilt publication', async () => {
  const table = tableFor('marker');
  const read = `(() => {
    const node = id => document.querySelector('[data-testid=' + id + ']');
    return [getComputedStyle(node('main')).paddingTop, node('increment').textContent, node('count').textContent];
  })()`;
  const marker = 'hostSites=authored let hostStyles=authored';
  await page('marker', 'development', async evaluate => {
    expect(await evaluate(read)).toEqual(['12px', marker, '0']);
    await evaluate(`document.body.sessionHost.setTokens(...${JSON.stringify([table.styles, table.sites])})`);
    await evaluate("document.querySelector('[data-testid=increment]').click()");
    expect(await evaluate(read)).toEqual(['16px', marker, '1']);
  });
  for (const cold of [true, false]) {
    await page('marker', 'release-edited', async evaluate => {
      expect(await evaluate(read)).toEqual(['16px', marker, '0']);
      if (!cold) {
        await evaluate("document.querySelector('[data-testid=increment]').click()");
        expect(await evaluate(read)).toEqual(['16px', marker, '1']);
      }
    }, cold);
  }
}, 30000);

function once(html, anchor, replacement) {
  expect(html.split(anchor).length, 'edit seed anchor occurs once').toBe(2);
  return html.replace(anchor, replacement);
}
function probe(html) {
  return once(html, 'r.sessionHost={',
    'r.tokenProbe={patch:rows=>patch(r,rows), view:()=>view()};r.sessionHost={');
}
const edit = (name, checked = false) => {
  const { styles, sites, edit_css, dial_sites } = tableFor(name);
  const parts = checked ? `,undefined,${JSON.stringify(edit_css)},${JSON.stringify(dial_sites)}` : '';
  return `host.setTokens(${JSON.stringify(styles)},${JSON.stringify(sites)}${parts})`;
};
const host = 'const host=document.body.sessionHost,probe=document.body.tokenProbe;';
const coldSession = 'globalThis.exactSessionCold=true;';
const firstOpacity = `getComputedStyle(document.querySelector('[data-testid=first-site]')).opacity`;

async function coldCounter(mutate) {
  const fixture = 'cold-counter';
  const read = `(() => {
    const button = document.querySelector('[data-testid=increment]');
    return [getComputedStyle(button).opacity, document.querySelector('[data-testid=count]').textContent];
  })()`;
  await page(fixture, 'development', async evaluate => {
    expect(await evaluate(read)).toEqual(['1', '0']);
    expect(await evaluate(`(()=>{${host}${edit(fixture)};return host.open('/');})()`)).toEqual({Ok:'/'});
    await evaluate("document.querySelector('[data-testid=increment]').click()");
    expect(await evaluate(read), 'the cold edit installs the click handler').toEqual(['0.8', '1']);
  }, false, { inject: coldSession, mutate });
  for (const cold of [true, false]) {
    await page(fixture, 'release-edited', async evaluate => {
      expect(await evaluate(read)).toEqual(['0.8', '0']);
      if (!cold) {
        await evaluate("document.querySelector('[data-testid=increment]').click()");
        expect(await evaluate(read)).toEqual(['0.8', '1']);
      }
    }, cold);
  }
}

test('a cold standalone edit installs the handlers before the first open', () => coldCounter());

async function coldResource(coldEdit, mutateHost = html => html) {
  const fixture = 'cold-resource';
  const count = coldRequests;
  const label = "document.querySelector('[data-testid=loaded]')";
  const publication = coldEdit ? 'development' : 'release-edited';
  await page(fixture, publication, async evaluate => {
    if(coldEdit){
      const first = await evaluate(`(()=>{${host}
        const before=host.frame().at.applied;
        ${edit(fixture)};
        const pending=host.frame().requests.length;
        const opened=host.open('/');
        return {before,pending,opened};
      })()`);
      expect(first,'cold edit releases the first turn request').toEqual({before:0,pending:1,opened:{Ok:'/'}});
    }
    await fixtureReady({evaluate},'cold resource delivered',`${label}.textContent==='37'`);
    expect(await evaluate(`getComputedStyle(${label}).opacity`)).toBe('0.8');
    expect(coldRequests-count).toBe(1);
  },false,{
    inject:coldEdit?coldSession:undefined,
    mutate:html=>mutateHost(once(html,'https://cold.example/rows',new URL('cold-start-rows',server.url).href)),
  });
}

test('an edit before open releases the first turn’s request exactly once',async()=>{
  await coldResource(true);
  await coldResource(false);
  const firstTurn='const opened=hostOpen(hostURL());if(opened.Err)throw Error(opened.Err.fix);';
  await expect(coldResource(true,html=>once(html,firstTurn,'prepared=view();commitView();')))
    .rejects.toThrow('cold edit releases the first turn request');
});

function differingServer(html, extra) {
  const pair = /(<div data-k="n3" data-testid="first-site"[^>]*>First<\/div>)(<div data-k="n4" data-testid="second-site"[^>]*>Second<\/div>)/g;
  expect([...html.matchAll(pair)]).toHaveLength(1);
  return html.replace(pair, (_, first, second) =>
    extra ? first + '<div data-testid="extra">Extra</div>' + second : second + first);
}

const siteRows = `[...document.querySelectorAll('[data-testid="first-site"],[data-testid="second-site"],[data-testid="extra"]')]
  .map(n=>[n.dataset.testid,n.textContent,getComputedStyle(n).opacity])`;
const editedSites = [['first-site', 'First', '0.8'], ['second-site', 'Second', '0.6']];

test('ordinary activation reconciles mismatched server children and a kept edit leaves live children in place', async () => {
  const fixture = 'index-8';
  for (const extra of [false, true]) {
    await page(fixture, 'development', async evaluate => {
      expect((await evaluate(siteRows)).map(r=>r[0])).toEqual(extra
        ? ['first-site','extra','second-site'] : ['second-site','first-site']);
      expect(await evaluate("document.body.sessionHost.open('/')")).toEqual({Ok:'/'});
      expect(await evaluate(siteRows)).toEqual([['first-site','First','1'],['second-site','Second','0.5']]);
      const work = await evaluate(`(()=>{${host}
        const mount=host.node('index-main'),first=host.node('first-site'),second=host.node('second-site');
        const foreign=document.createElement('aside');foreign.dataset.testid='extra';
        if(${extra})first.after(foreign);else first.before(second);
        return (${editDom})(()=>{${edit(fixture)}});
      })()`);
      expect(work).toEqual({created:0,childLists:0});
      expect(await evaluate(siteRows)).toEqual(extra
        ? [editedSites[0],['extra','','1'],editedSites[1]] : editedSites.toReversed());
    }, false, { inject: coldSession, mutate: html => differingServer(html, extra) });
  }
  for (const cold of [true, false]) {
    await page(fixture, 'release-edited', async evaluate => {
      expect(await evaluate(siteRows)).toEqual(editedSites);
    }, cold);
  }
});

test('a reader removed or adopted away takes the current style when it returns', async () => {
  const fixture = 'index-8';
  for (const adopt of [false, true]) {
    for (const remove of [false, true]) {
      await page(fixture, 'development', async evaluate => {
        const result = await evaluate(`(()=>{${host}
          const mount=host.node('index-main'), old=host.node('first-site'), site=old.dataset.site;
          const {styles,sites}=${JSON.stringify(tableFor(fixture))};
          host.setTokens({[site]:'color:#111;opacity:1;'},sites);
          styles[site]='color:#111;'+styles[site];
          if(${remove})styles[site]=styles[site].replace(/opacity:[^;]+;/,'');
          if(${adopt})document.implementation.createHTMLDocument().adoptNode(old);
          else old.remove();
          host.setTokens(styles,sites);
          mount.prepend(old);
          styles[site]='color:#222;'+(${remove}?'':'opacity:0.7;');
          host.setTokens(styles,sites);
          return [...mount.querySelectorAll('[data-testid=first-site]')]
            .map(n=>[n.style.opacity,getComputedStyle(n).color]);
        })()`);
        expect(result, 'the returned reader has only the current declarations').toEqual([[remove?'':'0.7','rgb(34, 34, 34)']]);
      });
    }
  }
});

function activatePublication(mount) {
  for (const old of mount.querySelectorAll(':scope > script')) {
    const script = document.createElement('script');
    script.textContent = old.textContent;
    old.replaceWith(script);
  }
}

async function nestedRoundness(offer, mutate) {
  const fixture = 'nested-roundness';
  const nested = readFileSync(resolve(temp,fixture,'development','index.html'),'utf8');
  return page(fixture, 'development', evaluate => evaluate(`(()=>{${host}
      const inner=document.createElement('section'), outer=host.node('increment');
      const source=new DOMParser().parseFromString(${JSON.stringify(nested)},'text/html');
      inner.append(...source.body.children);host.node('main').append(inner);(${activatePublication})(inner);
      const reader=inner.sessionHost.node('increment');
      if(reader.dataset.site!==outer.dataset.site)throw Error('Expected the same style site in both publications');
      const snapshot=node=>({
        attributes:[...node.attributes].map(({name,value})=>[name,value]),
        box:getComputedStyle(node).boxSizing,
        size:[node.getBoundingClientRect().width,node.getBoundingClientRect().height],
      });
      const before=snapshot(reader),prior=snapshot(outer);
      const writes=new MutationObserver(()=>{});
      writes.observe(reader,{attributes:true,attributeFilter:['style','data-exact-layout']});
      const {styles,sites,edit_css:css,dial_sites:dialSites}=${JSON.stringify(tableFor(fixture))};
      host.setTokens(styles,sites,${offer ? 1 : 'undefined'},css,dialSites);
      const offered=snapshot(reader),outerOffer=[outer.dataset.exactLayout,
        outer.style.borderTopLeftRadius,getComputedStyle(outer).boxSizing];
      const offerWrites=writes.takeRecords().map(record=>record.attributeName);
      const decision=${offer}&&host.finishEdit(1,false);
      const restoreWrites=writes.takeRecords().map(record=>record.attributeName);
      writes.disconnect();
      return {before,offered,after:snapshot(reader),outer:outerOffer,prior,
        outerAfter:snapshot(outer),decision,offerWrites,restoreWrites};
    })()`), false, {mutate});
}

const unscopedLayout = html => once(html,
  'if(hostOwnsStyle(node))hostButtonLayout(node,sites[node.dataset.site]?.button_layout??null);',
  'hostButtonLayout(node,sites[node.dataset.site]?.button_layout??null);');

test('a nested publication with the same style sites receives no outer writes', async () => {
  const kept = await nestedRoundness(false);
  expect(kept.outer).toEqual(['b','12px','content-box']);
  expect(kept.after).toEqual(kept.before);
  const seeded = await nestedRoundness(false, unscopedLayout);
  expect(seeded.outer).toEqual(kept.outer);
  expect(seeded.after.attributes).toContainEqual(['data-exact-layout','b']);
  expect(seeded.after).not.toEqual(seeded.before);
});

test('a refused outer edit leaves a nested publication unwritten through offer and restore', async () => {
  const kept = await nestedRoundness(true);
  expect(kept.decision).toBe('settled');
  expect(kept.outer).toEqual(['b','12px','content-box']);
  expect(kept.outerAfter).toEqual(kept.prior);
  expect(kept.offered).toEqual(kept.before);
  expect(kept.after).toEqual(kept.before);
  expect(kept.offerWrites).toEqual([]);
  expect(kept.restoreWrites).toEqual([]);
  const seeded = await nestedRoundness(true, unscopedLayout);
  expect(seeded.offered).not.toEqual(seeded.before);
  expect(seeded.offerWrites).toEqual(['data-exact-layout']);
  expect(seeded.restoreWrites).toEqual(['data-exact-layout']);
});

test('restoring a colour preserves the rebuilt style and inspection order', async () => {
  const fixture = 'ordered-color';
  const read = `(() => {
    const node = document.querySelector('[data-testid=reader]');
    return [node.getAttribute('style'), document.body.sessionHost?.inspect('reader').site.tokens];
  })()`;
  const rebuilt = await page(fixture, 'development-edited', evaluate => evaluate(read));
  expect(rebuilt[1]).toEqual([['text_color', 'ui.tint'], ['width', 'ui.width']]);
  const keep = evaluate => evaluate(`(()=>{${host} ${edit(fixture, true)};
    const node=host.node('reader'),computed=getComputedStyle(node);
    return [${read},[computed.color,computed.width]];
  })()`);
  const [kept, paint] = await page(fixture, 'development', keep);
  expect(kept).toEqual(rebuilt);
  const [seeded] = await page(fixture, 'development', keep, false, {
    mutate: html => once(html,
      'order.splice(index<0?order.length:index,0,[property,omitted.token]);',
      'order.push([property,omitted.token]);'),
  });
  expect(seeded[0]).toBe(rebuilt[0]);
  expect(seeded[1]).toEqual([['width', 'ui.width'], ['text_color', 'ui.tint']]);
  expect(seeded).not.toEqual(rebuilt);
  for (const cold of [true,false]) {
    const release = await page(fixture, 'release-edited', evaluate => evaluate(`(() => {
      const computed=getComputedStyle(document.querySelector('[data-testid=reader]'));
      return [computed.color,computed.width];
    })()`), cold);
    expect(release).toEqual(paint);
  }
});

function editDom(apply) {
  const mount = document.body;
  const observer = new MutationObserver(() => {});
  observer.observe(mount, { childList:true, subtree:true });
  const create = Document.prototype.createElement;
  let created = 0;
  Document.prototype.createElement = function (...args) {
    created++;
    return create.apply(this, args);
  };
  try {
    apply();
    return { created, childLists: observer.takeRecords().length };
  } finally {
    Document.prototype.createElement = create;
    observer.disconnect();
  }
}

function gateMarkup(html) {
  const field=/<div(?=[^>]*data-testid="surface")[^>]*>[\s\S]*?<\/div><\/div>/g;
  const matches=[...html.matchAll(field)];
  expect(matches).toHaveLength(1);
  const match=matches[0][0];
  html=once(html,match,match.replace('<div','<fieldset disabled').replace('</div></div>','</div></fieldset>'));
  html=once(html,'data-testid="opener"','hidden data-testid="opener"');
  return once(html,'data-testid="panel"','inert data-testid="panel"');
}

async function keepsGates(region) {
  const fixture = 'mode-edit';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const surface=host.node('surface'),opener=host.node('opener'),panel=host.node('panel');
      const region=${JSON.stringify(region ?? null)};
      let mount;
      if(region){
        mount=document.createElement('section');
        const source=new DOMParser().parseFromString(region,'text/html');
        mount.append(...source.body.children);surface.parentNode.append(mount);(${activatePublication})(mount);
        mount.querySelector('[data-testid=region-add]').click();
      }else host.node('flip').click();
      const mode=document.body.dataset.exactMode;
      const work=(${editDom})(()=>{${edit(fixture)}});
      return {mode,...work,kept:surface===host.node('surface'),disabled:surface.disabled,
        hidden:opener.hidden,inert:panel.inert,padding:surface.style.paddingTop,
        region:mount?[mount.isConnected,mount.querySelectorAll('[data-testid=region-row]').length]:null};
    })()`);
    expect(result).toEqual({mode:region?'density=compact':'density=roomy',created:0,childLists:0,
      kept:true,disabled:true,hidden:true,inert:true,padding:'16px',region:region?[true,2]:null});
  }, false, {mutate:gateMarkup});
}

test('an edit after a mode turn preserves native gates without touching child lists', async () => {
  await keepsGates();
  for (const cold of [true,false]) {
    await page('mode-edit','release-edited',async evaluate=>{
      expect(await evaluate("getComputedStyle(document.querySelector('[data-testid=surface]')).paddingTop")).toBe('16px');
      if (!cold) {
        await evaluate("document.querySelector('[data-testid=flip]').click()");
        expect(await evaluate('document.body.dataset.exactMode')).toBe('density=roomy');
      }
    },cold);
  }
});

test('an edit beside a cold region turn preserves native gates and the region', async () => {
  const html=readFileSync(resolve(temp,'cold-region','release','index.html'),'utf8');
  expect(html).toContain('regionState');
  expect(html).toContain('prepared=view();patch(r,prepared)');
  await keepsGates(html);
});

async function reentrantReader(seed) {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      host.open('/');
      const first=host.node('first-site'),second=host.node('second-site');
      if(first.localName!=='style-reader')throw Error('Ordinary adoption must retain the custom element: '+first.outerHTML);
      let clone;
      self.onStyle=()=>{if(!clone){clone=second.cloneNode(true);second.replaceWith(clone);}};
      ${edit(fixture)};
      self.onStyle=null;
      const before=[first.isConnected,second.isConnected,second.style.opacity,clone?.isConnected,clone?.style.opacity];
      const {styles,sites}=${JSON.stringify(tableFor(fixture))};
      styles[second.dataset.site]=styles[second.dataset.site].replace('opacity:0.6','opacity:0.7');
      host.setTokens(styles,sites);
      const repeated=[second.style.opacity,clone?.style.opacity];
      host.node('toggle').click();
      return {before,repeated,after:host.node('second-site').style.opacity};
    })()`);
    expect(result,'reentrant edit leaves the detached reader unchanged').toEqual({
      before:[true,false,'0.5',true,'0.5'],repeated:['0.5','0.5'],after:'0.7',
    });
  }, false, {
    inject: coldSession+`customElements.define('style-reader',class extends HTMLElement{
      static observedAttributes=['style'];
      attributeChangedCallback(){self.onStyle?.();}
    });`,
    mutate: html => {
      const matches=[...html.matchAll(/<div data-k="n3" data-testid="first-site"[^>]*>First<\/div>/g)];
      expect(matches).toHaveLength(1);
      const whole=matches[0][0];
      const custom=once(html,whole,whole.replace('<div','<style-reader').replace('</div>','</style-reader>'));
      const guard='node._hostStyleOwner===hostStyleOwner&&r.contains(node)';
      return seed?once(custom,guard,'node._hostStyleOwner===hostStyleOwner'):custom;
    },
  });
}

test('reentrant style callbacks leave a replacement clone for the ordinary patch', async () => {
  await reentrantReader(false);
  if (!control) await expect(reentrantReader(true)).rejects.toThrow('reentrant edit leaves the detached reader unchanged');
});

test('detaching and reattaching the whole mount preserves every reader', async () => {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(async()=>{${host}
      const mount=document.body, reader=host.node('first-site'), root=mount.parentNode;
      host.node('toggle').click();host.node('toggle').click();
      mount.remove();await new Promise(queueMicrotask);root.append(mount);
      ${edit(fixture)};
      return [reader===host.node('first-site'),reader.style.opacity,
        host.node('second-site').style.opacity,host.node('index-row-0').style.paddingTop];
    })()`);
    expect(result).toEqual([true,'0.8','0.6','4px']);
  });
});

async function returningReaders(size, mutate) {
  const fixture = 'index-'+size;
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(async()=>{${host}
      const mount=host.node('index-main'),first=host.node('first-site'),subtree=host.node('subtree');
      const row=host.node('index-row-0'),group=document.createElement('aside');
      first.remove();group.append(subtree);
      const work=(${editDom})(()=>{${edit(fixture)}});
      const detached=[first.style.opacity,row.style.paddingTop];
      await new Promise(resolve=>setTimeout(resolve,0));
      const query=Element.prototype.querySelectorAll;
      let queries=0,visits=0;
      Element.prototype.querySelectorAll=function(selector){
        const result=query.call(this,selector);
        queries++;visits+=result.length;
        return result;
      };
      const start=performance.now();
      try{
        mount.append(first,group);
        await new Promise(queueMicrotask);
      }finally{Element.prototype.querySelectorAll=query;}
      return {work,detached,returned:[first.style.opacity,row.style.paddingTop],
        first:mount.querySelectorAll('[data-testid=first-site]').length,
        rows:mount.querySelectorAll('[data-testid^=index-row-]').length,
        queries,visits,ms:performance.now()-start};
    })()`);
    const {ms,...counts}=result;
    expect(counts,'returned readers query only added roots with descendants').toEqual({
      work:{created:0,childLists:0},detached:['1','2px'],returned:['0.8','4px'],
      first:1,rows:size,queries:1,visits:size+1,
    });
    console.info('RETURNED_EDIT_WORK='+JSON.stringify({size,queries:result.queries,visits:result.visits,ms}));
  }, false, {mutate});
}

test('a stale reader and descendants rebind when returned in a later task', async () => {
  for (const size of sizes.slice(1)) await returningReaders(size);
  const query="if(node.firstElementChild)for(const child of node.querySelectorAll('[data-site]'))hostReturnStyle(child);";
  await expect(returningReaders(64,html=>once(html,query,"node.querySelectorAll('[data-site]');"+query)))
    .rejects.toThrow('returned readers query only added roots with descendants');
});

async function insertingLeaves(size, mutate) {
  const fixture='return-leaves', fill=size===1000?'fill-small':'fill-large';
  const work=await page(fixture,'development',evaluate=>evaluate(`(async()=>{${host}
    const mount=host.node('return-mount'),held=host.node('held');
    const group=document.createElement('aside');
    held.replaceWith(held.cloneNode(true));group.append(held);
    ${edit(fixture)};
    const query=Element.prototype.querySelectorAll;
    let queries=0,matches=0;
    Element.prototype.querySelectorAll=function(selector){
      const found=query.call(this,selector);
      if(selector==='[data-site]'){queries++;matches+=found.length;}
      return found;
    };
    try{
      const start=performance.now();
      host.node('${fill}').click();await new Promise(queueMicrotask);
      const leaves={queries,matches,ms:performance.now()-start};
      const nodes=query.call(mount,'[data-testid=fresh-leaf]');
      const styled=[...nodes].filter(node=>node.style.opacity==='0.8').length;
      queries=matches=0;
      const heldBefore=held.style.opacity;
      mount.append(group);await new Promise(queueMicrotask);
      return {leaves,count:nodes.length,styled,heldBefore,heldAfter:held.style.opacity,queries,matches};
    }finally{Element.prototype.querySelectorAll=query;}
  })()`),false,{mutate});
  console.info('RETURN_INSERT_WORK='+JSON.stringify({size,...work.leaves}));
  expect(work.count).toBe(size);
  expect(work.styled).toBe(size);
  expect([work.heldBefore,work.heldAfter]).toEqual(['1','0.8']);
  expect([work.queries,work.matches]).toEqual([1,1]);
  expect(work.leaves.queries,'fresh leaves require zero descendant queries').toBe(0);
}

test.each([1000,10000])('publishing %i sibling leaves makes no descendant queries',async size=>{
  await insertingLeaves(size);
  if(size!==10000)return;
  await page('return-leaves','release-edited',async evaluate=>{
    const styled=await evaluate(`(()=>{
      document.querySelector('[data-testid=fill-large]').click();
      return [...document.querySelectorAll('[data-testid=fresh-leaf]')].filter(node=>node.style.opacity==='0.8').length;
    })()`);
    expect(styled).toBe(10000);
  });
},30000);

const countStyleDisconnects=`
  self.returnObservers=new Set();self.returnDisconnects=0;
  const observe=MutationObserver.prototype.observe,disconnect=MutationObserver.prototype.disconnect;
  MutationObserver.prototype.observe=function(target,options){
    if(target===document.body&&options.subtree&&options.childList&&!options.attributes)returnObservers.add(this);
    return observe.call(this,target,options);
  };
  MutationObserver.prototype.disconnect=function(){
    if(returnObservers.has(this))returnDisconnects++;
    return disconnect.call(this);
  };
`;

async function retiredObserver(platform, mutate) {
  const fixture=platform?'viewport-8':'marker';
  await page(fixture,'development',async(evaluate,send)=>{
    expect(await evaluate(`(()=>{${host}${edit(fixture)};return returnObservers.size;})()`)).toBe(1);
    if(platform){
      await evaluate("document.body.dispatchEvent(new Event('exact-retire'))");
      expect(await evaluate('returnDisconnects'),'retired mount disconnects the return observer').toBe(1);
    }else{
      await evaluate(`addEventListener('pagehide',event=>{
        if(!event.persisted)sessionStorage.setItem('disconnected',String(returnDisconnects));
      })`);
      await send('Page.reload');
      await fixtureReady({evaluate},'retiring page records disconnect',"sessionStorage.getItem('disconnected')!==null");
      expect(await evaluate("sessionStorage.getItem('disconnected')"),'departing document disconnects the return observer').toBe('1');
    }
  },false,{inject:countStyleDisconnects,mutate});
}

test('the return cost law refuses per-leaf descendant queries',async()=>{
  await expect(insertingLeaves(1000,html=>once(html,
    "if(node.firstElementChild)for(const child of node.querySelectorAll('[data-site]'))",
    "for(const child of node.querySelectorAll('[data-site]'))")))
    .rejects.toThrow('fresh leaves require zero descendant queries');
});
test('the return observer disconnects when the platform mount retires',async()=>{
  await retiredObserver(true);
  await expect(retiredObserver(true,html=>once(html,'platformFrame=null;hostRetireStyles?.();','platformFrame=null;')))
    .rejects.toThrow('retired mount disconnects the return observer');
});
test('the return observer disconnects when a document leaves permanently',async()=>{
  await retiredObserver(false);
  await expect(retiredObserver(false,html=>once(html,"addEventListener('pagehide',hide);","")))
    .rejects.toThrow('departing document disconnects the return observer');
});

test('a viewport edit preserves keyless nodes and row identity', async () => {
  for (const size of sizes.slice(1)) {
    const fixture = 'viewport-'+size;
    await page(fixture,'development',async evaluate=>{
      const result = await evaluate(`(()=>{${host}
        const mount=host.node('viewport-main'), row=host.node('viewport-row');
        const foreign=document.createElement('i');
        mount.append(foreign);
        row.removeAttribute('data-k');
        const work=(${measurePageEdit})(()=>(${editDom})(()=>{${edit(fixture)}}),${control});
        return {work,same:row===host.node('viewport-row'),key:row.getAttribute('data-k'),kept:foreign.parentNode===mount,
          rows:[...mount.querySelectorAll('[data-testid=viewport-row]')].map(n=>n.style.opacity)};
      })()`);
      expect(result).toMatchObject({work:{created:0,childLists:0,queries:1,visits:size,writes:size},
        same:true,key:null,kept:true,rows:Array(size).fill('0.8')});
    });
    for (const cold of [true,false]) {
      await page(fixture,'release-edited',async evaluate=>{
        expect(await evaluate(`[...document.querySelectorAll('[data-testid=viewport-row]')].map(n=>getComputedStyle(n).opacity)`))
          .toEqual(Array(size).fill('0.8'));
      },cold);
    }
  }
}, 30000);

test('a collected conditional reader leaves the next edit usable', async () => {
  const fixture = 'index-8';
  await page(fixture,'development',async (evaluate,send)=>{
    await evaluate(`(async()=>{${host}
      self.removed=[...document.querySelectorAll('[data-testid^=index-row-]')].map(node=>new WeakRef(node));
      host.node('toggle').click();
      await new Promise(resolve=>setTimeout(resolve,0));
    })()`);
    expect(await evaluate("document.querySelectorAll('[data-testid^=index-row-]').length")).toBe(0);
    let collected=0;
    for (let i=0; i<8 && !collected; i++) {
      await evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
      await send('HeapProfiler.collectGarbage');
      collected=await evaluate('removed.filter(ref=>ref.deref()===undefined).length');
    }
    expect(collected).toBeGreaterThan(0);
    await evaluate(`(()=>{${host}${edit(fixture)}})()`);
    expect(await evaluate(firstOpacity)).toBe('0.8');
  });
});

async function inspectBeforeOpen(mutate) {
  await page('cold-counter','development',async evaluate=>{
    expect(await evaluate(`document.body.sessionHost.inspect('increment').site`)).toBeObject();
    expect(await evaluate('document.body.sessionHost.frame().at.applied')).toBe(0);
  }, false, {inject:coldSession,mutate});
}

test('cold adoption exposes the mounted site before the first open', async () => {
  await inspectBeforeOpen();
  await expect(inspectBeforeOpen(html=>once(html,
    "if(row.attrs['data-site']!==undefined)node.dataset.site=row.attrs['data-site'];","")))
    .rejects.toThrow('No rendered development site for increment');
});

function inspectionRows(mutate = html => html) {
  return page('cold-counter','development',async evaluate=>{
    const retained=await evaluate(`(()=>{${host}
      host.node('increment').click();
      return document.body.keepsInspectionRows();
    })()`);
    expect(retained,'an ordinary commit keeps no inspection row snapshot').toBe(false);
  },false,{mutate:html=>mutate(once(html,'r.sessionHost={',
    "r.keepsInspectionRows=()=>typeof hostRows!=='undefined';r.sessionHost={"))});
}

test('inspection keeps no row snapshot after a turn',async()=>{
  await inspectionRows();
  await expect(inspectionRows(html=>once(once(html,'const hostCommit=','let hostRows;const hostCommit='),
    'hostStamp=stamp;hostAdvance();','hostStamp=stamp;hostRows=prepared;hostAdvance();')))
    .rejects.toThrow('an ordinary commit keeps no inspection row snapshot');
});

async function mismatchedInspection(extra, seed = html => html) {
  await page('index-8','development',async evaluate=>{
    const before=await evaluate(`(()=>{${host}
      try{return 'reported site at '+host.inspect('first-site').site.source.start;}
      catch(error){return error.message;}
    })()`);
    expect(before,'cold inspection refuses unverified server children').toContain('open the page first');
    expect(await evaluate('document.body.sessionHost.frame().at.applied')).toBe(0);
    expect(await evaluate("document.body.sessionHost.open('/')")).toEqual({Ok:'/'});
    const after=await evaluate("document.body.sessionHost.inspect('first-site').site.source.start");
    expect(after).toBe(tableFor('index-8').sites[3].site.source.start);
  },false,{inject:coldSession,mutate:html=>seed(differingServer(html,extra))});
}

test('cold inspection refuses reversed same-tag siblings',async()=>{
  await mismatchedInspection(false);
  await expect(mismatchedInspection(false,html=>once(once(html,
    "||node.dataset.testid!==row.attrs['data-testid']",""),
    'if(node.dataset.k&&!drawnFor(node,row)){hostAdoptionAgrees=false;return;}','')))
    .rejects.toThrow('cold inspection refuses unverified server children');
});
test('cold inspection refuses an extra server sibling',async()=>{
  await mismatchedInspection(true);
  await expect(mismatchedInspection(true,html=>once(html,
    'if(children.length!==rows.length){hostAdoptionAgrees=false;return;}',
    'if(children.length!==rows.length)return;')))
    .rejects.toThrow('cold inspection refuses unverified server children');
});

async function cachedEdit(seed, check, breakReceipt) {
  const dir=mkdtempSync(resolve(tmpdir(),'exact-edit-receipt-'));
  const helper=new URL('../../session/web/helper.mjs',import.meta.url);
  let source=readFileSync(helper,'utf8');
  source=once(source,'../../tools/browser/launch.mjs',new URL('../../tools/browser/launch.mjs',helper).href);
  if(seed) {
    source=once(source,'self.exactSessionDocument=crypto.randomUUID();',
      "self.exactSessionDocument=crypto.randomUUID();addEventListener('pageshow',e=>{if(e.persisted)sessionStorage.setItem('cached','true');});");
    const move=`const start=await evaluate('location.href');
      const node=surface+".node('main')";
      await evaluate("sessionStorage.setItem('wrote',"+node+".style.paddingTop)");
      await call('Page.navigate',{url:start+'?next'});
      await ready("location.search==='?next'&&!!document.body.sessionHost");`;
    const wait=`async function ready(condition){
      for(let i=0;i<500;i++){
        try{if(await evaluate(condition))return;}catch(error){
          if(!/Execution context was destroyed|Cannot find context|Inspected target navigated/.test(error.message))throw error;
        }
        await new Promise(resolve=>setTimeout(resolve,10));
      }
      throw Error('Document did not settle: '+condition);
    }
    async function waitForLoad(){
      await ready("new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(!!document.body.sessionHost))))");
    }`;
    source=once(source,'async function keepEdit(op,value){',wait+'\nasync function keepEdit(op,value){');
    if(seed==='unaccepted')source=once(source,"return {token_set:'kept'};",
      "await settle();await evaluate(\"addEventListener('pagehide',()=>document.body.sessionHost.frame(),{once:true})\");"+
      move+"return {token_set:'kept'};");
    else {
      const receipt='const decision=await decideEdit(id,accept);';
      source=once(source,receipt,seed==='held'?move+receipt:receipt+move);
    }
    const back="await call('Page.navigateToHistoryEntry',{entryId:previous.id});";
    source=once(source,back,back+`
      await ready("location.search===''&&sessionStorage.getItem('cached')==='true'&&!!document.body.sessionHost");
      await waitForLoad();
      await settleTraversal(previous.url);
      return {cached:await evaluate("[self.exactSessionDocument==="+JSON.stringify(documentId)+","
        +surface+".node('main').style.paddingTop,sessionStorage.getItem('wrote')]")};`);
  }
  if(breakReceipt==='held')source=once(source,'parkedDecisions.set(id,{offer,accepted});',
    'parkedDecisions.set(id,{offer,accepted:accepted&&at.applied===at.presented});');
  const path=resolve(dir,'helper.mjs');
  writeFileSync(path,source);
  const publication=resolve(temp,'marker','development');
  if(breakReceipt==='read'){
    mkdirSync(resolve(dir,'publication'));
    const frame='frame:()=>({at:{applied:hostApplied,presented:hostPresented}';
    const html=once(readFileSync(resolve(publication,'index.html'),'utf8'),frame,
      "frame:()=>({at:(hostApplied===hostPresented&&hostFinishEdit(hostEditReceipt,true),{applied:hostApplied,presented:hostPresented})");
    writeFileSync(resolve(dir,'publication','index.html'),html);
  }else symlinkSync(publication,resolve(dir,'publication'),'dir');
  const child=Bun.spawn([process.execPath,path,dir,String(process.pid)],{
    env:{...process.env,CHROME:chromium({needs:['bfcache']}).executable,
      EXACT_SESSION_HOLD_PRESENTATION:seed==='held'?'1':''},
    stdin:'pipe',stdout:'pipe',stderr:'inherit',
  });
  const lines=createInterface({input:Readable.fromWeb(child.stdout)})[Symbol.asyncIterator]();
  const next=async()=>{
    const {value,done}=await lines.next();
    if(done)throw Error('Browser helper exited before returning a receipt');
    return JSON.parse(value);
  };
  const call=async record=>{child.stdin.write(JSON.stringify(record)+'\n');return next();};
  try {
    expect((await next()).port).toBeGreaterThan(0);
    expect((await call({open:'/'})).result.Ok.opened).toEqual({Ok:'/'});
    const {styles,sites}=tableFor('marker');
    const id=1;
    const edit=await call({set_token:{name:'padding',offer:id,publication:{styles,sites}}});
    const accept=Boolean(edit.result?.Ok?.token_set);
    const decision=await call({edit_decision:{id,accept}});
    if(seed==='held')expect(decision.error).toContain('The document did not apply the edit decision');
    else if(accept)expect(decision).toEqual({editAcknowledged:true});
    else expect(decision).toEqual({editDeferred:true});
    await check(edit,call);
  } finally {
    child.stdin.end();
    await child.exited;
    rmSync(dir,{recursive:true,force:true});
  }
}

test('reading a departing document does not accept its pending edit', async () => {
  await cachedEdit(false,async (edit,call)=>{
    expect(edit.result.Ok.token_set).toBe('kept');
    expect((await call({style:{test_id:'main',property:'padding_top'}})).result.Ok.style).toBe('16px');
  });
  await cachedEdit('unaccepted',async (edit,call)=>{
    expect(edit.inputRefusal).toContain('The document changed after the edit');
    const back=await call('back');
    expect(back.result?.Ok?.cached,JSON.stringify(back)).toEqual([true,'12px','16px']);
  });
}, 30000);

test('Back preserves an accepted edit while presentation is held', async () => {
  for (const outcome of ['held','accepted']) {
    await cachedEdit(outcome,async (edit,call)=>{
      expect(edit.result.Ok.token_set).toBe('kept');
      if(outcome==='held')expect(edit.at.applied).toBeGreaterThan(edit.at.presented);
      const back=await call('back');
      expect(back.result?.Ok?.cached,JSON.stringify(back)).toEqual([true,'16px','16px']);
    });
  }
}, 30000);

test('the cached page checks refuse eager frame acknowledgement and presentation-gated acceptance', async () => {
  for (const [outcome,seed,wrong] of [
    ['unaccepted','read',[true,'16px','16px']],
    ['held','held',[true,'12px','16px']],
  ]) {
    await cachedEdit(outcome,async (edit,call)=>{
      if(outcome==='unaccepted')expect(edit.inputRefusal).toContain('The document changed after the edit');
      else expect(edit.at.applied).toBeGreaterThan(edit.at.presented);
      const back=await call('back');
      expect(back.result?.Ok?.cached,JSON.stringify(back)).toEqual(wrong);
    },seed);
  }
}, 30000);

function commitProbe(html) {
  return once(html, 'function commitView(){', 'function commitView(){commitCount++;');
}

test('a refused turn leaves the live mount intact for the next edit', async () => {
  const fixture = 'cold-counter';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const root=host.node('main'), extra=document.createElement('aside');
      const button=host.node('increment'), before=host.frame().at.applied, passes=commitCount;
      root.append(extra);
      host.node('refuse').click();
      const refused=host.frame(), unchanged=extra.isConnected&&button.style.opacity==='1';
      ${edit(fixture)};
      const kept=extra.isConnected;button.click();
      return {verdict:refused.verdict,unchanged,revision:refused.at.applied-before,
        passes:commitCount-passes,kept,shown:button.style.opacity,count:host.node('count').textContent};
    })()`);
    expect(result).toEqual({verdict:'CommitRefused',unchanged:true,revision:0,passes:1,kept:true,shown:'0.8',count:'1'});
  }, false, { inject: 'self.commitCount=0;', mutate: commitProbe });
  await page(fixture, 'release-edited', async evaluate => {
    const text = "document.querySelector('[data-testid=count]').textContent";
    await evaluate("document.querySelector('[data-testid=refuse]').click()");
    expect(await evaluate(text)).toBe('0');
    await evaluate("document.querySelector('[data-testid=increment]').click()");
    expect(await evaluate(text)).toBe('1');
  });
});

test('a kept edit works without the optional return observer', async () => {
  const fixture = 'marker';
  await page(fixture, 'development', async evaluate => {
    expect(await evaluate(`(()=>{${host}const before=commitCount;${edit(fixture)};
      return [commitCount-before,host.node('main').style.paddingTop];})()`)).toEqual([0,'16px']);
  }, false, { inject: 'self.MutationObserver=undefined;self.commitCount=0;', mutate: commitProbe });
});

test('an edit leaves a reader in a shadow root until it returns to the mount', async () => {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(async()=>{${host}
      const mount=host.node('index-main'),reader=host.node('first-site');
      const shadow=mount.attachShadow({mode:'open'});shadow.append(document.createElement('slot'),reader);
      const work=(${editDom})(()=>{${edit(fixture)}});
      const before=[reader.style.opacity,host.node('first-site')===undefined,shadow.contains(reader)];
      mount.append(reader);await new Promise(queueMicrotask);
      return {work,before,returned:reader.style.opacity};
    })()`);
    expect(result).toEqual({work:{created:0,childLists:0},before:['1',true,true],returned:'0.8'});
  });
});

test('an edit leaves an unrelated 5,000-node subtree mounted', async () => {
  await page(64, 'development', async evaluate => {
    const work = await evaluate(`(()=>{${host}
      const subtree=document.createElement('section'),mount=host.node('starter');
      for(let i=0;i<5000;i++)subtree.append(document.createElement('div'));
      mount.append(subtree);
      const work=(${editDom})(()=>{${edit(64)}});
      return {...work,kept:subtree.parentNode===mount,children:subtree.childElementCount,
        opacity:host.node('starter-primary').style.opacity};
    })()`);
    expect(work).toEqual({created:0,childLists:0,kept:true,children:5000,opacity:'0.8'});
  });
});

test('awaited standalone root height edit reaches the release viewport height', async () => {
  const fixture = 'root-height';
  const read = "[document.querySelector('[data-testid=main]').offsetHeight,innerHeight]";
  for (const cold of [true, false]) {
    await page(fixture, 'release-edited', async evaluate => {
      const [height, viewport] = await evaluate(read);
      expect(height).toBe(viewport);
    }, cold);
  }
  await page(fixture, 'development', async evaluate => {
    const [before, viewport] = await evaluate(read);
    expect(before).toBe(80);
    await evaluate(`(()=>{${host}${edit(fixture)}})()`);
    const [after] = await evaluate(read);
    console.info('TOKEN_STYLE_AWAITED='+JSON.stringify({fixture,before,after,viewport}));
    expect(()=>expect(after, 'the kept height reaches the viewport').toBe(viewport))
      .toThrow('the kept height reaches the viewport');
  });
});

async function adoptedReader(mutate) {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    expect(await evaluate(firstOpacity)).toBe('1');
    expect(await evaluate(`(()=>{${host}const node=host.node('first-site');${edit(fixture)};
      return [node===host.node('first-site'),getComputedStyle(node).opacity,host.frame().at.applied];})()`))
      .toEqual([true, '0.8', 2]);
  }, false, { inject: coldSession, mutate });
}
test('adopted style readers take an edit before the first turn', async () => {
  await adoptedReader();
  await expect(adoptedReader(html=>once(html,'if(hostStamp===null){','if(false){')))
    .rejects.toThrow(/"0.8"/);
  for (const cold of [true, false]) {
    await page('index-8', 'release-edited', async evaluate => {
      expect(await evaluate(firstOpacity)).toBe('0.8');
    }, cold);
  }
});

async function reusedReader(mutate=probe) {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const first=host.node('first-site'),second=host.node('second-site'),originalKeys=[first.dataset.k,second.dataset.k];
      const [root]=probe.view(), row=root.children.find(row=>row.attrs['data-testid']==='second-site');
      probe.patch([{...root,children:[{...row,key:first.dataset.k}]}]);
      ${edit(fixture)};
      return {same:host.node('second-site')===first,keys:originalKeys,opacity:first.style.opacity};
    })()`);
    expect(result.same).toBe(true);
    expect(new Set(result.keys).size).toBe(2);
    expect(result.opacity, 'the reused node reads the edited new site').toBe('0.6');
  }, false, { mutate });
}
test('a reused key moves its style reader to the current site', async () => {
  await reusedReader();
  await expect(reusedReader(html=>probe(once(html,"if(name==='style')","if(name==='data-site'&&node.dataset.site!==undefined)continue;if(name==='style')"))))
    .rejects.toThrow('the reused node reads the edited new site');
  await page('index-8', 'release-edited', async evaluate => {
    expect(await evaluate(`getComputedStyle(document.querySelector('[data-testid=second-site]')).opacity`)).toBe('0.6');
  });
});

test('a foreign clone acquires ownership only through an ordinary patch', async () => {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const reader=host.node('first-site'),clone=reader.cloneNode(true);
      reader.replaceWith(clone);
      ${edit(fixture)};
      const before=[clone.isConnected,reader.style.opacity,clone.style.opacity];
      host.node('toggle').click();
      return {before,after:[host.node('first-site')===clone,clone.style.opacity]};
    })()`);
    expect(result).toEqual({before:[true,'1','1'],after:[true,'0.8']});
  });
});

async function hideSubtree(size, mutate) {
  const fixture = 'index-'+size;
  await page(fixture, 'development', async evaluate => {
    const result=await evaluate(`(()=>{${host}
      const subtree=host.node('subtree'),targets=new Set([subtree,...subtree.querySelectorAll('*')]);
      const toggle=host.node('toggle'),query=Element.prototype.querySelectorAll;
      let visits=0;
      Element.prototype.querySelectorAll=function(selector){
        const matches=query.call(this,selector);
        visits+=[...matches].filter(node=>targets.has(node)).length;
        return matches;
      };
      try{toggle.click();}
      finally{Element.prototype.querySelectorAll=query;}
      return {visits,shown:subtree.isConnected};
    })()`);
    expect(result, 'hiding visits no removed style descendants').toEqual({visits:0,shown:false});
  }, false, {mutate});
}

test('hiding a subtree does not visit its style readers', async () => {
  for (const size of sizes.slice(1)) {
    await hideSubtree(size);
    for (const cold of [true,false]) {
      const fixture = 'index-'+size;
      await page(fixture, 'release-edited', async evaluate => {
        expect(await evaluate(`document.querySelectorAll('[data-testid^=index-row-]').length`)).toBe(size);
        if (!cold) {
          await evaluate(`document.querySelector('[data-testid=toggle]').click()`);
          expect(await evaluate(`document.querySelectorAll('[data-testid^=index-row-]').length`)).toBe(0);
        }
      },cold);
    }
  }
  await expect(hideSubtree(64, html=>once(html,'for(const node of old.values())node.remove();',
    'for(const node of old.values()){node.querySelectorAll("[data-site]");node.remove();}')))
    .rejects.toThrow('hiding visits no removed style descendants');
}, 30000);

test('adoption stamps sites without reading styles or observing changes', async () => {
  const inject = coldSession + `
    self.styleReads=0;self.returnObservers=0;
    const read=Element.prototype.getAttribute,observe=MutationObserver.prototype.observe;
    Element.prototype.getAttribute=function(name){if(name==='style')styleReads++;return read.call(this,name);};
    MutationObserver.prototype.observe=function(node,options){
      if(options.childList&&options.subtree&&!options.attributes)returnObservers++;
      return observe.call(this,node,options);
    };
  `;
  for (const size of sizes.slice(1)) {
    const fixture = 'index-'+size;
    await page(fixture,'development',async evaluate=>{
      const result=await evaluate(`(()=>{${host}
        const cold={styles:styleReads,observed:returnObservers,site:!!host.inspect('first-site').site};
        host.open('/');
        const before=returnObservers;
        ${edit(fixture)};
        ${edit(fixture)};
        return {cold,before,after:returnObservers};
      })()`);
      expect(result).toEqual({cold:{styles:0,observed:0,site:true},before:0,after:1});
    },false,{inject});
  }
}, 30000);

function measurePageEdit(apply, indexed) {
  const query = Element.prototype.querySelectorAll, set = Element.prototype.setAttribute;
  const dataset = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'dataset');
  let queries = 0, visits = 0, writes = 0, queryMs = 0, writeMs = 0;
  Element.prototype.querySelectorAll = function(selector) {
    const start = performance.now(), result = query.call(this, selector);
    queryMs += performance.now() - start;
    queries++;
    visits += result.length;
    return result;
  };
  Element.prototype.setAttribute = function(name, value) {
    if (name !== 'style') return set.call(this, name, value);
    const start = performance.now();
    set.call(this, name, value);
    writeMs += performance.now() - start;
    writes++;
  };
  if (indexed) Object.defineProperty(HTMLElement.prototype, 'dataset', {
    ...dataset,
    get() {
      return new Proxy(dataset.get.call(this), {
        get(target, key) {
          if (key === 'site') visits++;
          return Reflect.get(target, key, target);
        },
      });
    },
  });
  const start = performance.now();
  try {
    const dom = apply();
    return {queries,visits,writes,queryMs,writeMs,ms:performance.now()-start,...dom};
  } finally {
    Element.prototype.querySelectorAll = query;
    Element.prototype.setAttribute = set;
    if (indexed) Object.defineProperty(HTMLElement.prototype, 'dataset', dataset);
  }
}

test('page edit work is bounded by the selector results and changed readers', async () => {
  const rows=[];
  for (const size of workSizes) for (const many of [false,true]) {
    const fixture=many?'shared-'+size:size, table=tableFor(fixture);
    const selector=many?'[data-testid^=shared-]':'[data-testid=starter-primary]';
    const readings=await page(fixture,'development',async evaluate=>{
      return evaluate(`(()=>{${host}
        document.querySelector('button').click();
        const readers=[...document.querySelectorAll(${JSON.stringify(selector)})];
        const mounted=document.body.querySelectorAll('[data-site]').length;
        const {styles,sites}=${JSON.stringify(table)};
        const original=Object.fromEntries(Object.entries(styles).map(([site,value])=>
          [site,${many}?value.replaceAll('16px','12px'):value.replace('opacity:0.8','opacity:1')]));
        const stages=[];
        for(let i=0;i<9;i++) {
          const table=i%2?original:styles;
          stages.push((${measurePageEdit})(()=> (${editDom})(()=>host.setTokens(table,sites)),${control}));
        }
        return {mounted,stages,count:readers.length,
          correct:readers.every(n=>${many}?n.style.paddingTop==='16px':n.style.opacity==='0.8')};
      })()`);
    });
    expect(readings.count).toBe(many?size:1);
    expect(readings.correct).toBe(true);
    expect(readings.stages.map(({queries,visits,writes,created,childLists})=>[queries,visits,writes,created,childLists]))
      .toEqual(Array(9).fill([control?0:1, !control&&many&&size>64?readings.mounted:readings.count,readings.count,0,0]));
    const mid=field=>readings.stages.map(row=>row[field]).sort((a,b)=>a-b)[4];
    rows.push({size,many,queries:mid('queries'),visits:mid('visits'),writes:mid('writes'),
      created:mid('created'),ms:mid('ms'),queryMs:mid('queryMs'),writeMs:mid('writeMs')});
  }
  console.info((control?'INDEXED_EDIT_WORK=':'DOM_EDIT_WORK=')+JSON.stringify(rows));
}, 30000);

test('a refused offer visits only the changed style and its mounted reader', async () => {
  const readings = [];
  for (const size of [8,64,512]) {
    const table = tableFor(size);
    const result = await page(size,'development',async evaluate => evaluate(`(()=>{
      ${host}
      const node=host.node('starter-primary');
      host.open('/');
      const sites=${JSON.stringify(table.sites)};
      const row=${JSON.stringify(table.styles)}[node.dataset.site],styles={[node.dataset.site]:row};
      const attempt=seed=>{
        let before,offered;
        const work=(${measurePageEdit})(()=> (${editDom})(()=>{
          before=node.style.opacity;
          host.setTokens(styles,sites,1);
          offered=node.style.opacity;
          if(seed)document.body.querySelectorAll('[data-site]');
          host.finishEdit(1,false);
        }));
        return {...work,before,offered,restored:node.style.opacity};
      };
      return {checked:attempt(false),excess:attempt(true)};
    })()`));
    const accepts = ({queries,visits,writes,created,childLists,before,offered,restored}) => {
      expect([queries,visits,writes,created,childLists]).toEqual([2,2,2,0,0]);
      expect([before,offered,restored]).toEqual(['1','0.8','1']);
    };
    accepts(result.checked);
    expect(() => accepts(result.excess)).toThrow();
    readings.push({size,...result.checked});
  }
  console.info('REFUSED_OFFER_WORK='+JSON.stringify(readings));
});

async function awaitedStyle(fixture, id, original, rebuilt) {
  const read = `getComputedStyle(document.querySelector('[data-testid=${id}]')).color`;
  const observe = evaluate => evaluate(`[matchMedia('(pointer: none)').matches,${read}]`);
  for (const cold of [true,false]) {
    await page(fixture,'release-edited',async evaluate=>{
      const [pointer,colour] = await observe(evaluate);
      expect(colour).toBe(rebuilt(pointer));
    },cold);
  }
  await page(fixture,'development',async evaluate=>{
    const [pointer,before] = await observe(evaluate);
    expect(before).toBe(original(pointer));
    await evaluate(`(()=>{${host}${edit(fixture)}})()`);
    const after = await evaluate(read);
    console.info('TOKEN_STYLE_AWAITED='+JSON.stringify({fixture,before,after,rebuilt:rebuilt(pointer)}));
    expect(after).toBe(original(pointer));
    expect(()=>expect(after,'a kept edit reaches the rendered colour').toBe(rebuilt(pointer)))
      .toThrow('a kept edit reaches the rendered colour');
  });
}
test('the conditional token requires a new document to show the saved colour', async () => {
  const fixture = 'conditional-token', id = 'awaited-color';
  expect(tableFor(fixture).reopen).toBe(true);
  await page(fixture,'development-edited',async evaluate=>{
    expect(await evaluate(`getComputedStyle(document.querySelector('[data-testid=${id}]')).color`))
      .toBe('rgb(185, 28, 28)');
  });
  await awaitedStyle(fixture,id,()=> 'rgb(29, 78, 216)',()=> 'rgb(185, 28, 28)');
});
test('awaited kept edit replaces a pointer stylesheet rule', () =>
  awaitedStyle('pointer-rule','pointer-style',
    none=>none?'rgb(255, 0, 0)':'rgb(0, 0, 255)',
    none=>none?'rgb(0, 128, 0)':'rgb(128, 0, 128)'));
