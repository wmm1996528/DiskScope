use rayon::{ScopeFifo, ThreadPoolBuilder};
use serde::Serialize;
use std::{
    collections::HashSet,
    ffi::OsString,
    fs::{self, Metadata},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|err| err.into_inner())
}

#[derive(Default)]
pub struct Control {
    pub cancel: AtomicBool,
    pub paused: AtomicBool,
    files: AtomicU64,
    dirs: AtomicU64,
    bytes: AtomicU64,
    errors: AtomicU64,
    links: AtomicU64,
    mounts: AtomicU64,
    duplicates: AtomicU64,
    current: Mutex<String>,
    issues: Mutex<Vec<String>>,
}

#[derive(Serialize, Clone)]
pub struct Progress {
    files: u64,
    dirs: u64,
    bytes: u64,
    errors: u64,
    links: u64,
    mounts: u64,
    duplicates: u64,
    current: String,
}

impl Control {
    fn proceed(&self) -> bool {
        while self.paused.load(Relaxed) && !self.cancel.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(60));
        }
        !self.cancel.load(Relaxed)
    }
    pub fn progress(&self) -> Progress {
        Progress {
            files: self.files.load(Relaxed),
            dirs: self.dirs.load(Relaxed),
            bytes: self.bytes.load(Relaxed),
            errors: self.errors.load(Relaxed),
            links: self.links.load(Relaxed),
            mounts: self.mounts.load(Relaxed),
            duplicates: self.duplicates.load(Relaxed),
            current: lock(&self.current).to_owned(),
        }
    }
    fn issue(&self, path: &Path, err: std::io::Error) {
        if self.errors.fetch_add(1, Relaxed) < 40 {
            lock(&self.issues).push(format!("{} · {err}", path.display()));
        }
    }
}

#[derive(Clone, Copy, Serialize)]
pub struct Cache {
    pub name: &'static str,
    pub note: &'static str,
}

fn classify(path: &Path, meta: &Metadata) -> Option<Box<Cache>> {
    let is_dir = meta.is_dir();
    let (name, note) = match path.file_name()?.to_str()? {
        "node_modules" if is_dir => ("Node.js 依赖", "需要重新安装依赖，注意本地改动。"),
        "target" if is_dir && path.parent()?.join("Cargo.toml").is_file() => {
            ("Rust 构建产物", "下次编译会重新构建。")
        }
        "registry" if path.ends_with(".cargo/registry") => {
            ("Cargo 注册表", "离线构建可能需要重新下载依赖。")
        }
        ".npm" | "_cacache" if is_dir => ("npm 缓存", "清理后可能需要重新下载软件包。"),
        ".venv" | "venv" if is_dir && path.join("pyvenv.cfg").is_file() => {
            ("Python 虚拟环境", "请确认可用依赖清单重新创建。")
        }
        "__pycache__" if is_dir => ("Python 字节码", "下次运行时可自动生成。"),
        "pip" if path.ends_with("Caches/pip") || path.ends_with(".cache/pip") => {
            ("pip 缓存", "安装时可能需要重新下载。")
        }
        "mod" if path.ends_with("pkg/mod") => ("Go 模块", "重新构建可能需要下载模块。"),
        "go-build" if is_dir => ("Go 构建缓存", "下次构建耗时可能增加。"),
        "DerivedData" if path.ends_with("Xcode/DerivedData") => {
            ("Xcode 构建缓存", "Xcode 将重建索引及编译产物。")
        }
        "Homebrew" if path.ends_with("Caches/Homebrew") => {
            ("Homebrew 缓存", "安装时可能需要重新下载。")
        }
        "caches" if path.ends_with(".gradle/caches") => ("Gradle 缓存", "离线构建可能无法使用。"),
        "Docker.raw" | "Docker.qcow2" if !is_dir => (
            "Docker 虚拟磁盘",
            "包含容器、镜像和数据卷，请通过 Docker Desktop 管理。",
        ),
        _ => return None,
    };
    Some(Box::new(Cache { name, note }))
}

