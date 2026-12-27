import { esc, isExtra, label, names, type AppProvider as Provider, type Provider as SourceProvider, type Source } from './usage';
import { Dashboard } from './dashboard';
import { loadDates } from './usage-actions';
import { openHistory } from './history';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import './style.css';
import claudeMark from './assets/claude-normalized.svg?raw';
import openaiMark from './assets/openai-normalized.svg?raw';
import antigravityMark from './assets/antigravity-google-logo.png?url';
import cursorLight from './assets/CUBE_2D_LIGHT.svg?url&no-inline';
import cursorDark from './assets/CUBE_2D_DARK.svg?url&no-inline';
import './dashboard.css';
import './profile.css';

type Profile = {
  id: string;
  name: string;
  provider: Provider;
  color: string;
  hidden: boolean;
  archived: boolean;
};

type Availability = 'detected' | 'unavailable' | 'installed_unsupported';
type View = 'active' | 'hidden' | 'removed';
type AppLabel = { name: string; color: string };
type AppLabels = Partial<Record<Provider, AppLabel>>;
type InstalledApp = { provider: Provider; status: Availability; original_icon?: string };

const app = document.querySelector<HTMLDivElement>('#app')!;
let localSources: SourceProvider[] = [];
let activityEnabled = false;
let preferenceError = false;
const providers: Provider[] = ['codex', 'claude', 'antigravity', 'cursor'];
const isApp = (p?: string): p is Provider => providers.some(id => id === p);
const creatable = () => providers.filter(p => installed.some(i => i.provider === p && i.status === 'detected'));
const defaultName = (p: Provider) => p === 'antigravity' || p === 'cursor' ? names[p] : 'Main';
const defaultColor = { codex: '#168b80', claude: '#bc684e', cursor: '#424650', antigravity: '#4285f4' };
// Mid-tone swatches keep the mark and the selection ring visible in both themes.
const palette = [
  ['Blue', '#3378e5'], ['Indigo', '#6570df'], ['Violet', '#9160df'], ['Rose', '#d54887'],
  ['Red', '#d84e48'], ['Orange', '#df6b31'], ['Amber', '#bd800c'], ['Green', '#2c9156'],
  ['Teal', '#128887'], ['Sky', '#2088bb'],
] as const;
function ink(hex: string) {
  const [r, g, b] = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
  return 299*r + 587*g + 114*b >= 164000 ? '#202020' : '#ffffff';
}

let profiles: Profile[] = [];
let view: View = 'active';
let removed: Profile | undefined;
let loading = true;
let loadError: string | undefined;
let busy = false;
let appLabels: AppLabels = {};
let installed: InstalledApp[] = [];
let detectionFailed = false;
let loginEnabled: boolean | null = null;
let menuRefreshPending = false;
let menuRefreshing = false;

function el<T extends HTMLElement>(selector: string) {
  return app.querySelector<T>(selector)!;
}

const marks = {
  claude: claudeMark,
  codex: openaiMark,
  cursor: '<span class="editor-mark cursor-mark"></span>',
  antigravity: '<span class="editor-mark antigravity-mark"></span>',
};

