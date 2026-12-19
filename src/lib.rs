mod app;
mod canvas;
mod clipart;
mod document;
mod drawing;
mod drive;
mod export;
mod formula;
#[cfg(not(target_os = "android"))]
mod git;
mod import;
mod inline;
mod interactive;
mod itmz;
mod map_font;
mod markup;
mod math_source;
mod media;
mod pages;
mod picker;
mod preamble;
mod project;
mod records;
mod topic_markdown;
mod workspace;

const VERSION: &str = match option_env!("BIGTHOUGHTS_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

#[cfg(not(target_os = "android"))]
fn background_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command
        .env_remove("BIGTHOUGHTS_API_TOKEN")
        .env_remove("BIGTHOUGHTS_API_PORT");
    #[cfg(target_os = "windows")]
    let command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}

pub fn run_desktop() -> eframe::Result {
    let result = eframe::run_native(
        "BigThoughts",
        options(),
        Box::new(|cc| Ok(Box::new(app::BigThoughts::new(cc)))),
    );
    #[cfg(target_os = "linux")]
    app::restart_appimage();
    result
}
fn options() -> eframe::NativeOptions {
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        // Request smaller allocation blocks even for a one-topic map. Preserve
        // eframe's adapter-specific limits and backend selection.
        let descriptor = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut device = descriptor(adapter);
            device.memory_hints = eframe::wgpu::MemoryHints::MemoryUsage;
            device
        });
    }
    eframe::NativeOptions {
        wgpu_options,
        clipboard_shortcuts: cfg!(target_os = "android"),
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/bigthoughts.png"))
                    .expect("embedded application icon"),
            )
            .with_inner_size([1440., 900.])
            .with_min_inner_size([360., 500.]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    }
}
#[cfg(target_os = "android")]
static DATA: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
#[cfg(target_os = "android")]
fn android_data() -> std::path::PathBuf {
    DATA.get().expect("Android app storage").clone()
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(activity: android_activity::AndroidApp) {
    let Some(path) = activity.internal_data_path() else {
        return;
    };
    if std::fs::create_dir_all(&path).is_err() {
        return;
    }
    let _ = DATA.set(path);
    let opts = eframe::NativeOptions {
        android_app: Some(activity.clone()),
        ..options()
    };
    let _ = eframe::run_native(
        "BigThoughts",
        opts,
        Box::new(move |cc| {
            let mut editor = app::BigThoughts::new(cc);
            editor.activity = Some(activity);
            Ok(Box::new(editor))
        }),
    );
}
