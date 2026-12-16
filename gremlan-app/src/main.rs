//! The gremLAN window (D-83). Three commands, each a call into `gremlan_app`; the page can call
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

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            settings_get,
            settings_set,
            devices_list
        ])
        .run(tauri::generate_context!())
        .expect("the window could not start");
}
