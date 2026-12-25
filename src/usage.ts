import { invoke } from '@tauri-apps/api/core';

export type AppProvider = 'codex' | 'claude' | 'cursor' | 'antigravity';
export type ExtraProvider = 'grok';
export type Provider = AppProvider | ExtraProvider;
export type Source = { key: string; id: string | null; provider: Provider; name: string };
export const names = { codex: 'Codex', claude: 'Claude', antigravity: 'Antigravity', cursor: 'Grok Build', grok: 'Grok Build CLI' };
export const isExtra = (p: Provider): p is ExtraProvider => p === 'grok';
const updatesOnly = (p?: Provider) => p === 'antigravity' || p === 'cursor';
export const esc = (text: string) => text.replace(/[&<>"']/g, c => ({
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
}[c]!));
export const label = (p: Source) => isExtra(p.provider) || names[p.provider] === p.name ? names[p.provider] : `${names[p.provider]} · ${p.name}`;

type Activity = { date: string; tokens: number | null; sessions: number | null };
type Limit = { minutes: number; used_percent: number; resets_at: number; observed_at: number };
export type Summary = { days: Activity[]; limits: Limit[]; partial: boolean; history?: { conversations: number; latest: string } };
export type Metric = 'tokens' | 'sessions';
type Entry = { summary?: Summary; loading: boolean; error?: boolean };
const empty: Entry = { loading: true };
const entries = new Map<string, Entry>();
export const usage = (s: Source): Entry => entries.get(s.key) ?? empty;

// Serial reads bound I/O. Only aggregates live in memory. Switching scope or
// disabling the preference removes every stale result, including pending reads.
let tail = Promise.resolve();
let lastRefresh = 0;
let day = '';
export function syncUsage(rows: Source[], refresh: boolean, repaint: () => void) {
  const visible = new Set(rows.map(s => s.key));
  for (const key of entries.keys()) if (!visible.has(key)) entries.delete(key);
  if (!rows.length) return;
  const date = dayKey(new Date());
  const update = refresh || day !== date;
  if (update || !entries.size) lastRefresh = Date.now();
  day = date;
  for (const s of rows) {
    const existing = entries.get(s.key);
    if (existing && (!update || existing.loading)) continue;
    const entry: Entry = { loading: true, summary: existing?.summary };
    entries.set(s.key, entry);
    tail = tail.then(async () => {
      if (entries.get(s.key) !== entry) return;
      try {
        entry.summary = await invoke<Summary>('local_usage', { provider: s.provider, id: s.id });
      } catch {
        entry.error = true;
        entry.summary = undefined;
      }
      entry.loading = false;
      if (entries.get(s.key) === entry) repaint();
    }).catch(error => console.error('Activity display error', error));
  }
}

// A status line can update during an open dashboard. Poll only the bounded
// numeric reports. Never rescan activity files just to check Claude's limits.
const checking = new WeakSet<Entry>();
export async function refreshClaudeLimits(sources: Source[], repaint: () => void) {
  let changed = false;
  for (const s of sources) {
    if (s.provider !== 'claude') continue;
    const entry = entries.get(s.key);
    if (!entry?.summary || entry.loading || checking.has(entry)) continue;
    checking.add(entry);
    try {
      const limits = await invoke<Limit[]>('claude_limit_updates', { id: s.id });
      if (entries.get(s.key) !== entry || !Array.isArray(limits)) continue;
      if (JSON.stringify(limits) !== JSON.stringify(entry.summary.limits)) {
        entry.summary.limits = limits;
        changed = true;
      }
    } catch {
      // The full refresh handles unavailable folders. Expiry still runs locally.
    } finally {
      checking.delete(entry);
    }
  }
  if (changed) repaint();
}

export const needsRefresh = () => Date.now() - lastRefresh > 5 * 60_000 || day !== dayKey(new Date());
export const differentDay = () => Boolean(day) && day !== dayKey(new Date());
export const short = new Intl.NumberFormat('en-US', { notation: 'compact', maximumFractionDigits: 1 });
const barLabel = new Intl.NumberFormat('en-US', { notation: 'compact', maximumSignificantDigits: 2 });
const localStamp = new Intl.DateTimeFormat(undefined, {
  month: 'short', day: 'numeric', year: 'numeric',
  hour: 'numeric', minute: '2-digit', timeZoneName: 'short',
});
const weekday = new Intl.DateTimeFormat('en-US', { weekday: 'short' });
const calendar = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' });
const dayKey = (d: Date) => [d.getFullYear(), d.getMonth() + 1, d.getDate()]
  .map(n => String(n).padStart(2, '0')).join('-');

function week() {
  const today = new Date();
  return Array.from({ length: 7 }, (_, i) => {
    const date = new Date(today);
    date.setDate(today.getDate() - 6 + i);
    return { key: dayKey(date), date };
  });
}

