// What the Settings screen says about each setting. To add one, add it here and in rust.ts.
export const ROWS = [
    {
        name: 'hotkey',
        label: 'Switch hotkey',
        kind: 'keys',
        hint: 'Moves input between this PC and a laptop; with several, goes to the next. '
            + 'Always brings it back.',
        simple: true,
    },
    {
        name: 'home',
        label: 'Home key',
        kind: 'keys',
        hint: 'Input back to this PC in one press, from any laptop.',
        simple: true,
    },
    {
        name: 'killswitch',
        label: 'Kill switch',
        kind: 'keys',
        hint: 'Input back at once and every laptop disconnects. They must allow again.',
        simple: true,
    },
    {
        name: 'clipboard',
        label: 'Clipboard when crossing',
        kind: ['manual', 'auto'],
        hint: 'Auto shares on crossing, only when something new was copied.',
        simple: true,
    },
    {
        name: 'theme',
        label: 'Window colours',
        kind: ['system', 'light', 'dark'],
        hint: 'system follows Windows. Only this window uses it.',
        simple: true,
    },
    {
        name: 'share',
        label: 'Shared folder',
        kind: 'text',
        hint: 'The one folder paired devices may use, as each was allowed when pairing. none '
            + 'shares nothing.',
        simple: true,
    },
    {
        name: 'edge',
        label: 'Crossing out of this screen',
        kind: 'text',
        hint: 'auto crosses on touch, or keys that must be held, like leftctrl.',
        simple: false,
    },
    {
        name: 'clipboard-shortcut',
        label: 'Clipboard shortcut',
        kind: 'keys',
        hint: 'Sends the clipboard of the machine the pointer is on.',
        simple: false,
    },
    {
        name: 'clipboard-ignore',
        label: 'Programs whose copies never leave',
        kind: 'text',
        hint: 'File names, comma-separated.',
        simple: false,
    },
    {
        name: 'notifications',
        label: 'Notifications on this machine',
        kind: ['on', 'off'],
        hint: 'Only matters when this machine is controlled.',
        simple: false,
    },
    {
        name: 'discoverable',
        label: 'Let other devices find this one',
        kind: ['on', 'off'],
        hint: 'Only while pairing or receiving. They see its name.',
        simple: false,
    },
    {
        name: 'extend-window',
        label: 'Seconds to extend control',
        kind: 'text',
        hint: 'After a grant runs out; 0 never asks. Set on the laptop.',
        simple: false,
    },
    {
        name: 'receive-timeout',
        label: 'Minutes receive waits idle',
        kind: 'text',
        hint: '0 never stops. Set on the laptop.',
        simple: false,
    },
    {
        name: 'layout',
        label: 'Laptop layout',
        kind: 'text',
        hint: 'name@address right|left|above|below [of name] [+/-pixels], split by ;  none '
            + 'for no layout.',
        simple: false,
    },
];
