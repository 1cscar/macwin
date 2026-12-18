import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useRef, useState } from "react";

type Tool = "pen" | "highlight" | "rect" | "arrow" | "text" | "mosaic";
type Pt = { x: number; y: number };
type Shape =
  | { kind: "pen" | "highlight"; color: string; width: number; points: Pt[] }
  | { kind: "rect" | "arrow" | "mosaic"; color: string; width: number; a: Pt; b: Pt }
  | { kind: "text"; color: string; size: number; at: Pt; text: string };

const COLORS = ["#ef4444", "#2563eb", "#facc15", "#22c55e", "#111827", "#ffffff"];
const WIDTHS = [3, 6, 12];
const TOOLS: [Tool, string, string][] = [
  ["pen", "✎", "畫筆"],
  ["highlight", "▬", "螢光筆"],
  ["rect", "▭", "方框"],
  ["arrow", "➜", "箭頭"],
  ["text", "T", "文字"],
  ["mosaic", "▦", "馬賽克"],
];

function drawShape(ctx: CanvasRenderingContext2D, s: Shape, base: HTMLImageElement) {
  ctx.save();
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  if (s.kind === "pen" || s.kind === "highlight") {
    ctx.strokeStyle = s.color;
    ctx.lineWidth = s.kind === "highlight" ? s.width * 4 : s.width;
    if (s.kind === "highlight") {
      ctx.globalAlpha = 0.35;
      ctx.lineCap = "butt";
    }
    ctx.beginPath();
    s.points.forEach((p, i) => (i ? ctx.lineTo(p.x, p.y) : ctx.moveTo(p.x, p.y)));
    ctx.stroke();
  } else if (s.kind === "rect") {
    ctx.strokeStyle = s.color;
    ctx.lineWidth = s.width;
    ctx.strokeRect(Math.min(s.a.x, s.b.x), Math.min(s.a.y, s.b.y), Math.abs(s.b.x - s.a.x), Math.abs(s.b.y - s.a.y));
  } else if (s.kind === "arrow") {
    const ang = Math.atan2(s.b.y - s.a.y, s.b.x - s.a.x);
    const head = Math.max(12, s.width * 4);
    ctx.strokeStyle = ctx.fillStyle = s.color;
    ctx.lineWidth = s.width;
    ctx.beginPath();
    ctx.moveTo(s.a.x, s.a.y);
    ctx.lineTo(s.b.x - Math.cos(ang) * head * 0.8, s.b.y - Math.sin(ang) * head * 0.8);
    ctx.stroke();
    ctx.beginPath();
    ctx.moveTo(s.b.x, s.b.y);
    ctx.lineTo(s.b.x - head * Math.cos(ang - 0.45), s.b.y - head * Math.sin(ang - 0.45));
    ctx.lineTo(s.b.x - head * Math.cos(ang + 0.45), s.b.y - head * Math.sin(ang + 0.45));
    ctx.closePath();
    ctx.fill();
  } else if (s.kind === "mosaic") {
    const x = Math.round(Math.min(s.a.x, s.b.x));
    const y = Math.round(Math.min(s.a.y, s.b.y));
    const w = Math.round(Math.abs(s.b.x - s.a.x));
    const h = Math.round(Math.abs(s.b.y - s.a.y));
    if (w > 1 && h > 1) {
      const cell = 12;
      const tmp = document.createElement("canvas");
      tmp.width = Math.max(1, Math.ceil(w / cell));
      tmp.height = Math.max(1, Math.ceil(h / cell));
      tmp.getContext("2d")!.drawImage(base, x, y, w, h, 0, 0, tmp.width, tmp.height);
      ctx.imageSmoothingEnabled = false;
      ctx.drawImage(tmp, 0, 0, tmp.width, tmp.height, x, y, w, h);
    }
  } else if (s.kind === "text") {
    ctx.fillStyle = s.color;
    ctx.font = `600 ${s.size}px "Segoe UI", "Microsoft JhengHei UI", sans-serif`;
    ctx.textBaseline = "top";
    ctx.strokeStyle = s.color === "#ffffff" ? "#111827" : "#ffffff";
    ctx.lineWidth = Math.max(2, s.size / 8);
    ctx.strokeText(s.text, s.at.x, s.at.y);
    ctx.fillText(s.text, s.at.x, s.at.y);
  }
  ctx.restore();
}

