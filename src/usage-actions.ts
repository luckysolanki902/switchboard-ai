import { invoke } from '@tauri-apps/api/core';
import { esc, label, usage, type Source } from './usage';
import './usage-actions.css';

type Dates = Record<string, string>;
let dates: Dates | undefined;
let revision = 0;
const calendar = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
const supportsExpiry = (s: Source) => s.provider === 'claude' || s.provider === 'codex';
const supportsReport = (s: Source) => s.provider === 'claude' && navigator.platform.startsWith('Mac');

export async function loadDates(): Promise<void> {
  const request = ++revision;
  const result = await invoke<Dates>('subscription_dates').catch(() => undefined);
  if (request === revision) dates = result;
}

export function usageActions(s: Source): string {
  if (!supportsExpiry(s)) return '';
  const date = dates?.[s.key];
  // Parse as a local calendar day so western time zones never show yesterday.
  const value = date ? calendar.format(new Date(date + 'T12:00:00')) : dates ? 'Add date' : 'Retry';
  const reported = usage(s).summary?.limits.some(l => l.resets_at > Date.now() / 1000);
  return `<div class="usage-actions">
    ${supportsReport(s) ? `<button type="button" data-usage-action="claude" data-source="${esc(s.key)}" aria-haspopup="dialog">
      ${reported ? 'New reporting session' : 'Connect Claude Code'}</button>` : ''}
    <div class="expiry-row"><span>Subscription expiry</span>
      <button type="button" data-usage-action="expiry" data-source="${esc(s.key)}" aria-haspopup="dialog"
        aria-label="${esc(value)} for ${esc(label(s))} subscription expiry">${esc(value)}</button>
    </div>
    ${dates ? '' : '<span class="dates-missing" role="status">Couldn’t read saved dates.</span>'}
  </div>`;
}

// Keep the dialog outside the dashboard. Usage refreshes replace both the inline
// details and the inspector while the user may be choosing a date or copying.
function panel(s: Source, title: string, content: string, trigger: HTMLButtonElement) {
  const dialog = document.createElement('dialog');
  dialog.id = 'usage-dialog';
  dialog.setAttribute('aria-labelledby', 'usage-title');
  dialog.setAttribute('aria-describedby', 'usage-profile');
  dialog.innerHTML = `<h2 id="usage-title">${title}</h2><p id="usage-profile">${esc(label(s))}</p>
    ${content}<p class="usage-error" role="alert"></p>`;
  const cancel = dialog.querySelector<HTMLButtonElement>('[data-cancel]')!;
  const error = dialog.querySelector<HTMLElement>('[role=alert]')!;
  const busy = (active: boolean) => {
    dialog.toggleAttribute('data-saving', active);
    dialog.querySelectorAll<HTMLButtonElement>('button').forEach(b => { b.disabled = active; });
    if (active) error.textContent = '';
  };
  cancel.onclick = () => dialog.close();
  dialog.onkeydown = e => e.stopPropagation();
  dialog.oncancel = e => { if (dialog.hasAttribute('data-saving')) e.preventDefault(); };
  dialog.onclose = () => {
    dialog.remove();
    const selector = `[data-usage-action="${trigger.dataset.usageAction}"][data-source="${CSS.escape(s.key)}"]`;
    document.querySelector<HTMLButtonElement>(selector)?.focus({preventScroll: true});
  };
  document.body.append(dialog);
  dialog.showModal();
  return { dialog, cancel, busy, error };
}