function profileAvatar(provider: SourceProvider, color: string) {
  if (isExtra(provider)) return '<span class="avatar external grok" aria-hidden="true">G</span>';
  const original = color === 'original';
  if (original && (provider === 'cursor' || provider === 'antigravity')) {
    const dark = provider === 'cursor' ? `<source media="(prefers-color-scheme: dark)" srcset="${esc(cursorDark)}">` : '';
    const asset = provider === 'cursor' ? cursorLight : antigravityMark;
    return `<picture class="avatar editor-badge" aria-hidden="true">${dark}<img src="${esc(asset)}" alt=""></picture>`;
  }
  const source = original ? installed.find(app => app.provider === provider)?.original_icon : undefined;
  if (source) {
    return `<span class="avatar avatar-original" aria-hidden="true"><img src="${esc(source)}" alt=""></span>`;
  }
  const tint = original ? defaultColor[provider] : color;
  return `<span class="avatar" style="--profile:${esc(tint)};color:${ink(tint)}" aria-hidden="true">${marks[provider]}</span>`;
}
const icons = {
  plus: '<path d="M5 12h14M12 5v14"/>',
  arrow: '<path d="M6 18 18 6M7 6h11v11"/>',
  menu: '<path stroke-width="3" d="M5 12h.1M12 12h.1M19 12h.1"/>',
  close: '<path d="m6 6 12 12M6 18 18 6"/>',
  edit: '<path d="M14.2 5.8 18.2 9.8M4 20l4.5-1 11-11a2.8 2.8 0 0 0-4-4l-11 11L4 20Z"/>',
  refresh: '<path d="M20 10a8 8 0 1 0-.8 6M20 4v6h-6"/>',
  sidebar: '<rect x="2.5" y="4" width="19" height="16" rx="3.5"/><path d="M9 4v16"/>',
  home: '<path d="M3 10.6c0-.6.28-1.18.75-1.56l7-5.63a2 2 0 0 1 2.5 0l7 5.63c.47.38.75.96.75 1.56V19a2 2 0 0 1-2 2h-4.4v-6.2a1 1 0 0 0-1-1h-3.2a1 1 0 0 0-1 1V21H5a2 2 0 0 1-2-2Z"/>',
  hidden: '<path d="M3 3l18 18M9.9 5.3Q17 4 22 12a14 14 0 0 1-3 4M6 6.8A16 16 0 0 0 2 12q6 9.5 14.4 5.8M10 10a3 3 0 0 0 4 4"/>',
  show: '<path d="M2 12q10-15 20 0-10 15-20 0Z"/><circle cx="12" cy="12" r="3"/>',
  archive: '<rect x="2.5" y="4" width="19" height="4.5" rx="1.5"/><path d="M4.5 9v9a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2V9m-10 4h5"/>',
  history: '<path d="M3 4v6h6M3 10a9 9 0 1 1 1 6m8-9v5l3 2"/>',
  help: '<circle cx="12" cy="12" r="9.25"/><path d="M9.3 9a2.75 2.75 0 1 1 4.1 2.4c-.9.55-1.4 1-1.4 2.1M12 17h.01"/>',
  search: '<circle cx="10.5" cy="10.5" r="7"/><path d="m16 16 5 5"/>',
  chevron: '<path d="m6 9 6 6 6-6"/>',
  power: '<path d="M12 2v10M6.3 5.8a9 9 0 1 0 11.4 0"/>',
  chart: '<path d="M4 19v-7m5 7V5m6 14V9m5 10V3"/>',
  shortcut: '<path d="M4 18c2-7 6-9 11-9V4l7 7-7 7v-5c-5 0-8 2-11 5Z"/>',
};
type IconName = keyof typeof icons;
const icon = (name: IconName) =>
  `<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round">${icons[name]}</svg>`;

const mac = navigator.platform.startsWith('Mac');
document.documentElement.classList.toggle('mac', mac);
const drag = mac ? 'data-tauri-drag-region="deep"' : '';
let filter: SourceProvider | undefined;
let selected = '';
let collapsed = false;
let query = '';
const navItems = [
  ['active', 'Home', 'home'],
  ['hidden', 'Hidden', 'hidden'],
  ['removed', 'Archive', 'archive'],
] as const;

function avatar(s: Source) {
  const color = isExtra(s.provider) ? 'original' : profiles.find(p => p.id === s.id)?.color ?? appLabels[s.provider]?.color ?? 'original';
  return profileAvatar(s.provider, color);
}

function canLaunch(s: Source) {
  if (isExtra(s.provider)) return false;
  const status = installed.find(i => i.provider === s.provider)?.status;
  return status === 'detected' || (!s.id && status === 'installed_unsupported');
}

function openButton(s: Source) {
  if (!canLaunch(s)) return '';
  const action = s.id ? `data-action="open" data-id="${s.id}"` : `data-open-existing="${s.provider}"`;
  return `<button class="button launch" ${action} aria-label="Open ${esc(label(s))}">Open ${icon('arrow')}</button>`;
}

const dashboard = new Dashboard({
  avatar, icon, open: openButton,
  select(source) {
    selected = source?.key ?? '';
    const button = el<HTMLButtonElement>('.new-profile');
    if (button && source && installed.some(item => item.provider === source.provider && item.status === 'detected')) {
      button.dataset.add = source.provider;
    }
  },
});

function profileRow(source: Source, profile?: Profile) {
  const {id, name, provider, key} = source;
  const subtitle = isExtra(provider) ? 'Terminal sessions' : name === names[provider] && !profile ? 'Local conversations' :
    [names[provider], !profile ? 'Existing app' : profile.archived ? 'Archived' : profile.hidden ? 'Hidden' : ''].filter(Boolean).join(' · ');
  const inspect = view === 'active' && activityEnabled;
  const info = `${avatar(source)}<div><h3 title="${esc(name)}">${esc(name)}</h3><p>${subtitle}</p></div>`;
  return `<article class="profile-row" data-key="${key}" data-match="${esc((name + ' ' + names[provider] + (provider === 'cursor' ? ' Cursor' : '')).toLowerCase())}">
    ${inspect ? `<button class="profile-info" data-pick="${key}" aria-label="View activity for ${esc(label(source))}">
      ${info}<span class="row-stats"></span></button>` : `<div class="profile-info">${info}</div>`}
    ${profile?.archived ? `<button class="button secondary" data-action="restore" data-id="${id}" aria-label="Restore ${esc(name)}">Restore</button>` :
      openButton(source) || '<span class="read-only">Local only</span>'}
    ${isExtra(provider) ? '<span class="end-space"></span>' : ''}
    ${profile ? `<details class="manage-menu">
      <summary aria-label="Manage ${esc(name)}" title="Manage profile">${icon('menu')}</summary>
      <div class="menu-panel">
        <button data-action="edit" data-id="${id}">${icon('edit')} Edit profile</button>
        ${supportsHistory(profile) ? `<button data-action="history" data-id="${id}" aria-haspopup="dialog">${icon('history')} Session history…</button>` : ''}
        ${canLaunch(source) ? `<button data-action="shortcut" data-id="${id}">${icon('shortcut')} Create shortcut</button>` : ''}
        <button data-action="hide" data-id="${id}">${icon(profile.hidden ? 'show' : 'hidden')} ${profile.hidden ? 'Show' : 'Hide'} profile</button>
        <button data-action="remove" data-id="${id}">${icon('archive')} Archive profile</button>
      </div>
    </details>` : isExtra(provider) ? '' :
    `<button class="icon-button edit" data-desktop="${provider}" aria-label="Edit existing ${names[provider]} profile" title="Edit profile">${icon('edit')}</button>`}
  </article>`;
}

