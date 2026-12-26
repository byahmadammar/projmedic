use std::path::PathBuf;
use thiserror::Error;

/// Typed error enum for all `ProjMedic` core operations.
#[derive(Debug, Error)]
pub enum ProjMedicError {
    #[error("I/O error on '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Failed to decompress gzipped .prproj file '{path}': {source}")]
    GzipDecompress {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Project XML in '{path}' is not valid UTF-8: {source}")]
    InvalidUtf8 {
        path: PathBuf,
        #[source]
        source: std::string::FromUtf8Error,
    },

    #[error("XML parse error in '{path}' at byte {position}: {message}")]
    XmlParse {
        path: PathBuf,
        position: u64,
        message: String,
    },

    #[error(
        "File '{path}' does not appear to be an Adobe Premiere Pro project (<PremiereData> root missing)"
    )]
    NotPremiereProject { path: PathBuf },

    #[error(
        "Refusing to overwrite original project '{source_path}' (output '{output_path}' resolves to the same file)"
    )]
    UnsafeOutputPath {
        source_path: PathBuf,
        output_path: PathBuf,
    },

    #[error("Backup integrity check failed for '{backup_path}'")]
    BackupVerificationFailed { backup_path: PathBuf },

    #[error("XML patch conflict: {details}")]
    PatchConflict { details: String },

    #[error("Post-write verification failed for '{output_path}': {details}")]
    RepairVerificationFailed {
        output_path: PathBuf,
        details: String,
    },

    #[error("JSON error on '{path}': {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

pub type Result<T> = std::result::Result<T, ProjMedicError>;
