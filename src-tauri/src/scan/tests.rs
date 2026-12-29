use super::*;
use std::os::unix::fs::symlink;
use std::sync::atomic::AtomicUsize;
static N: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "diskscope-{}-{}",
            std::process::id(),
            N.fetch_add(1, Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn scan(&self) -> Tree {
        scan(&self.0, Arc::default()).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}
#[test]
fn allocation_links_and_caches() {
    let dir = Fixture::new();
    let root = &dir.0;
    fs::create_dir_all(root.join("repo/node_modules/mod/node_modules")).unwrap();
    let data = root.join("repo/node_modules/mod/a.bin");
    fs::write(&data, [23; 8192]).unwrap();
    fs::hard_link(&data, root.join("repo/node_modules/mod/b.bin")).unwrap();
    symlink(root, root.join("repo/back")).unwrap();
    fs::File::create(root.join("sparse"))
        .unwrap()
        .set_len(64 << 20)
        .unwrap();
    let tree = dir.scan();
    let s = &tree.summary;
    assert_eq!(s.progress.files, 2);
    assert_eq!(s.progress.links, 1);
    assert_eq!(s.progress.duplicates, 1);
    assert_eq!(s.logical, (64 << 20) + 8192);
    assert_eq!(s.progress.bytes, tree.nodes[0].bytes);
    assert_eq!(s.cache_count, 1);
    assert!(s.cache_bytes >= fs::metadata(&data).unwrap().blocks() * 512);
    assert_eq!(tree.page(0, "large", "bin", 0, 120, 0).unwrap().count, 1);
    assert_eq!(
        tree.page(0, "cache", "", 0, 120, 0).unwrap().rows[0].files,
        1
    );
    assert!(tree.validated(0, Action::Trash).is_err());
}
#[test]
fn paging_and_stale_entries() {
    let fixture = Fixture::new();
    for i in 0..279 {
        fs::write(fixture.0.join(format!("demo-{i}")), [i as u8; 1024]).unwrap();
    }
    let tree = fixture.scan();
    let page = tree.page(0, "tree", "", 120, 120, 0).unwrap();
    assert_eq!(page.rows.len(), 120);
    assert_eq!(page.count, 279);
    let id = page.rows[0].id;
    let path = tree.validated(id, Action::Reveal).unwrap();
    fs::rename(&path, fixture.0.join("replacement")).unwrap();
    symlink("replacement", &path).unwrap();
    assert!(tree.validated(id, Action::Reveal).is_err());
    assert!(tree.page(123456, "tree", "", 0, 120, 0).is_err());
}
#[test]
fn ranked_filters_and_unicode_search() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.0.join("node_modules")).unwrap();
    fs::write(fixture.0.join("node_modules/测试.BIN"), [23; 65536]).unwrap();
    fs::write(fixture.0.join("small.bin"), [21; 4096]).unwrap();
    let tree = fixture.scan();
    let all = tree.page(0, "large", ".bin", 0, 120, 0).unwrap();
    assert_eq!(all.count, 2);
    assert_eq!(all.rows[0].name, "测试.BIN");
    let biggest = all.rows[0].bytes;
    assert_eq!(tree.page(0, "large", "", 0, 120, biggest).unwrap().count, 1);
    assert_eq!(
        tree.page(0, "large", "", 0, 120, biggest + 1)
            .unwrap()
            .count,
        0
    );
    assert_eq!(tree.page(0, "tree", "测试", 0, 120, 0).unwrap().count, 1);
    assert_eq!(
        tree.page(0, "cache", "node.js", 0, 120, 0).unwrap().count,
        1
    );
}
#[test]
fn ordinary_directory_trash_and_protected_paths() {
    let fixture = Fixture::new();
    let home = fixture.0.canonicalize().unwrap();
    let project = home.join("Documents/示例工程");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("file.txt"), "sample").unwrap();
    fs::write(project.join("Docker.raw"), "sample").unwrap();
    fs::create_dir_all(home.join(".Trash/old")).unwrap();
    let mut tree = fixture.scan();
    tree.home = Some(home.clone());
    let id = tree.nearest_dir(&project);
    assert_eq!(tree.validated(id, Action::Trash).unwrap(), project);
    assert_eq!(tree.nearest_dir(&project.join("gone")), id);
    assert_eq!(tree.nearest_dir(Path::new("/outside")), 0);
    for name in ["Documents", ".Trash", ".Trash/old"] {
        let protected = tree.nearest_dir(&home.join(name));
        assert_ne!(protected, 0);
        assert!(tree.validated(protected, Action::Trash).is_err());
    }
    let files = tree.page(id, "tree", "", 0, 120, 0).unwrap();
    assert_eq!(files.count, 2);
    for file in files.rows {
        assert_eq!(file.removable, file.name == "file.txt");
    }
    fs::rename(&project, home.join("moved")).unwrap();
    symlink(home.join("moved"), &project).unwrap();
    assert!(tree.validated(id, Action::Trash).is_err());
}

