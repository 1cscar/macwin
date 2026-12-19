import { invoke } from "@tauri-apps/api/core";
import { ReactNode, useEffect, useState } from "react";

/** 24×24 line icons. */
const PATHS = {
  gear: "M12 8.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7ZM12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1",
  keyboard: "M4.5 6h15A2.5 2.5 0 0 1 22 8.5v7a2.5 2.5 0 0 1-2.5 2.5h-15A2.5 2.5 0 0 1 2 15.5v-7A2.5 2.5 0 0 1 4.5 6ZM6 10h.01M9 10h.01M12 10h.01M15 10h.01M18 10h.01M8 14h8",
  camera: "M8.5 5.5h7l1.5 2.5h2.5A1.5 1.5 0 0 1 21 9.5v8a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-8A1.5 1.5 0 0 1 4.5 8H7l1.5-2.5ZM12 10a3.2 3.2 0 1 0 0 6.4 3.2 3.2 0 0 0 0-6.4Z",
  record: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18ZM12 8.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7Z",
  remote: "M4.5 4h15A1.5 1.5 0 0 1 21 5.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 14.5v-9A1.5 1.5 0 0 1 4.5 4ZM8.5 20h7M12 16v4",
  block: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18ZM5.8 5.8l12.4 12.4",
  info: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18ZM12 11v5.5M12 7.6h.01",
  screen: "M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5Z",
  window: "M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5ZM3 9.5h18",
  region: "M3 8V6.5A1.5 1.5 0 0 1 4.5 5H6M10 5h4M18 5h1.5A1.5 1.5 0 0 1 21 6.5V8M21 11v2M21 16v1.5a1.5 1.5 0 0 1-1.5 1.5H18M14 19h-4M6 19H4.5A1.5 1.5 0 0 1 3 17.5V16M3 13v-2",
  speaker: "M4 9.5h3.5L12 5.5v13l-4.5-4H4v-5ZM15.5 9a4 4 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11",
  mic: "M12 3.5a3 3 0 0 1 3 3V12a3 3 0 0 1-6 0V6.5a3 3 0 0 1 3-3ZM6 11.5a6 6 0 0 0 12 0M12 17.5V21",
  cursor: "M6 3.5l12 10-5.5.7 3 5.8-2.4 1.2-3-5.9L6 19V3.5Z",
  folder: "M3 7.5A1.5 1.5 0 0 1 4.5 6h4.6l2 2.5h8.4A1.5 1.5 0 0 1 21 10v7.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-10Z",
  close: "M6.5 6.5l11 11M17.5 6.5l-11 11",
};
export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 16, dot }: { name: IconName; size?: number; dot?: boolean }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d={PATHS[name]} />
      {dot && <circle cx="12" cy="12" r="3.2" fill="#ff453a" stroke="none" />}
    </svg>
  );
}

/** A titled, rounded group of rows. */
export function Group({ title, note, children }: { title?: string; note?: ReactNode; children: ReactNode }) {
  return (
    <section className="group">
      {title && <h2>{title}</h2>}
      <div className="rows">{children}</div>
      {note && <p className="note">{note}</p>}
    </section>
  );
}

export function Row({ label, sub, children, wide }: { label: ReactNode; sub?: ReactNode; children?: ReactNode; wide?: boolean }) {
  return (
    <div className={`row ${wide ? "wide" : ""}`}>
      <div className="row-text">
        <div>{label}</div>
        {sub && <div className="sub">{sub}</div>}
      </div>
      {children && <div className="row-control">{children}</div>}
    </div>
  );
}

export function Switch({ checked, onChange, label, big }: { checked: boolean; onChange: (v: boolean) => void; label: string; big?: boolean }) {
  return <input type="checkbox" role="switch" aria-label={label} className={`switch ${big ? "big" : ""}`} checked={checked} onChange={(e) => onChange(e.target.checked)} />;
}

export function Toggle({ label, sub, checked, onChange }: { label: string; sub?: ReactNode; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <Row label={label} sub={sub}>
      <Switch label={label} checked={checked} onChange={onChange} />
    </Row>
  );
}

export function Popup<T extends string>({ label, sub, value, options, onChange }: { label: string; sub?: string; value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <Row label={label} sub={sub}>
      <span className="popup">
        <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value as T)}>
          {options.map(([v, l]) => (
            <option key={v} value={v}>
              {l}
            </option>
          ))}
        </select>
      </span>
    </Row>
  );
}

export function Slider({ label, value, unit, min, max, step = 1, onChange }: { label: string; value: number; unit: string; min: number; max: number; step?: number; onChange: (v: number) => void }) {
  const fill = `${((value - min) / (max - min)) * 100}%`;
  return (
    <Row label={label}>
      <span className="value">
        {value} {unit}
      </span>
      <input type="range" aria-label={label} style={{ "--fill": fill } as React.CSSProperties} min={min} max={max} step={step} value={value} onChange={(e) => onChange(Number(e.target.value))} />
    </Row>
  );
}

/** Text field that applies on Enter or when it loses focus, not on every key. */
export function Field({ value, onCommit, label, placeholder, className = "" }: { value: string; onCommit: (v: string) => void; label: string; placeholder?: string; className?: string }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  return (
    <input
      className={`field ${className}`}
      aria-label={label}
      placeholder={placeholder}
      spellCheck={false}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => text !== value && onCommit(text)}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        if (e.key === "Escape") setText(value);
      }}
    />
  );
}

/** Save location: opens the Explorer folder picker. */
export function FolderRow({ value, onChange, onError }: { value: string; onChange: (v: string) => void; onError: (e: string) => void }) {
  const desktop = value.trim() === "" || value.toLowerCase() === "desktop";
  const name = desktop ? "桌面" : value.split(/[\\/]/).filter(Boolean).pop() || value;
  const pick = async () => {
    try {
      const dir = await invoke<string | null>("pick_folder", { current: value });
      if (dir) onChange(dir);
    } catch (e) {
      onError(String(e));
    }
  };
  return (
    <Row label="存檔位置">
      <button className="folder" title={desktop ? "桌面" : value} onClick={pick}>
        <Icon name="folder" size={20} />
        <span>{name}</span>
      </button>
      <button className="btn" onClick={pick}>
        選擇…
      </button>
    </Row>
  );
}

export const Keys = ({ k }: { k: string }) => (
  <span className="keys">
    {k.split(" ").map((x, i) => (
      <kbd key={i}>{x}</kbd>
    ))}
  </span>
);
