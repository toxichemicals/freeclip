//! The editing model behind the timeline: tracks of clips, the operations on
//! them (split, cut, copy, paste, overlay, volume ...), undo, and the mix-down.
//! It has no GUI code so it can be tested on its own. Positions are in frames
//! (48 kHz). Within one track clips never overlap; to play two clips at once
//! they sit on different tracks, and the mix-down adds the tracks together.

use super::decode::Audio;
use super::mixer::{CHANNELS, RATE};
use std::sync::Arc;

/// A piece of some audio placed on the timeline.
#[derive(Clone)]
pub struct Segment {
    pub audio: Arc<Audio>,
    /// First frame used from `audio`.
    pub src: usize,
    pub len: usize,
    /// Where it begins on the timeline.
    pub start: usize,
    /// 1.0 = unchanged.
    pub gain: f32,
}

impl Segment {
    pub fn end(&self) -> usize {
        self.start + self.len
    }
}

#[derive(Clone, Default)]
pub struct Track {
    /// Sorted by `start`, never overlapping.
    pub segments: Vec<Segment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegId {
    pub track: usize,
    pub index: usize,
}

#[derive(Clone, Default)]
pub struct Project {
    pub tracks: Vec<Track>,
}

/// Copied clips, with positions relative to where the copy began.
#[derive(Clone)]
pub struct Clipboard {
    items: Vec<(usize, Segment)>,
    pub len: usize,
}

impl Project {
    pub fn from_audio(audio: Arc<Audio>) -> Project {
        let mut p = Project::default();
        p.overlay(&Clipboard::of_audio(audio), 0);
        p
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.iter().all(|t| t.segments.is_empty())
    }

    pub fn duration(&self) -> usize {
        self.tracks
            .iter()
            .filter_map(|t| t.segments.last())
            .map(Segment::end)
            .max()
            .unwrap_or(0)
    }

    pub fn segment(&self, id: SegId) -> Option<&Segment> {
        self.tracks.get(id.track)?.segments.get(id.index)
    }

    fn tidy(&mut self) {
        for t in &mut self.tracks {
            t.segments.sort_by_key(|s| s.start);
        }
        while self.tracks.len() > 1 && self.tracks.last().is_some_and(|t| t.segments.is_empty()) {
            self.tracks.pop();
        }
    }

    /// Cut every clip that spans `t` into two. True if anything was split.
    pub fn split_at(&mut self, t: usize) -> bool {
        let mut changed = false;
        for track in &mut self.tracks {
            if let Some(i) = track.segments.iter().position(|s| s.start < t && t < s.end()) {
                let right = split(&mut track.segments[i], t);
                track.segments.insert(i + 1, right);
                changed = true;
            }
        }
        changed
    }

    /// Split a single clip.
    pub fn split_segment(&mut self, id: SegId, t: usize) -> bool {
        let Some(seg) = self
            .tracks
            .get_mut(id.track)
            .and_then(|tr| tr.segments.get_mut(id.index))
        else {
            return false;
        };
        if !(seg.start < t && t < seg.end()) {
            return false;
        }
        let right = split(seg, t);
        self.tracks[id.track].segments.insert(id.index + 1, right);
        true
    }

    /// Remove everything between `a` and `b`. With `ripple`, later audio moves
    /// left to close the gap.
    pub fn remove_range(&mut self, a: usize, b: usize, ripple: bool) {
        if b <= a {
            return;
        }
        self.split_at(a);
        self.split_at(b);
        for t in &mut self.tracks {
            t.segments.retain(|s| !(s.start >= a && s.end() <= b));
            if ripple {
                for s in t.segments.iter_mut().filter(|s| s.start >= b) {
                    s.start -= b - a;
                }
            }
        }
        self.tidy();
    }

