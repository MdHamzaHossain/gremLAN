//! The host's log of what other devices changed in its shared folder (D-44): who, what, when,
//! and each file's version number. Log only: old contents are not kept.
//!
//! One line per change, tab-separated (file names can't hold tabs or line breaks; device names
//! are cleaned): `<UTC time> <device> <change> <path> <version or ->`. The file is owner-only,
//! like the key, and version numbers are rebuilt from it when it is opened.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gremlan_proto::FolderPath;
use gremlan_trust::{files, FileError};

use crate::Change;

/// A log bigger than this is not read (move it away to start a new one).
const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;

pub struct ChangeLog {
    path: PathBuf,
    versions: HashMap<String, u32>,
}

impl ChangeLog {
    /// Open the log at `path`, creating it owner-only if it isn't there.
    pub fn open(path: &Path) -> Result<Self, String> {
        let text = match files::load_private_text(path, MAX_LOG_BYTES) {
            Ok(text) => text,
            // Full: kept as `.old` and a new log starts (version numbers start over), so a
            // busy folder isn't turned off at every start (review 2026-12-16, Puku files-1 F1).
            Err(FileError::TooLarge { .. }) => {
                let mut old = path.as_os_str().to_owned();
                old.push(".old");
                fs::rename(path, &old).map_err(|e| e.to_string())?;
                eprintln!(
                    "The shared-folder log was full; kept as {} and started again.",
                    Path::new(&old).display()
                );
                files::save_private_text(path, "").map_err(|e| e.to_string())?;
                String::new()
            }
            Err(FileError::NotFound) => {
                files::save_private_text(path, "").map_err(|e| e.to_string())?;
                String::new()
            }
            Err(error) => return Err(error.to_string()),
        };
        let mut versions = HashMap::new();
        for line in text.lines() {
            let columns: Vec<&str> = line.split('\t').collect();
            if let [_, _, _, file, version] = columns[..] {
                if let Some(number) = version.strip_prefix("version ") {
                    if let Ok(number) = number.parse::<u32>() {
                        let known = versions.entry(file.to_owned()).or_insert(0);
                        *known = (*known).max(number);
                    }
                }
            }
        }
        Ok(Self {
            path: path.to_owned(),
            versions,
        })
    }

    /// Write one change and give the file's new version number (0 for folders and deletes). A
    /// file that was there before anyone uploaded it counts as version 1.
    pub fn record(
        &mut self,
        device: &str,
        change: Change,
        path: &FolderPath,
        now: SystemTime,
    ) -> Result<u32, String> {
        let key = path.to_string();
        let version = match change {
            Change::Uploaded => {
                let next = self.versions.get(&key).copied().unwrap_or(0) + 1;
                self.versions.insert(key.clone(), next);
                next
            }
            Change::Replaced => {
                let next = self.versions.get(&key).copied().unwrap_or(1).max(1) + 1;
                self.versions.insert(key.clone(), next);
                next
            }
            Change::MadeFolder | Change::Deleted => 0,
        };
        let what = match change {
            Change::Uploaded => "uploaded",
            Change::Replaced => "replaced",
            Change::MadeFolder => "made folder",
            Change::Deleted => "deleted",
        };
        let shown_version = if version == 0 {
            "-".to_owned()
        } else {
            format!("version {version}")
        };
        let device: String = device
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let line = format!(
            "{}\t{device}\t{what}\t{key}\t{shown_version}\n",
            utc_time(now)
        );
        let mut file = File::options()
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        file.write_all(line.as_bytes())
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        Ok(version)
    }
}

/// `2026-12-16 08:30:00 UTC`. Dates from days since 1970 by the civil-calendar method in
/// Howard Hinnant's "chrono-Compatible Low-Level Date Algorithms" (CREDITS.md).
pub fn utc_time(time: SystemTime) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Year, month, day of the day `days` after 1970-01-01. Counts in 400-year eras that start on
/// 1 March, so the leap day falls at the end of each year.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468; // days from 0000-03-01 to 1970-01-01
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_from_march + 2) / 5 + 1) as u32;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}
