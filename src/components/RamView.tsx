import React, { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Activity,
  ChevronRight,
  Cpu,
  Download,
  Layers,
  RefreshCw,
  Search,
  X,
} from "lucide-react";
import {
  ChartBar,
  ConfirmState,
  FlameTreeNode,
  Insight,
  ProcessGroupInfo,
  ProcessMemInfo,
  ProcessMemoryDetail,
  RamSnapshotDto,
  ThemeMode,
  formatBytes,
  formatDelta,
} from "../types/scanner";
import { layoutFlameTree } from "../utils/flame";
import { CardAction, CardItem, CardList } from "./CardList";
import { FlameChart } from "./FlameChart";
import { InsightStrip } from "./InsightStrip";

interface RamViewProps {
  theme: ThemeMode;
  onToast: (msg: string, isError?: boolean) => void;
  onConfirm: (cfg: ConfirmState) => void;
}

const MIB = 1024 * 1024;

export const RamView: React.FC<RamViewProps> = ({ theme, onToast, onConfirm }) => {
  const [snapshot, setSnapshot] = useState<RamSnapshotDto | null>(null);
  const [loading, setLoading] = useState<boolean>(false);
  const [autoInterval, setAutoInterval] = useState<number>(0);
  const [groupByApp, setGroupByApp] = useState<boolean>(true);
  const [metric, setMetric] = useState<"working_set" | "private">("working_set");

  const [selectedGroup, setSelectedGroup] = useState<string | null>(null);
  const [processViewPid, setProcessViewPid] = useState<number | null>(null);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [hoveredCardKey, setHoveredCardKey] = useState<string | null>(null);
  const [activeInsightKey, setActiveInsightKey] = useState<string | null>(null);

  const [searchQuery, setSearchQuery] = useState<string>("");
  const [leftTab, setLeftTab] = useState<"procs" | "detail">("procs");
  const [detail, setDetail] = useState<ProcessMemoryDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState<boolean>(false);
  const [detailSubTab, setDetailSubTab] = useState<"modules" | "regions">("modules");

  const scanRam = useCallback(async () => {
    setLoading(true);
    try {
      const snap = await invoke<RamSnapshotDto>("scan_ram");
      setSnapshot(snap);
    } catch (e) {
      onToast(`内存扫描失败: ${e}`, true);
    } finally {
      setLoading(false);
    }
  }, [onToast]);

  useEffect(() => {
    scanRam();
  }, [scanRam]);

  useEffect(() => {
    if (autoInterval <= 0) return;
    const id = window.setInterval(() => {
      scanRam();
    }, autoInterval);
    return () => window.clearInterval(id);
  }, [autoInterval, scanRam]);

  const inspectPid = useCallback(
    async (pid: number) => {
      setDetailLoading(true);
      try {
        const res = await invoke<ProcessMemoryDetail>("inspect_process_memory", { pid });
        setDetail(res);
      } catch (e) {
        onToast(`进程内存深度分析失败: ${e}`, true);
      } finally {
        setDetailLoading(false);
      }
    },
    [onToast]
  );

  const openProcessView = useCallback(
    async (pid: number) => {
      setProcessViewPid(pid);
      setSelectedKey(`pid-${pid}`);
      await inspectPid(pid);
    },
    [inspectPid]
  );

  const handleTerminateProcess = (pid: number, name: string) => {
    onConfirm({
      title: "结束进程确认",
      message: `确定要强制结束进程「${name}」(PID: ${pid}) 吗？未保存的数据可能会丢失。`,
      confirmLabel: "结束进程",
      danger: true,
      onConfirm: async () => {
        await invoke("terminate_process", { pid });
        onToast(`已结束进程: ${name} (${pid})`);
        if (processViewPid === pid) setProcessViewPid(null);
        await scanRam();
      },
    });
  };

  const handleExportCsv = async () => {
    try {
      const saved = await invoke<string>("export_current_csv", { mode: "ram" });
      onToast(`已导出内存报告至: ${saved}`);
    } catch (e) {
      onToast(`${e}`, true);
    }
  };

  // Compute RAM Insights from live snapshot
  const insights: Insight[] = useMemo(() => {
    if (!snapshot) return [];
    const list: Insight[] = [];
    const usePriv = metric === "private";
    const valOfGroup = (g: ProcessGroupInfo) => (usePriv ? g.private_bytes : g.working_set);

    const topGroup = snapshot.groups[0];
    if (topGroup) {
      list.push({
        key: `grp:${topGroup.group_id}`,
        tag: "最大占用",
        tone: "info",
        sizeLabel: formatBytes(valOfGroup(topGroup)),
        title: topGroup.name,
        sub: `${topGroup.process_count} 个进程 · ${topGroup.category}`,
        onLocateKey: `grp:${topGroup.group_id}`,
      });
    }

    let maxGrowProc: ProcessMemInfo | null = null;
    for (const p of snapshot.processes) {
      if (p.delta_working_set > 50 * MIB) {
        if (!maxGrowProc || p.delta_working_set > maxGrowProc.delta_working_set) {
          maxGrowProc = p;
        }
      }
    }
    if (maxGrowProc) {
      list.push({
        key: `pid-${maxGrowProc.pid}`,
        tag: "增长预警",
        tone: "hot",
        sizeLabel: formatDelta(maxGrowProc.delta_working_set),
        title: `${maxGrowProc.name} (PID ${maxGrowProc.pid})`,
        sub: `当前工作集 ${formatBytes(maxGrowProc.working_set)}`,
        onLocateKey: `pid-${maxGrowProc.pid}`,
      });
    }

    const virtGroup = snapshot.groups.find((g) => /vmmem|docker|wsl/i.test(g.name));
    if (virtGroup) {
      list.push({
        key: `grp:${virtGroup.group_id}`,
        tag: "虚拟化",
        tone: "warn",
        sizeLabel: formatBytes(valOfGroup(virtGroup)),
        title: virtGroup.name,
        sub: "WSL2 / 容器虚拟机内存占用",
        onLocateKey: `grp:${virtGroup.group_id}`,
      });
    }

    const browserGroups = snapshot.groups.filter((g) => g.category === "浏览器");
    if (browserGroups.length > 0) {
      const sum = browserGroups.reduce((s, g) => s + valOfGroup(g), 0);
      const cnt = browserGroups.reduce((s, g) => s + g.process_count, 0);
      list.push({
        key: `cat:browser:${browserGroups[0].group_id}`,
        tag: "浏览器集群",
        tone: "info",
        sizeLabel: formatBytes(sum),
        title: `${browserGroups.map((g) => g.name).slice(0, 2).join(" / ")}`,
        sub: `共 ${cnt} 个多标签与 GPU 进程`,
        onLocateKey: `grp:${browserGroups[0].group_id}`,
      });
    }

    const sysGroups = snapshot.groups.filter((g) => g.category === "系统核心");
    if (sysGroups.length > 0) {
      const sum = sysGroups.reduce((s, g) => s + valOfGroup(g), 0);
      const cnt = sysGroups.reduce((s, g) => s + g.process_count, 0);
      list.push({
        key: `cat:sys:${sysGroups[0].group_id}`,
        tag: "系统核心",
        tone: "ok",
        sizeLabel: formatBytes(sum),
        title: "Windows 系统进程",
        sub: `含内核、服务与安全中心 (${cnt} 项)`,
        onLocateKey: `grp:${sysGroups[0].group_id}`,
      });
    }

    return list.slice(0, 6);
  }, [snapshot, metric]);

  const handleInsightClick = (ins: Insight) => {
    setActiveInsightKey(ins.key);
    setLeftTab("procs");
    setProcessViewPid(null);
    if (ins.onLocateKey.startsWith("grp:")) {
      const gid = ins.onLocateKey.slice(4);
      const grp = snapshot?.groups.find((g) => g.group_id === gid);
      if (grp && grp.process_count > 1 && groupByApp) {
        setSelectedGroup(gid);
        setSelectedKey(`grp:${gid}`);
      } else if (grp && grp.pids.length > 0) {
        setSelectedGroup(null);
        setSelectedKey(`pid-${grp.pids[0]}`);
        inspectPid(grp.pids[0]);
      }
    } else if (ins.onLocateKey.startsWith("pid-")) {
      const pid = Number(ins.onLocateKey.slice(4));
      setSelectedGroup(null);
      setSelectedKey(ins.onLocateKey);
      if (Number.isFinite(pid)) inspectPid(pid);
    }
    onToast(`已定位：${ins.title}`);
  };

  // Build FlameChart bars
  const flameBars: ChartBar[] = useMemo(() => {
    if (!snapshot) return [];
    const usePriv = metric === "private";

    if (processViewPid !== null) {
      if (!detail || detail.pid !== processViewPid || detail.access_denied) {
        return [];
      }
      const modSum = detail.modules.reduce((s, m) => s + m.size, 0);
      const imgBlock = Math.max(detail.image_commit, modSum);
      const total = detail.private_commit + imgBlock + detail.mapped_commit;
      if (total <= 0) return [];

      const children: FlameTreeNode[] = [];

      if (detail.private_commit > 0) {
        const privRegs = detail.top_regions.filter((r) => r.region_type === "Private");
        const regSum = privRegs.reduce((s, r) => s + r.size, 0);
        const privKids: FlameTreeNode[] = privRegs.map((r, i) => ({
          key: `priv-${i}-${r.base_addr}`,
          refId: null,
          name: `${r.base_addr} ${r.protect}`,
          subtitle: "Private Commit",
          path: r.base_addr,
          size: r.size,
          color: "#2563eb",
        }));
        if (detail.private_commit > regSum) {
          privKids.push({
            key: "priv-rest",
            refId: null,
            name: "其余区域",
            subtitle: "较小私有提交页",
            path: detail.exe_path,
            size: detail.private_commit - regSum,
            color: "#60a5fa",
          });
        }
        children.push({
          key: "cat-private",
          refId: null,
          name: "私有内存",
          subtitle: "Private Commit",
          path: detail.exe_path,
          size: detail.private_commit,
          color: "#3b82f6",
          children: privKids,
        });
      }

      if (imgBlock > 0) {
        const mods = detail.modules.slice(0, 80);
        const shownModSum = mods.reduce((s, m) => s + m.size, 0);
        const modKids: FlameTreeNode[] = mods.map((m, i) => ({
          key: `mod-${i}-${m.base_addr}`,
          refId: null,
          name: m.name,
          subtitle: m.base_addr,
          path: m.path,
          size: m.size,
          color: "#7c3aed",
        }));
        if (imgBlock > shownModSum) {
          modKids.push({
            key: "mod-rest",
            refId: null,
            name: "其余区域",
            subtitle: "其余映像页",
            path: detail.exe_path,
            size: imgBlock - shownModSum,
            color: "#a78bfa",
          });
        }
        children.push({
          key: "cat-modules",
          refId: null,
          name: "模块 DLL/EXE",
          subtitle: `${detail.modules.length} 个加载模块`,
          path: detail.exe_path,
          size: imgBlock,
          color: "#8b5cf6",
          children: modKids,
        });
      }

      if (detail.mapped_commit > 0) {
        const mapRegs = detail.top_regions.filter((r) => r.region_type === "Mapped");
        const mapSum = mapRegs.reduce((s, r) => s + r.size, 0);
        const mapKids: FlameTreeNode[] = mapRegs.map((r, i) => {
          const baseName = r.mapped_file
            ? r.mapped_file.split(/[\\/]/).pop() || r.base_addr
            : r.base_addr;
          return {
            key: `map-${i}-${r.base_addr}`,
            refId: null,
            name: baseName,
            subtitle: `${r.protect} · ${r.base_addr}`,
            path: r.mapped_file || r.base_addr,
            size: r.size,
            color: "#0d9488",
          };
        });
        if (detail.mapped_commit > mapSum) {
          mapKids.push({
            key: "map-rest",
            refId: null,
            name: "其余区域",
            subtitle: "较小映射页",
            path: detail.exe_path,
            size: detail.mapped_commit - mapSum,
            color: "#2dd4bf",
          });
        }
        children.push({
          key: "cat-mapped",
          refId: null,
          name: "映射文件",
          subtitle: "Mapped Commit",
          path: detail.exe_path,
          size: detail.mapped_commit,
          color: "#14b8a6",
          children: mapKids,
        });
      }

      const procRoot: FlameTreeNode = {
        key: `pid-${detail.pid}`,
        refId: detail.pid,
        name: `${detail.name} (PID ${detail.pid})`,
        subtitle: "虚拟内存提交分布",
        path: detail.exe_path,
        size: total,
        color: "#475569",
        children,
      };
      return layoutFlameTree(procRoot, 8, 0.002);
    }

    // System or selected group view
    if (selectedGroup) {
      const grpProcs = snapshot.processes.filter(
        (p) => p.name.toLowerCase() === selectedGroup.toLowerCase()
      );
      const sum = grpProcs.reduce(
        (s, p) => s + (usePriv ? p.private_bytes : p.working_set),
        0
      );
      const grpRoot: FlameTreeNode = {
        key: `grp:${selectedGroup}`,
        refId: null,
        name: selectedGroup,
        subtitle: `${grpProcs.length} 个进程`,
        path: grpProcs[0]?.exe_path || "",
        size: sum,
        color: grpProcs[0]?.color || "#38bdf8",
        children: grpProcs.map((p) => ({
          key: `pid-${p.pid}`,
          refId: p.pid,
          name: `PID ${p.pid}`,
          subtitle: `${p.name} · ${p.thread_count} 线程`,
          path: p.exe_path,
          size: usePriv ? p.private_bytes : p.working_set,
          color: p.color,
        })),
      };
      return layoutFlameTree(grpRoot, 8, 0.002);
    }

    if (groupByApp) {
      const sum = snapshot.groups.reduce(
        (s, g) => s + (usePriv ? g.private_bytes : g.working_set),
        0
      );
      const sysRoot: FlameTreeNode = {
        key: "ram-root",
        refId: null,
        name: `已用内存（${usePriv ? "私有内存" : "工作集"}）`,
        subtitle: `${snapshot.system.process_count} 个进程`,
        path: "",
        size: sum,
        color: "#475569",
        children: snapshot.groups.map((g) => {
          if (g.process_count > 1) {
            const kids = snapshot.processes
              .filter((p) => p.name.toLowerCase() === g.group_id.toLowerCase())
              .map((p) => ({
                key: `pid-${p.pid}`,
                refId: p.pid,
                name: `PID ${p.pid}`,
                subtitle: `${p.name} · ${p.thread_count} 线程`,
                path: p.exe_path,
                size: usePriv ? p.private_bytes : p.working_set,
                color: p.color,
              }));
            return {
              key: `grp:${g.group_id}`,
              refId: null,
              name: `${g.name} (${g.process_count})`,
              subtitle: g.category,
              path: g.exe_path,
              size: usePriv ? g.private_bytes : g.working_set,
              color: g.color,
              children: kids,
            };
          }
          const singlePid = g.pids[0] ?? 0;
          return {
            key: `pid-${singlePid}`,
            refId: singlePid,
            name: g.name,
            subtitle: `PID ${singlePid} · ${g.category}`,
            path: g.exe_path,
            size: usePriv ? g.private_bytes : g.working_set,
            color: g.color,
          };
        }),
      };
      return layoutFlameTree(sysRoot, 8, 0.002);
    }

    const procSum = snapshot.processes.reduce(
      (s, p) => s + (usePriv ? p.private_bytes : p.working_set),
      0
    );
    const flatRoot: FlameTreeNode = {
      key: "ram-root",
      refId: null,
      name: `已用内存（${usePriv ? "私有内存" : "工作集"}）`,
      subtitle: `${snapshot.processes.length} 个进程`,
      path: "",
      size: procSum,
      color: "#475569",
      children: snapshot.processes.map((p) => ({
        key: `pid-${p.pid}`,
        refId: p.pid,
        name: `${p.name} (${p.pid})`,
        subtitle: p.category,
        path: p.exe_path,
        size: usePriv ? p.private_bytes : p.working_set,
        color: p.color,
      })),
    };
    return layoutFlameTree(flatRoot, 8, 0.002);
  }, [snapshot, metric, groupByApp, selectedGroup, processViewPid, detail]);

  const sys = snapshot?.system;
  const totalPhys = sys?.total_phys || 1;
  const q = searchQuery.trim().toLowerCase();
  const showingGroups = groupByApp && !selectedGroup;

  const visibleGroups = useMemo(
    () =>
      (snapshot?.groups || []).filter(
        (g) =>
          !q ||
          g.name.toLowerCase().includes(q) ||
          g.category.toLowerCase().includes(q)
      ),
    [snapshot, q]
  );

  const visibleProcs = useMemo(
    () =>
      (snapshot?.processes || []).filter((p) => {
        if (selectedGroup && p.name.toLowerCase() !== selectedGroup.toLowerCase()) {
          return false;
        }
        if (!q) return true;
        return (
          p.name.toLowerCase().includes(q) ||
          String(p.pid).includes(q) ||
          p.category.toLowerCase().includes(q)
        );
      }),
    [snapshot, selectedGroup, q]
  );

  const procCards: CardItem[] = useMemo(() => {
    const usePriv = metric === "private";
    if (showingGroups) {
      return visibleGroups.map((g) => {
        const val = usePriv ? g.private_bytes : g.working_set;
        const delta = usePriv ? g.delta_private_bytes : g.delta_working_set;
        return {
          key: `grp:${g.group_id}`,
          title: g.name,
          subtitle: `${g.process_count} 进程 · ${g.category} · Δ ${formatDelta(delta)}`,
          sizeLabel: formatBytes(val),
          pct: (val / totalPhys) * 100,
          color: g.color,
          icon: <span className="swatch" style={{ background: g.color }} />,
          badge:
            delta > 20 * MIB
              ? { text: formatDelta(delta), tone: "hot" as const }
              : undefined,
          canDrill: true,
        };
      });
    }
    return visibleProcs.map((p) => {
      const val = usePriv ? p.private_bytes : p.working_set;
      const delta = usePriv ? p.delta_private_bytes : p.delta_working_set;
      return {
        key: `pid-${p.pid}`,
        title: p.name,
        subtitle: `PID ${p.pid} · ${p.thread_count} 线程 · Δ ${formatDelta(delta)}`,
        sizeLabel: formatBytes(val),
        pct: (val / totalPhys) * 100,
        color: p.color,
        icon: <span className="swatch" style={{ background: p.color }} />,
        badge:
          delta > 20 * MIB
            ? { text: formatDelta(delta), tone: "hot" as const }
            : undefined,
        canDrill: true,
      };
    });
  }, [showingGroups, visibleGroups, visibleProcs, metric, totalPhys]);

  const handleFlameUp = () => {
    if (processViewPid !== null) {
      setProcessViewPid(null);
    } else if (selectedGroup) {
      setSelectedGroup(null);
    }
  };

  return (
    <div className="view-shell">
      <div className="bento-toolbar">
        <div className="toolbar-group">
          {sys && (
            <div className="ram-meters">
              <div className="meter-box">
                <span className="meter-label">
                  <Cpu size={13} /> 物理内存 {sys.memory_load_percent}%
                </span>
                <div className="meter-track">
                  <div
                    className="meter-fill"
                    style={{ width: `${Math.min(100, sys.memory_load_percent)}%` }}
                  />
                </div>
                <span className="mono meter-val">
                  {formatBytes(sys.used_phys)} / {formatBytes(sys.total_phys)}
                </span>
              </div>
              <div className="meter-box">
                <span className="meter-label">
                  <Activity size={13} /> 提交内存
                </span>
                <div className="meter-track">
                  <div
                    className="meter-fill commit"
                    style={{
                      width: `${Math.min(
                        100,
                        sys.commit_limit > 0 ? (sys.commit_total / sys.commit_limit) * 100 : 0
                      )}%`,
                    }}
                  />
                </div>
                <span className="mono meter-val">
                  {formatBytes(sys.commit_total)} / {formatBytes(sys.commit_limit)}
                </span>
              </div>
            </div>
          )}
        </div>

        <div className="toolbar-group">
          <div className="segmented">
            <button
              className={groupByApp ? "active" : ""}
              onClick={() => {
                setGroupByApp(true);
                setProcessViewPid(null);
              }}
            >
              <Layers size={13} /> 按应用分组
            </button>
            <button
              className={!groupByApp ? "active" : ""}
              onClick={() => {
                setGroupByApp(false);
                setSelectedGroup(null);
                setProcessViewPid(null);
              }}
            >
              全部进程
            </button>
          </div>

          <div className="segmented">
            <button
              className={metric === "working_set" ? "active" : ""}
              onClick={() => setMetric("working_set")}
            >
              工作集
            </button>
            <button
              className={metric === "private" ? "active" : ""}
              onClick={() => setMetric("private")}
            >
              私有内存
            </button>
          </div>

          <select
            className="select-input compact"
            value={autoInterval}
            onChange={(e) => setAutoInterval(Number(e.target.value))}
          >
            <option value={0}>手动刷新</option>
            <option value={2000}>每 2 秒</option>
            <option value={5000}>每 5 秒</option>
          </select>

          <button className="btn btn-primary" onClick={scanRam} disabled={loading}>
            <RefreshCw size={14} className={loading ? "spin" : ""} /> 刷新快照
          </button>

          <button className="btn btn-ghost" onClick={handleExportCsv}>
            <Download size={14} /> 导出 CSV
          </button>
        </div>
      </div>

      <InsightStrip
        insights={insights}
        activeKey={activeInsightKey}
        onClick={handleInsightClick}
      />

      <div className="bento-main-grid">
        <div className="bento-panel">
          <div className="panel-head">
            <div className="breadcrumbs">
              <button
                className={`crumb-btn ${
                  !selectedGroup && processViewPid === null ? "active" : ""
                }`}
                onClick={() => {
                  setSelectedGroup(null);
                  setProcessViewPid(null);
                }}
              >
                全部内存 ({sys?.process_count ?? 0})
              </button>
              {selectedGroup && (
                <>
                  <ChevronRight size={13} className="muted-icon" />
                  <button
                    className={`crumb-btn ${processViewPid === null ? "active" : ""}`}
                    onClick={() => setProcessViewPid(null)}
                  >
                    {selectedGroup}
                  </button>
                </>
              )}
              {processViewPid !== null && (
                <>
                  <ChevronRight size={13} className="muted-icon" />
                  <span className="badge badge-accent">PID {processViewPid}</span>
                </>
              )}
            </div>

            <div className="segmented compact">
              <button
                className={leftTab === "procs" ? "active" : ""}
                onClick={() => setLeftTab("procs")}
              >
                进程
              </button>
              <button
                className={leftTab === "detail" ? "active" : ""}
                onClick={() => setLeftTab("detail")}
              >
                详情
              </button>
            </div>
          </div>

          {leftTab === "procs" && (
            <div className="panel-subbar">
              <div className="search-pill" style={{ width: "100%" }}>
                <Search size={13} className="muted-icon" />
                <input
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="过滤进程名、PID 或分类..."
                />
                {searchQuery && (
                  <button className="icon-clear" onClick={() => setSearchQuery("")}>
                    <X size={12} />
                  </button>
                )}
              </div>
            </div>
          )}

          {leftTab === "procs" ? (
            <CardList
              items={procCards}
              selectedKey={selectedKey}
              onHover={setHoveredCardKey}
              onSelect={(item) => {
                setSelectedKey(item.key);
                if (item.key.startsWith("grp:")) {
                  const gid = item.key.slice(4);
                  const grp = snapshot?.groups.find((g) => g.group_id === gid);
                  if (grp && grp.pids.length > 0) inspectPid(grp.pids[0]);
                } else if (item.key.startsWith("pid-")) {
                  inspectPid(Number(item.key.slice(4)));
                }
              }}
              onDrill={(item) => {
                if (item.key.startsWith("grp:")) {
                  const gid = item.key.slice(4);
                  const grp = snapshot?.groups.find((g) => g.group_id === gid);
                  if (grp && grp.process_count > 1) {
                    setSelectedGroup(gid);
                  } else if (grp && grp.pids.length === 1) {
                    openProcessView(grp.pids[0]);
                  }
                } else if (item.key.startsWith("pid-")) {
                  openProcessView(Number(item.key.slice(4)));
                }
              }}
              actions={(item): CardAction[] => {
                if (item.key.startsWith("grp:")) {
                  const gid = item.key.slice(4);
                  const grp = snapshot?.groups.find((g) => g.group_id === gid);
                  if (!grp) return [];
                  const acts: CardAction[] = [];
                  if (grp.process_count > 1) {
                    acts.push({
                      label: "下钻",
                      onClick: () => setSelectedGroup(gid),
                    });
                  } else if (grp.pids.length === 1) {
                    acts.push({
                      label: "下钻",
                      onClick: () => openProcessView(grp.pids[0]),
                    });
                  }
                  if (grp.pids.length > 0) {
                    acts.push({
                      label: "剖析",
                      onClick: () => {
                        inspectPid(grp.pids[0]);
                        setLeftTab("detail");
                      },
                    });
                  }
                  if (grp.process_count === 1 && grp.pids.length === 1) {
                    acts.push({
                      label: "结束进程",
                      danger: true,
                      onClick: () => handleTerminateProcess(grp.pids[0], grp.name),
                    });
                  }
                  return acts;
                }
                const pid = Number(item.key.slice(4));
                const proc = snapshot?.processes.find((p) => p.pid === pid);
                return [
                  {
                    label: "下钻",
                    onClick: () => openProcessView(pid),
                  },
                  {
                    label: "剖析",
                    onClick: () => {
                      inspectPid(pid);
                      setLeftTab("detail");
                    },
                  },
                  {
                    label: "结束进程",
                    danger: true,
                    onClick: () => handleTerminateProcess(pid, proc?.name || `PID ${pid}`),
                  },
                ];
              }}
              emptyText="暂无匹配的进程记录"
            />
          ) : (
            <div className="inspector-body">
              {detailLoading ? (
                <div className="empty-side">正在分析虚拟内存页与加载模块...</div>
              ) : !detail ? (
                <div className="empty-side">点击左侧任意进程，查看 DLL 模块与私有/映射内存分布</div>
              ) : detail.access_denied ? (
                <div className="empty-side">
                  <p>
                    <strong>{detail.name}</strong> (PID {detail.pid})
                  </p>
                  <p className="warn-text">{detail.note || "拒绝访问受保护进程"}</p>
                </div>
              ) : (
                <>
                  <div className="inspector-header">
                    <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                      <span>
                        <strong>{detail.name}</strong>{" "}
                        <span className="mono muted">PID {detail.pid}</span>
                      </span>
                      <button
                        className="link-btn"
                        onClick={() => openProcessView(detail.pid)}
                      >
                        在火焰图中查看
                      </button>
                    </div>
                    <div className="mono small-stat">
                      私有 {formatBytes(detail.private_commit)} · 镜像{" "}
                      {formatBytes(detail.image_commit)} · 映射 {formatBytes(detail.mapped_commit)}
                    </div>
                  </div>

                  <div className="seg-bar">
                    {(() => {
                      const sum =
                        detail.private_commit + detail.image_commit + detail.mapped_commit || 1;
                      return (
                        <>
                          <div
                            style={{
                              width: `${(detail.private_commit / sum) * 100}%`,
                              background: "#3b82f6",
                            }}
                            title={`Private: ${formatBytes(detail.private_commit)}`}
                          />
                          <div
                            style={{
                              width: `${(detail.image_commit / sum) * 100}%`,
                              background: "#8b5cf6",
                            }}
                            title={`Image: ${formatBytes(detail.image_commit)}`}
                          />
                          <div
                            style={{
                              width: `${(detail.mapped_commit / sum) * 100}%`,
                              background: "#14b8a6",
                            }}
                            title={`Mapped: ${formatBytes(detail.mapped_commit)}`}
                          />
                        </>
                      );
                    })()}
                  </div>

                  <div className="inspector-tabs">
                    <button
                      className={detailSubTab === "modules" ? "active" : ""}
                      onClick={() => setDetailSubTab("modules")}
                    >
                      加载模块 ({detail.modules.length})
                    </button>
                    <button
                      className={detailSubTab === "regions" ? "active" : ""}
                      onClick={() => setDetailSubTab("regions")}
                    >
                      虚拟内存段 (Top {detail.top_regions.length})
                    </button>
                  </div>

                  <div className="inspector-list">
                    {detailSubTab === "modules"
                      ? detail.modules.map((m, idx) => (
                          <div key={`${m.base_addr}-${idx}`} className="insp-card" title={m.path}>
                            <div className="insp-card-left">
                              <strong className="ellipsis">{m.name}</strong>
                              <span className="mono muted" style={{ fontSize: "11px" }}>
                                {m.base_addr}
                              </span>
                            </div>
                            <span className="mono">{formatBytes(m.size)}</span>
                          </div>
                        ))
                      : detail.top_regions.map((r, idx) => (
                          <div
                            key={`${r.base_addr}-${idx}`}
                            className="insp-card"
                            title={r.mapped_file || r.base_addr}
                          >
                            <div className="insp-card-left">
                              <span>
                                <span className={`tag-type ${r.region_type.toLowerCase()}`}>
                                  {r.region_type}
                                </span>{" "}
                                <span className="mono">{r.protect}</span>
                              </span>
                              <span className="mono muted" style={{ fontSize: "11px" }}>
                                {r.base_addr}
                              </span>
                            </div>
                            <span className="mono">{formatBytes(r.size)}</span>
                          </div>
                        ))}
                  </div>
                </>
              )}
            </div>
          )}
        </div>

        <div className="bento-panel">
          <div className="panel-head">
            <div className="viz-head-left">
              <strong>空间火焰图</strong>
              <span className="muted mono" style={{ fontSize: "12px" }}>
                {processViewPid !== null
                  ? `进程内部内存映射 · PID ${processViewPid}`
                  : selectedGroup
                  ? `${selectedGroup} 进程分布`
                  : "全局 RAM 内存占用"}
              </span>
            </div>
            {(selectedGroup || processViewPid !== null) && (
              <button className="link-btn" onClick={handleFlameUp}>
                ↩ 返回上一级
              </button>
            )}
          </div>
          <div className="viz-wrap">
            <FlameChart
              bars={flameBars}
              selectedKey={selectedKey}
              hoveredKey={hoveredCardKey}
              theme={theme}
              emptyText={
                processViewPid !== null && detail?.access_denied
                  ? detail.note || "拒绝访问受保护进程"
                  : "正在采集系统 RAM 内存数据..."
              }
              onSelect={(bar: ChartBar) => {
                setSelectedKey(bar.key);
                if (bar.key.startsWith("pid-") && bar.refId !== null) {
                  inspectPid(bar.refId);
                } else if (bar.key.startsWith("grp:")) {
                  const gid = bar.key.slice(4);
                  const grp = snapshot?.groups.find((g) => g.group_id === gid);
                  if (grp && grp.pids.length > 0) inspectPid(grp.pids[0]);
                }
              }}
              onDrill={(bar: ChartBar) => {
                if (processViewPid !== null) return;
                if (bar.key.startsWith("grp:")) {
                  setSelectedGroup(bar.key.slice(4));
                } else if (bar.key.startsWith("pid-") && bar.refId !== null) {
                  openProcessView(bar.refId);
                }
              }}
              onUp={handleFlameUp}
            />
          </div>
        </div>
      </div>
    </div>
  );
};
