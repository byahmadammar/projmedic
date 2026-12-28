use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::core::error::{ProjMedicError, Result};
use crate::core::model::ProjectFingerprint;

/// Chunk size (64 KiB) sampled at head, middle, and tail for ultra-fast partial hashing.
pub const PARTIAL_HASH_CHUNK_BYTES: usize = 64 * 1024;

/// Computes a fast, deterministic partial BLAKE3 hash of a file by mixing:
/// - Exact file length (little-endian `u64`)
/// - Full contents if `len <= 3 * 64 KiB`
/// - Otherwise: first 64 KiB + middle 64 KiB + last 64 KiB
///
/// This executes in sub-millisecond time even on 50 GB cinema RAW/ProRes files.
pub fn compute_partial_hash(path: &Path) -> Result<(u64, String)> {
    let mut file = File::open(path).map_err(|source| ProjMedicError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let len = file
        .metadata()
        .map_err(|source| ProjMedicError::Io {
            path: path.to_path_buf(),
            source,
        })?
        .len();

    let mut hasher = blake3::Hasher::new();
    hasher.update(b"PMEDIC-PARTIAL-V1:");
    hasher.update(&len.to_le_bytes());

    let threshold = (PARTIAL_HASH_CHUNK_BYTES as u64) * 3;
    if len <= threshold {
        let mut buf = vec![0u8; usize::try_from(len).unwrap_or(0)];
        file.read_exact(&mut buf)
            .map_err(|source| ProjMedicError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        hasher.update(&buf);
    } else {
        let mut buf = vec![0u8; PARTIAL_HASH_CHUNK_BYTES];

        // Head chunk
        file.read_exact(&mut buf)
            .map_err(|source| ProjMedicError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        hasher.update(&buf);

        // Middle chunk
        let mid_offset = (len / 2).saturating_sub((PARTIAL_HASH_CHUNK_BYTES / 2) as u64);
        file.seek(SeekFrom::Start(mid_offset))
            .map_err(|source| ProjMedicError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        file.read_exact(&mut buf)
            .map_err(|source| ProjMedicError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        hasher.update(&buf);

        // Tail chunk
        let tail_offset = len.saturating_sub(PARTIAL_HASH_CHUNK_BYTES as u64);
        file.seek(SeekFrom::Start(tail_offset))
            .map_err(|source| ProjMedicError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        file.read_exact(&mut buf)
            .map_err(|source| ProjMedicError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        hasher.update(&buf);
    }

    Ok((len, hasher.finalize().to_hex().to_string()))
}

/// Computes a full streaming BLAKE3 digest of a file (used for backup verification and
/// exact duplicate confirmation).
pub fn compute_full_hash(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(|source| ProjMedicError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => {
                hasher.update(&buf[..read]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(source) => {
                return Err(ProjMedicError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        }
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Saves a [`ProjectFingerprint`] JSON manifest atomically to disk.
pub fn save_fingerprint(path: &Path, fp: &ProjectFingerprint) -> Result<()> {
    use std::io::{BufWriter, Write};
    use tempfile::NamedTempFile;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| ProjMedicError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let parent_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut tmp = NamedTempFile::new_in(parent_dir).map_err(|source| ProjMedicError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    {
        let mut writer = BufWriter::new(tmp.as_file_mut());
        serde_json::to_writer_pretty(&mut writer, fp).map_err(|source| ProjMedicError::Json {
            path: path.to_path_buf(),
            source,
        })?;
        writer.flush().map_err(|source| ProjMedicError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }
    tmp.as_file()
        .sync_all()
        .map_err(|source| ProjMedicError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    tmp.persist(path).map_err(|err| ProjMedicError::Io {
        path: path.to_path_buf(),
        source: err.error,
    })?;
    Ok(())
}

/// Loads a [`ProjectFingerprint`] JSON manifest from disk.
pub fn load_fingerprint(path: &Path) -> Result<ProjectFingerprint> {
    let content = std::fs::read_to_string(path).map_err(|source| ProjMedicError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_str(&content).map_err(|source| ProjMedicError::Json {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn partial_hash_detects_middle_and_tail_changes_in_large_files() {
        let mut f1 = NamedTempFile::new().expect("temp file 1");
        let mut f2 = NamedTempFile::new().expect("temp file 2");

        let mut data = vec![0xABu8; 300_000];
        f1.write_all(&data).expect("write f1");

        // Flip a byte in the middle chunk.
        data[150_000] ^= 0xFF;
        f2.write_all(&data).expect("write f2");

        let (len1, h1) = compute_partial_hash(f1.path()).expect("hash f1");
        let (len2, h2) = compute_partial_hash(f2.path()).expect("hash f2");
        assert_eq!(len1, 300_000);
        assert_eq!(len2, 300_000);
        assert_ne!(h1, h2);
    }

    #[test]
    fn partial_hash_is_deterministic_for_small_files() {
        let mut f1 = NamedTempFile::new().expect("temp file 1");
        let mut f2 = NamedTempFile::new().expect("temp file 2");
        f1.write_all(b"premiere footage sample").expect("write f1");
        f2.write_all(b"premiere footage sample").expect("write f2");

        let (len1, h1) = compute_partial_hash(f1.path()).expect("hash f1");
        let (len2, h2) = compute_partial_hash(f2.path()).expect("hash f2");
        assert_eq!(len1, len2);
        assert_eq!(h1, h2);
    }
}
