use std::{
    fs::File,
    io::{self, Read, Seek},
    path::Path,
};

use serde::{Deserialize, Serialize};

pub const CHUNK: usize = 4 * 1024 * 1024;
const LIMIT: u64 = 1024 * 1024 * 1024;

#[derive(Serialize, Deserialize, PartialEq)]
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

pub(crate) fn digest(file: &mut File) -> io::Result<String> {
    file.rewind()?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(file)?;
    Ok(hash.finalize().to_string())
}

pub struct Offer {
    pub manifest: Manifest,
    snapshot: File,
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
        let mut snapshot = tempfile::tempfile_in(directory)?;
        let size = io::copy(&mut input.take(LIMIT + 1), &mut snapshot)?;
        if size > LIMIT {
            return Err(io::Error::other("File exceeds 1 GiB"));
        }
        let manifest = Manifest {
            name,
            size,
            digest: digest(&mut snapshot)?,
        };
        if !manifest.valid() {
            return Err(io::Error::other("Invalid offer name or size"));
        }
        Ok(Self { manifest, snapshot })
    }

    pub(crate) fn chunk(&self, offset: u64) -> io::Result<Vec<u8>> {
        let size = self.manifest.size;
        if !offset.is_multiple_of(CHUNK as u64) || offset >= size.max(1) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let length = (size - offset).min(CHUNK as u64) as usize;
        let mut bytes = Vec::with_capacity(length);
        while bytes.len() < length {
            bytes.extend(self.read_at(offset + bytes.len() as u64, (length - bytes.len()) as u64)?);
        }
        Ok(bytes)
    }

    // Concurrent range requests share the anonymous file, never a seek cursor.
    pub(crate) fn read_at(&self, offset: u64, remaining: u64) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; remaining.min(256 * 1024) as usize];
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(&self.snapshot, &mut bytes, offset)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(&self.snapshot, &mut bytes, offset)?;
        if n == 0 && remaining != 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        bytes.truncate(n);
        Ok(bytes)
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
        assert_eq!(offer.read_at(0, 3).unwrap(), b"old");
        assert_eq!(offer.manifest.digest, blake3::hash(b"old").to_string());
    }
}
