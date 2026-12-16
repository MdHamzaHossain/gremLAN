//! The gremLAN window (D-83, D-84). Each command is a call into `gremlan_app`; the page can call
//! nothing else (see capabilities/default.json).

use gremlan::config;
use gremlan_app as app;

#[tauri::command]
fn settings_get() -> Result<serde_json::Value, String> {
    app::settings_get(&config::config_dir()?)
}

#[tauri::command]
fn settings_set(name: String, value: String) -> Result<String, String> {
    app::settings_set(&config::config_dir()?, &name, &value)
}

#[tauri::command]
fn devices_list() -> Result<app::Devices, String> {
    app::devices_list(&config::config_dir()?)
}

#[tauri::command]
fn run_start(runner: tauri::State<app::Runner>, kind: String) -> Result<(), String> {
    runner.start_gremlan(&kind)
}

#[tauri::command]
fn run_send(runner: tauri::State<app::Runner>, line: String) -> Result<(), String> {
    runner.send(&line)
}

#[tauri::command]
fn run_stop(runner: tauri::State<app::Runner>) -> Result<(), String> {
    runner.stop()
}

#[tauri::command]
fn run_poll(runner: tauri::State<app::Runner>, since: usize) -> app::Output {
    runner.poll(since)
}

fn main() {
    tauri::Builder::default()
        .manage(app::Runner::default())
        .invoke_handler(tauri::generate_handler![
            settings_get,
            settings_set,
            devices_list,
            run_start,
            run_send,
            run_stop,
            run_poll
        ])
        .run(tauri::generate_context!())
        .expect("the window could not start");
}
