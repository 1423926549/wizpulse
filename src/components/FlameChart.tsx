import React, { useCallback, useEffect, useRef, useState } from "react";
import { ChartBar, ThemeMode, formatBytes } from "../types/scanner";

interface FlameChartProps {
  bars: ChartBar[];
  selectedKey: string | null;
  hoveredKey?: string | null;
  highlightExt?: string | null;
  theme: ThemeMode;
  emptyText: string;
  onSelect: (bar: ChartBar) => void;
  onDrill: (bar: ChartBar) => void;
  onUp: () => void;
}

const TIER_H = 30;
const TIER_GAP = 3;
const STEP_H = TIER_H + TIER_GAP;
const PAD_X = 6;
const PAD_Y = 8;

export const FlameChart: React.FC<FlameChartProps> = ({
  bars,
  selectedKey,
  hoveredKey,
  highlightExt,
  theme,
  emptyText,
  onSelect,
  onDrill,
  onUp,
}) => {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [boxSize, setBoxSize] = useState({ width: 0, height: 0 });
  const [internalHover, setInternalHover] = useState<{
    bar: ChartBar;
    cx: number;
    cy: number;
  } | null>(null);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const w = Math.floor(entry.contentRect.width);
      const h = Math.floor(entry.contentRect.height);
      setBoxSize({ width: w, height: h });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const maxDepth = bars.reduce((m, b) => Math.max(m, b.depth), 0);
  const cssWidth = Math.max(100, boxSize.width);
  const cssHeight = Math.max(boxSize.height, (maxDepth + 1) * STEP_H + 38);

  const draw = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas || boxSize.width <= 10 || boxSize.height <= 10) return;

    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.floor(cssWidth * dpr);
    canvas.height = Math.floor(cssHeight * dpr);

    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const styles = getComputedStyle(document.documentElement);
    const bg = styles.getPropertyValue("--canvas-bg").trim() || "#0c111b";
    const muted = styles.getPropertyValue("--text-muted").trim() || "#94a3b8";
    const accent = styles.getPropertyValue("--accent").trim() || "#38bdf8";

    ctx.save();
    ctx.scale(dpr, dpr);
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, cssWidth, cssHeight);

    if (bars.length === 0) {
      ctx.restore();
      return;
    }

    const usableW = Math.max(10, cssWidth - PAD_X * 2);
    const rootSize = Math.max(bars[0]?.size || 1, 1);
    const activeKey = internalHover?.bar.key ?? hoveredKey ?? selectedKey;
    const activeBar = activeKey ? bars.find((b) => b.key === activeKey) || null : null;
    const extNorm = highlightExt ? highlightExt.toLowerCase().replace(/^\./, "") : null;

    for (const b of bars) {
      const rawW = (b.x1 - b.x0) * usableW;
      if (rawW < 1) continue;

      const x = PAD_X + b.x0 * usableW + 1;
      const w = Math.max(1, rawW - 2);
      const y = PAD_Y + b.depth * STEP_H;

      let dimmed = false;
      if (extNorm) {
        if (b.isFile) {
          dimmed = extNorm === "(无扩展名)" ? b.ext !== "" : b.ext.toLowerCase() !== extNorm;
        } else {
          dimmed = false;
        }
      }

      const isActive = activeBar?.key === b.key;
      const isAncestor =
        !!activeBar &&
        b.depth < activeBar.depth &&
        b.x0 <= activeBar.x0 + 1e-9 &&
        b.x1 >= activeBar.x1 - 1e-9;

      ctx.save();
      ctx.globalAlpha = dimmed ? 0.18 : isActive ? 1 : Math.max(0.72, 0.96 - b.depth * 0.03);
      ctx.beginPath();
      ctx.roundRect(x, y, w, TIER_H, 6);
      ctx.fillStyle = b.color;
      ctx.fill();

      if (isActive) {
        ctx.lineWidth = 2;
        ctx.strokeStyle = "#ffffff";
        ctx.stroke();
      } else if (isAncestor) {
        ctx.lineWidth = 1.2;
        ctx.strokeStyle = accent;
        ctx.stroke();
      }

      if (w >= 36) {
        const pct = (b.size / rootSize) * 100;
        ctx.beginPath();
        ctx.rect(x + 4, y, Math.max(0, w - 8), TIER_H);
        ctx.clip();
        ctx.fillStyle = "#ffffff";
        ctx.shadowColor = "rgba(0,0,0,0.65)";
        ctx.shadowBlur = 2;
        ctx.textBaseline = "middle";
        ctx.font = "600 11.5px 'Segoe UI', system-ui, sans-serif";
        if (w >= 70) {
          const text = `${b.name}  ${formatBytes(b.size)} · ${pct.toFixed(1)}%`;
          ctx.fillText(text, x + 6, y + TIER_H / 2);
        } else {
          ctx.fillText(b.name, x + 6, y + TIER_H / 2);
        }
      }
      ctx.restore();
    }

    ctx.fillStyle = muted;
    ctx.font = "500 11.5px 'Segoe UI', system-ui, sans-serif";
    ctx.fillText("单击选中 · 双击下钻 · 右键或点击顶层返回上级", PAD_X + 2, cssHeight - 12);

    ctx.restore();
  }, [bars, boxSize, cssWidth, cssHeight, internalHover, hoveredKey, selectedKey, highlightExt, theme]);

  useEffect(() => {
    draw();
  }, [draw]);

  const hitTest = (clientX: number, clientY: number): ChartBar | null => {
    const canvas = canvasRef.current;
    if (!canvas || bars.length === 0) return null;
    const rect = canvas.getBoundingClientRect();
    const x = clientX - rect.left;
    const y = clientY - rect.top;
    const usableW = Math.max(10, cssWidth - PAD_X * 2);

    for (let i = bars.length - 1; i >= 0; i--) {
      const b = bars[i];
      const bx = PAD_X + b.x0 * usableW + 1;
      const bw = Math.max(1, (b.x1 - b.x0) * usableW - 2);
      const by = PAD_Y + b.depth * STEP_H;
      if (x >= bx && x <= bx + bw && y >= by && y <= by + TIER_H) {
        return b;
      }
    }
    return null;
  };

  const rootSize = Math.max(bars[0]?.size || 1, 1);

  return (
    <div ref={scrollRef} className="flame-scroll-wrap">
      <canvas
        ref={canvasRef}
        className="flame-canvas"
        style={{ width: `${cssWidth}px`, height: `${cssHeight}px` }}
        onMouseMove={(e) => {
          const hit = hitTest(e.clientX, e.clientY);
          if (hit) {
            setInternalHover({ bar: hit, cx: e.clientX, cy: e.clientY });
          } else {
            setInternalHover(null);
          }
        }}
        onMouseLeave={() => setInternalHover(null)}
        onClick={(e) => {
          const hit = hitTest(e.clientX, e.clientY);
          if (!hit) return;
          if (hit.depth === 0) {
            onUp();
          } else {
            onSelect(hit);
          }
        }}
        onDoubleClick={(e) => {
          const hit = hitTest(e.clientX, e.clientY);
          if (hit && hit.canDrill) {
            onDrill(hit);
          }
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          onUp();
        }}
      />
      {bars.length === 0 && <div className="flame-empty">{emptyText}</div>}
      {internalHover && (
        <div
          className="viz-tooltip"
          style={{
            left: Math.min(window.innerWidth - 316, internalHover.cx + 14),
            top: Math.max(12, internalHover.cy - 92),
          }}
        >
          <div className="tt-title">
            <span className="tt-dot" style={{ background: internalHover.bar.color }} />
            <span>{internalHover.bar.name}</span>
          </div>
          <div className="tt-meta mono">
            <span>{formatBytes(internalHover.bar.size)}</span>
            <span>· {((internalHover.bar.size / rootSize) * 100).toFixed(2)}%</span>
          </div>
          {internalHover.bar.subtitle && <div className="tt-sub">{internalHover.bar.subtitle}</div>}
          {internalHover.bar.path && <div className="tt-path">{internalHover.bar.path}</div>}
        </div>
      )}
    </div>
  );
};
