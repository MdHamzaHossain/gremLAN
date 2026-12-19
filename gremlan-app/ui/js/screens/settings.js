// Settings: one row for each, saved at once, as `gremlan settings` does.
import { button, choice, el, heading, note, textInput } from '../dom.js';
import { redraw } from '../page.js';
import { call } from '../rust.js';
import { loadSettings, settings } from '../settings.js';
import { ROWS } from './settings-rows.js';
let everything = false;
/** Why a setting was refused, until it is saved. */
const errors = {};
export const settingsScreen = {
    label: 'Settings',
    async draw() {
        await loadSettings();
        const rows = ROWS.filter((row) => everything || row.simple);
        return [
            heading('Settings', viewChoice()),
            el('div', { class: 'rows' }, rows.map(rowElement)),
            note('Saved at once, the same as gremlan settings. A running connection uses them from its '
                + 'next start. Record keys by pressing them, or type them like '
                + 'leftctrl+leftalt+leftshift+g.'),
        ];
    },
};
const viewChoice = () => choice('How many settings', ['Simple', 'Everything'], everything ? 'Everything' : 'Simple', (view) => {
    everything = view === 'Everything';
    return redraw(settingsScreen);
});
async function save(name, value) {
    try {
        await call('settings_set', { name, value });
        delete errors[name];
    }
    catch (error) {
        errors[name] = String(error);
    }
    await redraw(settingsScreen);
}
// ---- One row
function rowElement(row) {
    const error = errors[row.name];
    return el('div', { class: error ? 'row bad' : 'row' }, el('div', { class: 'line' }, el('div', { class: 'label' }, row.label), control(row)), error
        ? el('div', { class: 'hint err', role: 'alert' }, error)
        : el('div', { class: 'hint' }, row.hint));
}
function control(row) {
    if (row.kind === 'text' || row.kind === 'keys')
        return textControl(row);
    return choice(row.label, row.kind, settings[row.name], (value) => save(row.name, value));
}
/** A text box with Save, and for keys also Record. */
function textControl({ name, label, kind }) {
    const changed = () => input.value !== settings[name];
    const saveIt = () => { if (changed())
        void save(name, input.value); };
    const input = textInput(label, {}, saveIt);
    input.value = settings[name] ?? '';
    const saveButton = button('Save', saveIt, 'small', { disabled: true });
    input.addEventListener('input', () => { saveButton.disabled = !changed(); });
    if (kind === 'text')
        return el('span', { class: 'line' }, input, saveButton);
    // Recording only fills the box: nothing is saved until Save.
    const record = button('Record', async () => {
        record.disabled = true;
        record.textContent = 'Press them…';
        try {
            input.value = await call('keys_record');
        }
        catch (error) {
            errors[name] = String(error);
            await redraw(settingsScreen);
            return;
        }
        record.disabled = false;
        record.textContent = 'Record';
        saveButton.disabled = !changed();
        if (changed())
            saveButton.focus();
    });
    return el('span', { class: 'line' }, input, record, saveButton);
}
