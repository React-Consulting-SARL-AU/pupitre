use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

use contract::{BACKUP_MANIFEST_KEY, BackupLocation, BackupManifest, BackupPart, BackupSecrets, ErrorCode};
use core_modules::backup::{ID, addressable, storage_refused};
use i18n::t;
use modules::Context;
use sha2::{Digest, Sha256};

use crate::archive::{base, hex, join};
use crate::manifest::{ID_PATTERN, corrupt, read_manifest};
use crate::part::{download, measure, open_part};
use crate::retention::{ManifestError, fetch_manifest};
use crate::seal::{decode_key, recipient_of};
use crate::service::Service;

pub(crate) struct Opened {
    pub(crate) client: s3::Client,
    pub(crate) key: String,
    pub(crate) manifest: BackupManifest,
}

impl Service {
    pub fn inspect(&self, location: &BackupLocation, secrets: &BackupSecrets) -> modules::Result<BackupManifest> {
        self.options().engine.inspect(ID, |ctx| Ok(self.open(ctx, location, secrets)?.manifest))
    }

    pub(crate) fn open(&self, ctx: &Context, location: &BackupLocation, secrets: &BackupSecrets) -> modules::Result<Opened> {
        ctx.hide(&[&secrets.access_key_id, &secrets.secret_access_key, &secrets.private_key]);

        let key = location.key.trim_matches('/').to_string();
        if !ID_PATTERN.is_match(base(&key)) || key.contains("..") || !addressable(&location.endpoint, &location.bucket, &location.region) {
            return Err(protocol::Error::bad_request(t!("backup.location.invalid", &location.key))
                .with_fix(t!("backup.location.invalid.fix"))
                .into());
        }

        if location.sha256.is_empty() {
            return Err(protocol::Error::bad_request(t!("backup.location.digest", base(&key)))
                .with_fix(t!("backup.location.digest.fix"))
                .into());
        }

        let client = self.bucket(s3::Client {
            endpoint: location.endpoint.clone(),
            region: location.region.clone(),
            bucket: location.bucket.clone(),
            access_key_id: secrets.access_key_id.clone(),
            secret_access_key: secrets.secret_access_key.clone(),
            path_style: location.path_style,
            ..s3::Client::default()
        });

        let raw = match fetch_manifest(&client, &key) {
            Ok(raw) => raw,
            Err(error) if error.kind() == s3::Kind::NoKey => {
                return Err(protocol::Error::new(ErrorCode::BackupMissing, t!("backup.missing", &key))
                    .with_fix(t!("backup.missing.fix"))
                    .into());
            }
            Err(ManifestError::TooLarge) => return Err(corrupt(t!("backup.corrupt.manifest", ManifestError::TooLarge.to_string())).into()),
            Err(ManifestError::Bucket(error)) => return Err(storage_refused(&error).into()),
            Err(ManifestError::Read(error)) => return Err(storage_refused(&error).into()),
        };

        if hex(&Sha256::digest(&raw)) != location.sha256 {
            return Err(corrupt(t!("backup.corrupt.digest", BACKUP_MANIFEST_KEY)).into());
        }

        let manifest = read_manifest(&raw)?;

        if manifest.id != base(&key) {
            return Err(corrupt(t!("backup.corrupt.manifest", &manifest.id)).into());
        }

        Ok(Opened { client, key, manifest })
    }

    /// Checked against the manifest before it opens: a part sealed by anyone holding the public key never reaches a database.
    pub(crate) fn part(&self, backup: &Opened, part: &BackupPart, private: [u8; 32]) -> modules::Result<Fetched> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.paths().staging)?;

        let (file, path) = temporary(&self.paths().staging)?;
        let staged = Fetched { file, path, key: part.key.clone(), private };

        download(&backup.client, &backup.key, part, &mut &staged.file)?;

        Ok(staged)
    }
}

impl Opened {
    /// Checks the key opens this backup before any part is fetched.
    pub(crate) fn identity(&self, secrets: &BackupSecrets) -> modules::Result<[u8; 32]> {
        let Ok(private) = decode_key(&secrets.private_key) else {
            return Err(protocol::Error::bad_request(t!("backup.key.missing")).with_fix(t!("backup.key.missing.fix")).into());
        };

        if recipient_of(&private).ok().as_deref() != Some(self.manifest.recipient.as_str()) {
            return Err(protocol::Error::bad_request(t!("backup.key.wrong")).with_fix(t!("backup.key.wrong.fix")).into());
        }

        Ok(private)
    }
}

/// Still sealed on disk, so it opens as many times as a restore needs to read it; gone when dropped.
pub(crate) struct Fetched {
    file: File,
    path: String,
    key: String,
    private: [u8; 32],
}

impl Fetched {
    /// The first byte is read here, so a part that does not open is said to be corrupt before anything reads it.
    pub(crate) fn open(&self) -> modules::Result<Box<dyn Read + Send>> {
        let broken = |error: io::Error| -> modules::Error { corrupt(t!("backup.corrupt.part", &self.key, error.to_string())).into() };

        let mut sealed = self.file.try_clone()?;
        sealed.seek(SeekFrom::Start(0))?;

        let mut plain = open_part(sealed, &self.private).map_err(broken)?;
        let mut first = [0; 1];
        let read = plain.read(&mut first).map_err(broken)?;

        Ok(Box::new(Cursor::new(first[..read].to_vec()).chain(plain)))
    }

    /// Reading through also proves every sealed chunk and the gzip trailer whole.
    pub(crate) fn measure(&self) -> modules::Result<i64> {
        let mut sealed = self.file.try_clone()?;
        sealed.seek(SeekFrom::Start(0))?;

        Ok(measure(sealed, &self.private, &self.key)? as i64)
    }
}

impl Drop for Fetched {
    fn drop(&mut self) {
        self.private.fill(0);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// os.CreateTemp(dir, "part-*").
fn temporary(folder: &str) -> io::Result<(File, String)> {
    loop {
        let mut suffix = [0; 8];
        getrandom::fill(&mut suffix).map_err(io::Error::other)?;

        let path = join(&[folder, &format!("part-{}", hex(&suffix))]);

        match OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            outcome => return Ok((outcome?, path)),
        }
    }
}
