//! Everything OS-specific lives here (with `single.rs`, the player crate and the core MPRIS
//! module); the rest of the UI is OS-neutral. Linux is tested; macOS/Windows are written, not run.
//! MPRIS and the idle inhibit live in `nocturne_core::player_mpris`; the raw window handles the
//! in-window video needs are read here.
#![allow(unsafe_code)]
use iced::Task;
use iced::window::{
    self,
    raw_window_handle::{RawDisplayHandle, RawWindowHandle},
};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// What the window system gave the video surface to attach to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handles {
    /// Raw `wl_display*` / `wl_surface*` (as addresses, so the value is `Send`).
    Wayland { display: usize, surface: usize },
    /// A Win32 window (`HWND` as an address): the in-window video is a child window of it.
    Win32 { hwnd: isize },
    /// No handles the video can attach to (macOS): use the external mpv's own window.
    Other,
}

/// Can the picture be drawn inside the app window on this session (Wayland, or Windows)?
/// `NOCTURNE_VIDEO` can still force either way; see `nocturne_core::video::choose`.
pub fn can_embed() -> bool {
    cfg!(windows) || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Reads the raw handles of window `id`. The callback runs on the event-loop thread, which is
/// also where `update` runs, so the embedded player may be created from the result directly.
pub fn handles(id: window::Id) -> Task<Handles> {
    window::run(id, |w| {
        let win = w.window_handle().ok()?.as_raw();
        let disp = w.display_handle().ok()?.as_raw();
        Some(match (win, disp) {
            (RawWindowHandle::Wayland(s), RawDisplayHandle::Wayland(d)) => Handles::Wayland {
                display: d.display.as_ptr() as usize,
                surface: s.surface.as_ptr() as usize,
            },
            (RawWindowHandle::Win32(h), _) => Handles::Win32 { hwnd: h.hwnd.get() },
            _ => Handles::Other,
        })
    })
    .map(|h| h.unwrap_or(Handles::Other))
}

/// Why the app cannot start on this session, if it cannot. Linux/BSD only: Wayland is required
/// (X11 is not supported); other OSes always have a window system.
pub fn session_problem() -> Option<&'static str> {
    if cfg!(any(target_os = "macos", windows)) {
        return None;
    }
    session_problem_in(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

fn session_problem_in(set: impl Fn(&str) -> bool) -> Option<&'static str> {
    if set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET") {
        None
    } else if set("DISPLAY") {
        Some(
            "NOCTURNE needs a Wayland session (GNOME, KDE Plasma, Sway, Hyprland, ...). X11 sessions are not supported.",
        )
    } else {
        Some(
            "NOCTURNE needs a graphical Wayland session, but none was found.\nStart it from your desktop (GNOME, KDE Plasma, Sway, Hyprland, ...), or set WAYLAND_DISPLAY.",
        )
    }
}

/// Per-OS window options: on Linux the Wayland app id (matches the .desktop file).
pub fn window_settings() -> window::settings::PlatformSpecific {
    #[cfg(target_os = "linux")]
    return window::settings::PlatformSpecific {
        application_id: "nocturne".into(),
        ..Default::default()
    };
    #[cfg(not(target_os = "linux"))]
    window::settings::PlatformSpecific::default()
}

/// glibc's malloc keeps one arena per thread and raises its mmap threshold to the largest block freed, so the decode buffers of the image workers (several MiB each, freed at once) stay resident: a library of 3,000 posters grew the process by about 250 MiB more than the pictures it kept, and the idle baseline carried 70 MiB of the same. Fixed 1 MiB mmap and trim thresholds return big blocks to the system at once (docs/dev/PERF.md). The arena count stays glibc's default: one arena would make libmpv's decoder threads, which run in this process, share one allocator lock. Call before any thread starts; an explicit `MALLOC_MMAP_THRESHOLD_` wins.
pub fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if std::env::var_os("MALLOC_MMAP_THRESHOLD_").is_none() {
        // SAFETY: mallopt only sets allocator parameters; no thread has started yet.
        unsafe {
            libc::mallopt(libc::M_TRIM_THRESHOLD, 1 << 20);
            libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
        }
    }
}

/// Set by SIGTERM/SIGINT; the app tick turns it into a normal quit.
static TERM: AtomicBool = AtomicBool::new(false);

/// Has the process been asked to terminate?
pub fn term_requested() -> bool {
    TERM.load(Ordering::Relaxed)
}

#[cfg(unix)]
extern "C" fn on_term(_: libc::c_int) {
    TERM.store(true, Ordering::Relaxed);
}

/// Route SIGTERM/SIGINT to [`term_requested`].
#[cfg(unix)]
pub fn install_term_handlers() {
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_term as *const () as libc::sighandler_t);
    }
}