function supportsHistory(profile: Profile) {
  return mac && profile.provider === 'claude' && !profile.hidden && !profile.archived;
}

function sourcesFor(provider: SourceProvider, target: View): Source[] {
  if (isExtra(provider)) {
    return target === 'active' && localSources.includes(provider)
      ? [{ key: provider, provider, name: names[provider], id: null }] : [];
  }
  const result: Source[] = [];
  const app = installed.find(item => item.provider === provider);
  if (target === 'active' && ((app && app.status !== 'unavailable') || localSources.includes(provider))) {
    result.push({ key: provider, id: null, provider, name: appLabels[provider]?.name ?? defaultName(provider) });
  }
  for (const p of profiles) {
    if (p.provider !== provider || (target === 'removed' ? !p.archived : p.archived || p.hidden !== (target === 'hidden'))) continue;
    result.push({ key: p.id, id: p.id, provider, name: p.name });
  }
  return result;
}

const availableProviders = (): SourceProvider[] => [...new Set<SourceProvider>([
  ...providers.filter(p => installed.some(a => a.provider === p && a.status !== 'unavailable') || profiles.some(row => row.provider === p)),
  ...localSources,
])];

const sidebarToggle = () => `<button class="icon-button sidebar-toggle" aria-expanded="${!collapsed}" aria-label="Toggle sidebar" title="Toggle sidebar">${icon('sidebar')}</button>`;

function sidebar() {
  const counts = { hidden: profiles.filter(p => p.hidden && !p.archived).length, removed: profiles.filter(p => p.archived).length };
  return `<aside class="sidebar">
    <div class="sidebar-header" ${drag}>${sidebarToggle()}</div>
    <nav aria-label="Workspace">
      ${navItems.map(([target, name, glyph]) => `<button class="nav-item" data-view="${target}" aria-pressed="${view === target && !filter}">
        ${icon(glyph)}${name}${target !== 'active' && counts[target] ? `<span>${counts[target]}</span>` : ''}
      </button>`).join('')}
      <h2>Apps</h2>
      ${availableProviders().map(provider => {
        const count = sourcesFor(provider, 'active').length;
        return `<button class="nav-item app-filter" data-filter="${provider}" aria-pressed="${filter === provider}">
          ${profileAvatar(provider, 'original')}${names[provider]}${count ? `<span>${count}</span>` : ''}
        </button>`;
      }).join('')}
    </nav>
    <footer>
      ${mac ? `<button class="login-control" data-troubleshoot aria-haspopup="dialog" ${loading ? 'disabled' : ''}>${icon('help')} Troubleshooting</button>` : ''}
      <button class="login-control" id="activity-toggle" role="switch" aria-checked="${activityEnabled}" title="Read local usage records for visible profiles" ${loading ? 'disabled' : ''}>${icon('chart')} Local activity<span class="login-track"></span></button>
      ${loginEnabled === null ? '' : `<button class="login-control" id="login-toggle" role="switch" aria-checked="${loginEnabled}">${icon('power')} Open at Login<span class="login-track"></span></button>`}
    </footer>
  </aside>`;
}

function emptyState() {
  if (view === 'hidden') return `<div class="empty">${icon('hidden')}<h2>No hidden profiles</h2><p>Profiles you hide will appear here.</p></div>`;
  if (view === 'removed') return `<div class="empty">${icon('archive')}<h2>No archived profiles</h2><p>Archived profiles keep their local data and can be restored here.</p></div>`;
  return `<div class="empty">${icon('home')}<h2>${detectionFailed ? 'Couldn’t check installed apps' : filter ? `${names[filter]} isn’t installed` : 'No desktop apps detected'}</h2>
    <p>${detectionFailed ? 'Try checking again.' : `Install ${filter ? names[filter] : 'Codex or Claude Desktop'} to add a profile.`}</p>
    <button class="button secondary" id="retry">Check again</button></div>`;
}

