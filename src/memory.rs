use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::geometry::{Frame, Place};

/// Where each app was last left, stored as `app<TAB>monitor<TAB>frame` lines.
pub struct Memory {
    path: Option<PathBuf>,
    apps: BTreeMap<String, Place>,
}

impl Memory {
    pub fn load(path: PathBuf) -> Self {
        let text = fs::read_to_string(&path).unwrap_or_default();
        Self {
            path: Some(path),
            apps: parse(&text),
        }
    }

    pub fn in_memory() -> Self {
        Self {
            path: None,
            apps: BTreeMap::new(),
        }
    }

    pub fn get(&self, app: &str) -> Option<&Place> {
        self.apps.get(app)
    }

    /// Without a frame, the one already saved is kept.
    pub fn set(&mut self, app: &str, place: &Place) -> io::Result<()> {
        let mut place = place.clone();
        let saved = self.get(app);
        if place.frame.is_none() {
            place.frame = saved.and_then(|s| s.frame);
        }
        if saved == Some(&place) {
            return Ok(());
        }
        self.apps.insert(app.to_owned(), place);
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text: String = self
            .apps
            .iter()
            .map(|(app, place)| {
                let frame = place.frame.map(format_frame).unwrap_or_default();
                format!("{app}\t{}{frame}\n", place.monitor)
            })
            .collect();
        replace_file(path, &text)
    }
}

/// Apps the user does not want touched, one per line.
pub struct Exclusions {
    path: Option<PathBuf>,
    apps: BTreeSet<String>,
}

impl Exclusions {
    pub fn load(path: PathBuf) -> Self {
        let text = fs::read_to_string(&path).unwrap_or_default();
        Self {
            path: Some(path),
            apps: text
                .lines()
                .map(|line| line.trim().to_lowercase())
                .filter(|line| !line.is_empty())
                .collect(),
        }
    }

    pub fn in_memory() -> Self {
        Self {
            path: None,
            apps: BTreeSet::new(),
        }
    }

    pub fn contains(&self, app: &str) -> bool {
        self.apps.contains(app)
    }

    pub fn iter(&self) -> impl Iterator<Item = &String> {
        self.apps.iter()
    }

    pub fn toggle(&mut self, app: &str) -> io::Result<()> {
        if !self.apps.remove(app) {
            self.apps.insert(app.to_owned());
        }
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text: String = self.apps.iter().map(|app| format!("{app}\n")).collect();
        replace_file(path, &text)
    }
}

/// Writes aside and renames, so a crash cannot leave a half-written file.
pub fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

fn parse(text: &str) -> BTreeMap<String, Place> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let app = fields.next().filter(|f| !f.is_empty())?;
            let monitor = fields.next().filter(|f| !f.is_empty())?;
            let place = Place {
                monitor: monitor.to_owned(),
                frame: fields.next().and_then(parse_frame),
            };
            Some((app.to_owned(), place))
        })
        .collect()
}

fn format_frame(f: Frame) -> String {
    let state = if f.maximized { "maximized" } else { "normal" };
    format!("\t{},{},{},{},{state}", f.left, f.top, f.width, f.height)
}

fn parse_frame(text: &str) -> Option<Frame> {
    let mut fields = text.split(',');
    let mut number = || fields.next()?.parse::<i32>().ok();
    let (left, top, width, height) = (number()?, number()?, number()?, number()?);
    // A hand-edited or damaged file must not produce impossible windows.
    let sane = |n: i32| (-100_000..=100_000).contains(&n);
    let valid = [left, top, width, height].into_iter().all(sane) && width > 0 && height > 0;
    valid.then_some(Frame {
        left,
        top,
        width,
        height,
        maximized: fields.next() == Some("maximized"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("wmm-memory-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("apps.tsv");
        let mut memory = Memory::load(path.clone());
        let place = Place {
            monitor: "two".into(),
            frame: Some(Frame {
                left: -7,
                top: 10,
                width: 800,
                height: 600,
                maximized: true,
            }),
        };
        memory.set("discord.exe", &place).unwrap();
        assert_eq!(Memory::load(path).get("discord.exe"), Some(&place));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exclusions_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("wmm-excluded-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("excluded.txt");
        let mut excluded = Exclusions::load(path.clone());
        excluded.toggle("game.exe").unwrap();
        assert!(Exclusions::load(path.clone()).contains("game.exe"));
        excluded.toggle("game.exe").unwrap();
        assert!(!Exclusions::load(path).contains("game.exe"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ignores_damaged_lines() {
        let apps = parse("broken\n\tx\nok.exe\tmonitor\n");
        assert_eq!(apps.len(), 1);
        let apps = parse("a.exe\tm\t1,2,0,5,normal\nb.exe\tm\t1,2\n");
        assert!(apps.values().all(|place| place.frame.is_none()));
    }
}
