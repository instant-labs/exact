// A page must keep what a person does to it in every pause of its start.
import {afterAll, beforeAll, expect, test} from 'bun:test';
import {existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady, webPublisher} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');
const servers = [];
let temp, browser, publisher, publication = 0;

beforeAll(async () => {
  temp = mkdtempSync(join(tmpdir(), 'exact-startup-'));
  publisher = webPublisher(process.env.EXACT_WEB_PUBLISHER);
  browser = await cdpBrowser();
}, 120000);

afterAll(async () => {
  await browser?.close();
  for (const server of servers) server.stop(true);
  if (temp) rmSync(temp, {recursive:true, force:true});
});

async function publish(source, module) {
  const app = join(temp, String(++publication)), out = app + '-site';
  mkdirSync(app);
  writeFileSync(join(app, 'app.json'), JSON.stringify({
    name:'Startup', app:{id:'startup.fixture', name:'Startup'},
    web_mounted_references:true, web_routes:{external_script:true},
  }));
  writeFileSync(join(app, 'app.contract'), source);
  if (module) writeFileSync(join(app, 'app.ts'), module);
  const run = Bun.spawn([publisher, '--static-web', 'build', app, '--out', out, '--json'], {cwd:root, stdout:'pipe', stderr:'pipe'});
  const [report, errors] = await Promise.all([new Response(run.stdout).text(), new Response(run.stderr).text()]);
  expect(await run.exited, report + errors).toBe(0);
  const server = Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
    const path = join(out, new URL(request.url).pathname);
    const file = [path, join(path, 'index.html')].find(name => existsSync(name) && !name.endsWith('/'));
    return file && Bun.file(file).size ? new Response(Bun.file(file)) : new Response(null, {status:404});
  }});
  servers.push(server);
  return server.url.href;
}

// `held` stops a page at each pause of its start. Every look at the clock costs a whole slice, so each one makes a single part.
const HOLD = `const clock=performance.now.bind(performance);let spent=0;performance.now=()=>clock()+(spent+=25);globalThis.held=[];scheduler.postTask=run=>new Promise(done=>held.push(()=>done(run())));
globalThis.step=async()=>{if(!held.length)return false;held.shift()();await new Promise(next=>setTimeout(next,20));return true;};`;

async function open(url, {hold = false, ready = "document.readyState==='complete'"} = {}) {
  const {sessionId} = await browser.page('about:blank');
  const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const value = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true, userGesture:true});
    if (value.exceptionDetails) throw Error(value.exceptionDetails.exception?.description ?? value.exceptionDetails.text);
    return value.result.value;
  };
  const resize = (width, height) => send('Emulation.setDeviceMetricsOverride', {width, height, deviceScaleFactor:1, mobile:false});
  await send('Page.enable');
  // The server draws the phone layout, so this page starts in the background.
  await resize(390, 844);
  await send('Page.addScriptToEvaluateOnNewDocument', {source:`globalThis.failures=[];
addEventListener('error',event=>failures.push(event.message));
globalThis.find=(id,at=0)=>[...document.querySelectorAll('[data-testid="'+id+'"]')].at(at);
${hold ? HOLD : ''}`});
  await send('Page.navigate', {url});
  const page = {send, evaluate, resize, until:signal => fixtureReady({evaluate}, url, signal)};
  await page.until(ready);
  return page;
}
const settled = `new Promise(done=>requestAnimationFrame(()=>setTimeout(done,50)))`;

const STARTING = `type Device = { width: number }
routes nav:
  home "/" render=build
  other "/other" render=build
component App:
  resource device = exactViewport() as shape Device
  state draft = ""
  state opened = 0
  state items: string[] = ["one"]
  action follow(url: string):
    nav = go(nav, url)
  action write(value: string):
    draft = value
  action open:
    opened = opened + 1
    items = items.concat(["more"])
  action openKey(key: string):
    if key == "Enter":
      preventDefault()
      opened = opened + 1
  view:
    column navigationKey=\`\${top(nav).id}\` navigate=follow:
      button "Open" press=open keydown=openKey testId="open"
      input type="text" aria-label="Search" value=draft input=write testId="field"
      text (device.width < 640 ? "phone" : "desktop") testId="size"
      text draft testId="draft"
      text \`\${opened}\` testId="opened"
      for item in items key=item:
        text item
      if top(nav).name == "other":
        text "Other"
`;

