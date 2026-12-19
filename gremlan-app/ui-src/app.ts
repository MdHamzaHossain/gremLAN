// The window decides nothing: every change goes through the same core as the terminal's commands.
// Built by `npm run build` into ui/app.js, which is committed so that cargo alone builds the app.

// ---- What the Rust side offers (src/main.rs), with the shapes from src/lib.rs and src/pair.rs.

interface Device { name: string; may: string; fingerprint: string }
interface Devices { this_device: string; folder: string; paired: Device[] }
interface Output { lines: string[]; next: number; running: boolean; exit: string | null }
interface Question { id: number; kind: 'code' | 'input' | 'clipboard-in' | 'clipboard-out' | 'folder'; name: string; code: string }
interface PairView { busy: boolean; question: Question | null; paired: string | null; error: string | null }

/** Each command: what it takes, then what it answers. Every one can also fail, with a message. */
interface Commands {
  settings_get: [undefined, Record<SettingName, string>];
  settings_set: [{ name: SettingName; value: string }, string];
  devices_list: [undefined, Devices];
  run_start: [{ kind: 'control' | 'receive' }, null];
  run_send: [{ line: string }, null];
  run_stop: [undefined, null];
  run_poll: [{ since: number }, Output];
  keys_record: [undefined, string];
  pair_listen: [undefined, null];
  pair_connect: [{ address: string }, null];
  pair_view: [undefined, PairView];
  pair_answer: [{ id: number; value: string }, null];
}

interface Window {
  __TAURI__: { core: { invoke(name: string, args?: object): Promise<unknown> } };
}

function call<N extends keyof Commands>(
  name: N,
  ...args: Commands[N][0] extends undefined ? [] : [Commands[N][0]]
): Promise<Commands[N][1]> {
  return window.__TAURI__.core.invoke(name, args[0]) as Promise<Commands[N][1]>;
}

type SettingName = 'edge' | 'hotkey' | 'killswitch' | 'home' | 'clipboard' | 'clipboard-shortcut'
  | 'clipboard-ignore' | 'share' | 'notifications' | 'theme' | 'extend-window' | 'receive-timeout' | 'layout';
type Kind = 'keys' | 'text' | string[];
type Setting = [name: SettingName, label: string, kind: Kind, hint: string, simple: boolean];

const TABS = ['Home', 'Devices', 'Pair', 'Clipboard', 'Folder', 'Settings'] as const;

// name, label, kind, hint. `simple` rows show in the short view.
const SETTINGS: Setting[] = [
  ['hotkey', 'Switch hotkey', 'keys', 'Moves input between this PC and a laptop; with several, goes to the next. Always brings it back.', true],
  ['home', 'Home key', 'keys', 'Input back to this PC in one press, from any laptop.', true],
  ['killswitch', 'Kill switch', 'keys', 'Input back at once and every laptop disconnects. They must allow again.', true],
  ['clipboard', 'Clipboard when crossing', ['manual', 'auto'], 'Auto shares on crossing, only when something new was copied.', true],
  ['theme', 'Window colours', ['system', 'light', 'dark'], 'system follows Windows. Only this window uses it.', true],
  ['share', 'Shared folder', 'text', 'The one folder paired devices may use, as each was allowed when pairing. none shares nothing.', true],
  ['edge', 'Crossing out of this screen', 'text', 'auto crosses on touch, or keys that must be held, like leftctrl.', false],
  ['clipboard-shortcut', 'Clipboard shortcut', 'keys', 'Shares the clipboard of the machine the pointer is on.', false],
  ['clipboard-ignore', 'Programs whose copies never leave', 'text', 'File names, comma-separated.', false],
  ['notifications', 'Notifications on this machine', ['on', 'off'], 'Only matters when this machine is controlled.', false],
  ['extend-window', 'Seconds to extend control', 'text', 'After a grant runs out; 0 never asks. Set on the laptop.', false],
  ['receive-timeout', 'Minutes receive waits idle', 'text', '0 never stops. Set on the laptop.', false],
  ['layout', 'Laptop layout', 'text', 'name@address right|left|above|below [of name] [+/-pixels], split by ;  none for no layout.', false],
];

const state: {
  tab: number;
  all: boolean;
  values: Partial<Record<SettingName, string>>;
  errors: Partial<Record<SettingName, string>>;
} = { tab: 1, all: false, values: {}, errors: {} };

