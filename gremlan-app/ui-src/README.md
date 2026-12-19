# The window's script

Plain TypeScript, no framework. Start reading at `main.ts`.

## The one rule

The window **decides nothing**. It starts `gremlan control` and types the lines you would type in a terminal. Every rule lives in Rust, and is checked by the receiving machine.

## The files

| File | Job |
|---|---|
| `main.ts` | **start here:** the tabs, and a timer |
| `page.ts` | puts one screen on the page, and draws it again |
| `screens/` | one file for each tab: what it contains |
| `run.ts` | the running `gremlan control`: start, stop, type a line, show its output |
| `settings.ts` | the saved settings, as last read |
| `rust.ts` | every command the Rust side offers, with its types |
| `dom.ts` | making elements: `el`, `button`, `textInput` and friends |

Files only import from lower in this table (the screens also use `redraw` from `page.ts`).

## What happens when...

**...you click a tab**

1. `main.ts`: `open(screen)` marks the tab
2. `page.ts`: `show(screen)` calls `screen.draw()`
3. `screens/…`: `draw()` asks Rust for what it needs, and **returns** elements
4. `page.ts`: puts them on the page, unless you clicked another tab meanwhile

**...you press Send on the Clipboard tab**

1. `run.ts`: the button calls `typeLine('laptop-a send')`
2. `rust.ts`: `call('run_send', { line })`
3. Rust writes the line to `gremlan control`, as if you had typed it

**...0.4 seconds pass**

1. `main.ts`: the timer calls `pollRun()` and `pollScreen()`
2. `run.ts`: `pollRun()` fetches new output, and `paintRun()` shows it
3. `page.ts`: `pollScreen()` asks the open screen. Only Pair uses it, to see what is asked next

**...you change a setting**

1. `screens/settings.ts`: `save()` calls `settings_set`. Rust checks it and saves it
2. Refused? The message is kept in `errors`
3. `redraw(settingsScreen)`: read everything again, and draw it

## Adding a screen

1. Make `screens/yours.ts` with a `label` and a `draw()` that returns elements
2. Add it to `SCREENS` in `main.ts`

## Building

```sh
npm ci          # once
npm run build   # after every change
```

The result is in `ui/js/`. Never edit it by hand. It is committed, so that building the app needs only cargo, and CI checks that it matches.
