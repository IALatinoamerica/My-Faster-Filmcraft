//! Software updates, background check at startup, and startup prompt modal.

use serde_json::Value;

use crate::FilmcraftApp;

#[cfg(not(target_arch = "wasm32"))]
use craft_ui::dialog::DialogHost;
#[cfg(not(target_arch = "wasm32"))]
use craft_update::stack_dialogs::{CheckChoice, UpdateCheckDialog};
#[cfg(not(target_arch = "wasm32"))]
use craft_update::updater::{Action, Status, Updater};

pub(crate) struct Runtime {
    #[cfg(not(target_arch = "wasm32"))]
    updater: Updater,
    /// The update prompt and the check result dialog.
    #[cfg(not(target_arch = "wasm32"))]
    dialogs: DialogHost,
    /// The desktop app turns the check at start on; tests and the web build leave it off.
    #[cfg(not(target_arch = "wasm32"))]
    startup_check: bool,
    /// The Nightly channel is updated by ArtCraft Launcher, never by this app's updater.
    #[cfg(not(target_arch = "wasm32"))]
    disabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    check_requested: bool,
    /// The context of the last frame, to wake the UI when a check is queued from a menu callback.
    #[cfg(not(target_arch = "wasm32"))]
    repaint: Option<egui::Context>,
    /// Fork: the release a check found. The updater itself is never told about it (see
    /// [`fork_updater`]), so nothing here can install the original app over this fork.
    #[cfg(not(target_arch = "wasm32"))]
    found: Found,
    /// Fork: whether "Don't show again for this version" is checked in [`fork_notice`].
    #[cfg(not(target_arch = "wasm32"))]
    fork_skip_checked: bool,
    /// Fork: release tag persisted as skipped so startup checks do not nag about the same version.
    #[cfg(not(target_arch = "wasm32"))]
    fork_skipped: Option<String>,
    /// Fork: file holding [`Self::fork_skipped`] in FilmCraft's data directory.
    #[cfg(not(target_arch = "wasm32"))]
    fork_skipped_path: Option<std::path::PathBuf>,
    /// Fork: true while a manual Help ▸ Check for Updates is active, so it shows even a skipped tag.
    #[cfg(not(target_arch = "wasm32"))]
    fork_manual_check: bool,
    pub(crate) manual_window_open: bool,
}

#[cfg(not(target_arch = "wasm32"))]
type Found = std::sync::Arc<std::sync::Mutex<Option<craft_update::Release>>>;

/// Fork: file inside FilmCraft's data directory holding the skipped release tag.
#[cfg(not(target_arch = "wasm32"))]
const FORK_SKIPPED_FILE: &str = "fork-skipped-update.txt";

#[cfg(not(target_arch = "wasm32"))]
fn default_skipped_path() -> Option<std::path::PathBuf> {
    filmcraft_engine::autosave::default_data_dir().map(|dir| dir.join(FORK_SKIPPED_FILE))
}

/// Fork: read the release tag the user asked not to see again, if any.
#[cfg(not(target_arch = "wasm32"))]
fn read_skipped_version(path: &std::path::Path) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Fork: persist the release tag the user asked not to see again.
#[cfg(not(target_arch = "wasm32"))]
fn write_skipped_version(path: &std::path::Path, tag: &str) {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, trimmed);
}

/// Fork: an updater whose checks keep the release they find in `found` and tell the updater that
/// nothing is newer. The library's own prompt installs the original FilmCraft over the installed
/// package ("Update and Restart"), which would replace this fork; it never opens this way, and
/// [`fork_notice`] shows the release with that button greyed out. See `UPDATING.md`.
#[cfg(not(target_arch = "wasm32"))]
fn fork_updater(found: &Found) -> Updater {
    let found = std::sync::Arc::clone(found);
    let version = env!("CARGO_PKG_VERSION");
    Updater::new(&crate::UPDATE_APP, version).with_source(std::sync::Arc::new(move || {
        let http = craft_update::Http::new(&format!("{}/Update", crate::UPDATE_APP.name))?;
        let release = craft_update::check_for_update(&crate::UPDATE_APP, &http, version)?;
        if release.is_some() {
            *found.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = release;
        }
        Ok(None)
    }))
}