/** An element that is always on the page. */
function need(id: string): HTMLElement {
  const found = document.getElementById(id);
  if (!found) throw new Error(`#${id} is missing from the page`);
  return found;
}

type AttrValue = string | boolean | null | undefined | (() => unknown);
type Kid = Node | string;
/** Make an element. Text is always added as text, so a device's name can't become markup. */
function el<T extends keyof HTMLElementTagNameMap>(
  tag: T,
  attrs: Record<string, AttrValue> = {},
  ...kids: (Kid | Kid[])[]
): HTMLElementTagNameMap[T] {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (typeof v === 'function') node.addEventListener(k.replace(/^on/, ''), () => { v(); });
    else if (v !== false && v != null) node.setAttribute(k, v === true ? '' : v);
  }
  node.append(...kids.flat());
  return node;
}

const applyTheme = () => { document.documentElement.dataset.theme = state.values.theme || 'system'; };

function drawTabs() {
  const tabs = need('tabs');
  tabs.replaceChildren(...TABS.map((label, i) => el('button', {
    type: 'button', role: 'tab', 'aria-selected': String(i === state.tab),
    onclick: () => show(i),
  }, el('span', { class: 'm' }, String(i + 1)), el('span', {}, label))));
}

async function show(tab: number): Promise<void> {
  state.tab = tab;
  drawTabs();
  const screen = need('screen');
  const label = TABS[tab];
  if (label === 'Devices') return drawDevices(screen);
  if (label === 'Settings') return drawSettings(screen);
  if (label === 'Home') return drawHome(screen);
  if (label === 'Clipboard') return drawClipboard(screen);
  if (label === 'Folder') return drawFolder(screen);
  return drawPair();
}

async function drawDevices(screen: HTMLElement): Promise<void> {
  let info: Devices;
  try { info = await call('devices_list'); } catch (e) { return screen.replaceChildren(el('p', { class: 'hint err', role: 'alert' }, String(e))); }
  const list = info.paired.length
    ? el('ul', { class: 'devices' }, info.paired.map((d) => el('li', {},
        el('div', { class: 'line' }, el('span', { class: 'label' }, d.name)),
        el('div', { class: 'hint' }, 'May: ' + d.may),
        el('div', { class: 'm' }, d.fingerprint))))
    : el('p', { class: 'empty' }, 'No paired devices yet. Pair one on the Pair tab.');
  screen.replaceChildren(
    el('div', { class: 'head' }, el('h2', {}, 'Devices')),
    list,
    el('p', { class: 'note' }, 'This device: ' + info.this_device),
    el('p', { class: 'note' }, 'Files: ' + info.folder));
}

async function drawSettings(screen: HTMLElement): Promise<void> {
  try { state.values = await call('settings_get'); applyTheme(); } catch (e) { return screen.replaceChildren(el('p', { class: 'hint err', role: 'alert' }, String(e))); }
  const view = el('div', { class: 'seg', role: 'group', 'aria-label': 'How many settings' },
    ['Simple', 'Everything'].map((label) => el('button', {
      type: 'button', 'aria-pressed': String((label === 'Everything') === state.all),
      onclick: () => { state.all = label === 'Everything'; drawSettings(screen); },
    }, label)));
  const rows = SETTINGS.filter((s) => state.all || s[4]).map(settingRow);
  screen.replaceChildren(
    el('div', { class: 'head' }, el('h2', {}, 'Settings'), view),
    el('div', { class: 'rows' }, rows),
    el('p', { class: 'note' }, 'Saved at once, the same as gremlan settings. A running connection uses them from its next start. Record keys by pressing them, or type them like leftctrl+leftalt+leftshift+g.'));
}

function settingRow([name, label, kind, hint]: Setting): HTMLElement {
  const row = el('div', { class: 'row' + (state.errors[name] ? ' bad' : '') });
  const hintLine = el('div', { class: 'hint' + (state.errors[name] ? ' err' : ''), role: state.errors[name] ? 'alert' : null }, state.errors[name] || hint);
  const save = async (value: string) => {
    try { await call('settings_set', { name, value }); delete state.errors[name]; }
    catch (e) { state.errors[name] = String(e); }
    drawSettings(need('screen'));
  };
  const control = Array.isArray(kind)
    ? el('div', { class: 'seg', role: 'group', 'aria-label': label }, kind.map((option) => el('button', {
        type: 'button', 'aria-pressed': String(state.values[name] === option), onclick: () => save(option),
      }, option)))
    : textControl(name, label, save, kind === 'keys');
  row.append(el('div', { class: 'line' }, el('div', { class: 'label' }, label), control), hintLine);
  return row;
}