    pub fn remove_segment(&mut self, id: SegId, ripple: bool) {
        let Some(track) = self.tracks.get_mut(id.track) else { return };
        if id.index >= track.segments.len() {
            return;
        }
        let gone = track.segments.remove(id.index);
        if ripple {
            for s in track.segments.iter_mut().filter(|s| s.start >= gone.end()) {
                s.start -= gone.len;
            }
        }
        self.tidy();
    }

    /// The clips between `a` and `b`, cut to fit, as a clipboard.
    pub fn slice(&self, a: usize, b: usize) -> Clipboard {
        let mut items = Vec::new();
        for (ti, t) in self.tracks.iter().enumerate() {
            for s in &t.segments {
                let (from, to) = (s.start.max(a), s.end().min(b));
                if from < to {
                    let mut piece = s.clone();
                    piece.src = s.src + (from - s.start);
                    piece.len = to - from;
                    piece.start = from - a;
                    items.push((ti, piece));
                }
            }
        }
        Clipboard {
            items,
            len: b.saturating_sub(a),
        }
    }

    pub fn slice_segment(&self, id: SegId) -> Option<Clipboard> {
        let mut seg = self.segment(id)?.clone();
        let len = seg.len;
        seg.start = 0;
        Some(Clipboard {
            items: vec![(id.track, seg)],
            len,
        })
    }

    /// Insert at `at`, pushing everything after it to the right.
    pub fn insert(&mut self, clip: &Clipboard, at: usize) {
        self.split_at(at);
        for t in &mut self.tracks {
            for s in t.segments.iter_mut().filter(|s| s.start >= at) {
                s.start += clip.len;
            }
        }
        for (track, seg) in &clip.items {
            while self.tracks.len() <= *track {
                self.tracks.push(Track::default());
            }
            let mut seg = seg.clone();
            seg.start += at;
            self.tracks[*track].segments.push(seg);
        }
        self.tidy();
    }

    /// Lay the clips over what is already there, starting at `at`. Each goes on
    /// its own track if that is free, otherwise on any free track, otherwise on
    /// a new one.
    pub fn overlay(&mut self, clip: &Clipboard, at: usize) {
        for (track, seg) in &clip.items {
            let mut seg = seg.clone();
            seg.start += at;
            self.place(seg, *track);
        }
        self.tidy();
    }

    fn is_free(&self, track: usize, a: usize, b: usize) -> bool {
        self.tracks
            .get(track)
            .map_or(true, |t| t.segments.iter().all(|s| s.end() <= a || s.start >= b))
    }

    /// Put a clip on `preferred` if there is room, else the first track with
    /// room, else a new track. Returns where it went.
    fn place(&mut self, seg: Segment, preferred: usize) -> usize {
        let (a, b) = (seg.start, seg.end());
        let track = if preferred < self.tracks.len() && self.is_free(preferred, a, b) {
            preferred
        } else {
            (0..self.tracks.len())
                .find(|&t| self.is_free(t, a, b))
                .unwrap_or(self.tracks.len())
        };
        while self.tracks.len() <= track {
            self.tracks.push(Track::default());
        }
        let segments = &mut self.tracks[track].segments;
        let at = segments.partition_point(|s| s.start < seg.start);
        segments.insert(at, seg);
        track
    }

    /// Move a clip to a new start, preferably on `track`. Returns its new id.
    pub fn move_segment(&mut self, id: SegId, start: usize, track: usize) -> Option<SegId> {
        self.segment(id)?;
        let mut seg = self.tracks[id.track].segments.remove(id.index);
        seg.start = start;
        let placed = self.place(seg, track);
        let index = self.tracks[placed]
            .segments
            .iter()
            .position(|s| s.start == start)
            .unwrap_or(0);
        self.tidy();
        // `tidy` may drop an emptied last track, but `placed` is never empty.
        Some(SegId {
            track: placed,
            index,
        })
    }

    pub fn set_gain(&mut self, id: SegId, gain: f32) {
        if let Some(s) = self
            .tracks
            .get_mut(id.track)
            .and_then(|t| t.segments.get_mut(id.index))
        {
            s.gain = gain;
        }
    }

