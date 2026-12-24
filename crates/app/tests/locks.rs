//! Encryption, driven through the real window code.
//! Set OSD_SHOTS to a folder to save pictures of each screen.

mod common;

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Theme, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use osd_engine::synthetic::Plan;
use osd_storage::{Db, FILE_NAME, KEY_COPY, KEY_FILE, State, look};
use over_short_dashboard::Dashboard;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

type Window = Harness<'static, Option<Dashboard>>;

const PASSWORD: &str = "four made up words";
const SECOND: &str = "another made up one";

fn open_with(dir: &Path, size: [f32; 2], scale: f32, plan: Plan, lock_after: Option<Duration>) -> Window {
    let dir = dir.to_owned();
    let mut builder = Harness::builder()
        .with_size(vec2(size[0], size[1]) / scale)
        .with_pixels_per_point(scale)
        .with_theme(Theme::Light);
    if std::env::var_os("OSD_SHOTS").is_some() {
        builder = builder.renderer(common::graphics());
    }
    builder.build_ui_state(
        move |ui, state: &mut Option<Dashboard>| {
            let start = || {
                let d = Dashboard::start(dir.clone(), ui.ctx()).with_sample_plan(plan);
                match lock_after {
                    Some(wait) => d.with_lock_after(wait),
                    None => d,
                }
            };
            state.get_or_insert_with(start).show(ui);
        },
        None,
    )
}

fn open(dir: &Path) -> Window {
    let mut w = open_with(dir, [1200.0, 760.0], 1.0, Plan::SMALL, None);
    w.run_steps(3);
    w
}

/// Steps until no work is left. An open data folder asks to be drawn again
/// later, for the lock, so this counts steps and does not wait for quiet.
fn wait(w: &mut Window) {
    let start = Instant::now();
    w.step();
    while w.state().as_ref().unwrap().is_busy() {
        assert!(start.elapsed() < Duration::from_secs(60), "the job never finished");
        std::thread::sleep(Duration::from_millis(10));
        w.step();
    }
    w.run_steps(4);
}

fn click(w: &mut Window, label: &str) {
    w.get_by_label(label).click();
    wait(w);
}

fn page(w: &mut Window, label: &str) {
    let link = |w: &Window| w.get_all_by_role_and_label(Role::Button, label).next().unwrap().click();
    w.get_all_by_role_and_label(Role::Button, label).next().unwrap().scroll_to_me();
    w.run_steps(4);
    link(w);
    wait(w);
}

fn type_in(w: &mut Window, label: &str, text: &str) {
    let get = |w: &Window| w.get_all_by_label(label).find(|n| n.accesskit_node().is_text_input()).map(|n| n.rect());
    assert!(get(w).is_some(), "no box called {label}");
    w.get_all_by_label(label).find(|n| n.accesskit_node().is_text_input()).unwrap().focus();
    w.run_steps(2);
    w.key_press_modifiers(eframe::egui::Modifiers::COMMAND, Key::A);
    w.run_steps(1);
    w.get_all_by_label(label).find(|n| n.accesskit_node().is_text_input()).unwrap().type_text(text);
    w.run_steps(2);
}

fn says(w: &Window, part: &str) -> bool {
    w.query_all_by_label_contains(part).count() > 0
}

fn shot(w: &mut Window, name: &str) {
    if let Some(dir) = std::env::var_os("OSD_SHOTS") {
        w.render().unwrap().save(Path::new(&dir).join(name)).unwrap();
    }
}

fn recovery_on_screen(w: &Window) -> String {
    let is_line = |t: &str| t.len() == 19 && t.split('-').all(|g| g.len() == 4);
    let lines: Vec<String> = w
        .query_all_by_label_contains("-")
        .filter_map(|n| n.accesskit_node().label().or(n.accesskit_node().value()))
        .filter(|t| is_line(t))
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    lines.join("-")
}

const KEPT: &str = "I have kept this recovery key in a safe place";

