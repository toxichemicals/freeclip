//! The window and the global hotkeys.

use crate::backend::audio::{self, Devices};
use crate::backend::config::{self, Desktop, Settings};
use crate::backend::engine::{Engine, Message, Status, REPLAY_SECONDS};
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
    tx: Sender<Message>,
    status: Arc<Mutex<Status>>,
    shared: Arc<Mutex<Settings>>,
    settings: Settings,
    devices: Devices,
    device_problem: String,
    startup_problem: Option<String>,
    hotkeys: Hotkeys,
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
            .width(320.0)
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

        if self.settings != before {
            self.store();
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Hotkeys change state without any window input, so poll.
        ctx.request_repaint_after(Duration::from_millis(200));
        let status = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        let recording = status.recording_since;
        let active = recording.is_some() || status.replay_on;

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(problem) = &self.startup_problem {
                ui.colored_label(egui::Color32::RED, problem);
            }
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

            ui.collapsing("Hotkeys", |ui| {
                egui::Grid::new("hotkeys").num_columns(2).show(ui, |ui| {
                    for action in Action::ALL {
                        ui.label(action.label());
                        ui.text_edit_singleline(&mut self.settings.hotkeys[action as usize]);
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
                    "Wayland: bind `audiorec record`, `audiorec stop`, `audiorec clip` and \
                     `audiorec replay` in your desktop's keyboard settings.",
                );
            }
            ui.small(format!(
                "Files are saved to {}",
                platform::downloads_dir().display()
            ));
        });
    }
}

pub fn run(engine: &Engine, startup_problem: Option<String>) -> Result<(), eframe::Error> {
    let tx = engine.tx.clone();
    let status = engine.status.clone();
    let shared = engine.settings.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([480.0, 460.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Audio Recorder",
        options,
        Box::new(move |_cc| {
            let settings = shared.lock().map(|s| s.clone()).unwrap_or_default();
            let mut hotkeys = Hotkeys::new(tx.clone());
            hotkeys.apply(&settings.hotkeys);
            let mut app = App {
                tx,
                status,
                shared,
                settings,
                devices: Devices::default(),
                device_problem: String::new(),
                startup_problem,
                hotkeys,
            };
            app.refresh_devices();
            Ok(Box::new(app))
        }),
    )
}
