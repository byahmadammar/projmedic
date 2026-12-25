use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Supported UI and report languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Ar,
}

impl Language {
    /// Returns `true` when the language flows right-to-left.
    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Ar)
    }

    /// Returns the BCP-47 language code (`en` or `ar`).
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ar => "ar",
        }
    }

    /// Returns the HTML `dir` attribute (`ltr` or `rtl`).
    pub const fn html_dir(self) -> &'static str {
        if self.is_rtl() { "rtl" } else { "ltr" }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl FromStr for Language {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "en" | "english" => Ok(Self::En),
            "ar" | "arabic" | "عربي" | "العربية" => Ok(Self::Ar),
            other => Err(format!("Unsupported language '{other}'. Use 'en' or 'ar'.")),
        }
    }
}

/// Exact byte range in the decompressed XML string for surgical path patching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathFieldSpan {
    /// Start byte offset of inner text (or of `<Tag/>` if `is_empty_element`).
    pub start: usize,
    /// End byte offset of inner text (or of `<Tag/>` if `is_empty_element`).
    pub end: usize,
    /// `true` if the tag was a self-closing empty element like `<FilePath/>`.
    pub is_empty_element: bool,
    /// Exact XML tag name (`ActualMediaFilePath`, `FilePath`, or `RelativePath`).
    pub tag_name: String,
}

/// A `<Media>` object extracted from an Adobe Premiere Pro `.prproj` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaItem {
    pub object_id: String,
    pub object_uid: Option<String>,
    pub title: Option<String>,
    pub actual_media_file_path: Option<String>,
    pub file_path: Option<String>,
    pub relative_path: Option<String>,
    #[serde(skip)]
    pub actual_path_span: Option<PathFieldSpan>,
    #[serde(skip)]
    pub file_path_span: Option<PathFieldSpan>,
    #[serde(skip)]
    pub relative_path_span: Option<PathFieldSpan>,
    pub expected_size: Option<u64>,
    pub expected_partial_hash: Option<String>,
    pub content_state: Option<String>,
    pub file_key: Option<String>,
    pub importer_id: Option<String>,
    pub is_proxy: bool,
    pub is_synthetic: bool,
    pub bin_paths: Vec<String>,
    pub used_in_sequences: Vec<String>,
}

impl MediaItem {
    /// Returns the most authoritative path stored in the project XML.
    pub fn primary_original_path(&self) -> Option<&str> {
        self.actual_media_file_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .or_else(|| self.file_path.as_deref().filter(|p| !p.trim().is_empty()))
            .or_else(|| {
                self.relative_path
                    .as_deref()
                    .filter(|p| !p.trim().is_empty())
            })
    }
}

/// A timeline `<Sequence>` discovered in the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequenceInfo {
    pub object_id: String,
    pub object_uid: Option<String>,
    pub name: String,
    pub referenced_media_ids: Vec<String>,
}

/// A project panel `<BinProjectItem>` folder discovered in the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinInfo {
    pub object_id: String,
    pub name: String,
    pub full_path: String,
    pub item_count: usize,
}

/// Parsed Adobe Premiere Pro `.prproj` project representation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PremiereProject {
    pub source_path: PathBuf,
    pub was_gzipped: bool,
    pub premiere_version: Option<String>,
    pub compressed_size_bytes: u64,
    pub xml_size_bytes: u64,
    pub media_items: Vec<MediaItem>,
    pub sequences: Vec<SequenceInfo>,
    pub bins: Vec<BinInfo>,
    pub scratch_paths: Vec<String>,
    #[serde(skip)]
    pub raw_xml: String,
}

/// Metadata for a candidate media file discovered on disk during search indexing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedFile {
    pub path: PathBuf,
    pub file_name: String,
    pub file_name_lower: String,
    pub stem_lower: String,
    pub extension_lower: String,
    pub size_bytes: u64,
    pub partial_hash: Option<String>,
}

/// Confidence tier for a smart relink suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchConfidence {
    Low,
    Medium,
    High,
    Exact,
}

impl MatchConfidence {
    /// Derives a confidence tier from a 0..=100 score and match signals.
    pub const fn from_score(score: u8, hash_matched: bool) -> Self {
        if hash_matched || score >= 90 {
            Self::Exact
        } else if score >= 70 {
            Self::High
        } else if score >= 45 {
            Self::Medium
        } else {
            Self::Low
        }
    }

    pub const fn label_en(self) -> &'static str {
        match self {
            Self::Exact => "Exact",
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
        }
    }

    pub const fn label_ar(self) -> &'static str {
        match self {
            Self::Exact => "تطابق تام",
            Self::High => "ثقة عالية",
            Self::Medium => "ثقة متوسطة",
            Self::Low => "ثقة منخفضة",
        }
    }
}

/// Individual matching signal that contributed to a relink suggestion's score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MatchReason {
    PartialHashMatch,
    ExactSizeMatch,
    ExactFilename,
    CaseInsensitiveFilename,
    NormalizedStemMatch,
    PathSuffixMatch { matched_segments: usize },
    CompatibleExtension,
    UniqueFilenameInSearch,
}

/// Ranked candidate path suggested for relinking an offline media item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelinkSuggestion {
    pub candidate_path: PathBuf,
    pub score: u8,
    pub confidence: MatchConfidence,
    pub size_bytes: u64,
    pub partial_hash: Option<String>,
    pub reasons: Vec<MatchReason>,
}

/// Resolution status of a project media item on the local machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum MediaStatus {
    Online {
        resolved_path: PathBuf,
        size_bytes: u64,
        partial_hash: Option<String>,
    },
    Offline,
    Synthetic,
}

