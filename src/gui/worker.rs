use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::core::analyzer::{AnalyzeOptions, analyze_project, build_project_fingerprint};
use crate::core::hash::save_fingerprint;
use crate::core::model::{AnalysisReport, PremiereProject, RelinkAction, RepairOutcome};
use crate::core::prproj::load_project;
use crate::core::repair::{build_repair_plan, execute_repair};

/// Background task requests dispatched by the GUI thread.
pub enum WorkerRequest {
    Analyze {
        project_path: PathBuf,
        options: AnalyzeOptions,
    },
    Repair {
        project: Box<PremiereProject>,
        actions: Vec<RelinkAction>,
        output_path: Option<PathBuf>,
        backup_dir: Option<PathBuf>,
        dry_run: bool,
    },
    SaveFingerprint {
        project: Box<PremiereProject>,
        output_path: PathBuf,
    },
}

/// Completed task results delivered back to the GUI thread.
pub enum WorkerResponse {
    Analyzed(Result<(Box<PremiereProject>, Box<AnalysisReport>), String>),
    Repaired(Result<RepairOutcome, String>),
    FingerprintSaved(Result<(PathBuf, usize), String>),
}

/// Non-blocking worker thread keeping the egui interface responsive during disk/XML work.
pub struct BackgroundWorker {
    tx: Sender<WorkerRequest>,
    rx: Receiver<WorkerResponse>,
}

impl BackgroundWorker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<WorkerRequest>();
        let (res_tx, res_rx) = mpsc::channel::<WorkerResponse>();

        thread::spawn(move || {
            while let Ok(req) = req_rx.recv() {
                let response = match req {
                    WorkerRequest::Analyze {
                        project_path,
                        options,
                    } => {
                        let res = load_project(&project_path)
                            .and_then(|proj| {
                                let report = analyze_project(&proj, &options)?;
                                Ok((Box::new(proj), Box::new(report)))
                            })
                            .map_err(|e| e.to_string());
                        WorkerResponse::Analyzed(res)
                    }
                    WorkerRequest::Repair {
                        project,
                        actions,
                        output_path,
                        backup_dir,
                        dry_run,
                    } => {
                        let res = build_repair_plan(
                            &project,
                            actions,
                            output_path,
                            backup_dir.as_deref(),
                            dry_run,
                        )
                        .and_then(|plan| execute_repair(&project, &plan))
                        .map_err(|e| e.to_string());
                        WorkerResponse::Repaired(res)
                    }
                    WorkerRequest::SaveFingerprint {
                        project,
                        output_path,
                    } => {
                        let fp = build_project_fingerprint(&project);
                        let count = fp.entries.len();
                        let res = save_fingerprint(&output_path, &fp)
                            .map(|()| (output_path, count))
                            .map_err(|e| e.to_string());
                        WorkerResponse::FingerprintSaved(res)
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
        }
    }

    pub fn send(&self, req: WorkerRequest) {
        let _ = self.tx.send(req);
    }

    pub fn try_recv(&self) -> Option<WorkerResponse> {
        self.rx.try_recv().ok()
    }
}
