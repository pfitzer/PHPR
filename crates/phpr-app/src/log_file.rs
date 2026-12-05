//! The log files: where they are, one per day, with limits on size and age.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Environment variable that overrides the log directory.
pub(crate) const LOG_DIR_ENV: &str = "PHPR_LOG_DIR";

/// The size at which a new file is started.
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// The size all log files may take together.
const MAX_TOTAL_BYTES: u64 = 50 * 1024 * 1024;
/// How long log files are kept.
const MAX_AGE: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// The log directory of the current user.
pub(crate) fn log_dir(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let non_empty = |name: &str| {
        env(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = non_empty(LOG_DIR_ENV) {
        return Some(dir);
    }
    // A redirected configuration (portable use, tests) keeps its logs with it.
    if let Some(dir) = non_empty(phpr_settings::CONFIG_DIR_ENV) {
        return Some(dir.join("logs"));
    }
    if cfg!(windows) {
        non_empty("LOCALAPPDATA").map(|dir| dir.join("PHPR").join("logs"))
    } else if cfg!(target_os = "macos") {
        non_empty("HOME").map(|home| home.join("Library").join("Logs").join("PHPR"))
    } else {
        non_empty("XDG_STATE_HOME")
            .or_else(|| non_empty("HOME").map(|home| home.join(".local").join("state")))
            .map(|dir| dir.join("phpr").join("logs"))
    }
}

/// The date of a time in UTC as `(year, month, day)`.
fn date(time: SystemTime) -> (i64, u32, u32) {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // Howard Hinnant's days-to-civil algorithm.
    let days = i64::try_from(seconds / 86_400).unwrap_or(0) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = u32::try_from(day_of_year - (153 * month_index + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    })
    .unwrap_or(1);
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn day_name(time: SystemTime) -> String {
    let (year, month, day) = date(time);
    format!("{year:04}-{month:02}-{day:02}")
}

fn file_name(day: &str, part: u32) -> String {
    if part == 1 {
        format!("phpr-{day}.log")
    } else {
        format!("phpr-{day}.{part}.log")
    }
}

fn is_log_file(name: &str) -> bool {
    name.starts_with("phpr-") && name.ends_with(".log")
}

/// Deletes log files that are too old, then the oldest ones until the rest fit.
fn clean(dir: &Path, now: SystemTime, max_total: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| is_log_file(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), entry.path()))
        })
        .collect();
    // Newest first.
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.2.cmp(&a.2)));
    let mut total = 0;
    for (modified, size, path) in files {
        total += size;
        let old = now.duration_since(modified).is_ok_and(|age| age > MAX_AGE);
        if old || total > max_total {
            // A file that cannot be deleted is tried again next time.
            let _ = fs::remove_file(path);
        }
    }
}

struct Open {
    file: File,
    day: String,
    part: u32,
    written: u64,
}

struct Inner {
    dir: PathBuf,
    max_file: u64,
    open: Option<Open>,
}

impl Inner {
    /// The file for `now` that still has room for `incoming` bytes.
    fn file(&mut self, now: SystemTime, incoming: u64) -> io::Result<&mut Open> {
        let day = day_name(now);
        let fits = self.open.as_ref().is_some_and(|open| {
            open.day == day && (open.written == 0 || open.written + incoming <= self.max_file)
        });
        if !fits {
            let mut part = match &self.open {
                Some(open) if open.day == day => open.part + 1,
                _ => 1,
            };
            let (path, written) = loop {
                let path = self.dir.join(file_name(&day, part));
                let size = fs::metadata(&path).map_or(0, |meta| meta.len());
                if size == 0 || size + incoming <= self.max_file {
                    break (path, size);
                }
                part += 1;
            };
            let file = OpenOptions::new().create(true).append(true).open(path)?;
            self.open = None;
            clean(&self.dir, now, MAX_TOTAL_BYTES);
            self.open = Some(Open {
                file,
                day,
                part,
                written,
            });
        }
        self.open
            .as_mut()
            .ok_or_else(|| io::Error::other("no log file"))
    }
}

/// Writes to the log file of the day; cheap to clone.
#[derive(Clone)]
pub(crate) struct LogFile {
    inner: Arc<Mutex<Inner>>,
}

impl LogFile {
    /// Opens the logs in `dir`, creating it.
    pub(crate) fn open(dir: &Path) -> io::Result<LogFile> {
        Self::with_limit(dir, MAX_FILE_BYTES)
    }

    fn with_limit(dir: &Path, max_file: u64) -> io::Result<LogFile> {
        fs::create_dir_all(dir)?;
        let mut inner = Inner {
            dir: dir.to_owned(),
            max_file,
            open: None,
        };
        inner.file(SystemTime::now(), 0)?;
        Ok(LogFile {
            inner: Arc::new(Mutex::new(inner)),
        })
    }
}

impl Write for LogFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let length = bytes.len() as u64;
        let open = inner.file(SystemTime::now(), length)?;
        open.file.write_all(bytes)?;
        open.written += length;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // Writes go to the file at once, so that a crash loses nothing.
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An empty directory for one test.
    pub(crate) fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phpr-log-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn dates_are_utc_calendar_dates() {
        let at = |seconds| day_name(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "1970-01-01");
        assert_eq!(at(951_782_400), "2000-02-29");
        assert_eq!(at(1_798_761_599), "2026-12-31");
        assert_eq!(at(1_798_761_600), "2027-01-01");
    }

    #[test]
    fn a_full_file_is_followed_by_the_next_part() {
        let dir = test_dir("parts");
        let mut log = LogFile::with_limit(&dir, 10).unwrap();
        for line in [
            "12345678\n",
            "abcdefgh\n",
            "x\n",
            "a line longer than the limit\n",
        ] {
            log.write_all(line.as_bytes()).unwrap();
        }
        let today = day_name(SystemTime::now());
        let read = |part| fs::read_to_string(dir.join(file_name(&today, part))).unwrap();
        assert_eq!(read(1), "12345678\n");
        assert_eq!(read(2), "abcdefgh\n");
        assert_eq!(read(3), "x\n");
        assert_eq!(read(4), "a line longer than the limit\n");
        // A new start continues behind the full files.
        let mut again = LogFile::with_limit(&dir, 40).unwrap();
        again.write_all(b"y\n").unwrap();
        assert!(read(1).ends_with("y\n"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cleaning_removes_old_and_surplus_logs_only() {
        let dir = test_dir("clean");
        let now = SystemTime::now();
        for (name, age_days) in [
            ("phpr-a.log", 20),
            ("phpr-b.log", 3),
            ("phpr-c.log", 2),
            ("phpr-d.log", 1),
            ("notes.txt", 30),
        ] {
            let file = File::create(dir.join(name)).unwrap();
            (&file).write_all(&[b'x'; 100]).unwrap();
            file.set_modified(now - Duration::from_secs(age_days * 86_400))
                .unwrap();
        }
        clean(&dir, now, 250);
        assert_eq!(names(&dir), ["notes.txt", "phpr-c.log", "phpr-d.log"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_directory_can_be_overridden() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        assert_eq!(
            log_dir(env(&[(LOG_DIR_ENV, "/l"), ("PHPR_CONFIG_DIR", "/c")])),
            Some(PathBuf::from("/l"))
        );
        assert_eq!(
            log_dir(env(&[("PHPR_CONFIG_DIR", "/c")])),
            Some(PathBuf::from("/c/logs"))
        );
        assert_eq!(log_dir(env(&[])), None);
    }
}