function activitySection() {
  if (activityEnabled) return '<section id="usage" aria-label="Local activity"></section>';
  return `<section class="disabled-activity"><div><h3>${preferenceError ? 'Couldn’t read your activity preference' : 'Local activity is off'}</h3>
    <p>Read usage events and timestamps from local session files for visible profiles. Only totals and available limits appear here. Turn this off anytime.</p></div>
    <button class="button secondary" id="enable-activity">Enable</button></section>`;
}

function searchRows() {
  let matches = 0;
  app.querySelectorAll<HTMLElement>('.profile-row').forEach(row => {
    row.hidden = !row.dataset.match?.includes(query.trim().toLowerCase());
    if (!row.hidden) matches++;
  });
  const feedback = el<HTMLElement>('#no-results');
  if (feedback) feedback.hidden = matches > 0;
}

function render(refresh = false) {
  const title = filter ? names[filter] : navItems.find(([target]) => target === view)![1];
  const rows = (filter ? [filter] : availableProviders()).flatMap(p => sourcesFor(p, view));
  const showStats = activityEnabled && view === 'active' && !loading && !loadError && rows.length > 0;
  if (!showStats || !rows.some(s => s.key === selected)) selected = '';
  const available = creatable();
  const canAdd = available.find(p => p === filter || rows.find(row => row.key === selected)?.provider === p) ?? available[0];
  const oldScroll = el<HTMLElement>('.content')?.scrollTop ?? 0;
  app.classList.toggle('collapsed', collapsed);
  app.innerHTML = `${sidebar()}
    <div class="surface"><main class="workspace">
      <header class="toolbar" ${drag}>
        ${sidebarToggle()}
        <h1 ${drag}><span class="mark" aria-hidden="true"><i></i><i></i><i></i><i></i></span>Switchboard AI${!filter && view === 'active' ? '' : `<span class="section-title">${title}</span>`}</h1>
        ${mac ? `<button class="icon-button" data-troubleshoot aria-haspopup="dialog" aria-label="Troubleshooting" title="Troubleshooting" ${loading ? 'disabled' : ''}>${icon('help')}</button>` : ''}
        <button id="refresh-apps" class="icon-button" aria-label="Refresh apps and usage" title="Refresh apps and usage" ${loading ? 'disabled' : ''}>${icon('refresh')}</button>
        ${view === 'active' && canAdd ? `<button class="button primary new-profile" data-add="${canAdd}" title="New profile">${icon('plus')} New profile</button>` : ''}
      </header>
      <div class="content"><div class="content-inner">
        ${loading ? '<p class="empty" role="status">Loading profiles…</p>' : loadError ?
        `<div class="empty"><h2>Could not load profiles</h2><p>${esc(loadError)}</p><button class="button primary" id="retry">Try again</button></div>` :
        !rows.length ? emptyState() : `
          ${view === 'active' ? activitySection() : ''}
          <section class="profiles${showStats ? ' with-stats' : ''}">
            <div class="list-heading">
              <h2>${view === 'active' ? 'Profiles' : view === 'hidden' ? 'Hidden profiles' : 'Archived profiles'}</h2>
              ${showStats ? '<span class="coltotal">7d activity</span><span class="colweekly">Weekly limit</span>' : ''}
              <button id="show-search" class="icon-button" title="Search profiles" aria-label="Search profiles" aria-expanded="${!!query}">${icon('search')}</button>
            </div>
            <label class="search query" ${query ? '' : 'hidden'}>${icon('search')}<input type="search" placeholder="Search profiles" aria-label="Search profiles" value="${esc(query)}"></label>
            ${view === 'removed' ? '<p class="hint">Archiving keeps local data. It doesn’t sign you out.</p>' : ''}
            ${filter && installed.some(i => i.provider === filter && i.status === 'installed_unsupported') ? '<p class="hint">Additional profiles are unavailable for this app.</p>' : ''}
            <div class="profile-list">${rows.map(s => profileRow(s, profiles.find(p => p.id === s.id))).join('')}</div>
            <p id="no-results" class="empty" hidden>No matching profiles</p>
          </section>`}
      </div></div>
    </main>
    <aside id="inspector" aria-label="Profile activity" hidden></aside></div>
    ${removed ? `<div class="toast" role="status"><span>${esc(removed.name)} archived</span><button id="undo" data-action="restore" data-id="${removed.id}">Undo</button><button aria-label="Dismiss" id="dismiss">${icon('close')}</button></div>` : ''}
    <dialog id="editor" aria-labelledby="editor-title"></dialog>
    <dialog id="error-dialog" aria-labelledby="error-title" aria-describedby="error-message">
      <h2 id="error-title">Couldn’t complete that action</h2>
      <p id="error-message"></p>
      <div class="form-actions"><button id="error-close" class="button primary">Close</button></div>
    </dialog>`;
  dashboard.mount(showStats ? rows : [], selected, refresh);
  const search = el<HTMLInputElement>('.query input');
  const searchButton = el<HTMLButtonElement>('#show-search');
  if (search) {
    search.oninput = () => { query = search.value; searchRows(); };
    searchButton.onclick = () => {
      const field = el('.query');
      field.hidden = !field.hidden;
      searchButton.setAttribute('aria-expanded', String(!field.hidden));
      if (field.hidden) { search.value = query = ''; searchRows(); searchButton.focus(); }
      else search.focus();
    };
    search.onkeydown = e => { if (e.key === 'Escape') { e.preventDefault(); searchButton.click(); } };
    searchRows();
  }
  el<HTMLElement>('.content').scrollTop = oldScroll;
  app.querySelectorAll<HTMLButtonElement>('[data-troubleshoot]').forEach(button => {
    button.onclick = () => {
      if (busy) return;
      const options = profiles.filter(supportsHistory);
      openHistory(app, options, selected, async () => {
        await flushMenuProfiles();
        el<HTMLButtonElement>(collapsed ? '.toolbar [data-troubleshoot]' : '.sidebar [data-troubleshoot]')?.focus();
      }, true);
    };
  });
  app.querySelectorAll<HTMLButtonElement>('#activity-toggle, #enable-activity').forEach(button => {
    button.onclick = () => void operate(button, async () => {
      activityEnabled = await invoke<boolean>('set_activity_enabled', { enabled: !activityEnabled });
      preferenceError = false;
      render();
      el('#activity-toggle').focus();
    });
  });
  app.querySelectorAll<HTMLButtonElement>('.sidebar-toggle').forEach(button => {
    button.onclick = () => {
      collapsed = !collapsed;
      app.classList.toggle('collapsed', collapsed);
      dashboard.fit();
      app.querySelectorAll('.sidebar-toggle').forEach(el => el.setAttribute('aria-expanded', String(!collapsed)));
      el<HTMLButtonElement>(collapsed ? '.toolbar .sidebar-toggle' : '.sidebar .sidebar-toggle').focus();
    };
  });
  app.querySelectorAll<HTMLDetailsElement>('.manage-menu').forEach(menu => {
    menu.ontoggle = () => {
      if (!menu.open) return;
      const rect = menu.getBoundingClientRect();
      const bounds = el('.content').getBoundingClientRect();
      const spaceBelow = bounds.bottom - rect.bottom;
      const needed = menu.querySelector<HTMLElement>('.menu-panel')!.offsetHeight + 8;
      menu.classList.toggle('above', spaceBelow < needed && rect.top - bounds.top > spaceBelow);
    };
  });

  el<HTMLButtonElement>('#refresh-apps').onclick = () => {
    const button = el<HTMLButtonElement>('#refresh-apps');
    void operate(button, async () => {
      await Promise.all([checkInstalledApps(), loadDates()]);
      render(true);
      el<HTMLButtonElement>('#refresh-apps').focus();
    });
  };
  el<HTMLButtonElement>('#retry')?.addEventListener('click', () => void loadProfiles());
  el<HTMLButtonElement>('#dismiss')?.addEventListener('click', () => {
    removed = undefined;
    render();
  });
  const login = el<HTMLButtonElement>('#login-toggle');
  if (login) login.onclick = () => {
    void operate(login, async () => {
      updateLoginPreference(await invoke<boolean>('set_login_enabled', { enabled: !loginEnabled }));
    });
  };
  el<HTMLButtonElement>('#error-close').onclick = () => el<HTMLDialogElement>('#error-dialog').close();
}

