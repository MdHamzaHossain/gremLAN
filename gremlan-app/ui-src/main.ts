// Start here. The window decides nothing: every change goes through the same core as the
// terminal's commands. README.md beside this file shows how the files fit together.

import { el, need } from './dom.js';
import { pollScreen, show, type Screen } from './page.js';
import { pollRun } from './run.js';
import { clipboard } from './screens/clipboard.js';
import { devices } from './screens/devices.js';
import { folder } from './screens/folder.js';
import { home } from './screens/home.js';
import { pair } from './screens/pair.js';
import { settingsScreen } from './screens/settings.js';
import { loadSettings } from './settings.js';

const POLL_MS = 400;
const SCREENS: Screen[] = [home, devices, pair, clipboard, folder, settingsScreen];

function open(screen: Screen): void {
  drawTabs(screen);
  void show(screen);
}

function drawTabs(selected: Screen): void {
  need('tabs').replaceChildren(...SCREENS.map((screen, i) => {
    const tab = el('button',
      { type: 'button', role: 'tab', 'aria-selected': String(screen === selected) },
      el('span', { class: 'm' }, String(i + 1)),
      el('span', {}, screen.label));
    tab.addEventListener('click', () => open(screen));
    return tab;
  }));
}

// A failed poll needs no message: the next one is a moment away.
const ignore = () => {};

loadSettings().catch(ignore); // for the theme
open(home);
setInterval(() => {
  pollRun().catch(ignore);
  pollScreen().catch(ignore);
}, POLL_MS);