/// Fills the folder with sample data and turns encryption on. Returns the
/// recovery key.
fn encrypted() -> (TempDir, Window, String) {
    let dir = tempdir().unwrap();
    let mut w = open(dir.path());
    click(&mut w, "Load sample data");
    page(&mut w, "Settings");
    click(&mut w, "Protect my data with a password");
    shot(&mut w, "1-turn-on.png");
    type_in(&mut w, "New password", PASSWORD);
    type_in(&mut w, "New password again", PASSWORD);
    click(&mut w, "Next");
    let recovery = recovery_on_screen(&w);
    shot(&mut w, "2-recovery-key.png");
    assert!(!dir.path().join(KEY_FILE).exists(), "nothing changes before the key is kept");
    click(&mut w, KEPT);
    click(&mut w, "Encrypt my data now");
    assert!(says(&w, "Your data is now encrypted."));
    assert!(says(&w, "Encryption is on"));
    shot(&mut w, "3-on.png");
    (dir, w, recovery)
}

fn readable(dir: &Path) -> bool {
    std::fs::read_dir(dir).unwrap().filter_map(|f| std::fs::read(f.unwrap().path()).ok()).any(|bytes| {
        [b"SQLite format 3".as_slice(), b"Synthetic 2024"].iter().any(|x| bytes.windows(x.len()).any(|w| w == *x))
    })
}

fn unlock(w: &mut Window, password: &str) {
    type_in(w, "Password", password);
    click(w, "Unlock");
}

#[test]
fn turn_on_lock_unlock_and_restart() {
    let (dir, mut w, _) = encrypted();
    assert!(!readable(dir.path()));
    page(&mut w, "Home");
    w.get_by_label("Total shorts");
    click(&mut w, "Lock now");
    w.get_by_label("Your data is locked");
    assert!(w.query_by_label("Total shorts").is_none() && w.query_by_label("Home").is_none());
    shot(&mut w, "4-locked.png");
    unlock(&mut w, "not the password");
    assert!(says(&w, "That password is not right."));
    w.get_by_label("Your data is locked");
    let boxed = w.get_all_by_label("Password").find(|n| n.accesskit_node().is_text_input()).unwrap();
    assert!(boxed.accesskit_node().is_focused(), "ready to type it again");
    shot(&mut w, "5-wrong.png");
    unlock(&mut w, PASSWORD);
    w.get_by_label("Total shorts");
    click(&mut w, "Use dark theme");
    drop(w);

    // Every job has to open the locked database too.
    let mut w = open(dir.path());
    w.get_by_label("Your data is locked");
    type_in(&mut w, "Password", PASSWORD);
    w.key_press(Key::Enter);
    wait(&mut w);
    w.get_by_label("Total shorts");
    w.get_by_label("Use light theme");
    page(&mut w, "Home");
    w.get_by_label("Remove sample data").scroll_to_me();
    w.run_steps(4);
    click(&mut w, "Remove sample data");
    w.get_by_label("Nothing here yet");
    click(&mut w, "Load sample data");
    w.get_by_label("Total shorts");
    assert!(!readable(dir.path()));
}

#[test]
fn a_forgotten_password() {
    let (dir, mut w, recovery) = encrypted();
    click(&mut w, "Lock now");
    click(&mut w, "I forgot my password");
    type_in(&mut w, "Recovery key", "0000-0000-0000-0000-0000-0000-0000-0000");
    type_in(&mut w, "New password", SECOND);
    type_in(&mut w, "New password again", SECOND);
    click(&mut w, "Next");
    assert!(says(&w, "That recovery key is not right."));
    shot(&mut w, "6-forgot.png");
    type_in(&mut w, "Recovery key", &recovery.to_lowercase());
    click(&mut w, "Next");
    let renewed = recovery_on_screen(&w);
    assert_ne!(renewed, recovery);
    click(&mut w, KEPT);
    click(&mut w, "Use these and open my data");
    assert!(says(&w, "Your new password and recovery key are in use."));
    click(&mut w, "Lock now");
    unlock(&mut w, PASSWORD);
    assert!(says(&w, "That password is not right."));
    // The first recovery key was good for one use.
    click(&mut w, "I forgot my password");
    type_in(&mut w, "Recovery key", &recovery);
    type_in(&mut w, "New password", PASSWORD);
    type_in(&mut w, "New password again", PASSWORD);
    click(&mut w, "Next");
    assert!(says(&w, "That recovery key is not right."));
    click(&mut w, "Back");
    unlock(&mut w, SECOND);
    assert!(says(&w, "Encryption is on"));
    drop(w);
    assert!(matches!(look(dir.path()).unwrap(), State::Locked(_)));
}

