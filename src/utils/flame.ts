import { ChartBar, FlameBar, FlameTreeNode, ThemeMode, formatNumber } from "../types/scanner";

export const BRANCH_PALETTE = [
  "#38bdf8",
  "#8b5cf6",
  "#10b981",
  "#f59e0b",
  "#ec4899",
  "#14b8a6",
  "#6366f1",
  "#f43f5e",
  "#84cc16",
  "#06b6d4",
];

export const EXT_CATEGORY_COLORS: Record<number, string> = {
  0: "#64748b",
  1: "#e11d48",
  2: "#0ea5e9",
  3: "#14b8a6",
  4: "#f59e0b",
  5: "#8b5cf6",
  6: "#22c55e",
  7: "#3b82f6",
  8: "#ec4899",
  9: "#f97316",
};

function mixHex(hex: string, targetRgb: [number, number, number], amount: number): string {
  const clean = hex.replace("#", "");
  if (clean.length !== 6) return hex;
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  const nr = Math.round(r + (targetRgb[0] - r) * amount);
  const ng = Math.round(g + (targetRgb[1] - g) * amount);
  const nb = Math.round(b + (targetRgb[2] - b) * amount);
  return `rgb(${nr}, ${ng}, ${nb})`;
}

export function colorForDiskBar(bar: FlameBar, theme: ThemeMode): string {
  if (bar.is_rest) {
    return theme === "dark" ? "#475569" : "#94a3b8";
  }
  if (bar.depth === 0) {
    return theme === "dark" ? "#475569" : "#94a3b8";
  }
  if (!bar.is_dir && bar.ext_category !== 0) {
    return EXT_CATEGORY_COLORS[bar.ext_category] || "#64748b";
  }
  const base = BRANCH_PALETTE[bar.branch % BRANCH_PALETTE.length];
  if (bar.depth <= 1) return base;
  const amt = Math.min(0.08 * (bar.depth - 1), 0.4);
  return theme === "dark"
    ? mixHex(base, [255, 255, 255], amt)
    : mixHex(base, [15, 23, 42], amt);
}

export function diskBarsToChart(bars: FlameBar[], theme: ThemeMode): ChartBar[] {
  return bars.map((b) => ({
    key: b.is_rest ? `rest-${b.id}-${b.depth}` : String(b.id),
    refId: b.is_rest ? null : b.id,
    name: b.name,
    subtitle: b.is_dir
      ? `${formatNumber(b.file_count)} 文件 · ${formatNumber(b.dir_count)} 目录`
      : b.ext
      ? `.${b.ext}`
      : "文件",
    path: b.path,
    size: b.size,
    depth: b.depth,
    x0: b.x0,
    x1: b.x1,
    color: colorForDiskBar(b, theme),
    canDrill: b.is_dir && b.has_children && !b.is_rest,
    ext: b.ext,
    isRest: b.is_rest,
    isFile: !b.is_dir && !b.is_rest,
  }));
}

export function layoutFlameTree(
  root: FlameTreeNode,
  maxDepth = 8,
  minFraction = 0.002
): ChartBar[] {
  if (root.size <= 0) return [];
  const bars: ChartBar[] = [
    {
      key: root.key,
      refId: root.refId,
      name: root.name,
      subtitle: root.subtitle,
      path: root.path,
      size: root.size,
      depth: 0,
      x0: 0,
      x1: 1,
      color: root.color || "#38bdf8",
      canDrill: !!root.children && root.children.length > 0,
      ext: "",
      isRest: false,
      isFile: false,
    },
  ];

  const queue: Array<{
    node: FlameTreeNode;
    depth: number;
    x0: number;
    x1: number;
    inheritedColor: string;
  }> = [
    {
      node: root,
      depth: 0,
      x0: 0,
      x1: 1,
      inheritedColor: root.color || "#38bdf8",
    },
  ];

  while (queue.length > 0) {
    const cur = queue.shift()!;
    if (cur.depth >= maxDepth || !cur.node.children || cur.node.children.length === 0) {
      continue;
    }
    const parentSize = cur.node.size;
    if (parentSize <= 0) continue;

    const pw = cur.x1 - cur.x0;
    const sorted = [...cur.node.children]
      .filter((c) => c.size > 0)
      .sort((a, b) => b.size - a.size);

    let cursorX = cur.x0;
    let restSize = 0;
    let restCount = 0;

    for (let i = 0; i < sorted.length; i++) {
      const child = sorted[i];
      const cw = pw * (child.size / parentSize);
      if (cw < minFraction) {
        restSize += child.size;
        restCount += 1;
        continue;
      }

      const x0 = cursorX;
      const x1 = cursorX + cw;
      cursorX = x1;

      const color =
        child.color ||
        (cur.depth === 0 ? BRANCH_PALETTE[i % BRANCH_PALETTE.length] : cur.inheritedColor);
      const canDrill = !!child.children && child.children.length > 0;

      bars.push({
        key: child.key,
        refId: child.refId,
        name: child.name,
        subtitle: child.subtitle,
        path: child.path,
        size: child.size,
        depth: cur.depth + 1,
        x0,
        x1,
        color,
        canDrill,
        ext: "",
        isRest: false,
        isFile: !canDrill,
      });

      if (canDrill && cur.depth + 1 < maxDepth) {
        queue.push({
          node: child,
          depth: cur.depth + 1,
          x0,
          x1,
          inheritedColor: color,
        });
      }
    }

    if (restCount > 0) {
      const rw = pw * (restSize / parentSize);
      if (rw >= minFraction) {
        bars.push({
          key: `rest-${cur.node.key}-${cur.depth + 1}`,
          refId: null,
          name: `其他 ${restCount} 项`,
          subtitle: "合并小项",
          path: cur.node.path,
          size: restSize,
          depth: cur.depth + 1,
          x0: cursorX,
          x1: cursorX + rw,
          color: "#64748b",
          canDrill: false,
          ext: "",
          isRest: true,
          isFile: false,
        });
      }
    }
  }

  return bars;
}
