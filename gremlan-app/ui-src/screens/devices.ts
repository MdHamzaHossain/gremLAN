// Devices: who is paired with this machine, and what each may do here. Read only.

import { el, heading, line, note } from '../dom.js';
import type { Screen } from '../page.js';
import { call, type Device } from '../rust.js';

export const devices: Screen = {
  label: 'Devices',
  async draw() {
    const info = await call('devices_list');
    return [
      heading('Devices'),
      info.paired.length > 0
        ? el('ul', { class: 'devices' }, info.paired.map(deviceItem))
        : el('p', { class: 'empty' }, 'No paired devices yet. Pair one on the Pair tab.'),
      note('This device: ' + info.this_device),
      note('Files: ' + info.folder),
    ];
  },
};

const deviceItem = (device: Device) =>
  el('li', {},
    line(el('span', { class: 'label' }, device.name)),
    el('div', { class: 'hint' }, 'May: ' + device.may),
    el('div', { class: 'm' }, device.fingerprint));