function showError(error: unknown) {
  el('#error-message').textContent = String(error);
  const dialog = el<HTMLDialogElement>('#error-dialog');
  if (!dialog.open) dialog.showModal();
}

async function operate(button: HTMLButtonElement, work: () => Promise<void>) {
  if (busy) return;
  busy = true;
  // Keep the focused control in the tab order while blocking repeated action requests.
  button.setAttribute('aria-busy', 'true');
  button.setAttribute('aria-disabled', 'true');
  try {
    await work();
  } catch (error) {
    showError(error);
  } finally {
    busy = false;
    button.removeAttribute('aria-busy');
    button.removeAttribute('aria-disabled');
    flushMenuProfiles();
  }
}

async function loadProfiles() {
  loading = true;
  loadError = undefined;
  render();
  try {
    [profiles, appLabels, loginEnabled, activityEnabled] = await Promise.all([
      invoke<Profile[]>('list_profiles'),
      invoke<AppLabels>('app_labels'),
      invoke<boolean | null>('login_enabled').catch(() => null),
      invoke<boolean>('activity_enabled').catch(() => { preferenceError = true; return false; }),
      checkInstalledApps(),
      loadDates(),
    ]);
  } catch (error) {
    loadError = String(error);
  } finally {
    loading = false;
    render();
  }
}