#[derive(Clone, Copy, PartialEq)]
enum CacheScope {
    Outside,
    Inside,
}
pub enum Action {
    Reveal,
    Trash,
}

// Paths are reconstructed on demand. Each entry only owns its final component.
struct Node {
    name: OsString,
    parent: usize,
    inode: u64,
    bytes: u64,
    logical: u64,
    files: u64,
    dir: bool,
    children: Vec<usize>,
    cache: Option<Box<Cache>>,
    scope: CacheScope,
    removed: bool,
}
impl Node {
    fn new(name: OsString, parent: usize, meta: &Metadata) -> Self {
        Self {
            name,
            parent,
            inode: meta.ino(),
            bytes: meta.blocks().saturating_mul(512),
            logical: if meta.is_dir() { 0 } else { meta.len() },
            files: u64::from(meta.is_file()),
            dir: meta.is_dir(),
            children: vec![],
            cache: None,
            scope: CacheScope::Outside,
            removed: false,
        }
    }
}
struct Builder {
    ctl: Arc<Control>,
    device: u64,
    nodes: Mutex<Vec<Node>>,
    linked: Mutex<HashSet<u64>>,
}
impl Builder {
    fn visit<'s>(
        &'s self,
        scope: &ScopeFifo<'s>,
        dir: PathBuf,
        parent: usize,
        cache_scope: CacheScope,
    ) {
        let ctl = &self.ctl;
        if !ctl.proceed() {
            return;
        }
        let opened = ctl.dirs.fetch_add(1, Relaxed);
        if opened.is_multiple_of(32) {
            *lock(&ctl.current) = dir.to_string_lossy().into_owned();
        }
        let entries = match fs::read_dir(&dir) {
            Ok(d) => d,
            Err(e) => {
                ctl.issue(&dir, e);
                return;
            }
        };
        let mut batch = Vec::new();
        for result in entries {
            if !ctl.proceed() {
                return;
            }
            let entry = match result {
                Ok(e) => e,
                Err(e) => {
                    ctl.issue(&dir, e);
                    continue;
                }
            };
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(e) => {
                    ctl.issue(&entry.path(), e);
                    continue;
                }
            };
            // DirEntry::metadata uses lstat and never follows a symbolic link.
            if meta.is_symlink() {
                ctl.links.fetch_add(1, Relaxed);
                continue;
            }
            if meta.dev() != self.device {
                ctl.mounts.fetch_add(1, Relaxed);
                continue;
            }
            if !meta.is_file() && !meta.is_dir() {
                continue;
            }
            if meta.is_file() && meta.nlink() > 1 && !lock(&self.linked).insert(meta.ino()) {
                ctl.duplicates.fetch_add(1, Relaxed);
                continue;
            }
            let mut node = Node::new(entry.file_name(), parent, &meta);
            if cache_scope == CacheScope::Outside
                && (node.dir || node.name == "Docker.raw" || node.name == "Docker.qcow2")
            {
                node.cache = classify(&entry.path(), &meta)
            }
            if cache_scope == CacheScope::Inside || node.cache.is_some() {
                node.scope = CacheScope::Inside;
            }
            ctl.bytes.fetch_add(node.bytes, Relaxed);
            ctl.files.fetch_add(node.files, Relaxed);
            batch.push(node);
            if batch.len() >= 512 {
                self.append(scope, &dir, parent, &mut batch)
            }
        }
        self.append(scope, &dir, parent, &mut batch);
    }
    fn append<'s>(
        &'s self,
        scope: &ScopeFifo<'s>,
        dir: &Path,
        parent: usize,
        batch: &mut Vec<Node>,
    ) {
        if batch.is_empty() {
            return;
        }
        let mut work = Vec::new();
        {
            let mut nodes = lock(&self.nodes);
            for node in batch.drain(..) {
                let id = nodes.len();
                if node.dir {
                    work.push((dir.join(&node.name), id, node.scope))
                }
                nodes[parent].children.push(id);
                nodes.push(node);
            }
        }
        for (path, id, cached) in work {
            scope.spawn_fifo(move |s| self.visit(s, path, id, cached));
        }
    }
}