function textControl(name: SettingName, label: string, save: (value: string) => void, keys: boolean): HTMLElement {
  const input = el('input', { type: 'text', 'aria-label': label, spellcheck: 'false' });
  input.value = state.values[name] ?? '';
  const button = el('button', { type: 'button', class: 'small', disabled: true, onclick: () => save(input.value) }, 'Save');
  input.addEventListener('input', () => { button.disabled = input.value === state.values[name]; });
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !button.disabled) save(input.value); });
  if (!keys) return el('span', { class: 'line' }, input, button);
  // Recording only fills the box: nothing is saved until Save.
  const record = el('button', { type: 'button', class: 'small', onclick: async () => {
    record.disabled = true;
    record.textContent = 'Press them…';
    try {
      input.value = await call('keys_record');
      button.disabled = input.value === state.values[name];
      if (!button.disabled) button.focus();
    } catch (e) { state.errors[name] = String(e); return drawSettings(need('screen')); }
    record.disabled = false;
    record.textContent = 'Record';
  } }, 'Record');
  return el('span', { class: 'line' }, input, record, button);
}

call('settings_get').then((v) => { state.values = v; applyTheme(); }).catch(() => {});

// ---- Running `gremlan control` as the terminal would (D-84). Home, Clipboard and Folder share
// its output; every button types the line a person would type in the terminal.
const run: { since: number; lines: string[]; running: boolean; exit: string | null } =
  { since: 0, lines: [], running: false, exit: null };

async function pollRun(): Promise<void> {
  const o = await call('run_poll', { since: run.since });
  run.since = o.next; run.running = o.running; run.exit = o.exit;
  run.lines.push(...o.lines);
  if (run.lines.length > 500) run.lines.splice(0, run.lines.length - 500);
  paintRun();
}

function paintRun(): void {
  need('lamp').style.background = run.running ? 'var(--olive)' : 'var(--edge)';
  need('status').textContent = run.running
    ? 'Controlling. The same as gremlan control in the terminal.'
    : 'Not connected.';
  const log = document.getElementById('log');
  if (log) {
    const stick = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
    const filter = log.dataset.filter;
    const shown = filter ? run.lines.filter((l) => l.toLowerCase().includes(filter)) : run.lines;
    log.textContent = shown.join('\n') + (run.exit ? '\n[' + run.exit + ']' : '');
    if (stick) log.scrollTop = log.scrollHeight;
  }
  type Control = HTMLButtonElement | HTMLInputElement | HTMLSelectElement;
  document.querySelectorAll<Control>('[data-idle]').forEach((b) => { b.disabled = run.running; });
  document.querySelectorAll<Control>('[data-live]').forEach((b) => { b.disabled = !run.running; });
  const idle = document.getElementById('idle');
  if (idle) idle.hidden = run.running;
}

const typed = async (line: string) => {
  try { await call('run_send', { line }); } catch (e) { run.lines.push('! ' + e); paintRun(); }
};

// The laptops by their layout names, or none (one laptop, by address, has no name to type).
async function laptopNames(): Promise<string[]> {
  try {
    const v = await call('settings_get');
    return v.layout === 'none' ? [] : v.layout.split(';').map((e) => e.trim().split('@')[0] ?? '').filter(Boolean);
  } catch (e) { return []; }
}

const cmd = (label: string, line: string, cls = 'small') =>
  el('button', { type: 'button', class: cls, 'data-live': '', onclick: () => typed(line) }, label);
const idleNote = () => el('p', { class: 'hint', id: 'idle' }, 'Start controlling on Home first; these buttons type into it.');
const logBox = (filter: string | null, label: string) => el('pre', { class: 'log', id: 'log', 'data-filter': filter || null, 'aria-live': 'polite', 'aria-label': label });

