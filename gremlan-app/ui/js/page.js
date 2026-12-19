// Puts one screen on the page. A screen only says what it contains; nothing else draws it.
import { errorLine, need } from './dom.js';
import { paintRun } from './run.js';
let showing = null;
let draws = 0;
export async function show(screen) {
    showing = screen;
    const thisDraw = ++draws;
    let content;
    try {
        content = await screen.draw();
    }
    catch (error) {
        content = [errorLine(String(error))];
    }
    // Another tab was opened, or this one drawn again, while we waited: that one counts.
    if (thisDraw !== draws)
        return;
    need('screen').replaceChildren(...content);
    paintRun();
}
/** Draw `screen` again because something changed, unless the person has left it. */
export async function redraw(screen) {
    if (showing === screen)
        await show(screen);
}
export async function pollScreen() {
    await showing?.poll?.();
}
