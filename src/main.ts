import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import './style.css';
import claudeMark from './assets/claude-normalized.svg?raw';
import openaiMark from './assets/openai-normalized.svg?raw';
type Provider = 'claude' | 'codex';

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
const names = { claude: 'Claude', codex: 'Codex' };
const providers: Provider[] = ['codex', 'claude'];
const defaultColor = { codex: '#168b80', claude: '#bc684e' };
const palette = [
  ['Turquoise', '#168b80'],
  ['Blue', '#536db0'],
  ['Terracotta', '#bc684e'],
  ['Mauve', '#a46691'],
  ['Sand', '#a78037'],
  ['Slate', '#627e89'],
];

let profiles: Profile[] = [];
let view: View = 'active';
let removed: Profile | undefined;
let loading = true;
let loadError: string | undefined;
let busy = false;
let appLabels: AppLabels = {};
let installed: InstalledApp[] = [];
let detectionFailed = false;
let menuRefreshPending = false;
let menuRefreshing = false;

function el<T extends HTMLElement>(selector: string) {
  return app.querySelector<T>(selector)!;
}

const marks = { claude: claudeMark, codex: openaiMark };
const brandMark = (provider: Provider) => marks[provider];

function profileAvatar(provider: Provider, color: string) {
  const original = color === 'original';
  const source = original ? installed.find(app => app.provider === provider)?.original_icon : undefined;
  if (source) {
    return `<span class="avatar avatar-original" aria-hidden="true"><img src="${esc(source)}" alt=""></span>`;
  }
  return `<span class="avatar" style="--profile:${esc(original ? defaultColor[provider] : color)}" aria-hidden="true">${brandMark(provider)}</span>`;
}
const esc = (text: string) => text.replace(/[&<>"']/g, char => ({
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
}[char]!));
const paths = {
  plus: '<path d="M8 3v10M3 8h10"/>',
  arrow: '<path d="M4 12l8-8M5 4h7v7"/>',
  menu: '<circle cx="3" cy="8" r="1"/><circle cx="8" cy="8" r="1"/><circle cx="13" cy="8" r="1"/>',
  close: '<path d="m4 4 8 8m0-8-8 8"/>',
  settings: '<path stroke-linejoin="round" d="M6.45 3.24 6.56 1.76 9.44 1.76 9.55 3.24 11.35 4.28 12.68 3.64 14.12 6.13 12.89 6.96 12.89 9.04 14.12 9.87 12.68 12.36 11.35 11.72 9.55 12.76 9.44 14.24 6.56 14.24 6.45 12.76 4.65 11.72 3.32 12.36 1.88 9.87 3.11 9.04 3.11 6.96 1.88 6.13 3.32 3.64 4.65 4.28Z"/><circle cx="8" cy="8" r="2.1"/>',
  edit: '<path d="m10.5 3.5 2 2M3 13l3.2-.7 6.5-6.5a1.4 1.4 0 0 0-2-2l-6.5 6.5L3 13Z"/>',
  refresh: '<path d="M12.5 6A4.8 4.8 0 1 0 13 9M12.5 3.5V6H10"/>',
};
const icon = (name: keyof typeof paths) =>
  `<svg aria-hidden="true" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round">${paths[name]}</svg>`;

function profileRow(profile: Profile) {
  const { id, name, color, provider, hidden, archived } = profile;
  return `<article class="profile-row">
    ${profileAvatar(provider, color)}
    <div class="profile-info"><h2>${esc(name)}</h2></div>
    ${archived ? `<button class="button secondary" data-action="restore" data-id="${id}" aria-label="Restore ${esc(name)}">Restore</button>` : `
      <button class="button secondary launch" data-action="open" data-id="${id}" aria-label="Open ${esc(name)}">Open ${icon('arrow')}</button>
      <details class="manage-menu">
        <summary aria-label="Manage ${esc(name)}">${icon('menu')}</summary>
        <div class="menu-panel">
          <button data-action="edit" data-id="${id}">Edit profile</button>
          <button data-action="shortcut" data-id="${id}">Create shortcut</button>
          <button data-action="hide" data-id="${id}">${hidden ? 'Show profile' : 'Hide profile'}</button>
          <button class="menu-remove" data-action="remove" data-id="${id}">Remove profile</button>
        </div>
      </details>`}
  </article>`;
}