const sum = (items: number[]) => items.reduce((a, b) => a + b, 0);
const series = (s: Source, metric: Metric) => {
  const days = usage(s).summary?.days;
  return week().map(({ key }) => days?.find(d => d.date === key)?.[metric] ?? null);
};

export function amount(s: Source, metric: Metric) {
  const counts = series(s, metric).filter((v): v is number => v != null);
  return counts.length ? sum(counts) : null;
}

function live(s: Source) {
  const now = Date.now() / 1000;
  return (usage(s).summary?.limits ?? []).filter(l => l.observed_at <= now && l.resets_at > now);
}
export const limitSignature = (sources: Source[]) => sources.map(s => live(s).length).join(',');
const remaining = (limit: Limit) => Math.round((100 - limit.used_percent) * 10) / 10;
function format(stamp: number) {
  return esc(localStamp.format(stamp * 1000));
}
function timestamp(stamp: number) {
  return `<time datetime="${new Date(stamp * 1000).toISOString()}">${format(stamp)}</time>`;
}

export function rowStats(source: Source) {
  const item = usage(source);
  const tokens = amount(source, 'tokens');
  const count = amount(source, 'sessions');
  const updated = updatesOnly(source.provider);
  const weekly = live(source).find(l => l.minutes === 10080);
  const fallback = updated && item.summary?.history && !item.summary.partial && count == null ? 'No updates' : item.loading ? '…' : item.error ? 'Read error' : '—';
  const title = tokens != null ? `${tokens.toLocaleString()} estimated tokens` :
    count != null ? `${count} ${updated ? 'conversations updated' : 'session days'}` : 'No activity recorded';
  const amountText = tokens != null ? short.format(tokens) : count != null ?
    `${short.format(count)} ${updated ? 'updated' : 'sessions'}` : fallback;
  const note = item.summary?.partial ? ' · Partial data' : '';
  return `<span class="rowtotal" title="${title}${note}">${amountText}</span>${weekly ?
    `<span class="weekly" title="As of ${format(weekly.observed_at)} · Resets ${format(weekly.resets_at)}">
      <span class="track"><i style="width:${remaining(weekly)}%"></i></span>${remaining(weekly)}% left</span>` :
    `<span class="weekly unavailable">${item.loading && !item.summary ? '…' : 'Unavailable'}</span>`}`;
}

const chartNames = { ...names, claude: 'Claude Code' };
type ChartData = { provider: Provider; values: (number | null)[] };
export function aggregate(rows: Source[], metric: Metric) {
  const data: ChartData[] = [];
  const onlyUpdates = rows.every(r => updatesOnly(r.provider));
  let reporting = 0;
  for (const row of rows) {
    // Transcript mtimes measure a different quantity from tokens or per-day sessions.
    if (!onlyUpdates && updatesOnly(row.provider)) continue;
    const counts = series(row, metric);
    if (counts.every(v => v == null)) continue;
    reporting++;
    const group = data.find(g => g.provider === row.provider);
    if (!group) data.push({ provider: row.provider, values: counts });
    else counts.forEach((v, i) => {
      if (v != null) group.values[i] = (group.values[i] ?? 0) + v;
    });
  }
  const days = week().map(({ date }, i) => {
    const values = data.flatMap(g => {
      const v = g.values[i];
      return v == null ? [] : [{ provider: g.provider, value: v }];
    });
    return { date, values, total: values.length ? sum(values.map(v => v.value)) : null };
  });
  return { data, days, reporting };
}

