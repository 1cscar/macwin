import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { Icon, IconName } from "./ui";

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

  const option = (k: "mic" | "system_audio" | "show_clicks", icon: IconName, label: string) => (
    <button className={`opt ${rec?.[k] ? "on" : ""}`} aria-pressed={!!rec?.[k]} aria-label={label} title={label} onClick={() => toggle(k)}>
      <Icon name={icon} size={23} />
    </button>
  );

  return (
    <div className="cbar" data-tauri-drag-region>
      <button className="close" aria-label="關閉" title="關閉" onClick={close}>
        <Icon name="close" size={15} />
      </button>
      <button aria-label="截取全螢幕" title="截取全螢幕" onClick={() => shot("fullscreen")}>
        <Icon name="screen" size={30} />
      </button>
      <button aria-label="截取視窗" title="截取視窗" onClick={() => shot("window")}>
        <Icon name="window" size={30} />
      </button>
      <button aria-label="截取範圍" title="截取範圍" onClick={() => shot("region")}>
        <Icon name="region" size={30} />
      </button>
      <span className="sep" />
      <button aria-label="錄製螢幕" title="錄製螢幕" onClick={() => record(false)}>
        <Icon name="screen" size={30} dot />
      </button>
      <button aria-label="錄製範圍" title="錄製範圍" onClick={() => record(true)}>
        <Icon name="region" size={30} dot />
      </button>
      <span className="sep" />
      {option("system_audio", "speaker", "系統聲音")}
      {option("mic", "mic", "麥克風")}
      {option("show_clicks", "cursor", "顯示點按")}
    </div>
  );
}