#[test]
fn remove_from_snapshot_without_rescan() {
    let fixture = Fixture::new();
    let root = fixture.0.canonicalize().unwrap();
    let deps = root.join("repo/node_modules");
    let nested = deps.join("module");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("removed.bin"), [5; 65536]).unwrap();
    fs::write(deps.join("remaining.bin"), [5; 4096]).unwrap();
    fs::write(root.join("keep"), [5; 16384]).unwrap();
    let mut tree = fixture.scan();
    let repo = tree.nearest_dir(&root.join("repo"));
    let cache = tree.nearest_dir(&deps);
    let child = tree.nearest_dir(&nested);
    let file = tree.large[0];
    let initial_bytes = tree.summary.progress.bytes;
    let initial_cache = tree.summary.cache_bytes;
    let removed_bytes = tree.nodes[file].bytes;
    let duration = tree.summary.ms;

    // An external change must stay invisible until the user requests another scan.
    fs::write(root.join("external"), "new file").unwrap();
    assert_eq!(tree.remove_from_snapshot(file, child), child);
    assert_eq!(tree.summary.progress.bytes, initial_bytes - removed_bytes);
    assert_eq!(tree.summary.progress.files, 2);
    assert_eq!(tree.summary.logical, 20480);
    assert_eq!(tree.summary.cache_bytes, initial_cache - removed_bytes);
    assert_eq!(tree.summary.largest, tree.nodes[tree.large[0]].bytes);
    assert_eq!(
        tree.page(0, "tree", "external", 0, 120, 0).unwrap().count,
        0
    );
    assert_eq!(tree.page(0, "tree", "removed", 0, 120, 0).unwrap().count, 0);
    assert!(tree.validated(file, Action::Reveal).is_err());
    assert_eq!(
        tree.page(0, "tree", "", 0, 120, 0).unwrap().rows[0].name,
        "keep"
    );
    assert_eq!(tree.remove_from_snapshot(cache, child), repo);
    assert_eq!(tree.summary.progress.dirs, 2);
    assert_eq!(tree.summary.progress.files, 1);
    assert_eq!(tree.summary.cache_count, 0);
    assert_eq!(tree.summary.cache_bytes, 0);
    assert_eq!(tree.summary.ms, duration);
    assert!(tree.page(child, "tree", "", 0, 120, 0).is_err());
    assert_eq!(tree.page(repo, "tree", "", 0, 120, 0).unwrap().count, 0);
    assert_eq!(tree.page(0, "large", "", 0, 120, 0).unwrap().count, 1);
    assert_eq!(tree.page(0, "cache", "", 0, 120, 0).unwrap().count, 0);
    assert_eq!(tree.page(0, "tree", "module", 0, 120, 0).unwrap().count, 0);
    assert_eq!(tree.remove_from_snapshot(cache, repo), repo);
    assert_eq!(tree.summary.progress.files, 1);
}

#[test]
fn cancel_even_when_paused() {
    let dir = Fixture::new();
    let ctl = Arc::new(Control::default());
    ctl.paused.store(true, Relaxed);
    ctl.cancel.store(true, Relaxed);
    assert!(scan(&dir.0, ctl).is_err());
}
