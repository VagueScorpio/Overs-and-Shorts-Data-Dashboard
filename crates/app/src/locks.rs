//! The password: the lock screen, the Settings page and what they do.

use crate::dashboard::{Dashboard, Done, Page, Session, Stage};
use crate::editing::WAIT;
use crate::folder::cloud_note;
use crate::importing::{Ask, text};
use crate::job::Job;
use crate::look::{count, scrolled};
use crate::views::Views;
use eframe::egui::{self, RichText, Ui};
use osd_storage::{
    Backup, DataKey, Db, KEY_COPY, KEY_FILE, KeyFile, SHORTEST_PASSWORD, Secret, StorageError, Zeroizing, back_up,
    decrypt, encrypt, look_inside, restore,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The setting for how many minutes to wait before locking. 0 is never.
pub(crate) const LOCK_AFTER: &str = "lock_after";
const USUAL_WAIT: u64 = 10;
const WAITS: [u64; 7] = [1, 5, 10, 15, 30, 60, 0];
/// How long before locking the app says so.
const NOTICE: Duration = Duration::from_secs(30);

const BOTH_LOST: &str = "If you lose both the password and the recovery key, nobody can open your data again. Not you, not the maker of this app, not Microsoft.";

const VERSION: &str = env!("CARGO_PKG_VERSION");

type Hidden = Zeroizing<String>;

/// A new password, typed twice.
#[derive(Default)]
struct NewPassword {
    first: Hidden,
    second: Hidden,
}

impl NewPassword {
    fn show(&mut self, ui: &mut Ui, see: bool) {
        secret_field(ui, "New password", &mut self.first, see);
        secret_field(ui, "New password again", &mut self.second, see);
        ui.weak(self.why_not().unwrap_or("The two match."));
    }

    /// Why this password cannot be used yet.
    fn why_not(&self) -> Option<&'static str> {
        const SHORT: &str = "Use at least 8 characters. Four or five unrelated words are strong and easy to remember.";
        if self.first.chars().count() < SHORTEST_PASSWORD {
            Some(SHORT)
        } else if self.second.is_empty() {
            Some("Type it a second time.")
        } else if *self.first != *self.second {
            Some("The two are not the same yet.")
        } else {
            None
        }
    }
}

fn secret_field(ui: &mut Ui, label: &str, text: &mut Hidden, see: bool) -> egui::Response {
    ui.horizontal(|ui| {
        let column = egui::Layout::left_to_right(egui::Align::Center);
        // A fixed name, so the cursor stays when a message moves the box.
        let id = egui::Id::unique(("secret box", label));
        let label = ui.allocate_ui_with_layout(egui::vec2(150.0, 24.0), column, |ui| {
            ui.set_min_width(150.0);
            ui.label(label)
        });
        ui.add(egui::TextEdit::singleline(&mut **text).id(id).password(!see).desired_width(300.0))
            .labelled_by(label.inner.id)
    })
    .inner
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    TurnOn,
    NewRecovery,
    Forgot,
}

/// New keys, not in use until the user has kept the recovery key.
pub(crate) struct Fresh {
    why: Why,
    keys: KeyFile,
    key: DataKey,
    recovery: Hidden,
    kept: bool,
}

pub(crate) enum FreshAct {
    Use,
    SaveText,
    Drop,
}

impl Fresh {
    fn show(&mut self, ui: &mut Ui, busy: bool) -> Option<FreshAct> {
        let mut act = None;
        ui.strong("Your recovery key");
        ui.label("Write it down, or save it to a USB stick you keep somewhere else. It opens your data if you forget the password. The app shows it only now.");
        ui.add_space(6.0);
        egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
            // Two lines, so it is easy to copy by hand.
            for line in [&self.recovery[..19], &self.recovery[20..]] {
                ui.label(RichText::new(line).monospace().size(20.0));
            }
        });
        ui.add_space(6.0);
        if ui.button("Save it as a text file…").clicked() {
            act = Some(FreshAct::SaveText);
        }
        if self.why != Why::TurnOn {
            ui.label("Your old recovery key stops working once you use this one.");
        }
        ui.label(BOTH_LOST);
        ui.add_space(6.0);
        ui.checkbox(&mut self.kept, "I have kept this recovery key in a safe place");
        ui.horizontal(|ui| {
            let name = match self.why {
                Why::TurnOn => "Encrypt my data now",
                Why::NewRecovery => "Use this recovery key",
                Why::Forgot => "Use these and open my data",
            };
            if ui.add_enabled(self.kept && !busy, egui::Button::new(name)).clicked() {
                act = Some(FreshAct::Use);
            }
            if ui.add_enabled(!busy, egui::Button::new("Cancel")).clicked() {
                act = Some(FreshAct::Drop);
            }
        });
        act
    }
}