/// Enriched media item after checking disk presence and running smart relink matching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalyzedMediaItem {
    pub object_id: String,
    pub title: Option<String>,
    pub original_path: String,
    pub file_name: String,
    pub is_proxy: bool,
    pub used_in_sequences: Vec<String>,
    pub bin_paths: Vec<String>,
    pub expected_size: Option<u64>,
    pub expected_partial_hash: Option<String>,
    pub status: MediaStatus,
    pub suggestions: Vec<RelinkSuggestion>,
}

impl AnalyzedMediaItem {
    pub const fn is_offline(&self) -> bool {
        matches!(self.status, MediaStatus::Offline)
    }

    pub const fn is_online(&self) -> bool {
        matches!(self.status, MediaStatus::Online { .. })
    }

    pub fn best_suggestion(&self) -> Option<&RelinkSuggestion> {
        self.suggestions.first()
    }
}

/// Classification of detected duplicate media groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateKind {
    /// Multiple `<Media>` references point to the exact same normalized file path.
    ExactPath,
    /// Distinct files on disk share identical size and partial + full BLAKE3 content hash.
    IdenticalContent,
    /// Distinct files share the same filename but differ in path/content.
    SameFilename,
}

/// One media entry belonging to a duplicate group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateEntry {
    pub object_id: String,
    pub title: Option<String>,
    pub path: String,
    pub is_online: bool,
    pub used_in_sequences: Vec<String>,
}

/// A group of duplicate or colliding media items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub kind: DuplicateKind,
    pub key: String,
    pub file_size_bytes: Option<u64>,
    pub reclaimable_bytes: u64,
    pub entries: Vec<DuplicateEntry>,
}

/// A media asset imported into the project that is not referenced by any sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnusedMediaItem {
    pub object_id: String,
    pub title: Option<String>,
    pub original_path: String,
    pub file_name: String,
    pub is_online: bool,
    pub size_bytes: Option<u64>,
    pub bin_paths: Vec<String>,
}

/// Category of Adobe Premiere Pro cache / preview files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheCategory {
    ConformedAudio,
    AudioPeaks,
    CacheDatabase,
    VideoPreviews,
    AudioPreviews,
    AutoSave,
    Other,
}

/// Aggregate file count and byte size for a single cache category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheCategorySummary {
    pub category: CacheCategory,
    pub file_count: usize,
    pub total_bytes: u64,
}

/// One scanned Adobe / project-local / custom cache directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheLocationSummary {
    pub label: String,
    pub path: PathBuf,
    pub exists: bool,
    pub file_count: usize,
    pub total_bytes: u64,
    pub is_project_local: bool,
}

/// Individual cache file entry (used for top-largest listing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheFileEntry {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub category: CacheCategory,
    pub matches_project_media: bool,
}

/// Complete Adobe Premiere Pro Media Cache inspection report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheReport {
    pub scanned_locations: Vec<CacheLocationSummary>,
    pub categories: Vec<CacheCategorySummary>,
    pub largest_files: Vec<CacheFileEntry>,
    pub total_files: usize,
    pub total_bytes: u64,
    pub project_matched_files: usize,
    pub project_matched_bytes: u64,
}

/// High-level project diagnostics counters and computed health score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub total_media: usize,
    pub online_media: usize,
    pub offline_media: usize,
    pub offline_with_suggestions: usize,
    pub offline_high_confidence: usize,
    pub synthetic_media: usize,
    pub duplicate_groups: usize,
    pub duplicate_entries: usize,
    pub duplicate_reclaimable_bytes: u64,
    pub unused_media: usize,
    pub unused_online_bytes: u64,
    pub sequence_count: usize,
    pub bin_count: usize,
    pub total_online_bytes: u64,
    pub health_score: u8,
}

/// Complete diagnostics report for a `.prproj` inspection run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisReport {
    pub generated_at: DateTime<Utc>,
    pub project_path: PathBuf,
    pub premiere_version: Option<String>,
    pub was_gzipped: bool,
    pub compressed_size_bytes: u64,
    pub xml_size_bytes: u64,
    pub search_dirs: Vec<PathBuf>,
    pub indexed_candidate_count: usize,
    pub summary: ProjectSummary,
    pub sequences: Vec<SequenceInfo>,
    pub media: Vec<AnalyzedMediaItem>,
    pub missing_media: Vec<AnalyzedMediaItem>,
    pub duplicates: Vec<DuplicateGroup>,
    pub unused_media: Vec<UnusedMediaItem>,
    pub cache: Option<CacheReport>,
}

/// One approved media relink operation to patch into the repaired `.prproj` copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelinkAction {
    pub object_id: String,
    pub original_path: String,
    pub new_path: PathBuf,
    pub confidence: MatchConfidence,
    pub reasons: Vec<MatchReason>,
}

/// Non-destructive repair execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairPlan {
    pub source_path: PathBuf,
    pub output_path: PathBuf,
    pub backup_path: PathBuf,
    pub preserve_gzip: bool,
    pub dry_run: bool,
    pub actions: Vec<RelinkAction>,
}

/// Verified outcome of a safe `.prproj` repair run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairOutcome {
    pub source_path: PathBuf,
    pub output_path: PathBuf,
    pub backup_path: Option<PathBuf>,
    pub backup_blake3: Option<String>,
    pub output_blake3: Option<String>,
    pub applied_actions: Vec<RelinkAction>,
    pub xml_tags_updated: usize,
    pub verified_ok: bool,
    pub dry_run: bool,
}

/// Sidecar fingerprint entry storing size and partial BLAKE3 hash for offline relinking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FingerprintEntry {
    pub object_id: String,
    pub original_path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub partial_hash: String,
}

/// Reusable sidecar fingerprint manifest created from a healthy project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFingerprint {
    pub schema_version: u32,
    pub created_at: DateTime<Utc>,
    pub project_name: String,
    pub entries: Vec<FingerprintEntry>,
}
