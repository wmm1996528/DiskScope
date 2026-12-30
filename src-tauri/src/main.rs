mod memory;
mod scan;

use scan::{Action, Control, Page, Progress, Tree, lock};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering::Relaxed},
};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use trash::macos::{DeleteMethod, TrashContextExtMacos};

type Snapshot = Arc<Mutex<Tree>>;

#[derive(Default)]
struct Explorer {
    active: Mutex<Option<Arc<Control>>>,
    snapshot: Mutex<Option<(u64, Snapshot)>>,
}
impl Explorer {
    fn tree(&self, version: u64) -> Result<Snapshot, String> {
        lock(&self.snapshot)
            .as_ref()
            .filter(|(v, _)| *v == version)
            .map(|(_, t)| Arc::clone(t))
            .ok_or_else(|| "扫描结果已更换，请重新选择".into())
    }
}
#[derive(Serialize)]
struct Volume {
    home: String,
    data: String,
    total: u64,
    free: u64,
}
#[tauri::command]
fn volume(app: AppHandle) -> Result<Volume, String> {
    let home = app.path().home_dir().map_err(|e| e.to_string())?;
    let data = Path::new("/System/Volumes/Data");
    let data = if data.is_dir() { data } else { Path::new("/") };
    let stats = fs2::statvfs(data).map_err(|e| e.to_string())?;
    Ok(Volume {
        home: home.display().to_string(),
        data: data.display().to_string(),
        total: stats.total_space(),
        free: stats.available_space(),
    })
}

#[derive(Serialize)]
struct ScanResult {
    #[serde(flatten)]
    summary: scan::Summary,
    directory: usize,
}

#[tauri::command]
async fn scan_folder(
    path: PathBuf,
    restore: Option<PathBuf>,
    version: u64,
    state: State<'_, Explorer>,
) -> Result<ScanResult, String> {
    let ctl = Arc::new(Control::default());
    {
        let mut active = lock(&state.active);
        if active.is_some() {
            return Err("已有扫描任务".into());
        }
        *active = Some(Arc::clone(&ctl));
    }
    let worker = Arc::clone(&ctl);
    let result = tauri::async_runtime::spawn_blocking(move || scan::scan(&path, worker)).await;
    let mut active = lock(&state.active);
    *active = None;
    if ctl.cancel.load(Relaxed) {
        return Err("扫描已取消".into());
    }
    let tree = result.map_err(|e| e.to_string())??;
    let summary = ScanResult {
        summary: tree.summary.clone(),
        directory: restore.as_deref().map_or(0, |path| tree.nearest_dir(path)),
    };
    *lock(&state.snapshot) = Some((version, Arc::new(Mutex::new(tree))));
    Ok(summary)
}
#[tauri::command]
fn progress(state: State<'_, Explorer>) -> Option<Progress> {
    lock(&state.active).as_ref().map(|c| c.progress())
}
#[tauri::command]
fn control(action: &str, state: State<'_, Explorer>) -> Result<(), String> {
    let running = lock(&state.active);
    let job = running.as_ref().ok_or("当前没有扫描任务")?;
    match action {
        "pause" => job.paused.store(true, Relaxed),
        "resume" => job.paused.store(false, Relaxed),
        "cancel" => job.cancel.store(true, Relaxed),
        _ => return Err("未知指令".into()),
    }
    Ok(())
}
#[derive(serde::Deserialize)]
struct Query {
    version: u64,
    dir: usize,
    mode: String,
    query: String,
    offset: usize,
    limit: usize,
    minimum: u64,
}
#[tauri::command]
async fn page(options: Query, state: State<'_, Explorer>) -> Result<Page, String> {
    let tree = state.tree(options.version)?;
    tauri::async_runtime::spawn_blocking(move || {
        lock(&tree).page(
            options.dir,
            &options.mode,
            &options.query,
            options.offset,
            options.limit,
            options.minimum,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn reveal(id: usize, version: u64, state: State<'_, Explorer>) -> Result<(), String> {
    let tree = state.tree(version)?;
    tauri::async_runtime::spawn_blocking(move || {
        let path = lock(&tree).validated(id, Action::Reveal)?;
        let status = std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("Finder 无法显示该位置".to_owned())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn to_trash(
    app: AppHandle,
    window: tauri::WebviewWindow,
    dir: usize,
    id: usize,
    version: u64,
    state: State<'_, Explorer>,
) -> Result<Option<ScanResult>, String> {
    let tree = state.tree(version)?;
    tauri::async_runtime::spawn_blocking(move || {
        let path = lock(&tree).validated(id, Action::Trash)?;
        let approved = app
            .dialog()
            .message(format!(
                "将下列项目移到废纸篓？\n\n{}\n\n文件夹内的全部内容也会移入。",
                path.display()
            ))
            .parent(&window)
            .title("DiskScope")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "移到废纸篓".into(),
                "取消".into(),
            ))
            .blocking_show();
        if !approved {
            return Ok(None);
        }
        let current = app.state::<Explorer>().tree(version)?;
        if !Arc::ptr_eq(&tree, &current) {
            return Err("扫描结果已变化".to_owned());
        }
        let mut snapshot = lock(&current);
        let verified = snapshot.validated(id, Action::Trash)?;
        let mut trash = trash::TrashContext::default();
        trash.set_delete_method(DeleteMethod::NsFileManager);
        trash.delete(verified).map_err(|e| e.to_string())?;
        let directory = snapshot.remove_from_snapshot(id, dir);
        Ok(Some(ScanResult {
            summary: snapshot.summary.clone(),
            directory,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Explorer::default())
        .invoke_handler(tauri::generate_handler![
            volume,
            scan_folder,
            control,
            progress,
            page,
            reveal,
            to_trash,
            memory::memory_snapshot,
            memory::force_quit
        ])
        .run(tauri::generate_context!())
}