// Run `first` at the first pause and `act` at each pause of the startup, let the page finish, then read it.
async function atEveryPause(act, read, {source = STARTING, module, first = () => {}, search = '', pauses:least = 9} = {}) {
  const url = await publish(source, module) + search, seen = [];
  for (let pauses = 0; ; pauses++) {
    const page = await open(url, {hold:true, ready:'held.length>0'});
    let paused = true;
    await first(page);
    for (let i = 0; i < pauses && paused; i++) paused = await page.evaluate('step()') && await page.evaluate('held.length>0');
    await act(page);
    await page.evaluate('(async()=>{while(await step());})()');
    await page.evaluate(settled);
    seen.push(JSON.stringify([await page.evaluate(read), await page.evaluate('failures')]));
    if (!paused) break;
  }
  expect(seen.length).toBeGreaterThanOrEqual(least);
  return seen;
}

async function type(page, value) {
  await page.evaluate("find('field').focus()");
  for (const text of value) await page.send('Input.insertText', {text});
}

for (const search of ['', '?from=mail']) test(`typing at any startup pause of /${search} is kept in the field that the server drew`, async () => {
  const seen = await atEveryPause(page => type(page, 'ab'), "[find('field').value,find('draft').textContent,find('field').served]", {
    search, first:page => page.evaluate("find('field').served=true"),
  });
  expect(new Set(seen)).toEqual(new Set(['[["ab","ab",true],[]]']));
}, 120000);

test('a change of width at any startup pause reaches the page', async () => {
  const seen = await atEveryPause(async page => {
    await page.resize(900, 700);
    await page.evaluate(settled);
  }, "find('size').textContent");
  expect(new Set(seen)).toEqual(new Set(['["desktop",[]]']));
}, 120000);

// The commands of a player can fail, and its error action has no listener before the first turn.
test('a page with a player starts in slices, keeps the served elements and hears the player\'s first error', async () => {
  const source = STARTING
    .replace('  action open:', '  action fail(code: string):\n    draft = draft + code\n  action open:')
    .replace('      for item in items', '      video src="/none.mp4" muted=true volume=0.5 currentTime=(items.length - 2) error=fail testId="player"\n      for item in items');
  const seen = await atEveryPause(() => {}, `[find('player').served,find('player').muted,find('player').volume,find('draft').textContent.split('invalid-value').length,
    [...document.querySelectorAll('[data-k]')].filter(node=>node.dataset.k.includes('[')).length]`, {
    source, first:page => page.evaluate("find('player').served=true"), pauses:5,
  });
  expect(new Set(seen)).toEqual(new Set(['[[true,true,0.5,2,0],[]]']));
}, 120000);

// The first turn walks only from the rows that changed. Everything here sits in boxes that stay the same.
const NESTED = STARTING.replace('      if top(nav)', `      column testId="outer":
        column:
          button "Tips" popovertarget="tips" testId="tips-button"
          column id="tips" popover="auto" testId="tips":
            text "Tip"
          column:
            input type="text" aria-label="Note" testId="note"
            button "Nested" press=open testId="nested"
            text (device.width < 640 ? "small" : "large") testId="deep"
            column testId="list":
              for item in items key=item:
                text item
      if top(nav)`);

test('what a person changes at any startup pause stays, in boxes that the first turn does not walk', async () => {
  const seen = await atEveryPause(async page => {
    await page.evaluate("find('note').focus()");
    await page.send('Input.insertText', {text:'ab'});
    await page.evaluate("find('tips').showPopover()");
    await page.resize(900, 700);
    await page.evaluate(settled);
  }, `(async()=>{
    const open=find('tips').matches(':popover-open'),served=['outer','note','deep','list','nested'].every(id=>find(id).served);
    find('nested').click();
    await new Promise(done=>setTimeout(done,50));
    return [find('note').value,open,find('deep').textContent,served,find('opened').textContent,[...find('list').children].map(node=>node.textContent+(node.served??''))];
  })()`, {source:NESTED, first:page => page.evaluate("document.querySelectorAll('[data-k]').forEach(node=>node.served='!')")});
  expect(new Set(seen)).toEqual(new Set(['[["ab",true,"large",true,"1",["one!","more"]],[]]']));
}, 120000);

