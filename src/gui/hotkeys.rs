//! Global hotkeys. Desktop only: Android has no equivalent.

use crate::backend::engine::Message;
use crate::backend::Action;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

type Bindings = Arc<Mutex<Vec<(u32, Action)>>>;

pub struct Hotkeys {
    /// Must be created and used on the GUI thread (required on Windows).
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    bindings: Bindings,
    pub problem: String,
}

impl Hotkeys {
    pub fn new(tx: Sender<Message>) -> Hotkeys {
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

    pub fn apply(&mut self, keys: &[String; 4]) {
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