/// Route Ctrl+C / Ctrl+Break / console close to [`term_requested`]. In a GUI-subsystem build there
/// is no console, so this simply never fires.
#[cfg(windows)]
pub fn install_term_handlers() {
    unsafe extern "system" fn on_ctrl(_: u32) -> i32 {
        TERM.store(true, Ordering::Relaxed);
        1 // handled: the app tick quits normally
    }
    // SAFETY: the handler only stores to an atomic.
    unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), 1) };
}

/// The now-playing poster the player wrote for desktop widgets (MPRIS is Linux only).
#[cfg(target_os = "linux")]
pub fn remove_art_file() {
    if let Some(d) = nocturne_session::paths::runtime_dir() {
        let _ = std::fs::remove_file(d.join(format!("nocturne-art-{}.img", std::process::id())));
    }
}

/// The poster for the desktop's media widgets: a file in the runtime dir (D-Bus clients cannot
/// send our auth header). Returns its `file://` URL.
#[cfg(target_os = "linux")]
pub fn write_art(bytes: &[u8]) -> Option<String> {
    let dir = nocturne_session::paths::runtime_dir()?;
    let p = dir.join(format!("nocturne-art-{}.img", std::process::id()));
    std::fs::write(&p, bytes).ok()?;
    Some(format!("file://{}", p.display()))
}

#[cfg(not(target_os = "linux"))]
pub fn remove_art_file() {}

#[cfg(not(target_os = "linux"))]
pub fn write_art(_: &[u8]) -> Option<String> {
    None
}

/// Desktop "reduce animations" preference, probed on a thread started at launch so the (slow-ish)
/// `gsettings` call never delays the first frame.
static SYSTEM_REDUCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub fn probe_motion_pref() {
    std::thread::spawn(|| {
        let _ = SYSTEM_REDUCED.set(detect_reduced_motion());
    });
}

/// The probe's answer; unavailable (or not back within 200 ms) means motion stays on.
pub fn system_reduces_motion() -> bool {
    for _ in 0..40 {
        if let Some(v) = SYSTEM_REDUCED.get() {
            return *v;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

// ponytail: macOS/Windows accessibility "reduce motion" settings are not read yet.
#[cfg(not(target_os = "linux"))]
fn detect_reduced_motion() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn detect_reduced_motion() -> bool {
    let gnome = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| gnome_reduces(&String::from_utf8_lossy(&o.stdout)));
    if let Some(g) = gnome {
        return g;
    }
    // `nocturne` is the last component paths::config_dir() adds; kdeglobals sits one level up.
    let home =
        nocturne_session::paths::config_dir().and_then(|d| d.parent().map(|p| p.to_path_buf()));
    home.and_then(|d| std::fs::read_to_string(d.join("kdeglobals")).ok())
        .is_some_and(|t| kde_reduces(&t))
}

/// `gsettings get ... enable-animations` prints `true` / `false`.
fn gnome_reduces(out: &str) -> bool {
    out.trim() == "false"
}

/// `AnimationDurationFactor=0` in the `[KDE]` group of `kdeglobals` turns animations off.
fn kde_reduces(text: &str) -> bool {
    let mut in_kde = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_kde = line == "[KDE]";
        } else if in_kde && let Some(v) = line.strip_prefix("AnimationDurationFactor=") {
            return v.trim().parse::<f32>().is_ok_and(|f| f <= 0.0);
        }
    }
    false
}

/// The desktop's colour scheme: 0 not known yet, 1 dark, 2 light.
static SCHEME: AtomicU8 = AtomicU8::new(0);
static SCHEME_CHANGED: AtomicBool = AtomicBool::new(false);

fn set_scheme(light: bool) {
    let new = 1 + u8::from(light);
    if SCHEME.swap(new, Ordering::Relaxed) != new {
        SCHEME_CHANGED.store(true, Ordering::Relaxed);
    }
}

/// The desktop prefers light windows. Before the first answer (asked for at launch) this waits up to 200 ms once, so the window does not open in the wrong mode; a desktop that never answers counts as dark.
pub fn system_light() -> bool {
    for _ in 0..40 {
        match SCHEME.load(Ordering::Relaxed) {
            0 => std::thread::sleep(std::time::Duration::from_millis(5)),
            v => return v == 2,
        }
    }
    // Too slow: dark until the watcher says otherwise.
    let _ = SCHEME.compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed);
    false
}

/// The scheme changed since the last call: the look must be worked out again.
pub fn scheme_changed() -> bool {
    SCHEME_CHANGED.swap(false, Ordering::Relaxed)
}

// ponytail: Windows and macOS do not report their colour scheme yet; "System" is dark there.
#[cfg(not(target_os = "linux"))]
pub fn watch_color_scheme() {
    set_scheme(false);
}