#[test]
fn change_the_password_and_turn_it_off() {
    let (dir, mut w, first) = encrypted();
    click(&mut w, "Change the password");
    type_in(&mut w, "Password now", "wrong one");
    type_in(&mut w, "New password", SECOND);
    type_in(&mut w, "New password again", SECOND);
    click(&mut w, "Save the new password");
    assert!(says(&w, "That password is not right."));
    type_in(&mut w, "Password now", PASSWORD);
    click(&mut w, "Save the new password");
    assert!(says(&w, "Your password is changed."));

    click(&mut w, "Make a new recovery key");
    type_in(&mut w, "Password now", SECOND);
    click(&mut w, "Next");
    assert_ne!(recovery_on_screen(&w), first);
    // Saving it beside the data is refused.
    w.state_mut().as_mut().unwrap().save_recovery(&dir.path().join("Recovery key.txt"));
    w.run_steps(3);
    assert!(says(&w, "Save it somewhere else."));
    let elsewhere = tempdir().unwrap();
    let file = elsewhere.path().join("Recovery key.txt");
    let shown = recovery_on_screen(&w);
    w.state_mut().as_mut().unwrap().save_recovery(&file);
    assert!(std::fs::read_to_string(&file).unwrap().contains(&shown));
    click(&mut w, KEPT);
    click(&mut w, "Use this recovery key");
    assert!(says(&w, "Your new recovery key is in use."));

    click(&mut w, "Turn encryption off");
    type_in(&mut w, "Password now", PASSWORD);
    click(&mut w, "Turn it off");
    assert!(says(&w, "That password is not right."));
    type_in(&mut w, "Password now", SECOND);
    click(&mut w, "Turn it off");
    assert!(says(&w, "Encryption is off."));
    drop(w);
    assert!(readable(dir.path()));
    assert!(!dir.path().join(KEY_FILE).exists() && !dir.path().join(KEY_COPY).exists());
    let store = Db::new(dir.path(), None).open().unwrap();
    assert!(store.is_healthy().unwrap() && store.counts().unwrap().entries > 0);
}

#[test]
fn the_app_locks_itself() {
    let (dir, w, _) = encrypted();
    drop(w);
    let mut w = open_with(dir.path(), [1200.0, 760.0], 1.0, Plan::SMALL, Some(Duration::from_millis(1500)));
    w.run_steps(3);
    unlock(&mut w, PASSWORD);
    assert!(w.query_by_label("Your data is locked").is_none());
    // Moving the mouse keeps it open well past the wait.
    let start = Instant::now();
    let mut x = 300.0;
    while start.elapsed() < Duration::from_millis(3000) {
        x += 1.0;
        w.hover_at(eframe::egui::pos2(x, 300.0));
        w.step();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(w.query_by_label("Your data is locked").is_none());
    std::thread::sleep(Duration::from_millis(1700));
    w.run_steps(3);
    w.get_by_label("Your data is locked");
}

#[test]
fn work_is_finished_before_locking() {
    let (dir, mut w, _) = encrypted();
    page(&mut w, "Home");
    w.get_by_label("Remove sample data").scroll_to_me();
    w.run_steps(4);
    w.get_by_label("Remove sample data").click();
    w.step();
    w.step();
    w.get_by_label("Lock now").click();
    wait(&mut w);
    w.get_by_label("Your data is locked");
    unlock(&mut w, PASSWORD);
    w.get_by_label("Nothing here yet");
    assert!(!readable(dir.path()));
}

#[test]
fn cancelling_and_closing_part_way_change_nothing() {
    for close in [false, true] {
        let dir = tempdir().unwrap();
        let mut w = open_with(dir.path(), [1200.0, 760.0], 1.0, Plan::FULL, None);
        w.run_steps(3);
        click(&mut w, "Load sample data");
        page(&mut w, "Settings");
        click(&mut w, "Protect my data with a password");
        type_in(&mut w, "New password", PASSWORD);
        type_in(&mut w, "New password again", PASSWORD);
        click(&mut w, "Next");
        click(&mut w, KEPT);
        w.get_by_label("Encrypt my data now").click();
        w.step();
        w.step();
        if !close {
            shot(&mut w, "7-working.png");
            w.get_by_label("Cancel").click();
            wait(&mut w);
            assert!(says(&w, "Cancelled. Nothing was changed."));
            w.get_by_label("Encryption is off");
        }
        drop(w);
        assert!(matches!(look(dir.path()).unwrap(), State::Open));
        let store = Db::new(dir.path(), None).open().unwrap();
        assert!(store.is_healthy().unwrap() && store.counts().unwrap().entries > 40_000);
        let left = std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name()).collect::<Vec<_>>();
        assert!(left.iter().all(|n| n == FILE_NAME || n == "in-use.lock"), "{left:?}");
    }
}

