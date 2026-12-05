<<<<<<< HEAD
//! The window and the global hotkeys.
=======
//! The window. On desktop it also owns the global hotkeys; on Android it is a
//! full-screen touch UI with no hotkeys and no desktop-audio picker.
>>>>>>> dbbd3e0 (More Features & Android support!)

use crate::backend::audio::{self, Devices};
use crate::backend::config::{self, Desktop, Settings};
use crate::backend::engine::{Engine, Message, Status, REPLAY_SECONDS};
<<<<<<< HEAD
use crate::backend::{platform, Action};
use eframe::egui;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

type Bindings = Arc<Mutex<Vec<(u32, Action)>>>;

struct Hotkeys {
    /// Must be created and used on the GUI thread (required on Windows).
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    bindings: Bindings,
    problem: String,
}

impl Hotkeys {
    fn new(tx: Sender<Message>) -> Hotkeys {
        let bindings: Bindings = Arc::default();
        let map = bindings.clone();
        // A separate thread, so hotkeys work while the window is not painting.
        thread::spawn(move || {
            let mut last: Option<(u32, Instant)> = None;
            while let Ok(event) = GlobalHotKeyEvent::receiver().recv() {
                if event.state != HotKeyState::Pressed {
                    continue;
                }
                // Ignore key auto-repeat.
                let repeat = last.is_some_and(|(id, at)| {
                    id == event.id && at.elapsed() < Duration::from_millis(600)
                });
                last = Some((event.id, Instant::now()));
                if repeat {
                    continue;
                }
                let action = map
                    .lock()
                    .ok()
                    .and_then(|m| m.iter().find(|(id, _)| *id == event.id).map(|(_, a)| *a));
                if let Some(action) = action {
                    if tx.send(Message::Do(action)).is_err() {
                        break;
                    }
                }
            }
        });
        let (manager, problem) = match GlobalHotKeyManager::new() {
            Ok(m) => (Some(m), String::new()),
            Err(e) => (None, format!("Global hotkeys unavailable: {e}")),
        };
        Hotkeys {
            manager,
            registered: Vec::new(),
            bindings,
            problem,
        }
    }

    fn apply(&mut self, keys: &[String; 4]) {
        let Some(manager) = &self.manager else { return };
        for key in self.registered.drain(..) {
            let _ = manager.unregister(key);
        }
        let mut problems = Vec::new();
        let mut map = Vec::new();
        for action in Action::ALL {
            let text = &keys[action as usize];
            let result = text
                .trim()
                .parse::<HotKey>()
                .map_err(|e| e.to_string())
                .and_then(|k| manager.register(k).map(|_| k).map_err(|e| e.to_string()));
            match result {
                Ok(key) => {
                    self.registered.push(key);
                    map.push((key.id(), action));
                }
                Err(e) => problems.push(format!("'{text}': {e}")),
            }
        }
        if let Ok(mut bindings) = self.bindings.lock() {
            *bindings = map;
        }
        self.problem = problems.join("\n");
    }
}

struct App {
=======
use crate::backend::history::{format_duration, Entry, History};
use crate::backend::{platform, Action};
use eframe::egui;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod editor_ui;
#[cfg(not(target_os = "android"))]
mod hotkeys;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Record,
    History,
    Editor,
}

struct App {
    tab: Tab,
    history: Arc<Mutex<History>>,
    /// Logged files that no longer exist (see `refresh_missing`).
    missing: HashSet<PathBuf>,
    editor: editor_ui::EditorUi,
    /// Height of Android's status bar, which the window is drawn under.
    #[cfg(target_os = "android")]
    status_bar_px: Option<i32>,
>>>>>>> dbbd3e0 (More Features & Android support!)
    tx: Sender<Message>,
    status: Arc<Mutex<Status>>,
    shared: Arc<Mutex<Settings>>,
    settings: Settings,
    devices: Devices,
    device_problem: String,
<<<<<<< HEAD
    hotkeys: Hotkeys,
=======
    /// Looked up once: on Linux this runs a subprocess.
    files_dir: String,
    #[cfg(not(target_os = "android"))]
    hotkeys: hotkeys::Hotkeys,
>>>>>>> dbbd3e0 (More Features & Android support!)
}