app.addEventListener('click', event => {
  if (!(event.target instanceof Element)) return;
  const button = event.target.closest<HTMLButtonElement>('button[data-view], button[data-filter], button[data-action], button[data-add], button[data-desktop], button[data-open-existing]');
  if (!button || busy) return;

  if (button.dataset.view || button.dataset.filter) {
    view = (button.dataset.view ?? 'active') as View;
    filter = button.dataset.filter as SourceProvider | undefined;
    selected = '';
    query = '';
    render();
    el<HTMLElement>('.content').scrollTop = 0;
    el<HTMLButtonElement>('nav button[aria-pressed="true"]').focus();
    return;
  }
  const existing = button.dataset.openExisting;
  if (isApp(existing)) {
    void operate(button, () => invoke<void>('launch_existing_app', { provider: existing }));
    return;
  }
  const provider = button.dataset.add || button.dataset.desktop;
  if (isApp(provider)) {
    openEditor(provider, undefined, Boolean(button.dataset.desktop));
    return;
  }
  const profile = profiles.find(item => item.id === button.dataset.id);
  if (!profile) return;
  const action = button.dataset.action;
  if (action === 'edit') {
    button.closest('details')?.removeAttribute('open');
    openEditor(profile.provider, profile);
  } else if (action === 'history' && supportsHistory(profile)) {
    button.closest('details')?.removeAttribute('open');
    openHistory(app, [profile], profile.id, async () => {
      await flushMenuProfiles();
      const summary = el<HTMLElement>(`.profile-row[data-key="${CSS.escape(profile.id)}"] summary`);
      (summary ?? el('nav button[aria-pressed="true"]'))?.focus({ preventScroll: true });
    });
  } else if (action === 'open') {
    void operate(button, () => invoke<void>('launch_profile', { id: profile.id }));
  } else {
    void operate(button, async () => {
      const args = { id: profile.id };
      if (action === 'shortcut') {
        await invoke('make_launcher', args);
        button.closest('details')?.removeAttribute('open');
        return;
      }
      if (action === 'restore') {
        profiles = await invoke('restore_profile', args);
        if (removed?.id === profile.id) removed = undefined;
        view = profile.hidden ? 'hidden' : 'active';
        filter = undefined;
        query = '';
      } else if (action === 'hide') {
        profiles = await invoke('set_hidden', { ...args, hidden: !profile.hidden });
      } else if (action === 'remove') {
        profiles = await invoke('remove_profile', args);
        removed = profile;
      }
      await loadDates();
      render();
      focusProfile(profile.id);
    });
  }
});

function focusProfile(id: string) {
  const button = el<HTMLButtonElement>(`.profile-row button[data-id="${id}"]`);
  (button ?? el('nav button[aria-pressed="true"]') ?? el('[data-add]'))?.focus();
}

function nextProfileColor(provider: Provider) {
  const mainColor = appLabels[provider]?.color ?? defaultColor[provider];
  const used = new Set([mainColor.toLowerCase()]);
  for (const profile of profiles) {
    if (profile.provider === provider && !profile.archived) used.add(profile.color.toLowerCase());
  }
  return palette.find(([, color]) => !used.has(color))?.[1] ?? palette[0][1];
}

function setupAppPicker(editor: HTMLDialogElement, choose: (provider: Provider) => void) {
  const picker = editor.querySelector<HTMLElement>('.app-picker')!;
  const toggle = picker.querySelector<HTMLButtonElement>('button.selected-app');
  if (!toggle) return;
  const menu = picker.querySelector<HTMLElement>('[role=listbox]')!;
  const options = Array.from(menu.querySelectorAll<HTMLButtonElement>('[data-choice]'));
  const show = (open: boolean) => {
    menu.hidden = !open;
    toggle.setAttribute('aria-expanded', String(open));
    if (open) menu.querySelector<HTMLElement>('[aria-selected=true]')?.focus();
  };
  toggle.onclick = () => show(menu.hidden);
  toggle.onkeydown = event => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      show(true);
    }
  };
  options.forEach((option, i) => {
    option.onclick = () => {
      const app = option.dataset.choice;
      if (!isApp(app)) return;
      show(false);
      choose(app);
      editor.querySelector<HTMLInputElement>('[name=name]')!.focus();
    };
    option.onkeydown = event => {
      const last = options.length - 1;
      const target = event.key === 'ArrowDown' ? (i + 1) % options.length :
        event.key === 'ArrowUp' ? (i + last) % options.length :
        event.key === 'Home' ? 0 : event.key === 'End' ? last : undefined;
      if (target !== undefined) {
        event.preventDefault();
        options[target].focus();
      }
    };
  });
  picker.onkeydown = event => {
    if (menu.hidden || (event.key !== 'Escape' && event.key !== 'Tab')) return;
    if (event.key === 'Escape') event.preventDefault();
    show(false);
    toggle.focus();
  };
  const dismiss = (event: Event) => {
    if (!menu.hidden && !picker.contains(event.target as Node)) show(false);
  };
  // The dialog is reused, so tie the listeners to this form.
  const form = picker.closest('form')!;
  form.onpointerdown = dismiss;
  form.addEventListener('focusin', dismiss);
}

