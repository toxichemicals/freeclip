//! The timeline editor: a toolbar, a zoomable timeline with one lane per
//! track, and a panel for adding clips from the history or from a file. All
//! the editing itself lives in `backend::editor`; this file only draws it and
//! turns clicks and drags into calls.

use crate::backend::decode::{self, Audio, PEAK_FRAMES};
use crate::backend::editor::{Editor, Project, SegId};
use crate::backend::history::{format_duration, Entry, History, Kind};
use crate::backend::mixer::RATE;
use crate::backend::opus::{self, Encoder};
use crate::backend::platform;
use crate::backend::play::Player;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const RULER_H: f32 = 26.0;
const LANE_H: f32 = 64.0;
const TRACK_COLORS: [Color32; 4] = [
    Color32::from_rgb(58, 104, 178),
    Color32::from_rgb(178, 108, 58),
    Color32::from_rgb(70, 140, 92),
    Color32::from_rgb(140, 74, 140),
];

/// What to do with a clip once it has been read from disk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Intent {
    /// Start a new project from it.
    Open,
    /// Insert at the playhead, pushing later audio right.
    Insert,
    /// Lay it over the project at the playhead.
    Overlay,
}

enum Drag {
    Move {
        id: SegId,
        /// Frames between the clip's start and where it was grabbed.
        grab: i64,
        start: usize,
        track: usize,
    },
    Range {
        anchor: usize,
    },
}

struct Loading {
    rx: Receiver<Result<Audio, String>>,
    name: String,
    intent: Intent,
    path: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cmd {
    PlayStop,
    Split,
    Cut,
    Copy,
    Paste,
    PasteOver,
    Delete,
    Undo,
    Redo,
    New,
    Export,
    ZoomIn,
    ZoomOut,
    Fit,
}

pub struct EditorUi {
    editor: Editor,
    history: Arc<Mutex<History>>,
    player: Option<Player>,
    /// `editor.version` when playback started; a change stops it.
    player_version: u64,
    /// Pixels per second.
    zoom: f32,
    message: String,
    is_error: bool,
    drag: Option<Drag>,
    loading: Option<Loading>,
    cache: HashMap<PathBuf, Arc<Audio>>,
    path_text: String,
    export: Option<Receiver<Result<String, String>>>,
    scroll_to: Option<f32>,
}

fn clock(frames: usize) -> String {
    let tenths = frames as u64 * 10 / RATE as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

fn hit(project: &Project, lane: usize, frame: usize) -> Option<SegId> {
    let track = project.tracks.get(lane)?;
    let index = track
        .segments
        .iter()
        .position(|s| s.start <= frame && frame < s.end())?;
    Some(SegId { track: lane, index })
}

impl EditorUi {
    pub fn new(history: Arc<Mutex<History>>) -> EditorUi {
        EditorUi {
            editor: Editor::default(),
            history,
            player: None,
            player_version: 0,
            zoom: if cfg!(target_os = "android") { 40.0 } else { 100.0 },
            message: String::new(),
            is_error: false,
            drag: None,
            loading: None,
            cache: HashMap::new(),
            path_text: String::new(),
            export: None,
            scroll_to: None,
        }
    }

    fn say(&mut self, result: Result<String, String>) {
        match result {
            Ok(m) => {
                self.message = m;
                self.is_error = false;
            }
            Err(m) => {
                self.message = m;
                self.is_error = true;
            }
        }
    }

    /// Read a file in the background, then open, insert or overlay it.
    pub fn load(&mut self, path: PathBuf, intent: Intent) {
        if self.loading.is_some() {
            self.say(Err("Still loading the previous clip".into()));
            return;
        }
        if let Some(audio) = self.cache.get(&path).cloned() {
            self.apply(audio, intent);
            return;
        }
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let (tx, rx) = mpsc::channel();
        let worker_path = path.clone();
        thread::spawn(move || {
            let _ = tx.send(decode::decode_file(&worker_path));
        });
        self.loading = Some(Loading {
            rx,
            name,
            intent,
            path,
        });
    }

    fn apply(&mut self, audio: Arc<Audio>, intent: Intent) {
        self.stop();
        let result = match intent {
            Intent::Open => {
                let name = audio.name.clone();
                self.editor.open_audio(audio);
                self.fit_soon();
                Ok(format!("Opened {name}"))
            }
            Intent::Insert => self.editor.add_audio(audio, false),
            Intent::Overlay => self.editor.add_audio(audio, true),
        };
        self.say(result);
    }

    fn fit_soon(&mut self) {
        // Applied in `ui`, which knows the width.
        self.zoom = 0.0;
        self.scroll_to = Some(0.0);
    }

    fn poll_loading(&mut self) {
        let Some(loading) = &self.loading else { return };
        match loading.rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.loading = None;
                self.say(Err("Loading failed".into()));
            }
            Ok(result) => {
                let Loading { path, intent, .. } = self.loading.take().unwrap();
                match result {
                    Ok(audio) => {
                        let audio = Arc::new(audio);
                        if self.cache.len() >= 6 {
                            self.cache.clear();
                        }
                        self.cache.insert(path, audio.clone());
                        self.apply(audio, intent);
                    }
                    Err(e) => self.say(Err(e)),
                }
            }
        }
    }

