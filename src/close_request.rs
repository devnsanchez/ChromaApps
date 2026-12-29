//! RustPilot deposits a short-lived request after the user approves an update.
//! Never close on a process name, never send a window message or force an exit.
use std::{
    fs::{self, OpenOptions},
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

pub struct Request {
    file: PathBuf,
    pid: u32,
    started: u64,
}

fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Request {
    pub fn new(local: &Path) -> Self {
        let pid = std::process::id();
        Self {
            file: local
                .join(r"RustPilot\Updates\chroma")
                .join(format!("close-{pid}.json")),
            pid,
            started: seconds(),
        }
    }

    fn valid(&self, now: u64) -> bool {
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.file)
        else {
            return false;
        };
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 1024)
        {
            return false;
        }
        let mut bytes = vec![];
        if file.take(1025).read_to_end(&mut bytes).is_err() || bytes.len() > 1024 {
            return false;
        }
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(
            bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes),
        ) else {
            return false;
        };
        value["app"] == "chroma"
            && value["pid"].as_u64() == Some(self.pid.into())
            && value["updated"]
                .as_u64()
                .is_some_and(|stamp| stamp >= self.started && stamp <= now && now - stamp <= 30)
    }

    pub fn pending(&self) -> bool {
        self.valid(seconds())
            && chroma::WRITES.load(std::sync::atomic::Ordering::SeqCst) == 0
            && !chroma::cooling::controlling()
    }

    pub fn consume_if_idle(&self) -> bool {
        // The editor can return an unused startup lease on a pending request.
        // Refuse the actual exit until all helpers have finished.
        self.pending() && !chroma::lease::in_progress() && fs::remove_file(&self.file).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_to_a_recent_request_for_this_app_and_process() {
        let tmp = tempfile::tempdir().unwrap();
        let mut request = Request::new(tmp.path());
        request.started = 100;
        fs::create_dir_all(request.file.parent().unwrap()).unwrap();
        assert!(!request.valid(120));
        for (app, pid, stamp, valid) in [
            ("chroma", request.pid, 99, false),
            ("chroma", request.pid, 119, false),
            ("chroma", request.pid, 120, true),
            ("chroma", request.pid, 151, false),
            ("chroma", request.pid + 1, 150, false),
            ("luma", request.pid, 150, false),
        ] {
            let marker = serde_json::json!({"app":app, "pid":pid, "updated":stamp});
            fs::write(&request.file, format!("\u{feff}{marker}")).unwrap();
            assert_eq!(request.valid(150), valid);
        }
        for bad in [vec![0; 1025], b"{".to_vec()] {
            fs::write(&request.file, bad).unwrap();
            assert!(!request.valid(150));
        }
        fs::write(
            &request.file,
            serde_json::json!({"app":"chroma", "pid":request.pid, "updated":seconds()}).to_string(),
        )
        .unwrap();
        assert!(request.consume_if_idle());
        assert!(!request.consume_if_idle());
    }
}
