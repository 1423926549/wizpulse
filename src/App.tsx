import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Cpu, HardDrive, Moon, ShieldAlert, ShieldCheck, Sun } from "lucide-react";
import { DiskView } from "./components/DiskView";
import { RamView } from "./components/RamView";
import { ConfirmState, ThemeMode } from "./types/scanner";

interface ToastItem {
  id: number;
  message: string;
  isError: boolean;
}

function getInitialTheme(): ThemeMode {
  try {
    return localStorage.getItem("wizpulse-theme") === "light" ? "light" : "dark";
  } catch {
    return "dark";
  }
}

export function App() {
  const [mode, setMode] = useState<"disk" | "ram">("disk");
  const [theme, setTheme] = useState<ThemeMode>(getInitialTheme);
  const [isElevated, setIsElevated] = useState<boolean>(false);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [confirmState, setConfirmState] = useState<ConfirmState | null>(null);
  const [confirmBusy, setConfirmBusy] = useState<boolean>(false);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      localStorage.setItem("wizpulse-theme", theme);
    } catch {
      // ignore storage failure
    }
  }, [theme]);

  useEffect(() => {
    invoke<boolean>("get_elevation_status")
      .then(setIsElevated)
      .catch(() => setIsElevated(false));
  }, []);

  const addToast = useCallback((message: string, isError = false) => {
    const id = Date.now() + Math.random();
    setToasts((prev) => [...prev.slice(-3), { id, message, isError }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 4200);
  }, []);

  const handleConfirmOk = async () => {
    if (!confirmState) return;
    setConfirmBusy(true);
    try {
      await confirmState.onConfirm();
      setConfirmState(null);
    } catch (e) {
      addToast(`${e}`, true);
    } finally {
      setConfirmBusy(false);
    }
  };

  return (
    <div className="app-root">
      <header className="app-header">
        <div className="brand">
          <div className="brand-logo" />
          <span className="brand-name">WizPulse</span>
          <span className="brand-sub">极速磁盘 &amp; 内存空间剖析器</span>
        </div>

        <nav className="mode-tabs">
          <button
            className={`mode-tab ${mode === "disk" ? "active" : ""}`}
            onClick={() => setMode("disk")}
          >
            <HardDrive size={15} />
            <span>磁盘空间 (Disk)</span>
          </button>
          <button
            className={`mode-tab ${mode === "ram" ? "active" : ""}`}
            onClick={() => setMode("ram")}
          >
            <Cpu size={15} />
            <span>运行内存 (RAM)</span>
          </button>
        </nav>

        <div className="header-status">
          <button
            className="theme-btn"
            onClick={() => setTheme((prev) => (prev === "dark" ? "light" : "dark"))}
            title="切换亮色 / 暗色主题"
          >
            {theme === "dark" ? <Moon size={13} /> : <Sun size={13} />}
            <span>{theme === "dark" ? "暗色" : "亮色"}</span>
          </button>

          {isElevated ? (
            <span
              className="elev-badge ok"
              title="已拥有管理员权限：支持 NTFS MFT 直读与完整进程内存读取"
            >
              <ShieldCheck size={14} /> 管理员权限
            </span>
          ) : (
            <span className="elev-badge std" title="标准用户权限：使用多线程目录扫描">
              <ShieldAlert size={14} /> 标准权限
            </span>
          )}
        </div>
      </header>

      <main className="app-main">
        <div className={mode === "disk" ? "tab-pane active" : "tab-pane hidden"}>
          <DiskView
            theme={theme}
            isElevated={isElevated}
            onToast={addToast}
            onConfirm={setConfirmState}
          />
        </div>
        <div className={mode === "ram" ? "tab-pane active" : "tab-pane hidden"}>
          <RamView theme={theme} onToast={addToast} onConfirm={setConfirmState} />
        </div>
      </main>

      {confirmState && (
        <div className="modal-backdrop">
          <div className="modal-card">
            <h3>{confirmState.title}</h3>
            <p className="modal-msg">{confirmState.message}</p>
            <div className="modal-actions">
              <button
                className="btn btn-ghost"
                disabled={confirmBusy}
                onClick={() => setConfirmState(null)}
              >
                取消
              </button>
              <button
                className={`btn ${confirmState.danger ? "btn-danger" : "btn-primary"}`}
                disabled={confirmBusy}
                onClick={handleConfirmOk}
              >
                {confirmBusy ? "执行中..." : confirmState.confirmLabel}
              </button>
            </div>
          </div>
        </div>
      )}

      <div className="toast-stack">
        {toasts.map((t) => (
          <div key={t.id} className={`toast-item ${t.isError ? "error" : ""}`}>
            {t.message}
          </div>
        ))}
      </div>
    </div>
  );
}

export default App;