function primaryRow(provider: Provider) {
  const label = appLabels[provider] ?? { name: 'Main', color: 'original' };
  return `<article class="profile-row primary-profile">
    ${profileAvatar(provider, label.color)}
    <div class="profile-info"><h2>${esc(label.name)}</h2><p>Existing app</p></div>
    <button class="button secondary launch" data-open-existing="${provider}" aria-label="Open existing ${names[provider]} app">Open ${icon('arrow')}</button>
    <button class="icon-button" data-desktop="${provider}" aria-label="Edit existing ${names[provider]} profile" title="Edit existing profile">${icon('edit')}</button>
  </article>`;
}

function providerGroup(provider: Provider, rows: Profile[]) {
  const status = installed.find(app => app.provider === provider)?.status;
  const showPrimary = view === 'active' && (status === 'detected' || status === 'installed_unsupported');
  const canAdd = view === 'active' && status === 'detected';
  const statusLabel = status === 'installed_unsupported' ? 'Additional profiles unavailable on Windows' :
    detectionFailed ? 'Couldn’t check installation' : 'Desktop app not detected';
  return `<section class="provider-group provider-${provider}" aria-labelledby="group-${provider}">
    <header class="group-heading">
      <h2 id="group-${provider}">${names[provider]}</h2>
      ${canAdd ? `<button class="button add" data-add="${provider}" aria-label="Add ${names[provider]} profile">${icon('plus')} Add profile</button>` : ''}
    </header>
    ${view === 'active' && !canAdd ? `<p class="group-status">${statusLabel}</p>` : ''}
    <div class="profile-list">${showPrimary ? primaryRow(provider) : ''}${rows.map(profileRow).join('')}</div>
  </section>`;
}

