// The running `gremlan control` (D-84): starting it, typing lines into it, and showing what it
// prints. Home, Clipboard and Folder share this; each button types what a person would type.

import { button, el, need } from './dom.js';
import { call } from './rust.js';

const MAX_LINES = 500;

const run = {
  running: false,
  lines: [] as string[],
  /** Where the next poll starts. */
  since: 0,
  exit: null as string | null,
};

// ---- What a button can do

export async function startControl(): Promise<void> {
  run.lines = [];
  run.since = 0;
  run.exit = null;
  await call('run_start', { kind: 'control' }).catch(addError);
  await pollRun();
}

export async function stopControl(): Promise<void> {
  await call('run_stop').catch(addError);
  await pollRun();
}

/** Type one line into `gremlan control`, as in the terminal. */
export async function typeLine(text: string): Promise<void> {
  await call('run_send', { line: text }).catch(addError);
  paintRun();
}

function addError(error: unknown): void {
  run.lines.push('! ' + error);
}

// ---- Keeping up with it

/** Fetch what it printed since the last time. */
export async function pollRun(): Promise<void> {
  const output = await call('run_poll', { since: run.since });
  run.since = output.next;
  run.running = output.running;
  run.exit = output.exit;
  run.lines = [...run.lines, ...output.lines].slice(-MAX_LINES);
  paintRun();
}

/** Show the state of `run` in whatever is on the page now. */
export function paintRun(): void {
  need('lamp').style.background = run.running ? 'var(--olive)' : 'var(--edge)';
  need('status').textContent = run.running
    ? 'Controlling. The same as gremlan control in the terminal.'
    : 'Not connected.';

  paintLog();

  type Control = HTMLButtonElement | HTMLInputElement | HTMLSelectElement;
  for (const control of document.querySelectorAll<Control>('[data-idle]')) {
    control.disabled = run.running;
  }
  for (const control of document.querySelectorAll<Control>('[data-live]')) {
    control.disabled = !run.running;
  }
  const idle = document.getElementById('idle');
  if (idle) idle.hidden = run.running;
}

function paintLog(): void {
  const log = document.getElementById('log');
  if (!log) return;

  const { filter } = log.dataset;
  const lines = filter
    ? run.lines.filter((text) => text.toLowerCase().includes(filter))
    : run.lines;

  // Follow new lines, unless the person has scrolled up to read.
  const atBottom = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
  log.textContent = lines.join('\n') + (run.exit ? `\n[${run.exit}]` : '');
  if (atBottom) log.scrollTop = log.scrollHeight;
}

// ---- Pieces for the screens. `paintRun` finds them by these attributes and ids.

/** Works only while `gremlan control` runs. */
export const WHILE_RUNNING = { 'data-live': '' };
/** Works only while it doesn't. */
export const WHILE_STOPPED = { 'data-idle': '' };

/** A button that types `text`. */
export const typeButton = (label: string, text: string, look: 'small' | 'big' = 'small') =>
  button(label, () => typeLine(text), look, WHILE_RUNNING);

export const startFirst = () =>
  el('p', { class: 'hint', id: 'idle' },
    'Start controlling on Home first; these buttons type into it.');

/** The output. With `filter`, only lines that contain it. */
export const logBox = (label: string, filter: string | null = null) =>
  el('pre', {
    class: 'log', id: 'log', 'aria-live': 'polite', 'aria-label': label, 'data-filter': filter,
  });