impl App {
    fn refresh_devices(&mut self) {
        match audio::list_devices() {
            Ok(d) => {
                self.devices = d;
                self.device_problem.clear();
            }
            Err(e) => self.device_problem = e,
        }
    }

    fn store(&mut self) {
        if let Ok(mut s) = self.shared.lock() {
            *s = self.settings.clone();
        }
        if let Err(e) = self.settings.save(&config::path()) {
            self.device_problem = format!("Could not save settings: {e}");
        }
    }

    fn device_pickers(&mut self, ui: &mut egui::Ui) {
        let before = self.settings.clone();
<<<<<<< HEAD
=======
        // Phones are narrower than the desktop window.
        let width = (ui.available_width() - 110.0).clamp(150.0, 320.0);
>>>>>>> dbbd3e0 (More Features & Android support!)

        let mic_label = match &self.settings.mic {
            None => "None".to_string(),
            Some(id) if id == "default" => "System default".to_string(),
            Some(id) => self
                .devices
                .mics
                .iter()
                .find(|d| &d.id == id)
                .map_or_else(|| format!("{id} (missing)"), |d| d.label.clone()),
        };
        ui.label("Microphone");
        egui::ComboBox::from_id_salt("mic")
<<<<<<< HEAD
            .width(320.0)
=======
            .width(width)
>>>>>>> dbbd3e0 (More Features & Android support!)
            .selected_text(mic_label)
            .show_ui(ui, |ui| {
                let mic = &mut self.settings.mic;
                ui.selectable_value(mic, None, "None");
                ui.selectable_value(mic, Some("default".into()), "System default");
                for d in &self.devices.mics {
                    ui.selectable_value(mic, Some(d.id.clone()), d.label.as_str());
                }
            });
        ui.end_row();

<<<<<<< HEAD
        let all = if cfg!(windows) {
            "Desktop audio (default output)"
        } else {
            "All desktop audio"
        };
        let desktop_label = match &self.settings.desktop {
            Desktop::Off => "None".to_string(),
            Desktop::All => all.to_string(),
            Desktop::Sink(id) => self
                .devices
                .sinks
                .iter()
                .find(|d| &d.id == id)
                .map_or_else(|| format!("{id} (missing)"), |d| d.label.clone()),
        };
        ui.label("Desktop audio");
        egui::ComboBox::from_id_salt("desktop")
            .width(320.0)
            .selected_text(desktop_label)
            .show_ui(ui, |ui| {
                let desktop = &mut self.settings.desktop;
                ui.selectable_value(desktop, Desktop::Off, "None");
                ui.selectable_value(desktop, Desktop::All, all);
                for d in &self.devices.sinks {
                    ui.selectable_value(desktop, Desktop::Sink(d.id.clone()), d.label.as_str());
                }
            });
        ui.end_row();
=======
        // Android records other apps' audio through a screen-capture grant.
        #[cfg(target_os = "android")]
        {
            let mut on = self.settings.desktop != Desktop::Off;
            ui.label("Other apps");
            ui.checkbox(&mut on, "Record their audio");
            ui.end_row();
            self.settings.desktop = if on { Desktop::All } else { Desktop::Off };
        }
        #[cfg(not(target_os = "android"))]
        {
            let all = if cfg!(windows) {
                "Desktop audio (default output)"
            } else {
                "All desktop audio"
            };
            let desktop_label = match &self.settings.desktop {
                Desktop::Off => "None".to_string(),
                Desktop::All => all.to_string(),
                Desktop::Sink(id) => self
                    .devices
                    .sinks
                    .iter()
                    .find(|d| &d.id == id)
                    .map_or_else(|| format!("{id} (missing)"), |d| d.label.clone()),
            };
            ui.label("Desktop audio");
            egui::ComboBox::from_id_salt("desktop")
                .width(width)
                .selected_text(desktop_label)
                .show_ui(ui, |ui| {
                    let desktop = &mut self.settings.desktop;
                    ui.selectable_value(desktop, Desktop::Off, "None");
                    ui.selectable_value(desktop, Desktop::All, all);
                    for d in &self.devices.sinks {
                        ui.selectable_value(
                            desktop,
                            Desktop::Sink(d.id.clone()),
                            d.label.as_str(),
                        );
                    }
                });
            ui.end_row();
        }
>>>>>>> dbbd3e0 (More Features & Android support!)

        if self.settings != before {
            self.store();
        }
    }
}