#[derive(Serialize, Clone)]
pub struct Summary {
    pub root: String,
    pub progress: Progress,
    pub issues: Vec<String>,
    pub ms: u64,
    pub logical: u64,
    pub cache_bytes: u64,
    pub cache_count: usize,
    pub largest: u64,
}
pub struct Tree {
    root: PathBuf,
    device: u64,
    nodes: Vec<Node>,
    home: Option<PathBuf>,
    large: Vec<usize>,
    caches: Vec<usize>,
    pub summary: Summary,
}

pub fn scan(path: &Path, ctl: Arc<Control>) -> Result<Tree, String> {
    let started = Instant::now();
    let root = path.canonicalize().map_err(|e| e.to_string())?;
    let meta = fs::metadata(&root).map_err(|e| e.to_string())?;
    if !meta.is_dir() {
        return Err("请选择一个文件夹".into());
    }
    fs::read_dir(&root).map_err(|e| format!("无法访问该目录，请检查系统权限。{e}"))?;
    let mut base = Node::new(
        root.file_name().unwrap_or(root.as_os_str()).to_owned(),
        0,
        &meta,
    );
    base.cache = classify(&root, &meta);
    let cached = if base.cache.is_some() {
        CacheScope::Inside
    } else {
        CacheScope::Outside
    };
    ctl.bytes.store(base.bytes, Relaxed);
    let builder = Builder {
        ctl: Arc::clone(&ctl),
        device: meta.dev(),
        nodes: Mutex::new(vec![base]),
        linked: Mutex::default(),
    };
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let pool = ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| e.to_string())?;
    pool.scope_fifo(|scope| builder.visit(scope, root.clone(), 0, cached));
    if !ctl.proceed() {
        return Err("扫描已取消".into());
    }
    let mut nodes = builder.nodes.into_inner().map_err(|e| e.to_string())?;
    let mut large = Vec::new();
    let mut caches = Vec::new();
    let mut cache_bytes = 0;
    // Each child is allocated after its parent. A single reverse pass totals every directory.
    for i in (0..nodes.len()).rev() {
        if i.is_multiple_of(4096) && !ctl.proceed() {
            return Err("扫描已取消".into());
        }
        // All child totals are final here. Sort once so paging never re-sorts the directory.
        if nodes[i].children.len() > 1 {
            let mut children = std::mem::take(&mut nodes[i].children);
            children.sort_unstable_by_key(|&id| std::cmp::Reverse(nodes[id].bytes));
            nodes[i].children = children;
        }
        let node = &nodes[i];
        if node.cache.is_some() {
            caches.push(i);
            cache_bytes += node.bytes
        }
        if !node.dir {
            large.push(i)
        }
        if i > 0 {
            let (parent, b, l, f) = (node.parent, node.bytes, node.logical, node.files);
            nodes[parent].bytes += b;
            nodes[parent].logical += l;
            nodes[parent].files += f;
        }
    }
    let order = |id: &usize| std::cmp::Reverse(nodes[*id].bytes);
    large.sort_unstable_by_key(order);
    caches.sort_unstable_by_key(order);
    let summary = Summary {
        root: root.display().to_string(),
        progress: ctl.progress(),
        issues: lock(&ctl.issues).to_owned(),
        ms: started.elapsed().as_millis() as u64,
        logical: nodes[0].logical,
        cache_count: caches.len(),
        cache_bytes,
        largest: large.first().map_or(0, |id| nodes[*id].bytes),
    };
    Ok(Tree {
        root,
        device: meta.dev(),
        nodes,
        home: std::env::home_dir(),
        large,
        caches,
        summary,
    })
}