function openEditor(provider: Provider, profile?: Profile, primary = false) {
  if (busy) return;
  const current = primary ? appLabels[provider] : profile;
  const creating = !profile && !primary;
  const apps = creatable();
  if (creating && !apps.includes(provider)) return;
  let color = current?.color ?? (primary ? 'original' : nextProfileColor(provider));
  const canChoose = creating && apps.length > 1;
  let explicitColor = !creating;
  const title = creating ? 'New profile' : primary ? `Edit ${names[provider]}` : 'Edit profile';
  const editor = el<HTMLDialogElement>('#editor');
  const check = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.4 6.4 12 13 4.5" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/></svg>';
  editor.innerHTML = `<form>
    <div class="dialog-heading">
      <h2 id="editor-title">${title}</h2>
      <button type="button" class="icon-button" aria-label="Close" id="editor-close">${icon('close')}</button>
    </div>
    <div class="profile-field">
      <div class="app-picker">
        ${canChoose ? `<button class="selected-app" type="button" aria-haspopup="listbox" aria-expanded="false" aria-controls="app-options"></button>
          <div id="app-options" role="listbox" aria-label="App" hidden>
            ${apps.map(p => `<button type="button" role="option" tabindex="-1" data-choice="${p}">
              ${profileAvatar(p, 'original')}${names[p]}${check}</button>`).join('')}
          </div>` : '<span class="selected-app"></span>'}
      </div>
      <input type="text" name="name" aria-label="Profile name" placeholder="Profile name" autocomplete="off"
        maxlength="60" required autofocus value="${esc(current?.name ?? (primary ? defaultName(provider) : ''))}">
    </div>
    <fieldset class="color-picker">
      <legend>Icon color</legend>
      <div class="color-grid">
        ${palette.map(([name, hex]) => `<label class="swatch" title="${name}" style="--profile:${hex}">
          <input type="radio" name="color" value="${hex}" aria-label="${name}"><span>${check}</span>
        </label>`).join('')}
      </div>
    </fieldset>
    <p class="app-note"></p>
    <div class="history-warning" hidden>
      <p id="history-hint" role="status"></p>
      <label><input type="checkbox" required disabled aria-describedby="history-hint">Create separate profile</label>
    </div>
    <div class="form-actions">
      <button type="button" class="button secondary" id="editor-cancel">Cancel</button>
      <button type="submit" class="button primary">${creating ? 'Create profile' : 'Save'}</button>
    </div>
  </form>`;

  const form = editor.querySelector('form')!;
  const nameInput = form.querySelector<HTMLInputElement>('input[name=name]')!;
  const warning = form.querySelector<HTMLElement>('.history-warning')!;
  const separate = warning.querySelector('input')!;
  const hint = warning.querySelector('p')!;
  function checkHistory() {
    const key = (value: string) => value.trim().normalize().toLowerCase();
    const name = key(nameInput.value);
    const matches = creating && provider === 'claude' && name
      ? profiles.filter(p => p.provider === 'claude' && key(p.name) === name)
      : [];
    warning.hidden = separate.disabled = !matches.length;
    if (!matches.length) return;
    const locations = new Set(matches.map(p => p.archived ? 'Archive → Restore' : p.hidden ? 'Hidden → Show profile' : 'Home'));
    hint.textContent = `A Claude profile with this name already exists. To keep its history, use ${[...locations].join(' or ')}. A new profile starts with an empty history.`;
  }
  const swatches = form.querySelectorAll<HTMLInputElement>('input[name=color]');
  const selectedApp = el('.selected-app');
  function paintColor() {
    selectedApp.innerHTML = `${profileAvatar(provider, color)}${names[provider]}${canChoose ? icon('chevron') : ''}`;
    // A saved custom color or unframed icon survives a name-only edit.
    swatches.forEach(input => { input.checked = input.value === color.toLowerCase(); });
  }
  function updateApp() {
    form.querySelectorAll<HTMLButtonElement>('[data-choice]').forEach(b => {
      b.setAttribute('aria-selected', String(b.dataset.choice === provider));
    });
    if (canChoose) selectedApp.setAttribute('aria-label', `Choose app, ${names[provider]}`);
    el('.app-note').textContent = primary ? 'These changes appear only in Switchboard.' :
      provider === 'claude' ? 'Choose “Continue with email” and skip “Continue with Google”. After sign-in, check the account and reopen the saved profile for its history.' :
      provider === 'antigravity' ? 'Google sign-in may be shared across Antigravity profiles.' :
      provider === 'cursor' ? 'Grok Build sign-in may be shared across profiles.' :
      'Separate profile folders don’t guarantee separate accounts.';
    separate.checked = false;
    checkHistory();
    paintColor();
  }
  setupAppPicker(editor, choice => {
    provider = choice;
    if (!explicitColor) color = nextProfileColor(provider);
    updateApp();
  });
  swatches.forEach(input => {
    input.onchange = () => {
      explicitColor = true;
      color = input.value;
      paintColor();
    };
  });
  nameInput.oninput = () => {
    nameInput.setCustomValidity('');
    separate.checked = false;
    checkHistory();
  };
  updateApp();
  form.onsubmit = event => {
    event.preventDefault();
    const name = nameInput.value.trim();
    if (!name) {
      nameInput.setCustomValidity('Enter a profile name.');
      nameInput.reportValidity();
      return;
    }
    checkHistory();
    if (!separate.reportValidity()) return;
    const selectedId = profile?.id;
    void operate(form.querySelector('button[type=submit]')!, async () => {
      const details = { provider, name, color };
      if (primary) {
        appLabels = await invoke('save_app_label', details);
        render();
        el<HTMLButtonElement>(`[data-desktop="${provider}"]`)?.focus();
        return;
      }
      const currentIds = new Set(profiles.map(item => item.id));
      profiles = await invoke('save_profile', { ...details, id: selectedId ?? null });
      const savedId = selectedId ?? profiles.find(item => !currentIds.has(item.id))?.id;
      if (!selectedId) { view = 'active'; query = ''; selected = savedId ?? ''; if (filter && filter !== provider) filter = undefined; }
      render();
      if (savedId) focusProfile(savedId);
    });
  };
  const close = () => { if (!busy) editor.close(); };
  editor.oncancel = event => {
    event.preventDefault();
    close();
  };
  el<HTMLButtonElement>('#editor-cancel').onclick = close;
  el<HTMLButtonElement>('#editor-close').onclick = close;
  editor.onclose = () => void flushMenuProfiles();
  if (!editor.open) editor.showModal();
}

