export type ThemeMode = "dark" | "light";

export interface DriveInfo {
  letter: string;
  label: string;
  fs_type: string;
  drive_type: string;
  total_bytes: number;
  free_bytes: number;
  used_bytes: number;
  is_ntfs: boolean;
}

export interface ExtStat {
  ext: string;
  category: number;
  category_name: string;
  color: string;
  total_size: number;
  allocated_size: number;
  file_count: number;
  percent: number;
}

export interface DiskScanSummary {
  root_path: string;
  root_id: number;
  engine: string;
  elapsed_ms: number;
  total_files: number;
  total_dirs: number;
  total_size: number;
  total_allocated: number;
  fallback_reason: string | null;
  is_elevated: boolean;
  ext_stats: ExtStat[];
}

export interface DiskScanProgress {
  scanned_files: number;
  scanned_dirs: number;
  scanned_bytes: number;
  elapsed_ms: number;
  engine: string;
  phase: string;
}

export interface DiskNodeDto {
  id: number;
  parent_id: number | null;
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  allocated: number;
  percent_of_parent: number;
  percent_of_root: number;
  file_count: number;
  dir_count: number;
  ext: string;
  ext_category: number;
  has_children: boolean;
}

export interface DiskChildrenPage {
  items: DiskNodeDto[];
  total_count: number;
  parent_id: number;
}

export interface DiskAncestorDto {
  id: number;
  name: string;
  path: string;
}

export interface FlameBar {
  id: number;
  parent_id: number | null;
  is_rest: boolean;
  name: string;
  path: string;
  size: number;
  depth: number;
  x0: number;
  x1: number;
  is_dir: boolean;
  has_children: boolean;
  ext: string;
  ext_category: number;
  branch: number;
  file_count: number;
  dir_count: number;
}

export interface DiskInsight {
  kind: string;
  tag: string;
  title: string;
  hint: string;
  total_size: number;
  count: number;
  node_id: number;
  sample_path: string;
}

export interface ChartBar {
  key: string;
  refId: number | null;
  name: string;
  subtitle: string;
  path: string;
  size: number;
  depth: number;
  x0: number;
  x1: number;
  color: string;
  canDrill: boolean;
  ext: string;
  isRest: boolean;
  isFile: boolean;
}

export interface FlameTreeNode {
  key: string;
  refId: number | null;
  name: string;
  subtitle: string;
  path: string;
  size: number;
  color?: string;
  children?: FlameTreeNode[];
}

export interface Insight {
  key: string;
  tag: string;
  tone: "warn" | "hot" | "info" | "ok";
  sizeLabel: string;
  title: string;
  sub: string;
  onLocateKey: string;
}

export interface SystemMemoryInfo {
  total_phys: number;
  avail_phys: number;
  used_phys: number;
  memory_load_percent: number;
  commit_total: number;
  commit_limit: number;
  process_count: number;
  captured_at_ms: number;
  is_elevated: boolean;
}

export interface ProcessMemInfo {
  pid: number;
  ppid: number;
  name: string;
  exe_path: string;
  working_set: number;
  private_bytes: number;
  peak_working_set: number;
  pagefile_usage: number;
  paged_pool: number;
  non_paged_pool: number;
  delta_working_set: number;
  delta_private_bytes: number;
  thread_count: number;
  handle_count: number;
  category: string;
  color: string;
  access_denied: boolean;
}

export interface ProcessGroupInfo {
  group_id: string;
  name: string;
  exe_path: string;
  process_count: number;
  pids: number[];
  working_set: number;
  private_bytes: number;
  delta_working_set: number;
  delta_private_bytes: number;
  thread_count: number;
  handle_count: number;
  category: string;
  color: string;
}

export interface RamSnapshotDto {
  system: SystemMemoryInfo;
  processes: ProcessMemInfo[];
  groups: ProcessGroupInfo[];
}

export interface ModuleMemInfo {
  name: string;
  path: string;
  base_addr: string;
  size: number;
}

export interface MemoryRegionInfo {
  base_addr: string;
  size: number;
  region_type: string;
  state: string;
  protect: string;
  mapped_file: string;
}

export interface ProcessMemoryDetail {
  pid: number;
  name: string;
  exe_path: string;
  working_set: number;
  private_bytes: number;
  private_commit: number;
  image_commit: number;
  mapped_commit: number;
  reserved_total: number;
  modules: ModuleMemInfo[];
  top_regions: MemoryRegionInfo[];
  access_denied: boolean;
  note: string | null;
}

export interface ConfirmState {
  title: string;
  message: string;
  confirmLabel: string;
  danger?: boolean;
  onConfirm: () => Promise<void>;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  const digits = idx === 0 ? 0 : val >= 100 ? 1 : 2;
  return `${val.toFixed(digits)} ${units[idx]}`;
}

export function formatDelta(delta: number): string {
  if (!delta) return "0 B";
  const sign = delta > 0 ? "+" : "-";
  return `${sign}${formatBytes(Math.abs(delta))}`;
}

export function formatNumber(n: number): string {
  return new Intl.NumberFormat("zh-CN").format(n);
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  return `${(ms / 1000).toFixed(2)} s`;
}
