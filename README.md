# DiskScope

macOS 本地磁盘与内存占用分析工具。Rust 负责扫描和统计，Tauri 2 提供桌面窗口，Vue 3 和 D3 展示结果。当前安装包面向 Apple Silicon 和 macOS 13 及以上版本。

## 快速使用

1. 打开 DiskScope。首页读取本机数据卷容量，启动时不会遍历磁盘。
2. 按 **⌘ O** 选择文件夹，或从首页选择个人目录、下载、资源库、应用程序等常用位置。扫描数据卷会遍历本机数据卷上可访问的目录，可能触发 macOS 权限提示，可以暂停或取消。
3. 在「空间分析」中点击目录或彩色方块进入下一级，按 **⌘ ↑** 返回。方块面积表示占用空间，显示最大的 48 项，其他项目及目录自身占用合并为灰色区域。按 **⌘ F** 在整个扫描范围内搜索文件或目录名，按 **Esc** 清空搜索。
4. 在「大文件」按占用量筛选，在「开发缓存」查看 Node.js、Rust、Go、Python、Xcode、Gradle、Homebrew 等依赖和构建目录。展开详情可复制路径或在 Finder 中定位。
5. 文件变动后点击「重新扫描」。应用不持续监听文件变化。只有最近 6 个成功扫描的根路径与主题偏好由界面保存在本机，侧栏可清空路径记录。文件索引保留在内存中，退出即释放。

## 内存分析

从侧栏打开「内存分析」即可查看本机进程，无需先扫描磁盘。页面每 3 秒更新一次，切换页面后停止采样。可以暂停或手动刷新。采样结果只保留在内存中。

- 顶部按匿名内存、联动内存和压缩器实际占用估算已用物理内存。其余部分包括缓存和空闲内存。内存压力取自 macOS，已用交换空间单独显示。1 GiB 等于 1024 MiB。
- 进程按内存占用降序排列。点击「变化」查看自上次采样以来的增减。按 **⌘ F** 搜索进程名或 PID，按 **Esc** 清空。可筛选我的进程或可强制结束的进程。
- 优先读取 macOS 的进程内存占用量（`phys_footprint`）。带星号的项目使用常驻内存（RSS），可能包含共享页面，不能直接将各行相加估算系统用量。已退出或无法读取的进程可能不在列表中。
- 点击「强制结束」后，在系统弹窗中核对进程名、PID 和路径。确认会发送 **SIGKILL**，未保存的数据可能丢失。请先尝试正常退出应用。程序不会提权，只允许结束当前用户的普通进程。DiskScope 自身、部分系统服务和无法核实身份的进程受到保护。确认后会再次核对进程身份，操作只刷新内存页面。

## 计量与清理

- 扫描只读取目录项和元数据。按文件系统分配的块数乘以 512 字节统计，1 GB 等于 10 亿字节。逻辑大小是文件长度之和。APFS 克隆、快照、稀疏文件及系统保留空间会影响实际可释放容量。
- 扫描过程中跳过符号链接、其他设备挂载点和特殊文件。同一设备上的硬链接按 inode 只计算一次，占用归入最先访问的路径。扫描详情显示访问异常总数及前 40 条记录。
- 开发缓存按路径和标志文件识别，嵌套项只计最外层。项目依赖可能包含本地改动。Docker 虚拟磁盘可能包含业务数据，请使用 Docker Desktop 管理。
- 在列表行或空间分布方块上右键选择「删除（移到废纸篓）…」，可以移除个人目录下的文件、普通项目文件夹和开发缓存。扫描根本身、个人目录下的文稿和桌面等标准目录、废纸篓里的项目和 Docker 虚拟磁盘受到保护。从数据卷路径扫描时可在 Finder 中定位项目。
- 清理前会弹出系统确认框，并再次检查路径、设备号与 inode。移入后只更新内存中的目录、排行和统计，保留当前位置与筛选条件，不会自动重新扫描。点击右上角「重新扫描」可重新读取磁盘，包括其他程序的改动和硬链接的占用变化。应用不会清空废纸篓，移入后仍会占用空间。如需恢复，可从废纸篓手动拖回原位置。

## 构建和验证

安装 Xcode 命令行工具、稳定版 Rust 和 Node.js 22.12 以上版本。在项目根目录执行以下命令。

```sh
npm ci
npm run tauri dev
```

开发窗口使用 Vite 的 1420 端口。独立应用无需 Node.js 或后台服务。执行以下命令运行检查并构建本机架构的应用。

```sh
(cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test)
npm run app
open src-tauri/target/release/bundle/macos/DiskScope.app
```

Rust 扫描逻辑在 `src-tauri/src/scan.rs`，任务管理和系统操作在 `src-tauri/src/main.rs`。界面入口为 `src/App.vue`。本地构建没有经过 Apple 公证。

## Apple Silicon 自动构建与发布

[GitHub Actions](https://github.com/wmm1996528/DiskScope/actions/workflows/macos-arm64.yml) 在原生 arm64 的 macOS 运行器上构建。工作流只生成 Apple Silicon 版本，支持 macOS 13 及以上系统。

- 推送到 `main` 或在 Actions 中选择 **Run workflow** 会构建并测试应用。打开成功的运行记录，在 **Artifacts** 下载 `DiskScope-macOS-arm64`，保留期为 14 天。
- 推送格式为 `v主版本.次版本.修订号` 的标签时，构建脚本会将标签中的版本号写入应用。测试通过后，工作流在 [Releases](https://github.com/wmm1996528/DiskScope/releases) 发布 ZIP 和 SHA-256 校验文件。
- 构建使用 ad hoc 签名，未经 Apple 公证。macOS 可能阻止首次打开。下载后可在文件所在目录执行 `shasum -a 256 -c DiskScope-macOS-arm64.zip.sha256` 校验 ZIP。

维护者发布版本时，在准备发布的提交上执行以下命令。示例使用未发布过的版本号 `v0.1.0`，后续发布请递增版本。

```sh
git tag -a v0.1.0 -m "DiskScope v0.1.0"
git push origin v0.1.0
```

本地可以运行相同的打包脚本。默认版本来自 `src-tauri/tauri.conf.json`，也可用 `npm run build:macos -- v0.1.0` 在本地验证特定版本。产物位于 `artifacts/`。

```sh
rustup target add aarch64-apple-darwin
npm ci
npm run build:macos
```