<<<<<<< HEAD
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Hotkeys change state without any window input, so poll.
        ctx.request_repaint_after(Duration::from_millis(200));
        let status = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        let recording = status.recording_since;
        let active = recording.is_some() || status.replay_on;

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_enabled_ui(!active, |ui| {
                egui::Grid::new("devices")
                    .num_columns(2)
                    .show(ui, |ui| self.device_pickers(ui));
                if ui.button("Refresh devices").clicked() {
                    self.refresh_devices();
                }
            });
            if active {
                ui.small("Stop recording and the replay buffer to change devices.");
            }
            if !self.device_problem.is_empty() {
                ui.colored_label(egui::Color32::RED, &self.device_problem);
            }
            ui.separator();

            match recording {
                Some(since) => {
                    let s = since.elapsed().as_secs();
                    let time = format!("● REC {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
                    ui.colored_label(egui::Color32::RED, egui::RichText::new(time).size(22.0));
                }
                None => {
                    ui.label(egui::RichText::new("Not recording").size(22.0));
                }
            }
            ui.label(if status.replay_on {
                format!(
                    "Replay buffer: {:.0} / {REPLAY_SECONDS} s",
                    status.replay_seconds
                )
            } else {
                "Replay buffer: off".to_string()
            });

            ui.horizontal_wrapped(|ui| {
                for action in Action::ALL {
                    let enabled = match action {
                        Action::Record => recording.is_none(),
                        Action::Stop => recording.is_some(),
                        Action::Clip => status.replay_on,
                        Action::Replay => true,
                    };
                    if ui
                        .add_enabled(enabled, egui::Button::new(action.label()))
                        .clicked()
                    {
                        let _ = self.tx.send(Message::Do(action));
                    }
                }
            });
            if !status.message.is_empty() {
                ui.label(&status.message);
            }
            if !status.warning.is_empty() {
                ui.colored_label(egui::Color32::YELLOW, &status.warning);
            }
            ui.separator();

=======
impl App {
    fn record_tab(&mut self, ui: &mut egui::Ui, status: &Status) {
        let recording = status.recording_since;
        let active = recording.is_some() || status.replay_on;

        ui.add_enabled_ui(!active, |ui| {
            egui::Grid::new("devices")
                .num_columns(2)
                .show(ui, |ui| self.device_pickers(ui));
            if ui.button("Refresh devices").clicked() {
                self.refresh_devices();
            }
        });
        if active {
            ui.small("Stop recording and the replay buffer to change devices.");
        }
        if !self.device_problem.is_empty() {
            ui.colored_label(egui::Color32::RED, &self.device_problem);
        }
        ui.separator();

        match recording {
            Some(since) => {
                let s = since.elapsed().as_secs();
                let time =
                    format!("● REC {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
                ui.colored_label(
                    egui::Color32::RED,
                    egui::RichText::new(time).size(22.0),
                );
            }
            None => {
                ui.label(egui::RichText::new("Not recording").size(22.0));
            }
        }
        ui.label(if status.replay_on {
            format!(
                "Replay buffer: {:.0} / {REPLAY_SECONDS} s",
                status.replay_seconds
            )
        } else {
            "Replay buffer: off".to_string()
        });

        ui.horizontal_wrapped(|ui| {
            for action in Action::ALL {
                let enabled = match action {
                    Action::Record => recording.is_none(),
                    Action::Stop => recording.is_some(),
                    Action::Clip => status.replay_on,
                    Action::Replay => true,
                };
                if ui
                    .add_enabled(enabled, egui::Button::new(action.label()))
                    .clicked()
                {
                    let _ = self.tx.send(Message::Do(action));
                }
            }
        });
        if !status.message.is_empty() {
            ui.label(&status.message);
        }
        if !status.warning.is_empty() {
            ui.colored_label(egui::Color32::YELLOW, &status.warning);
        }
        ui.separator();

        #[cfg(not(target_os = "android"))]
        {
>>>>>>> dbbd3e0 (More Features & Android support!)
            ui.collapsing("Hotkeys", |ui| {
                egui::Grid::new("hotkeys").num_columns(2).show(ui, |ui| {
                    for action in Action::ALL {
                        ui.label(action.label());
<<<<<<< HEAD
                        ui.text_edit_singleline(&mut self.settings.hotkeys[action as usize]);
=======
                        ui.text_edit_singleline(
                            &mut self.settings.hotkeys[action as usize],
                        );
>>>>>>> dbbd3e0 (More Features & Android support!)
                        ui.end_row();
                    }
                });
                ui.small("Examples: alt+g, ctrl+shift+r, F9");
                if ui.button("Apply hotkeys").clicked() {
                    self.hotkeys.apply(&self.settings.hotkeys);
                    self.store();
                }
            });
            if !self.hotkeys.problem.is_empty() {
                ui.colored_label(egui::Color32::RED, &self.hotkeys.problem);
            }
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                ui.small(
<<<<<<< HEAD
                    "Wayland: bind `audiorec record`, `audiorec stop`, `audiorec clip` and \
                     `audiorec replay` in your desktop's keyboard settings.",
                );
            }
            ui.small(format!(
                "Files are saved to {}",
                platform::downloads_dir().display()
            ));
=======
                    "Wayland: bind `freeclip record`, `freeclip stop`, \
                     `freeclip clip` and `freeclip replay` in your desktop's \
                     keyboard settings.",
                );
            }
        }
        #[cfg(target_os = "android")]
        ui.small(
            "Keep this app open while recording: Android silences the \
             microphone of apps that are in the background. Recording other \
             apps' audio needs Android 10+, asks for screen capture each \
             time, and skips apps that block capture.",
        );

        ui.small(format!("Files are saved to {}", self.files_dir));
    }

    fn history_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("History").size(22.0));
        let entries: Vec<(usize, Entry)> = self
            .history
            .lock()
            .map(|h| h.newest_first().map(|(i, e)| (i, e.clone())).collect())
            .unwrap_or_default();
        if entries.is_empty() {
            ui.label("Nothing yet. Recordings, clips and exported edits are listed here.");
        }
        let mut edit: Option<PathBuf> = None;
        let mut forget: Option<usize> = None;
        for (index, entry) in &entries {
            let missing = self.missing.contains(&entry.path);
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(entry.file_name());
                ui.small(format!(
                    "{} - {} - {}{}",
                    entry.kind.label(),
                    format_duration(entry.seconds()),
                    ago(entry.unix),
                    if missing { " - file is missing" } else { "" }
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!missing, egui::Button::new("Edit"))
                        .on_hover_text("Open it in the editor")
                        .clicked()
                    {
                        edit = Some(entry.path.clone());
                    }
                    if ui
                        .button("Remove from list")
                        .on_hover_text("The audio file is not deleted")
                        .clicked()
                    {
                        forget = Some(*index);
                    }
                });
            });
        }
        if let Some(path) = edit {
            self.editor.load(path, editor_ui::Intent::Open);
            self.tab = Tab::Editor;
        }
        if let Some(index) = forget {
            if let Ok(mut h) = self.history.lock() {
                let _ = h.remove(index);
            }
        }
    }

    /// Which logged files no longer exist. Checked when the tab is opened,
    /// because asking the file system for every row on every frame is slow.
    fn refresh_missing(&mut self) {
        self.missing = self
            .history
            .lock()
            .map(|h| {
                h.newest_first()
                    .filter(|(_, e)| !e.path.exists())
                    .map(|(_, e)| e.path.clone())
                    .collect()
            })
            .unwrap_or_default();
    }

    /// Space to leave above everything: Android draws the app under the
    /// status bar.
    fn top_inset(&self, ctx: &egui::Context) -> f32 {
        #[cfg(target_os = "android")]
        {
            let px = self.status_bar_px.unwrap_or(0) as f32;
            // If the height could not be read, assume a typical 28 dp bar.
            let points = if px > 0.0 { px / ctx.pixels_per_point() } else { 28.0 };
            return points + 4.0;
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = ctx;
            0.0
        }
    }
}

