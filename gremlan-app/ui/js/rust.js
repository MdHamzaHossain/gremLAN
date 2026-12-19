// Everything the page can ask the Rust side for. The commands are in src/main.rs; the shapes of
// their answers are in src/lib.rs and src/pair.rs.
/** Ask the Rust side. Fails with a message for the person when it can't or won't. */
export function call(name, ...args) {
    return window.__TAURI__.core.invoke(name, args[0]);
}
