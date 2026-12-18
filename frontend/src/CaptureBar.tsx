import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";

type RecorderConfig = {
  encoder: "h264" | "hevc" | "av1";
  fps: number;
  mic: boolean;
  system_audio: boolean;
  show_clicks: boolean;
  save_dir: string;
};

const close = () => getCurrentWindow().close();

/** Cmd+Shift+5 toolbar, like macOS: capture or record, plus options. */
export default function CaptureBar() {
  const [rec, setRec] = useState<RecorderConfig | null>(null);

  useEffect(() => {
    invoke<{ recorder: RecorderConfig }>("get_config").then((c) => setRec(c.recorder));
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // The backend closes this toolbar before grabbing the screen.
  const shot = (mode: "fullscreen" | "window" | "region") => invoke("capture", { mode, clipboardOnly: false });
  const record = (region: boolean) => invoke("record_start", { region }).catch(() => close());
  const toggle = async (k: "mic" | "system_audio" | "show_clicks") => {
    if (!rec) return;
    const next = { ...rec, [k]: !rec[k] };
    setRec(next);
    await invoke("set_recorder", { recorder: next });
  };

  return (
    <div className="cbar" data-tauri-drag-region>
      <button className="cbar-btn" title="擷取全螢幕" onClick={() => shot("fullscreen")}>
        <span className="ico">▣</span>
        <small>全螢幕</small>
      </button>
      <button className="cbar-btn" title="擷取視窗" onClick={() => shot("window")}>
        <span className="ico">❐</span>
        <small>視窗</small>
      </button>
      <button className="cbar-btn" title="擷取選取範圍" onClick={() => shot("region")}>
        <span className="ico">⬚</span>
        <small>選取範圍</small>
      </button>
      <span className="cbar-sep" />
      <button className="cbar-btn rec" title="錄製全螢幕" onClick={() => record(false)}>
        <span className="ico">◉</span>
        <small>錄製螢幕</small>
      </button>
      <button className="cbar-btn rec" title="錄製選取範圍" onClick={() => record(true)}>
        <span className="ico">⦿</span>
        <small>錄製範圍</small>
      </button>
      <span className="cbar-sep" />
      {rec && (
        <div className="cbar-opts">
          <label>
            <input type="checkbox" checked={rec.system_audio} onChange={() => toggle("system_audio")} /> 系統聲音
          </label>
          <label>
            <input type="checkbox" checked={rec.mic} onChange={() => toggle("mic")} /> 麥克風
          </label>
          <label>
            <input type="checkbox" checked={rec.show_clicks} onChange={() => toggle("show_clicks")} /> 顯示點擊
          </label>
        </div>
      )}
      <button className="cbar-close" title="關閉 (Esc)" onClick={close}>
        ✕
      </button>
    </div>
  );
}
