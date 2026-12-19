//! Native Bedrock LevelDB access for world persistence.
//!
//! The database stores opaque byte keys and values. Bedrock chunk, subchunk,
//! entity and metadata codecs remain in NexoraRust and are layered above this
//! backend. Writes use uncompressed native table blocks: this is valid LevelDB
//! encoding and avoids emitting zlib-wrapped blocks where Bedrock commonly
//! expects raw DEFLATE (compression tag 4).

use bedrock_leveldb::{CompressionPolicy, Db, OpenOptions, WriteBatch, WriteOptions};
use bytes::Bytes;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Errors returned by the world database backend.
#[derive(Debug)]
pub struct StorageError(String);

impl std::fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for StorageError {}

impl From<bedrock_leveldb::LevelDbError> for StorageError {
    fn from(error: bedrock_leveldb::LevelDbError) -> Self {
        Self(error.to_string())
    }
}

/// Thread-safe handle to one Bedrock-compatible LevelDB directory.
#[derive(Clone)]
pub struct BedrockDatabase {
    inner: Arc<Db>,
    path: PathBuf,
}

impl BedrockDatabase {
    /// Opens or creates the `db/` directory inside a Bedrock world folder.
    pub fn open_world(world_directory: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open(world_directory.as_ref().join("db"))
    }

    /// Opens or creates a native Bedrock LevelDB directory.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        let options = OpenOptions {
            compression_policy: CompressionPolicy::None,
            cache_size: 32 * 1024 * 1024,
            write_buffer_size: 4 * 1024 * 1024,
            ..OpenOptions::default()
        };
        let inner = Db::open(&path, options)?;
        Ok(Self {
            inner: Arc::new(inner),
            path,
        })
    }

    /// Returns the database directory.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads a raw Bedrock database value.
    pub fn get(&self, key: &[u8]) -> Result<Option<Bytes>, StorageError> {
        Ok(self.inner.get(key)?)
    }

    /// Writes a raw value. Set `sync` to wait for the WAL data to reach disk.
    pub fn put(&self, key: &[u8], value: &[u8], sync: bool) -> Result<(), StorageError> {
        self.inner.put(
            Bytes::copy_from_slice(key),
            Bytes::copy_from_slice(value),
            WriteOptions { sync },
        )?;
        Ok(())
    }

    /// Deletes a raw key.
    pub fn delete(&self, key: &[u8], sync: bool) -> Result<(), StorageError> {
        self.inner
            .delete(Bytes::copy_from_slice(key), WriteOptions { sync })?;
        Ok(())
    }

    /// Applies multiple key changes as one atomic LevelDB write batch.
    pub fn write_batch(&self, batch: WriteBatch, sync: bool) -> Result<(), StorageError> {
        self.inner.write(batch, WriteOptions { sync })?;
        Ok(())
    }

    /// Flushes the WAL overlay into a native LevelDB table.
    pub fn flush(&self) -> Result<(), StorageError> {
        self.inner.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_bedrock_key_values_across_reopen() {
        let directory = tempfile::tempdir().expect("temporary world directory");
        let db_path = directory.path().join("db");
        let key = b"\x01\x00\x00\x00\x02\x00\x00\x00v";
        {
            let database = BedrockDatabase::open(&db_path).expect("open database");
            database
                .put(key, b"chunk-version", true)
                .expect("write value");
            database.flush().expect("flush table");
            assert_eq!(
                database.get(key).expect("read value").as_deref(),
                Some(&b"chunk-version"[..])
            );
        }
        let reopened = BedrockDatabase::open(&db_path).expect("reopen database");
        assert_eq!(
            reopened.get(key).expect("read persisted value").as_deref(),
            Some(&b"chunk-version"[..])
        );
    }

    #[test]
    fn batch_updates_are_visible_atomically() {
        let directory = tempfile::tempdir().expect("temporary world directory");
        let database =
            BedrockDatabase::open(directory.path().join("db")).expect("open database");
        let mut batch = WriteBatch::new();
        batch.put(Bytes::from_static(b"first"), Bytes::from_static(b"one"));
        batch.put(Bytes::from_static(b"second"), Bytes::from_static(b"two"));
        database.write_batch(batch, true).expect("write batch");
        assert_eq!(
            database.get(b"first").expect("read first").as_deref(),
            Some(&b"one"[..])
        );
        assert_eq!(
            database.get(b"second").expect("read second").as_deref(),
            Some(&b"two"[..])
        );
    }
}
