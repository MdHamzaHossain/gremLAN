// Everything the page can ask the Rust side for. The commands are in src/main.rs; the shapes of
// their answers are in src/lib.rs and src/pair.rs.

export type SettingName =
  | 'hotkey' | 'home' | 'killswitch'
  | 'clipboard' | 'clipboard-shortcut' | 'clipboard-ignore'
  | 'edge' | 'layout' | 'share' | 'theme'
  | 'notifications' | 'discoverable' | 'extend-window' | 'receive-timeout';

export interface Device {
  name: string;
  may: string;
  fingerprint: string;
}

export interface Devices {
  this_device: string;
  folder: string;
  paired: Device[];
}

/** What `gremlan control` printed since the last time we asked. */
export interface Output {
  lines: string[];
  /** Send this back as `since` next time. */
  next: number;
  running: boolean;
  /** How it ended, once it has. */
  exit: string | null;
}

export interface Question {
  id: number;
  kind: 'code' | 'input' | 'clipboard-in' | 'clipboard-out' | 'folder';
  name: string;
  code: string;
}

export interface PairView {
  busy: boolean;
  question: Question | null;
  paired: string | null;
  error: string | null;
}

/** Each command: what it takes, then what it answers. */
interface Commands {
  settings_get: [undefined, Record<SettingName, string>];
  settings_set: [{ name: SettingName; value: string }, string];
  keys_record: [undefined, string];
  devices_list: [undefined, Devices];
  run_start: [{ kind: 'control' | 'receive' }, null];
  run_send: [{ line: string }, null];
  run_stop: [undefined, null];
  run_poll: [{ since: number }, Output];
  pair_listen: [undefined, null];
  pair_connect: [{ address: string }, null];
  pair_view: [undefined, PairView];
  pair_answer: [{ id: number; value: string }, null];
}

type Arguments<Name extends keyof Commands> =
  Commands[Name][0] extends undefined ? [] : [Commands[Name][0]];

declare global {
  interface Window {
    __TAURI__: { core: { invoke(name: string, args?: object): Promise<unknown> } };
  }
}

/** Ask the Rust side. Fails with a message for the person when it can't or won't. */
export function call<Name extends keyof Commands>(
  name: Name,
  ...args: Arguments<Name>
): Promise<Commands[Name][1]> {
  return window.__TAURI__.core.invoke(name, args[0]) as Promise<Commands[Name][1]>;
}
