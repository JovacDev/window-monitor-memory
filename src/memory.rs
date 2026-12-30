use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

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

    /// Writes aside and renames, so a crash cannot leave a half-written file.
    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text: String = self
            .apps
            .iter()
            .map(|(app, monitor)| format!("{app}\t{monitor}\n"))
            .collect();
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, path)
    }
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
    fn ignores_damaged_lines() {
        let apps = parse("broken\n\tx\nok.exe\tmonitor\n");
        assert_eq!(apps.len(), 1);
    }
}