export default function Annotator({ id }: { id: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [img, setImg] = useState<HTMLImageElement | null>(null);
  const [name, setName] = useState("");
  const [shapes, setShapes] = useState<Shape[]>([]);
  const [redo, setRedo] = useState<Shape[]>([]);
  const [draft, setDraft] = useState<Shape | null>(null);
  const [tool, setTool] = useState<Tool>("arrow");
  const [color, setColor] = useState(COLORS[0]);
  const [width, setWidth] = useState(WIDTHS[1]);
  const [text, setText] = useState<{ at: Pt; screen: Pt; value: string } | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [flash, setFlash] = useState("");

  useEffect(() => {
    invoke<[string, string]>("annotate_image", { id })
      .then(([url, n]) => {
        const im = new Image();
        im.onload = () => setImg(im);
        im.src = url;
        setName(n);
      })
      .catch((e) => setError(String(e)));
  }, [id]);

  const render = useCallback(() => {
    const c = canvas.current;
    if (!c || !img) return;
    const ctx = c.getContext("2d")!;
    ctx.drawImage(img, 0, 0);
    for (const s of shapes) drawShape(ctx, s, img);
    if (draft) drawShape(ctx, draft, img);
  }, [img, shapes, draft]);

  useEffect(() => {
    if (img && canvas.current) {
      canvas.current.width = img.naturalWidth;
      canvas.current.height = img.naturalHeight;
    }
  }, [img]);
  useEffect(render, [render]);

  const toImage = (e: React.PointerEvent | React.MouseEvent): Pt => {
    const r = canvas.current!.getBoundingClientRect();
    return {
      x: ((e.clientX - r.left) / r.width) * canvas.current!.width,
      y: ((e.clientY - r.top) / r.height) * canvas.current!.height,
    };
  };
  const scale = () => (canvas.current ? canvas.current.width / canvas.current.getBoundingClientRect().width : 1);

  const commit = (s: Shape) => {
    setShapes((list) => [...list, s]);
    setRedo([]);
  };

  const commitText = () => {
    if (text && text.value.trim()) commit({ kind: "text", color, size: Math.round(width * 4 + 14) * scale(), at: text.at, text: text.value });
    setText(null);
  };

  const onDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!img) return;
    const p = toImage(e);
    if (tool === "text") {
      // A pending text box commits itself on blur.
      const r = canvas.current!.getBoundingClientRect();
      setText({ at: p, screen: { x: e.clientX - r.left, y: e.clientY - r.top }, value: "" });
      return;
    }
    e.currentTarget.setPointerCapture(e.pointerId);
    const w = width * scale();
    if (tool === "pen" || tool === "highlight") setDraft({ kind: tool, color, width: w, points: [p] });
    else setDraft({ kind: tool, color, width: w, a: p, b: p });
  };
  const onMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!draft) return;
    const p = toImage(e);
    if (draft.kind === "pen" || draft.kind === "highlight") setDraft({ ...draft, points: [...draft.points, p] });
    else if (draft.kind === "rect" || draft.kind === "arrow" || draft.kind === "mosaic") setDraft({ ...draft, b: p });
  };
  const onUp = () => {
    if (draft) commit(draft);
    setDraft(null);
  };

  const undo = useCallback(() => {
    setShapes((list) => {
      if (!list.length) return list;
      setRedo((r) => [...r, list[list.length - 1]]);
      return list.slice(0, -1);
    });
  }, []);
  const redoOne = useCallback(() => {
    setRedo((r) => {
      if (!r.length) return r;
      setShapes((list) => [...list, r[r.length - 1]]);
      return r.slice(0, -1);
    });
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (text) return;
      if (e.ctrlKey && e.key.toLowerCase() === "z") (e.shiftKey ? redoOne : undo)();
      else if (e.ctrlKey && e.key.toLowerCase() === "y") redoOne();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [undo, redoOne, text]);

  const dataUrl = () => {
    render();
    return canvas.current!.toDataURL("image/png");
  };

  const save = async () => {
    setBusy(true);
    try {
      await invoke("annotate_save", { id, dataUrl: dataUrl() });
      await getCurrentWindow().close();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };
  const copy = async () => {
    try {
      await invoke("annotate_copy", { dataUrl: dataUrl() });
      setError("");
      setFlash("已複製到剪貼簿");
      window.setTimeout(() => setFlash(""), 1800);
    } catch (e) {
      setError(String(e));
    }
  };
  const discard = async () => {
    await invoke("annotate_discard", { id });
    await getCurrentWindow().close();
  };

  return (
    <div className="annot">
      <header className="annot-bar">
        <div className="annot-group">
          {TOOLS.map(([t, icon, label]) => (
            <button key={t} title={label} className={`tool ${tool === t ? "on" : ""}`} onClick={() => setTool(t)}>
              <span>{icon}</span>
              <small>{label}</small>
            </button>
          ))}
        </div>
        <div className="annot-group">
          {COLORS.map((c) => (
            <button key={c} className={`swatch ${color === c ? "on" : ""}`} style={{ background: c }} onClick={() => setColor(c)} title={c} />
          ))}
          <span className="sep" />
          {WIDTHS.map((w) => (
            <button key={w} className={`tool thin ${width === w ? "on" : ""}`} onClick={() => setWidth(w)} title={`粗細 ${w}`}>
              <span className="line" style={{ height: Math.max(2, w / 2) }} />
            </button>
          ))}
          <span className="sep" />
          <button className="tool thin" onClick={undo} disabled={!shapes.length} title="復原 Ctrl+Z">
            ↶
          </button>
          <button className="tool thin" onClick={redoOne} disabled={!redo.length} title="重做 Ctrl+Y">
            ↷
          </button>
        </div>
        <div className="annot-group">
          <button className="ghost" onClick={discard} disabled={busy}>
            捨棄
          </button>
          <button className="ghost" onClick={copy} disabled={!img || busy}>
            複製
          </button>
          <button className="primary" onClick={save} disabled={!img || busy}>
            儲存
          </button>
        </div>
      </header>
      <div className="annot-stage">
        {error && <div className="notice">⚠ {error}</div>}
        {!img && !error && <div className="hint">載入中…</div>}
        <div className="annot-canvas" style={{ display: img ? "inline-block" : "none" }}>
          <canvas
            ref={canvas}
            className={`tool-${tool}`}
            onPointerDown={onDown}
            onPointerMove={onMove}
            onPointerUp={onUp}
            onPointerCancel={onUp}
          />
          {text && (
            <input
              autoFocus
              className="annot-text"
              style={{ left: text.screen.x, top: text.screen.y, color, fontSize: width * 4 + 14 }}
              value={text.value}
              onChange={(e) => setText({ ...text, value: e.target.value })}
              onKeyDown={(e) => {
                if (e.key === "Enter") commitText();
                if (e.key === "Escape") setText(null);
              }}
              onBlur={commitText}
            />
          )}
        </div>
      </div>
      <footer className="annot-foot">
        {name && <span>儲存為：{name}</span>} · 關閉視窗＝保留原圖
        {flash && <span className="annot-flash">{flash}</span>}
      </footer>
    </div>
  );
}
