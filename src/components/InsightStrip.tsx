import React from "react";
import { Insight } from "../types/scanner";

interface InsightStripProps {
  insights: Insight[];
  activeKey: string | null;
  onClick: (insight: Insight) => void;
}

export const InsightStrip: React.FC<InsightStripProps> = ({
  insights,
  activeKey,
  onClick,
}) => {
  if (insights.length === 0) {
    return <div className="diag-placeholder">扫描后自动生成空间大户诊断</div>;
  }

  return (
    <section
      className="diag-strip"
      style={{ gridTemplateColumns: `repeat(${Math.min(6, insights.length)}, minmax(150px, 1fr))` }}
    >
      {insights.slice(0, 6).map((ins) => (
        <div
          key={ins.key}
          className={`diag-card ${activeKey === ins.key ? "active" : ""}`}
          onClick={() => onClick(ins)}
          title={ins.sub}
        >
          <div className="diag-top">
            <span className={`diag-tag tone-${ins.tone}`}>{ins.tag}</span>
            <span className="diag-size mono">{ins.sizeLabel}</span>
          </div>
          <div className="diag-title">{ins.title}</div>
          <div className="diag-sub">{ins.sub}</div>
        </div>
      ))}
    </section>
  );
};