export function graph(rows: Source[], metric: Metric, mini = false) {
  const loading = rows.some(s => usage(s).loading);
  const failed = rows.filter(s => usage(s).error).length;
  const partial = rows.some(s => usage(s).summary?.partial);
  const one = rows.length === 1 ? rows[0] : undefined;
  const updated = rows.every(r => updatesOnly(r.provider));
  const hasTokens = rows.some(r => amount(r, 'tokens') != null);
  const hasSessions = rows.some(r => (updated || !updatesOnly(r.provider)) && amount(r, 'sessions') != null);
  const mode = !hasTokens || (metric === 'sessions' && hasSessions) ? 'sessions' : 'tokens';
  const { data, days, reporting } = aggregate(rows, mode);
  const counts = days.map(d => d.total ?? 0);
  const total = sum(counts);
  const peak = Math.max(1, ...counts);
  const active = counts.filter(v => v > 0).length;
  const caption = one ? label(one) : 'All profiles';
  const unit = updated ? 'updated' : mode === 'tokens' ? 'est. tokens' : 'session days';
  const description = updated ? 'Conversations by latest update' : mode === 'tokens' ?
    'Local token estimate. Counts may differ across providers.' : 'Sessions active on two days count once on each day.';
  const status = [loading ? 'Updating…' : '', partial ? 'Partial data' : '', failed ? `${failed} unreadable` : ''].filter(Boolean);
  const coverage = one || reporting < rows.length ? '' : ` · ${rows.length} profiles`;
  if (!one && reporting && reporting < rows.length) status.unshift(`${reporting} of ${rows.length} reporting ${updated ? 'updates' : mode}`);
  const toggle = hasTokens && hasSessions ? `<button class="metric" type="button" data-metric="${mini ? 'detail' : 'main'}">Show ${mode === 'tokens' ? 'sessions' : 'tokens'}</button>` : '';
  const bars = days.map(({ date, values, total }, i) => {
    const info = values.map(v => `${chartNames[v.provider]} ${v.value.toLocaleString()}`);
    const hint = `${calendar.format(date)} · ${info.length ? info.join(' · ') : 'No record'}`;
    return `<div class="bin" role="listitem" title="${hint}" aria-label="${hint}">
      <div class="plot"><div class="stack" style="height:${100 * (total ?? 0) / peak}%">
        <b>${total == null ? '—' : barLabel.format(total)}</b>
        ${values.filter(v => v.value > 0).map(v => `<i class="${v.provider}" style="flex:${v.value}"></i>`).join('')}
      </div></div><span>${i === 6 ? 'Today' : weekday.format(date)}</span></div>`;
  }).join('');
  const legend = data.length > 1 ? `<div class="legend">${data.map(g => {
    const value = sum(g.values.map(v => v ?? 0));
    return `<div><i class="${g.provider}"></i>${chartNames[g.provider]}<b title="${value.toLocaleString()}">${short.format(value)}</b></div>`;
  }).join('')}</div>` : '';
  const body = data.length ? `<section class="graph ${mini ? 'mini' : ''}" aria-label="${esc(caption)} over the last seven days">
    <div class="totals">
      ${mini ? '<div class="statname">Last 7 days</div>' : `<div class="statname" title="${esc(caption)}">${esc(caption)}</div>`}
      <div class="big" title="${total.toLocaleString()} · ${description}">${short.format(total)} <span>${unit}</span></div>
      <div class="count">${active} active day${active === 1 ? '' : 's'}${coverage}</div>
      ${legend}
    </div><div class="hist" role="list" aria-label="${description}">${bars}</div></section>` :
    `<div class="chartblank"><h3>${loading ? 'Reading local activity…' : failed ? 'Couldn’t read local activity' : updated ? 'No updates in the last 7 days' : 'No recent activity recorded'}</h3></div>`;
  return body + (status.length || toggle ? `<div class="source-note"><span>${status.join(' · ')}</span>${toggle}</div>` : '');
}

const notes = {
  claude: 'Activity counts Claude Code only. Limits can include other Claude apps.',
  codex: 'Local estimates can include multiple sign-ins.',
  antigravity: 'Each conversation counts on its latest update day. Check Settings → Usage in Antigravity for quotas.',
  cursor: 'Grok Build (Cursor) conversations count on their latest update day. See the Grok Build dashboard for account usage.',
  grok: 'Local Grok Build terminal activity. Use /usage in Grok Build for credit usage.',
};

export function limits(source: Source) {
  const windows = live(source);
  const history = usage(source).summary?.history;
  const latest = history ? new Date(history.latest + 'T12:00:00').toLocaleDateString(undefined, {month:'short', day:'numeric', year:'numeric'}) : undefined;
  const entry = usage(source);
  const fallback = entry.loading ? 'Checking local snapshots…' :
    entry.error ? 'Couldn’t read the local usage report.' :
    source.provider === 'claude' ? 'No current Claude Code limit report. A new reporting session can supply one after a response.' :
    source.provider === 'codex' ? 'No current Codex limit report. Check Settings → Usage in ChatGPT.' :
    'No current local snapshot.';
  return `<div class="details">
    ${history ? `<div class="history"><h3>${history.conversations.toLocaleString()} local conversations</h3><p>Last updated ${latest}</p></div>` : ''}
    <h3>Usage limits</h3>
    ${windows.length ? `<div class="limit-grid">${windows.map(l => {
      const pct = remaining(l);
      const used = Math.round((100 - pct) * 10) / 10;
      const name = l.minutes === 10080 ? 'Weekly' : l.minutes % 60 === 0 ? `${l.minutes / 60} hours` : `${l.minutes} min`;
      return `<section class="window-limit">
        <div><span>${name}</span><span class="percentages">${used}% used · <strong>${pct}% left</strong></span></div>
        <meter aria-label="${name} remaining" min="0" max="100" value="${pct}"></meter>
        <p>Resets ${timestamp(l.resets_at)}<span class="as-of">Reported ${timestamp(l.observed_at)}</span></p>
      </section>`;
    }).join('')}</div>` : `<p>${fallback}</p>`}
    <p>${notes[source.provider]}</p>
  </div>`;
}
