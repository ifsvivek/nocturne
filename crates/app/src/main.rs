//! NOCTURNE, Iced front end.
// Release builds on Windows are GUI-subsystem (no console window); debug builds keep the console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![allow(dead_code)] // the widget kit is consumed screen by screen over steps 4a-4e
mod account;
mod admin;
mod app;
mod couch;
mod detail;
mod keys;
mod motion;
mod onboarding;
mod pad;
mod platform;
mod player;
mod queue;
mod redraw;
mod single;
mod snap;
mod style;
mod syncplay;
mod task;
mod theme;
mod timing;
mod virt;
mod widget;

use app::App;
use iced::{Color, Size, window};

fn main() -> std::process::ExitCode {
    platform::tune_allocator();
    if std::env::args().nth(1).as_deref() == Some("--version") {
        use nocturne_core::server_client::{API_MAX, API_MIN};
        println!(
            "nocturne {} (server API {API_MIN} to {API_MAX})",
            env!("CARGO_PKG_VERSION")
        );
        return std::process::ExitCode::SUCCESS;
    }
    // winit would panic (backtrace and all) without a Wayland server: say it plainly instead.
    if let Some(msg) = platform::session_problem() {
        eprintln!("{msg}");
        return std::process::ExitCode::FAILURE;
    }
    // The UI loop and every guard (single-instance lock, player) are gone when `run` returns; only then can the
    // updated binary take over.
    let result = run();
    // A stuck mpv thread was left behind (docs/video-embedding.md): ending the process normally could wait on it.
    #[cfg(unix)]
    if nocturne_player::left_behind() {
        // SAFETY: nothing else is left to run; the window, the single-instance lock and the settings are done.
        unsafe { libc::_exit(if result.is_ok() { 0 } else { 1 }) };
    }
    if let Some(e) = nocturne_core::update_install::restart_if_requested() {
        eprintln!("NOCTURNE could not restart after the update: {e}");
    }
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!(
                "NOCTURNE could not open its window: {e}\n\
                 Check that your graphics drivers (Vulkan or OpenGL) work and that a graphical session is running."
            );
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> iced::Result {
    // Before anything costly: a second launch just wakes the first and leaves.
    let Some(_single) = single::acquire() else {
        return Ok(());
    };
    platform::mark_start();
    theme::pick_family();
    platform::probe_motion_pref();
    // Loading ~1000 system fonts takes a few hundred ms and would otherwise run after the window
    // and GPU are up; do it on a thread alongside them.
    std::thread::spawn(|| {
        drop(iced::advanced::graphics::text::font_system().read());
        timing::mark("fonts loaded");
    });
    platform::install_term_handlers();
    // Feature `theme-engine` only: the element-tree theme engine on a static Home screen (see widget/styled_preview.rs).
    #[cfg(feature = "theme-engine")]
    if std::env::var("NOCTURNE_PREVIEW").as_deref() == Ok("theme-engine") {
        return widget::styled_preview::run();
    }
    // Debug builds only: run the player page alone on a local file (see player/preview.rs).
    #[cfg(debug_assertions)]
    if std::env::var("NOCTURNE_PREVIEW").as_deref() == Ok("player") {
        return player::preview::run();
    }
    // Debug builds only: run the detail page alone on a throwaway server item or a local fixture
    // (see detail/preview.rs).
    #[cfg(debug_assertions)]
    if std::env::var("NOCTURNE_PREVIEW").as_deref() == Ok("detail") {
        return detail::preview::run();
    }
    // Debug builds only: the admin screen alone on a throwaway server (see admin/preview.rs).
    #[cfg(debug_assertions)]
    if std::env::var("NOCTURNE_PREVIEW").as_deref() == Ok("admin") {
        return admin::preview::run();
    }
    // Debug builds only: Watch together alone against throwaway servers (see syncplay/preview.rs).
    #[cfg(debug_assertions)]
    if std::env::var("NOCTURNE_PREVIEW").as_deref() == Ok("syncplay") {
        return syncplay::preview::run();
    }
    // Debug builds only: the first-run walkthrough alone (see onboarding/preview.rs).
    #[cfg(debug_assertions)]
    if std::env::var("NOCTURNE_PREVIEW").as_deref() == Ok("onboarding") {
        return onboarding::preview::run();
    }
    // Config (and .env) is read once, before any other thread exists. (Not for the player preview:
    // it never touches the configured server.)
    let cfg = nocturne_jellyfin::Config::load().ok();
    // The saved global theme, before the first frame (and the only moment its font family is read).
    let (th, lay) = nocturne_core::customize::Store::load().resolve_all(None);
    theme::set(&th, &lay);
    let app = iced::application(move || App::boot(cfg.clone()), App::update, App::view)
        .title(App::title)
        .subscription(App::subscription)
        // Transparent app background: every screen paints its own opaque backdrop, only the
        // player page (step 4d) leaves a hole for the video subsurface.
        .style(|_, _| iced::theme::Style {
            background_color: Color::TRANSPARENT,
            text_color: theme::text(),
        })
        .theme(App::theme)
        .scale_factor(App::scale_factor)
        .default_font(theme::base())
        .exit_on_close_request(false)
        .window(window::Settings {
            size: Size::new(1280.0, 800.0),
            min_size: Some(Size::new(800.0, 560.0)),
            transparent: true,
            // Windows and X11 title bars; on Wayland the icon comes from the .desktop file.
            icon: window::icon::from_file_data(
                include_bytes!("../../../brand/png/nocturne-64.png"),
                None,
            )
            .ok(),
            platform_specific: crate::platform::window_settings(),
            exit_on_close_request: false,
            ..Default::default()
        });
    theme::BUNDLED_FONTS
        .iter()
        .fold(app, |a, f| a.font(*f))
        .run()
}

/// Tests that build an `iced_test::Simulator` hold this: concurrent simulators crash the test process with SIGSEGV (about one full run in thirty).
#[cfg(test)]
pub(crate) fn sim_lock() -> std::sync::MutexGuard<'static, ()> {
    static L: std::sync::Mutex<()> = std::sync::Mutex::new(());
    L.lock().unwrap_or_else(|e| e.into_inner())
}