#[test]
fn the_offer_on_an_empty_start() {
    let dir = tempdir().unwrap();
    let mut w = open(dir.path());
    click(&mut w, "Protect it with a password…");
    type_in(&mut w, "New password", "short");
    assert!(says(&w, "Use at least 8 characters."));
    type_in(&mut w, "New password", PASSWORD);
    type_in(&mut w, "New password again", SECOND);
    assert!(says(&w, "The two are not the same yet."));
    type_in(&mut w, "New password again", PASSWORD);
    click(&mut w, "Next");
    click(&mut w, KEPT);
    click(&mut w, "Encrypt my data now");
    assert!(says(&w, "Your data is now encrypted."));
    drop(w);
    let mut w = open(dir.path());
    unlock(&mut w, PASSWORD);
    w.get_by_label("Nothing here yet");
}

#[test]
fn everything_fits_in_a_small_window_at_150_percent() {
    let (dir, w, _) = encrypted();
    drop(w);
    let mut w = open_with(dir.path(), [1200.0, 720.0], 1.5, Plan::SMALL, None);
    w.run_steps(4);
    let fits = |w: &Window, labels: &[&str]| {
        let x = w.ctx.content_rect().x_range();
        for l in labels {
            for n in w.query_all_by_label_contains(l) {
                assert!(x.contains(n.rect().left()) && x.contains(n.rect().right()), "{l}: {:?}", n.rect());
            }
        }
    };
    fits(&w, &["Password", "Unlock", "I forgot"]);
    click(&mut w, "I forgot my password");
    fits(&w, &["New password", "Recovery key", "Dashes", "Use at least", "Back"]);
    shot(&mut w, "8-forgot-150.png");
    click(&mut w, "Back");
    unlock(&mut w, PASSWORD);
    page(&mut w, "Settings");
    click(&mut w, "Make a new recovery key");
    fits(&w, &["Password now", "Lock now", "BitLocker", "If you lose", "Turn encryption off", "Everything the app"]);
    shot(&mut w, "9-settings-150.png");
}

/// Saves a full backup from the Settings page.
fn back_up_to(w: &mut Window, path: &Path) {
    let ctx = w.ctx.clone();
    w.state_mut().as_mut().unwrap().save_backup(path, &ctx);
    wait(w);
}

fn choose_backup(w: &mut Window, path: &Path) {
    let ctx = w.ctx.clone();
    w.state_mut().as_mut().unwrap().open_backup(path, &ctx);
    wait(w);
}

fn agree_and_restore(w: &mut Window) {
    w.get_by_label("Replace everything here with this backup").scroll_to_me();
    w.run_steps(3);
    click(w, "Replace everything here with this backup");
    w.get_by_label("Restore it now").scroll_to_me();
    w.run_steps(3);
    click(w, "Restore it now");
}

#[test]
fn a_readable_backup_goes_out_and_comes_back() {
    let (dir, out) = (tempdir().unwrap(), tempdir().unwrap());
    let file = out.path().join("b.zip");
    let mut w = open(dir.path());
    click(&mut w, "Load sample data");
    page(&mut w, "Settings");
    click(&mut w, "Back up everything");
    shot(&mut w, "30-backup.png");
    back_up_to(&mut w, &dir.path().join("b.zip"));
    assert!(says(&w, "Save it somewhere else."));
    assert!(!dir.path().join("b.zip").exists());
    back_up_to(&mut w, &file);
    assert!(says(&w, "Anyone who has the file can read it."));

    // An empty copy of the app on another PC takes it.
    let other = tempdir().unwrap();
    let mut w = open(other.path());
    assert!(says(&w, "Nothing here yet"));
    assert!(w.query_by_label("Restore a backup…").is_some());
    choose_backup(&mut w, &file);
    assert!(says(&w, "It holds"));
    assert!(says(&w, "Encryption stays off."));
    shot(&mut w, "31-restore.png");
    click(&mut w, "Restore it now");
    assert!(says(&w, "It holds"), "nothing happens before the tick");
    agree_and_restore(&mut w);
    assert!(says(&w, "The backup is restored."), "{:?}", w.state().as_ref().unwrap().is_busy());
    page(&mut w, "Home");
    assert!(says(&w, "Total shorts"));
}