/// Shown instead of the data while it is locked.
pub(crate) struct LockScreen {
    dir: PathBuf,
    keys: KeyFile,
    typed: Hidden,
    see: bool,
    forgot: bool,
    recovery: Hidden,
    new: NewPassword,
    fresh: Option<Fresh>,
    /// The password box gets the cursor once, not on every frame.
    ready: bool,
}

enum LockAct {
    Unlock,
    Recover,
    Fresh(FreshAct),
    Folder,
}

impl LockScreen {
    pub(crate) fn new(dir: PathBuf, keys: KeyFile) -> LockScreen {
        LockScreen {
            dir,
            keys,
            typed: Hidden::default(),
            see: false,
            forgot: false,
            recovery: Hidden::default(),
            new: NewPassword::default(),
            fresh: None,
            ready: false,
        }
    }

    fn show(&mut self, ui: &mut Ui, busy: bool, problem: Option<&str>) -> Option<LockAct> {
        let mut act = None;
        ui.add_space(40.0);
        ui.heading("Your data is locked");
        ui.add_space(8.0);
        if let Some(problem) = problem {
            ui.label(RichText::new(problem).strong());
            ui.add_space(8.0);
        }
        if let Some(fresh) = &mut self.fresh {
            act = fresh.show(ui, busy).map(LockAct::Fresh);
        } else if self.forgot {
            ui.label(
                "Type your recovery key and choose a new password. Dashes, spaces and small letters do not matter.",
            );
            ui.add_space(8.0);
            secret_field(ui, "Recovery key", &mut self.recovery, true);
            self.new.show(ui, self.see);
            ui.checkbox(&mut self.see, "Show what I type");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ok = !self.recovery.trim().is_empty() && self.new.why_not().is_none() && !busy;
                if ui.add_enabled(ok, egui::Button::new("Next")).clicked() {
                    act = Some(LockAct::Recover);
                }
                if ui.add_enabled(!busy, egui::Button::new("Back")).clicked() {
                    self.forgot = false;
                    self.recovery = Hidden::default();
                    self.new = NewPassword::default();
                }
            });
        } else {
            let typed = secret_field(ui, "Password", &mut self.typed, self.see);
            if !self.ready {
                typed.request_focus();
                self.ready = true;
            }
            let enter = typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.checkbox(&mut self.see, "Show what I type");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ok = !self.typed.is_empty() && !busy;
                if ui.add_enabled(ok, egui::Button::new("Unlock")).clicked() || (enter && ok) {
                    act = Some(LockAct::Unlock);
                }
                if ui.add_enabled(!busy, egui::Button::new("I forgot my password")).clicked() {
                    self.forgot = true;
                }
            });
        }
        ui.add_space(20.0);
        ui.weak(format!("Stored in {}", self.dir.display()));
        if ui.add_enabled(!busy, egui::Button::new("Choose another folder…")).clicked() {
            act = Some(LockAct::Folder);
        }
        act
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Task {
    #[default]
    None,
    On,
    Off,
    Change,
    Recovery,
    Backup,
    Restore,
}

#[derive(Default)]
pub(crate) struct SettingsPage {
    task: Task,
    now: Hidden,
    new: NewPassword,
    see: bool,
    fresh: Option<Fresh>,
    /// The backup gets a password of its own.
    own_lock: bool,
    /// The backup the user chose, and whether they agreed to replace everything.
    found: Option<Box<Backup>>,
    agreed: bool,
    by_recovery: bool,
}

enum Act {
    TurnOn,
    TurnOff,
    Change,
    NewRecovery,
    Fresh(FreshAct),
    Wait(u64),
    SaveBackup,
    ChooseBackup,
    Restore,
}

impl SettingsPage {
    /// Opens the page on the form for turning encryption on.
    pub(crate) fn offer() -> SettingsPage {
        SettingsPage { task: Task::On, ..SettingsPage::default() }
    }

