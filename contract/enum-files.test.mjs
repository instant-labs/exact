// Enums across files, through the Contract CLI named by CONTRACT_BIN: each file names another's variants with `use`,
// wherever it reads them (a resource's `when` gate too); a style's or a timeline's name is no variant's, though a
// variant is spelled alike; and an enum or variant spelled like another file's component is renamed, not refused.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from 'bun:test';

// The CLI, or under Bazel's runner the directory that holds it (bazel/js/run.mjs, RUN_RUNFILES_ENV).
const given = process.env.CONTRACT_BIN;
const contract = given && (statSync(given).isDirectory() ? join(given, 'contract_bin') : given);

/** What the compiler says of `files`, whose root is `app.contract`: nothing but its sizes when it compiles. */
const build = (files) => {
  const dir = mkdtempSync(join(tmpdir(), 'enum-files-'));
  for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text);
  const run = spawnSync(contract, ['build', join(dir, 'app.contract'), '--errors-only'], { encoding: 'utf8', env: { ...process.env, EXACT_FEEDBACK: '0' } });
  return { ok: run.status === 0, said: `${run.stdout}${run.stderr}${run.error ? `spawn: ${run.error.message} (${contract})` : ''}` };
};
const ROUTES = 'routes nav\n  home "/"\n\n';
const LOAD = 'enum Load\n  Idle\n  Busy\n    n: number\n';

test('the CLI is named', () => {
  expect(contract, 'CONTRACT_BIN names the Contract CLI').toBeTruthy();
});

test("a resource's when gate names another file's variant only through use", () => {
  const app = (uses, idle) => `use ${uses} from "./a.contract"\n${ROUTES}component App\n  state s: Load = Busy(n=1)\n  resource r = load("x") when s != ${idle} as shape string else empty()\n  view\n    text "x"\n`;
  const missing = build({ 'a.contract': LOAD, 'app.contract': app('Load, Busy', 'Idle') });
  expect(missing.ok).toBe(false);
  expect(missing.said).toContain('contract-use-missing');
  expect(missing.said).toContain('`Idle`');
  const aliased = build({ 'a.contract': LOAD, 'app.contract': app('Load, Busy, Idle as NoData', 'NoData') });
  expect(aliased.said).toBe(aliased.ok ? aliased.said : '');
  expect(aliased.ok).toBe(true);
});

test("two files' enums of one name keep their own variants in a gate", () => {
  const files = {
    'a.contract': 'enum Load\n  Idle\n  Busy\n\nfn idleA(): Load = Idle\n',
    'b.contract': 'enum Load\n  Idle\n  Done\n\nfn isIdleB(l: Load): bool = l == Idle\n',
    'app.contract': `use idleA from "./a.contract"\nuse isIdleB, Load, Idle from "./b.contract"\n${ROUTES}component App\n  state s: Load = Idle\n  resource r = load("x") when s != Idle as shape string else empty()\n  view\n    text (isIdleB(s) ? "i" : "n")\n`,
  };
  const { ok, said } = build(files);
  expect(said).toBe(ok ? said : '');
  expect(ok).toBe(true);
});

test("class= names a style, where another file's enum or the file's own has a variant of its name", () => {
  const status = 'enum Status\n  Active\n  Idle\n';
  const view = (cls) => `${ROUTES}style Active\n  color="red"\n\ncomponent App\n  state s: Status = Idle\n  view\n    text "hi" class=${cls}\n`;
  for (const files of [
    { 'a.contract': status, 'app.contract': `use Status, Idle from "./a.contract"\n${view('Active')}` },
    { 'a.contract': status, 'app.contract': `use Status, Idle from "./a.contract"\n${view('(s == Idle ? Active : Active)')}` },
    { 'app.contract': `${status}\n${view('(s == Idle ? Active : Active)')}` },
  ]) {
    const { ok, said } = build(files);
    expect(said).toBe(ok ? said : '');
    expect(ok).toBe(true);
  }
});

test("animation-timeline= names a timeline, where another file's enum has a variant of its name", () => {
  const { ok, said } = build({
    'a.contract': 'enum Phase\n  Activity\n  Rest\n',
    'app.contract': `use Phase, Rest from "./a.contract"\nuse Activity from "exact:motion"\n${ROUTES}keyframes spin\n  from opacity=0\n\ncomponent App\n  state p: Phase = Rest\n  view\n    view animation="spin 1s linear infinite" animation-timeline=Activity\n      text "x"\n`,
  });
  expect(said).toBe(ok ? said : '');
  expect(ok).toBe(true);
});

test("an enum's variant spelled like another file's component is renamed, not refused", () => {
  const { ok, said } = build({
    'a.contract': 'component Loading\n  view\n    text "l"\n',
    'b.contract': 'enum Load\n  Idle\n  Loading\n    n: number\n',
    'app.contract': `use Loading from "./a.contract"\nuse Load, Idle from "./b.contract"\n${ROUTES}component App\n  state s: Load = Idle\n  view\n    Loading()\n`,
  });
  expect(said).toBe(ok ? said : '');
  expect(ok).toBe(true);
});
