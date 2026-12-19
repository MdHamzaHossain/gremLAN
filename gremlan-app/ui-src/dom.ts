// Making page elements. Text always goes in as text, so a device's name can't become markup.

export type Kid = Node | string;
type Attributes = Record<string, string | boolean | null | undefined>;

/** Make an element. `true` sets an attribute without a value; `false` and `null` leave it out. */
export function el<Tag extends keyof HTMLElementTagNameMap>(
  tag: Tag,
  attributes: Attributes = {},
  ...kids: (Kid | Kid[])[]
): HTMLElementTagNameMap[Tag] {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) {
    if (value === false || value == null) continue;
    element.setAttribute(name, value === true ? '' : value);
  }
  element.append(...kids.flat());
  return element;
}

/** An element that is always on the page. */
export function need(id: string): HTMLElement {
  const found = document.getElementById(id);
  if (!found) throw new Error(`#${id} is missing from the page`);
  return found;
}

// ---- The pieces the screens share

export function button(
  label: string,
  onClick: () => unknown,
  look: 'small' | 'big' | 'big off' | null = 'small',
  attributes: Attributes = {},
): HTMLButtonElement {
  const made = el('button', { type: 'button', class: look, ...attributes }, label);
  made.addEventListener('click', () => { onClick(); });
  return made;
}

export function textInput(
  label: string,
  attributes: Attributes = {},
  onEnter?: () => unknown,
): HTMLInputElement {
  const input = el('input', {
    type: 'text', 'aria-label': label, spellcheck: 'false', ...attributes,
  });
  if (onEnter) {
    input.addEventListener('keydown', (event) => { if (event.key === 'Enter') onEnter(); });
  }
  return input;
}

/** Buttons side by side, of which one is chosen. */
export function choice(
  label: string,
  options: readonly string[],
  chosen: string | undefined,
  onChoose: (option: string) => unknown,
): HTMLElement {
  return el('div', { class: 'seg', role: 'group', 'aria-label': label },
    options.map((option) => button(option, () => onChoose(option), null, {
      'aria-pressed': String(option === chosen),
    })));
}

export const heading = (title: string, ...beside: Kid[]) =>
  el('div', { class: 'head' }, el('h2', {}, title), ...beside);

export const line = (...kids: Kid[]) => el('div', { class: 'line' }, ...kids);

/** A line in a list: a name on the left, its controls on the right. */
export const listItem = (name: string, ...controls: Kid[]) =>
  el('li', {}, line(el('span', { class: 'label' }, name), ...controls));

export const actions = (...buttons: Kid[]) => el('div', { class: 'actions' }, ...buttons);

export const note = (text: string) => el('p', { class: 'note' }, text);

export const errorLine = (text: string) => el('p', { class: 'hint err', role: 'alert' }, text);