async function drawHome(screen: HTMLElement): Promise<void> {
  const input = el('input', { type: 'text', id: 'line', 'data-live': '', 'aria-label': 'Type a command', placeholder: 'e.g. laptop-a ls, all send', spellcheck: 'false' });
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && input.value.trim()) { typed(input.value.trim()); input.value = ''; } });
  screen.replaceChildren(
    el('div', { class: 'head' }, el('h2', {}, 'Home')),
    el('div', { class: 'actions' },
      el('button', { type: 'button', class: 'big', 'data-idle': '', onclick: async () => { run.lines = []; run.since = 0; run.exit = null; try { await call('run_start', { kind: 'control' }); } catch (e) { run.lines.push('! ' + e); } pollRun(); } }, 'Start controlling'),
      el('button', { type: 'button', class: 'big off', 'data-live': '', onclick: async () => { try { await call('run_stop'); } catch (e) { run.lines.push('! ' + e); } pollRun(); } }, 'Stop')),
    logBox(null, 'Output'),
    el('span', { class: 'line' }, input),
    el('p', { class: 'note' }, 'Connects to every laptop in your layout (Settings, Everything). Each laptop must run gremlan receive and allow control. Stop closes every connection and gives input back.'));
  paintRun();
}

// D-82: a row for each laptop, and one button for all of them.
async function drawClipboard(screen: HTMLElement): Promise<void> {
  const names = await laptopNames();
  const shortcut = (state.values['clipboard-shortcut'] || '').split('+').filter(Boolean);
  const rows = names.length
    ? names.map((n) => el('li', {}, el('div', { class: 'line' }, el('span', { class: 'label' }, n), cmd('Send to ' + n, n + ' send'), cmd('Get', n + ' get'))))
    : [el('li', {}, el('div', { class: 'line' }, el('span', { class: 'label' }, 'The laptop'), cmd('Send', 'send'), cmd('Get', 'get')))];
  screen.replaceChildren(
    el('div', { class: 'head' }, el('h2', {}, 'Clipboard')),
    idleNote(),
    el('ul', { class: 'devices' }, rows),
    names.length > 1 ? el('div', { class: 'actions' }, cmd('Send to all (' + names.length + ' laptops)', 'all send', 'big')) : '',
    el('p', { class: 'hint' }, 'The shortcut ', ...shortcut.map((k) => el('span', { class: 'k' }, k)), ' shares the clipboard of the machine the pointer is on: from this PC to every laptop, from a laptop to this PC.'),
    logBox('clipboard', 'Clipboard messages'));
  paintRun();
}

// The shared folder of one laptop, or all of them for an upload (D-82). Paths are typed: the
// window has no file picker (that would need another plugin).
async function drawFolder(screen: HTMLElement): Promise<void> {
  const names = await laptopNames();
  const pick = el('select', { 'aria-label': 'Laptop', 'data-live': '' }, names.length ? names.map((n) => el('option', { value: n }, n)) : [el('option', { value: '' }, 'The laptop')]);
  const field = (label: string, placeholder: string) => el('input', { type: 'text', 'aria-label': label, placeholder, spellcheck: 'false', 'data-live': '' });
  const there = field('Path in the laptop\'s folder', 'path there (empty: the top)');
  const here = field('File or folder on this PC', 'C:\\path\\on\\this\\PC');
  const to = (line: string) => (pick.value ? pick.value + ' ' : '') + line;
  const act = (label: string, make: () => string) => el('button', { type: 'button', class: 'small', 'data-live': '', onclick: () => { const line = make(); if (line) typed(line); } }, label);
  const quote = (p: string) => (/\s/.test(p) ? '"' + p + '"' : p);
  screen.replaceChildren(
    el('div', { class: 'head' }, el('h2', {}, 'Folder'), pick),
    idleNote(),
    el('div', { class: 'line' }, there,
      act('List', () => to(('ls ' + quote(there.value.trim())).trim())),
      act('Download', () => (there.value.trim() ? to('download ' + quote(there.value.trim())) : ''))),
    el('div', { class: 'line' }, here,
      act('Upload', () => (here.value.trim() ? to('upload ' + quote(here.value.trim())) : '')),
      names.length > 1 ? act('Upload to all', () => (here.value.trim() ? 'all upload ' + quote(here.value.trim()) : '')) : ''),
    el('div', { class: 'actions' }, cmd('Cancel', 'cancel')),
    logBox(null, 'Folder output'),
    el('p', { class: 'note' }, 'Downloads go to your Downloads folder. What each laptop allows was set when pairing; the laptop refuses anything else.'));
  paintRun();
}

