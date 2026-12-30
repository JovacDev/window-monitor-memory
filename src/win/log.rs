use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_BYTES: u64 = 512 * 1024;

/// Local diagnostics. Never logs window titles: they can contain private text.
pub struct Log {
    path: PathBuf,
    file: Option<File>,
}

impl Log {
    pub fn open(path: PathBuf) -> Self {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Self { path, file }
    }

    pub fn write(&mut self, text: &str) {
        let too_big = self
            .file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_some_and(|m| m.len() > MAX_BYTES);
        if too_big {
            self.file = File::create(&self.path).ok();
        }
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if let Some(file) = &mut self.file {
            let _ = writeln!(file, "{seconds} {text}");
        }
    }
}
