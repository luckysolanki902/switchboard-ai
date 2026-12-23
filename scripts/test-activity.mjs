// Run with Node 22 after npm ci: node --test scripts/test-activity.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { setImmediate as drain } from 'node:timers/promises';
import { Script } from 'node:vm';
import ts from 'typescript';

const source = readFileSync(new URL('../src/usage.ts', import.meta.url), 'utf8');
const script = new Script(ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText, { filename: 'usage.ts' });

const codex = { key: 'codex', provider: 'codex', id: null, name: 'Main' };
const other = { ...codex, key: 'second', id: 'second' };
const claude = { key: 'claude', provider: 'claude', id: null, name: 'Main' };
const ag = { key: 'antigravity', provider: 'antigravity', id: null, name: 'Antigravity' };
const grok = { key: 'grok', provider: 'grok', id: null, name: 'Grok Build' };
const day = (date, tokens, sessions = null) => ({ date, tokens, sessions });
const summary = (...days) => ({ days, limits: [], partial: false });
const today = '2026-01-03';

// Give each test a fresh cache, clock and native bridge. No Tauri calls or user files.
function setup(data = {}) {
  const api = {}, calls = [], errors = [];
  let now = new Date(2026, 0, 3, 12).getTime(), paints = 0;
  class Clock extends Date {
    constructor(...args) { super(...(args.length ? args : [now])); }
    static now() { return now; }
  }
  script.runInNewContext({
    exports: api, Date: Clock, console: { error: (...args) => errors.push(args) },
    require(name) {
      assert.equal(name, '@tauri-apps/api/core');
      return { invoke(command, { provider, id }) {
        if (command === 'claude_limit_updates') {
          calls.push([command, id]);
          return data.reports(id);
        }
        assert.equal(command, 'local_usage');
        const key = id ?? provider;
        calls.push([command, provider, id]);
        return typeof data[key] === 'function' ? data[key]() : data[key];
      } };
    },
  });
  return {
    ...api, calls, errors, now: now / 1000,
    advance(ms) { now += ms; },
    sync(rows, refresh = false) { api.syncUsage(rows, refresh, () => paints++); },
    get paints() { return paints; },
  };
}