// ---- Pair: the same pairing as `gremlan pair`, its questions asked here instead (D-77).
const QUESTIONS: Record<Exclude<Question['kind'], 'code'>, [title: string, ask: (name: string) => string]> = {
  input: ['Control this machine?', (n) => `May ${n} ask to control this machine's mouse and keyboard? You are still asked each time it connects.`],
  'clipboard-in': ['Fill this clipboard?', (n) => `May ${n} put text into this machine's clipboard?`],
  'clipboard-out': ['Receive this clipboard?', (n) => `May ${n} receive this machine's clipboard? Text a password manager marks as secret is never sent.`],
  folder: ['Use the shared folder?', (n) => `What may ${n} do with this machine's shared folder, if you share one? Modify also uploads, replaces and deletes.`],
};
let pairShown = '';

async function pollPair(): Promise<void> {
  if (TABS[state.tab] !== 'Pair') return;
  const view = await call('pair_view');
  const now = JSON.stringify(view);
  if (now !== pairShown) paintPair(view, now);
}

function drawPair(): Promise<void> { pairShown = ''; return pollPair(); }

function paintPair(view: PairView, now: string): void {
  pairShown = now;
  const screen = need('screen');
  const head = el('div', { class: 'head' }, el('h2', {}, 'Pair'));
  const start = async (begun: Promise<null>) => {
    try { await begun; } catch (e) { return paintPair({ busy: false, question: null, paired: null, error: String(e) }, ''); }
    return drawPair();
  };
  const q = view.question;
  if (q) {
    const say = (label: string, value: string, cls: string) => el('button', { type: 'button', class: cls, onclick: async () => {
      try { await call('pair_answer', { id: q.id, value }); } catch (e) { /* the next view says what is asked now */ }
      drawPair();
    } }, label);
    const no = 'big off';
    const body = q.kind === 'code'
      ? [el('p', { class: 'ask' }, `Pairing with ${q.name}. Does its screen show this code?`),
        el('div', { class: 'code', 'aria-label': 'Code ' + q.code.split('').join(' ') }, q.code.slice(0, 3) + ' ' + q.code.slice(3)),
        el('div', { class: 'actions' }, say('Same code', 'yes', no), say('Different', 'no', no)),
        el('p', { class: 'note' }, 'A different code means another device may be in between. Nothing is saved then.')]
      : [el('p', { class: 'ask label' }, QUESTIONS[q.kind][0]), el('p', { class: 'ask' }, QUESTIONS[q.kind][1](q.name)),
        el('div', { class: 'actions' }, q.kind === 'folder'
          ? [say('Nothing', 'none', no), say('Read', 'read', no), say('Modify', 'modify', no)]
          : [say('Allow', 'yes', no), say('Don\'t allow', 'no', no)])];
    return screen.replaceChildren(head, ...body);
  }
  if (view.busy) {
    return screen.replaceChildren(head, el('p', { class: 'ask', role: 'status' }, 'Waiting for the other device…'),
      el('p', { class: 'note' }, 'It gives up after 2 minutes. Answer on the other device too.'));
  }
  const address = el('input', { type: 'text', 'aria-label': 'The other device\'s address', placeholder: '192.0.2.11', spellcheck: 'false' });
  const connect = () => start(call('pair_connect', { address: address.value }));
  address.addEventListener('keydown', (e) => { if (e.key === 'Enter') connect(); });
  return screen.replaceChildren(head,
    view.paired ? el('p', { class: 'ask', role: 'status' }, `Paired with ${view.paired}. See Devices for what it may do.`) : '',
    view.error ? el('p', { class: 'hint err', role: 'alert' }, view.error) : '',
    el('p', { class: 'ask' }, 'One device waits, the other connects to it. It works with gremlan pair in a terminal too.'),
    el('ul', { class: 'devices' },
      el('li', {}, el('div', { class: 'line' }, el('span', { class: 'label' }, 'This device waits'), el('button', { type: 'button', class: 'small', onclick: () => start(call('pair_listen')) }, 'Wait'))),
      el('li', {}, el('div', { class: 'line' }, el('span', { class: 'label' }, 'Connect to'), address, el('button', { type: 'button', class: 'small', onclick: connect }, 'Connect')))),
    el('p', { class: 'note' }, 'Only the device that waits can be controlled by the other. Pairing again replaces what the other device was allowed.'));
}

setInterval(() => { pollRun().catch(() => {}); pollPair().catch(() => {}); }, 400);

drawTabs();
show(0);
