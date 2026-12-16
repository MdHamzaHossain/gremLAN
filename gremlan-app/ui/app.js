'use strict';
// The window decides nothing: every change goes through the same core as `gremlan settings`.
const call = (name, args) => window.__TAURI__.core.invoke(name, args);

const TABS = ['Home', 'Devices', 'Pair', 'Clipboard', 'Folder', 'Settings'];
const TERMINAL = {
  Pair: 'Pairing asks questions on both machines, so it runs in the terminal for now: gremlan pair --listen on the laptop, then gremlan pair <laptop-ip> here.',
};

// name, label, kind, hint. `simple` rows show in the short view.
const SETTINGS = [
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

const state = { tab: 1, all: false, values: {}, errors: {} };
const $ = (id) => document.getElementById(id);
const el = (tag, attrs = {}, ...kids) => {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') node.className = v;
    else if (k.startsWith('on')) node.addEventListener(k.slice(2), v);
    else if (v !== false && v != null) node.setAttribute(k, v === true ? '' : v);
  }
  for (const kid of kids.flat()) node.append(kid);
  return node;
};

const applyTheme = () => { document.documentElement.dataset.theme = state.values.theme || 'system'; };

function drawTabs() {
  const tabs = $('tabs');
  tabs.replaceChildren(...TABS.map((label, i) => el('button', {
    type: 'button', role: 'tab', 'aria-selected': String(i === state.tab),
    onclick: () => show(i),
  }, el('span', { class: 'm' }, String(i + 1)), el('span', {}, label))));
}

async function show(tab) {
  state.tab = tab;
  drawTabs();
  const screen = $('screen');
  const label = TABS[tab];
  if (label === 'Devices') return drawDevices(screen);
  if (label === 'Settings') return drawSettings(screen);
  if (label === 'Home') return drawHome(screen);
  if (label === 'Clipboard') return drawClipboard(screen);
  if (label === 'Folder') return drawFolder(screen);
  screen.replaceChildren(el('div', { class: 'head' }, el('h2', {}, label)), el('p', { class: 'empty' }, TERMINAL[label]));
}

async function drawDevices(screen) {
  let info;
  try { info = await call('devices_list'); } catch (e) { return screen.replaceChildren(el('p', { class: 'hint err', role: 'alert' }, String(e))); }
  const list = info.paired.length
    ? el('ul', { class: 'devices' }, info.paired.map((d) => el('li', {},
        el('div', { class: 'line' }, el('span', { class: 'label' }, d.name)),
        el('div', { class: 'hint' }, 'May: ' + d.may),
        el('div', { class: 'm' }, d.fingerprint))))
    : el('p', { class: 'empty' }, 'No paired devices yet. Pair one in the terminal: gremlan pair <laptop-ip>');
  screen.replaceChildren(
    el('div', { class: 'head' }, el('h2', {}, 'Devices')),
    list,
    el('p', { class: 'note' }, 'This device: ' + info.this_device),
    el('p', { class: 'note' }, 'Files: ' + info.folder));
}

async function drawSettings(screen) {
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
    el('p', { class: 'note' }, 'Saved at once, the same as gremlan settings. A running connection uses them from its next start. Type keys like leftctrl+leftalt+leftshift+g; recording them comes later.'));
}

function settingRow([name, label, kind, hint]) {
  const row = el('div', { class: 'row' + (state.errors[name] ? ' bad' : '') });
  const hintLine = el('div', { class: 'hint' + (state.errors[name] ? ' err' : ''), role: state.errors[name] ? 'alert' : null }, state.errors[name] || hint);
  const save = async (value) => {
    try { await call('settings_set', { name, value }); delete state.errors[name]; }
    catch (e) { state.errors[name] = String(e); }
    drawSettings($('screen'));
  };
  const control = Array.isArray(kind)
    ? el('div', { class: 'seg', role: 'group', 'aria-label': label }, kind.map((option) => el('button', {
        type: 'button', 'aria-pressed': String(state.values[name] === option), onclick: () => save(option),
      }, option)))
    : textControl(name, label, save);
  row.append(el('div', { class: 'line' }, el('div', { class: 'label' }, label), control), hintLine);
  return row;
}

function textControl(name, label, save) {
  const input = el('input', { type: 'text', 'aria-label': label, value: state.errors[name] ? '' : state.values[name], spellcheck: 'false' });
  input.value = state.values[name];
  const button = el('button', { type: 'button', class: 'small', disabled: true, onclick: () => save(input.value) }, 'Save');
  input.addEventListener('input', () => { button.disabled = input.value === state.values[name]; });
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !button.disabled) save(input.value); });
  return el('span', { class: 'line' }, input, button);
}

call('settings_get').then((v) => { state.values = v; applyTheme(); }).catch(() => {});

// ---- Running `gremlan control` as the terminal would (D-84). Home, Clipboard and Folder share
// its output; every button types the line a person would type in the terminal.
const run = { since: 0, lines: [], running: false, exit: null };

async function pollRun() {
  const o = await call('run_poll', { since: run.since });
  run.since = o.next; run.running = o.running; run.exit = o.exit;
  run.lines.push(...o.lines);
  if (run.lines.length > 500) run.lines.splice(0, run.lines.length - 500);
  paintRun();
}