/// "5 min ago", from a Unix time.
fn ago(unix: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let s = now.saturating_sub(unix);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86_400),
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Hotkeys change state without any window input, so poll.
        ctx.request_repaint_after(Duration::from_millis(200));
        self.editor.background(ctx, self.tab == Tab::Editor);
        let status = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        let inset = self.top_inset(ctx);

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(inset);
            let before = self.tab;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Record, "Record");
                ui.selectable_value(&mut self.tab, Tab::History, "History");
                ui.selectable_value(&mut self.tab, Tab::Editor, "Editor");
            });
            if self.tab == Tab::History && before != Tab::History {
                self.refresh_missing();
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("page")
                .auto_shrink([false, false])
                .show(ui, |ui| match self.tab {
                    Tab::Record => self.record_tab(ui, &status),
                    Tab::History => self.history_tab(ui),
                    Tab::Editor => self.editor.ui(ui),
                });
>>>>>>> dbbd3e0 (More Features & Android support!)
        });
    }
}

<<<<<<< HEAD
pub fn run(engine: &Engine) -> Result<(), eframe::Error> {
    let tx = engine.tx.clone();
    let status = engine.status.clone();
    let shared = engine.settings.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([480.0, 460.0]),
        ..Default::default()
    };
=======
#[cfg(not(target_os = "android"))]
pub fn desktop_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([560.0, 600.0]),
        ..Default::default()
    }
}

