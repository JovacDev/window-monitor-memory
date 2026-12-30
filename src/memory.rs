use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Which monitor each app was last left on, stored as `app<TAB>monitor` lines.
pub struct Memory {
    path: Option<PathBuf>,
    apps: BTreeMap<String, String>,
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

    pub fn get(&self, app: &str) -> Option<&str> {
        self.apps.get(app).map(String::as_str)
    }

    pub fn set(&mut self, app: &str, monitor: &str) -> io::Result<()> {
        if self.get(app) == Some(monitor) {
            return Ok(());
        }
        self.apps.insert(app.to_owned(), monitor.to_owned());
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text: String = self
            .apps
            .iter()
            .map(|(app, monitor)| format!("{app}\t{monitor}\n"))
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
fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

fn parse(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(app, monitor)| !app.is_empty() && !monitor.is_empty())
        .map(|(app, monitor)| (app.to_owned(), monitor.to_owned()))
        .collect()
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
        memory.set("discord.exe", "one").unwrap();
        memory.set("discord.exe", "two").unwrap();
        assert_eq!(Memory::load(path).get("discord.exe"), Some("two"));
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
    }
}
