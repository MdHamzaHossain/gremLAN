// Puts one screen on the page. A screen only says what it contains; nothing else draws it.

import { errorLine, need, type Kid } from './dom.js';
import { paintRun } from './run.js';

export interface Screen {
  label: string;
  /** What the screen contains now. If this fails, the message is shown instead. */
  draw(): Kid[] | Promise<Kid[]>;
  /** Called a few times a second while the screen is showing. */
  poll?(): Promise<void>;
}

let showing: Screen | null = null;
let draws = 0;

export async function show(screen: Screen): Promise<void> {
  showing = screen;
  const thisDraw = ++draws;

  let content: Kid[];
  try {
    content = await screen.draw();
  } catch (error) {
    content = [errorLine(String(error))];
  }

  // Another tab was opened, or this one drawn again, while we waited: that one counts.
  if (thisDraw !== draws) return;
  need('screen').replaceChildren(...content);
  paintRun();
}

/** Draw `screen` again because something changed, unless the person has left it. */
export async function redraw(screen: Screen): Promise<void> {
  if (showing === screen) await show(screen);
}

export async function pollScreen(): Promise<void> {
  await showing?.poll?.();
}