function editExpiry(s: Source, trigger: HTMLButtonElement, repaint: () => void) {
  const date = dates?.[s.key] ?? '';
  const { dialog, error, busy } = panel(s, 'Subscription expiry', `
    <form>
      <label class="expiry-field">Expiry date
        <input type="date" value="${esc(date)}" required min="0001-01-01" max="9999-12-31" autofocus>
      </label>
      <p>Saved manually on this Mac. Usage resets won’t change this date.</p>
      <div class="form-actions">
        ${date ? '<button type="button" data-clear>Clear date</button>' : ''}
        <button type="button" class="button" data-cancel>Cancel</button>
        <button type="submit" class="button primary" data-save>Save</button>
      </div>
    </form>`, trigger);
  const input = dialog.querySelector('input')!;
  const save = async (date: string | null) => {
    if (input.disabled) return;
    busy(true);
    input.disabled = true;
    try {
      const result = await invoke<Dates>('set_subscription_date', {provider: s.provider, id: s.id, date});
      revision++;
      dates = result;
      dialog.close();
      repaint();
    } catch {
      busy(false);
      input.disabled = false;
      error.textContent = 'Couldn’t save the date. Check that the profile is still active and try again.';
    }
  };
  dialog.querySelector('form')!.onsubmit = e => {
    e.preventDefault();
    if (input.reportValidity()) void save(input.value);
  };
  dialog.querySelector('[data-clear]')?.addEventListener('click', () => void save(null));
}

async function connectClaude(s: Source, trigger: HTMLButtonElement) {
  const { dialog, cancel, error, busy } = panel(s, 'Connect Claude Code', `
    <p>Start a new session in Terminal or copy the command to run it in your project folder.</p>
    ${s.id ? '<p>If prompted, choose “Continue with email” and skip “Continue with Google”.</p>' : ''}
    <p>Only this new session uses the Switchboard status line in place of your usual one. Global settings and open sessions stay unchanged.</p>
    <p>After the first eligible response, Claude Code shares usage percentages and reset times with Switchboard.</p>
    <textarea readonly rows="4" aria-label="Claude Code command" spellcheck="false" placeholder="Preparing command…"></textarea>
    <div class="form-actions">
      <button type="button" class="button" data-cancel autofocus>Cancel</button>
      <button type="button" class="button secondary" data-copy disabled>Copy command</button>
      <button type="button" class="button primary" data-start disabled>Start in Terminal</button>
    </div>
    <p role="status"></p>`, trigger);
  const command = dialog.querySelector('textarea')!;
  const copy = dialog.querySelector<HTMLButtonElement>('[data-copy]')!;
  const start = dialog.querySelector<HTMLButtonElement>('[data-start]')!;
  const status = dialog.querySelector<HTMLElement>('[role=status]')!;
  try {
    const prepared = await invoke<string>('claude_reporting_command', {id: s.id});
    if (!dialog.open) return;
    if (!prepared?.trim()) throw new Error('Missing command');
    command.value = prepared;
    copy.disabled = start.disabled = false;
  } catch {
    command.hidden = true;
    error.textContent = 'Couldn’t prepare the command. Check that Local activity is on and the profile is active.';
    return;
  }
  copy.onclick = async () => {
    error.textContent = status.textContent = '';
    try {
      await navigator.clipboard.writeText(command.value);
      status.textContent = 'Command copied.';
    } catch {
      if (!dialog.open) return;
      command.focus();
      command.select();
      status.textContent = 'Press ⌘C to copy the selected command.';
    }
  };
  start.onclick = async () => {
    busy(true);
    status.textContent = '';
    try {
      await invoke('start_reporting_session', {id: s.id});
      busy(false);
      start.disabled = true;
      cancel.textContent = 'Done';
      cancel.focus();
      status.textContent = 'Check Terminal for the new session. Refresh Switchboard after the first response.';
    } catch {
      busy(false);
      error.textContent = 'Couldn’t start Terminal. Copy the command and run it in your project folder.';
    }
  };
}

export function bindUsageActions(rows: () => Source[], repaint: () => void): void {
  document.getElementById('app')!.addEventListener('click', async event => {
    if (!(event.target instanceof Element) || document.querySelector('dialog[open], #usage-dialog')) return;
    const button = event.target.closest<HTMLButtonElement>('button[data-usage-action]');
    if (!button) return;
    const source = rows().find(row => row.key === button.dataset.source);
    if (!source || !supportsExpiry(source)) return;
    if (button.dataset.usageAction === 'claude' && supportsReport(source)) {
      await connectClaude(source, button);
    } else if (button.dataset.usageAction === 'expiry') {
      if (dates) editExpiry(source, button, repaint);
      else {
        await loadDates();
        repaint();
      }
    }
  });
}
