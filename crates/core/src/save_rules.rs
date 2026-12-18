//! Where received files are saved: one main folder, optionally a folder per
//! kind of file (pictures, videos, music, documents) and a subfolder per
//! device. Kept in `save-folders.json` in the settings folder.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::net::transfer::{default_download_dir, safe_file_name};

/// The settings file's name inside the settings folder.
pub const FILE_NAME: &str = "save-folders.json";

/// Kinds of file that can have their own folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Pictures,
    Videos,
    Music,
    Documents,
    Other,
}

impl FileKind {
    /// Guesses the kind from the file name's extension.
    pub fn of(file_name: &str) -> Self {
        let ext = Path::new(file_name)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tif" | "tiff"
            | "svg" | "raw" | "dng" => Self::Pictures,
            "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "3gp" | "wmv" => Self::Videos,
            "mp3" | "m4a" | "flac" | "wav" | "ogg" | "opus" | "aac" | "wma" => Self::Music,
            "pdf" | "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "xls" | "xlsx" | "ods"
            | "csv" | "ppt" | "pptx" | "odp" | "epub" => Self::Documents,
            _ => Self::Other,
        }
    }
}

/// Where received files go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveRules {
    /// The main folder; also used for anything not sorted elsewhere.
    pub folder: PathBuf,
    /// Put pictures, videos, music and documents in their own folders.
    pub sort_by_type: bool,
    pub pictures: PathBuf,
    pub videos: PathBuf,
    pub music: PathBuf,
    pub documents: PathBuf,
    /// Add a subfolder named after the sending device.
    pub per_device: bool,
}

impl Default for SaveRules {
    fn default() -> Self {
        let folder = default_download_dir();
        let user = directories::UserDirs::new();
        let pick = |dir: Option<&Path>, name: &str| {
            dir.map(|d| d.join("SofaDesk"))
                .unwrap_or_else(|| folder.join(name))
        };
        Self {
            pictures: pick(user.as_ref().and_then(|u| u.picture_dir()), "Pictures"),
            videos: pick(user.as_ref().and_then(|u| u.video_dir()), "Videos"),
            music: pick(user.as_ref().and_then(|u| u.audio_dir()), "Music"),
            documents: pick(user.as_ref().and_then(|u| u.document_dir()), "Documents"),
            folder,
            sort_by_type: false,
            per_device: false,
        }
    }
}

impl SaveRules {
    /// Reads the rules from the settings folder; defaults if there are none
    /// or the file can't be read.
    pub fn load(settings_dir: &Path) -> Self {
        fs::read(settings_dir.join(FILE_NAME))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Writes the rules to the settings folder.
    pub fn save(&self, settings_dir: &Path) -> io::Result<()> {
        fs::create_dir_all(settings_dir)?;
        let json = serde_json::to_vec_pretty(self).expect("rules always serialize");
        let path = settings_dir.join(FILE_NAME);
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &path)
    }

    /// The folder for a file called `file_name` from `device_name`.
    pub fn folder_for(&self, file_name: &str, device_name: &str) -> PathBuf {
        let base = if self.sort_by_type {
            match FileKind::of(file_name) {
                FileKind::Pictures => &self.pictures,
                FileKind::Videos => &self.videos,
                FileKind::Music => &self.music,
                FileKind::Documents => &self.documents,
                FileKind::Other => &self.folder,
            }
        } else {
            &self.folder
        };
        if self.per_device {
            base.join(safe_file_name(device_name))
        } else {
            base.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> SaveRules {
        SaveRules {
            folder: "/in".into(),
            sort_by_type: false,
            pictures: "/pics".into(),
            videos: "/vids".into(),
            music: "/music".into(),
            documents: "/docs".into(),
            per_device: false,
        }
    }

    #[test]
    fn kinds_come_from_the_extension() {
        assert_eq!(FileKind::of("IMG_001.JPG"), FileKind::Pictures);
        assert_eq!(FileKind::of("clip.mp4"), FileKind::Videos);
        assert_eq!(FileKind::of("song.flac"), FileKind::Music);
        assert_eq!(FileKind::of("paper.pdf"), FileKind::Documents);
        assert_eq!(FileKind::of("app.apk"), FileKind::Other);
        assert_eq!(FileKind::of("no-extension"), FileKind::Other);
    }

    #[test]
    fn everything_goes_to_the_main_folder_by_default() {
        let r = rules();
        assert_eq!(r.folder_for("a.jpg", "Pixel 8"), PathBuf::from("/in"));
        assert_eq!(r.folder_for("a.zip", "Pixel 8"), PathBuf::from("/in"));
    }

    #[test]
    fn sorting_by_type_and_per_device() {
        let mut r = rules();
        r.sort_by_type = true;
        assert_eq!(r.folder_for("a.jpg", "P"), PathBuf::from("/pics"));
        assert_eq!(r.folder_for("a.mkv", "P"), PathBuf::from("/vids"));
        assert_eq!(r.folder_for("a.mp3", "P"), PathBuf::from("/music"));
        assert_eq!(r.folder_for("a.docx", "P"), PathBuf::from("/docs"));
        assert_eq!(r.folder_for("a.zip", "P"), PathBuf::from("/in"));
        r.per_device = true;
        assert_eq!(
            r.folder_for("a.jpg", "Pixel 8"),
            PathBuf::from("/pics/Pixel 8")
        );
        // A device name can't escape the folder.
        assert_eq!(r.folder_for("a.zip", "../../etc"), PathBuf::from("/in/etc"));
    }

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(SaveRules::load(dir.path()), SaveRules::default());
        let mut r = rules();
        r.per_device = true;
        r.save(dir.path()).unwrap();
        assert_eq!(SaveRules::load(dir.path()), r);
    }
}
