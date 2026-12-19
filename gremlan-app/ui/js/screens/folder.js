// Folder: the shared folder of one laptop, or of all of them for an upload (D-82). Paths are
// typed: the window has no file picker (that would need another plugin).
import { actions, button, el, heading, line, note, textInput } from '../dom.js';
import { logBox, startFirst, typeButton, typeLine, WHILE_RUNNING } from '../run.js';
import { laptopNames, loadSettings } from '../settings.js';
export const folder = {
    label: 'Folder',
    async draw() {
        await loadSettings();
        const names = laptopNames();
        const laptop = laptopPicker(names);
        const there = textInput('Path in the laptop\'s folder', { placeholder: 'path there (empty: the top)', ...WHILE_RUNNING });
        const here = textInput('File or folder on this PC', { placeholder: 'C:\\path\\on\\this\\PC', ...WHILE_RUNNING });
        const list = () => typeLine(words(laptop.value, 'ls', quoted(there)));
        const download = () => {
            if (quoted(there))
                void typeLine(words(laptop.value, 'download', quoted(there)));
        };
        const uploadTo = (target) => {
            if (quoted(here))
                void typeLine(words(target, 'upload', quoted(here)));
        };
        return [
            heading('Folder', laptop),
            startFirst(),
            line(there, button('List', list, 'small', WHILE_RUNNING), button('Download', download, 'small', WHILE_RUNNING)),
            line(here, button('Upload', () => uploadTo(laptop.value), 'small', WHILE_RUNNING), names.length > 1
                ? button('Upload to all', () => uploadTo('all'), 'small', WHILE_RUNNING)
                : ''),
            actions(typeButton('Cancel', 'cancel')),
            logBox('Folder output'),
            note('Downloads go to your Downloads folder. What each laptop allows was set when pairing; '
                + 'the laptop refuses anything else.'),
        ];
    },
};
/** With no names its value is empty: the command goes to the only laptop. */
const laptopPicker = (names) => el('select', { 'aria-label': 'Laptop', ...WHILE_RUNNING }, names.length > 0
    ? names.map((name) => el('option', { value: name }, name))
    : el('option', { value: '' }, 'The laptop'));
/** The path typed in `input`, in quotes if it has spaces. */
function quoted(input) {
    const path = input.value.trim();
    return /\s/.test(path) ? `"${path}"` : path;
}
const words = (...parts) => parts.filter((part) => part !== '').join(' ');