/// Fork: the notice of a newer release. Its update button is always disabled; Later closes it
/// until the next check, or suppresses startup notices for this release tag when the checkbox is
/// ticked.
#[cfg(not(target_arch = "wasm32"))]
fn fork_notice(ctx: &egui::Context, rt: &mut Runtime) {
    let mut found = rt.found.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(release) = found.as_ref() else {
        if !rt.check_requested && !matches!(rt.updater.status(), Status::Checking) {
            rt.fork_manual_check = false;
        }
        return;
    };
    if !rt.fork_manual_check && rt.fork_skipped.as_deref() == Some(release.tag.as_str()) {
        *found = None;
        rt.fork_skip_checked = false;
        return;
    }
    let tag = release.tag.clone();
    let mut close = false;
    egui::Window::new(crate::i18n::t("FilmCraft Updates"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.label(format!("FilmCraft v{} to {tag}", env!("CARGO_PKG_VERSION")));
            ui.add_space(6.0);
            ui.label(tl!(
                "This copy is a fork with its own optimizations. Installing the original update would replace it, so it is updated from the fork's folder instead (UPDATING.md)."
            ));
            ui.add_space(6.0);
            ui.checkbox(&mut rt.fork_skip_checked, tl!("Don't show again for this version"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_enabled(false, egui::Button::new(tl!("Update and Restart")));
                close = ui.button(tl!("Later")).clicked();
            });
        });
    if close {
        if rt.fork_skip_checked {
            if let Some(path) = rt.fork_skipped_path.as_deref() {
                write_skipped_version(path, &tag);
            }
            rt.fork_skipped = Some(tag);
        }
        *found = None;
        rt.fork_skip_checked = false;
        rt.fork_manual_check = false;
    }
}

impl Default for Runtime {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let found = Found::default();
        #[cfg(not(target_arch = "wasm32"))]
        let fork_skipped_path = default_skipped_path();
        #[cfg(not(target_arch = "wasm32"))]
        let fork_skipped = fork_skipped_path.as_deref().and_then(read_skipped_version);
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            updater: fork_updater(&found),
            #[cfg(not(target_arch = "wasm32"))]
            found,
            #[cfg(not(target_arch = "wasm32"))]
            fork_skip_checked: false,
            #[cfg(not(target_arch = "wasm32"))]
            fork_skipped,
            #[cfg(not(target_arch = "wasm32"))]
            fork_skipped_path,
            #[cfg(not(target_arch = "wasm32"))]
            fork_manual_check: false,
            #[cfg(not(target_arch = "wasm32"))]
            dialogs: DialogHost::new(),
            #[cfg(not(target_arch = "wasm32"))]
            startup_check: false,
            #[cfg(not(target_arch = "wasm32"))]
            disabled: false,
            #[cfg(not(target_arch = "wasm32"))]
            check_requested: false,
            #[cfg(not(target_arch = "wasm32"))]
            repaint: None,
            manual_window_open: false,
        }
    }
}

impl FilmcraftApp {
    /// Whether the app asks for a newer release when it starts (off until the desktop app turns it on).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_startup_update_check(&mut self, on: bool) {
        self.updates_rt.startup_check = on;
    }

    /// Turn the updater off: a Nightly build is updated by ArtCraft Launcher, and offering stable
    /// releases here would replace it with a different channel.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn disable_updates(&mut self) {
        self.updates_rt.disabled = true;
        self.updates_rt.startup_check = false;
    }
}

pub(crate) fn check(app: &mut FilmcraftApp) -> Result<Value, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if app.updates_rt.disabled {
            return Err("Updates are managed by ArtCraft Launcher.".into());
        }
        app.updates_rt.check_requested = true;
        app.updates_rt.manual_window_open = true;
        app.updates_rt.fork_manual_check = true;
        if let Some(ctx) = &app.updates_rt.repaint {
            ctx.request_repaint();
        }
        Ok(Value::Null)
    }
    #[cfg(target_arch = "wasm32")]
    {
        app.updates_rt.manual_window_open = true;
        Ok(Value::Null)
    }
}

