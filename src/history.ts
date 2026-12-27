import { invoke } from '@tauri-apps/api/core';

type HistoryResult = { saved: number; skipped: number; conflicts: number };
type Operation = 'backup' | 'restore';

function resultMessage(operation: Operation, { saved, skipped, conflicts }: HistoryResult) {
  const action = operation === 'backup' ? 'backed up' : 'restored';
  const parts = [`${saved} session${saved === 1 ? '' : 's'} ${action}.`];
  if (skipped) parts.push(`${skipped} skipped.`);
  if (conflicts) parts.push(`${conflicts} ${conflicts === 1 ? 'conflict needs' : 'conflicts need'} review. Existing files were kept.`);
  if (operation === 'restore' && saved) parts.push('Check Code next time you open Claude.');
  return parts.join(' ');
}

type HistoryProfile = { id: string; name: string };
type HistoryStatus = { running: boolean; backups: number; matching: number };

function summary({ backups, matching }: HistoryStatus) {
  if (!backups) return 'No backups for this profile and workspace.';
  const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? '' : 's'}`;
  return `${count(backups, 'backup')} · ${count(matching, 'matching Desktop record')}`;
}

export function openHistory(
  app: HTMLElement, profiles: HistoryProfile[], selected: string,
  onClose: () => void, troubleshooting = false,
) {
  if (app.querySelector('dialog[open]')) return;
  const dialog = document.createElement('dialog');
  dialog.id = 'history-dialog';
  dialog.setAttribute('aria-labelledby', 'history-title');
  dialog.setAttribute('aria-describedby', 'history-help');
  dialog.innerHTML = `<div class="dialog-heading">
      <h2 id="history-title">${troubleshooting ? 'Troubleshooting' : 'Session history'}</h2>
      <button type="button" class="icon-button" aria-label="Close" data-cancel autofocus>
        <svg aria-hidden="true" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="m6 6 12 12M18 6 6 18"/></svg>
      </button>
    </div>
    <h3 class="history-question">Missing Claude Code sessions?</h3>
    <p id="history-help">When your work is finished, quit Claude and reopen the saved profile from Switchboard. Check Code and Archived in the same account and workspace. You can stay signed in.</p>
    ${!profiles.length ? `<p class="history-empty">No visible managed Claude profiles. Check Hidden or Archive for your saved profile. The original app and linked 1.x profiles don’t support recovery here.</p>` : `
    <div class="history-check">
      <div class="history-target">
        <label for="history-profile">Claude profile</label>
        <select id="history-profile" aria-describedby="history-summary"></select>
      </div>
      <div class="history-readout">
        <span id="history-summary" aria-live="polite"></span>
        <button class="icon-button" type="button" data-check aria-label="Check again" title="Check again">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M20 10a8 8 0 1 0-.8 6M20 4v6h-6"/></svg>
        </button>
      </div>
    </div>
    <p id="history-notice" aria-live="polite"></p>
    <div class="history-options">
      <section>
        <div><h3>Back up sessions</h3>
          <p id="backup-note">Save local transcripts and titles on this Mac. They may contain secrets or tool output.</p>
        </div>
        <button type="button" class="button secondary" data-history="backup" aria-describedby="backup-note history-notice" disabled>Back up</button>
      </section>
      <section>
        <div><h3>Restore from backup</h3>
          <p id="restore-note">Add missing files to this profile. Existing files stay in place.</p>
        </div>
        <button type="button" class="button secondary" data-history="restore" aria-describedby="restore-note history-notice" disabled>Restore missing</button>
      </section>
    </div>
    <p class="history-scope">Unencrypted backups stay in Switchboard’s folder until you delete them. Credential files and permission settings are excluded.</p>
    <p role="status"></p><p role="alert"></p>`}`;

  const cancel = dialog.querySelector<HTMLButtonElement>('[data-cancel]')!;
  cancel.onclick = () => dialog.close();
  dialog.onclose = () => {
    window.removeEventListener('focus', refresh);
    dialog.remove();
    onClose();
  };
  app.append(dialog);
  dialog.showModal();
  if (!profiles.length) return;

  const picker = dialog.querySelector<HTMLSelectElement>('#history-profile')!;
  const check = dialog.querySelector<HTMLButtonElement>('[data-check]')!;
  const readout = dialog.querySelector<HTMLElement>('#history-summary')!;
  const notice = dialog.querySelector<HTMLElement>('#history-notice')!;
  const status = dialog.querySelector<HTMLElement>('[role=status]')!;
  const error = dialog.querySelector<HTMLElement>('[role=alert]')!;
  const backup = dialog.querySelector<HTMLButtonElement>('[data-history="backup"]')!;
  const restore = dialog.querySelector<HTMLButtonElement>('[data-history="restore"]')!;

  // A dashboard opened on an unrelated profile must not pick a destination
  // silently when more than one Claude profile is available.
  const target = profiles.find(p => p.id === selected) ?? (profiles.length === 1 ? profiles[0] : undefined);
  if (!target) picker.add(new Option('Choose a profile…', ''));
  for (const profile of profiles) {
    const duplicate = profiles.some(p => p.id !== profile.id && p.name === profile.name);
    const name = duplicate ? `${profile.name} · ${profile.id.slice(0, 6)}` : profile.name;
    picker.add(new Option(name, profile.id));
  }
  picker.value = target?.id ?? '';
  const multiple = profiles.length > 1;
  picker.disabled = !multiple;

  let version = 0;
  let working = false;
  function refresh() { void inspect(); }
  async function inspect() {
    if (!dialog.open || working) return;
    const request = ++version;
    const id = picker.value;
    backup.disabled = restore.disabled = check.disabled = true;
    notice.textContent = '';
    readout.textContent = id ? 'Checking local records…' : 'Choose a saved Claude profile to check its history.';
    if (!id) return;
    try {
      const result = await invoke<HistoryStatus>('claude_history_status', { id });
      if (request !== version || !dialog.open) return;
      readout.textContent = summary(result);
      notice.textContent = result.running
        ? 'Claude is running. Quit it when ready to back up or restore.'
        : 'Keep Claude closed during backup and restore.';
      backup.disabled = result.running;
      restore.disabled = result.running || result.backups === 0;
    } catch (reason) {
      if (request !== version || !dialog.open) return;
      readout.textContent = typeof reason === 'string' ? reason : 'Couldn’t check history. Try again.';
    } finally {
      if (request === version) check.disabled = false;
    }
  }

  async function run(operation: Operation) {
    if (working || !picker.value || (operation === 'backup' ? backup : restore).disabled) return;
    working = true;
    ++version;
    cancel.disabled = picker.disabled = check.disabled = backup.disabled = restore.disabled = true;
    error.textContent = '';
    status.textContent = operation === 'backup' ? 'Backing up sessions…' : 'Restoring missing sessions…';
    try {
      const result = await invoke<HistoryResult>('claude_history', { id: picker.value, operation });
      status.textContent = resultMessage(operation, result);
    } catch (reason) {
      status.textContent = '';
      error.textContent = typeof reason === 'string' ? reason : 'Couldn’t access session history. Check that Claude has quit and try again.';
    } finally {
      working = cancel.disabled = false;
      picker.disabled = !multiple;
      cancel.focus();
      refresh();
    }
  }
  picker.onchange = () => {
    status.textContent = error.textContent = '';
    refresh();
  };
  check.onclick = refresh;
  backup.onclick = () => void run('backup');
  restore.onclick = () => void run('restore');
  dialog.oncancel = e => { if (working) e.preventDefault(); };
  window.addEventListener('focus', refresh);
  refresh();
}