#[derive(Serialize)]
pub struct Item {
    pub id: usize,
    name: String,
    path: String,
    bytes: u64,
    logical: u64,
    files: u64,
    dir: bool,
    cache: Option<Cache>,
    pub removable: bool,
}
#[derive(Serialize)]
pub struct Page {
    rows: Vec<Item>,
    count: usize,
    crumbs: Vec<Item>,
    total: u64,
}
impl Tree {
    fn path(&self, mut id: usize) -> PathBuf {
        let mut parts = Vec::new();
        while id != 0 {
            let n = &self.nodes[id];
            parts.push(&n.name);
            id = n.parent;
        }
        let mut path = self.root.clone();
        for part in parts.into_iter().rev() {
            path.push(part)
        }
        path
    }
    // Node IDs change on each scan. Restore the nearest surviving directory by path.
    pub fn nearest_dir(&self, path: &Path) -> usize {
        let Ok(parts) = path.strip_prefix(&self.root) else {
            return 0;
        };
        let mut dir = 0;
        for name in parts.iter() {
            let Some(&child) = self.nodes[dir]
                .children
                .iter()
                .find(|&&id| self.nodes[id].dir && self.nodes[id].name == name)
            else {
                break;
            };
            dir = child;
        }
        dir
    }
    fn item(&self, id: usize) -> Item {
        let n = &self.nodes[id];
        let path = self.path(id);
        let removable = id != 0
            && self.home.as_ref().is_some_and(|home| {
                let Ok(relative) = path.strip_prefix(home) else {
                    return false;
                };
                if relative.as_os_str().is_empty()
                    || relative.starts_with(".Trash")
                    || n.name == "Docker.raw"
                    || n.name == "Docker.qcow2"
                {
                    return false;
                }
                // Keep standard home folders and hidden configuration roots out of the trash menu.
                if n.dir && n.cache.is_none() && relative.components().count() == 1 {
                    let name = n.name.to_string_lossy();
                    return !name.starts_with('.')
                        && !matches!(
                            name.as_ref(),
                            "Documents"
                                | "Desktop"
                                | "Downloads"
                                | "Library"
                                | "Applications"
                                | "Pictures"
                                | "Public"
                                | "Music"
                                | "Movies"
                                | "Sites"
                        );
                }
                true
            });
        Item {
            id,
            name: n.name.to_string_lossy().into_owned(),
            path: path.display().to_string(),
            bytes: n.bytes,
            logical: n.logical,
            files: n.files,
            dir: n.dir,
            cache: n.cache.as_deref().copied(),
            removable,
        }
    }
    // Detach the trashed subtree without re-reading the filesystem. Keeping IDs stable
    // lets the UI continue using its current directory and other open results.
    pub fn remove_from_snapshot(&mut self, id: usize, current: usize) -> usize {
        let Some(node) = self.nodes.get(id).filter(|n| !n.removed && id != 0) else {
            return current;
        };
        let (mut parent, bytes, logical, files) =
            (node.parent, node.bytes, node.logical, node.files);
        self.nodes[parent].children.retain(|&child| child != id);
        let mut stack = vec![id];
        while let Some(child) = stack.pop() {
            let entry = &mut self.nodes[child];
            entry.removed = true;
            if entry.dir {
                self.summary.progress.dirs -= 1;
                stack.append(&mut entry.children);
            }
        }

        // Only the ancestor chain changes size. Keep siblings ordered for the treemap.
        loop {
            let entry = &mut self.nodes[parent];
            entry.bytes -= bytes;
            entry.logical -= logical;
            entry.files -= files;
            if parent == 0 {
                break;
            }
            parent = entry.parent;
            let mut siblings = std::mem::take(&mut self.nodes[parent].children);
            siblings.sort_by_key(|&i| std::cmp::Reverse(self.nodes[i].bytes));
            self.nodes[parent].children = siblings;
        }

        self.large.retain(|&i| !self.nodes[i].removed);
        self.caches.retain(|&i| !self.nodes[i].removed);
        self.caches
            .sort_by_key(|&i| std::cmp::Reverse(self.nodes[i].bytes));
        self.summary.cache_count = self.caches.len();
        self.summary.cache_bytes = self.caches.iter().map(|&i| self.nodes[i].bytes).sum();
        self.summary.largest = self.large.first().map_or(0, |&i| self.nodes[i].bytes);
        self.summary.progress.files = self.nodes[0].files;
        self.summary.progress.bytes = self.nodes[0].bytes;
        self.summary.logical = self.nodes[0].logical;

        // A global search may have removed the directory being browsed, or its parent.
        let mut dir = current;
        while let Some(node) = self.nodes.get(dir) {
            if !node.removed && node.dir {
                return dir;
            }
            dir = node.parent;
        }
        0
    }