async function checkInstalledApps() {
  try {
    [installed, localSources] = await Promise.all([
      invoke<InstalledApp[]>('installed_apps'),
      invoke<SourceProvider[]>('activity_sources').catch(() => []),
    ]);
    detectionFailed = false;
  } catch {
    detectionFailed = true;
  }
}

async function flushMenuProfiles() {
  if (busy || menuRefreshing || !menuRefreshPending || app.querySelector('dialog[open]')) return;
  menuRefreshing = true;
  menuRefreshPending = false;
  try {
    const [updated] = await Promise.all([invoke<Profile[]>('list_profiles'), loadDates()]);
    if (busy || app.querySelector('dialog[open]')) {
      menuRefreshPending = true;
    } else {
      profiles = updated;
      render();
    }
  } catch (error) {
    showError(error);
  } finally {
    menuRefreshing = false;
    if (menuRefreshPending) void flushMenuProfiles();
  }
}

function updateLoginPreference(enabled: boolean) {
  loginEnabled = enabled;
  el<HTMLButtonElement>('#login-toggle')?.setAttribute('aria-checked', String(enabled));
}

void listen('menu-profiles', () => {
  menuRefreshPending = true;
  void flushMenuProfiles();
}).catch(() => {});
void listen<boolean>('login-preference', ({ payload }) => updateLoginPreference(payload)).catch(() => {});
void listen<string>('menu-error', ({payload}) => showError(payload)).catch(() => {});

void loadProfiles();

document.addEventListener('click', event => {
  if (!(event.target instanceof Element)) return;
  app.querySelectorAll<HTMLDetailsElement>('details[open]').forEach(menu => {
    if (!menu.contains(event.target as Node)) menu.open = false;
  });
});
document.addEventListener('keydown', event => {
  if (app.querySelector('dialog[open]')) return;
  if (event.key === 'Escape') {
    const menu = el<HTMLDetailsElement>('.manage-menu[open]');
    if (menu) { menu.open = false; menu.querySelector('summary')?.focus(); }
  }
  if (!event.metaKey && !event.ctrlKey) return;
  if (event.key.toLowerCase() === 'f') {
    event.preventDefault();
    if (el('.query')?.hidden) el<HTMLButtonElement>('#show-search')?.click();
    el<HTMLInputElement>('.query input')?.select();
  }
  if (event.key.toLowerCase() === 'n') {
    event.preventDefault();
    el<HTMLButtonElement>('.new-profile')?.click();
  }
});