    fn show(&mut self, ui: &mut Ui, encrypted: bool, wait: u64, busy: bool) -> Option<Act> {
        let mut act = None;
        ui.add_space(8.0);
        ui.heading("Settings");
        ui.add_space(8.0);
        ui.strong(if encrypted { "Encryption is on" } else { "Encryption is off" });
        ui.label(if encrypted {
            "Everything the app stores is locked: records, original files, documents, scans, page text, notes, layouts and settings. It opens only with your password or your recovery key."
        } else {
            "Anyone who can open this folder can read your data. You can lock it with a password. It is like putting the filing cabinet in a safe. This is your choice, and you can turn it off again."
        });
        ui.add_space(8.0);
        if let Some(fresh) = &mut self.fresh {
            act = fresh.show(ui, busy).map(Act::Fresh);
            return act;
        }
        let choices: &[(Task, &str)] = if encrypted {
            &[
                (Task::Change, "Change the password"),
                (Task::Recovery, "Make a new recovery key"),
                (Task::Off, "Turn encryption off"),
            ]
        } else {
            &[(Task::On, "Protect my data with a password")]
        };
        ui.horizontal_wrapped(|ui| {
            for (task, name) in choices {
                if ui.add(egui::Button::new(*name).selected(self.task == *task)).clicked() {
                    *self = SettingsPage { task: *task, ..SettingsPage::default() };
                }
            }
        });
        if choices.iter().any(|(t, _)| *t == self.task) {
            ui.add_space(4.0);
            egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                act = self.form(ui, busy);
            });
        }
        if encrypted {
            ui.add_space(16.0);
            ui.strong("Locking");
            ui.label(
                "Press “Lock now” at the bottom left when you walk away. A note, a form or an import you have not saved yet is not kept.",
            );
            ui.horizontal(|ui| {
                let label = ui.label("Lock by itself after");
                let name = |m: u64| match m {
                    0 => "Never".to_owned(),
                    1 => "1 minute without use".to_owned(),
                    m => format!("{m} minutes without use"),
                };
                egui::ComboBox::from_id_salt("lock after")
                    .width(200.0)
                    .selected_text(name(wait))
                    .show_ui(ui, |ui| {
                        for m in WAITS {
                            if ui.selectable_label(m == wait, name(m)).clicked() {
                                act = Some(Act::Wait(m));
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
        }
        ui.add_space(16.0);
        ui.strong("Full backup");
        ui.label("One file with everything: records, original files, documents, scans, notes, layouts and settings. Keep a copy on another drive, in case this one breaks.");
        ui.horizontal_wrapped(|ui| {
            for (task, name) in [(Task::Backup, "Back up everything"), (Task::Restore, "Restore a backup")] {
                if ui.add(egui::Button::new(name).selected(self.task == task)).clicked() {
                    *self = SettingsPage { task, ..SettingsPage::default() };
                }
            }
        });
        if matches!(self.task, Task::Backup | Task::Restore) {
            ui.add_space(4.0);
            egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let done = if self.task == Task::Backup {
                    self.backup_form(ui, encrypted, busy)
                } else {
                    self.restore_form(ui, encrypted, busy)
                };
                act = act.take().or(done);
            });
        }
        ui.add_space(16.0);
        ui.strong("Good to know");
        for line in [
            BOTH_LOST,
            "Files you save out of the app, such as a copy of a document, are not encrypted.",
            "Copies of the data folder that you made before turning encryption on can still be read. Delete the ones you do not need.",
            "The app writes over the readable file before it deletes it. A USB stick or SSD can still hold old pieces that no app can reach. For full protection, also use BitLocker or a new stick.",
        ] {
            ui.label(format!("• {line}"));
        }
        if encrypted {
            ui.label(format!("• When you copy or move your data, take the whole folder. {KEY_FILE} and {KEY_COPY} are needed to open it."));
        }
        act
    }

    fn backup_form(&mut self, ui: &mut Ui, encrypted: bool, busy: bool) -> Option<Act> {
        let mut ok = true;
        if encrypted {
            ui.label("The backup is locked too. It opens with the password or the recovery key you have now, even if you change them later.");
        } else {
            ui.radio_value(&mut self.own_lock, false, "Leave it readable. Anyone who has the file can read your data.");
            ui.radio_value(&mut self.own_lock, true, "Lock it with a password");
            if self.own_lock {
                ui.add_space(4.0);
                self.new.show(ui, self.see);
                ui.checkbox(&mut self.see, "Show what I type");
                ui.label(
                    "There is no recovery key for this file. If you lose the password, nobody can open this backup.",
                );
                ok = self.new.why_not().is_none();
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let save = ui.add_enabled(ok && !busy, egui::Button::new("Save the backup…")).clicked();
            if ui.button("Cancel").clicked() {
                *self = SettingsPage::default();
            }
            save.then_some(Act::SaveBackup)
        })
        .inner
    }

    fn restore_form(&mut self, ui: &mut Ui, encrypted: bool, busy: bool) -> Option<Act> {
        let Some(b) = &self.found else {
            ui.label("Choose the backup file. The app shows what is in it before anything changes.");
            ui.add_space(6.0);
            return ui
                .horizontal(|ui| {
                    let choose = ui.add_enabled(!busy, egui::Button::new("Choose a backup…")).clicked();
                    if ui.button("Cancel").clicked() {
                        *self = SettingsPage::default();
                    }
                    choose.then_some(Act::ChooseBackup)
                })
                .inner;
        };
        ui.strong(b.path.file_name().unwrap_or_default().to_string_lossy());
        ui.label(format!("Made on {} with version {}.", b.made, b.app));
        match b.counts {
            Some(c) => {
                let n =
                    |v: i64, one: &str| format!("{} {one}{}", count(v.unsigned_abs()), if v == 1 { "" } else { "s" });
                ui.label(format!(
                    "It holds {} for {} at {}, {} and {}.",
                    n(c.entries, "figure"),
                    n(c.attendants, "attendant"),
                    n(c.sites, "site"),
                    n(c.comments, "comment"),
                    n(c.files, "original file")
                ));
            }
            None => {
                ui.label("It is locked, so the app cannot say what is in it yet.");
            }
        }
        let locked = b.is_locked();
        if locked {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.by_recovery, false, "Use its password");
                ui.radio_value(&mut self.by_recovery, true, "Use its recovery key");
            });
            let label = if self.by_recovery { "Recovery key of the backup" } else { "Password of the backup" };
            secret_field(ui, label, &mut self.now, self.see || self.by_recovery);
            if !self.by_recovery {
                ui.checkbox(&mut self.see, "Show what I type");
            }
        }
        ui.add_space(4.0);
        ui.label("This replaces everything in the app now. The app first saves what is here now to the “backups” folder inside your data folder, so you can go back.");
        ui.label(if encrypted {
            "Your data stays encrypted, with the password you use now."
        } else if locked {
            "Encryption is off here, so the restored data will be readable by anyone who can open this folder."
        } else {
            "Encryption stays off."
        });
        ui.checkbox(&mut self.agreed, "Replace everything here with this backup");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let ok = self.agreed && !busy && (!locked || !self.now.trim().is_empty());
            let go = ui.add_enabled(ok, egui::Button::new("Restore it now")).clicked();
            if ui.button("Cancel").clicked() {
                *self = SettingsPage::default();
            }
            go.then_some(Act::Restore)
        })
        .inner
    }

    fn form(&mut self, ui: &mut Ui, busy: bool) -> Option<Act> {
        let task = self.task;
        ui.label(match task {
            Task::On => "Choose a password. Next, the app shows you a recovery key. Nothing is encrypted until you have kept it.",
            Task::Off => "The data will be readable again by anyone who can open this folder.",
            Task::Recovery => "Use this if the old recovery key is lost, or if someone else may have seen it.",
            _ => "Your recovery key stays the same.",
        });
        ui.add_space(6.0);
        if task != Task::On {
            secret_field(ui, "Password now", &mut self.now, self.see);
        }
        if matches!(task, Task::On | Task::Change) {
            self.new.show(ui, self.see);
        }
        ui.checkbox(&mut self.see, "Show what I type");
        ui.add_space(6.0);
        let ok = (task == Task::On || !self.now.is_empty())
            && (matches!(task, Task::Off | Task::Recovery) || self.new.why_not().is_none());
        let mut act = None;
        ui.horizontal(|ui| {
            let (name, done) = match task {
                Task::Off => ("Turn it off", Act::TurnOff),
                Task::Change => ("Save the new password", Act::Change),
                Task::Recovery => ("Next", Act::NewRecovery),
                _ => ("Next", Act::TurnOn),
            };
            if ui.add_enabled(ok && !busy, egui::Button::new(name)).clicked() {
                act = Some(done);
            }
            if ui.button("Cancel").clicked() {
                *self = SettingsPage::default();
            }
        });
        act
    }
}

