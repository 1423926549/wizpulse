import React from "react";

export interface CardAction {
  label: string;
  danger?: boolean;
  onClick: () => void;
}

export interface CardItem {
  key: string;
  title: string;
  subtitle: string;
  sizeLabel: string;
  pct: number;
  color: string;
  icon: React.ReactNode;
  badge?: {
    text: string;
    tone: "warn" | "hot" | "info" | "ok";
  };
  canDrill: boolean;
}

interface CardListProps {
  items: CardItem[];
  selectedKey: string | null;
  onHover: (key: string | null) => void;
  onSelect: (item: CardItem) => void;
  onDrill: (item: CardItem) => void;
  actions: (item: CardItem) => CardAction[];
  emptyText: string;
  footer?: React.ReactNode;
}

export const CardList: React.FC<CardListProps> = ({
  items,
  selectedKey,
  onHover,
  onSelect,
  onDrill,
  actions,
  emptyText,
  footer,
}) => {
  if (items.length === 0) {
    return <div className="empty-side">{emptyText}</div>;
  }

  return (
    <div className="card-list">
      {items.map((item) => {
        const cardActions = actions(item);
        const pctWidth = Math.max(2, Math.min(100, item.pct));
        return (
          <div
            key={item.key}
            className={`item-card ${selectedKey === item.key ? "selected" : ""}`}
            onMouseEnter={() => onHover(item.key)}
            onMouseLeave={() => onHover(null)}
            onClick={() => onSelect(item)}
            onDoubleClick={() => {
              if (item.canDrill) onDrill(item);
            }}
          >
            <div className="item-progress-bg" style={{ width: `${pctWidth}%` }} />
            <div className="item-content">
              <div className="item-left">
                <div
                  className="item-icon"
                  style={{ background: `${item.color}22`, color: item.color }}
                >
                  {item.icon}
                </div>
                <div className="item-meta">
                  <div className="item-name">
                    <span className="ellipsis">{item.title}</span>
                    {item.badge && (
                      <span className={`card-badge tone-${item.badge.tone}`}>
                        {item.badge.text}
                      </span>
                    )}
                  </div>
                  <div className="item-sub">{item.subtitle}</div>
                </div>
              </div>
              <div className="item-right">
                <div className="item-size mono">{item.sizeLabel}</div>
                <div className="item-pct mono">{item.pct.toFixed(1)}%</div>
              </div>
            </div>
            {cardActions.length > 0 && (
              <div className="floating-actions" onClick={(e) => e.stopPropagation()}>
                {cardActions.map((act, idx) => (
                  <button
                    key={idx}
                    className={`act-pill ${act.danger ? "danger" : ""}`}
                    onClick={act.onClick}
                  >
                    {act.label}
                  </button>
                ))}
              </div>
            )}
          </div>
        );
      })}
      {footer}
    </div>
  );
};