    fn poll_export(&mut self) {
        let Some(rx) = &self.export else { return };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.export = None;
                self.say(Err("Export failed".into()));
            }
            Ok(result) => {
                self.export = None;
                self.say(result);
            }
        }
    }

    // ---------------------------------------------------------- playback

    fn stop(&mut self) {
        self.player = None;
    }

    fn play_from(&mut self, from: usize) {
        self.stop();
        match Player::start(self.editor.project.clone(), from) {
            Ok(p) => {
                self.player = Some(p);
                self.player_version = self.editor.version;
            }
            Err(e) => self.say(Err(e)),
        }
    }

    /// Keep the playhead and the player in step with each other.
    fn sync_player(&mut self) {
        if self.player.is_some() && self.player_version != self.editor.version {
            self.stop(); // the project changed under it
        }
        if let Some(p) = &self.player {
            self.editor.playhead = p.position();
            if p.finished() {
                self.player = None;
            }
        }
    }

    fn export(&mut self) {
        if self.editor.project.is_empty() {
            self.say(Err("There is nothing to export".into()));
            return;
        }
        if self.export.is_some() {
            return;
        }
        let project = self.editor.project.clone();
        let history = self.history.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let result: Result<String, String> = (|| {
                let dir = platform::output_dir()?;
                let path = opus::reserve(&dir, &format!("edit_{}", platform::timestamp()))?;
                let mut encoder = Encoder::start(path.clone())?;
                let end = project.duration();
                let block = RATE as usize; // one second at a time
                let mut at = 0;
                while at < end {
                    let to = (at + block).min(end);
                    if let Err(e) = encoder.write(&project.render(at, to)) {
                        let _ = std::fs::remove_file(&path);
                        return Err(e);
                    }
                    at = to;
                }
                let frames = encoder.frames();
                let path = encoder.finish()?;
                if let Ok(mut h) = history.lock() {
                    let _ = h.add(Kind::Edit, path.clone(), frames);
                }
                Ok(format!("Exported to {}", path.display()))
            })();
            let _ = tx.send(result);
        });
        self.export = Some(rx);
        self.say(Ok("Exporting...".into()));
    }

    // ---------------------------------------------------------- commands

    fn run(&mut self, cmd: Cmd, view_width: f32) {
        let playhead = self.editor.playhead;
        match cmd {
            Cmd::PlayStop => {
                if self.player.is_some() {
                    self.stop();
                } else {
                    // Start over when the playhead is at the very end.
                    let from = if playhead >= self.editor.project.duration() { 0 } else { playhead };
                    self.play_from(from);
                }
            }
            Cmd::Split => {
                let r = self.editor.split();
                self.say(r);
            }
            Cmd::Cut => {
                let r = self.editor.cut();
                self.say(r);
            }
            Cmd::Copy => {
                let r = self.editor.copy();
                self.say(r);
            }
            Cmd::Paste => {
                let r = self.editor.paste();
                self.say(r);
            }
            Cmd::PasteOver => {
                let r = self.editor.paste_overlay();
                self.say(r);
            }
            Cmd::Delete => {
                let r = self.editor.delete();
                self.say(r);
            }
            Cmd::Undo => {
                let r = self.editor.undo();
                self.say(r);
            }
            Cmd::Redo => {
                let r = self.editor.redo();
                self.say(r);
            }
            Cmd::New => {
                self.editor.new_project();
                self.say(Ok("New project (Undo brings the old one back)".into()));
            }
            Cmd::Export => self.export(),
            Cmd::ZoomIn => self.zoom = (self.zoom * 1.5).min(2000.0),
            Cmd::ZoomOut => self.zoom = (self.zoom / 1.5).max(2.0),
            Cmd::Fit => {
                let secs = (self.editor.project.duration() as f32 / RATE as f32).max(1.0);
                self.zoom = ((view_width - 24.0) / secs).clamp(0.5, 2000.0);
                self.scroll_to = Some(0.0);
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) -> Option<Cmd> {
        let mut cmd = None;
        let has_target = self.editor.target().is_some();
        let playing = self.player.is_some();
        let has_clip = self.editor.clipboard.as_ref().is_some_and(|c| !c.is_empty());
        let has_audio = !self.editor.project.is_empty();
        let (can_undo, can_redo) = (self.editor.can_undo(), self.editor.can_redo());
        let can_export = self.export.is_none() && has_audio;
        let mut button = |ui: &mut egui::Ui, on: bool, label: &str, tip: &str, c: Cmd| {
            if ui
                .add_enabled(on, egui::Button::new(label))
                .on_hover_text(tip)
                .clicked()
            {
                cmd = Some(c);
            }
        };
        ui.horizontal_wrapped(|ui| {
            button(
                ui,
                has_audio,
                if playing { "Stop" } else { "Play" },
                "Play from the playhead (Space)",
                Cmd::PlayStop,
            );
            button(ui, has_audio, "Split", "Cut the clip in two at the playhead (S)", Cmd::Split);
            button(ui, has_target, "Cut", "Remove the selection and keep it for pasting", Cmd::Cut);
            button(ui, has_target, "Copy", "Copy the selection", Cmd::Copy);
            button(ui, has_clip, "Paste", "Insert the copy at the playhead, pushing later audio right", Cmd::Paste);
            button(ui, has_clip, "Overlay", "Lay the copy over the audio at the playhead", Cmd::PasteOver);
            button(ui, has_target, "Delete", "Remove the selection (Delete key)", Cmd::Delete);
            button(ui, can_undo, "Undo", "Ctrl+Z", Cmd::Undo);
            button(ui, can_redo, "Redo", "Ctrl+Y", Cmd::Redo);
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.editor.ripple, "Close gaps")
                .on_hover_text("Delete and Cut pull later audio left to fill the hole");
            button(ui, true, "-", "Zoom out", Cmd::ZoomOut);
            button(ui, true, "+", "Zoom in", Cmd::ZoomIn);
            button(ui, true, "Fit", "Show the whole project", Cmd::Fit);
            button(ui, true, "New", "Start an empty project", Cmd::New);
            button(ui, can_export, "Export", "Mix everything down to a new Opus file", Cmd::Export);
        });
        cmd
    }

    fn volume_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| match self.editor.target_gain() {
            Some(gain) => {
                let what = if self.editor.range.is_some() { "range" } else { "clip" };
                ui.label(format!("Volume of {what}"));
                let mut percent = gain * 100.0;
                let slider = ui.add(
                    egui::Slider::new(&mut percent, 0.0..=200.0)
                        .suffix("%")
                        .step_by(1.0),
                );
                if slider.changed() {
                    let r = self.editor.set_volume(percent / 100.0);
                    self.say(r);
                }
                if !slider.is_pointer_button_down_on() {
                    self.editor.end_gesture();
                }
                if ui.button("Mute").clicked() {
                    let r = self.editor.set_volume(0.0);
                    self.editor.end_gesture();
                    self.say(r);
                }
                if ui.button("100%").clicked() {
                    let r = self.editor.set_volume(1.0);
                    self.editor.end_gesture();
                    self.say(r);
                }
            }
            None => {
                ui.small("Tap a clip, or drag along the ruler to select a range, to change its volume.");
            }
        });
    }

    fn add_panel(&mut self, ui: &mut egui::Ui) {
        let entries: Vec<Entry> = self
            .history
            .lock()
            .map(|h| h.newest_first().take(15).map(|(_, e)| e.clone()).collect())
            .unwrap_or_default();
        let mut request: Option<(PathBuf, Intent)> = None;
        ui.collapsing("Add a clip at the playhead", |ui| {
            if entries.is_empty() {
                ui.small("Recordings and clips you make will be listed here.");
            }
            for entry in &entries {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} ({}, {})",
                        entry.file_name(),
                        entry.kind.label().to_lowercase(),
                        format_duration(entry.seconds())
                    ));
                    if ui.button("Insert").on_hover_text("Push later audio right to make room").clicked() {
                        request = Some((entry.path.clone(), Intent::Insert));
                    }
                    if ui.button("Overlay").on_hover_text("Play it over what is already there").clicked() {
                        request = Some((entry.path.clone(), Intent::Overlay));
                    }
                });
            }
            ui.separator();
            ui.label("Or any Opus file:");
            ui.add(
                egui::TextEdit::singleline(&mut self.path_text)
                    .hint_text("path to an .opus file")
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| {
                let path = PathBuf::from(self.path_text.trim());
                let ready = !self.path_text.trim().is_empty();
                if ui.add_enabled(ready, egui::Button::new("Insert file")).clicked() {
                    request = Some((path.clone(), Intent::Insert));
                }
                if ui.add_enabled(ready, egui::Button::new("Overlay file")).clicked() {
                    request = Some((path, Intent::Overlay));
                }
            });
        });
        if let Some((path, intent)) = request {
            self.load(path, intent);
        }
    }

    fn shortcuts(&self, ui: &egui::Ui) -> Option<Cmd> {
        if ui.ctx().wants_keyboard_input() {
            return None;
        }
        ui.input(|i| {
            if i.modifiers.command && i.key_pressed(egui::Key::Z) {
                Some(if i.modifiers.shift { Cmd::Redo } else { Cmd::Undo })
            } else if i.modifiers.command && i.key_pressed(egui::Key::Y) {
                Some(Cmd::Redo)
            } else if i.key_pressed(egui::Key::Space) {
                Some(Cmd::PlayStop)
            } else if i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace) {
                Some(Cmd::Delete)
            } else if !i.modifiers.command && i.key_pressed(egui::Key::S) {
                Some(Cmd::Split)
            } else {
                None
            }
        })
    }

    // ---------------------------------------------------------- the screen

    /// Called every frame while the Editor tab is showing, and also (with
    /// `visible` false) while another tab is, so loading and playback go on.
    pub fn background(&mut self, ctx: &egui::Context, visible: bool) {
        self.poll_loading();
        self.poll_export();
        if !visible {
            self.stop(); // no sound from a tab you cannot see
        }
        self.sync_player();
        if self.player.is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        if self.zoom <= 0.0 {
            self.run(Cmd::Fit, width);
        }
        let cmd = self.toolbar(ui).or_else(|| self.shortcuts(ui));
        if let Some(cmd) = cmd {
            self.run(cmd, width);
        }
        self.volume_row(ui);

        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "{} / {}",
                clock(self.editor.playhead),
                clock(self.editor.project.duration())
            ));
            if let Some((a, b)) = self.editor.range {
                ui.monospace(format!("range {} - {}", clock(a), clock(b)));
            }
            if let Some(l) = &self.loading {
                ui.spinner();
                ui.label(format!("Loading {}...", l.name));
            }
            if !self.message.is_empty() {
                let color = if self.is_error {
                    Color32::from_rgb(240, 120, 90)
                } else {
                    ui.visuals().text_color()
                };
                ui.colored_label(color, &self.message);
            }
        });

        self.timeline(ui);
        ui.small(
            "Drag the ruler to select a range. Tap a clip to select it and place the \
             playhead; drag it to move it (onto another clip to overlay it).",
        );
        ui.add_space(4.0);
        self.add_panel(ui);
    }

    fn timeline(&mut self, ui: &mut egui::Ui) {
        let pps = self.zoom.max(0.5);
        let secs = self.editor.project.duration() as f32 / RATE as f32;
        let view_w = ui.available_width();
        let width = ((secs + 4.0) * pps).max(view_w);
        let lanes = self.editor.project.tracks.len().max(1) + 1; // one spare to drop on
        let height = RULER_H + lanes as f32 * LANE_H;

        let to_x = move |frame: usize| frame as f32 / RATE as f32 * pps;
        let to_frame = move |x: f32| (x.max(0.0) / pps * RATE as f32) as usize;

        let mut area = egui::ScrollArea::horizontal()
            .id_salt("timeline")
            .auto_shrink([false, true])
            .drag_to_scroll(false);
        if let Some(x) = self.scroll_to.take() {
            area = area.horizontal_scroll_offset(x);
        }
        let output = area.show(ui, |ui| {
            let (resp, painter) =
                ui.allocate_painter(egui::vec2(width, height), Sense::click_and_drag());
            let rect = resp.rect;
            let vis = ui.clip_rect();
            let left = rect.left();
            let lane_top = |lane: usize| rect.top() + RULER_H + lane as f32 * LANE_H;

            // ---- interaction
            if resp.drag_started() {
                if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                    let frame = to_frame(p.x - left);
                    let y = p.y - rect.top();
                    let found = (y >= RULER_H)
                        .then(|| hit(&self.editor.project, ((y - RULER_H) / LANE_H) as usize, frame))
                        .flatten();
                    self.drag = Some(match found {
                        Some(id) => {
                            self.editor.select_segment(Some(id));
                            let start = self.editor.project.segment(id).map_or(0, |s| s.start);
                            Drag::Move {
                                id,
                                grab: frame as i64 - start as i64,
                                start,
                                track: id.track,
                            }
                        }
                        None => Drag::Range { anchor: frame },
                    });
                }
            }
            if resp.dragged() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let frame = to_frame(p.x - left);
                    let lane = (((p.y - rect.top() - RULER_H) / LANE_H).floor().max(0.0) as usize)
                        .min(lanes - 1);
                    match &mut self.drag {
                        Some(Drag::Range { anchor }) => {
                            let anchor = *anchor;
                            self.editor.select_range(anchor, frame);
                        }
                        Some(Drag::Move { grab, start, track, .. }) => {
                            *start = (frame as i64 - *grab).max(0) as usize;
                            *track = lane;
                        }
                        None => {}
                    }
                }
            }
            if resp.drag_stopped() {
                if let Some(Drag::Move { id, start, track, .. }) = self.drag.take() {
                    self.editor.move_segment(id, start, track);
                }
                self.drag = None;
            } else if resp.clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let frame = to_frame(p.x - left);
                    let y = p.y - rect.top();
                    if y < RULER_H {
                        // Moving the playhead while playing continues from there.
                        self.editor.playhead = frame;
                    } else {
                        let found = hit(&self.editor.project, ((y - RULER_H) / LANE_H) as usize, frame);
                        if found.is_some() {
                            self.editor.select_segment(found);
                        } else {
                            self.editor.select_segment(None);
                            self.editor.range = None;
                        }
                        self.editor.playhead = frame;
                    }
                    if self.player.is_some() {
                        self.play_from(frame);
                    }
                }
            }

            // ---- drawing
            let dark = ui.visuals().dark_mode;
            let lane_fill = |lane: usize| match (dark, lane % 2) {
                (true, 0) => Color32::from_gray(30),
                (true, _) => Color32::from_gray(36),
                (false, 0) => Color32::from_gray(238),
                (false, _) => Color32::from_gray(230),
            };
            let text_color = ui.visuals().text_color();
            painter.rect_filled(
                Rect::from_min_size(rect.min, egui::vec2(width, RULER_H)),
                0.0,
                if dark { Color32::from_gray(45) } else { Color32::from_gray(220) },
            );
            for lane in 0..lanes {
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(left, lane_top(lane)),
                        egui::vec2(width, LANE_H),
                    ),
                    0.0,
                    lane_fill(lane),
                );
            }

            // Ruler ticks: the smallest step that leaves 70 px between labels.
            let step = [0.1f32, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0]
                .into_iter()
                .find(|s| s * pps >= 70.0)
                .unwrap_or(3600.0);
            let first = ((vis.left() - left).max(0.0) / pps / step).floor() as i64;
            let last = (((vis.right() - left) / pps) / step).ceil() as i64;
            for n in first..=last {
                let t = n as f32 * step;
                let x = left + t * pps;
                painter.line_segment(
                    [Pos2::new(x, rect.top() + RULER_H - 8.0), Pos2::new(x, rect.top() + RULER_H)],
                    Stroke::new(1.0_f32, text_color),
                );
                let label = if step < 1.0 {
                    format!("{t:.1}s")
                } else {
                    let s = t as u64;
                    format!("{}:{:02}", s / 60, s % 60)
                };
                painter.text(
                    Pos2::new(x + 3.0, rect.top() + 3.0),
                    Align2::LEFT_TOP,
                    label,
                    FontId::proportional(11.0),
                    text_color,
                );
            }

            // Clips.
            let text_painter = painter.clone();
            for (ti, track) in self.editor.project.tracks.iter().enumerate() {
                let base = TRACK_COLORS[ti % TRACK_COLORS.len()];
                for (si, seg) in track.segments.iter().enumerate() {
                    let (x1, x2) = (left + to_x(seg.start), left + to_x(seg.end()));
                    if x2 < vis.left() || x1 > vis.right() {
                        continue;
                    }
                    let r = Rect::from_min_max(
                        Pos2::new(x1, lane_top(ti) + 2.0),
                        Pos2::new(x2.max(x1 + 1.0), lane_top(ti) + LANE_H - 2.0),
                    );
                    let selected = self.editor.selected == Some(SegId { track: ti, index: si });
                    painter.rect_filled(r, 3.0, if selected { base.gamma_multiply(1.5) } else { base });
                    // Waveform: one thin line per two pixels, from the peaks.
                    let mid = r.center().y;
                    let half = LANE_H / 2.0 - 8.0;
                    let from_x = x1.max(vis.left()).floor();
                    let to_x_end = x2.min(vis.right()).ceil();
                    let mut x = from_x;
                    while x < to_x_end {
                        let f0 = seg.src + ((x - x1) / pps * RATE as f32) as usize;
                        let f1 = seg.src + ((x + 2.0 - x1) / pps * RATE as f32) as usize;
                        let (b0, b1) = (f0 / PEAK_FRAMES, (f1 / PEAK_FRAMES).max(f0 / PEAK_FRAMES));
                        let peak = (b0..=b1)
                            .filter_map(|b| seg.audio.peaks.get(b))
                            .fold(0.0f32, |m, &p| m.max(p));
                        let h = (peak * seg.gain).min(1.0) * half;
                        painter.line_segment(
                            [Pos2::new(x, mid - h), Pos2::new(x, mid + h)],
                            Stroke::new(1.5_f32, Color32::from_white_alpha(190)),
                        );
                        x += 2.0;
                    }
                    if selected {
                        painter.rect_stroke(r, 3.0, Stroke::new(2.0_f32, Color32::WHITE));
                    }
                    let mut label = seg.audio.name.clone();
                    if (seg.gain - 1.0).abs() > 0.005 {
                        label += &format!("  {:.0}%", seg.gain * 100.0);
                    }
                    text_painter
                        .with_clip_rect(r.intersect(vis))
                        .text(
                            r.min + egui::vec2(4.0, 2.0),
                            Align2::LEFT_TOP,
                            label,
                            FontId::proportional(11.0),
                            Color32::WHITE,
                        );
                }
            }

            // The clip being dragged, where it would land.
            if let Some(Drag::Move { id, start, track, .. }) = &self.drag {
                if let Some(seg) = self.editor.project.segment(*id) {
                    let r = Rect::from_min_max(
                        Pos2::new(left + to_x(*start), lane_top(*track) + 2.0),
                        Pos2::new(left + to_x(*start + seg.len), lane_top(*track) + LANE_H - 2.0),
                    );
                    painter.rect_filled(r, 3.0, Color32::from_white_alpha(60));
                    painter.rect_stroke(r, 3.0, Stroke::new(2.0_f32, Color32::WHITE));
                }
            }

            // Selected range.
            if let Some((a, b)) = self.editor.range {
                let r = Rect::from_min_max(
                    Pos2::new(left + to_x(a), rect.top()),
                    Pos2::new(left + to_x(b), rect.bottom()),
                );
                painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(90, 160, 255, 55));
                for x in [r.left(), r.right()] {
                    painter.line_segment(
                        [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                        Stroke::new(1.5_f32, Color32::from_rgb(90, 160, 255)),
                    );
                }
            }

            // Playhead.
            let px = left + to_x(self.editor.playhead);
            let red = Color32::from_rgb(235, 70, 70);
            painter.line_segment(
                [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
                Stroke::new(2.0_f32, red),
            );
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(px - 5.0, rect.top()), egui::vec2(10.0, 7.0)),
                2.0,
                red,
            );
            px - left
        });

        // While playing, scroll along with the playhead.
        if self.player.is_some() {
            let offset = output.state.offset.x;
            let shown = output.inner_rect.width();
            let x = output.inner;
            if x < offset || x > offset + shown - 30.0 {
                self.scroll_to = Some((x - 40.0).max(0.0));
            }
        }
    }
}
