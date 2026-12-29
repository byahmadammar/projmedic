use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::core::analyzer::{AnalyzeOptions, analyze_project, build_project_fingerprint};
use crate::core::hash::save_fingerprint;
use crate::core::model::{AnalysisReport, PremiereProject, RelinkAction, RepairOutcome};
use crate::core::prproj::load_project;
use crate::core::repair::{build_repair_plan, ensure_not_same_file, execute_repair};
use crate::core::sanitize::sanitize_multiline_text;

/// Background task requests dispatched by the GUI thread.
pub enum WorkerRequest {
    Analyze {
        request_id: u64,
        project_path: PathBuf,
        options: AnalyzeOptions,
    },
    Repair {
        request_id: u64,
        project: Arc<PremiereProject>,
        actions: Vec<RelinkAction>,
        output_path: Option<PathBuf>,
        backup_dir: Option<PathBuf>,
        dry_run: bool,
    },
    SaveFingerprint {
        request_id: u64,
        project: Arc<PremiereProject>,
        output_path: PathBuf,
    },
}

/// Completed task results delivered back to the GUI thread.
pub enum WorkerResponse {
    Analyzed {
        request_id: u64,
        result: Result<(Arc<PremiereProject>, Arc<AnalysisReport>), String>,
    },
    Repaired {
        request_id: u64,
        result: Result<RepairOutcome, String>,
    },
    FingerprintSaved {
        request_id: u64,
        result: Result<(PathBuf, usize), String>,
    },
}

impl WorkerResponse {
    pub const fn request_id(&self) -> u64 {
        match self {
            Self::Analyzed { request_id, .. }
            | Self::Repaired { request_id, .. }
            | Self::FingerprintSaved { request_id, .. } => *request_id,
        }
    }
}

/// Non-blocking worker thread keeping the egui interface responsive during disk/XML work.
pub struct BackgroundWorker {
    tx: Sender<WorkerRequest>,
    rx: Receiver<WorkerResponse>,
    next_id: AtomicU64,
    latest_analyze_id: Arc<AtomicU64>,
}

impl BackgroundWorker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<WorkerRequest>();
        let (res_tx, res_rx) = mpsc::channel::<WorkerResponse>();
        let latest_analyze_id = Arc::new(AtomicU64::new(0));
        let worker_latest_analyze = Arc::clone(&latest_analyze_id);

        thread::spawn(move || {
            while let Ok(req) = req_rx.recv() {
                let response = match req {
                    WorkerRequest::Analyze {
                        request_id,
                        project_path,
                        options,
                    } => {
                        // Skip queued Analyze requests already superseded by a newer one.
                        if request_id < worker_latest_analyze.load(Ordering::Acquire) {
                            continue;
                        }
                        let result = load_project(&project_path)
                            .and_then(|proj| {
                                let report = analyze_project(&proj, &options)?;
                                Ok((Arc::new(proj), Arc::new(report)))
                            })
                            .map_err(|e| sanitize_multiline_text(&e.to_string()));
                        WorkerResponse::Analyzed { request_id, result }
                    }
                    WorkerRequest::Repair {
                        request_id,
                        project,
                        actions,
                        output_path,
                        backup_dir,
                        dry_run,
                    } => {
                        let result = build_repair_plan(
                            &project,
                            actions,
                            output_path,
                            backup_dir.as_deref(),
                            dry_run,
                        )
                        .and_then(|plan| execute_repair(&project, &plan))
                        .map_err(|e| sanitize_multiline_text(&e.to_string()));
                        WorkerResponse::Repaired { request_id, result }
                    }
                    WorkerRequest::SaveFingerprint {
                        request_id,
                        project,
                        output_path,
                    } => {
                        let result = save_fingerprint_guarded(&project, &output_path);
                        WorkerResponse::FingerprintSaved { request_id, result }
                    }
                };

                if res_tx.send(response).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });

        Self {
            tx: req_tx,
            rx: res_rx,
            next_id: AtomicU64::new(0),
            latest_analyze_id,
        }
    }

    /// Allocates the next strictly monotonic request ID (`1, 2, 3, ...`).
    pub fn next_request_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn send(&self, req: WorkerRequest) {
        if let WorkerRequest::Analyze { request_id, .. } = &req {
            self.latest_analyze_id.store(*request_id, Ordering::Release);
        }
        let _ = self.tx.send(req);
    }

    pub fn try_recv(&self) -> Option<WorkerResponse> {
        self.rx.try_recv().ok()
    }
}

pub(crate) fn save_fingerprint_guarded(
    project: &PremiereProject,
    output_path: &std::path::Path,
) -> Result<(PathBuf, usize), String> {
    ensure_not_same_file(&project.source_path, output_path)
        .map_err(|e| sanitize_multiline_text(&e.to_string()))?;
    let fp = build_project_fingerprint(project);
    let count = fp.entries.len();
    save_fingerprint(output_path, &fp)
        .map(|()| (output_path.to_path_buf(), count))
        .map_err(|e| sanitize_multiline_text(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::core::prproj::parse_project_xml;
    use tempfile::TempDir;

    #[test]
    fn save_fingerprint_guarded_refuses_to_overwrite_source_prproj() {
        let tmp = TempDir::new().expect("tempdir");
        let prproj = tmp.path().join("edit.prproj");
        let xml =
            r#"<?xml version="1.0" encoding="UTF-8"?><PremiereData Version="3"></PremiereData>"#;
        fs::write(&prproj, xml).expect("write prproj");

        let proj =
            parse_project_xml(&prproj, xml.to_owned(), false, xml.len() as u64).expect("parse");

        let err = save_fingerprint_guarded(&proj, &prproj)
            .expect_err("must refuse overwriting source .prproj");
        assert!(err.contains("Refusing to overwrite"));
        assert_eq!(fs::read_to_string(&prproj).expect("read"), xml);

        let safe_out = tmp.path().join("edit.projmedic.json");
        let (saved_path, count) =
            save_fingerprint_guarded(&proj, &safe_out).expect("save to safe path");
        assert_eq!(saved_path, safe_out);
        assert_eq!(count, 0);
        assert!(safe_out.is_file());
    }

    #[test]
    fn worker_assigns_monotonic_request_ids_and_echoes_on_responses() {
        let tmp = TempDir::new().expect("tempdir");
        let prproj = tmp.path().join("demo.prproj");
        let xml =
            r#"<?xml version="1.0" encoding="UTF-8"?><PremiereData Version="3"></PremiereData>"#;
        fs::write(&prproj, xml).expect("write");

        let worker = BackgroundWorker::spawn(egui::Context::default());
        let id1 = worker.next_request_id();
        let id2 = worker.next_request_id();
        assert!(id2 > id1);

        worker.send(WorkerRequest::Analyze {
            request_id: id2,
            project_path: prproj,
            options: AnalyzeOptions {
                include_cache: false,
                ..AnalyzeOptions::default()
            },
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let resp = loop {
            if let Some(r) = worker.try_recv() {
                break r;
            }
            assert!(Instant::now() < deadline, "timed out waiting for worker");
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(resp.request_id(), id2);
        assert!(matches!(
            resp,
            WorkerResponse::Analyzed { result: Ok(_), .. }
        ));
    }
}
