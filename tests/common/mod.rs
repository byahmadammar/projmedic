use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;

/// Writes XML text as either a gzipped `.prproj` file or plain UTF-8 XML.
pub fn write_prproj(path: &Path, xml: &str, gzip: bool) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create prproj parent dir");
    }
    if gzip {
        let file = fs::File::create(path).expect("create gzipped prproj");
        let mut encoder = GzEncoder::new(file, Compression::default());
        encoder
            .write_all(xml.as_bytes())
            .expect("write gzipped prproj xml");
        encoder.finish().expect("finish gzip stream");
    } else {
        fs::write(path, xml).expect("write plain prproj xml");
    }
}

/// Writes deterministic pseudo-random bytes of `size` seeded by `seed` so tests can create
/// large (> 256 KiB) distinct or identical media files quickly.
pub fn write_deterministic_file(path: &Path, size: usize, seed: u8) -> PathBuf {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create media parent dir");
    }
    let mut data = vec![0u8; size];
    let mut state = u32::from(seed).wrapping_mul(2_654_435_761) ^ 0xA5A5_1234;
    for byte in &mut data {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *byte = (state >> 24) as u8;
    }
    fs::write(path, data).expect("write test media file");
    path.to_path_buf()
}

/// Parameters describing one `<Media>` item in a synthesized Premiere Pro XML project.
#[derive(Debug, Clone)]
pub struct TestMediaSpec {
    pub id: String,
    pub uid: String,
    pub title: String,
    pub actual_path: Option<String>,
    pub file_path: Option<String>,
    pub relative_path: Option<String>,
    pub expected_size: Option<u64>,
    pub expected_partial_hash: Option<String>,
    pub is_synthetic: bool,
    pub importer_id: Option<String>,
    pub used_in_seq: bool,
    pub bin_name: String,
}

