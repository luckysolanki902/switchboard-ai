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

export function openHistory(app: HTMLElement, profile: { id: string; name: string }, onClose: () => void) {
  if (app.querySelector('dialog[open]')) return;
  const dialog = document.createElement('dialog');
  dialog.id = 'history-dialog';
  dialog.setAttribute('aria-labelledby', 'history-title');
  dialog.setAttribute('aria-describedby', 'history-profile history-notice');
  dialog.innerHTML = `<h2 id="history-title">Session history</h2>
    <p id="history-profile"></p>
    <p id="history-notice">Finish your work and quit Claude before either action.</p>
    <div class="history-options">
      <section>
        <div><h3>Before signing out</h3>
          <p id="backup-note">Save local Code transcripts and titles on this Mac. They may contain secrets and tool output. Backups stay in Switchboard’s folder until you delete them.</p>
        </div>
        <button type="button" class="button secondary" data-history="backup" aria-describedby="backup-note">Back up</button>
      </section>
      <section>
        <div><h3>After signing back in</h3>
          <p id="restore-note">Use this same profile, account and workspace. Restore only missing sessions. Existing sessions stay in place.</p>
        </div>
        <button type="button" class="button secondary" data-history="restore" aria-describedby="restore-note">Restore missing</button>
      </section>
    </div>
    <p class="history-scope">Excludes credential files, permission settings and separate tool files.</p>
    <p role="status"></p><p role="alert"></p>
    <div class="form-actions"><button type="button" class="button primary" data-cancel autofocus>Cancel</button></div>`;
  dialog.querySelector('#history-profile')!.textContent = `Claude · ${profile.name}`;
  const cancel = dialog.querySelector<HTMLButtonElement>('[data-cancel]')!;
  const status = dialog.querySelector<HTMLElement>('[role=status]')!;
  const error = dialog.querySelector<HTMLElement>('[role=alert]')!;
  const buttons = dialog.querySelectorAll('button');
  async function run(operation: Operation) {
    if (cancel.disabled) return;
    buttons.forEach(button => { button.disabled = true; });
    error.textContent = '';
    status.textContent = operation === 'backup' ? 'Backing up sessions…' : 'Restoring missing sessions…';
    try {
      const result = await invoke<HistoryResult>('claude_history', { id: profile.id, operation });
      status.textContent = resultMessage(operation, result);
      cancel.textContent = 'Done';
    } catch (reason) {
      status.textContent = '';
      error.textContent = typeof reason === 'string' ? reason : 'Couldn’t access session history. Check that Claude has quit and try again.';
    } finally {
      buttons.forEach(button => { button.disabled = false; });
      cancel.focus();
    }
  }
  dialog.querySelector<HTMLButtonElement>('[data-history="backup"]')!.onclick = () => void run('backup');
  dialog.querySelector<HTMLButtonElement>('[data-history="restore"]')!.onclick = () => void run('restore');
  cancel.onclick = () => dialog.close();
  dialog.oncancel = e => { if (cancel.disabled) e.preventDefault(); };
  dialog.onclose = () => {
    dialog.remove();
    onClose();
  };
  app.append(dialog);
  dialog.showModal();
}
