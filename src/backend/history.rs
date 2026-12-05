//! A log of every file freeclip has written: recordings, replay clips and
//! exported edits. It is a plain text file next to the settings, one entry per
//! line: `unix_seconds<TAB>kind<TAB>milliseconds<TAB>path`. The same code runs
//! on every target; only the folder differs.

use super::mixer::RATE;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Oldest entries are dropped beyond this many.
const MAX_ENTRIES: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Recording,
    Clip,
    Edit,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Recording => "recording",
            Kind::Clip => "clip",
            Kind::Edit => "edit",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Recording => "Recording",
            Kind::Clip => "Clip",
            Kind::Edit => "Edit",
        }
    }

    fn from_name(s: &str) -> Option<Kind> {
        [Kind::Recording, Kind::Clip, Kind::Edit]
            .into_iter()
            .find(|k| k.name() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub unix: u64,
    pub kind: Kind,
    pub millis: u64,
    pub path: PathBuf,
}

impl Entry {
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map_or_else(|| self.path.display().to_string(), |n| n.to_string_lossy().into())
    }

    pub fn seconds(&self) -> f32 {
        self.millis as f32 / 1000.0
    }

    fn serialize(&self) -> String {
        let path = self.path.display().to_string().replace(['\n', '\r'], " ");
        format!("{}\t{}\t{}\t{}", self.unix, self.kind.name(), self.millis, path)
    }

    fn parse(line: &str) -> Option<Entry> {
        let mut parts = line.splitn(4, '\t');
        let unix = parts.next()?.parse().ok()?;
        let kind = Kind::from_name(parts.next()?)?;
        let millis = parts.next()?.parse().ok()?;
        let path = parts.next().filter(|p| !p.is_empty())?;
        Some(Entry {
            unix,
            kind,
            millis,
            path: PathBuf::from(path),
        })
    }
}

#[derive(Default)]
pub struct History {
    file: Option<PathBuf>,
    /// Oldest first.
    entries: Vec<Entry>,
}

/// `m:ss` or `h:mm:ss`.
pub fn format_duration(seconds: f32) -> String {
    let s = seconds.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl History {
    pub fn load(file: &Path) -> History {
        let entries = fs::read_to_string(file)
            .map(|t| t.lines().filter_map(Entry::parse).collect())
            .unwrap_or_default();
        History {
            file: Some(file.to_path_buf()),
            entries,
        }
    }

    /// Newest first, which is how it is shown.
    pub fn newest_first(&self) -> impl Iterator<Item = (usize, &Entry)> {
        self.entries.iter().enumerate().rev()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Entry> {
        self.entries.get(index)
    }

    /// Log a finished file. `frames` is its length at 48 kHz.
    pub fn add(&mut self, kind: Kind, path: PathBuf, frames: u64) -> std::io::Result<()> {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.entries.push(Entry {
            unix,
            kind,
            millis: frames * 1000 / RATE as u64,
            path,
        });
        let extra = self.entries.len().saturating_sub(MAX_ENTRIES);
        self.entries.drain(..extra);
        self.save()
    }

    /// Forget an entry. The audio file itself is left alone.
    pub fn remove(&mut self, index: usize) -> std::io::Result<()> {
        if index < self.entries.len() {
            self.entries.remove(index);
        }
        self.save()
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut text = String::new();
        for e in &self.entries {
            text += &e.serialize();
            text.push('\n');
        }
        // Write then rename, so a crash cannot leave half a file.
        let tmp = file.with_extension("tmp");
        fs::write(&tmp, text)?;
        fs::rename(&tmp, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_skips_bad_lines() {
        let dir = std::env::temp_dir().join(format!("freeclip-hist-{}", std::process::id()));
        let file = dir.join("history.txt");
        let mut h = History::load(&file);
        assert!(h.is_empty());
        h.add(Kind::Recording, "/a/b c/rec.opus".into(), RATE as u64 * 90).unwrap();
        h.add(Kind::Clip, "/x/with\ttab.opus".into(), RATE as u64 * 30).unwrap();
        fs::write(
            &file,
            fs::read_to_string(&file).unwrap() + "garbage\n1\tnope\t3\t/p\n",
        )
        .unwrap();
        let h = History::load(&file);
        assert_eq!(h.len(), 2);
        let newest: Vec<_> = h.newest_first().map(|(_, e)| e.clone()).collect();
        assert_eq!(newest[0].kind, Kind::Clip);
        assert_eq!(newest[0].path, PathBuf::from("/x/with\ttab.opus"));
        assert_eq!(newest[1].millis, 90_000);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn is_capped_and_removal_works() {
        let mut h = History::default();
        for i in 0..MAX_ENTRIES + 5 {
            h.add(Kind::Edit, format!("/f{i}").into(), 0).unwrap();
        }
        assert_eq!(h.len(), MAX_ENTRIES);
        assert_eq!(h.get(0).unwrap().path, PathBuf::from("/f5"));
        h.remove(0).unwrap();
        assert_eq!(h.get(0).unwrap().path, PathBuf::from("/f6"));
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(5.4), "0:05");
        assert_eq!(format_duration(125.0), "2:05");
        assert_eq!(format_duration(3725.0), "1:02:05");
    }
}