pub fn run(engine: &Engine, options: eframe::NativeOptions) -> Result<(), eframe::Error> {
    let tx = engine.tx.clone();
    let status = engine.status.clone();
    let shared = engine.settings.clone();
    let history = engine.history.clone();
>>>>>>> dbbd3e0 (More Features & Android support!)
    eframe::run_native(
        "Audio Recorder",
        options,
        Box::new(move |_cc| {
            let settings = shared.lock().map(|s| s.clone()).unwrap_or_default();
<<<<<<< HEAD
            let mut hotkeys = Hotkeys::new(tx.clone());
            hotkeys.apply(&settings.hotkeys);
            let mut app = App {
=======
            #[cfg(not(target_os = "android"))]
            let hotkeys = {
                let mut hotkeys = hotkeys::Hotkeys::new(tx.clone());
                hotkeys.apply(&settings.hotkeys);
                hotkeys
            };
            let mut app = App {
                tab: Tab::Record,
                editor: editor_ui::EditorUi::new(history.clone()),
                history,
                missing: HashSet::new(),
                #[cfg(target_os = "android")]
                status_bar_px: crate::backend::android::status_bar_height_px(),
>>>>>>> dbbd3e0 (More Features & Android support!)
                tx,
                status,
                shared,
                settings,
                devices: Devices::default(),
                device_problem: String::new(),
<<<<<<< HEAD
=======
                files_dir: platform::downloads_dir().display().to_string(),
                #[cfg(not(target_os = "android"))]
>>>>>>> dbbd3e0 (More Features & Android support!)
                hotkeys,
            };
            app.refresh_devices();
            Ok(Box::new(app))
        }),
    )
<<<<<<< HEAD
}
=======
}
>>>>>>> dbbd3e0 (More Features & Android support!)
