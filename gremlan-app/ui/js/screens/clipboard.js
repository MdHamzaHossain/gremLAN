// Clipboard: send it to one laptop, or to all of them (D-82).
import { actions, el, heading, listItem } from '../dom.js';
import { logBox, startFirst, typeButton } from '../run.js';
import { laptopNames, loadSettings, settings } from '../settings.js';
export const clipboard = {
    label: 'Clipboard',
    async draw() {
        await loadSettings();
        const names = laptopNames();
        return [
            heading('Clipboard'),
            startFirst(),
            el('ul', { class: 'devices' }, names.length > 0
                ? names.map((name) => listItem(name, typeButton('Send', `${name} send`)))
                : listItem('The laptop', typeButton('Send', 'send'))),
            names.length > 1
                ? actions(typeButton(`Send to all (${names.length} laptops)`, 'all send', 'big'))
                : '',
            shortcutHint(),
            logBox('Clipboard messages', 'clipboard'),
        ];
    },
};
function shortcutHint() {
    const keys = (settings['clipboard-shortcut'] ?? '').split('+').filter((key) => key !== '');
    return el('p', { class: 'hint' }, 'The shortcut ', keys.map((key) => el('span', { class: 'k' }, key)), ' sends the clipboard of the machine the pointer is on: from this PC to every laptop, from '
        + 'a laptop to this PC.');
}
