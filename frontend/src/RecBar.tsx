import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

/** Floating pill while recording: elapsed time + stop. Excluded from the capture. */
export default function RecBar() {
  const [ms, setMs] = useState(0);
  useEffect(() => {
    const tick = () => invoke<{ elapsed_ms: number } | null>("record_status").then((s) => s && setMs(s.elapsed_ms));
    tick();
    const id = window.setInterval(tick, 500);
    return () => window.clearInterval(id);
  }, []);
  const s = Math.floor(ms / 1000);
  const time = `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
  return (
    <div className="pill" data-tauri-drag-region>
      <span className="pill-dot" />
      <span className="pill-time" data-tauri-drag-region>
        {time}
      </span>
      <button className="pill-stop" onClick={() => invoke("record_stop")} aria-label="停止錄影" title="停止（⌘⇧5）">
        <i />
      </button>
    </div>
  );
}
