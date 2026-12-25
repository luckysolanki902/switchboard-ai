import { bindUsageActions, usageActions } from './usage-actions';
import {
  differentDay, esc, graph, isExtra, label, limits, limitSignature, names, needsRefresh, refreshClaudeLimits, rowStats, syncUsage,
  type Metric, type Source,
} from './usage';

type Controls = {
  avatar: (source: Source) => string;
  icon: (key: 'close' | 'search' | 'chevron') => string;
  open: (source: Source) => string;
  select: (source?: Source) => void;
};

const find = <T extends HTMLElement = HTMLElement>(selector: string) => document.querySelector<T>(selector)!;

export class Dashboard {
  private rows: Source[] = [];
  private selected?: Source;
  private mainMetric: Metric = 'tokens';
  private detailMetric: Metric = 'tokens';
  private wide = matchMedia('(min-width: 1180px)');
  private signature = '';

  constructor(private controls: Controls) {
    bindUsageActions(() => this.rows, this.paint);
    this.wide.addEventListener('change', () => this.draw());
    const observer = new ResizeObserver(() => this.fit());
    observer.observe(find('#app'));
    document.addEventListener('click', event => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (!target.closest('.picker')) this.closePicker();
      const button = target.closest<HTMLButtonElement>('button');
      if (!button || !this.rows.length) return;
      if (button.dataset.pick != null) {
        this.select(button.dataset.pick, event.detail === 0);
      } else if (button.matches('.choose')) this.togglePicker();
      else if (button.dataset.metric) {
        const key = button.dataset.metric === 'detail' ? 'detailMetric' : 'mainMetric';
        this[key] = this[key] === 'tokens' ? 'sessions' : 'tokens';
        this.paint();
        find(`[data-metric="${button.dataset.metric}"]`)?.focus();
      }
    });
    document.addEventListener('keydown', event => {
      if (!this.rows.length || find('dialog[open], details[open]')) return;
      if (event.key === 'Escape') {
        if (find('.drop:not([hidden])')) {
          this.closePicker();
          find('.choose').focus();
        } else if (this.selected && !(event.target instanceof HTMLInputElement)) this.select('', true);
      }
      if (event.key === 'Enter' && event.target === find('#find-profile')) {
        event.preventDefault();
        find('.options button:not([hidden])')?.click();
      }
    });
    const resume = () => {
      if (!this.rows.length || document.hidden) return;
      if (needsRefresh()) this.reload();
      else {
        this.checkLimits();
        void refreshClaudeLimits(this.rows, this.paint);
      }
    };
    window.addEventListener('focus', resume);
    document.addEventListener('visibilitychange', resume);
    window.setInterval(() => {
      if (document.hidden || !this.rows.length) return;
      if (differentDay() || (document.hasFocus() && needsRefresh())) this.reload();
      else this.checkLimits();
    }, 30000);
    window.setInterval(() => {
      if (!document.hidden && this.rows.length) void refreshClaudeLimits(this.rows, this.paint);
    }, 15000);
  }

  private checkLimits() {
    if (this.signature !== limitSignature(this.rows)) this.paint();
  }

  private reload() {
    syncUsage(this.rows, true, this.paint);
    this.paint();
  }

  mount(rows: Source[], selected: string, refresh: boolean) {
    this.rows = rows;
    this.selected = rows.find(s => s.key === selected);
    if (!rows.length) this.mainMetric = this.detailMetric = 'tokens';
    syncUsage(rows, refresh, this.paint);
    this.draw();
  }

  private get dock() {
    return Boolean(this.selected && this.wide.matches);
  }

  private select(key: string, keyboard: boolean) {
    this.selected = this.rows.find(s => s.key === key);
    this.controls.select(this.selected);
    this.mainMetric = this.detailMetric = 'tokens';
    this.draw();
    if (!this.dock) find('.content').scrollTop = 0;
    if (keyboard) {
      const next = this.dock ? find('#inspector .icon-button') :
        find('.scope > .tabs:not([hidden]) [aria-pressed=true], .picker:not([hidden]) .choose');
      next?.focus();
    }
  }

  private scope() {
    const { avatar, icon } = this.controls;
    const active = this.selected;
    const tab = (s?: Source) => {
      const duplicate = s && this.rows.some(r => s.key !== r.key && r.name === s.name);
      const title = s ? esc(label(s)) : 'All profiles';
      return `<button data-pick="${s?.key ?? ''}" aria-pressed="${active?.key === s?.key}"
        title="${title}" aria-label="${title}">${s ? avatar(s) + (duplicate ? title : esc(s.name)) : 'All'}</button>`;
    };
    return `<div class="scope"><div class="tabs">${tab()}${this.rows.map(tab).join('')}</div>
      <div class="picker" hidden><div class="tabs">${tab()}</div>
        <button class="choose" aria-expanded="false" aria-controls="profile-picker">
          ${active ? avatar(active) : ''}<span>${active ? esc(label(active)) : 'Choose profile'}</span>${icon('chevron')}
        </button>
        <div class="drop" id="profile-picker" hidden>
          <label class="search">${icon('search')}<input id="find-profile" placeholder="Find a profile" aria-label="Find a profile"></label>
          <div class="options">${this.rows.map(s => `<button data-pick="${s.key}" aria-pressed="${active === s}" title="${esc(label(s))}">
            ${avatar(s)}<span>${esc(label(s))}</span>${s === active ? '✓' : ''}</button>`).join('')}
            <p class="nothing" hidden>No results</p></div>
        </div>
      </div><span class="period">Last 7 days</span>
    </div>`;
  }

  fit() {
    const strip = find('.scope > .tabs');
    if (!strip) return;
    const picker = find('.picker');
    const wasPicker = !picker.hidden;
    strip.hidden = false;
    strip.classList.remove('compact');
    const period = find('.period');
    period.textContent = 'Last 7 days';
    const fits = () => strip.scrollWidth + period.offsetWidth + 18 <= find('.scope').clientWidth;
    if (!fits()) strip.classList.add('compact');
    if (!fits() && this.rows.length <= 5) period.textContent = '7d';
    strip.hidden = this.rows.length > 5 || !fits();
    picker.hidden = !strip.hidden;
    if (!picker.hidden) period.textContent = 'Last 7 days';
    if (wasPicker && picker.hidden) this.closePicker();
  }

  private closePicker() {
    const panel = find('.drop');
    if (!panel) return;
    panel.hidden = true;
    find('.choose').setAttribute('aria-expanded', 'false');
  }

  private togglePicker() {
    if (!find('.drop').hidden) return this.closePicker();
    find('.drop').hidden = false;
    find('.choose').setAttribute('aria-expanded', 'true');
    const input = find<HTMLInputElement>('#find-profile');
    const filter = () => {
      const query = input.value.trim().toLowerCase();
      let count = 0;
      document.querySelectorAll<HTMLElement>('.options button').forEach(b => {
        b.hidden = !(b.title + (b.dataset.pick === 'cursor' ? ' Cursor' : '')).toLowerCase().includes(query);
        if (!b.hidden) count++;
      });
      find('.nothing').hidden = count > 0;
    };
    input.oninput = filter;
    input.value = '';
    filter();
    input.focus();
  }

  private draw() {
    if (!this.rows.length) return;
    const { avatar, icon, open } = this.controls;
    const s = this.selected;
    find('#usage').innerHTML = `${this.scope()}<div class="activity"></div>`;
    const pane = find('#inspector');
    pane.hidden = !this.dock;
    pane.innerHTML = this.dock && s ? `<header class="detail-heading" data-tauri-drag-region="deep">
      <h2 data-tauri-drag-region="deep">Profile activity</h2><button class="icon-button" data-pick="" aria-label="Close details" title="Close details">${icon('close')}</button>
      </header><div class="pane-content">
      <div class="identity">${avatar(s)}<div><h2 title="${esc(s.name)}">${esc(s.name)}</h2>
      <p>${isExtra(s.provider) ? 'Terminal sessions' : s.name === names[s.provider] ? 'Local conversations' : names[s.provider]}</p></div></div>
      <div id="detail-body"></div>${open(s)}</div>` : '';
    document.querySelectorAll<HTMLElement>('.profile-row[data-key]').forEach(row => {
      row.setAttribute('aria-current', String(row.dataset.key === s?.key));
    });
    this.fit();
    this.paint();
  }

  private paint = () => {
    if (!this.rows.length || !find('.activity')) return;
    const s = this.selected;
    const inline = s && !this.dock ? s : this.rows.length === 1 && !s ? this.rows[0] : undefined;
    const primary = inline ? [inline] : this.rows;
    this.signature = limitSignature(this.rows);
    find('.activity').innerHTML = graph(primary, this.mainMetric) + (inline ? limits(inline) + usageActions(inline) : '');
    if (this.dock && s) find('#detail-body').innerHTML = graph([s], this.detailMetric, true) + limits(s) + usageActions(s);
    for (const source of this.rows) {
      const stats = find(`[data-key="${source.key}"] .row-stats`);
      if (stats) stats.innerHTML = rowStats(source);
    }
  };
}