/// Builds a realistic Adobe Premiere Pro `<PremiereData Version="3">` XML string containing
/// `Project`, `ProjectSettings`, `RootProjectItem`, `BinProjectItem`s, `ClipProjectItem`s,
/// `MasterClip`s, `Sequence` -> `VideoTrackGroup` -> `VideoClipTrack` -> `VideoClipTrackItem`
/// -> `SubClip` -> `VideoClip` -> `VideoMediaSource` -> `Media`, plus unknown Adobe metadata
/// elements that surgical repair must preserve bit-for-bit.
pub fn build_premiere_xml(
    sequence_name: &str,
    media_specs: &[TestMediaSpec],
    scratch_preview_dir: Option<&str>,
) -> String {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;

    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" ?>
<PremiereData Version="3">
	<Project ObjectRef="1"/>
	<Project ObjectID="1" ClassID="62ad66dd-dcd5-4265-a252-415d037a8721" Version="41">
		<RootProjectItem ObjectURef="root-bin-uid"/>
		<ProjectSettings ObjectRef="2"/>
		<OpaqueAdobeBlob><![CDATA[KEEP_EXACT_BYTES_12345 & <raw>]]></OpaqueAdobeBlob>
	</Project>
	<ProjectSettings ObjectID="2" ClassID="b6b6b6b6-0000-0000-0000-000000000002" Version="1">
"#,
    );

    if let Some(scratch) = scratch_preview_dir {
        let _ = writeln!(
            xml,
            "\t\t<VideoPreviewPath>{}</VideoPreviewPath>",
            quick_xml::escape::escape(scratch)
        );
    }
    xml.push_str("\t</ProjectSettings>\n");

    // Group items by bin name.
    let mut bins: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, spec) in media_specs.iter().enumerate() {
        bins.entry(spec.bin_name.clone()).or_default().push(idx);
    }

    // RootProjectItem referencing each bin.
    xml.push_str(
        "\t<RootProjectItem ObjectID=\"10\" ObjectUID=\"root-bin-uid\" Version=\"1\">\n\t\t<Name>Root</Name>\n\t\t<Items>\n",
    );
    for (b_idx, _bin_name) in bins.keys().enumerate() {
        let bin_id = 100 + b_idx;
        let _ = writeln!(
            xml,
            "\t\t\t<Item Index=\"{b_idx}\" ObjectRef=\"{bin_id}\"/>"
        );
    }
    xml.push_str("\t\t</Items>\n\t</RootProjectItem>\n");

    // BinProjectItems
    for (b_idx, (bin_name, item_indices)) in bins.iter().enumerate() {
        let bin_id = 100 + b_idx;
        let _ = writeln!(
            xml,
            "\t<BinProjectItem ObjectID=\"{bin_id}\" Version=\"1\">\n\t\t<ProjectItem>\n\t\t\t<Name>{}</Name>\n\t\t</ProjectItem>\n\t\t<Items>",
            quick_xml::escape::escape(bin_name)
        );
        for (pos, &m_idx) in item_indices.iter().enumerate() {
            let clip_item_id = 1000 + m_idx;
            let _ = writeln!(
                xml,
                "\t\t\t<Item Index=\"{pos}\" ObjectRef=\"{clip_item_id}\"/>"
            );
        }
        xml.push_str("\t\t</Items>\n\t</BinProjectItem>\n");
    }

    // TrackItem IDs used in the primary sequence
    let mut seq_track_item_ids: Vec<usize> = Vec::new();

    for (idx, spec) in media_specs.iter().enumerate() {
        let clip_item_id = 1000 + idx;
        let master_clip_id = 2000 + idx;
        let video_clip_id = 3000 + idx;
        let media_src_id = 4000 + idx;
        let subclip_id = 5000 + idx;
        let track_item_id = 6000 + idx;

        // ClipProjectItem -> MasterClip -> VideoClip -> VideoMediaSource -> Media
        let _ = writeln!(
            xml,
            "\t<ClipProjectItem ObjectID=\"{clip_item_id}\" Version=\"1\">\n\t\t<ProjectItem><Name>{}</Name></ProjectItem>\n\t\t<MasterClip ObjectRef=\"{master_clip_id}\"/>\n\t</ClipProjectItem>",
            quick_xml::escape::escape(&spec.title)
        );
        let _ = writeln!(
            xml,
            "\t<MasterClip ObjectID=\"{master_clip_id}\" Version=\"1\">\n\t\t<Name>{}</Name>\n\t\t<Clips><Clip ObjectRef=\"{video_clip_id}\"/></Clips>\n\t</MasterClip>",
            quick_xml::escape::escape(&spec.title)
        );
        let _ = writeln!(
            xml,
            "\t<VideoClip ObjectID=\"{video_clip_id}\" Version=\"1\">\n\t\t<Source ObjectRef=\"{media_src_id}\"/>\n\t</VideoClip>"
        );
        let _ = writeln!(
            xml,
            "\t<VideoMediaSource ObjectID=\"{media_src_id}\" Version=\"1\">\n\t\t<Media ObjectURef=\"{}\"/>\n\t</VideoMediaSource>",
            spec.uid
        );

        if spec.used_in_seq {
            let _ = writeln!(
                xml,
                "\t<SubClip ObjectID=\"{subclip_id}\" Version=\"1\">\n\t\t<Clip ObjectRef=\"{video_clip_id}\"/>\n\t</SubClip>"
            );
            let _ = writeln!(
                xml,
                "\t<VideoClipTrackItem ObjectID=\"{track_item_id}\" Version=\"1\">\n\t\t<SubClip ObjectRef=\"{subclip_id}\"/>\n\t</VideoClipTrackItem>"
            );
            seq_track_item_ids.push(track_item_id);
        }

        // Media node itself
        let _ = writeln!(
            xml,
            "\t<Media ObjectID=\"{}\" ObjectUID=\"{}\" ClassID=\"12345678-0000-0000-0000-000000000001\" Version=\"22\">",
            spec.id, spec.uid
        );
        let _ = writeln!(
            xml,
            "\t\t<Title>{}</Title>",
            quick_xml::escape::escape(&spec.title)
        );
        if let Some(ref actual) = spec.actual_path {
            let _ = writeln!(
                xml,
                "\t\t<ActualMediaFilePath>{}</ActualMediaFilePath>",
                quick_xml::escape::escape(actual)
            );
        }
        if let Some(ref fp) = spec.file_path {
            let _ = writeln!(
                xml,
                "\t\t<FilePath>{}</FilePath>",
                quick_xml::escape::escape(fp)
            );
        }
        if let Some(ref rel) = spec.relative_path {
            if rel.is_empty() {
                xml.push_str("\t\t<RelativePath/>\n");
            } else {
                let _ = writeln!(
                    xml,
                    "\t\t<RelativePath>{}</RelativePath>",
                    quick_xml::escape::escape(rel)
                );
            }
        }
        if let Some(sz) = spec.expected_size {
            let _ = writeln!(xml, "\t\t<FileSize>{sz}</FileSize>");
        }
        if let Some(ref ph) = spec.expected_partial_hash {
            let _ = writeln!(xml, "\t\t<PartialHash>{ph}</PartialHash>");
        }
        if spec.is_synthetic {
            xml.push_str("\t\t<IsSynthetic>true</IsSynthetic>\n");
        }
        if let Some(ref imp) = spec.importer_id {
            let _ = writeln!(xml, "\t\t<ImporterID>{imp}</ImporterID>");
        }
        xml.push_str("\t\t<ContentAndMetadataState>0000-aaaa-bbbb</ContentAndMetadataState>\n");
        xml.push_str("\t</Media>\n");
    }

    // Sequence -> VideoTrackGroup -> VideoClipTrack -> VideoClipTrackItems
    xml.push_str("\t<VideoClipTrack ObjectID=\"9002\" Version=\"1\">\n\t\t<TrackItems>\n");
    for (idx, ti_id) in seq_track_item_ids.iter().enumerate() {
        let _ = writeln!(
            xml,
            "\t\t\t<TrackItem Index=\"{idx}\" ObjectRef=\"{ti_id}\"/>"
        );
    }
    xml.push_str("\t\t</TrackItems>\n\t</VideoClipTrack>\n");

    xml.push_str(
        "\t<VideoTrackGroup ObjectID=\"9001\" Version=\"1\">\n\t\t<Tracks>\n\t\t\t<Track Index=\"0\" ObjectRef=\"9002\"/>\n\t\t</Tracks>\n\t</VideoTrackGroup>\n",
    );

    let _ = writeln!(
        xml,
        "\t<Sequence ObjectID=\"9000\" ObjectUID=\"seq-main-uid\" Version=\"1\">\n\t\t<Name>{}</Name>\n\t\t<TrackGroups>\n\t\t\t<TrackGroup Index=\"0\" ObjectRef=\"9001\"/>\n\t\t</TrackGroups>\n\t</Sequence>",
        quick_xml::escape::escape(sequence_name)
    );

    xml.push_str("</PremiereData>\n");
    xml
}
