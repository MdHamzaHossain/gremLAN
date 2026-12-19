// Pair: the same pairing as `gremlan pair`, with its questions asked here instead (D-77).
// The pairing itself runs on the Rust side. `pair_view` says how far it is, and we show that.

import {
  actions, button, el, errorLine, heading, listItem, note, textInput, type Kid,
} from '../dom.js';
import { redraw, type Screen } from '../page.js';
import { call, type PairView, type Question } from '../rust.js';

/** The view on the page, to notice when it changes. */
let shown = '';
/** Why the last Wait or Connect didn't start. */
let startError: string | null = null;
let address = '';

export const pair: Screen = {
  label: 'Pair',
  async draw() {
    const view = await call('pair_view');
    shown = JSON.stringify(view);
    return [heading('Pair'), ...content(view)];
  },
  async poll() {
    const view = await call('pair_view');
    if (JSON.stringify(view) !== shown) await redraw(pair);
  },
};

function content(view: PairView): Kid[] {
  const { question } = view;
  if (question) return question.kind === 'code' ? compareCodes(question) : askPermission(question);
  if (view.busy) return waiting();
  return startForm(view);
}

// ---- Step 1: one device waits, the other connects

function startForm(view: PairView): Kid[] {
  const connect = () => start(call('pair_connect', { address }));
  const input = textInput('The other device\'s address', { placeholder: '192.0.2.11' }, connect);
  input.value = address;
  input.addEventListener('input', () => { address = input.value; });

  const error = startError ?? view.error;
  return [
    view.paired
      ? el('p', { class: 'ask', role: 'status' },
          `Paired with ${view.paired}. See Devices for what it may do.`)
      : '',
    error ? errorLine(error) : '',
    el('p', { class: 'ask' },
      'One device waits, the other connects to it. It works with gremlan pair in a terminal too.'),
    el('ul', { class: 'devices' },
      listItem('This device waits', button('Wait', () => start(call('pair_listen')))),
      listItem('Connect to', input, button('Connect', connect))),
    note('Each device is asked what the other may do on it. Pairing again replaces what the '
      + 'other device was allowed.'),
  ];
}

async function start(begun: Promise<null>): Promise<void> {
  startError = null;
  try {
    await begun;
  } catch (error) {
    startError = String(error);
  }
  await redraw(pair);
}

const waiting = (): Kid[] => [
  el('p', { class: 'ask', role: 'status' }, 'Waiting for the other device…'),
  note('It gives up after 2 minutes. Answer on the other device too.'),
];

// ---- Step 2: is it really the other device?

const compareCodes = (question: Question): Kid[] => [
  el('p', { class: 'ask' }, `Pairing with ${question.name}. Does its screen show this code?`),
  el('div', { class: 'code', 'aria-label': 'Code ' + question.code.split('').join(' ') },
    `${question.code.slice(0, 3)} ${question.code.slice(3)}`),
  actions(
    answerButton(question, 'Same code', 'yes'),
    answerButton(question, 'Different', 'no')),
  note('A different code means another device may be in between. Nothing is saved then.'),
];

// ---- Step 3: what may it do here?

type Permission = Exclude<Question['kind'], 'code'>;

const PERMISSIONS: Record<Permission, { title: string; ask: (name: string) => string }> = {
  input: {
    title: 'Control this machine?',
    ask: (name) => `May ${name} ask to control this machine's mouse and keyboard? You are still `
      + 'asked each time it connects.',
  },
  'clipboard-in': {
    title: 'Fill this clipboard?',
    ask: (name) => `May ${name} put text into this machine's clipboard?`,
  },
  'clipboard-out': {
    title: 'Receive this clipboard?',
    ask: (name) => `May ${name} receive this machine's clipboard? Text a password manager marks `
      + 'as secret is never sent.',
  },
  folder: {
    title: 'Use the shared folder?',
    ask: (name) => `What may ${name} do with this machine's shared folder, if you share one? `
      + 'Modify also uploads, replaces and deletes.',
  },
};

function askPermission(question: Question): Kid[] {
  const { title, ask } = PERMISSIONS[question.kind as Permission];
  const answers = question.kind === 'folder'
    ? [['Nothing', 'none'], ['Read', 'read'], ['Modify', 'modify']] as const
    : [['Allow', 'yes'], ['Don\'t allow', 'no']] as const;
  return [
    el('p', { class: 'ask label' }, title),
    el('p', { class: 'ask' }, ask(question.name)),
    actions(...answers.map(([label, value]) => answerButton(question, label, value))),
  ];
}

// All answers look the same: pairing shouldn't push anyone towards yes.
const answerButton = (question: Question, label: string, value: string) =>
  button(label, async () => {
    // Too late? Then the next view says what is asked now.
    await call('pair_answer', { id: question.id, value }).catch(() => {});
    await redraw(pair);
  }, 'big off');