    /// Set the volume of everything between `a` and `b`.
    pub fn set_gain_range(&mut self, a: usize, b: usize, gain: f32) {
        if b <= a {
            return;
        }
        self.split_at(a);
        self.split_at(b);
        for s in self.tracks.iter_mut().flat_map(|t| t.segments.iter_mut()) {
            if s.start >= a && s.end() <= b {
                s.gain = gain;
            }
        }
    }

    /// Mix `out.len() / 2` frames starting at timeline frame `from`. Overwrites
    /// `out`. Overlapping tracks add up and the result is clamped.
    pub fn render_into(&self, from: usize, out: &mut [f32]) {
        out.fill(0.0);
        let to = from + out.len() / CHANNELS;
        for s in self.tracks.iter().flat_map(|t| &t.segments) {
            let (a, b) = (s.start.max(from), s.end().min(to));
            if a >= b {
                continue;
            }
            let src = &s.audio.samples[(s.src + a - s.start) * CHANNELS..(s.src + b - s.start) * CHANNELS];
            let dst = &mut out[(a - from) * CHANNELS..(b - from) * CHANNELS];
            for (d, v) in dst.iter_mut().zip(src) {
                *d += v * s.gain;
            }
        }
        for v in out.iter_mut() {
            *v = v.clamp(-1.0, 1.0);
        }
    }

