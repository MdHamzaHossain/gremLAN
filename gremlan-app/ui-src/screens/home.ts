// Home: start and stop `gremlan control`, read its output, type a command.

import { actions, button, el, heading, note, textInput } from '../dom.js';
import type { Screen } from '../page.js';
import {
  logBox, startControl, stopControl, typeLine, WHILE_RUNNING, WHILE_STOPPED,
} from '../run.js';

export const home: Screen = {
  label: 'Home',
  draw: () => [
    heading('Home'),
    actions(
      button('Start controlling', startControl, 'big', WHILE_STOPPED),
      button('Stop', stopControl, 'big off', WHILE_RUNNING)),
    logBox('Output'),
    el('span', { class: 'line' }, commandInput()),
    note('Connects to every laptop in your layout (Settings, Everything). Each laptop must run '
      + 'gremlan receive and allow control. Stop closes every connection and gives input back.'),
  ],
};

function commandInput(): HTMLInputElement {
  const sendIt = () => {
    const text = input.value.trim();
    if (!text) return;
    input.value = '';
    void typeLine(text);
  };
  const input = textInput('Type a command',
    { placeholder: 'e.g. laptop-a ls, all send', ...WHILE_RUNNING }, sendIt);
  return input;
}
