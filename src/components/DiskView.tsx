import React, { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  ChevronRight,
  Download,
  File,
  Folder,
  HardDrive,
  Play,
  Search,
  ShieldAlert,
  Square,
  X,
} from "lucide-react";
import {
  ChartBar,
  ConfirmState,
  DiskAncestorDto,
  DiskChildrenPage,
  DiskInsight,
  DiskNodeDto,
  DiskScanProgress,
  DiskScanSummary,
  DriveInfo,
  FlameBar,
  Insight,
  ThemeMode,
  formatBytes,
  formatDuration,
  formatNumber,
} from "../types/scanner";
import { BRANCH_PALETTE, EXT_CATEGORY_COLORS, diskBarsToChart } from "../utils/flame";
import { CardAction, CardItem, CardList } from "./CardList";
import { FlameChart } from "./FlameChart";
import { InsightStrip } from "./InsightStrip";

interface DiskViewProps {
  theme: ThemeMode;
  isElevated: boolean;
  onToast: (msg: string, isError?: boolean) => void;
  onConfirm: (cfg: ConfirmState) => void;
}

export const DiskView: React.FC<DiskViewProps> = ({
  theme,
  isElevated,
  onToast,
  onConfirm,
}) => {
  const [drives, setDrives] = useState<DriveInfo[]>([]);
  const [targetPath, setTargetPath] = useState<string>("C:\\");
  const [preferMft, setPreferMft] = useState<boolean>(true);
  const [scanning, setScanning] = useState<boolean>(false);
  const [progress, setProgress] = useState<DiskScanProgress | null>(null);
  const [summary, setSummary] = useState<DiskScanSummary | null>(null);

  const [currentNodeId, setCurrentNodeId] = useState<number>(0);
  const [ancestors, setAncestors] = useState<DiskAncestorDto[]>([]);
  const [rows, setRows] = useState<DiskNodeDto[]>([]);
  const [totalRows, setTotalRows] = useState<number>(0);
  const [sortBy, setSortBy] = useState<string>("size");
  const [sortDesc, setSortDesc] = useState<boolean>(true);

  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [hoveredCardKey, setHoveredCardKey] = useState<string | null>(null);
  const [leftTab, setLeftTab] = useState<"dirs" | "exts">("dirs");
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [extFilter, setExtFilter] = useState<string | null>(null);
  const [isSearchMode, setIsSearchMode] = useState<boolean>(false);

  const [rawFlameBars, setRawFlameBars] = useState<FlameBar[]>([]);
  const [diskInsights, setDiskInsights] = useState<DiskInsight[]>([]);
  const [activeInsightKey, setActiveInsightKey] = useState<string | null>(null);

  useEffect(() => {
    invoke<DriveInfo[]>("get_drives")
      .then((list) => {
        setDrives(list);
        if (list.length > 0) {
          const fixed = list.find((d) => d.is_ntfs) || list[0];
          setTargetPath(fixed.letter);
        }
      })
      .catch((e) => onToast(`读取磁盘列表失败: ${e}`, true));

    const unlistenPromise = listen<DiskScanProgress>("disk-scan-progress", (ev) => {
      setProgress(ev.payload);
    });
    return () => {
      unlistenPromise.then((fn) => fn());
    };
  }, [onToast]);

  const fetchFlame = useCallback(async (nodeId: number) => {
    try {
      const bars = await invoke<FlameBar[]>("get_disk_flame", {
        nodeId,
        maxDepth: 14,
        minFraction: 0.0015,
      });
      setRawFlameBars(bars);
    } catch {
      // ignore if not scanned yet
    }
  }, []);

  const loadDirectory = useCallback(
    async (nodeId: number, sortCol = sortBy, desc = sortDesc, limit = 300) => {
      try {
        const [page, chain] = await Promise.all([
          invoke<DiskChildrenPage>("get_disk_children", {
            nodeId,
            offset: 0,
            limit,
            sortBy: sortCol,
            sortDesc: desc,
          }),
          invoke<DiskAncestorDto[]>("get_disk_ancestors", { nodeId }),
        ]);
        setCurrentNodeId(nodeId);
        setRows(page.items);
        setTotalRows(page.total_count);
        setAncestors(chain);
        setIsSearchMode(false);
        await fetchFlame(nodeId);
      } catch (e) {
        onToast(`加载目录失败: ${e}`, true);
      }
    },
    [sortBy, sortDesc, fetchFlame, onToast]
  );

  const handleStartScan = async () => {
    if (!targetPath.trim()) return;
    setScanning(true);
    setProgress(null);
    setExtFilter(null);
    setSearchQuery("");
    setSelectedKey(null);
    setActiveInsightKey(null);
    setLeftTab("dirs");
    try {
      const res = await invoke<DiskScanSummary>("start_disk_scan", {
        targetPath: targetPath.trim(),
        preferMft,
      });
      setSummary(res);
      setCurrentNodeId(res.root_id);

      const [page, chain, bars, insList] = await Promise.all([
        invoke<DiskChildrenPage>("get_disk_children", {
          nodeId: res.root_id,
          offset: 0,
          limit: 300,
          sortBy: "size",
          sortDesc: true,
        }),
        invoke<DiskAncestorDto[]>("get_disk_ancestors", { nodeId: res.root_id }),
        invoke<FlameBar[]>("get_disk_flame", {
          nodeId: res.root_id,
          maxDepth: 14,
          minFraction: 0.0015,
        }),
        invoke<DiskInsight[]>("get_disk_insights"),
      ]);

      setRows(page.items);
      setTotalRows(page.total_count);
      setAncestors(chain);
      setRawFlameBars(bars);
      setDiskInsights(insList);
      setIsSearchMode(false);
      onToast(`扫描完成 (${res.engine}) · 耗时 ${formatDuration(res.elapsed_ms)}`);
    } catch (e) {
      onToast(`${e}`, true);
    } finally {
      setScanning(false);
      setProgress(null);
    }
  };

  const handleCancelScan = async () => {
    await invoke("cancel_disk_scan");
  };

  const runSearch = useCallback(
    async (q: string, ext: string | null) => {
      if (!summary) return;
      if (!q.trim() && !ext) {
        loadDirectory(currentNodeId);
        return;
      }
      try {
        const found = await invoke<DiskNodeDto[]>("search_disk_nodes", {
          query: q,
          extFilter: ext,
          minSize: null,
          limit: 300,
        });
        setRows(found);
        setTotalRows(found.length);
        setIsSearchMode(true);
      } catch (e) {
        onToast(`搜索失败: ${e}`, true);
      }
    },
    [summary, currentNodeId, loadDirectory, onToast]
  );

  useEffect(() => {
    if (!summary) return;
    const t = window.setTimeout(() => {
      runSearch(searchQuery, extFilter);
    }, 180);
    return () => window.clearTimeout(t);
  }, [searchQuery, extFilter, summary, runSearch]);

  const chartBars = useMemo(
    () => diskBarsToChart(rawFlameBars, theme),
    [rawFlameBars, theme]
  );

  const insights: Insight[] = useMemo(
    () =>
      diskInsights.map((d) => ({
        key: `${d.kind}:${d.node_id}`,
        tag: d.tag,
        tone:
          d.kind === "recycle"
            ? "hot"
            : d.kind === "rust_target" || d.kind === "node_modules"
            ? "warn"
            : "info",
        sizeLabel: formatBytes(d.total_size),
        title: d.title,
        sub: d.hint,
        onLocateKey: String(d.node_id),
      })),
    [diskInsights]
  );

  const handleLocateInsight = async (ins: Insight) => {
    const targetId = Number(ins.onLocateKey);
    if (!Number.isFinite(targetId)) return;
    setActiveInsightKey(ins.key);
    setLeftTab("dirs");
    setSearchQuery("");
    setExtFilter(null);
    try {
      const [chain, childrenPage] = await Promise.all([
        invoke<DiskAncestorDto[]>("get_disk_ancestors", { nodeId: targetId }),
        invoke<DiskChildrenPage>("get_disk_children", {
          nodeId: targetId,
          offset: 0,
          limit: 1,
          sortBy: "size",
          sortDesc: true,
        }),
      ]);
      const hasKids = childrenPage.total_count > 0;
      const focusTarget = hasKids
        ? targetId
        : chain.length >= 2
        ? chain[chain.length - 2].id
        : summary?.root_id ?? 0;
      await loadDirectory(focusTarget);
      setSelectedKey(String(targetId));
      onToast(`已定位：${ins.title}`);
    } catch (e) {
      onToast(`定位失败: ${e}`, true);
    }
  };

  const handleOpenExplorer = async (path: string) => {
    try {
      await invoke("open_in_explorer", { path });
    } catch (e) {
      onToast(`${e}`, true);
    }
  };

  const handleDeleteNode = (node: DiskNodeDto) => {
    onConfirm({
      title: "移入回收站确认",
      message: `确定要将「${node.name}」(${formatBytes(node.size)}) 移入 Windows 回收站吗？\n路径：${node.path}`,
      confirmLabel: "移入回收站",
      danger: true,
      onConfirm: async () => {
        await invoke("move_to_recycle_bin", { path: node.path });
        onToast(`已移入回收站: ${node.name}（建议重新扫描以更新统计）`);
      },
    });
  };

  const handleExportCsv = async () => {
    try {
      const saved = await invoke<string>("export_current_csv", { mode: "disk" });
      onToast(`已导出磁盘报告至: ${saved}`);
    } catch (e) {
      onToast(`${e}`, true);
    }
  };

  const handleRelaunchAdmin = async () => {
    try {
      await invoke("relaunch_as_admin");
    } catch (e) {
      onToast(`${e}`, true);
    }
  };

  const handleZoomOut = () => {
    if (ancestors.length > 1) {
      loadDirectory(ancestors[ancestors.length - 2].id);
    }
  };

  const nodeMap = useMemo(() => new Map(rows.map((r) => [String(r.id), r])), [rows]);

  const dirCards: CardItem[] = useMemo(
    () =>
      rows.map((row, idx) => {
        const color = row.is_dir
          ? BRANCH_PALETTE[idx % BRANCH_PALETTE.length]
          : EXT_CATEGORY_COLORS[row.ext_category] || "#64748b";
        return {
          key: String(row.id),
          title: row.name,
          subtitle: row.is_dir
            ? `${formatNumber(row.file_count)} 文件 · ${formatNumber(row.dir_count)} 目录`
            : row.ext
            ? `.${row.ext} · ${row.path}`
            : row.path,
          sizeLabel: formatBytes(row.size),
          pct: row.percent_of_parent,
          color,
          icon: row.is_dir ? <Folder size={15} /> : <File size={15} />,
          canDrill: row.is_dir && row.has_children,
        };
      }),
    [rows]
  );

  const extCards: CardItem[] = useMemo(
    () =>
      (summary?.ext_stats || []).map((st) => ({
        key: st.ext,
        title: st.ext === "(无扩展名)" ? st.ext : `.${st.ext}`,
        subtitle: `${st.category_name} · ${formatNumber(st.file_count)} 个文件`,
        sizeLabel: formatBytes(st.total_size),
        pct: st.percent,
        color: st.color,
        icon: <span className="swatch" style={{ background: st.color }} />,
        badge:
          extFilter === st.ext ? { text: "已高亮", tone: "info" as const } : undefined,
        canDrill: false,
      })),
    [summary, extFilter]
  );

  const focusNode = ancestors[ancestors.length - 1];
  const focusSize = rawFlameBars[0]?.size ?? summary?.total_size ?? 0;

  return (
    <div className="view-shell">
      <div className="bento-toolbar">
        <div className="toolbar-group">
          <HardDrive size={15} className="muted-icon" />
          <select
            className="select-input"
            value={drives.some((d) => d.letter === targetPath) ? targetPath : "__custom__"}
            onChange={(e) => {
              if (e.target.value !== "__custom__") setTargetPath(e.target.value);
            }}
          >
            {drives.map((d) => (
              <option key={d.letter} value={d.letter}>
                {d.letter} {d.label ? `(${d.label})` : ""} · {d.fs_type || "未知"} · 已用{" "}
                {formatBytes(d.used_bytes)} / {formatBytes(d.total_bytes)}
              </option>
            ))}
            {!drives.some((d) => d.letter === targetPath) && (
              <option value="__custom__">自定义目录</option>
            )}
          </select>

          <input
            className="text-input path-input"
            value={targetPath}
            onChange={(e) => setTargetPath(e.target.value)}
            placeholder="输入盘符 (如 C:\) 或任意文件夹路径..."
            onKeyDown={(e) => {
              if (e.key === "Enter" && !scanning) handleStartScan();
            }}
          />

          <label className="checkbox-pill" title="对 NTFS 卷根目录尝试直读 $MFT 主文件表">
            <input
              type="checkbox"
              checked={preferMft}
              onChange={(e) => setPreferMft(e.target.checked)}
            />
            <span>优先 NTFS MFT</span>
          </label>

          {!scanning ? (
            <button className="btn btn-primary" onClick={handleStartScan}>
              <Play size={14} /> 开始扫描
            </button>
          ) : (
            <button className="btn btn-danger" onClick={handleCancelScan}>
              <Square size={14} /> 停止
            </button>
          )}
        </div>

        <div className="toolbar-group">
          {summary && (
            <>
              <span className="badge badge-accent">{summary.engine}</span>
              <span className="stat-pill mono">
                {formatBytes(summary.total_size)} · {formatNumber(summary.total_files)} 文件 ·{" "}
                {formatDuration(summary.elapsed_ms)}
              </span>
              <button className="btn btn-ghost" onClick={handleExportCsv} title="导出 CSV 到下载目录">
                <Download size={14} /> 导出 CSV
              </button>
            </>
          )}
          {!isElevated && (
            <button
              className="btn btn-warn"
              onClick={handleRelaunchAdmin}
              title="以管理员身份重启以开启 NTFS $MFT 极速直读"
            >
              <ShieldAlert size={14} /> 管理员提权
            </button>
          )}
        </div>
      </div>

      {summary?.fallback_reason && (
        <div className="notice-banner">
          <ShieldAlert size={14} />
          <span>{summary.fallback_reason}</span>
        </div>
      )}

      {scanning && progress && (
        <div className="progress-banner">
          <span className="badge badge-accent">{progress.engine}</span>
          <span>{progress.phase}</span>
          <span className="mono">
            已扫 {formatNumber(progress.scanned_files)} 文件 / {formatNumber(progress.scanned_dirs)}{" "}
            目录 · {formatBytes(progress.scanned_bytes)} · {formatDuration(progress.elapsed_ms)}
          </span>
        </div>
      )}

      <InsightStrip
        insights={insights}
        activeKey={activeInsightKey}
        onClick={handleLocateInsight}
      />

      <div className="bento-main-grid">
        <div className="bento-panel">
          <div className="panel-head">
            <div className="breadcrumbs">
              {ancestors.map((anc, i) => (
                <React.Fragment key={anc.id}>
                  {i > 0 && <ChevronRight size={13} className="muted-icon" />}
                  <button
                    className={`crumb-btn ${
                      !isSearchMode && i === ancestors.length - 1 ? "active" : ""
                    }`}
                    onClick={() => loadDirectory(anc.id)}
                  >
                    {anc.name}
                  </button>
                </React.Fragment>
              ))}
              {isSearchMode && (
                <span className="badge badge-info">检索 ({rows.length})</span>
              )}
            </div>

            <div className="panel-tools">
              <div className="segmented compact">
                <button
                  className={leftTab === "dirs" ? "active" : ""}
                  onClick={() => setLeftTab("dirs")}
                >
                  目录
                </button>
                <button
                  className={leftTab === "exts" ? "active" : ""}
                  onClick={() => setLeftTab("exts")}
                >
                  文件类型
                </button>
              </div>
            </div>
          </div>

          {leftTab === "dirs" && (
            <div className="panel-subbar">
              <div className="search-pill">
                <Search size={13} className="muted-icon" />
                <input
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="过滤文件名或关键字..."
                />
                {(searchQuery || extFilter) && (
                  <button
                    className="icon-clear"
                    onClick={() => {
                      setSearchQuery("");
                      setExtFilter(null);
                    }}
                  >
                    <X size={12} />
                  </button>
                )}
              </div>

              <div className="sort-group">
                <select
                  className="select-input compact"
                  value={sortBy}
                  onChange={(e) => {
                    const col = e.target.value;
                    setSortBy(col);
                    if (summary && !isSearchMode) loadDirectory(currentNodeId, col, sortDesc);
                  }}
                >
                  <option value="size">按大小</option>
                  <option value="name">按名称</option>
                  <option value="allocated">按占用空间</option>
                  <option value="files">按文件数</option>
                </select>
                <button
                  className="btn btn-ghost compact"
                  onClick={() => {
                    const next = !sortDesc;
                    setSortDesc(next);
                    if (summary && !isSearchMode) loadDirectory(currentNodeId, sortBy, next);
                  }}
                >
                  {sortDesc ? "降序" : "升序"}
                </button>
              </div>
            </div>
          )}

          {leftTab === "dirs" ? (
            <CardList
              items={dirCards}
              selectedKey={selectedKey}
              onHover={setHoveredCardKey}
              onSelect={(item) => setSelectedKey(item.key)}
              onDrill={(item) => {
                const node = nodeMap.get(item.key);
                if (node && node.is_dir && node.has_children) {
                  loadDirectory(node.id);
                }
              }}
              actions={(item): CardAction[] => {
                const node = nodeMap.get(item.key);
                if (!node) return [];
                const list: CardAction[] = [];
                if (node.is_dir && node.has_children) {
                  list.push({
                    label: "下钻",
                    onClick: () => loadDirectory(node.id),
                  });
                }
                list.push({
                  label: "定位",
                  onClick: () => handleOpenExplorer(node.path),
                });
                list.push({
                  label: "复制",
                  onClick: () => {
                    navigator.clipboard.writeText(node.path);
                    onToast("已复制路径");
                  },
                });
                list.push({
                  label: "回收站",
                  danger: true,
                  onClick: () => handleDeleteNode(node),
                });
                return list;
              }}
              emptyText={
                summary
                  ? "当前目录或过滤条件没有匹配项"
                  : "选择盘符或目录后点击「开始扫描」"
              }
              footer={
                totalRows > rows.length && !isSearchMode ? (
                  <div className="load-more-row">
                    显示前 {rows.length} / {formatNumber(totalRows)} 项 ·{" "}
                    <button
                      className="link-btn"
                      onClick={() =>
                        loadDirectory(currentNodeId, sortBy, sortDesc, rows.length + 500)
                      }
                    >
                      加载更多
                    </button>
                  </div>
                ) : undefined
              }
            />
          ) : (
            <CardList
              items={extCards}
              selectedKey={extFilter}
              onHover={() => {}}
              onSelect={(item) =>
                setExtFilter((prev) => (prev === item.key ? null : item.key))
              }
              onDrill={() => {}}
              actions={(item): CardAction[] => [
                {
                  label: extFilter === item.key ? "取消高亮" : "过滤高亮",
                  onClick: () =>
                    setExtFilter((prev) => (prev === item.key ? null : item.key)),
                },
              ]}
              emptyText="扫描完成后显示各扩展名统计"
            />
          )}
        </div>

        <div className="bento-panel">
          <div className="panel-head">
            <div className="viz-head-left">
              <strong>空间火焰图</strong>
              {focusNode && (
                <span className="muted mono" style={{ fontSize: "12px" }}>
                  {focusNode.name} · {formatBytes(focusSize)}
                </span>
              )}
            </div>
            {extFilter && (
              <button className="link-btn" onClick={() => setExtFilter(null)}>
                清除高亮 ({extFilter === "(无扩展名)" ? extFilter : `.${extFilter}`})
              </button>
            )}
          </div>
          <div className="viz-wrap">
            <FlameChart
              bars={chartBars}
              selectedKey={selectedKey}
              hoveredKey={hoveredCardKey}
              highlightExt={extFilter}
              theme={theme}
              emptyText={
                summary
                  ? "当前目录无可视化数据"
                  : "点击「开始扫描」生成磁盘空间火焰图"
              }
              onSelect={(bar: ChartBar) => setSelectedKey(bar.key)}
              onDrill={(bar: ChartBar) => {
                if (bar.canDrill && bar.refId !== null) {
                  loadDirectory(bar.refId);
                }
              }}
              onUp={handleZoomOut}
            />
          </div>
        </div>
      </div>
    </div>
  );
};
