import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type EngineConfig = {
  enabled: boolean;
  toggle_hotkey: string;
  tap_threshold_ms: number;
  remap_cmd_to_ctrl: boolean;
  remap_cmd_q_to_alt_f4: boolean;
  text_edit_keys: boolean;
  exclusions: string[];
};

export default function App() {
  const [version, setVersion] = useState("");
  const [config, setConfig] = useState<EngineConfig | null>(null);

  useEffect(() => {
    invoke<string>("app_version").then(setVersion);
    invoke<EngineConfig>("engine_config").then(setConfig);
  }, []);

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <span className="brand-mark">M</span>
          <div>
            <div className="brand-name">MacWin</div>
            <div className="brand-sub">v{version || "0.1.0"}</div>
          </div>
        </div>
        <nav>
          {["總覽", "快捷鍵", "截圖", "錄影", "設定"].map((item) => (
            <button key={item} className="nav-item">
              {item}
            </button>
          ))}
        </nav>
      </aside>
      <main className="content">
        <header className="topbar">
          <h1>總覽</h1>
          <span className={`badge ${config?.enabled ? "on" : "off"}`}>
            {config?.enabled ? "映射已啟用" : "映射已停用"}
          </span>
        </header>
        <section className="cards">
          <div className="card">
            <h2>一鍵開關</h2>
            <p className="hint">
              {config?.toggle_hotkey ?? "ctrl+alt+m"} 切換启用/停用映射
            </p>
          </div>
          <div className="card">
            <h2>中英切換</h2>
            <p className="hint">
              短按 Caps Lock 切中/英，長按大寫鎖定；畫面中央顯示「中 / A」
            </p>
          </div>
          <div className="card">
            <h2>快捷鍵映射</h2>
            <p className="hint">
              Cmd+C/V/X/Z/A/S/F/W → Ctrl 版{config?.remap_cmd_to_ctrl ? "（已啟用）" : ""}
              {config?.remap_cmd_q_to_alt_f4 ? "；Cmd+Q → Alt+F4" : ""}
            </p>
          </div>
          <div className="card">
            <h2>排除清單</h2>
            <p className="hint">
              {config?.exclusions.join("、") || "—"}
            </p>
          </div>
        </section>
      </main>
    </div>
  );
}