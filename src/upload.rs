use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::PathBuf,
};

use axum::http::StatusCode as Status;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use tempfile::TempPath;

use crate::{
    secret,
    transfer::{CHUNK, Manifest, digest},
};

#[derive(Serialize, serde::Deserialize)]
pub struct Plan {
    pub id: String,
    pub missing: Vec<u64>,
    pub expires: i64,
}

pub struct Upload {
    db: Connection,
    destination: PathBuf,
    active: Option<(String, Manifest)>,
}

fn storage(_: impl std::fmt::Debug) -> Status {
    Status::INSUFFICIENT_STORAGE
}

impl Upload {
    pub fn open(destination: PathBuf) -> io::Result<Self> {
        let mut path = destination.as_os_str().to_owned();
        path.push(".dropmesh.sqlite3");
        let existing = destination.try_exists()?;
        if existing && !std::path::Path::new(&path).try_exists()? {
            return Err(io::Error::other(
                "Output already exists without a DropMesh receipt",
            ));
        }
        let fresh = match File::create_new(&path) {
            Ok(_) => true,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(e),
        };
        let db = Connection::open(&path).map_err(io::Error::other)?;
        if !fresh
            && db
                .query_row("PRAGMA application_id", [], |row| row.get::<_, i64>(0))
                .map_err(io::Error::other)?
                != 0x444d3031
        {
            return Err(io::Error::other("Unrecognized DropMesh checkpoint file"));
        }
        // A second host must never write the same partial file.
        db.execute_batch("PRAGMA locking_mode=EXCLUSIVE;
            PRAGMA synchronous=FULL;
            PRAGMA secure_delete=ON;
            BEGIN EXCLUSIVE;
            PRAGMA application_id=0x444d3031;
            CREATE TABLE IF NOT EXISTS job(id TEXT PRIMARY KEY, name TEXT, size INTEGER, digest TEXT, expires INTEGER);
            CREATE TABLE IF NOT EXISTS chunks(offset INTEGER PRIMARY KEY, digest TEXT);
            CREATE TABLE IF NOT EXISTS receipt(slot INTEGER PRIMARY KEY, id TEXT, name_hash BLOB, size INTEGER, digest TEXT, expires INTEGER);
            COMMIT;").map_err(io::Error::other)?;
        let mut upload = Self {
            db,
            destination,
            active: None,
        };
        upload
            .expire()
            .map_err(|_| io::Error::other("Could not clean up expired upload"))?;
        if existing {
            upload.saved_id().map_err(|_| {
                io::Error::other("Output already exists without a current DropMesh receipt")
            })?;
        } else {
            upload
                .db
                .execute("DELETE FROM receipt", [])
                .map_err(io::Error::other)?;
        }
        Ok(upload)
    }

    fn part(&self, id: &str) -> Result<PathBuf, Status> {
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Status::INTERNAL_SERVER_ERROR);
        }
        Ok(self
            .destination
            .with_file_name(format!(".dropmesh-{id}.part")))
    }

    pub fn expire(&mut self) -> Result<(), Status> {
        self.db
            .execute("DELETE FROM receipt WHERE expires <= unixepoch()", [])
            .map_err(storage)?;
        let expired: bool = self
            .db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM job WHERE expires <= unixepoch())",
                [],
                |r| r.get(0),
            )
            .map_err(storage)?;
        if expired {
            self.clear()?;
        }
        Ok(())
    }

    pub fn clear(&mut self) -> Result<(), Status> {
        if let Some(id) = self
            .db
            .query_row("SELECT id FROM job", [], |r| r.get::<_, String>(0))
            .optional()
            .map_err(storage)?
        {
            match fs::remove_file(self.part(&id)?) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(storage(e)),
            }
        }
        self.active = None;
        let tx = self.db.transaction().map_err(storage)?;
        tx.execute_batch("DELETE FROM chunks; DELETE FROM job;")
            .map_err(storage)?;
        tx.commit().map_err(storage)
    }

    fn saved_id(&self) -> Result<String, Status> {
        let id: String = self
            .db
            .query_row(
                "SELECT id FROM receipt WHERE slot=1 AND expires > unixepoch()",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?
            .ok_or(Status::CONFLICT)?;
        if self.part(&id)?.try_exists().map_err(storage)? {
            return Err(Status::CONFLICT);
        }
        Ok(id)
    }

    pub fn confirm_saved(&mut self, manifest: &Manifest) -> Result<(), Status> {
        let id = self.saved_id()?;
        let matches: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM receipt WHERE id=? AND name_hash=? AND size=? AND digest=?)",
            params![id, blake3::hash(manifest.name.as_bytes()).as_bytes(), manifest.size as i64, manifest.digest],
            |r| r.get(0)
        ).map_err(storage)?;
        let meta = fs::symlink_metadata(&self.destination).map_err(|_| Status::CONFLICT)?;
        if !matches || !meta.is_file() || meta.len() != manifest.size {
            return Err(Status::CONFLICT);
        }
        let mut file = File::open(&self.destination).map_err(storage)?;
        if digest(&mut file).map_err(storage)? != manifest.digest {
            return Err(Status::CONFLICT);
        }
        // A crash after publication can leave the completed job in the checkpoint tables.
        self.clear()
    }

    pub fn authorized(&self, id: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|(current, _)| current == id)
    }

    pub fn begin(&mut self, manifest: Manifest) -> Result<Plan, Status> {
        self.expire()?;
        if self.destination.try_exists().map_err(storage)? {
            return Err(Status::CONFLICT);
        }
        let previous = self
            .db
            .query_row("SELECT id, name, size, digest FROM job", [], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Manifest {
                        name: r.get(1)?,
                        size: u64::from(r.get::<_, u32>(2)?),
                        digest: r.get(3)?,
                    },
                ))
            })
            .optional()
            .map_err(storage)?;
        let id = match previous {
            Some((id, saved)) if self.part(&id)?.try_exists().map_err(storage)? => {
                if saved != manifest {
                    return Err(Status::PRECONDITION_FAILED);
                }
                id
            }
            _ => {
                self.clear()?;
                self.db
                    .execute("DELETE FROM receipt", [])
                    .map_err(storage)?;
                let id = secret();
                let path = self.part(&id)?;
                // Register the path before creation so even a crash leaves a tracked partial.
                if path.try_exists().map_err(storage)? {
                    return Err(Status::CONFLICT);
                }
                self.db
                    .execute(
                        "INSERT INTO job VALUES (?, ?, ?, ?, unixepoch()+86400)",
                        params![id, manifest.name, manifest.size as i64, manifest.digest],
                    )
                    .map_err(storage)?;
                if let Err(e) = File::create_new(&path) {
                    self.db.execute("DELETE FROM job", []).map_err(storage)?;
                    return Err(storage(e));
                }
                id
            }
        };
        let mut file = File::open(self.part(&id)?).map_err(storage)?;
        let mut missing = Vec::new();
        let mut bytes = vec![0; CHUNK];
        for offset in (0..manifest.size.max(1)).step_by(CHUNK) {
            if let Some(hash) = self.recorded(offset)? {
                let slice = &mut bytes[..(manifest.size - offset).min(CHUNK as u64) as usize];
                file.seek(SeekFrom::Start(offset)).map_err(storage)?;
                if file.read_exact(slice).is_ok() && blake3::hash(slice).to_hex().as_str() == hash {
                    continue;
                }
                self.db
                    .execute("DELETE FROM chunks WHERE offset=?", [offset as i64])
                    .map_err(storage)?;
            }
            missing.push(offset);
        }
        drop(file);
        let expires = self.expires()?;
        self.active = Some((id.clone(), manifest));
        if missing.is_empty() {
            self.finish()?;
        }
        Ok(Plan {
            id,
            missing,
            expires,
        })
    }

    pub fn progress(&self) -> Result<(u64, u64), Status> {
        let size = self.active.as_ref().ok_or(Status::CONFLICT)?.1.size;
        let verified: u32 = self
            .db
            .query_row(
                "SELECT coalesce(sum(min(?, ? - offset)), 0) FROM chunks",
                params![CHUNK as i64, size as i64],
                |row| row.get(0),
            )
            .map_err(storage)?;
        Ok((u64::from(verified), size))
    }

    pub fn expires(&self) -> Result<i64, Status> {
        self.db
            .query_row("SELECT expires FROM job", [], |r| r.get(0))
            .map_err(storage)
    }

    fn recorded(&self, offset: u64) -> Result<Option<String>, Status> {
        self.db
            .query_row(
                "SELECT digest FROM chunks WHERE offset=?",
                [offset as i64],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)
    }

    pub fn append(
        &mut self,
        id: &str,
        offset: u64,
        expected: &str,
        bytes: &[u8],
    ) -> Result<bool, Status> {
        self.expire()?;
        if !self.authorized(id) {
            return Err(Status::FORBIDDEN);
        }
        let size = self.active.as_ref().unwrap().1.size;
        if !offset.is_multiple_of(CHUNK as u64)
            || offset >= size.max(1)
            || bytes.len() as u64 != (size - offset).min(CHUNK as u64)
        {
            return Err(Status::CONFLICT);
        }
        if blake3::hash(bytes).to_hex().as_str() != expected {
            return Err(Status::UNPROCESSABLE_ENTITY);
        }
        if let Some(hash) = self.recorded(offset)? {
            return if hash == expected {
                Ok(false)
            } else {
                Err(Status::CONFLICT)
            };
        }
        let mut file = OpenOptions::new()
            .write(true)
            .open(self.part(id)?)
            .map_err(storage)?;
        file.seek(SeekFrom::Start(offset)).map_err(storage)?;
        file.write_all(bytes).map_err(storage)?;
        file.sync_all().map_err(storage)?;
        drop(file);
        let tx = self.db.transaction().map_err(storage)?;
        tx.execute(
            "INSERT INTO chunks VALUES (?, ?)",
            params![offset as i64, expected],
        )
        .map_err(storage)?;
        tx.execute("UPDATE job SET expires=unixepoch()+86400", [])
            .map_err(storage)?;
        let count: u32 = tx
            .query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))
            .map_err(storage)?;
        tx.commit().map_err(storage)?;
        if u64::from(count) < size.max(1).div_ceil(CHUNK as u64) {
            return Ok(false);
        }
        self.finish()?;
        Ok(true)
    }

    fn finish(&mut self) -> Result<(), Status> {
        let (id, manifest) = self.active.as_ref().unwrap();
        let path = self.part(id)?;
        let mut file = File::open(&path).map_err(storage)?;
        if digest(&mut file).map_err(storage)? != manifest.digest {
            drop(file);
            self.clear()?;
            return Err(Status::UNPROCESSABLE_ENTITY);
        }
        drop(file);
        // Commit before the rename. A receipt is usable only once the staging path is gone.
        self.db
            .execute(
                "INSERT OR REPLACE INTO receipt VALUES (1, ?, ?, ?, ?, unixepoch()+86400)",
                params![
                    id,
                    blake3::hash(manifest.name.as_bytes()).as_bytes(),
                    manifest.size as i64,
                    manifest.digest
                ],
            )
            .map_err(storage)?;
        let mut staged = TempPath::try_from_path(path).map_err(storage)?;
        staged.disable_cleanup(true);
        if let Err(e) = staged.persist_noclobber(&self.destination) {
            self.db
                .execute("DELETE FROM receipt", [])
                .map_err(storage)?;
            return Err(match e.error.kind() {
                io::ErrorKind::AlreadyExists => Status::CONFLICT,
                _ => Status::INSUFFICIENT_STORAGE,
            });
        }
        self.clear()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(bytes: &[u8]) -> String {
        blake3::hash(bytes).to_string()
    }
    fn manifest(bytes: &[u8]) -> Manifest {
        Manifest {
            name: "notes.bin".into(),
            size: bytes.len() as u64,
            digest: hash(bytes),
        }
    }

    #[test]
    fn restart_rechecks_chunks_and_rejects_changed_sources() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result");
        let mut job = Upload::open(path.clone()).unwrap();
        let mut data = vec![42; 2 * CHUNK + 1];
        let id = job.begin(manifest(&data)).unwrap().id;
        let chunk = &data[..CHUNK];
        for offset in [0, 0, CHUNK as u64] {
            assert!(!job.append(&id, offset, &hash(chunk), chunk).unwrap());
        }
        let other = vec![0; CHUNK];
        assert_eq!(
            job.append(&id, 0, &hash(&other), &other),
            Err(Status::CONFLICT)
        );
        let part = job.part(&id).unwrap();
        drop(job);
        OpenOptions::new()
            .write(true)
            .open(part)
            .unwrap()
            .write_all(b"!")
            .unwrap();
        let mut job = Upload::open(path.clone()).unwrap();
        assert!(!job.authorized(&id));
        data[0] = 0;
        assert!(matches!(
            job.begin(manifest(&data)),
            Err(Status::PRECONDITION_FAILED)
        ));
        data[0] = 42;
        let plan = job.begin(manifest(&data)).unwrap();
        assert_eq!(plan.id, id);
        assert_eq!(plan.missing, [0, 2 * CHUNK as u64]);
        assert_eq!(job.progress().unwrap(), (CHUNK as u64, data.len() as u64));
        for offset in plan.missing {
            let bytes = &data[offset as usize..data.len().min(offset as usize + CHUNK)];
            assert_eq!(
                job.append(&id, offset, &hash(bytes), bytes).unwrap(),
                offset != 0
            );
        }
        assert_eq!(fs::read(path).unwrap(), data);
    }

    #[test]
    fn failed_checkpoint_does_not_leave_an_untracked_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut job = Upload::open(dir.path().join("result")).unwrap();
        job.db
            .execute_batch(
                "CREATE TRIGGER fail BEFORE INSERT ON job
            BEGIN SELECT RAISE(ABORT, 'simulated storage failure'); END;",
            )
            .unwrap();
        assert!(matches!(
            job.begin(manifest(b"abc")),
            Err(Status::INSUFFICIENT_STORAGE)
        ));
        assert!(!fs::read_dir(dir.path()).unwrap().any(|p| {
            p.unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "part")
        }));
    }

    #[test]
    fn cancel_and_expiry_remove_only_partial_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result");
        let mut job = Upload::open(path.clone()).unwrap();
        let first = job.begin(manifest(b"abc")).unwrap();
        job.clear().unwrap();
        assert!(!job.part(&first.id).unwrap().exists());
        let next = job.begin(manifest(b"new")).unwrap();
        assert_ne!(next.id, first.id);
        assert_eq!(
            job.append(&first.id, 0, &hash(b"new"), b"new"),
            Err(Status::FORBIDDEN)
        );
        job.db.execute("UPDATE job SET expires=0", []).unwrap();
        drop(job);
        let mut job = Upload::open(path.clone()).unwrap();
        assert!(!job.part(&next.id).unwrap().exists());
        let empty = job.begin(manifest(b"")).unwrap();
        assert!(job.append(&empty.id, 0, &hash(b""), b"").unwrap());
        assert_eq!(fs::metadata(path).unwrap().len(), 0);
    }

    #[test]
    fn reject_corruption_and_recover_unpublished_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result");
        let mut job = Upload::open(path.clone()).unwrap();
        let id = job.begin(manifest(b"abc")).unwrap().id;
        let digest = hash(b"abc");
        assert_eq!(job.append(&id, 1, &digest, b"abc"), Err(Status::CONFLICT));
        assert_eq!(
            job.append(&id, 0, &digest, b"bad"),
            Err(Status::UNPROCESSABLE_ENTITY)
        );
        assert_eq!(
            job.append(&id, 0, &hash(b"bad"), b"bad"),
            Err(Status::UNPROCESSABLE_ENTITY)
        );
        assert!(!path.exists());
        let id = job.begin(manifest(b"abc")).unwrap().id;
        fs::write(&path, b"keep").unwrap();
        assert_eq!(job.append(&id, 0, &digest, b"abc"), Err(Status::CONFLICT));
        assert_eq!(fs::read(&path).unwrap(), b"keep");
        drop(job);
        fs::remove_file(&path).unwrap();
        let mut job = Upload::open(path.clone()).unwrap();
        assert!(job.begin(manifest(b"abc")).unwrap().missing.is_empty());
        assert_eq!(fs::read(path).unwrap(), b"abc");
    }

    #[test]
    fn receipt_requires_the_original_offer_and_intact_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result");
        let mut job = Upload::open(path.clone()).unwrap();
        let id = job.begin(manifest(b"abc")).unwrap().id;
        assert!(job.append(&id, 0, &hash(b"abc"), b"abc").unwrap());
        assert!(!job.authorized(&id));
        job.confirm_saved(&manifest(b"abc")).unwrap();
        drop(job);
        let mut job = Upload::open(path.clone()).unwrap();
        job.confirm_saved(&manifest(b"abc")).unwrap();
        let mut other = manifest(b"abc");
        other.name = "other.bin".into();
        assert_eq!(job.confirm_saved(&other), Err(Status::CONFLICT));
        assert_eq!(job.confirm_saved(&manifest(b"def")), Err(Status::CONFLICT));
        fs::write(&path, b"def").unwrap();
        assert_eq!(job.confirm_saved(&manifest(b"abc")), Err(Status::CONFLICT));
        assert_eq!(job.confirm_saved(&manifest(b"def")), Err(Status::CONFLICT));
        job.db.execute("UPDATE receipt SET expires=0", []).unwrap();
        drop(job);
        assert!(Upload::open(path.clone()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"def");
    }

    #[test]
    fn receipt_needs_publication_even_after_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result");
        fs::write(&path, b"abc").unwrap();
        assert!(Upload::open(path.clone()).is_err());
        fs::remove_file(&path).unwrap();
        let mut job = Upload::open(path.clone()).unwrap();
        let id = job.begin(manifest(b"abc")).unwrap().id;
        let part = job.part(&id).unwrap();
        fs::write(&part, b"abc").unwrap();
        job.db
            .execute(
                "INSERT INTO receipt VALUES (1,?,?,3,?,unixepoch()+86400)",
                params![id, blake3::hash(b"notes.bin").as_bytes(), hash(b"abc")],
            )
            .unwrap();
        drop(job);
        fs::write(&path, b"abc").unwrap();
        assert!(Upload::open(path.clone()).is_err());
        fs::remove_file(&path).unwrap();
        fs::rename(part, &path).unwrap();
        let mut job = Upload::open(path.clone()).unwrap();
        job.confirm_saved(&manifest(b"abc")).unwrap();
        assert_eq!(
            job.db
                .query_row("SELECT COUNT(*) FROM job", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(fs::read(path).unwrap(), b"abc");
    }
}