/// The text boxes remember what was typed, for undo. This clears them.
fn forget_typing(ctx: &egui::Context) {
    ctx.data_mut(|d| d.clear());
}

/// Checks the password, on a thread because that is slow on purpose.
fn check(dir: &Path, password: &str) -> Result<(KeyFile, DataKey), String> {
    let keys = KeyFile::read(dir).map_err(text)?;
    let key = keys.unlock(Secret::Password(password)).map_err(text)?;
    Ok((keys, key))
}

fn open(dir: &Path, key: Option<DataKey>) -> Result<Box<Session>, String> {
    Session::open(dir, Db::new(dir, key)).map(Box::new).map_err(text)
}

impl Dashboard {
    pub(crate) fn show_locked(&mut self, ui: &mut Ui) {
        let (busy, problem) = (self.job.is_some(), self.problem.clone());
        let label = self.job.as_ref().map(|j| j.label);
        let mut act = None;
        egui::CentralPanel::default().show(ui, |ui| {
            scrolled(ui, "lock screen", |ui| {
                ui.set_max_width(ui.available_width().min(620.0));
                if let Stage::Locked(l) = &mut self.stage {
                    act = l.show(ui, busy, problem.as_deref());
                }
                if let Some(label) = label {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(label);
                    });
                }
            });
        });
        let ctx = ui.ctx().clone();
        let Stage::Locked(l) = &mut self.stage else { return };
        let Some(act) = act else { return };
        self.problem = None;
        let dir = l.dir.clone();
        match act {
            LockAct::Folder => self.ask = Some(Ask::Folder),
            LockAct::Unlock => {
                let typed = std::mem::take(&mut l.typed);
                l.ready = false;
                forget_typing(&ctx);
                self.job = Some(Job::start("Unlocking", false, &ctx, move |_| {
                    let (keys, key) = check(&dir, &typed)?;
                    let session = open(&dir, Some(key))?;
                    // A missing copy of the key file is put back. If that does
                    // not work, the data is open all the same.
                    let said =
                        keys.repair(&dir).err().map(|e| format!("The copy of the key file was not renewed. {e}"));
                    Ok(Done::Opened(session, said.unwrap_or_default()))
                }));
            }
            LockAct::Recover => {
                let (keys, typed, new) = (l.keys.clone(), l.recovery.clone(), std::mem::take(&mut l.new));
                l.new = NewPassword { first: new.first.clone(), second: new.second.clone() };
                self.job = Some(Job::start("Checking the recovery key", false, &ctx, move |_| {
                    let key = keys.unlock(Secret::Recovery(&typed)).map_err(text)?;
                    let keys = keys.with_password(&key, &new.first).map_err(text)?;
                    let (keys, recovery) = keys.with_new_recovery(&key).map_err(text)?;
                    Ok(Done::Fresh(Box::new(Fresh { why: Why::Forgot, keys, key, recovery, kept: false })))
                }));
            }
            LockAct::Fresh(FreshAct::SaveText) => self.ask = Some(Ask::RecoveryKey),
            LockAct::Fresh(FreshAct::Drop) => {
                let keys = l.keys.clone();
                **l = LockScreen::new(dir, keys);
                forget_typing(&ctx);
            }
            LockAct::Fresh(FreshAct::Use) => {
                let Some(fresh) = l.fresh.take() else { return };
                l.keys = fresh.keys.clone();
                l.forgot = false;
                l.recovery = Hidden::default();
                l.new = NewPassword::default();
                forget_typing(&ctx);
                self.job = Some(Job::start("Unlocking", false, &ctx, move |_| {
                    // Open first, so a damaged database does not cost the old keys.
                    let session = open(&dir, Some(fresh.key.clone()))?;
                    fresh.keys.write(&dir).map_err(text)?;
                    Ok(Done::Opened(session, "Your new password and recovery key are in use.".to_owned()))
                }));
            }
        }
    }

    /// Shown while the database is being changed over.
    pub(crate) fn show_working(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(64.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(560.0);
                let Some(job) = &self.job else { return };
                ui.heading(job.label);
                ui.add_space(8.0);
                ui.label("The app makes a new copy, checks it in full, and only then puts it in place of the old one. If the PC stops now, nothing is lost.");
                ui.add_space(12.0);
                ui.add(egui::ProgressBar::new(job.fraction()).desired_width(320.0).show_percentage());
                ui.add_space(8.0);
                let name = if job.is_stopping() { "Stopping…" } else { "Cancel" };
                if ui.add_enabled(!job.is_stopping(), egui::Button::new(name)).clicked() {
                    job.cancel();
                }
            });
        });
    }

    pub(crate) fn show_settings(&mut self, ui: &mut Ui) {
        let Stage::Ready(s) = &self.stage else { return };
        let (dir, encrypted, busy) = (s.dir.clone(), s.db.is_encrypted(), self.job.is_some());
        let mut act = None;
        scrolled(ui, "Settings", |ui| {
            ui.set_max_width(ui.available_width().min(720.0));
            act = self.settings.show(ui, encrypted, self.lock_minutes, busy);
        });
        let Some(act) = act else { return };
        let ctx = ui.ctx().clone();
        if !matches!(act, Act::Wait(_)) {
            self.problem = None;
        }
        let page = &mut self.settings;
        match act {
            Act::Wait(m) => {
                self.lock_minutes = m;
                self.remember(LOCK_AFTER, m.to_string());
            }
            Act::SaveBackup => self.ask = Some(Ask::Backup),
            Act::ChooseBackup => self.ask = Some(Ask::OpenBackup),
            Act::Restore => {
                let Some(b) = page.found.clone() else { return };
                let (typed, by_recovery) = (page.now.clone(), page.by_recovery);
                self.job = Some(Job::start("Checking the backup", false, &ctx, move |_| {
                    let secret = if by_recovery { Secret::Recovery(&typed) } else { Secret::Password(&typed) };
                    Ok(Done::CanRestore(b.unlock(secret).map_err(text)?))
                }));
            }
            Act::TurnOn => {
                let new = page.new.first.clone();
                self.job = Some(Job::start("Making your keys", false, &ctx, move |_| {
                    let (keys, key, recovery) = KeyFile::create(&new).map_err(text)?;
                    Ok(Done::Fresh(Box::new(Fresh { why: Why::TurnOn, keys, key, recovery, kept: false })))
                }));
            }
            Act::NewRecovery => {
                let now = std::mem::take(&mut page.now);
                self.job = Some(Job::start("Checking the password", false, &ctx, move |_| {
                    let (keys, key) = check(&dir, &now)?;
                    let (keys, recovery) = keys.with_new_recovery(&key).map_err(text)?;
                    Ok(Done::Fresh(Box::new(Fresh { why: Why::NewRecovery, keys, key, recovery, kept: false })))
                }));
            }
            Act::Change => {
                let (now, new) = (std::mem::take(&mut page.now), page.new.first.clone());
                self.job = Some(Job::start("Changing the password", false, &ctx, move |_| {
                    let (keys, key) = check(&dir, &now)?;
                    keys.with_password(&key, &new).and_then(|k| k.write(&dir)).map_err(text)?;
                    Ok(Done::KeysChanged(
                        "Your password is changed. Copies of this folder made earlier still open with the old one.",
                    ))
                }));
            }
            Act::TurnOff => {
                let now = std::mem::take(&mut page.now);
                self.job = Some(Job::start("Checking the password", false, &ctx, move |_| {
                    Ok(Done::TurnOff(check(&dir, &now)?.1))
                }));
            }
            Act::Fresh(FreshAct::SaveText) => self.ask = Some(Ask::RecoveryKey),
            Act::Fresh(FreshAct::Drop) => {
                self.settings = SettingsPage::default();
                forget_typing(&ctx);
            }
            Act::Fresh(FreshAct::Use) => {
                let Some(fresh) = page.fresh.take() else { return };
                if fresh.why == Why::TurnOn {
                    if !self.may_convert() {
                        self.settings.fresh = Some(fresh);
                        return;
                    }
                    self.convert("Encrypting your data", &ctx, Some(fresh), None);
                } else {
                    self.settings = SettingsPage::default();
                    self.problem = Some(match fresh.keys.write(&dir) {
                        Ok(()) => "Your new recovery key is in use. The old one no longer works.".to_owned(),
                        Err(e) => format!("The new recovery key was not saved, so keep the old one. {e}"),
                    });
                }
            }
        }
    }

    /// Changing the database over closes everything that is open.
    fn may_convert(&mut self) -> bool {
        if self.wizard.is_some() {
            self.problem = Some("Finish or close the import on the Imports page first.".to_owned());
        } else if self.is_busy() {
            self.problem = Some(WAIT.to_owned());
        } else {
            return self.keep_draft();
        }
        false
    }

    pub(crate) fn turn_off(&mut self, key: DataKey, ctx: &egui::Context) {
        if self.may_convert() {
            self.convert("Turning encryption off", ctx, None, Some(key));
        }
    }

    /// Saves everything to one file.
    pub fn save_backup(&mut self, path: &Path, ctx: &egui::Context) {
        if !self.may_save_to(path) {
            return;
        }
        if self.is_busy() {
            self.problem = Some(WAIT.to_owned());
            return;
        }
        self.save_settings();
        let Stage::Ready(s) = &self.stage else { return };
        let (dir, db, path) = (s.dir.clone(), s.db.clone(), path.to_owned());
        let own = self.settings.own_lock && !db.is_encrypted();
        let password = own.then(|| self.settings.new.first.clone());
        self.settings = SettingsPage::default();
        self.problem = None;
        forget_typing(ctx);
        self.job = Some(Job::start("Backing up", true, ctx, move |p| {
            let p = p.clone();
            let locked = own || db.is_encrypted();
            let cloud = path.parent().map_or("", cloud_note);
            let done = back_up(&dir, &db, &path, password.as_ref().map(|w| w.as_str()), VERSION, move |f| p.report(f));
            Ok(Done::Saved(match done {
                Ok(()) if locked => format!("Backed up to {}. It is locked with a password.{cloud}", path.display()),
                Ok(()) => format!("Backed up to {}. Anyone who has the file can read it.{cloud}", path.display()),
                Err(StorageError::Cancelled) => "Cancelled. No backup was saved.".to_owned(),
                Err(e) => format!("No backup was saved. {e}"),
            }))
        }));
    }

    /// Shows what is in a backup. Nothing changes yet.
    pub fn open_backup(&mut self, path: &Path, ctx: &egui::Context) {
        if self.is_busy() {
            self.problem = Some(WAIT.to_owned());
            return;
        }
        let path = path.to_owned();
        self.problem = None;
        self.job = Some(Job::start("Opening the backup", false, ctx, move |_| {
            // Not a change, so what is on screen stays.
            Ok(look_inside(&path).map_or_else(|e| Done::Saved(text(e)), |b| Done::Found(Box::new(b))))
        }));
    }

    pub(crate) fn show_backup(&mut self, found: Box<Backup>) {
        self.page = Page::Settings;
        self.settings = SettingsPage { task: Task::Restore, found: Some(found), ..SettingsPage::default() };
    }

    /// The offer on the empty first page.
    pub(crate) fn offer_restore(&mut self) {
        self.page = Page::Settings;
        self.settings = SettingsPage { task: Task::Restore, ..SettingsPage::default() };
        self.ask = Some(Ask::OpenBackup);
    }

    /// `key` opens the backup, if it is locked.
    pub(crate) fn restore(&mut self, key: Option<DataKey>, ctx: &egui::Context) {
        let Some(from) = self.settings.found.clone() else { return };
        if !self.may_convert() {
            return;
        }
        self.save_settings();
        let Stage::Ready(s) = &self.stage else { return };
        let (dir, db) = (s.dir.clone(), s.db.clone());
        // This closes the database, which has to be free to be replaced.
        self.stage = Stage::Working;
        self.settings = SettingsPage::default();
        self.forget(ctx);
        self.job = Some(Job::start("Restoring the backup", true, ctx, move |p| {
            let p = p.clone();
            let said = match restore(&dir, &db, &from, key.as_ref(), VERSION, move |f| p.report(f)) {
                Ok(None) => "The backup is restored.".to_owned(),
                Ok(Some(kept)) => {
                    format!("The backup is restored. What was here before is saved in {}.", kept.display())
                }
                Err(StorageError::Cancelled) => "Cancelled. Nothing was changed.".to_owned(),
                Err(e @ StorageError::NotRemoved(_)) => text(e),
                Err(e) => format!("Nothing was changed. {e}"),
            };
            let session = Session::open(&dir, db).map(Box::new).map_err(text)?;
            Ok(Done::Opened(session, said))
        }));
    }

    /// Exactly one of `on` and `off` is given.
    fn convert(&mut self, label: &'static str, ctx: &egui::Context, on: Option<Fresh>, off: Option<DataKey>) {
        self.save_settings();
        let Stage::Ready(s) = &self.stage else { return };
        let dir = s.dir.clone();
        // This closes the database, which has to be free to be replaced.
        self.stage = Stage::Working;
        self.settings = SettingsPage::default();
        self.forget(ctx);
        self.job = Some(Job::start(label, true, ctx, move |p| {
            let report = {
                let p = p.clone();
                move |f| p.report(f)
            };
            let (done, key, good) = match (on, off) {
                (Some(f), _) => (
                    encrypt(&dir, &f.keys, &f.key, report),
                    Some(f.key.clone()),
                    "Your data is now encrypted. Copies of this folder that you made earlier can still be read.",
                ),
                (None, Some(key)) => (
                    decrypt(&dir, &key, report),
                    Some(key),
                    "Encryption is off. Your data can be read without a password.",
                ),
                (None, None) => return Err("Nothing was changed.".to_owned()),
            };
            let said = match done {
                Ok(()) => good.to_owned(),
                Err(StorageError::Cancelled) => "Cancelled. Nothing was changed.".to_owned(),
                Err(e @ (StorageError::NotRemoved(_) | StorageError::BackupReadable(_))) => text(e),
                Err(e) => format!("Nothing was changed. {e}"),
            };
            // Look at the file itself, so this fits whatever happened.
            let locked = matches!(osd_storage::look(&dir).map_err(text)?, osd_storage::State::Locked(_));
            Ok(Done::Opened(open(&dir, key.filter(|_| locked))?, said))
        }));
    }

    pub(crate) fn show_fresh(&mut self, fresh: Box<Fresh>, ctx: &egui::Context) {
        forget_typing(ctx);
        match &mut self.stage {
            Stage::Locked(l) => l.fresh = Some(*fresh),
            Stage::Ready(_) => self.settings = SettingsPage { fresh: Some(*fresh), ..SettingsPage::default() },
            _ => {}
        }
    }

    pub(crate) fn keys_changed(&mut self, ctx: &egui::Context) {
        self.settings = SettingsPage::default();
        forget_typing(ctx);
    }

    /// Writes the recovery key where the user chose. Beside the data it would
    /// be like leaving the key in the lock.
    pub fn save_recovery(&mut self, path: &Path) {
        let (dir, fresh) = match &self.stage {
            Stage::Locked(l) => (&l.dir, &l.fresh),
            Stage::Ready(s) => (&s.dir, &self.settings.fresh),
            _ => return,
        };
        let Some(fresh) = fresh else { return };
        let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
        if path.parent().is_some_and(|p| full(p).starts_with(full(dir))) {
            self.problem = Some(
                "Save it somewhere else. In the data folder, anyone who finds your data also finds the key to it."
                    .to_owned(),
            );
            return;
        }
        let words = Zeroizing::new(format!(
            "Recovery key for the Overs and Shorts Data Dashboard\r\n\r\n{}\r\n\r\nIt opens the data without the password. Keep it away from the PC that holds the data.\r\n",
            *fresh.recovery
        ));
        self.problem = Some(match std::fs::write(path, words.as_bytes()) {
            Ok(()) => format!("Saved to {}. Anyone who can read that file can open your data.", path.display()),
            Err(e) => format!("The recovery key was not saved. ({e})"),
        });
    }

    pub(crate) fn read_wait(&mut self, saved: Option<String>) {
        self.lock_minutes = saved.and_then(|m| m.parse().ok()).filter(|m| WAITS.contains(m)).unwrap_or(USUAL_WAIT);
        self.active = Instant::now();
        self.lock_asked = false;
    }

    /// How long until the app locks itself, if it will.
    fn time_left(&self) -> Option<Duration> {
        let Stage::Ready(s) = &self.stage else { return None };
        if !s.db.is_encrypted() {
            return None;
        }
        let wait = self.lock_test.or((self.lock_minutes > 0).then(|| Duration::from_secs(self.lock_minutes * 60)))?;
        Some(wait.saturating_sub(self.active.elapsed()))
    }

    pub fn is_locked(&self) -> bool {
        matches!(self.stage, Stage::Locked(_))
    }

    /// Locks when it is time. The window calls this even while it is hidden.
    pub fn tick(&mut self, ctx: &egui::Context) {
        let left = self.time_left();
        if !self.lock_asked && left != Some(Duration::ZERO) {
            if let Some(left) = left {
                let next = if left > NOTICE { left - NOTICE } else { left.min(Duration::from_secs(1)) };
                ctx.request_repaint_after(next.max(Duration::from_millis(20)));
            }
            return;
        }
        // Work in progress is finished first. Its end wakes the window again.
        if self.is_busy() {
            return;
        }
        self.lock(ctx);
    }

    /// Typing, clicks, scrolling and real mouse travel count as use. A change of
    /// focus or a bump of the desk does not, or the app might never lock.
    pub(crate) fn note_use(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| is_use(&i.events, &mut self.pointer)) {
            self.active = Instant::now();
        }
    }

    pub(crate) fn lock_notice(&self) -> Option<String> {
        if self.lock_asked && self.job.is_some() {
            return Some("The app locks as soon as this work is finished.".to_owned());
        }
        let left = self.time_left().filter(|t| *t <= NOTICE && self.lock_test.is_none())?;
        Some(match left.as_secs() {
            0 if self.job.is_some() => "The app locks as soon as this work is finished.".to_owned(),
            s => format!("The app locks in {} seconds. Move the mouse to stay.", s + 1),
        })
    }

    fn lock(&mut self, ctx: &egui::Context) {
        self.lock_asked = false;
        self.keep_draft();
        self.save_settings();
        let Stage::Ready(s) = &self.stage else { return };
        if !s.db.is_encrypted() {
            return;
        }
        let dir = s.dir.clone();
        self.stage = match KeyFile::read(&dir) {
            Ok(keys) => Stage::Locked(Box::new(LockScreen::new(dir, keys))),
            Err(e) => Stage::Blocked { title: "Your data is locked", text: text(e) },
        };
        self.settings = SettingsPage::default();
        self.forget(ctx);
    }

    /// Drops everything from the data that is still in the window.
    pub(crate) fn forget(&mut self, ctx: &egui::Context) {
        self.views = Views::default();
        self.wizard = None;
        self.ask = None;
        self.pending = None;
        self.problem = None;
        self.clear_pages();
        forget_typing(ctx);
        ctx.request_repaint();
    }

    /// The offer on the empty first page.
    pub(crate) fn offer_encryption(&mut self) {
        self.settings = SettingsPage::offer();
        self.page = Page::Settings;
    }

    /// What to add when a file leaves the app.
    pub(crate) fn plain_copy_note(&self) -> &'static str {
        match &self.stage {
            Stage::Ready(s) if s.db.is_encrypted() => " This copy is not encrypted.",
            _ => "",
        }
    }
}

