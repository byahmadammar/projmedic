use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use quick_xml::Reader;
use quick_xml::escape::unescape;
use quick_xml::events::{BytesStart, Event};

use crate::core::error::{ProjMedicError, Result};
use crate::core::model::{BinInfo, MediaItem, PathFieldSpan, PremiereProject, SequenceInfo};

const GZIP_MAGIC: [u8; 2] = [0x1F, 0x8B];

#[derive(Debug, Default)]
struct GraphNode {
    tag: String,
    object_id: String,
    object_uid: Option<String>,
    name: Option<String>,
    refs: Vec<String>,
    urefs: Vec<String>,
    /// Direct child bin/item refs for reconstructing Project Panel bin paths.
    bin_item_refs: Vec<String>,
}

#[derive(Debug)]
struct ActivePathCapture {
    tag_name: String,
    inner_start: usize,
    text_buf: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextFieldTarget {
    Title,
    FileKey,
    ContentState,
    ImporterId,
    IsSynthetic,
    IsProxy,
    ExpectedSize,
    ExpectedPartialHash,
    NodeName,
    ScratchPath,
}

/// Upper safety ceiling on decompressed `.prproj` XML size (512 MiB) to guard against gzip bombs.
const MAX_PRPROJ_XML_BYTES: usize = 512 * 1024 * 1024;
/// Upper safety ceiling on XML element nesting depth to guard against pathological nesting bombs.
const MAX_XML_DEPTH: usize = 2048;

/// Loads and parses an Adobe Premiere Pro `.prproj` file (either gzipped or plain UTF-8 XML).
pub fn load_project(path: &Path) -> Result<PremiereProject> {
    use std::io::{BufRead, BufReader};

    let file = fs::File::open(path).map_err(|source| ProjMedicError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let compressed_size_bytes = file
        .metadata()
        .map_err(|source| ProjMedicError::Io {
            path: path.to_path_buf(),
            source,
        })?
        .len();

    let mut reader = BufReader::new(file);
    let head = reader.fill_buf().map_err(|source| ProjMedicError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let is_gzipped = head.len() >= 2 && head[..2] == GZIP_MAGIC;

    let limit = (MAX_PRPROJ_XML_BYTES as u64) + 1;
    let xml_bytes = if is_gzipped {
        let mut out = Vec::new();
        GzDecoder::new(reader)
            .take(limit)
            .read_to_end(&mut out)
            .map_err(|source| ProjMedicError::GzipDecompress {
                path: path.to_path_buf(),
                source,
            })?;
        if out.len() > MAX_PRPROJ_XML_BYTES {
            return Err(ProjMedicError::GzipDecompress {
                path: path.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "decompressed .prproj XML exceeds safety limit of {} MiB",
                        MAX_PRPROJ_XML_BYTES / (1024 * 1024)
                    ),
                ),
            });
        }
        out
    } else {
        let initial_cap = usize::try_from(compressed_size_bytes)
            .unwrap_or(0)
            .min(MAX_PRPROJ_XML_BYTES);
        let mut out = Vec::with_capacity(initial_cap);
        reader
            .take(limit)
            .read_to_end(&mut out)
            .map_err(|source| ProjMedicError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        if out.len() > MAX_PRPROJ_XML_BYTES {
            return Err(ProjMedicError::Io {
                path: path.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "project XML exceeds safety limit of {} MiB",
                        MAX_PRPROJ_XML_BYTES / (1024 * 1024)
                    ),
                ),
            });
        }
        out
    };

    let raw_xml = String::from_utf8(xml_bytes).map_err(|source| ProjMedicError::InvalidUtf8 {
        path: path.to_path_buf(),
        source,
    })?;

    parse_project_xml(path, raw_xml, is_gzipped, compressed_size_bytes)
}