// Two answers of the app's module settle in the task of the first turn. The page has two tasks, so a turn can run more than one body.
const ANSWERED = STARTING
  .replace('  state draft = ""', '  resource one = first() as shape string\n  resource two = second() as shape string\n  state copied = "none"\n  state draft = ""')
  .replace('  action open:', `  action copy:
    copied = \`\${one}\${two}\`
  task late when opened > 5 key=opened:
    after(200, open)
  task later when opened > 5 key=opened:
    after(300, open)
  action open:`)
  .replace('      for item in items', `      text \`\${one}\${two}\` testId="answers"
      button "Copy" press=copy testId="copy"
      text copied testId="copied"
      for item in items`);

test('the answers of a start share a turn of their own, and a press before it sees them', async () => {
  const seen = await atEveryPause(page => page.evaluate("globalThis.before=find('answers').textContent;find('copy').click()"),
    "[before,find('copied').textContent,find('answers').textContent]", {
      source:ANSWERED, module:'export function first() { return "A" }\nexport function second() { return "B" }',
    });
  // A press from before the first turn runs right after it. The last pause holds the answers.
  expect(seen.slice(-2)).toEqual(['[["","AB","AB"],[]]', '[["AB","AB","AB"],[]]']);
  expect(new Set(seen.slice(0, -2))).toEqual(new Set(['[["","","AB"],[]]']));
}, 120000);

async function enter(page, id) {
  await page.evaluate(`find('${id}').focus()`);
  const key = {key:'Enter', code:'Enter', windowsVirtualKeyCode:13};
  await page.send('Input.dispatchKeyEvent', {type:'keyDown', text:'\r', ...key});
  await page.send('Input.dispatchKeyEvent', {type:'keyUp', ...key});
}

test('Enter at any startup pause opens a button that also handles the key once', async () => {
  const seen = await atEveryPause(page => enter(page, 'open'), "find('opened').textContent");
  expect(new Set(seen)).toEqual(new Set(['["1",[]]']));
}, 120000);

test('a field that its submit clears is empty once the text is sent', async () => {
  const source = STARTING
    .replace('  action open:', '  action send:\n    items = items.concat([draft])\n    draft = ""\n  action open:')
    .replace('input=write testId', 'input=write submit=send testId')
    .replace('        text item', '        text item testId="item"');
  const seen = await atEveryPause(async page => {
    // Before the page starts, the browser would submit the form itself and load the page again.
    await page.evaluate("void addEventListener('submit',event=>event.preventDefault())");
    await type(page, 'ab');
    await enter(page, 'field');
  }, "[find('item',-1).textContent,find('field').value]", {source});
  expect(new Set(seen)).toEqual(new Set(['[["one","ab"],[]]', '[["ab",""],[]]']));
}, 120000);

// The recorder keeps a submit from before the scripts arrive when it writes no field's value.
const SENDING = `type Device = { width: number }
routes nav:
  home "/" render=build
  other "/other" render=build
component App:
  resource device = exactViewport() as shape Device
  state draft = ""
  state sent = 0
  state opened = 0
  state checked = false
  state items: string[] = ["one"]
  action follow(url: string):
    nav = go(nav, url)
  action write(value: string):
    draft = value
  action send:
    sent = sent + 1
  action open:
    opened = opened + 1
    items = items.concat(["more"])
  action check(value: bool):
    checked = value
  view:
    column navigationKey=\`\${top(nav).id}\` navigate=follow:
      input type="text" aria-label="Message" value=draft input=write submit=send testId="field"
      button "Open" press=open testId="open"
      input type="checkbox" checked=checked change=check aria-label="Check"
      text (device.width < 640 ? "phone" : "desktop")
      text \`\${opened} \${checked}\` testId="opened"
      text \`\${sent}\` testId="sent"
      for item in items key=item:
        text item
      if top(nav).name == "other":
        text "Other"
`;
const SENT = "[find('field').value,find('opened').textContent,find('sent').textContent]";

test('Enter in a field at any startup pause submits once', async () => {
  const submit = page => enter(page, 'field');
  const typed = await atEveryPause(async page => {
    await type(page, 'ab');
    await submit(page);
  }, SENT, {source:SENDING});
  expect(new Set(typed)).toEqual(new Set(['[["ab","0 false","1"],[]]']));
  // The page does not pause again once a press waits for it.
  const pressed = await atEveryPause(submit, SENT, {source:SENDING, first:page => enter(page, 'open'), pauses:2});
  expect(new Set(pressed)).toEqual(new Set(['[["","1 false","1"],[]]']));
  const again = await atEveryPause(submit, SENT, {source:SENDING, first:submit});
  expect(new Set(again)).toEqual(new Set(['[["","0 false","2"],[]]']));
}, 180000);