/// How far the mouse must travel, in points, before it counts.
const TRAVEL: f32 = 4.0;

/// `last` is where the mouse was when it last counted.
fn is_use(events: &[egui::Event], last: &mut Option<egui::Pos2>) -> bool {
    use egui::Event as E;
    let mut used = false;
    for e in events {
        used |= match e {
            E::PointerMoved(to) => {
                let from = *last.get_or_insert(*to);
                let moved = from.distance(*to) >= TRAVEL;
                if moved {
                    *last = Some(*to);
                }
                moved
            }
            E::MouseMoved(_) | E::PointerGone | E::WindowFocused(_) | E::ModifiersChanged(_) => false,
            _ => true,
        };
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, Vec2, pos2};

    #[test]
    fn only_real_use_keeps_the_app_open() {
        let mut last = None;
        let still = [
            Event::PointerMoved(pos2(100.0, 100.0)),
            Event::WindowFocused(false),
            Event::WindowFocused(true),
            Event::ModifiersChanged(Modifiers::NONE),
            Event::PointerGone,
            Event::MouseMoved(Vec2::new(1.0, 0.0)),
        ];
        for _ in 0..50 {
            assert!(!is_use(&still, &mut last));
        }
        // A shaking desk moves the mouse back and forth, but not away.
        for i in 0..50 {
            assert!(!is_use(&[Event::PointerMoved(pos2(100.0 + (i % 3) as f32, 100.0))], &mut last));
        }
        // Slow travel adds up.
        let slow = (0..20).filter(|i| is_use(&[Event::PointerMoved(pos2(100.0 + *i as f32, 100.0))], &mut last));
        assert_eq!(slow.count(), 4);
        assert!(is_use(&[Event::Text("a".into())], &mut last));
        assert!(is_use(&[Event::Zoom(1.1)], &mut last));
    }
}
