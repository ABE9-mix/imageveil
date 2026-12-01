//! 批量处理引擎：扫描目录、逐个加密/解密、回报进度、可取消。
//!
//! 界面通过 `start()` 起一个后台线程，用 `BatchHandle` 每帧取进度；
//! 命令行（`--batch-seal` / `--batch-reveal`）用 `run_blocking()`。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

use crate::veil;

#[derive(Clone, Copy, PartialEq)]
pub enum BatchKind {
    Seal,
    Reveal,
}

#[derive(Clone)]
pub struct BatchSpec {
    pub kind: BatchKind,
    pub src: PathBuf,
    pub dst: PathBuf,
    pub mode: String,
    pub block: u32,
    pub password: String,
    pub recursive: bool,
}

#[derive(Clone)]
pub struct BatchReport {
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
    pub ms: u128,
}

#[derive(Clone)]
pub struct BatchProgress {
    pub done: usize,
    pub total: usize,
    pub current: String,
    pub failed: usize,
    pub skipped: usize,
    pub finished: Option<BatchReport>,
}

pub struct BatchHandle {
    pub rx: Receiver<BatchProgress>,
    pub cancel: Arc<AtomicBool>,
    pub total: usize,
    pub done: usize,
    pub current: String,
    pub failed: usize,
    pub skipped: usize,
    pub finished: Option<BatchReport>,
}

impl BatchHandle {
    /// 取一次最新进度；返回 true 表示任务已经结束。
    pub fn poll(&mut self) -> bool {
        let mut ended = false;
        while let Ok(p) = self.rx.try_recv() {
            self.total = p.total;
            self.done = p.done;
            self.current = p.current.clone();
            self.failed = p.failed;
            self.skipped = p.skipped;
            if p.finished.is_some() {
                self.finished = p.finished;
                ended = true;
            }
        }
        ended
    }

    pub fn ratio(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.done as f32 / self.total as f32
        }
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "tif"
            )
        })
        .unwrap_or(false)
}

fn collect(src: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if recursive {
                    stack.push(path);
                }
                continue;
            }
            out.push(path);
        }
    }
    out.sort();
    out
}

fn target_name(src: &Path, kind: BatchKind) -> String {
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image")
        .to_owned();
    match kind {
        BatchKind::Seal => format!("{stem}.veil.png"),
        BatchKind::Reveal => {
            let base = stem.replace(".veil", "");
            format!("{base}.restored.png")
        }
    }
}

/// 处理单个文件，返回 Ok(true)=已处理，Ok(false)=跳过，Err=失败。
fn process_one(spec: &BatchSpec, src: &Path, dst: &Path) -> Result<bool, String> {
    let raw = std::fs::read(src).map_err(|e| format!("读取失败：{e}"))?;

    match spec.kind {
        BatchKind::Seal => {
            if !is_image(src) {
                return Ok(false);
            }
            if veil::peek_meta(&raw).is_some() {
                return Ok(false); // 已是混淆图，跳过
            }
            let out = veil::seal(&raw, &spec.mode, spec.block, &spec.password, None)?;
            std::fs::write(dst, &out.png).map_err(|e| format!("写入失败：{e}"))?;
            Ok(true)
        }
        BatchKind::Reveal => {
            if veil::peek_meta(&raw).is_none() {
                return Ok(false); // 不是混淆图
            }
            let (png, _meta) = veil::reveal(&raw, &spec.password)?;
            std::fs::write(dst, &png).map_err(|e| format!("写入失败：{e}"))?;
            Ok(true)
        }
    }
}

fn run(spec: &BatchSpec, cancel: Arc<AtomicBool>, mut on: impl FnMut(BatchProgress)) -> BatchReport {
    let started = Instant::now();
    let files = collect(&spec.src, spec.recursive);
    let total = files.len();
    let mut done = 0usize;
    let mut failed = 0usize;
    let mut skipped = 0usize;
    let mut errors: Vec<String> = Vec::new();

    on(BatchProgress {
        done,
        total,
        current: String::from("准备中…"),
        failed,
        skipped,
        finished: None,
    });

    if spec.dst.exists() {
        let _ = std::fs::create_dir_all(&spec.dst);
    } else {
        let _ = std::fs::create_dir_all(&spec.dst);
    }

    for path in files {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_owned();
        let target = spec.dst.join(target_name(&path, spec.kind));

        if target.exists() {
            skipped += 1;
            done += 1;
            on(BatchProgress {
                done,
                total,
                current: name,
                failed,
                skipped,
                finished: None,
            });
            continue;
        }

        match process_one(spec, &path, &target) {
            Ok(true) => {
                done += 1;
            }
            Ok(false) => {
                skipped += 1;
                done += 1;
            }
            Err(e) => {
                failed += 1;
                done += 1;
                if errors.len() < 50 {
                    errors.push(format!("{name}: {e}"));
                }
            }
        }

        on(BatchProgress {
            done,
            total,
            current: name,
            failed,
            skipped,
            finished: None,
        });
    }

    BatchReport {
        total,
        done,
        failed,
        skipped,
        errors,
        ms: started.elapsed().as_millis(),
    }
}

/// 界面用：后台线程 + 进度通道。
pub fn start(spec: BatchSpec, ctx: Option<eframe::egui::Context>) -> BatchHandle {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel2 = cancel.clone();

    std::thread::spawn(move || {
        let report = run(&spec, cancel2, |p| {
            let _ = tx.send(p);
            if let Some(c) = &ctx {
                c.request_repaint();
            }
        });
        let _ = tx.send(BatchProgress {
            done: report.done,
            total: report.total,
            current: String::new(),
            failed: report.failed,
            skipped: report.skipped,
            finished: Some(report),
        });
        if let Some(c) = &ctx {
            c.request_repaint();
        }
    });

    BatchHandle {
        rx,
        cancel,
        total: 0,
        done: 0,
        current: String::new(),
        failed: 0,
        skipped: 0,
        finished: None,
    }
}

/// 命令行用：同步跑完。
pub fn run_blocking(spec: &BatchSpec) -> BatchReport {
    run(spec, Arc::new(AtomicBool::new(false)), |_| {})
}