#[test]
fn a_backup_with_its_own_password() {
    let (dir, out) = (tempdir().unwrap(), tempdir().unwrap());
    let file = out.path().join("b.zip");
    let mut w = open(dir.path());
    click(&mut w, "Load sample data");
    page(&mut w, "Settings");
    click(&mut w, "Back up everything");
    click(&mut w, "Lock it with a password");
    assert!(says(&w, "If you lose the password, nobody can open this backup."));
    type_in(&mut w, "New password", SECOND);
    type_in(&mut w, "New password again", SECOND);
    shot(&mut w, "32-backup-password.png");
    back_up_to(&mut w, &file);
    assert!(says(&w, "It is locked with a password."));
    assert!(!says(&w, "Anyone who has the file"));

    choose_backup(&mut w, &file);
    assert!(says(&w, "It is locked, so the app cannot say what is in it yet."));
    type_in(&mut w, "Password of the backup", "not this one at all");
    agree_and_restore(&mut w);
    assert!(!says(&w, "The backup is restored."));
    assert!(!dir.path().join("backups").exists(), "a wrong password changes nothing");
    type_in(&mut w, "Password of the backup", SECOND);
    click(&mut w, "Restore it now");
    assert!(says(&w, "The backup is restored. What was here before is saved in"));
    assert_eq!(std::fs::read_dir(dir.path().join("backups")).unwrap().count(), 1);
    assert!(matches!(look(dir.path()).unwrap(), State::Open), "encryption stays as it was here");
}

#[test]
fn an_encrypted_folder_makes_locked_backups_and_stays_locked() {
    let (dir, mut w, recovery) = encrypted();
    let out = tempdir().unwrap();
    let file = out.path().join("b.zip");
    click(&mut w, "Back up everything");
    assert!(says(&w, "The backup is locked too."));
    assert!(w.query_by_label("Leave it readable. Anyone who has the file can read your data.").is_none());
    back_up_to(&mut w, &file);
    assert!(says(&w, "It is locked with a password."));

    choose_backup(&mut w, &file);
    click(&mut w, "Use its recovery key");
    type_in(&mut w, "Recovery key of the backup", &recovery);
    agree_and_restore(&mut w);
    assert!(says(&w, "The backup is restored."));
    assert!(matches!(look(dir.path()).unwrap(), State::Locked(_)));
    for f in std::fs::read_dir(dir.path().join("backups")).unwrap() {
        let bytes = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!bytes.windows(15).any(|b| b == b"SQLite format 3"), "the safety copy is locked too");
    }

    // The same password still opens it.
    drop(w);
    let mut w = open(dir.path());
    type_in(&mut w, "Password", PASSWORD);
    click(&mut w, "Unlock");
    page(&mut w, "Home");
    assert!(says(&w, "Total shorts"));
}

#[test]
fn a_file_that_is_no_backup_is_refused() {
    let (dir, out) = (tempdir().unwrap(), tempdir().unwrap());
    let mut w = open(dir.path());
    let file = out.path().join("x.zip");
    std::fs::write(&file, "not a zip").unwrap();
    choose_backup(&mut w, &file);
    assert!(!says(&w, "It holds") && !says(&w, "Restore it now"));
    assert!(says(&w, "backup"));
}

/// Another window coming and going, or a bump of the desk, is not use.
#[test]
fn a_window_nobody_uses_still_locks() {
    use eframe::egui::{Event, pos2};
    let (dir, w, _) = encrypted();
    drop(w);
    let mut w = open_with(dir.path(), [1200.0, 760.0], 1.0, Plan::SMALL, Some(Duration::from_millis(1500)));
    w.run_steps(3);
    unlock(&mut w, PASSWORD);
    let start = Instant::now();
    let mut i = 0;
    while start.elapsed() < Duration::from_millis(3000) {
        i += 1;
        w.event(Event::WindowFocused(i % 2 == 0));
        w.event(Event::PointerMoved(pos2(300.0 + (i % 2) as f32, 300.0)));
        w.step();
        std::thread::sleep(Duration::from_millis(50));
    }
    w.get_by_label("Your data is locked");
}
