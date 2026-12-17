# WizPulse

**WizPulse** 是一款基于 **Rust + Tauri v2 + React + TypeScript** 开发的 Windows 极速磁盘空间与运行内存（RAM）可视化扫描器，采用现代 **空间火焰图（Icicle / Flame Chart）** 与 Bento 卡片式交互界面。

## 核心特性

- **双引擎磁盘扫描（Disk Mode）**
  - **NTFS `$MFT` 主文件表直读**：管理员权限下直接读取卷设备主文件表，秒级索引海量文件与目录。
  - **Win32 多线程并行目录扫描**：普通权限或任意子目录自动回退至 `FindFirstFileExW` + `rayon` 并行扫描，安全跳过符号链接与联接点。
- **RAM 进程与虚拟内存深度剖析（RAM Mode）**
  - 实时采集系统物理内存、提交内存、各应用组与进程的工作集（Working Set）、私有内存及两次快照间的增量变化（`Delta Δ`）。
  - 支持深入单进程内部，枚举加载的 DLL/EXE 模块及 `Private / Image / Mapped` 提交虚拟内存段。
- **空间火焰图（Flame Chart）与智能大户诊断**
  - 高 DPI 自适应火焰图支持悬停提示、祖先链联动高亮、扩展名高亮过滤、单击选中与双击下钻。
  - 自动识别回收站、Rust `target/` 构建缓存、`node_modules`、包管理器缓存、虚拟机镜像与聊天软件缓存，一键定位。
- **实用操作与双主题**
  - 支持亮色 / 暗色主题一键切换、资源管理器定位、安全移入回收站、结束进程及导出 UTF-8 BOM CSV 报告。

## 下载使用

前往 [Releases](https://github.com/1423926549/wizpulse/releases) 下载：
- `WizPulse_0.1.0_x64-setup.exe`：Windows 标准安装程序（`currentUser` 模式）
- `WizPulse_0.1.0_x64-portable.exe`：绿色单文件便携版（无需安装，双击即用）

> 提示：Windows 10 / 11 可直接运行；如需使用 NTFS `$MFT` 直读或查看受保护系统进程的虚拟内存段，可在右上角点击「管理员提权」。

## 本地开发与构建

```powershell
npm.cmd install
npx.cmd tauri dev
```

打包 Release 安装包：

```powershell
npx.cmd tauri build --bundles nsis
```