/// Parses raw UTF-8 Premiere Pro XML into a structured [`PremiereProject`] with exact
/// byte-span locations for surgical non-destructive repair.
pub fn parse_project_xml(
    source_path: &Path,
    raw_xml: String,
    was_gzipped: bool,
    compressed_size_bytes: u64,
) -> Result<PremiereProject> {
    let xml_size_bytes = raw_xml.len() as u64;
    let mut reader = Reader::from_str(&raw_xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut found_premiere_root = false;
    let mut premiere_data_version: Option<String> = None;
    let mut project_version: Option<String> = None;

    let mut nodes: Vec<GraphNode> = Vec::new();
    let mut media_items: Vec<MediaItem> = Vec::new();
    let mut media_index_by_id: HashMap<String, usize> = HashMap::new();
    let mut proxy_media_refs: HashSet<String> = HashSet::new();
    let mut proxy_media_uids: HashSet<String> = HashSet::new();
    let mut scratch_paths_set: BTreeSet<String> = BTreeSet::new();

    // Stacks tracking nested XML state.
    let mut depth: usize = 0;
    let mut active_node_stack: Vec<(usize, usize)> = Vec::new(); // (depth, node_idx)
    let mut active_media_stack: Vec<(usize, usize)> = Vec::new(); // (depth, media_idx)
    let mut active_path_capture: Option<(usize, usize, ActivePathCapture)> = None; // (depth, media_idx, capture)
    let mut active_text_target: Option<(usize, TextFieldTarget, String)> = None;
    let mut in_bin_items_depth: Option<usize> = None;
    let mut synthetic_media_counter: usize = 0;

    loop {
        let event_start = reader.buffer_position() as usize;
        let event = match reader.read_event() {
            Ok(ev) => ev,
            Err(err) => {
                return Err(ProjMedicError::XmlParse {
                    path: source_path.to_path_buf(),
                    position: reader.error_position(),
                    message: err.to_string(),
                });
            }
        };
        let event_end = reader.buffer_position() as usize;

        match event {
            Event::Start(ref e) => {
                depth += 1;
                if depth > MAX_XML_DEPTH {
                    return Err(ProjMedicError::XmlParse {
                        path: source_path.to_path_buf(),
                        position: reader.buffer_position(),
                        message: format!(
                            "XML nesting depth exceeds safety limit ({MAX_XML_DEPTH})"
                        ),
                    });
                }
                let tag_name = e.name().as_ref().to_owned();

                if tag_name == "PremiereData" {
                    found_premiere_root = true;
                    premiere_data_version = attr_value(e, "Version");
                } else if tag_name == "Project" && project_version.is_none() {
                    project_version = attr_value(e, "Version");
                }

                // Track outgoing ObjectRef / ObjectURef on any element inside an active object node.
                if let Some(&(_, owner_idx)) = active_node_stack.last() {
                    record_element_refs(
                        e,
                        &tag_name,
                        &mut nodes[owner_idx],
                        in_bin_items_depth.is_some(),
                        &mut proxy_media_refs,
                        &mut proxy_media_uids,
                    );
                }

                // Register object nodes with ObjectID or ObjectUID (typically top-level children of PremiereData).
                let obj_id = attr_value(e, "ObjectID");
                let xml_uid = attr_value(e, "ObjectUID");
                if obj_id.is_some() || xml_uid.is_some() {
                    let effective_id = obj_id.clone().unwrap_or_else(|| {
                        xml_uid.clone().unwrap_or_else(|| {
                            synthetic_media_counter += 1;
                            format!("anon-{synthetic_media_counter}")
                        })
                    });
                    let node_idx = nodes.len();
                    nodes.push(GraphNode {
                        tag: tag_name.clone(),
                        object_id: effective_id.clone(),
                        object_uid: xml_uid.clone(),
                        ..GraphNode::default()
                    });
                    active_node_stack.push((depth, node_idx));

                    if tag_name == "Media" {
                        let media_idx = media_items.len();
                        let class_id = attr_value(e, "ClassID");
                        media_items.push(MediaItem {
                            object_id: effective_id.clone(),
                            object_uid: xml_uid,
                            title: None,
                            actual_media_file_path: None,
                            file_path: None,
                            relative_path: None,
                            actual_path_span: None,
                            file_path_span: None,
                            relative_path_span: None,
                            expected_size: attr_value(e, "FileSize")
                                .and_then(|v| v.trim().parse::<u64>().ok()),
                            expected_partial_hash: attr_value(e, "PartialHash"),
                            content_state: None,
                            file_key: None,
                            importer_id: class_id,
                            is_proxy: false,
                            is_synthetic: false,
                            bin_paths: Vec::new(),
                            used_in_sequences: Vec::new(),
                        });
                        media_index_by_id.insert(effective_id, media_idx);
                        active_media_stack.push((depth, media_idx));
                    }
                } else if tag_name == "Media" {
                    // Fallback: `<Media>` without ObjectID/ObjectUID.
                    synthetic_media_counter += 1;
                    let fallback_id = format!("media-{synthetic_media_counter}");
                    let media_idx = media_items.len();
                    media_items.push(MediaItem {
                        object_id: fallback_id.clone(),
                        object_uid: None,
                        title: None,
                        actual_media_file_path: None,
                        file_path: None,
                        relative_path: None,
                        actual_path_span: None,
                        file_path_span: None,
                        relative_path_span: None,
                        expected_size: None,
                        expected_partial_hash: None,
                        content_state: None,
                        file_key: None,
                        importer_id: attr_value(e, "ClassID"),
                        is_proxy: false,
                        is_synthetic: false,
                        bin_paths: Vec::new(),
                        used_in_sequences: Vec::new(),
                    });
                    media_index_by_id.insert(fallback_id, media_idx);
                    active_media_stack.push((depth, media_idx));
                }

                // Track `<Items>` inside `<BinProjectItem>` / `<RootProjectItem>` for bin hierarchy.
                if tag_name == "Items"
                    && let Some(&(_, owner_idx)) = active_node_stack.last()
                    && matches!(
                        nodes[owner_idx].tag.as_str(),
                        "BinProjectItem" | "RootProjectItem"
                    )
                {
                    in_bin_items_depth = Some(depth);
                }

                // Capture direct-child path fields inside `<Media>` with exact byte spans so
                // nested effect/LUT `<FilePath>` elements are never mis-targeted.
                if let Some(&(media_depth, media_idx)) = active_media_stack.last() {
                    if depth == media_depth + 1
                        && matches!(
                            tag_name.as_str(),
                            "ActualMediaFilePath" | "FilePath" | "RelativePath"
                        )
                    {
                        active_path_capture = Some((
                            depth,
                            media_idx,
                            ActivePathCapture {
                                tag_name: tag_name.clone(),
                                inner_start: event_end,
                                text_buf: String::new(),
                            },
                        ));
                    } else if let Some(target) = media_text_field_target(&tag_name) {
                        active_text_target = Some((depth, target, String::new()));
                    }
                } else if is_scratch_path_tag(&tag_name) {
                    active_text_target = Some((depth, TextFieldTarget::ScratchPath, String::new()));
                } else if tag_name == "Name"
                    && let Some(&(_, owner_idx)) = active_node_stack.last()
                    && nodes[owner_idx].name.is_none()
                    && matches!(
                        nodes[owner_idx].tag.as_str(),
                        "Sequence"
                            | "BinProjectItem"
                            | "RootProjectItem"
                            | "ClipProjectItem"
                            | "MasterClip"
                    )
                {
                    active_text_target = Some((depth, TextFieldTarget::NodeName, String::new()));
                }
            }
            Event::Empty(ref e) => {
                let tag_name = e.name().as_ref().to_owned();

                if tag_name == "PremiereData" {
                    found_premiere_root = true;
                }

                if let Some(&(_, owner_idx)) = active_node_stack.last() {
                    record_element_refs(
                        e,
                        &tag_name,
                        &mut nodes[owner_idx],
                        in_bin_items_depth.is_some(),
                        &mut proxy_media_refs,
                        &mut proxy_media_uids,
                    );
                }

                // Self-closing direct-child path tag like `<RelativePath/>` or `<FilePath/>`
                // inside `<Media>` (`Event::Empty` does not increment `depth`, so direct children
                // sit at `depth == media_depth`).
                if let Some(&(media_depth, media_idx)) = active_media_stack.last()
                    && depth == media_depth
                    && matches!(
                        tag_name.as_str(),
                        "ActualMediaFilePath" | "FilePath" | "RelativePath"
                    )
                {
                    let span = PathFieldSpan {
                        start: event_start,
                        end: event_end,
                        is_empty_element: true,
                        tag_name: tag_name.clone(),
                    };
                    assign_media_path_field(
                        &mut media_items[media_idx],
                        &tag_name,
                        String::new(),
                        span,
                    );
                }
            }
            Event::Text(ref t) => {
                let raw_text = t.as_ref();
                let decoded = unescape(raw_text)
                    .map_or_else(|_| raw_text.to_owned(), std::borrow::Cow::into_owned);
                if let Some((_, _, ref mut cap)) = active_path_capture {
                    cap.text_buf.push_str(&decoded);
                } else if let Some((_, _, ref mut buf)) = active_text_target {
                    buf.push_str(&decoded);
                }
            }
            Event::CData(ref c) => {
                let decoded = c.as_ref();
                if let Some((_, _, ref mut cap)) = active_path_capture {
                    cap.text_buf.push_str(decoded);
                } else if let Some((_, _, ref mut buf)) = active_text_target {
                    buf.push_str(decoded);
                }
            }
            Event::GeneralRef(ref r) => {
                let resolved = if let Ok(Some(ch)) = r.resolve_char_ref() {
                    ch.to_string()
                } else if let Some(ent) = quick_xml::escape::resolve_xml_entity(r.as_ref()) {
                    ent.to_owned()
                } else {
                    format!("&{};", r.as_ref())
                };
                if let Some((_, _, ref mut cap)) = active_path_capture {
                    cap.text_buf.push_str(&resolved);
                } else if let Some((_, _, ref mut buf)) = active_text_target {
                    buf.push_str(&resolved);
                }
            }
            Event::End(_) => {
                if let Some((cap_depth, media_idx, cap)) = active_path_capture.take() {
                    if cap_depth == depth {
                        let span = PathFieldSpan {
                            start: cap.inner_start,
                            end: event_start,
                            is_empty_element: false,
                            tag_name: cap.tag_name.clone(),
                        };
                        assign_media_path_field(
                            &mut media_items[media_idx],
                            &cap.tag_name,
                            cap.text_buf,
                            span,
                        );
                    } else {
                        active_path_capture = Some((cap_depth, media_idx, cap));
                    }
                }

                if let Some((t_depth, target, buf)) = active_text_target.take() {
                    if t_depth == depth {
                        let trimmed = buf.trim().to_owned();
                        if !trimmed.is_empty() {
                            match target {
                                TextFieldTarget::ScratchPath => {
                                    scratch_paths_set.insert(trimmed);
                                }
                                TextFieldTarget::NodeName => {
                                    if let Some(&(_, owner_idx)) = active_node_stack.last()
                                        && nodes[owner_idx].name.is_none()
                                    {
                                        nodes[owner_idx].name = Some(trimmed);
                                    }
                                }
                                media_target => {
                                    if let Some(&(_, media_idx)) = active_media_stack.last() {
                                        apply_media_text_field(
                                            &mut media_items[media_idx],
                                            media_target,
                                            trimmed,
                                        );
                                    }
                                }
                            }
                        }
                    } else {
                        active_text_target = Some((t_depth, target, buf));
                    }
                }

                if in_bin_items_depth == Some(depth) {
                    in_bin_items_depth = None;
                }
                if active_media_stack.last().is_some_and(|&(d, _)| d == depth) {
                    active_media_stack.pop();
                }
                if active_node_stack.last().is_some_and(|&(d, _)| d == depth) {
                    active_node_stack.pop();
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if depth != 0 {
        return Err(ProjMedicError::XmlParse {
            path: source_path.to_path_buf(),
            position: reader.buffer_position(),
            message: format!("unexpected end of file with {depth} unclosed XML element(s)"),
        });
    }

    if !found_premiere_root {
        return Err(ProjMedicError::NotPremiereProject {
            path: source_path.to_path_buf(),
        });
    }

    // Mark proxy & synthetic flags on MediaItems.
    for item in &mut media_items {
        if proxy_media_refs.contains(&item.object_id)
            || item
                .object_uid
                .as_ref()
                .is_some_and(|u| proxy_media_uids.contains(u))
        {
            item.is_proxy = true;
        }
        if is_synthetic_media(item) {
            item.is_synthetic = true;
        }
    }

    // Build ObjectID / ObjectUID lookup tables for graph traversal.
    let mut id_to_node_idx: HashMap<&str, usize> = HashMap::with_capacity(nodes.len());
    let mut uid_to_node_idx: HashMap<&str, usize> = HashMap::new();
    for (idx, node) in nodes.iter().enumerate() {
        id_to_node_idx.insert(node.object_id.as_str(), idx);
        if let Some(uid) = node.object_uid.as_deref() {
            uid_to_node_idx.insert(uid, idx);
        }
    }

    // 1. Sequence -> Media reachability (BFS through tracks, track items, subclips, clips,
    //    media sources, nested sequences; explicitly excludes bin containers).
    let mut sequences: Vec<SequenceInfo> = Vec::new();
    let mut media_sequences: HashMap<String, BTreeSet<String>> = HashMap::new();

    for (seq_idx, node) in nodes.iter().enumerate() {
        if node.tag != "Sequence" {
            continue;
        }
        let seq_name = node
            .name
            .clone()
            .unwrap_or_else(|| format!("Sequence #{}", node.object_id));

        let mut visited: HashSet<usize> = HashSet::new();
        let mut queue: VecDeque<usize> = VecDeque::new();
        visited.insert(seq_idx);
        queue.push_back(seq_idx);

        let mut referenced_media: BTreeSet<String> = BTreeSet::new();

        while let Some(cur_idx) = queue.pop_front() {
            let cur = &nodes[cur_idx];
            if cur.tag == "Media" {
                referenced_media.insert(cur.object_id.clone());
            }
            for target_idx in resolve_node_neighbors(cur, &id_to_node_idx, &uid_to_node_idx) {
                if visited.contains(&target_idx) {
                    continue;
                }
                let target_tag = nodes[target_idx].tag.as_str();
                if matches!(target_tag, "BinProjectItem" | "RootProjectItem" | "Project") {
                    continue;
                }
                visited.insert(target_idx);
                queue.push_back(target_idx);
            }
        }

        for media_id in &referenced_media {
            media_sequences
                .entry(media_id.clone())
                .or_default()
                .insert(seq_name.clone());
        }

        sequences.push(SequenceInfo {
            object_id: node.object_id.clone(),
            object_uid: node.object_uid.clone(),
            name: seq_name,
            referenced_media_ids: referenced_media.into_iter().collect(),
        });
    }

    // 2. Bin hierarchy traversal (`RootProjectItem` / `BinProjectItem` -> child bins & clips -> Media).
    let (bins, media_bins, media_clip_names) =
        resolve_bin_hierarchy(&nodes, &id_to_node_idx, &uid_to_node_idx);

    for item in &mut media_items {
        if let Some(seqs) = media_sequences.get(&item.object_id) {
            item.used_in_sequences = seqs.iter().cloned().collect();
        }
        if let Some(bpaths) = media_bins.get(&item.object_id) {
            item.bin_paths = bpaths.iter().cloned().collect();
        }
        if item.title.is_none()
            && let Some(clip_name) = media_clip_names.get(&item.object_id)
        {
            item.title = Some(clip_name.clone());
        }
    }

    let premiere_version = match (premiere_data_version, project_version) {
        (Some(d), Some(p)) => Some(format!("PremiereData v{d} / Project v{p}")),
        (Some(d), None) => Some(format!("PremiereData v{d}")),
        (None, Some(p)) => Some(format!("Project v{p}")),
        (None, None) => None,
    };

    Ok(PremiereProject {
        source_path: source_path.to_path_buf(),
        was_gzipped,
        premiere_version,
        compressed_size_bytes,
        xml_size_bytes,
        media_items,
        sequences,
        bins,
        scratch_paths: scratch_paths_set.into_iter().collect(),
        raw_xml,
    })
}

fn attr_value(e: &BytesStart<'_>, key: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == key {
            let decoded = unescape(attr.value.as_ref()).map_or_else(
                |_| attr.value.as_ref().to_owned(),
                std::borrow::Cow::into_owned,
            );
            return Some(decoded);
        }
    }
    None
}

fn record_element_refs(
    e: &BytesStart<'_>,
    tag_name: &str,
    owner: &mut GraphNode,
    in_bin_items: bool,
    proxy_media_refs: &mut HashSet<String>,
    proxy_media_uids: &mut HashSet<String>,
) {
    if let Some(r) = attr_value(e, "ObjectRef") {
        if tag_name == "ProxyMedia" {
            proxy_media_refs.insert(r.clone());
        }
        if in_bin_items && tag_name == "Item" {
            owner.bin_item_refs.push(r.clone());
        }
        owner.refs.push(r);
    }
    if let Some(u) = attr_value(e, "ObjectURef") {
        if tag_name == "ProxyMedia" {
            proxy_media_uids.insert(u.clone());
        }
        if in_bin_items && tag_name == "Item" {
            owner.bin_item_refs.push(u.clone());
        }
        owner.urefs.push(u);
    }
}

fn media_text_field_target(tag_name: &str) -> Option<TextFieldTarget> {
    match tag_name {
        "Title" => Some(TextFieldTarget::Title),
        "FileKey" => Some(TextFieldTarget::FileKey),
        "ContentAndMetadataState" => Some(TextFieldTarget::ContentState),
        "ImporterID" | "ImplementationID" | "ImporterName" => Some(TextFieldTarget::ImporterId),
        "IsSynthetic" => Some(TextFieldTarget::IsSynthetic),
        "IsProxy" => Some(TextFieldTarget::IsProxy),
        "FileSize" | "FileLength" | "MediaSize" => Some(TextFieldTarget::ExpectedSize),
        "PartialHash" | "ProjMedicPartialHash" => Some(TextFieldTarget::ExpectedPartialHash),
        _ => None,
    }
}

fn is_scratch_path_tag(tag_name: &str) -> bool {
    matches!(
        tag_name,
        "VideoPreviewPath"
            | "AudioPreviewPath"
            | "CapturedVideoPath"
            | "CapturedAudioPath"
            | "MediaCachePath"
            | "MediaCacheDatabasePath"
            | "AutoSavePath"
            | "ProjectScratchPath"
            | "ScratchDiskPath"
    )
}

fn assign_media_path_field(
    media: &mut MediaItem,
    tag_name: &str,
    value: String,
    span: PathFieldSpan,
) {
    let val_opt = if value.trim().is_empty() {
        None
    } else {
        Some(value)
    };
    match tag_name {
        "ActualMediaFilePath" if media.actual_path_span.is_none() => {
            media.actual_media_file_path = val_opt;
            media.actual_path_span = Some(span);
        }
        "FilePath" if media.file_path_span.is_none() => {
            media.file_path = val_opt;
            media.file_path_span = Some(span);
        }
        "RelativePath" if media.relative_path_span.is_none() => {
            media.relative_path = val_opt;
            media.relative_path_span = Some(span);
        }
        _ => {}
    }
}

fn apply_media_text_field(media: &mut MediaItem, target: TextFieldTarget, value: String) {
    match target {
        TextFieldTarget::Title => {
            if media.title.is_none() {
                media.title = Some(value);
            }
        }
        TextFieldTarget::FileKey => media.file_key = Some(value),
        TextFieldTarget::ContentState => media.content_state = Some(value),
        TextFieldTarget::ImporterId => media.importer_id = Some(value),
        TextFieldTarget::IsSynthetic => {
            media.is_synthetic = value.eq_ignore_ascii_case("true") || value == "1";
        }
        TextFieldTarget::IsProxy => {
            media.is_proxy = value.eq_ignore_ascii_case("true") || value == "1";
        }
        TextFieldTarget::ExpectedSize => {
            if let Ok(sz) = value.parse::<u64>() {
                media.expected_size = Some(sz);
            }
        }
        TextFieldTarget::ExpectedPartialHash => {
            media.expected_partial_hash = Some(value.to_ascii_lowercase());
        }
        TextFieldTarget::NodeName | TextFieldTarget::ScratchPath => {}
    }
}

fn is_synthetic_media(item: &MediaItem) -> bool {
    if item.is_synthetic {
        return true;
    }
    if let Some(imp) = item.importer_id.as_deref() {
        let lower = imp.to_ascii_lowercase();
        if lower.contains("colormatte")
            || lower.contains("blackvideo")
            || lower.contains("barsandtone")
            || lower.contains("transparentvideo")
            || lower.contains("counting")
            || lower.contains("synthetic")
            || lower.contains("adjustment")
        {
            return true;
        }
    }
    item.primary_original_path().is_some_and(|path| {
        let lower = path.trim().to_ascii_lowercase();
        lower.starts_with("synthetic://") || lower.starts_with("ae://") || lower.starts_with("::")
    })
}

fn resolve_node_neighbors(
    node: &GraphNode,
    id_to_idx: &HashMap<&str, usize>,
    uid_to_idx: &HashMap<&str, usize>,
) -> Vec<usize> {
    let mut out = Vec::with_capacity(node.refs.len() + node.urefs.len());
    for r in &node.refs {
        if let Some(&idx) = id_to_idx.get(r.as_str()) {
            out.push(idx);
        }
    }
    for u in &node.urefs {
        if let Some(&idx) = uid_to_idx.get(u.as_str()) {
            out.push(idx);
        }
    }
    out
}

#[allow(clippy::type_complexity)]
fn resolve_bin_hierarchy(
    nodes: &[GraphNode],
    id_to_idx: &HashMap<&str, usize>,
    uid_to_idx: &HashMap<&str, usize>,
) -> (
    Vec<BinInfo>,
    HashMap<String, BTreeSet<String>>,
    HashMap<String, String>,
) {
    let mut bins: Vec<BinInfo> = Vec::new();
    let mut media_bins: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut media_clip_names: HashMap<String, String> = HashMap::new();

    // Find bins that are referenced as children of another bin so we can identify top-level roots.
    let mut child_bin_indices: HashSet<usize> = HashSet::new();
    for node in nodes {
        if matches!(node.tag.as_str(), "RootProjectItem" | "BinProjectItem") {
            let item_edges: Vec<&str> = if node.bin_item_refs.is_empty() {
                node.refs.iter().map(String::as_str).collect()
            } else {
                node.bin_item_refs.iter().map(String::as_str).collect()
            };
            for r in item_edges {
                if let Some(&idx) = id_to_idx.get(r).or_else(|| uid_to_idx.get(r))
                    && nodes[idx].tag == "BinProjectItem"
                {
                    child_bin_indices.insert(idx);
                }
            }
        }
    }

    let mut visited_bins: HashSet<usize> = HashSet::new();
    let mut bin_queue: VecDeque<(usize, String)> = VecDeque::new();

    for (idx, node) in nodes.iter().enumerate() {
        if node.tag == "RootProjectItem"
            || (node.tag == "BinProjectItem" && !child_bin_indices.contains(&idx))
        {
            let prefix = if node.tag == "RootProjectItem" {
                String::new()
            } else {
                node.name
                    .clone()
                    .unwrap_or_else(|| format!("Bin #{}", node.object_id))
            };
            visited_bins.insert(idx);
            bin_queue.push_back((idx, prefix));
        }
    }

    while let Some((bin_idx, bin_path)) = bin_queue.pop_front() {
        let bin_node = &nodes[bin_idx];
        let child_refs: Vec<&str> = if bin_node.bin_item_refs.is_empty() {
            bin_node.refs.iter().map(String::as_str).collect()
        } else {
            bin_node.bin_item_refs.iter().map(String::as_str).collect()
        };

        if bin_node.tag == "BinProjectItem" {
            let name = bin_node
                .name
                .clone()
                .unwrap_or_else(|| format!("Bin #{}", bin_node.object_id));
            bins.push(BinInfo {
                object_id: bin_node.object_id.clone(),
                name,
                full_path: bin_path.clone(),
                item_count: child_refs.len(),
            });
        }

        for r in child_refs {
            let Some(&child_idx) = id_to_idx.get(r).or_else(|| uid_to_idx.get(r)) else {
                continue;
            };
            let child = &nodes[child_idx];
            if child.tag == "BinProjectItem" {
                if visited_bins.insert(child_idx) {
                    let child_name = child
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("Bin #{}", child.object_id));
                    let next_path = if bin_path.is_empty() {
                        child_name
                    } else {
                        format!("{bin_path}/{child_name}")
                    };
                    bin_queue.push_back((child_idx, next_path));
                }
            } else if child.tag == "ClipProjectItem" || child.tag == "MasterClip" {
                let clip_label = child.name.clone();
                let reached_media =
                    collect_media_under_item(child_idx, nodes, id_to_idx, uid_to_idx);
                for media_id in reached_media {
                    if !bin_path.is_empty() {
                        media_bins
                            .entry(media_id.clone())
                            .or_default()
                            .insert(bin_path.clone());
                    }
                    if let Some(ref name) = clip_label {
                        media_clip_names
                            .entry(media_id)
                            .or_insert_with(|| name.clone());
                    }
                }
            }
        }
    }

    (bins, media_bins, media_clip_names)
}

fn collect_media_under_item(
    start_idx: usize,
    nodes: &[GraphNode],
    id_to_idx: &HashMap<&str, usize>,
    uid_to_idx: &HashMap<&str, usize>,
) -> Vec<String> {
    let mut visited: HashSet<usize> = HashSet::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut out: Vec<String> = Vec::new();
    visited.insert(start_idx);
    queue.push_back(start_idx);

    while let Some(cur_idx) = queue.pop_front() {
        let cur = &nodes[cur_idx];
        if cur.tag == "Media" {
            out.push(cur.object_id.clone());
            continue;
        }
        for next_idx in resolve_node_neighbors(cur, id_to_idx, uid_to_idx) {
            if visited.contains(&next_idx) {
                continue;
            }
            if matches!(
                nodes[next_idx].tag.as_str(),
                "BinProjectItem" | "RootProjectItem" | "Sequence" | "Project"
            ) {
                continue;
            }
            visited.insert(next_idx);
            queue.push_back(next_idx);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_nested_effect_and_lut_file_paths_inside_media() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="1" ObjectUID="u-1">
    <Title>Graded Clip</Title>
    <ImporterPrefs>
      <LUT><FilePath>/luts/Rec709.cube</FilePath></LUT>
      <NestedEmpty><ActualMediaFilePath/><RelativePath/></NestedEmpty>
    </ImporterPrefs>
    <ActualMediaFilePath>/media/real_clip.mov</ActualMediaFilePath>
    <FilePath>/media/real_clip.mov</FilePath>
    <RelativePath>media/real_clip.mov</RelativePath>
  </Media>
</PremiereData>"#;

        let proj = parse_project_xml(
            Path::new("test.prproj"),
            xml.to_owned(),
            false,
            xml.len() as u64,
        )
        .expect("parse xml");
        assert_eq!(proj.media_items.len(), 1);
        let item = &proj.media_items[0];
        assert_eq!(
            item.actual_media_file_path.as_deref(),
            Some("/media/real_clip.mov")
        );
        assert_eq!(item.file_path.as_deref(), Some("/media/real_clip.mov"));
        assert_eq!(item.relative_path.as_deref(), Some("media/real_clip.mov"));

        let fp_span = item.file_path_span.as_ref().expect("file_path_span");
        assert_eq!(
            &proj.raw_xml[fp_span.start..fp_span.end],
            "/media/real_clip.mov"
        );
    }

    #[test]
    fn empty_actual_media_path_is_not_classified_as_synthetic() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PremiereData Version="3">
  <Media ObjectID="1" ObjectUID="u-offline">
    <Title>Offline Clip With Empty Tag</Title>
    <ActualMediaFilePath/>
    <FilePath></FilePath>
  </Media>
  <Media ObjectID="2" ObjectUID="u-synth-flag">
    <Title>Synthetic Explicit</Title>
    <IsSynthetic>true</IsSynthetic>
    <ActualMediaFilePath/>
  </Media>
  <Media ObjectID="3" ObjectUID="u-synth-imp">
    <Title>Color Matte</Title>
    <ImporterID>ImporterColorMatte</ImporterID>
  </Media>
  <Media ObjectID="4" ObjectUID="u-synth-uri">
    <Title>Synthetic URI</Title>
    <ActualMediaFilePath>synthetic://bars-and-tone</ActualMediaFilePath>
  </Media>
</PremiereData>"#;

        let proj = parse_project_xml(
            Path::new("test.prproj"),
            xml.to_owned(),
            false,
            xml.len() as u64,
        )
        .expect("parse xml");
        assert_eq!(proj.media_items.len(), 4);
        assert!(
            !proj.media_items[0].is_synthetic,
            "real offline clip with empty <ActualMediaFilePath/> must not be synthetic"
        );
        assert!(proj.media_items[0].actual_path_span.is_some());
        assert!(proj.media_items[1].is_synthetic);
        assert!(proj.media_items[2].is_synthetic);
        assert!(proj.media_items[3].is_synthetic);
    }
}