pub(crate) fn tick(app: &mut FilmcraftApp, ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let rt = &mut app.updates_rt;
        rt.repaint = Some(ctx.clone());
        if rt.disabled {
            return;
        }
        if std::mem::take(&mut rt.check_requested) {
            rt.updater.check_now();
        } else if rt.startup_check {
            rt.updater.check_at_start();
        }
        rt.updater.tick(ctx);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (app, ctx);
}

pub(crate) fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    #[cfg(not(target_arch = "wasm32"))]
    {
        if app.updates_rt.disabled {
            return;
        }
        let ctx = &ctx;
        // The restart helper is scheduled before the app closes, so no update starts over unsaved work.
        let clean = !app.session.is_dirty();
        let prior_commands = ctx.output(|output| output.commands.len());
        let rt = &mut app.updates_rt;
        let action = rt.updater.run(&mut rt.dialogs, clean);
        // Fork: a found release shows in our notice, not as "up to date" in the result dialog.
        if rt.found.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() && matches!(rt.updater.status(), Status::UpToDate) {
            rt.manual_window_open = false;
            rt.updater.dismiss_status();
        }
        fork_notice(ctx, rt);
        rt.manual_window_open = result_window_open(rt.manual_window_open, rt.updater.status(), rt.check_requested);
        sync_check_dialog(rt);
        rt.dialogs.run(ui);
        if let Some(result) = rt.dialogs.take::<UpdateCheckDialog>() {
            match result.ok() {
                Some(CheckChoice::CheckAgain | CheckChoice::CheckNow) => rt.check_requested = true,
                // The next pass's `run` asks the window to close once nothing is unsaved.
                Some(CheckChoice::RestartToUpdate) => {
                    rt.updater.restart_to_update();
                    ctx.request_repaint();
                }
                // OK, Esc and the close box.
                _ => {
                    rt.manual_window_open = false;
                    rt.updater.dismiss_status();
                }
            }
        }
        if app.hooks.open_url.is_some() {
            // The update dialogs emit egui URL commands for their release-notes links. The desktop
            // host handles links itself, so forward only commands emitted by these dialogs.
            let urls = ctx.output_mut(|output| {
                let tail = output.commands.split_off(prior_commands.min(output.commands.len()));
                let mut urls = Vec::new();
                for command in tail {
                    match command {
                        egui::OutputCommand::OpenUrl(url) => urls.push(url.url),
                        other => output.commands.push(other),
                    }
                }
                urls
            });
            for url in urls {
                crate::links::open(app, ctx, &url);
            }
        }
        match action {
            Action::OpenUrl(url) => crate::links::open(app, ctx, &url),
            Action::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
    }

    #[cfg(target_arch = "wasm32")]
    if app.updates_rt.manual_window_open {
        let mut open = true;
        egui::Window::new(crate::i18n::t("FilmCraft Updates"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(&ctx, |ui| {
                ui.label(crate::i18n::t("Update check is not supported in the web browser."));
                ui.add_space(8.0);
                if ui.button(crate::i18n::t("OK")).clicked() {
                    app.updates_rt.manual_window_open = false;
                }
            });
        if !open {
            app.updates_rt.manual_window_open = false;
        }
    }
}

/// Whether the check result dialog shows this frame. It answers Help ▸ Check for Updates until the
/// requested check ends, and it shows whenever the status is not idle: at the first start after an
/// update, the check at start leaves `Updated` or `InstallFailed`. A check that finds a release
/// leaves the status idle and the startup prompt takes over, so the dialog closes then.
#[cfg(not(target_arch = "wasm32"))]
fn result_window_open(open: bool, status: &Status, check_requested: bool) -> bool {
    !matches!(status, Status::Idle) || (open && check_requested)
}

/// Opens the check result dialog on the host while it should show and feeds it the updater's
/// status, or closes it once it should not.
#[cfg(not(target_arch = "wasm32"))]
fn sync_check_dialog(rt: &mut Runtime) {
    use craft_ui::dialog::StackDialog;
    if !rt.manual_window_open {
        if let Some(id) = rt.dialogs.get::<UpdateCheckDialog>().map(StackDialog::id) {
            rt.dialogs.close_by_id(id);
        }
        return;
    }
    let status = rt.updater.status().clone();
    if let Some(dialog) = rt.dialogs.get_mut::<UpdateCheckDialog>() {
        dialog.set_status(status);
    } else {
        let mut dialog = UpdateCheckDialog::new(env!("CARGO_PKG_VERSION"));
        dialog.set_status(status);
        rt.dialogs.open(dialog);
    }
}

/// Starts an update that waits for the app to exit. Called from `on_exit`; dropping the updater
/// does the same, and later calls do nothing.
pub(crate) fn exiting(app: &mut FilmcraftApp) {
    #[cfg(not(target_arch = "wasm32"))]
    app.updates_rt.updater.start_pending_update();
    #[cfg(target_arch = "wasm32")]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Offers `release` and returns once its prompt is open. The updater reads the installed
    /// files for an offer on a thread of its own and does not wake the UI when it answers: each
    /// tick polls for the answer, so the test ticks until the prompt opens, and fails rather than
    /// waits forever if the answer never comes. A copy the launcher manages ignores the offer and
    /// fails the test.
    #[cfg(not(target_arch = "wasm32"))]
    fn offer_and_wait(updater: &mut Updater, release: craft_update::Release) {
        let ctx = egui::Context::default();
        updater.offer(release);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !updater.prompt_open() {
            // `offer`, and the tick that takes the thread's answer, read the launcher's choice: a
            // managed copy opens no prompt, and no further answer would come.
            assert!(updater.managed().is_none(), "the launcher manages this copy, so it ignored the offer");
            assert!(std::time::Instant::now() < deadline, "the offer's inspection never answered");
            std::thread::sleep(std::time::Duration::from_millis(5));
            updater.tick(&ctx);
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn update_notes_link_reaches_the_desktop_host() {
        use std::{cell::RefCell, rc::Rc};
        let opened = Rc::new(RefCell::new(Vec::<String>::new()));
        let record = opened.clone();
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default());
        app.hooks.open_url = Some(Box::new(move |url| {
            record.borrow_mut().push(url.to_owned());
            Ok(())
        }));
        let url = "https://github.com/storytold/filmcraft/releases/tag/v99.0.0";
        offer_and_wait(
            &mut app.updates_rt.updater,
            craft_update::Release { tag: "v99.0.0".into(), version: craft_update::parse_version("99.0.0"), html_url: url.into(), ..Default::default() },
        );
        let ctx = egui::Context::default();
        crate::framework::install_headless(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let frame = |app: &mut FilmcraftApp, events| {
            crate::framework::before_input(&ctx, app);
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), events, ..Default::default() },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            output
        };
        frame(&mut app, vec![]);
        let output = frame(&mut app, vec![]);
        let link = craft_update::stack_dialogs::UpdateWords::default().whats_new.as_str().to_owned();
        fn position(shape: &egui::Shape, link: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| position(shape, link)),
                egui::Shape::Text(t) if t.galley.text() == link => Some(t.pos + t.galley.rect.center().to_vec2()),
                _ => None,
            }
        }
        let at = output.shapes.iter().find_map(|shape| position(&shape.shape, &link)).expect("update notes link");
        frame(&mut app, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }]);
        }
        assert_eq!(&*opened.borrow(), &[url.to_string()]);
    }

    #[test]
    fn default_runtime_is_idle() {
        let rt = Runtime::default();
        assert!(!rt.manual_window_open);
        #[cfg(not(target_arch = "wasm32"))]
        {
            assert!(!rt.startup_check);
            assert!(!rt.updater.prompt_open());
            assert_eq!(rt.updater.status(), &Status::Idle);
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn startup_prompt_shows_and_closes() {
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default());
        let ctx = egui::Context::default();
        let release = craft_update::Release {
            tag: "v99.0.0".into(),
            version: craft_update::parse_version("99.0.0"),
            name: "FilmCraft 99.0.0".into(),
            html_url: "https://github.com/storytold/filmcraft/releases/tag/v99.0.0".into(),
            ..Default::default()
        };
        offer_and_wait(&mut app.updates_rt.updater, release);

        crate::framework::install_headless(&ctx);
        crate::framework::before_input(&ctx, &app);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            show(&mut app, ui);
        });
        output.textures_delta.clear();
        assert!(app.updates_rt.updater.prompt_open());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn text_center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_center(s, label)),
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.rect.center().to_vec2()),
            _ => None,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn temp_skipped_file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir()
            .join(format!("filmcraft-updates-skip-{}-{}-{name}", std::process::id(), std::thread::current().name().unwrap_or("t")))
            .join(FORK_SKIPPED_FILE)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn use_skipped_path(app: &mut FilmcraftApp, path: std::path::PathBuf) {
        app.updates_rt.fork_skipped = read_skipped_version(&path);
        app.updates_rt.fork_skipped_path = Some(path);
    }

    /// Fork: a release a check found never reaches the library's prompt (whose button installs
    /// the original app); it shows in our notice, and Later is the only button that works.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_found_release_shows_the_fork_notice_and_not_the_installing_prompt() {
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default());
        let path = temp_skipped_file("shows");
        use_skipped_path(&mut app, path);
        let ctx = egui::Context::default();
        let release = craft_update::Release { tag: "v99.0.0".into(), version: craft_update::parse_version("99.0.0"), ..Default::default() };
        *app.updates_rt.found.lock().unwrap() = Some(release);
        crate::framework::install_headless(&ctx);
        let mut painted = String::new();
        for _ in 0..2 {
            crate::framework::before_input(&ctx, &app);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| show(&mut app, ui));
            output.textures_delta.clear();
            painted = format!("{:?}", output.shapes);
        }
        assert!(painted.contains("v99.0.0"), "the notice names the release");
        assert!(!app.updates_rt.updater.prompt_open(), "the library's prompt stays closed");
        assert_eq!(app.updates_rt.updater.status(), &Status::Idle);
    }

    /// Fork: reading and writing the skipped release tag round-trips cleanly and creates missing
    /// parent directories.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn skipped_version_round_trips_on_disk() {
        let path = temp_skipped_file("roundtrip");
        let dir = path.parent().unwrap().to_path_buf();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_skipped_version(&path), None);
        write_skipped_version(&path, "v99.0.0");
        assert_eq!(read_skipped_version(&path).as_deref(), Some("v99.0.0"));
        write_skipped_version(&path, " v99.1.0\n");
        assert_eq!(read_skipped_version(&path).as_deref(), Some("v99.1.0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fork: ticking "Don't show again for this version" and clicking Later persists the tag so
    /// subsequent startups suppress the notice for that same version, while a newer version still
    /// shows it.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn ticking_skip_suppresses_same_version_on_restart_and_shows_newer_version() {
        let path = temp_skipped_file("suppress");
        let dir = path.parent().unwrap().to_path_buf();
        let _ = std::fs::remove_dir_all(&dir);

        let run_frame = |ctx: &egui::Context, app: &mut FilmcraftApp, events: Vec<egui::Event>| {
            crate::framework::before_input(ctx, app);
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), events, ..Default::default() },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            output
        };
        let click_label = |ctx: &egui::Context, app: &mut FilmcraftApp, label: &str| {
            let output = run_frame(ctx, app, vec![]);
            let at = output.shapes.iter().find_map(|s| text_center(&s.shape, label)).unwrap_or_else(|| panic!("label {label:?} not painted"));
            run_frame(ctx, app, vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                run_frame(
                    ctx,
                    app,
                    vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }],
                );
            }
        };

        // First launch: tick the checkbox and dismiss with Later.
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default());
        use_skipped_path(&mut app, path.clone());
        let ctx = egui::Context::default();
        crate::framework::install_headless(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        *app.updates_rt.found.lock().unwrap() =
            Some(craft_update::Release { tag: "v99.0.0".into(), version: craft_update::parse_version("99.0.0"), ..Default::default() });
        run_frame(&ctx, &mut app, vec![]);
        click_label(&ctx, &mut app, "Don't show again for this version");
        assert!(app.updates_rt.fork_skip_checked, "checkbox should be ticked");
        click_label(&ctx, &mut app, "Later");
        assert_eq!(read_skipped_version(&path).as_deref(), Some("v99.0.0"));
        assert!(app.updates_rt.found.lock().unwrap().is_none());

        // Simulated restart with the same release: suppressed.
        let mut app2 = FilmcraftApp::new(filmcraft_engine::Session::default());
        use_skipped_path(&mut app2, path.clone());
        let ctx2 = egui::Context::default();
        crate::framework::install_headless(&ctx2);
        *app2.updates_rt.found.lock().unwrap() =
            Some(craft_update::Release { tag: "v99.0.0".into(), version: craft_update::parse_version("99.0.0"), ..Default::default() });
        let output = run_frame(&ctx2, &mut app2, vec![]);
        let painted = format!("{:?}", output.shapes);
        assert!(!painted.contains("v99.0.0"), "same skipped version stays hidden at startup");
        assert!(app2.updates_rt.found.lock().unwrap().is_none());
        assert!(!app2.updates_rt.updater.prompt_open());
        assert_eq!(app2.updates_rt.updater.status(), &Status::Idle);

        // Simulated restart with a different, newer release: shown again.
        let mut app3 = FilmcraftApp::new(filmcraft_engine::Session::default());
        use_skipped_path(&mut app3, path.clone());
        let ctx3 = egui::Context::default();
        crate::framework::install_headless(&ctx3);
        *app3.updates_rt.found.lock().unwrap() =
            Some(craft_update::Release { tag: "v99.1.0".into(), version: craft_update::parse_version("99.1.0"), ..Default::default() });
        run_frame(&ctx3, &mut app3, vec![]);
        let output = run_frame(&ctx3, &mut app3, vec![]);
        let painted = format!("{:?}", output.shapes);
        assert!(painted.contains("v99.1.0"), "a newer version still shows the fork notice");
        assert!(!app3.updates_rt.updater.prompt_open());
        assert_eq!(app3.updates_rt.updater.status(), &Status::Idle);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn result_window_shows_every_status_but_idle() {
        let shown = [
            Status::Checking,
            Status::UpToDate,
            Status::Failed("offline".into()),
            Status::Installing,
            Status::Ready,
            Status::Managed,
            Status::Updated("1.2.3".into()),
            Status::InstallFailed("access denied".into()),
        ];
        for status in &shown {
            assert!(result_window_open(false, status, false), "{status:?} opens the dialog without a requested check");
        }
        assert!(!result_window_open(false, &Status::Idle, false));
        assert!(!result_window_open(true, &Status::Idle, false), "a check that found a release closes it");
        assert!(result_window_open(true, &Status::Idle, true), "a queued check keeps it open");
        assert!(!result_window_open(false, &Status::Idle, true), "a queued check does not open it");
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod nightly_tests {
    /// A Nightly build is updated by ArtCraft Launcher: the stable updater must not run, and a
    /// manual check says so instead of offering a release from another channel.
    #[test]
    fn a_nightly_app_never_asks_the_stable_updater() {
        let mut app = crate::FilmcraftApp::new(filmcraft_engine::Session::default());
        app.set_startup_update_check(true);
        app.disable_updates();
        assert!(super::check(&mut app).unwrap_err().contains("ArtCraft Launcher"));
    }
}