test('duplicate names stay distinct, each provider is grouped and active days count once', async () => {
  const a = setup({
    codex: summary(day('2025-12-27', 100), day('2025-12-28', 7), day(today, 11), day('2026-01-04', 200)),
    second: { ...summary(day(today, 4)), partial: true },
    claude: summary(day(today, 9)),
    grok: summary(),
  });
  const rows = [codex, other, claude, grok];
  a.sync(rows);
  await drain();
  assert.equal(a.amount(codex, 'tokens'), 18);
  assert.equal(a.amount(other, 'tokens'), 4);
  assert.equal(a.amount(grok, 'tokens'), null);
  const { data, days, reporting } = a.aggregate(rows, 'tokens');
  assert.equal(reporting, 3);
  assert.deepEqual(Array.from(days, d => d.total), [7, null, null, null, null, null, 24]);
  assert.deepEqual(Array.from(data, g => [g.provider, g.values.at(-1)]), [['codex', 15], ['claude', 9]]);
  const graph = a.graph(rows, 'tokens');
  assert.match(graph, /31 <span>est\. tokens/);
  assert.match(graph, /2 active days/);
  assert.match(graph, /3 of 4 reporting tokens/);
  assert.match(graph, /Partial data/);
  assert.match(a.rowStats(other), /Partial data">4</);
  assert.match(a.rowStats(grok), />—</);
  assert.doesNotMatch(graph, /% left/);
});

test('a measured zero is different from a missing day or absent token records', async () => {
  const a = setup({ codex: summary(day(today, 0)), claude: summary(day(today, null, 3)) });
  a.sync([codex, claude]);
  await drain();
  const { days, reporting } = a.aggregate([codex, claude], 'tokens');
  assert.equal(reporting, 1);
  assert.equal(days.at(-2).total, null);
  assert.equal(days.at(-1).total, 0);
  assert.match(a.rowStats(codex), />0</);
  assert.match(a.rowStats(claude), /3 sessions/);
  assert.match(a.graph([codex], 'tokens'), /0 active days/);
  assert.match(a.graph([claude], 'tokens'), /3 <span>session days/);
});

test('Antigravity latest updates are a separate metric from daily sessions', async () => {
  const a = setup({ antigravity: summary(day(today, null, 8)), codex: summary(day(today, 10, 2)) });
  a.sync([ag, codex]);
  await drain();
  assert.equal(a.aggregate([ag, codex], 'sessions').days.at(-1).total, 2);
  assert.equal(a.aggregate([ag], 'sessions').days.at(-1).total, 8);
  assert.match(a.graph([ag], 'tokens'), /8 <span>updated/);
  assert.match(a.rowStats(ag), /8 updated/);
  assert.doesNotMatch(a.graph([ag, codex], 'sessions'), /Antigravity/);
});

test('Grok Build estimates combine with token data and a renamed profile stays escaped', async () => {
  const a = setup({ codex: summary(day(today, 14, 1)), grok: summary(day(today, 6, 1)) });
  const renamed = { ...codex, name: '<Studio> & "Team"' };
  a.sync([renamed, grok]);
  await drain();
  assert.match(a.graph([renamed], 'tokens'), /&lt;Studio&gt; &amp; &quot;Team&quot;/);
  assert.match(a.graph([renamed, grok], 'tokens'), /Grok Build/);
  assert.equal(a.aggregate([renamed, grok], 'tokens').days.at(-1).total, 20);
  assert.match(a.rowStats(grok), /Unavailable/);
  assert.doesNotMatch(a.limits(grok), /% left/);
});

test('rows show only weekly remaining and detail windows expire independently at reset', async () => {
  const data = { codex: summary() };
  const a = setup(data);
  const limit = { minutes: 10080, used_percent: 32.25, observed_at: a.now, resets_at: a.now + 60 };
  data.codex.limits = [
    limit, { ...limit, minutes: 300, used_percent: 100, resets_at: a.now + 10 },
    { ...limit, observed_at: a.now + 120, resets_at: a.now + 300 },
  ];
  a.sync([codex]);
  await drain();
  assert.equal(a.limitSignature([codex]), '2');
  assert.match(a.rowStats(codex), /67\.8% left/);
  assert.doesNotMatch(a.rowStats(codex), /0% left/);
  assert.match(a.limits(codex), /0% left/);
  a.advance(10_000);
  assert.equal(a.limitSignature([codex]), '1');
  a.advance(50_000);
  assert.match(a.rowStats(codex), /Unavailable/);
  assert.doesNotMatch(a.limits(codex), /% left/);
});

test('both providers show dated local reports and remove each allowance when it resets', async () => {
  const data = { codex: summary(), claude: summary() };
  const a = setup(data);
  const reports = [
    { minutes: 300, used_percent: 41.2, observed_at: a.now - 10, resets_at: a.now + 120 },
    { minutes: 10080, used_percent: 19, observed_at: a.now - 10, resets_at: a.now + 86400 },
  ];
  data.codex.limits = data.claude.limits = reports;
  a.sync([codex, claude]);
  await drain();
  for (const s of [codex, claude]) {
    const html = a.limits(s);
    assert.match(html, /41\.2% used.*58\.8% left/);
    assert.match(html, /19% used.*81% left/);
    for (const { observed_at, resets_at } of reports) {
      for (const stamp of [observed_at, resets_at]) {
        assert.ok(html.includes(`datetime="${new Date(stamp * 1000).toISOString()}"`));
      }
    }
    assert.match(html, /Resets <time[^>]+>[^<]*2026/);
    assert.match(html, /Reported <time/);
    assert.doesNotMatch(html, /subscription|renewal/i);
  }
  a.advance(120000);
  for (const s of [codex, claude]) {
    assert.doesNotMatch(a.limits(s), /41\.2% used/);
    assert.match(a.limits(s), /81% left/);
  }
  a.advance(86400000);
  assert.match(a.limits(claude), /No current Claude Code limit report/);
  assert.match(a.limits(codex), /No current Codex limit report/);
  for (const s of [codex, claude]) assert.doesNotMatch(a.limits(s), /% left|<time/);
});

test('refreshes share pending work, run serially and reuse completed summaries', async () => {
  const pending = Promise.withResolvers();
  const a = setup({ codex: pending.promise, claude: summary(day(today, 12)) });
  const rows = [codex, claude];
  a.sync(rows);
  a.sync(rows, true);
  await drain();
  assert.deepEqual(a.calls, [['local_usage', 'codex', null]]);
  assert.equal(a.paints, 0);
  pending.resolve(summary(day(today, 20)));
  await drain();
  a.sync(rows);
  await drain();
  assert.equal(a.calls.length, 2);
  assert.equal(a.paints, 2);
  assert.equal(a.needsRefresh(), false);
  a.advance(301_000);
  assert.equal(a.needsRefresh(), true);
  a.advance(12 * 3600_000);
  assert.equal(a.differentDay(), true);
  a.sync(rows);
  await drain();
  assert.equal(a.calls.length, 4);
  assert.equal(a.differentDay(), false);
  assert.deepEqual(a.errors, []);
});

test('disabling during a read drops queued work and stale results even after re-enabling', async () => {
  const old = Promise.withResolvers(), fresh = Promise.withResolvers();
  const data = { codex: old.promise, claude: summary(day(today, 100)) };
  const a = setup(data);
  a.sync([codex, claude]);
  await drain();
  a.sync([]);
  data.codex = fresh.promise;
  a.sync([codex]);
  old.resolve(summary(day(today, 55)));
  await drain();
  assert.equal(a.paints, 0);
  assert.equal(a.amount(codex, 'tokens'), null);
  assert.deepEqual(a.calls.map(c => c[1]), ['codex', 'codex']);
  fresh.resolve(summary(day(today, 7)));
  await drain();
  assert.equal(a.amount(codex, 'tokens'), 7);
  assert.equal(a.paints, 1);
  a.sync([]);
  assert.equal(a.amount(codex, 'tokens'), null);
});

test('one failed read does not leak stale values or block other profiles', async () => {
  const data = { codex: summary(day(today, 23)), claude: summary(day(today, 4)) };
  const a = setup(data);
  a.sync([codex]);
  await drain();
  data.codex = () => { throw new Error('synthetic read error'); };
  a.sync([codex, claude], true);
  await drain();
  assert.match(a.rowStats(codex), /Read error/);
  assert.equal(a.amount(codex, 'tokens'), null);
  assert.match(a.graph([codex, claude], 'tokens'), /1 unreadable/);
  assert.equal(a.amount(claude, 'tokens'), 4);
  a.sync([codex]);
  assert.equal(a.amount(claude, 'tokens'), null);
});

test('Grok Build desktop history stays separate from terminal tokens and daily sessions', async () => {
  const desktop = { key: 'cursor', provider: 'cursor', name: 'Grok Build', id: null };
  const history = { conversations: 16, latest: '2025-10-04' };
  const a = setup({ cursor: { ...summary(), history }, antigravity: summary(day(today, null, 4)), grok: summary(day(today, 7, 2)) });
  a.sync([desktop, ag, grok]);
  await drain();
  assert.match(a.graph([desktop], 'tokens'), /No updates in the last 7 days/);
  assert.match(a.limits(desktop), /16 local conversations/);
  assert.match(a.rowStats(desktop), /No updates/);
  assert.match(a.graph([desktop, ag], 'tokens'), /4 <span>updated/);
  assert.equal(a.aggregate([desktop, ag, grok], 'sessions').days.at(-1).total, 2);
  assert.equal(a.aggregate([desktop, ag, grok], 'tokens').days.at(-1).total, 7);
});

test('Claude numeric updates are profile scoped, refresh once and stop after opt-out', async () => {
  const pending = Promise.withResolvers();
  const managed = { ...claude, id: 'managed', key: 'managed' };
  const rows = [codex, claude, managed];
  const data = {codex: summary(), claude: summary(), managed: summary()};
  const a = setup(data);
  const report = [{minutes: 300, used_percent: 40, observed_at: a.now, resets_at: a.now + 300}];
  data.reports = id => id ? report : [];
  a.sync(rows);
  await drain();
  let paints = 0;
  const paint = () => { paints++; };
  await a.refreshClaudeLimits(rows, paint);
  assert.equal(paints, 1);
  assert.match(a.limits(managed), /60% left/);
  assert.doesNotMatch(a.limits(claude), /60% left/);
  assert.deepEqual(a.calls.slice(-2), [['claude_limit_updates', null], ['claude_limit_updates', 'managed']]);
  await a.refreshClaudeLimits(rows, paint);
  assert.equal(paints, 1);
  data.reports = () => pending.promise;
  const inFlight = a.refreshClaudeLimits(rows, paint);
  const before = a.calls.length;
  a.sync([]);
  pending.resolve(report);
  await inFlight;
  await a.refreshClaudeLimits(rows, paint);
  assert.equal(a.calls.length, before);
  assert.equal(paints, 1);
  assert.doesNotMatch(a.limits(claude), /60% left/);
});