    pub fn render(&self, from: usize, to: usize) -> Vec<f32> {
        let mut out = vec![0.0; to.saturating_sub(from) * CHANNELS];
        self.render_into(from, &mut out);
        out
    }
}

impl Clipboard {
    pub fn of_audio(audio: Arc<Audio>) -> Clipboard {
        let len = audio.frames();
        Clipboard {
            items: vec![(
                0,
                Segment {
                    audio,
                    src: 0,
                    len,
                    start: 0,
                    gain: 1.0,
                },
            )],
            len,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0 || self.items.is_empty()
    }
}

/// Shorten `left` to end at `t` and return the part after it.
fn split(left: &mut Segment, t: usize) -> Segment {
    let cut = t - left.start;
    let mut right = left.clone();
    right.src += cut;
    right.len -= cut;
    right.start = t;
    left.len = cut;
    right
}

/// What editing commands act on: a time range if one is selected, otherwise
/// the selected clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Range(usize, usize),
    Segment(SegId),
}

/// The project plus everything the editor remembers: selection, playhead,
/// clipboard and undo history.
pub struct Editor {
    pub project: Project,
    pub playhead: usize,
    pub range: Option<(usize, usize)>,
    pub selected: Option<SegId>,
    pub clipboard: Option<Clipboard>,
    /// When on, delete and cut close the gap they leave.
    pub ripple: bool,
    /// Bumped by every change, so playback can notice and restart.
    pub version: u64,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// Set while one continuous gesture (a slider drag) is making changes.
    coalescing: bool,
}

const MAX_UNDO: usize = 100;

impl Default for Editor {
    fn default() -> Self {
        Editor {
            project: Project::default(),
            playhead: 0,
            range: None,
            selected: None,
            clipboard: None,
            ripple: true,
            version: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            coalescing: false,
        }
    }
}

type Done = Result<String, String>;

impl Editor {
    /// Remember the current state so `undo` can return to it.
    fn checkpoint(&mut self) {
        self.undo.push(self.project.clone());
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.coalescing = false;
        self.version += 1;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn after_change(&mut self) {
        let end = self.project.duration();
        self.playhead = self.playhead.min(end);
        self.range = self.range.filter(|&(a, b)| b <= end && a < b);
        if self.selected.is_some_and(|id| self.project.segment(id).is_none()) {
            self.selected = None;
        }
    }

    pub fn undo(&mut self) -> Done {
        let Some(prev) = self.undo.pop() else { return Err("Nothing to undo".into()) };
        self.redo.push(std::mem::replace(&mut self.project, prev));
        self.coalescing = false;
        self.version += 1;
        self.selected = None;
        self.range = None;
        self.after_change();
        Ok("Undone".into())
    }

    pub fn redo(&mut self) -> Done {
        let Some(next) = self.redo.pop() else { return Err("Nothing to redo".into()) };
        self.undo.push(std::mem::replace(&mut self.project, next));
        self.coalescing = false;
        self.version += 1;
        self.selected = None;
        self.range = None;
        self.after_change();
        Ok("Redone".into())
    }

    pub fn target(&self) -> Option<Target> {
        match (self.range, self.selected) {
            (Some((a, b)), _) if a < b => Some(Target::Range(a, b)),
            (_, Some(id)) if self.project.segment(id).is_some() => Some(Target::Segment(id)),
            _ => None,
        }
    }

    pub fn select_segment(&mut self, id: Option<SegId>) {
        self.selected = id;
        if id.is_some() {
            self.range = None;
        }
    }

    pub fn select_range(&mut self, a: usize, b: usize) {
        let (a, b) = (a.min(b), a.max(b));
        self.range = (a < b).then_some((a, b));
        if self.range.is_some() {
            self.selected = None;
        }
    }

    pub fn new_project(&mut self) {
        self.checkpoint();
        self.project = Project::default();
        self.playhead = 0;
        self.selected = None;
        self.range = None;
    }

    /// Replace the project with one clip.
    pub fn open_audio(&mut self, audio: Arc<Audio>) {
        self.checkpoint();
        self.project = Project::from_audio(audio);
        self.playhead = 0;
        self.selected = None;
        self.range = None;
    }

    /// Add a clip at the playhead: `overlay` lays it over what is there,
    /// otherwise everything after the playhead moves right to make room.
    pub fn add_audio(&mut self, audio: Arc<Audio>, overlay: bool) -> Done {
        if audio.frames() == 0 {
            return Err("That clip is empty".into());
        }
        self.checkpoint();
        let name = audio.name.clone();
        let clip = Clipboard::of_audio(audio);
        let at = self.playhead;
        if overlay {
            self.project.overlay(&clip, at);
        } else {
            self.project.insert(&clip, at);
        }
        self.range = None;
        self.selected = None;
        Ok(format!("{} {name}", if overlay { "Overlaid" } else { "Inserted" }))
    }

    /// Cut the clip(s) under the playhead in two.
    pub fn split(&mut self) -> Done {
        let t = self.playhead;
        let can = match self.target() {
            Some(Target::Segment(id)) => self.project.segment(id).is_some_and(|s| s.start < t && t < s.end()),
            _ => self.project.tracks.iter().flat_map(|tr| &tr.segments).any(|s| s.start < t && t < s.end()),
        };
        if !can {
            return Err("Move the playhead inside a clip to split it".into());
        }
        self.checkpoint();
        match self.target() {
            Some(Target::Segment(id)) => {
                self.project.split_segment(id, t);
            }
            _ => {
                self.project.split_at(t);
            }
        }
        self.selected = None;
        Ok("Split".into())
    }

    fn copy_target(&self) -> Option<Clipboard> {
        match self.target()? {
            Target::Range(a, b) => Some(self.project.slice(a, b)),
            Target::Segment(id) => self.project.slice_segment(id),
        }
    }

    pub fn copy(&mut self) -> Done {
        let clip = self.copy_target().ok_or("Select a clip or a range first")?;
        if clip.is_empty() {
            return Err("Nothing to copy there".into());
        }
        self.clipboard = Some(clip);
        Ok("Copied".into())
    }

    fn delete_target(&mut self) {
        match self.target() {
            Some(Target::Range(a, b)) => self.project.remove_range(a, b, self.ripple),
            Some(Target::Segment(id)) => self.project.remove_segment(id, self.ripple),
            None => {}
        }
        self.selected = None;
        self.range = None;
    }

    pub fn delete(&mut self) -> Done {
        if self.target().is_none() {
            return Err("Select a clip or a range first".into());
        }
        self.checkpoint();
        self.delete_target();
        self.after_change();
        Ok("Deleted".into())
    }

    pub fn cut(&mut self) -> Done {
        let clip = self.copy_target().ok_or("Select a clip or a range first")?;
        if clip.is_empty() {
            return Err("Nothing to cut there".into());
        }
        self.clipboard = Some(clip);
        self.checkpoint();
        self.delete_target();
        self.after_change();
        Ok("Cut".into())
    }

    /// Paste at the playhead, making room.
    pub fn paste(&mut self) -> Done {
        let clip = self.clipboard.clone().filter(|c| !c.is_empty()).ok_or("The clipboard is empty")?;
        self.checkpoint();
        self.project.insert(&clip, self.playhead);
        self.selected = None;
        self.range = None;
        Ok("Pasted".into())
    }

    /// Paste at the playhead on top of what is there.
    pub fn paste_overlay(&mut self) -> Done {
        let clip = self.clipboard.clone().filter(|c| !c.is_empty()).ok_or("The clipboard is empty")?;
        self.checkpoint();
        self.project.overlay(&clip, self.playhead);
        self.selected = None;
        self.range = None;
        Ok("Overlaid".into())
    }

    /// Volume of the target, if it has one.
    pub fn target_gain(&self) -> Option<f32> {
        match self.target()? {
            Target::Segment(id) => self.project.segment(id).map(|s| s.gain),
            Target::Range(a, b) => self
                .project
                .tracks
                .iter()
                .flat_map(|t| &t.segments)
                .find(|s| s.start < b && s.end() > a)
                .map(|s| s.gain),
        }
    }

    /// Set the volume of the target. Calls that follow each other (a slider
    /// being dragged) share one undo step until `end_gesture`.
    pub fn set_volume(&mut self, gain: f32) -> Done {
        let target = self.target().ok_or("Select a clip or a range first")?;
        let gain = gain.clamp(0.0, 4.0);
        if !self.coalescing {
            self.checkpoint();
            self.coalescing = true;
        }
        self.version += 1;
        match target {
            Target::Segment(id) => self.project.set_gain(id, gain),
            Target::Range(a, b) => self.project.set_gain_range(a, b, gain),
        }
        Ok(format!("Volume {:.0}%", gain * 100.0))
    }

    pub fn end_gesture(&mut self) {
        self.coalescing = false;
    }

    /// Drag a clip somewhere else.
    pub fn move_segment(&mut self, id: SegId, start: usize, track: usize) {
        if self.project.segment(id).is_some_and(|s| s.start == start && id.track == track) {
            return;
        }
        self.checkpoint();
        self.selected = self.project.move_segment(id, start, track);
        self.range = None;
    }

    /// Length of the mix, in seconds.
    pub fn seconds(&self) -> f32 {
        self.project.duration() as f32 / RATE as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: usize = RATE as usize;

    /// A clip whose every sample is `v`, `frames` long.
    fn flat(name: &str, frames: usize, v: f32) -> Arc<Audio> {
        Arc::new(Audio::new(name, vec![v; frames * CHANNELS]))
    }

    /// A clip that counts up, so positions can be checked after edits.
    fn ramp(frames: usize) -> Arc<Audio> {
        let samples = (0..frames).flat_map(|i| [i as f32 / 1000.0; 2]).collect();
        Arc::new(Audio::new("ramp", samples))
    }

    fn at(p: &Project, frame: usize) -> f32 {
        p.render(frame, frame + 1)[0]
    }

    fn editor(audio: Arc<Audio>) -> Editor {
        let mut e = Editor::default();
        e.open_audio(audio);
        e
    }

    #[test]
    fn split_keeps_every_sample_in_place() {
        let mut p = Project::from_audio(ramp(100));
        assert!(p.split_at(40));
        assert_eq!(p.tracks[0].segments.len(), 2);
        assert!(!p.split_at(40), "already split there");
        assert!(!p.split_at(0) && !p.split_at(100));
        // Nothing moved: sample n is still n / 1000 on both sides of the cut.
        assert_eq!(at(&p, 39), 0.039);
        assert_eq!(at(&p, 40), 0.040);
    }

    #[test]
    fn ripple_delete_closes_the_gap() {
        let mut p = Project::from_audio(ramp(100));
        p.remove_range(10, 30, true);
        assert_eq!(p.duration(), 80);
        assert_eq!(at(&p, 9), 0.009);
        assert_eq!(at(&p, 10), 0.030, "the audio after the cut now starts at 10");
        let s = &p.tracks[0].segments;
        assert_eq!((s[0].src, s[0].len, s[0].start), (0, 10, 0));
        assert_eq!((s[1].src, s[1].len, s[1].start), (30, 70, 10));
    }

    #[test]
    fn delete_without_ripple_leaves_a_gap() {
        let mut p = Project::from_audio(flat("f", 100, 0.5));
        p.remove_range(10, 30, false);
        assert_eq!(p.duration(), 100);
        assert_eq!(at(&p, 20), 0.0);
        assert_eq!(at(&p, 35), 0.5);
        assert_eq!(at(&p, 5), 0.5);
    }

    #[test]
    fn copy_and_paste_insert_pushes_the_rest_right() {
        let mut e = editor(flat("f", 100, 0.5));
        e.select_range(10, 20);
        e.copy().unwrap();
        e.range = None;
        e.playhead = 50;
        e.paste().unwrap();
        assert_eq!(e.project.duration(), 110);
        let starts: Vec<_> = e.project.tracks[0].segments.iter().map(|s| (s.start, s.len)).collect();
        assert_eq!(starts, vec![(0, 50), (50, 10), (60, 50)]);
    }

    #[test]
    fn cut_removes_and_can_be_pasted_back() {
        let mut e = editor(ramp(100));
        e.select_range(20, 40);
        e.cut().unwrap();
        assert_eq!(e.project.duration(), 80);
        e.playhead = 20;
        e.paste().unwrap();
        assert_eq!(e.project.duration(), 100);
        // Reassembled in the original order.
        let src: Vec<_> = e.project.tracks[0].segments.iter().map(|s| (s.src, s.len)).collect();
        assert_eq!(src, vec![(0, 20), (20, 20), (40, 60)]);
    }

    #[test]
    fn overlay_goes_on_a_second_track_and_mixes() {
        let mut e = editor(flat("a", 100, 0.25));
        e.playhead = 50;
        e.add_audio(flat("b", 100, 0.5), true).unwrap();
        assert_eq!(e.project.tracks.len(), 2);
        assert_eq!(e.project.duration(), 150);
        assert_eq!(at(&e.project, 10), 0.25);
        assert_eq!(at(&e.project, 60), 0.75);
        assert_eq!(at(&e.project, 120), 0.5);
        // Clamped like the live mixer.
        e.playhead = 0;
        e.add_audio(flat("c", 10, 0.9), true).unwrap();
        assert_eq!(at(&e.project, 5), 1.0);
    }

    #[test]
    fn insert_clip_makes_room() {
        let mut e = editor(flat("a", 100, 0.25));
        e.playhead = 40;
        e.add_audio(flat("b", 10, 0.5), false).unwrap();
        assert_eq!(e.project.tracks.len(), 1);
        assert_eq!(e.project.duration(), 110);
        assert_eq!(at(&e.project, 45), 0.5);
        assert_eq!(at(&e.project, 55), 0.25);
    }

    #[test]
    fn volume_applies_to_a_clip_or_just_a_range() {
        let mut e = editor(flat("a", 100, 0.5));
        e.select_range(20, 30);
        e.set_volume(0.5).unwrap();
        assert_eq!(at(&e.project, 25), 0.25);
        assert_eq!(at(&e.project, 19), 0.5);
        assert_eq!(at(&e.project, 30), 0.5);
        e.select_segment(Some(SegId { track: 0, index: 0 }));
        e.set_volume(2.0).unwrap();
        assert_eq!(at(&e.project, 5), 1.0);
        assert_eq!(e.target_gain(), Some(2.0));
    }

    #[test]
    fn a_slider_drag_is_one_undo_step() {
        let mut e = editor(flat("a", 100, 0.5));
        e.select_segment(Some(SegId { track: 0, index: 0 }));
        for g in [0.9, 0.8, 0.7, 0.6] {
            e.set_volume(g).unwrap();
        }
        e.end_gesture();
        e.undo().unwrap();
        assert_eq!(at(&e.project, 5), 0.5);
    }

    #[test]
    fn undo_and_redo_restore_the_project() {
        let mut e = editor(flat("a", 100, 0.5));
        e.select_range(0, 50);
        e.delete().unwrap();
        assert_eq!(e.project.duration(), 50);
        e.undo().unwrap();
        assert_eq!(e.project.duration(), 100);
        e.redo().unwrap();
        assert_eq!(e.project.duration(), 50);
        assert!(e.redo().is_err());
        e.undo().unwrap();
        e.undo().unwrap(); // back before the clip was opened
        assert!(e.project.is_empty());
        assert!(e.undo().is_err());
    }

    #[test]
    fn splitting_selected_clip_and_deleting_one_half() {
        let mut e = editor(flat("a", 100, 0.5));
        e.playhead = 30;
        e.split().unwrap();
        e.select_segment(Some(SegId { track: 0, index: 0 }));
        e.delete().unwrap();
        assert_eq!(e.project.duration(), 70);
        assert_eq!(e.project.tracks[0].segments[0].start, 0, "ripple closes the gap");
        e.playhead = 500;
        assert!(e.split().is_err());
    }

    #[test]
    fn moving_a_clip_onto_another_uses_a_new_track() {
        let mut e = editor(flat("a", 100, 0.25));
        e.playhead = 100;
        e.add_audio(flat("b", 100, 0.25), false).unwrap();
        let second = SegId { track: 0, index: 1 };
        e.move_segment(second, 50, 0);
        assert_eq!(e.project.tracks.len(), 2, "no overlap inside one track");
        assert_eq!(at(&e.project, 60), 0.5);
        // Dropped on track 0 where there is room, so track 1 empties out.
        let id = e.selected.unwrap();
        e.move_segment(id, 300, 0);
        assert_eq!(e.project.tracks.len(), 1, "the emptied track is removed");
        assert_eq!(e.project.duration(), 400);
    }

    #[test]
    fn copying_a_range_across_tracks_keeps_the_layout() {
        let mut e = editor(flat("a", 100, 0.25));
        e.playhead = 20;
        e.add_audio(flat("b", 30, 0.5), true).unwrap();
        e.select_range(10, 60);
        e.copy().unwrap();
        e.range = None;
        e.playhead = 200;
        e.paste_overlay().unwrap();
        assert_eq!(at(&e.project, 200 + 5), 0.25);
        assert_eq!(at(&e.project, 200 + 15), 0.75);
        assert_eq!(at(&e.project, 200 + 45), 0.25);
        assert_eq!(e.project.duration(), 250);
    }

    #[test]
    fn render_handles_chunks_at_any_offset() {
        let p = Project::from_audio(flat("a", R, 0.5));
        let whole = p.render(0, R);
        let mut pieces = Vec::new();
        let mut at = 0;
        while at < R {
            let n = 777.min(R - at);
            pieces.extend(p.render(at, at + n));
            at += n;
        }
        assert_eq!(whole, pieces);
        assert!(p.render(R, R + 10).iter().all(|&v| v == 0.0));
    }
}