/// Read the desktop's colour scheme and follow its changes on a thread of its own (the settings portal over D-Bus; Iced's own detection cannot tell "no preference" from "no portal" and loses the value when a Wayland window opens).
#[cfg(target_os = "linux")]
pub fn watch_color_scheme() {
    std::thread::spawn(|| {
        if portal_scheme().is_err() {
            set_scheme(prefers_light(None));
        }
    });
}

#[cfg(target_os = "linux")]
fn portal_scheme() -> zbus::Result<()> {
    use zbus::zvariant::OwnedValue;
    const NS: &str = "org.freedesktop.appearance";
    const KEY: &str = "color-scheme";
    let bus = zbus::blocking::Connection::session()?;
    let portal = zbus::blocking::Proxy::new(
        &bus,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )?;
    // Listening starts before the read, so no change falls between them.
    let changes = portal.receive_signal("SettingChanged")?;
    let value: OwnedValue = portal
        .call("ReadOne", &(NS, KEY))
        .or_else(|_| portal.call("Read", &(NS, KEY)))?;
    set_scheme(prefers_light(scheme_value(&value)));
    for m in changes {
        let body = m.body();
        if let Ok((ns, key, v)) = body.deserialize::<(String, String, OwnedValue)>()
            && ns == NS
            && key == KEY
        {
            set_scheme(prefers_light(scheme_value(&v)));
        }
    }
    Ok(())
}

/// The number in a portal answer (the older `Read` wraps it in a second variant).
#[cfg(target_os = "linux")]
fn scheme_value(v: &zbus::zvariant::Value<'_>) -> Option<u32> {
    match v {
        zbus::zvariant::Value::U32(n) => Some(*n),
        zbus::zvariant::Value::Value(v) => scheme_value(v),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn prefers_light(portal: Option<u32>) -> bool {
    let gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("GNOME"));
    light_from(portal, std::env::var("GTK_THEME").ok(), gnome, || {
        let o = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
            .output()
            .ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
    })
}

/// The portal's word (1 dark, 2 light) counts first, then `GTK_THEME`, then the GTK theme setting. "No preference" is GNOME's name for its light style; elsewhere nothing said means the app's own default, dark.
fn light_from(
    portal: Option<u32>,
    gtk_env: Option<String>,
    gnome: bool,
    gtk_setting: impl FnOnce() -> Option<String>,
) -> bool {
    let dark = |s: &str| s.to_ascii_lowercase().contains("dark");
    match (portal, gtk_env.filter(|s| !s.is_empty())) {
        (Some(1), _) => false,
        (Some(2), _) => true,
        (_, Some(t)) => !dark(&t),
        _ => gnome && !gtk_setting().is_some_and(|t| dark(&t)),
    }
}

static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Called first thing in `main`: the reference for the startup timing numbers.
pub fn mark_start() {
    let _ = START.set(std::time::Instant::now());
}

pub fn since_start() -> std::time::Duration {
    START
        .get()
        .map_or(std::time::Duration::ZERO, |s| s.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_check() {
        assert!(session_problem_in(|_| false).is_some_and(|m| m.contains("none was found")));
        assert!(
            session_problem_in(|k| k == "DISPLAY")
                .is_some_and(|m| m.contains("X11 sessions are not supported"))
        );
        assert!(session_problem_in(|k| k == "WAYLAND_DISPLAY").is_none());
        assert!(session_problem_in(|k| k == "WAYLAND_SOCKET").is_none());
        assert!(session_problem_in(|_| true).is_none());
    }

    #[test]
    fn the_colour_scheme_comes_from_the_portal_then_gtk() {
        let set = |s: &str| Some(s.to_string());
        let none = || None;
        assert!(!light_from(Some(1), set("Adwaita"), true, none));
        assert!(light_from(Some(2), set("Adwaita:dark"), false, none));
        // No portal, or no preference.
        for p in [None, Some(0)] {
            assert!(light_from(p, set("Adwaita"), false, none));
            assert!(!light_from(p, set("Adwaita:dark"), true, none));
            assert!(light_from(p, None, true, || set("'Adwaita'")));
            assert!(!light_from(p, None, true, || set("'Yaru-dark'")));
            assert!(!light_from(p, set(""), false, none), "nothing said: dark");
        }
    }

    #[test]
    fn gnome_and_kde_detection() {
        assert!(gnome_reduces("false\n") && !gnome_reduces("true\n") && !gnome_reduces(""));
        assert!(kde_reduces(
            "[General]\nx=1\n[KDE]\nAnimationDurationFactor=0\n"
        ));
        assert!(kde_reduces("[KDE]\nAnimationDurationFactor=0.0"));
        assert!(!kde_reduces("[KDE]\nAnimationDurationFactor=0.5\n"));
        assert!(!kde_reduces("[Other]\nAnimationDurationFactor=0\n"));
        assert!(!kde_reduces(""));
    }
}
