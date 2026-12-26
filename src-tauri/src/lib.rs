//! Sweep: thin commands over `sweep_core::session`. docs/COMMANDS.md describes
//! each one for the interface.

mod commands;
#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
mod phone;
mod update;

#[cfg(desktop)]
use desktop as platform;
#[cfg(mobile)]
use phone as platform;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // WebKitGTK often shows a blank window on NVIDIA with these paths on.
    // Set before any thread or webview exists, and only if the user has not.
    #[cfg(target_os = "linux")]
    for (name, value) in [
        ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
        ("__NV_DISABLE_EXPLICIT_SYNC", "1"),
    ] {
        if std::env::var_os(name).is_none() {
            std::env::set_var(name, value);
        }
    }

    let builder = tauri::Builder::default();

    // Registered first: a second start shows this window and ends.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            desktop::show(app)
        }))
        .plugin(tauri_plugin_updater::Builder::new().build());

    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_device::init());

    builder
        .manage(commands::Holder::default())
        .manage(update::Offered::default())
        .setup(|app| {
            #[cfg(desktop)]
            desktop::announce(app.handle());
            // Deletes what has been in the bin for 30 days, if Sweep may already look.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let _ = commands::session(&handle);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::permission_check,
            commands::permission_request,
            commands::scan_start,
            commands::scan_cancel,
            commands::state,
            commands::apps_request,
            commands::apps_refresh,
            commands::bin_findings,
            commands::choose_keepers,
            commands::bin_list,
            commands::bin_restore,
            commands::bin_empty,
            commands::send_to_vidsize,
            commands::thumbnail,
            update::update_check,
            update::update_install,
            update::update_settings_get,
            update::update_settings_set
        ])
        .run(tauri::generate_context!())
        .expect("error while running Sweep");
}