function render() {
  const hiddenCount = profiles.filter(p => p.hidden && !p.archived).length;
  const removedCount = profiles.filter(p => p.archived).length;
  if ((view === 'hidden' && !hiddenCount) || (view === 'removed' && !removedCount)) view = 'active';
  const rows = profiles.filter(p => view === 'removed' ? p.archived : !p.archived && p.hidden === (view === 'hidden'));
  const groups = providers
    .filter(provider => rows.some(item => item.provider === provider) ||
      (view === 'active' && installed.some(item => item.provider === provider && item.status !== 'unavailable')))

    .map(provider => providerGroup(provider, rows.filter(item => item.provider === provider)));
  const tabs = [
    ['active', 'Profiles'],
    ...(hiddenCount ? [['hidden', 'Hidden']] : []),
    ...(removedCount ? [['removed', 'Removed']] : []),
  ];

  app.innerHTML = `
    <header class="topbar">
      <div class="header-inner">
        <div class="wordmark"><span class="mark" aria-hidden="true"><i></i><i></i><i></i><i></i></span>Switchboard <em>AI</em></div>
        ${tabs.length > 1 ? `<nav aria-label="Profile views">${tabs.map(([target, label]) =>
          `<button class="nav-tab" data-view="${target}" aria-pressed="${view === target}">${label}</button>`,
        ).join('')}</nav>` : ''}
        <button id="settings" class="icon-button settings" aria-label="Settings" title="Settings">${icon('settings')}</button>
        <button id="refresh-apps" class="icon-button refresh-apps" aria-label="Check installed apps" title="Check installed apps" ${loading ? 'disabled' : ''}>${icon('refresh')}</button>
      </div>
    </header>
    <main class="library">
      ${loading ? '<p class="loading" role="status">Loading profiles…</p>' : loadError ?
        `<div class="empty"><h1>Could not load profiles</h1><p>${esc(loadError)}</p><button class="button primary" id="retry">Try again</button></div>` : `
        <div class="page-heading">
          <h1>${view === 'removed' ? 'Removed profiles' : view === 'hidden' ? 'Hidden profiles' : 'Your profiles'}</h1>
        </div>
        <div class="profile-groups">${groups.length ? groups.join('') : `
          <div class="empty">
            <h2>${detectionFailed ? 'Couldn’t check installed apps' : 'No desktop apps detected'}</h2>
            <p>Install Codex or Claude Desktop to add a profile here.</p>
            <button class="button secondary" id="retry">Check again</button>
          </div>`}</div>`}
    </main>
    ${removed ? `<div class="toast" role="status"><span>${esc(removed.name)} removed</span><button id="undo" data-action="restore" data-id="${removed.id}">Undo</button><button id="dismiss" aria-label="Dismiss">${icon('close')}</button></div>` : ''}
    <dialog id="editor" aria-labelledby="editor-title"></dialog>
    <dialog id="settings-dialog" aria-labelledby="settings-title">
      <div class="dialog-heading"><h2 id="settings-title">Settings</h2><button id="settings-close" type="button" class="icon-button" aria-label="Close settings">${icon('close')}</button></div>
      <div class="setting-row">
        <span id="login-label">Open at Login</span>
        <button class="toggle" id="login-toggle" role="switch" aria-labelledby="login-label" aria-checked="false" disabled><span></span></button>
      </div>
      <p id="login-status" role="status" hidden></p>
    </dialog>
    <dialog id="error-dialog" aria-labelledby="error-title" aria-describedby="error-message">
      <h2 id="error-title">Couldn’t complete that action</h2>
      <p id="error-message"></p>
      <div class="form-actions"><button id="error-close" class="button primary">Close</button></div>
    </dialog>`;

  el<HTMLButtonElement>('#refresh-apps').onclick = () => {
    const button = el<HTMLButtonElement>('#refresh-apps');
    void operate(button, async () => {
      await checkInstalledApps();
      render();
      el<HTMLButtonElement>('#refresh-apps').focus();
    });
  };
  el<HTMLButtonElement>('#retry')?.addEventListener('click', () => void loadProfiles());
  el<HTMLButtonElement>('#dismiss')?.addEventListener('click', () => {
    removed = undefined;
    render();
  });
  el<HTMLButtonElement>('#settings').onclick = () => void openSettings();
  const settings = el<HTMLDialogElement>('#settings-dialog');
  el<HTMLButtonElement>('#settings-close').onclick = () => settings.close();
  settings.addEventListener('close', flushMenuProfiles);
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
    [profiles, appLabels] = await Promise.all([
      invoke<Profile[]>('list_profiles'),
      invoke<AppLabels>('app_labels'),
      checkInstalledApps(),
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
  const button = event.target.closest<HTMLButtonElement>('button[data-view], button[data-action], button[data-add], button[data-desktop], button[data-open-existing]');
  if (!button || busy) return;

  if (button.dataset.view) {
    view = button.dataset.view as View;
    render();
    el<HTMLButtonElement>(`nav button[data-view="${view}"]`)?.focus();
    return;
  }
  const existing = button.dataset.openExisting;
  if (existing === 'codex' || existing === 'claude') {
    void operate(button, () => invoke<void>('launch_existing_app', { provider: existing }));
    return;
  }
  const provider = button.dataset.add || button.dataset.desktop;
  if (provider === 'codex' || provider === 'claude') {
    openEditor(provider, undefined, Boolean(button.dataset.desktop));
    return;
  }
  const profile = profiles.find(item => item.id === button.dataset.id);
  if (!profile) return;
  const action = button.dataset.action;
  if (action === 'edit') {
    button.closest('details')?.removeAttribute('open');
    openEditor(profile.provider, profile);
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
      } else if (action === 'hide') {
        profiles = await invoke('set_hidden', { ...args, hidden: !profile.hidden });
      } else if (action === 'remove') {
        profiles = await invoke('remove_profile', args);
        removed = profile;
      }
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
  return palette.find(([, color]) => !used.has(color))?.[1] ?? defaultColor[provider];
}

function openEditor(provider: Provider, profile?: Profile, primary = false) {
  if (busy) return;
  const label = primary ? appLabels[provider] : profile;
  const color = label?.color ?? (primary ? 'original' : nextProfileColor(provider));
  const title = primary ? `Edit existing ${names[provider]} profile` :
    profile ? 'Edit profile' : `Add a ${names[provider]} profile`;
  const colors = color === 'original' || palette.some(([, value]) => value === color.toLowerCase()) ?
    palette : [...palette, ['Custom color', color]];
  const editor = el<HTMLDialogElement>('#editor');
  editor.innerHTML = `<form>
    <div class="dialog-heading">
      <div class="dialog-title">
        ${profileAvatar(provider, color)}
        <h2 id="editor-title">${title}</h2>
      </div>
      <button type="button" class="icon-button" aria-label="Close" id="editor-close">${icon('close')}</button>
    </div>
    ${primary ? '<p>Customize how this app appears in Switchboard.</p>' : profile ? '' :
      '<p>This adds a profile alongside the app you already use.</p>'}
    <label class="field-label">Profile name<input type="text" name="name" maxlength="60" required autofocus value="${esc(label?.name ?? (primary ? 'Main' : ''))}" placeholder="Work, Personal…"></label>
    <fieldset>
      <legend>Icon</legend>
      <div class="swatches">
        <label class="swatch swatch-original" title="Original app icon">
          <input type="radio" name="color" value="original" aria-label="Original icon" ${color === 'original' ? 'checked' : ''}>
          <span>${profileAvatar(provider, 'original')} Original</span>
        </label>
        ${colors.map(([label, value]) => `
        <label class="swatch" title="${label}">
          <input type="radio" name="color" value="${esc(value)}" aria-label="${label}" ${value.toLowerCase() === color.toLowerCase() ? 'checked' : ''}>
          <span style="--profile:${esc(value)}"></span>
        </label>`).join('')}
      </div>
    </fieldset>
    <div class="form-actions">
      <button type="button" class="button secondary" id="editor-cancel">Cancel</button>
      <button type="submit" class="button primary">${profile || primary ? 'Save changes' : 'Create profile'}</button>
    </div>
  </form>`;

  const form = editor.querySelector('form')!;
  form.onchange = event => {
    const input = event.target;
    if (!(input instanceof HTMLInputElement) || input.name !== 'color') return;
    const preview = form.querySelector('.dialog-title .avatar');
    if (preview) preview.outerHTML = profileAvatar(provider, input.value);
  };
  form.onsubmit = event => {
    event.preventDefault();
    const fields = new FormData(form);
    const selectedId = profile?.id;
    void operate(form.querySelector('button[type=submit]')!, async () => {
      const details = { provider, name: fields.get('name'), color: fields.get('color') };
      if (primary) {
        appLabels = await invoke('save_app_label', details);
        render();
        el<HTMLButtonElement>(`[data-desktop="${provider}"]`)?.focus();
        return;
      }
      const currentIds = new Set(profiles.map(item => item.id));
      profiles = await invoke('save_profile', { ...details, id: selectedId ?? null });
      const savedId = selectedId ?? profiles.find(item => !currentIds.has(item.id))?.id;
      if (!selectedId) view = 'active';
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
  editor.addEventListener('close', flushMenuProfiles);
  editor.showModal();
}

async function checkInstalledApps() {
  try {
    installed = await invoke<InstalledApp[]>('installed_apps');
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
    const updated = await invoke<Profile[]>('list_profiles');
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

async function openSettings() {
  const dialog = el<HTMLDialogElement>('#settings-dialog');
  if (dialog.open) return;
  dialog.showModal();
  const toggle = el<HTMLButtonElement>('#login-toggle');
  const status = el('#login-status');
  toggle.disabled = true;
  toggle.onclick = null;
  status.hidden = true;
  try {
    const update = (enabled: boolean) => toggle.setAttribute('aria-checked', String(enabled));
    update(await invoke<boolean>('login_enabled'));
    toggle.disabled = false;
    toggle.onclick = () => {
      void operate(toggle, async () => {
        const enabled = toggle.getAttribute('aria-checked') === 'true';
        update(await invoke<boolean>('set_login_enabled', { enabled: !enabled }));
      });
    };
  } catch (error) {
    status.textContent = String(error);
    status.hidden = false;
  }
}

void listen('menu-profiles', () => {
  menuRefreshPending = true;
  void flushMenuProfiles();
}).catch(() => {});
void listen('show-settings', () => void openSettings()).catch(() => {});
void listen<string>('menu-error', ({payload}) => showError(payload)).catch(() => {});

void loadProfiles();