function paintRun() {
  document.querySelector('.lamp').style.background = run.running ? 'var(--olive)' : 'var(--edge)';
  document.querySelector('.strip span:last-child').textContent = run.running
    ? 'Controlling. The same as gremlan control in the terminal.'
    : 'Not connected.';
  const log = $('log');
  if (log) {
    const stick = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
    const shown = log.dataset.filter ? run.lines.filter((l) => new RegExp(log.dataset.filter, 'i').test(l)) : run.lines;
    log.textContent = shown.join('\n') + (run.exit ? '\n[' + run.exit + ']' : '');
    if (stick) log.scrollTop = log.scrollHeight;
  }
  if ($('start')) { $('start').disabled = run.running; $('stop').disabled = !run.running; }
  document.querySelectorAll('[data-cmd], [data-live]').forEach((b) => { b.disabled = !run.running; });
  const idle = $('idle');
  if (idle) idle.hidden = run.running;
}

const typed = async (line) => {
  try { await call('run_send', { line }); } catch (e) { run.lines.push('! ' + e); paintRun(); }
};

/// The laptops by their layout names, or none (one laptop, by address, has no name to type).
async function laptopNames() {
  try {
    const v = await call('settings_get');
    return v.layout === 'none' ? [] : v.layout.split(';').map((e) => e.trim().split('@')[0]).filter(Boolean);
  } catch (e) { return []; }
}

const cmd = (label, line, cls = 'small') =>
  el('button', { type: 'button', class: cls, 'data-cmd': line, onclick: () => typed(line) }, label);
const idleNote = () => el('p', { class: 'hint', id: 'idle' }, 'Start controlling on Home first; these buttons type into it.');
const logBox = (filter, label) => el('pre', { class: 'log', id: 'log', 'data-filter': filter || null, 'aria-live': 'polite', 'aria-label': label });

async function drawHome(screen) {
  const input = el('input', { type: 'text', id: 'line', 'data-live': '', 'aria-label': 'Type a command', placeholder: 'e.g. laptop-a ls, all send', spellcheck: 'false' });
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && input.value.trim()) { typed(input.value.trim()); input.value = ''; } });
  screen.replaceChildren(
    el('div', { class: 'head' }, el('h2', {}, 'Home')),
    el('div', { class: 'actions' },
      el('button', { type: 'button', class: 'big', id: 'start', onclick: async () => { run.lines = []; run.since = 0; run.exit = null; try { await call('run_start', { kind: 'control' }); } catch (e) { run.lines.push('! ' + e); } pollRun(); } }, 'Start controlling'),
      el('button', { type: 'button', class: 'big off', id: 'stop', onclick: async () => { try { await call('run_stop'); } catch (e) { run.lines.push('! ' + e); } pollRun(); } }, 'Stop')),
    logBox(null, 'Output'),
    el('span', { class: 'line' }, input),
    el('p', { class: 'note' }, 'Connects to every laptop in your layout (Settings, Everything). Each laptop must run gremlan receive and allow control. Stop closes every connection and gives input back.'));
  paintRun();
}

// D-82: a row for each laptop, and one button for all of them.
async function drawClipboard(screen) {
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
async function drawFolder(screen) {
  const names = await laptopNames();
  const pick = el('select', { 'aria-label': 'Laptop', 'data-live': '' }, names.length ? names.map((n) => el('option', { value: n }, n)) : [el('option', { value: '' }, 'The laptop')]);
  const field = (label, placeholder) => el('input', { type: 'text', 'aria-label': label, placeholder, spellcheck: 'false', 'data-live': '' });
  const there = field('Path in the laptop\'s folder', 'path there (empty: the top)');
  const here = field('File or folder on this PC', 'C:\\path\\on\\this\\PC');
  const to = (line) => (pick.value ? pick.value + ' ' : '') + line;
  const act = (label, make, cls = 'small') => el('button', { type: 'button', class: cls, 'data-live': '', onclick: () => { const line = make(); if (line) typed(line); } }, label);
  const quote = (p) => (/\s/.test(p) ? '"' + p + '"' : p);
  screen.replaceChildren(
    el('div', { class: 'head' }, el('h2', {}, 'Folder'), pick),
    idleNote(),
    el('div', { class: 'line' }, there,
      act('List', () => to(('ls ' + quote(there.value.trim())).trim())),
      act('Download', () => there.value.trim() && to('download ' + quote(there.value.trim())))),
    el('div', { class: 'line' }, here,
      act('Upload', () => here.value.trim() && to('upload ' + quote(here.value.trim()))),
      names.length > 1 ? act('Upload to all', () => here.value.trim() && 'all upload ' + quote(here.value.trim())) : ''),
    el('div', { class: 'actions' }, cmd('Cancel', 'cancel')),
    logBox(null, 'Folder output'),
    el('p', { class: 'note' }, 'Downloads go to your Downloads folder. What each laptop allows was set when pairing; the laptop refuses anything else.'));
  paintRun();
}

setInterval(() => { pollRun().catch(() => {}); }, 400);

drawTabs();
show(0);