    pub fn page(
        &self,
        dir: usize,
        mode: &str,
        query: &str,
        offset: usize,
        limit: usize,
        minimum: u64,
    ) -> Result<Page, String> {
        let Some(node) = self.nodes.get(dir).filter(|n| n.dir && !n.removed) else {
            return Err("此目录不存在".into());
        };
        let mut crumbs = vec![];
        let mut at = dir;
        loop {
            crumbs.push(self.item(at));
            if at == 0 {
                break;
            }
            at = self.nodes[at].parent;
        }
        crumbs.reverse();
        let search = query.to_lowercase();
        let mut matches: Vec<usize>;
        let result: &[usize] = match mode {
            "tree" if search.is_empty() => &node.children,
            "tree" => {
                matches = (1..self.nodes.len())
                    .filter(|&i| !self.nodes[i].removed)
                    .filter(|&i| {
                        self.nodes[i]
                            .name
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&search)
                    })
                    .collect();
                matches.sort_unstable_by_key(|&id| std::cmp::Reverse(self.nodes[id].bytes));
                &matches
            }
            "large" | "cache" => {
                let index = if mode == "large" {
                    &self.large
                } else {
                    &self.caches
                };
                let end = index.partition_point(|&id| self.nodes[id].bytes >= minimum);
                if search.is_empty() {
                    &index[..end]
                } else {
                    matches = index[..end]
                        .iter()
                        .copied()
                        .filter(|&id| {
                            let entry = &self.nodes[id];
                            entry
                                .name
                                .to_string_lossy()
                                .to_lowercase()
                                .contains(&search)
                                || entry
                                    .cache
                                    .as_ref()
                                    .is_some_and(|c| c.name.to_lowercase().contains(&search))
                        })
                        .collect();
                    &matches
                }
            }
            _ => return Err("未知视图".into()),
        };
        // The treemap denominator is always this directory, independent of filters.
        let total = node.bytes;
        let rows = result
            .iter()
            .skip(offset)
            .take(limit)
            .map(|&id| self.item(id))
            .collect();
        Ok(Page {
            rows,
            count: result.len(),
            crumbs,
            total,
        })
    }
    pub fn validated(&self, id: usize, action: Action) -> Result<PathBuf, String> {
        let n = self
            .nodes
            .get(id)
            .filter(|n| !n.removed)
            .ok_or("条目不存在")?;
        if matches!(action, Action::Trash) && !self.item(id).removable {
            return Err("该位置仅支持在 Finder 中查看".into());
        }
        let path = self.path(id);
        let fail = "文件已变更，请重新扫描";
        let meta = fs::symlink_metadata(&path).map_err(|_| fail)?;
        if path.canonicalize().map_err(|_| fail)? != path
            || meta.is_symlink()
            || meta.dev() != self.device
            || meta.ino() != n.inode
            || meta.is_dir() != n.dir
        {
            return Err(fail.into());
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests;
