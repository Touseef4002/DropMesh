use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
};

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

pub const CHUNK: usize = 4 * 1024 * 1024;
const LIMIT: u64 = 1024 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub size: u64,
    pub digest: String,
}

impl Manifest {
    pub fn valid(&self) -> bool {
        self.size <= LIMIT
            && !self.name.is_empty()
            && self.name.len() <= 255
            && !self
                .name
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\'))
            && blake3::Hash::from_hex(&self.digest).is_ok()
    }
}

fn digest(file: &mut File) -> io::Result<String> {
    file.rewind()?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(file)?;
    Ok(hash.finalize().to_string())
}

pub struct Offer {
    pub manifest: Manifest,
    pub snapshot: NamedTempFile,
}

impl Offer {
    pub fn prepare(source: &Path, directory: &Path) -> io::Result<Self> {
        let input = File::open(source)?;
        if !input.metadata()?.is_file() || input.metadata()?.len() > LIMIT {
            return Err(io::Error::other("Offer a regular file up to 1 GiB"));
        }
        Self::from_reader(
            input,
            source.file_name().unwrap().to_string_lossy().into_owned(),
            directory,
        )
    }

    pub(crate) fn from_reader(
        input: impl Read,
        name: String,
        directory: &Path,
    ) -> io::Result<Self> {
        // Android document providers may stream without a known length or seek support.
        let mut snapshot = NamedTempFile::new_in(directory)?;
        let size = io::copy(&mut input.take(LIMIT + 1), &mut snapshot)?;
        if size > LIMIT {
            return Err(io::Error::other("File exceeds 1 GiB"));
        }
        let manifest = Manifest {
            name,
            size,
            digest: digest(snapshot.as_file_mut())?,
        };
        if !manifest.valid() {
            return Err(io::Error::other("Invalid offer name or size"));
        }
        Ok(Self { manifest, snapshot })
    }
}

pub struct Upload {
    pub manifest: Manifest,
    pub staged: NamedTempFile,
    pub offset: u64,
}

impl Upload {
    pub fn append(
        &mut self,
        offset: u64,
        expected: &str,
        bytes: &[u8],
    ) -> Result<bool, StatusCode> {
        let length = (self.manifest.size - self.offset).min(CHUNK as u64);
        if offset != self.offset || bytes.len() as u64 != length {
            return Err(StatusCode::CONFLICT);
        }
        if blake3::hash(bytes).to_hex().as_str() != expected {
            return Err(StatusCode::UNPROCESSABLE_ENTITY);
        }
        self.staged
            .write_all(bytes)
            .map_err(|_| StatusCode::INSUFFICIENT_STORAGE)?;
        self.offset += length;
        Ok(self.offset == self.manifest.size)
    }

    pub fn finish(mut self, destination: &Path) -> Result<(), StatusCode> {
        let file = self.staged.as_file_mut();
        file.sync_all()
            .map_err(|_| StatusCode::INSUFFICIENT_STORAGE)?;
        if digest(file).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)? != self.manifest.digest {
            return Err(StatusCode::UNPROCESSABLE_ENTITY);
        }
        // The host chooses the entire path. A peer's display name never becomes a path.
        self.staged
            .persist_noclobber(destination)
            .map_err(|e| match e.error.kind() {
                io::ErrorKind::AlreadyExists => StatusCode::CONFLICT,
                _ => StatusCode::INSUFFICIENT_STORAGE,
            })?;
        Ok(())
    }
}

pub fn byte_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    let last = size.checked_sub(1)?;
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    if start.is_empty() {
        let suffix = number(end)?;
        return (suffix > 0).then_some((size.saturating_sub(suffix), last));
    }
    let start = number(start)?;
    let end = if end.is_empty() {
        last
    } else {
        number(end)?.min(last)
    };
    (start <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(byte_range("bytes=0-0", 1), Some((0, 0)));
        assert_eq!(byte_range("bytes=-2", 5), Some((3, 4)));
        assert_eq!(byte_range("bytes=2-", 5), Some((2, 4)));
        assert_eq!(byte_range("bytes=2-99", 5), Some((2, 4)));
        assert_eq!(byte_range("bytes=0-", 0), None);
        for invalid in [
            "bytes=5-",
            "bytes=-0",
            "bytes=3-1",
            "bytes=1-2,3-4",
            "bytes=+1-",
        ] {
            assert_eq!(byte_range(invalid, 5), None);
        }
    }

    #[test]
    fn reads_a_non_seekable_source_without_trusting_its_display_name() {
        let dir = tempfile::tempdir().unwrap();
        let stream = b"first".as_slice().chain(b"second".as_slice());
        let offer = Offer::from_reader(stream, "notes.pdf".into(), dir.path()).unwrap();
        assert_eq!(offer.manifest.size, 11);
        assert_eq!(
            offer.manifest.digest,
            blake3::hash(b"firstsecond").to_string()
        );
        assert!(Offer::from_reader(io::empty(), "../bad".into(), dir.path()).is_err());
    }

    #[test]
    fn source_changes_cannot_change_offer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        std::fs::write(&path, b"old").unwrap();
        let offer = Offer::prepare(&path, dir.path()).unwrap();
        std::fs::write(path, b"new").unwrap();
        assert_eq!(std::fs::read(offer.snapshot.path()).unwrap(), b"old");
        assert_eq!(offer.manifest.digest, blake3::hash(b"old").to_string());
    }

    #[test]
    fn reject_corruption_and_preserve_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result");
        let hash = blake3::hash(b"abc").to_string();
        let new_upload = || Upload {
            manifest: Manifest {
                name: "abc".into(),
                size: 3,
                digest: hash.clone(),
            },
            staged: NamedTempFile::new_in(dir.path()).unwrap(),
            offset: 0,
        };
        let mut upload = new_upload();
        assert!(upload.append(1, &hash, b"abc").is_err());
        assert!(upload.append(0, &hash, b"bad").is_err());
        assert!(upload.append(0, &hash, b"abc").unwrap());
        upload.staged.write_all(b"!").unwrap();
        assert_eq!(upload.finish(&path), Err(StatusCode::UNPROCESSABLE_ENTITY));
        assert!(!path.exists());
        std::fs::write(&path, b"keep").unwrap();
        let mut upload = new_upload();
        upload.append(0, &hash, b"abc").unwrap();
        assert_eq!(upload.finish(&path), Err(StatusCode::CONFLICT));
        assert_eq!(std::fs::read(path).unwrap(), b"keep");
    }
}
