// The saved settings, as last read. Only the Rust side checks and saves them.

import { call, type SettingName } from './rust.js';

export const settings: Partial<Record<SettingName, string>> = {};

/** Read them again, and use the theme they name. */
export async function loadSettings(): Promise<void> {
  Object.assign(settings, await call('settings_get'));
  document.documentElement.dataset.theme = settings.theme || 'system';
}

/**
 * The laptops' names in the saved layout (`name@address side; ...`). With one laptop, given by
 * its address, there is no name to type.
 */
export function laptopNames(): string[] {
  const { layout } = settings;
  if (!layout || layout === 'none') return [];
  return layout
    .split(';')
    .map((entry) => entry.trim().split('@')[0] ?? '')
    .filter((name) => name !== '');
}
