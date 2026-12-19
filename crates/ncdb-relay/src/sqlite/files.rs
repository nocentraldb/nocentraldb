//! The SQLite backend's file stores (RFC 0007, "Stored files"; NOC-852),
//! in the tables `files`, `file_uploads`, `file_parts`, `file_tokens` and
//! `file_usage` (see the schema). The relay server serves the part and file
//! URLs itself, so this backend holds the parts' bytes: an upload's parts
//! stay as the committed file's, and a copy copies them.

use std::collections::BTreeMap;

use ncdb_core::ids::{MemberId, SpaceId};
use rusqlite::{Connection, OptionalExtension, params};

use super::{SqliteStore, array, failed, immediate, int, unsigned};
use crate::store::file::{
    Charge, FileStore, FileTokenUrls, FileUpload, HeldPart, PartUrl, Recorded, StoredFile,
};
use crate::store::{FileId, StoreError, Token};

fn stored(
    connection: &Connection,
    space: SpaceId,
    id: FileId,
) -> Result<Option<StoredFile>, StoreError> {
    let row: Option<(i64, Vec<u8>, i64)> = connection
        .query_row(
            "SELECT size, uploader, committed_at FROM files WHERE space = ?1 AND id = ?2",
            params![space.0, id.0],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(failed("stored file"))?;
    row.map(|(size, uploader, committed_at)| {
        Ok(StoredFile {
            size: unsigned(size),
            uploader: MemberId(array(uploader)?),
            committed_at: unsigned(committed_at),
        })
    })
    .transpose()
}

fn upload(
    connection: &Connection,
    space: SpaceId,
    id: FileId,
) -> Result<Option<FileUpload>, StoreError> {
    let row: Option<(Vec<u8>, i64, Vec<u8>, i64)> = connection
        .query_row(
            "SELECT member, size, hashes, began_at FROM file_uploads
             WHERE space = ?1 AND id = ?2",
            params![space.0, id.0],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(failed("file upload"))?;
    row.map(|(member, size, hashes, began_at)| {
        let hashes = hashes
            .chunks(32)
            .map(|hash| array(hash.to_vec()))
            .collect::<Result<_, _>>()?;
        Ok(FileUpload {
            member: MemberId(array(member)?),
            size: unsigned(size),
            hashes,
            began_at: unsigned(began_at),
        })
    })
    .transpose()
}

/// Records `file` in `space` and counts it, unless the store holds it or
/// the identity's count would pass its limit. Inside a write transaction.
fn record(
    tx: &Connection,
    space: SpaceId,
    id: FileId,
    file: StoredFile,
    charge: Charge,
) -> Result<Recorded, StoreError> {
    if stored(tx, space, id)?.is_some() {
        return Ok(Recorded::Held);
    }
    let used: i64 = tx
        .query_row(
            "SELECT bytes FROM file_usage WHERE identity = ?1",
            [charge.identity],
            |row| row.get(0),
        )
        .optional()
        .map_err(failed("file usage"))?
        .unwrap_or(0);
    let total = unsigned(used).saturating_add(file.size);
    if charge.limit.is_some_and(|limit| total > limit) {
        return Ok(Recorded::OverLimit);
    }
    tx.execute(
        "INSERT INTO files (space, id, size, uploader, committed_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            space.0,
            id.0,
            int(file.size),
            file.uploader.0,
            int(file.committed_at)
        ],
    )
    .map_err(failed("record file"))?;
    tx.execute(
        "DELETE FROM file_uploads WHERE space = ?1 AND id = ?2",
        params![space.0, id.0],
    )
    .map_err(failed("end upload"))?;
    tx.execute(
        "UPDATE spaces SET file_bytes = file_bytes + ?2 WHERE id = ?1",
        params![space.0, int(file.size)],
    )
    .map_err(failed("count space bytes"))?;
    tx.execute(
        "INSERT INTO file_usage (identity, bytes) VALUES (?1, ?2)
         ON CONFLICT (identity) DO UPDATE SET bytes = bytes + excluded.bytes",
        params![charge.identity, int(file.size)],
    )
    .map_err(failed("count identity bytes"))?;
    Ok(Recorded::Recorded)
}

impl FileStore for SqliteStore {
    async fn stored_file(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> Result<Option<StoredFile>, StoreError> {
        stored(&self.connection(), space, id)
    }

    async fn file_upload(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> Result<Option<FileUpload>, StoreError> {
        upload(&self.connection(), space, id)
    }

    async fn begin_file_upload(
        &self,
        space: SpaceId,
        id: FileId,
        new: FileUpload,
        stale: u64,
    ) -> Result<FileUpload, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        tx.execute(
            "DELETE FROM file_parts WHERE (space, id) IN
                 (SELECT space, id FROM file_uploads WHERE began_at <= ?1)",
            [int(stale)],
        )
        .map_err(failed("sweep file parts"))?;
        tx.execute(
            "DELETE FROM file_uploads WHERE began_at <= ?1",
            [int(stale)],
        )
        .map_err(failed("sweep file uploads"))?;
        tx.execute(
            "DELETE FROM file_tokens WHERE expires_at < ?1",
            [int(stale)],
        )
        .map_err(failed("sweep file tokens"))?;
        let hashes: Vec<u8> = new.hashes.iter().flatten().copied().collect();
        tx.execute(
            "INSERT OR IGNORE INTO file_uploads (space, id, member, size, hashes, began_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                space.0,
                id.0,
                new.member.0,
                int(new.size),
                hashes,
                int(new.began_at)
            ],
        )
        .map_err(failed("begin file upload"))?;
        let recorded = upload(&tx, space, id)?
            .ok_or_else(|| StoreError("begin file upload: no row".into()))?;
        tx.commit().map_err(failed("begin file upload"))?;
        Ok(recorded)
    }

    async fn take_over_file_upload(
        &self,
        space: SpaceId,
        id: FileId,
        from: &FileUpload,
        to: FileUpload,
    ) -> Result<FileUpload, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        if upload(&tx, space, id)?.as_ref() == Some(from) {
            let keys = params![space.0, id.0];
            tx.execute("DELETE FROM file_parts WHERE space = ?1 AND id = ?2", keys)
                .map_err(failed("take over upload"))?;
            tx.execute("DELETE FROM file_tokens WHERE space = ?1 AND id = ?2", keys)
                .map_err(failed("take over upload"))?;
            let hashes: Vec<u8> = to.hashes.iter().flatten().copied().collect();
            tx.execute(
                "UPDATE file_uploads SET member = ?3, size = ?4, hashes = ?5, began_at = ?6
                 WHERE space = ?1 AND id = ?2",
                params![
                    space.0,
                    id.0,
                    to.member.0,
                    int(to.size),
                    hashes,
                    int(to.began_at)
                ],
            )
            .map_err(failed("take over upload"))?;
        }
        let recorded =
            upload(&tx, space, id)?.ok_or_else(|| StoreError("take over upload: no row".into()))?;
        tx.commit().map_err(failed("take over upload"))?;
        Ok(recorded)
    }

    async fn held_parts(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> Result<BTreeMap<u64, HeldPart>, StoreError> {
        let connection = self.connection();
        let mut statement = connection
            .prepare(
                "SELECT n, hash, length(bytes), at FROM file_parts WHERE space = ?1 AND id = ?2",
            )
            .map_err(failed("held parts"))?;
        let rows = statement
            .query_map(params![space.0, id.0], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(failed("held parts"))?;
        let mut held = BTreeMap::new();
        for row in rows {
            let (n, hash, size, at) = row.map_err(failed("held parts"))?;
            let part = HeldPart {
                hash: array(hash)?,
                size: unsigned(size),
                at: unsigned(at),
            };
            held.insert(unsigned(n), part);
        }
        Ok(held)
    }

    async fn commit_file(
        &self,
        space: SpaceId,
        id: FileId,
        file: StoredFile,
        charge: Charge,
    ) -> Result<Recorded, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        let recorded = record(&tx, space, id, file, charge)?;
        tx.commit().map_err(failed("commit file"))?;
        Ok(recorded)
    }

    async fn copy_file(
        &self,
        from: SpaceId,
        to: SpaceId,
        id: FileId,
        file: StoredFile,
        charge: Charge,
    ) -> Result<Recorded, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        let recorded = record(&tx, to, id, file, charge)?;
        if recorded == Recorded::Recorded {
            tx.execute(
                "DELETE FROM file_parts WHERE space = ?1 AND id = ?2",
                params![to.0, id.0],
            )
            .map_err(failed("copy file"))?;
            tx.execute(
                "INSERT INTO file_parts (space, id, n, hash, at, bytes)
                 SELECT ?2, id, n, hash, at, bytes FROM file_parts
                 WHERE space = ?1 AND id = ?3",
                params![from.0, to.0, id.0],
            )
            .map_err(failed("copy file"))?;
        }
        tx.commit().map_err(failed("copy file"))?;
        Ok(recorded)
    }

    async fn file_usage(&self, identity: [u8; 32]) -> Result<u64, StoreError> {
        let used: Option<i64> = self
            .connection()
            .query_row(
                "SELECT bytes FROM file_usage WHERE identity = ?1",
                [identity],
                |row| row.get(0),
            )
            .optional()
            .map_err(failed("file usage"))?;
        Ok(used.map_or(0, unsigned))
    }

    async fn space_file_bytes(&self, space: SpaceId) -> Result<u64, StoreError> {
        let bytes: Option<i64> = self
            .connection()
            .query_row(
                "SELECT file_bytes FROM spaces WHERE id = ?1",
                [space.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(failed("space file bytes"))?;
        Ok(bytes.map_or(0, unsigned))
    }

    async fn grant_parts(
        &self,
        space: SpaceId,
        id: FileId,
        tokens: Vec<(Token, u64)>,
        expires_at: u64,
    ) -> Result<(), StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        for (token, n) in tokens {
            tx.execute(
                "INSERT INTO file_tokens (token, space, id, n, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![token.0, space.0, id.0, int(n), int(expires_at)],
            )
            .map_err(failed("grant parts"))?;
        }
        tx.commit().map_err(failed("grant parts"))
    }

    async fn grant_file(
        &self,
        token: Token,
        space: SpaceId,
        id: FileId,
        expires_at: u64,
    ) -> Result<(), StoreError> {
        self.connection()
            .execute(
                "INSERT INTO file_tokens (token, space, id, n, expires_at)
                 VALUES (?1, ?2, ?3, NULL, ?4)",
                params![token.0, space.0, id.0, int(expires_at)],
            )
            .map_err(failed("grant file"))?;
        Ok(())
    }
}

impl FileTokenUrls for SqliteStore {
    async fn part_url(&self, token: Token) -> Result<Option<PartUrl>, StoreError> {
        let row: Option<(Vec<u8>, Vec<u8>, i64, i64)> = self
            .connection()
            .query_row(
                "SELECT space, id, n, expires_at FROM file_tokens
                 WHERE token = ?1 AND n IS NOT NULL",
                [token.0],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(failed("part url"))?;
        row.map(|(space, id, n, expires_at)| {
            Ok(PartUrl {
                space: SpaceId(array(space)?),
                id: FileId(array(id)?),
                n: unsigned(n),
                expires_at: unsigned(expires_at),
            })
        })
        .transpose()
    }

    async fn put_part(
        &self,
        token: Token,
        url: PartUrl,
        hash: [u8; 32],
        at: u64,
        bytes: Vec<u8>,
    ) -> Result<bool, StoreError> {
        let mut connection = self.connection();
        let tx = immediate(&mut connection)?;
        let named: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM file_tokens WHERE token = ?1",
                [token.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(failed("put part"))?;
        if named.is_none() || upload(&tx, url.space, url.id)?.is_none() {
            return Ok(false);
        }
        tx.execute(
            "INSERT OR REPLACE INTO file_parts (space, id, n, hash, at, bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![url.space.0, url.id.0, int(url.n), hash, int(at), bytes],
        )
        .map_err(failed("put part"))?;
        tx.commit().map_err(failed("put part"))?;
        Ok(true)
    }

    async fn file_url(&self, token: Token) -> Result<Option<(SpaceId, FileId, u64)>, StoreError> {
        let row: Option<(Vec<u8>, Vec<u8>, i64)> = self
            .connection()
            .query_row(
                "SELECT space, id, expires_at FROM file_tokens WHERE token = ?1 AND n IS NULL",
                [token.0],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(failed("file url"))?;
        row.map(|(space, id, expires_at)| {
            Ok((
                SpaceId(array(space)?),
                FileId(array(id)?),
                unsigned(expires_at),
            ))
        })
        .transpose()
    }

    async fn read_file(
        &self,
        space: SpaceId,
        id: FileId,
        from: u64,
        to: u64,
    ) -> Result<Vec<u8>, StoreError> {
        let part = ncdb_core::sealed_file::PART as u64;
        let connection = self.connection();
        let mut bytes = Vec::with_capacity((to - from) as usize);
        for n in from / part..to.div_ceil(part) {
            let start = from.max(n * part) - n * part;
            let end = to.min((n + 1) * part) - n * part;
            let piece: Vec<u8> = connection
                .query_row(
                    "SELECT substr(bytes, ?4, ?5) FROM file_parts
                     WHERE space = ?1 AND id = ?2 AND n = ?3",
                    params![space.0, id.0, int(n), int(start + 1), int(end - start)],
                    |row| row.get(0),
                )
                .map_err(failed("read file"))?;
            bytes.extend(piece);
        }
        Ok(bytes)
    }
}
