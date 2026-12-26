//! The Android side of Sweep, `DevicePlugin`. Empty on computers.
//!
//! Every method waits for the Android main thread, so never call one from it
//! (which includes non-`async` Tauri commands).
#![cfg(target_os = "android")]

use std::path::{Path, PathBuf};

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{
    plugin::{Builder, PluginHandle, TauriPlugin},
    Manager, Runtime,
};

pub struct Device<R: Runtime>(PluginHandle<R>);

/// How handing videos to VidSize went.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Sent {
    pub sent: u32,
    /// VidSize is not installed.
    pub missing: bool,
}

#[derive(Deserialize)]
struct Granted {
    granted: bool,
}

#[derive(Deserialize)]
struct Frame {
    data: Option<String>,
}

#[derive(Deserialize)]
struct Apps {
    apps: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct AppSize {
    pub name: String,
    pub package: String,
    pub bytes: u64,
}

#[derive(Deserialize)]
struct AppSizes {
    apps: Option<Vec<AppSize>>,
}

#[derive(Deserialize)]
struct Install {
    started: bool,
}

impl<R: Runtime> Device<R> {
    fn call<T: DeserializeOwned>(&self, command: &str, args: Value) -> Result<T, String> {
        self.0
            .run_mobile_plugin(command, args)
            .map_err(|e| e.to_string())
    }

    /// Whether Sweep has "All files access".
    pub fn has_access(&self) -> Result<bool, String> {
        Ok(self.call::<Granted>("hasAccess", json!({}))?.granted)
    }

    /// Opens Android's page for it. The answer comes from `has_access` later.
    pub fn request_access(&self) -> Result<(), String> {
        self.call::<Value>("requestAccess", json!({})).map(drop)
    }

    pub fn installed_apps(&self) -> Result<Vec<String>, String> {
        Ok(self.call::<Apps>("installedApps", json!({}))?.apps)
    }

    /// Each app's size, or `None` without "usage access".
    pub fn app_sizes(&self) -> Result<Option<Vec<AppSize>>, String> {
        Ok(self.call::<AppSizes>("appSizes", json!({}))?.apps)
    }

    /// Opens Android's usage access page.
    pub fn request_usage_access(&self) -> Result<(), String> {
        self.call::<Value>("requestUsageAccess", json!({}))
            .map(drop)
    }

    pub fn send_videos(&self, paths: &[PathBuf]) -> Result<Sent, String> {
        self.call("sendVideos", json!({ "paths": paths }))
    }

    /// A frame of a video as a base64 JPEG, if Android can read one.
    pub fn video_frame(&self, path: &Path) -> Result<Option<String>, String> {
        Ok(self
            .call::<Frame>("videoFrame", json!({ "path": path }))?
            .data)
    }

    /// Schedules the low-space check and, once, asks to show notifications.
    pub fn watch_space(&self) -> Result<(), String> {
        self.call::<Value>("watchSpace", json!({})).map(drop)
    }

    /// Tells the media library that files came or went.
    pub fn rescan(&self, paths: &[PathBuf]) -> Result<(), String> {
        self.call::<Value>("rescan", json!({ "paths": paths }))
            .map(drop)
    }

    /// Hands an APK in the app's cache to Android's installer. `false` means
    /// Android first needs the user to allow installs from Sweep; that page has
    /// been opened.
    pub fn install_apk(&self, path: &Path) -> Result<bool, String> {
        Ok(self
            .call::<Install>("installApk", json!({ "path": path }))?
            .started)
    }
}

/// Reaches the plugin from an `AppHandle` or a window.
pub trait DeviceExt<R: Runtime> {
    fn device(&self) -> &Device<R>;
}

impl<R: Runtime, T: Manager<R>> DeviceExt<R> for T {
    fn device(&self) -> &Device<R> {
        self.state::<Device<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("device")
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("space.vortexmc.sweep.device", "DevicePlugin")?;
            app.manage(Device(handle));
            Ok(())
        })
        .build()
}
