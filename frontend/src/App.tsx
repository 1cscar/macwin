import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { Field, FolderRow, Group, Icon, IconName, Keys, Popup, Row, Slider, Switch, Toggle } from "./ui";

type ModKey = "alt" | "win" | "none";
type Shortcut = { from: string; to: string };
type EngineConfig = {
  enabled: boolean;
  toggle_hotkey: string;
  cmd_key: ModKey;
  option_key: ModKey;
  remote_mac: boolean;
  caps_lock_switch: boolean;
  remote_apps: string[];
  mac_punctuation: boolean;
  tap_threshold_ms: number;
  remap_cmd_to_ctrl: boolean;
  cmd_ctrl_all: boolean;
  cmd_ctrl_keys: string[];
  mac_system_keys: boolean;
  ctrl_text_keys: boolean;
  option_chars: boolean;
  cmd_click: boolean;
  terminal_apps: string[];
  remap_cmd_q_to_alt_f4: boolean;
  text_edit_keys: boolean;
  shortcuts: Shortcut[];
  exclusions: string[];
  auto_disable_fullscreen: boolean;
};
type GeneralConfig = { autostart: boolean; run_as_admin: boolean; check_updates: boolean };
type UpdateInfo = { current: string; version: string; notes: string | null };
type ImeConfig = { per_app_state: boolean; toggle_method: "auto" | "imm" | "shift" | "ctrl_space" };
type OsdConfig = { enabled: boolean; duration_ms: number };
type RecorderConfig = { encoder: "h264" | "hevc" | "av1"; fps: number; mic: boolean; system_audio: boolean; show_clicks: boolean; save_dir: string };
type ScreenshotConfig = { hotkeys: boolean; native: boolean; save_dir: string; copy_clipboard: boolean; thumbnail: boolean; thumbnail_seconds: number };
type Config = {
  general: GeneralConfig;
  engine: EngineConfig;
  ime: ImeConfig;
  osd: OsdConfig;
  screenshot: ScreenshotConfig;
  recorder: RecorderConfig;
};
type RecEvent =
  | { state: "started"; path: string; width: number; height: number; hardware: boolean; warnings: string[] }
  | { state: "saved"; path: string }
  | { state: "failed"; error: string };
type CaptureEvent =
  | { kind: "saved"; path: string }
  | { kind: "copied" }
  | { kind: "annotate"; temp: string; target: string }
  | { kind: "failed"; error: string };
type Status = { enabled: boolean; excluded: boolean; fullscreen?: boolean; foreground: string; ime: "Chinese" | "English" | null };
type EngineEvent =
  | { type: "enabled"; value: boolean }
  | { type: "ime"; value: "Chinese" | "English" }
  | { type: "foreground"; value: { exe: string; excluded: boolean; fullscreen: boolean } }
  | { type: "capture"; value: CaptureEvent };

/** Change some fields of one config section. */
type Edit = <S extends keyof Config>(section: S, patch: Partial<Config[S]>) => void;
type PageProps = { config: Config; edit: Edit; status: Status; notice: (n: string) => void };

const PAGES = {
  general: { title: "一般", icon: "gear", color: "#8e8e93" },
  keyboard: { title: "鍵盤", icon: "keyboard", color: "#5e5ce6" },
  input: { title: "輸入法", icon: "注", color: "#007aff" },
  screenshot: { title: "截圖", icon: "camera", color: "#30b0c7" },
  record: { title: "錄影", icon: "record", color: "#ff3b30" },
  remote: { title: "遠端控制", icon: "remote", color: "#34a853" },
  exclude: { title: "排除項目", icon: "block", color: "#ff9500" },
  about: { title: "關於與更新", icon: "info", color: "#8e8e93" },
} as const;
type Page = keyof typeof PAGES;

const baseName = (p: string) => p.split(/[\\/]/).pop();

export default function App() {
  const [page, setPage] = useState<Page>("general");
  const [config, setConfig] = useState<Config | null>(null);
  const [status, setStatus] = useState<Status | null>(null);
  const [notices, setNotices] = useState<string[]>([]);
  const [toast, setToast] = useState("");
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const scroll = useRef<HTMLDivElement>(null);
  /** Counts edits, so each one is saved and outside changes are not. */
  const [edits, setEdits] = useState(0);

  const notice = useCallback((n: string) => setNotices((list) => (list.includes(n) ? list : [...list, n])), []);
  const flash = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast(""), 2200);
  };

  const refresh = useCallback(async () => {
    try {
      setConfig(await invoke<Config>("get_config"));
      setStatus(await invoke<Status>("get_status"));
    } catch (e) {
      notice(String(e));
    }
  }, [notice]);

  useEffect(() => {
    invoke<string[]>("take_notices").then((n) => n.forEach(notice));
    refresh();
    const subs = [
      listen<EngineEvent>("engine-event", ({ payload }) => {
        if (payload.type === "capture") {
          const c = payload.value;
          if (c.kind === "saved") flash(`已儲存 ${baseName(c.path)}`);
          if (c.kind === "copied") flash("已拷貝");
          if (c.kind === "failed") notice(`截圖失敗：${c.error}`);
          return;
        }
        setStatus((s) => {
          if (!s) return s;
          if (payload.type === "enabled") return { ...s, enabled: payload.value };
          if (payload.type === "ime") return { ...s, ime: payload.value };
          return { ...s, foreground: payload.value.exe, excluded: payload.value.excluded, fullscreen: payload.value.fullscreen };
        });
        if (payload.type === "enabled") setConfig((c) => c && { ...c, engine: { ...c.engine, enabled: payload.value } });
      }),
      listen<RecEvent>("recording", ({ payload }) => {
        if (payload.state === "started") payload.warnings.forEach(notice);
        if (payload.state === "saved") flash(`已儲存 ${baseName(payload.path)}`);
        if (payload.state === "failed") notice(`錄影失敗：${payload.error}`);
      }),
      listen<string>("goto-page", ({ payload }) => payload in PAGES && setPage(payload as Page)),
      listen<UpdateInfo>("update-available", ({ payload }) => setUpdate(payload)),
    ];
    return () => subs.forEach((s) => s.then((f) => f()));
  }, [refresh, notice]);

  const edit: Edit = (section, patch) => {
    setConfig((c) => c && { ...c, [section]: { ...c[section], ...patch } });
    setEdits((n) => n + 1);
  };

  // Like System Settings, changes apply by themselves.
  const latest = useRef(config);
  latest.current = config;
  useEffect(() => {
    if (!edits) return;
    const id = window.setTimeout(() => {
      invoke<string[]>("save_config", { config: latest.current })
        .then((w) => setNotices(w))
        .catch((e) => setNotices([String(e)]));
    }, 300);
    return () => window.clearTimeout(id);
  }, [edits]);

  useEffect(() => {
    scroll.current?.scrollTo(0, 0);
  }, [page]);

  const paused = status?.fullscreen ? "全螢幕，已暫停" : status?.excluded ? `${status.foreground} 已排除` : status && !status.enabled ? "已關閉" : "";
  const props = config && status && { config, status, edit, notice };

  return (
    <div className="app">
      <aside className="sidebar">
        <WindowButtons />
        <nav>
          {(Object.keys(PAGES) as Page[]).map((id) => {
            const p = PAGES[id];
            return (
              <button key={id} className={`nav-item ${id === page ? "active" : ""} ${id === "about" ? "last" : ""}`} aria-current={id === page ? "page" : undefined} onClick={() => setPage(id)}>
                <span className="tile" style={{ background: p.color }}>
                  {p.icon === "注" ? "注" : <Icon name={p.icon as IconName} size={18} />}
                </span>
                {p.title}
                {id === "about" && update && <span className="nav-dot" title="有新版本" />}
              </button>
            );
          })}
        </nav>
      </aside>

      <main className="content">
        <header className="titlebar" data-tauri-drag-region>
          <h1>{PAGES[page].title}</h1>
          {paused && <span className="state">{paused}</span>}
        </header>
        <div className="scroll" ref={scroll}>
          <div className="page">
            {notices.length > 0 && (
              <div className="banner" role="alert">
                <div>
                  {notices.map((n) => (
                    <p key={n}>{n}</p>
                  ))}
                </div>
                <button className="btn" onClick={() => setNotices([])}>
                  好
                </button>
              </div>
            )}
            {props && page === "general" && <General {...props} />}
            {props && page === "keyboard" && <Keyboard {...props} />}
            {props && page === "input" && <Input {...props} />}
            {props && page === "screenshot" && <Screenshot {...props} />}
            {props && page === "record" && <Recorder {...props} />}
            {props && page === "remote" && <Remote {...props} />}
            {props && page === "exclude" && <Exclusions {...props} />}
            {props && page === "about" && <About {...props} update={update} setUpdate={setUpdate} onReload={refresh} flash={flash} />}
          </div>
        </div>
        {toast && (
          <div className="toast" role="status">
            {toast}
          </div>
        )}
      </main>
    </div>
  );
}

/** Traffic lights that grow as the pointer gets close, like the Dock. */
function WindowButtons() {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const REACH = 90;
    const set = (e: MouseEvent | null) => {
      let nearest = REACH;
      for (const b of box.current?.querySelectorAll("button") ?? []) {
        // offsetLeft ignores the scaling, so the buttons do not jitter.
        const r = box.current!.getBoundingClientRect();
        const d = e ? Math.hypot(e.clientX - r.left - b.offsetLeft - b.offsetWidth / 2, e.clientY - r.top - b.offsetTop - b.offsetHeight / 2) : REACH;
        const near = Math.max(0, 1 - d / REACH);
        b.style.transform = near ? `scale(${(1 + 0.75 * near).toFixed(3)})` : "";
        nearest = Math.min(nearest, d);
      }
      // The symbols show on all three together, as on a Mac.
      box.current?.toggleAttribute("data-near", nearest < 45);
    };
    const leave = () => set(null);
    window.addEventListener("mousemove", set);
    document.documentElement.addEventListener("mouseleave", leave);
    return () => {
      window.removeEventListener("mousemove", set);
      document.documentElement.removeEventListener("mouseleave", leave);
    };
  }, []);
  const win = getCurrentWindow();
  return (
    <div className="lights" ref={box} data-tauri-drag-region>
      <button className="red" aria-label="關閉" title="關閉" onClick={() => win.close()}>
        <svg viewBox="0 0 12 12">
          <path d="M3.6 3.6l4.8 4.8M8.4 3.6l-4.8 4.8" />
        </svg>
      </button>
      <button className="yellow" aria-label="縮小" title="縮小" onClick={() => win.minimize()}>
        <svg viewBox="0 0 12 12">
          <path d="M2.9 6h6.2" />
        </svg>
      </button>
      <button className="green" aria-label="全視窗" title="全視窗" onClick={() => win.toggleMaximize()}>
        <svg viewBox="0 0 12 12">
          <path d="M3.1 3.1h4.7L3.1 7.8zM8.9 8.9H4.2L8.9 4.2z" />
        </svg>
      </button>
    </div>
  );
}

const MODKEYS: [ModKey, string][] = [
  ["alt", "Alt"],
  ["win", "Win"],
  ["none", "無"],
];

function General({ config, edit, status, notice }: PageProps) {
  const g = config.general;
  const [elevated, setElevated] = useState(true);
  useEffect(() => {
    invoke<{ elevated: boolean }>("system_info").then((i) => setElevated(i.elevated));
  }, []);
  return (
    <>
      <div className="rows hero">
        <span className="hero-icon">⌘</span>
        <div>
          <div className="hero-name">MacWin</div>
          <div className="sub">{status.enabled ? "Mac 鍵位已開啟" : "Mac 鍵位已關閉"}</div>
        </div>
        <Switch big label="Mac 鍵位" checked={status.enabled} onChange={(on) => invoke("set_enabled", { on }).catch((e) => notice(String(e)))} />
      </div>
      <Group>
        <Row label="開關快捷鍵">
          <Field label="開關快捷鍵" className="right" value={config.engine.toggle_hotkey} onCommit={(v) => edit("engine", { toggle_hotkey: v.trim() })} />
        </Row>
        <Toggle label="登入時啟動" checked={g.autostart} onChange={(v) => edit("general", { autostart: v })} />
        <Toggle label="以管理員身分執行" sub="在管理員視窗也能使用" checked={g.run_as_admin} onChange={(v) => edit("general", { run_as_admin: v })} />
        {g.run_as_admin && !elevated && (
          <Row label="重新啟動後生效">
            <button className="btn" onClick={() => invoke("restart_elevated").catch((e) => notice(String(e)))}>
              重新啟動
            </button>
          </Row>
        )}
      </Group>
    </>
  );
}

function Keyboard({ config, edit }: PageProps) {
  const e = config.engine;
  const set = (patch: Partial<EngineConfig>) => edit("engine", patch);
  const [newKey, setNewKey] = useState("");
  const setShortcut = (i: number, s: Shortcut | null) => set({ shortcuts: s ? e.shortcuts.map((x, j) => (j === i ? s : x)) : e.shortcuts.filter((_, j) => j !== i) });
  const allKeys = e.remap_cmd_to_ctrl && e.cmd_ctrl_all;
  return (
    <>
      <Group title="變更鍵" note="Apple 鍵盤：Command 選 Win，Option 選 Alt">
        <Popup label="⌘ Command" value={e.cmd_key} options={MODKEYS} onChange={(v) => set({ cmd_key: v })} />
        <Popup label="⌥ Option" value={e.option_key} options={MODKEYS} onChange={(v) => set({ option_key: v })} />
      </Group>
      <Group title="快捷鍵">
        <Toggle label="⌘ 快捷鍵" sub="⌘C、⌘V、⌘Z 等所有按鍵" checked={allKeys} onChange={(v) => set({ remap_cmd_to_ctrl: true, cmd_ctrl_all: v })} />
        {!allKeys && (
          <div className="chips">
            {e.cmd_ctrl_keys.map((k) => (
              <span key={k} className="chip">
                ⌘{k.toUpperCase()}
                <button aria-label={`移除 ⌘${k.toUpperCase()}`} onClick={() => set({ cmd_ctrl_keys: e.cmd_ctrl_keys.filter((x) => x !== k) })}>
                  ×
                </button>
              </span>
            ))}
            <input
              className="field"
              aria-label="加入按鍵"
              placeholder="加入"
              value={newKey}
              onChange={(ev) => setNewKey(ev.target.value)}
              onKeyDown={(ev) => {
                const k = newKey.trim().toLowerCase();
                if (ev.key !== "Enter" || !k) return;
                if (!e.cmd_ctrl_keys.includes(k)) set({ cmd_ctrl_keys: [...e.cmd_ctrl_keys, k] });
                setNewKey("");
              }}
            />
          </div>
        )}
        <Toggle label="⌘Q 結束程式" checked={e.remap_cmd_q_to_alt_f4} onChange={(v) => set({ remap_cmd_q_to_alt_f4: v })} />
        <Toggle label="系統快捷鍵" sub="⌘Space 搜尋、⌘H 隱藏、⌃⌘Q 鎖定" checked={e.mac_system_keys} onChange={(v) => set({ mac_system_keys: v })} />
        <Toggle label="文字編輯" sub="⌘← 行首、⌥← 上個字、⌥⌫ 刪除單字" checked={e.text_edit_keys} onChange={(v) => set({ text_edit_keys: v })} />
        <Toggle label="⌃ 文字鍵" sub="⌃A 行首、⌃E 行尾、⌃K 刪到行尾" checked={e.ctrl_text_keys} onChange={(v) => set({ ctrl_text_keys: v })} />
        <Toggle label="⌥ 特殊符號" sub="⌥2 ™、⌥C ç、⌥- –" checked={e.option_chars} onChange={(v) => set({ option_chars: v })} />
        <Toggle label="⌘ 點按" sub="新分頁開啟、多選" checked={e.cmd_click} onChange={(v) => set({ cmd_click: v })} />
      </Group>
      <Group title="自訂快捷鍵" note="例：cmd+t → ctrl+t">
        {e.shortcuts.map((s, i) => (
          <div className="row maprow" key={i}>
            <Field label="原按鍵" value={s.from} onCommit={(v) => setShortcut(i, { ...s, from: v })} />
            <span className="arrow">→</span>
            <Field label="新按鍵" value={s.to} onCommit={(v) => setShortcut(i, { ...s, to: v })} />
            <RemoveButton onClick={() => setShortcut(i, null)} />
          </div>
        ))}
        <Row label={e.shortcuts.length ? "" : "尚無自訂快捷鍵"}>
          <button className="btn" onClick={() => set({ shortcuts: [...e.shortcuts, { from: "cmd+t", to: "ctrl+t" }] })}>
            加入…
          </button>
        </Row>
      </Group>
      <Group title="終端機" note="這些程式的 ⌘C、⌘V 會改用 Ctrl+Shift">
        <Row label="程式" wide>
          <Field label="終端機程式" value={e.terminal_apps.join(", ")} onCommit={(v) => set({ terminal_apps: splitList(v) })} />
        </Row>
      </Group>
    </>
  );
}

const splitList = (v: string) =>
  v
    .split(",")
    .map((x) => x.trim())
    .filter(Boolean);

const RemoveButton = ({ onClick }: { onClick: () => void }) => (
  <button className="btn round" aria-label="移除" title="移除" onClick={onClick}>
    <Icon name="close" size={11} />
  </button>
);

const PUNCT: [string, string][] = [
  ["⇧ ,", "，"],
  ["⇧ .", "。"],
  ["\\", "、"],
  ["⇧ '", "；"],
  ["⇧ ;", "："],
  ["⇧ /", "？"],
  ["⇧ 1", "！"],
  ["⇧ 9 0", "（）"],
  ["[ ]", "「」"],
  ["⇧ [ ]", "『』"],
  ["⌥ ⇧ , .", "《》"],
];

function Input({ config, edit }: PageProps) {
  const { engine: e, ime, osd } = config;
  return (
    <>
      <Group title="Caps Lock">
        <Toggle label="切換中英文" sub="長按為大寫鎖定" checked={e.caps_lock_switch} onChange={(v) => edit("engine", { caps_lock_switch: v })} />
        {e.caps_lock_switch && <Slider label="長按時間" unit="ms" value={e.tap_threshold_ms} min={200} max={1000} step={50} onChange={(v) => edit("engine", { tap_threshold_ms: v })} />}
      </Group>
      <Group title="輸入法">
        <Popup
          label="切換方式"
          sub="無法切換時改用 Shift"
          value={ime.toggle_method}
          options={[
            ["auto", "自動"],
            ["imm", "IMM"],
            ["shift", "Shift"],
            ["ctrl_space", "Ctrl+Space"],
          ]}
          onChange={(v) => edit("ime", { toggle_method: v })}
        />
        <Toggle label="記住每個 App 的語言" checked={ime.per_app_state} onChange={(v) => edit("ime", { per_app_state: v })} />
        <Toggle label="Mac 標點鍵位" checked={e.mac_punctuation} onChange={(v) => edit("engine", { mac_punctuation: v })} />
        {e.mac_punctuation && (
          <details>
            <summary>查看標點</summary>
            <div className="punct">
              {PUNCT.map(([k, out]) => (
                <div key={k}>
                  <Keys k={k} />
                  <b>{out}</b>
                </div>
              ))}
            </div>
          </details>
        )}
      </Group>
      <Group title="游標提示">
        <Toggle label="顯示「注 / A」" checked={osd.enabled} onChange={(v) => edit("osd", { enabled: v })} />
        {osd.enabled && <Slider label="停留時間" unit="ms" value={osd.duration_ms} min={200} max={2000} step={100} onChange={(v) => edit("osd", { duration_ms: v })} />}
      </Group>
    </>
  );
}

function Action({ icon, label, keys, rec, onClick }: { icon: IconName; label: string; keys?: string; rec?: boolean; onClick: () => void }) {
  return (
    <button className={`action ${rec ? "rec" : ""}`} onClick={onClick}>
      <Icon name={icon} size={34} dot={rec} />
      {label}
      {keys && <small>{keys}</small>}
    </button>
  );
}

function Screenshot({ config, edit, notice }: PageProps) {
  const s = config.screenshot;
  const set = (patch: Partial<ScreenshotConfig>) => edit("screenshot", patch);
  const shoot = (mode: "fullscreen" | "region" | "window") => invoke("capture", { mode, clipboardOnly: false }).catch((e) => notice(String(e)));
  return (
    <>
      <div className="actions">
        <Action icon="screen" label="全螢幕" keys="⌘⇧3" onClick={() => shoot("fullscreen")} />
        <Action icon="region" label="選取範圍" keys="⌘⇧4" onClick={() => shoot("region")} />
        <Action icon="window" label="視窗" keys="⌘⇧4 空白鍵" onClick={() => shoot("window")} />
      </div>
      <Group note="加按 ⌃ 只拷貝，不存檔">
        <Toggle label="截圖快捷鍵" checked={s.hotkeys} onChange={(v) => set({ hotkeys: v })} />
        <FolderRow value={s.save_dir} onChange={(v) => set({ save_dir: v })} onError={notice} />
        <Toggle label="同時拷貝" checked={s.copy_clipboard} onChange={(v) => set({ copy_clipboard: v })} />
      </Group>
      <Group>
        <Toggle label="使用 Windows 截圖工具" sub={s.native ? undefined : "目前使用 MacWin 內建截圖"} checked={s.native} onChange={(v) => set({ native: v })} />
        {!s.native && <Toggle label="浮動縮圖" sub="點按可標註" checked={s.thumbnail} onChange={(v) => set({ thumbnail: v })} />}
        {!s.native && s.thumbnail && <Slider label="停留時間" unit="秒" value={s.thumbnail_seconds} min={2} max={15} onChange={(v) => set({ thumbnail_seconds: v })} />}
      </Group>
    </>
  );
}

function Recorder({ config, edit, notice }: PageProps) {
  const r = config.recorder;
  const set = (patch: Partial<RecorderConfig>) => edit("recorder", patch);
  const run = (cmd: string, args?: Record<string, unknown>) => invoke(cmd, args).catch((e) => notice(String(e)));
  return (
    <>
      <div className="actions">
        <Action rec icon="screen" label="錄製螢幕" onClick={() => run("record_start", { region: false })} />
        <Action rec icon="region" label="錄製範圍" onClick={() => run("record_start", { region: true })} />
        <Action icon="window" label="工具列" keys="⌘⇧5" onClick={() => run("capture_bar")} />
      </div>
      <Group note="錄影中再按一次 ⌘⇧5 即可停止">
        <Toggle label="系統聲音" checked={r.system_audio} onChange={(v) => set({ system_audio: v })} />
        <Toggle label="麥克風" checked={r.mic} onChange={(v) => set({ mic: v })} />
        <Toggle label="顯示滑鼠點按" checked={r.show_clicks} onChange={(v) => set({ show_clicks: v })} />
      </Group>
      <Group>
        <FolderRow value={r.save_dir} onChange={(v) => set({ save_dir: v })} onError={notice} />
        <Popup
          label="格式"
          value={r.encoder}
          options={[
            ["h264", "H.264（相容性高）"],
            ["hevc", "HEVC（檔案較小）"],
            ["av1", "AV1"],
          ]}
          onChange={(v) => set({ encoder: v })}
        />
        <Popup
          label="影格率"
          value={String(r.fps)}
          options={[...new Set([24, 30, 60, r.fps])].sort((a, b) => a - b).map((f) => [String(f), `${f} fps`])}
          onChange={(v) => set({ fps: Number(v) })}
        />
      </Group>
    </>
  );
}

function Remote({ config, edit }: PageProps) {
  const e = config.engine;
  return (
    <>
      <Group>
        <Toggle label="從 Mac 遠端時使用 Mac 鍵位" checked={e.remote_mac} onChange={(v) => edit("engine", { remote_mac: v })} />
      </Group>
      {e.remote_mac && (
        <>
          <Group title="瀏覽器遠端的替代鍵" note="⌘⇧3、4、5 會被 Mac 自己拿去截圖。想直接使用：Mac「系統設定 → 鍵盤 → 鍵盤快速鍵 → 截圖」取消勾選">
            <Row label="截取全螢幕">
              <Keys k="⌃ ⇧ 3" />
            </Row>
            <Row label="截取範圍">
              <Keys k="⌃ ⇧ 4" />
            </Row>
            <Row label="截圖與錄影工具列">
              <Keys k="⌃ ⇧ 5" />
            </Row>
            <Row label="切換程式">
              <Keys k="⌥ Tab" />
            </Row>
            <Row label="搜尋">
              <Keys k="⌥ 空白鍵" />
            </Row>
          </Group>
          <Group title="瀏覽器遠端軟體" note="UU 遠端會自動偵測，不用加入">
            <AppList list={e.remote_apps} placeholder="例：TailRemote.exe" onChange={(remote_apps) => edit("engine", { remote_apps })} />
          </Group>
        </>
      )}
    </>
  );
}

function AppList({ list, placeholder, onChange, extra }: { list: string[]; placeholder: string; onChange: (l: string[]) => void; extra?: ReactNode }) {
  const [draft, setDraft] = useState("");
  const add = () => {
    const v = draft.trim();
    if (v && !list.some((x) => x.toLowerCase() === v.toLowerCase())) onChange([...list, v]);
    setDraft("");
  };
  return (
    <>
      {list.map((p) => (
        <Row key={p} label={p}>
          <RemoveButton onClick={() => onChange(list.filter((x) => x !== p))} />
        </Row>
      ))}
      <div className="row maprow">
        <input className="field" aria-label="加入程式" placeholder={placeholder} value={draft} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => e.key === "Enter" && add()} />
        {extra}
        <button className="btn" disabled={!draft.trim()} onClick={add}>
          加入
        </button>
      </div>
    </>
  );
}

function Exclusions({ config, edit }: PageProps) {
  const e = config.engine;
  return (
    <>
      <Group>
        <Toggle label="全螢幕遊戲時暫停" checked={e.auto_disable_fullscreen} onChange={(v) => edit("engine", { auto_disable_fullscreen: v })} />
      </Group>
      <Group title="不使用 Mac 鍵位的程式" note="可填程式名稱或視窗標題，支援 *">
        <AppList list={e.exclusions} placeholder="例：game*.exe" onChange={(exclusions) => edit("engine", { exclusions })} />
      </Group>
    </>
  );
}

function About({ config, edit, notice, update, setUpdate, onReload, flash }: PageProps & { update: UpdateInfo | null; setUpdate: (u: UpdateInfo | null) => void; onReload: () => void; flash: (m: string) => void }) {
  const [info, setInfo] = useState<{ version: string; update_source: string | null } | null>(null);
  const [msg, setMsg] = useState("");
  const [progress, setProgress] = useState<number | null>(null);
  const [path, setPath] = useState("");
  useEffect(() => {
    invoke<typeof info>("system_info").then(setInfo);
    invoke<string>("config_path").then(setPath);
    const un = listen<number>("update-progress", ({ payload }) => setProgress(payload));
    return () => {
      un.then((f) => f());
    };
  }, []);
  const check = async () => {
    setMsg("檢查中…");
    try {
      const u = await invoke<UpdateInfo | null>("update_check");
      setUpdate(u);
      setMsg(u ? "" : "已是最新版本");
    } catch (e) {
      setMsg("");
      notice(String(e));
    }
  };
  const install = async () => {
    setProgress(0);
    try {
      await invoke("update_install");
    } catch (e) {
      setProgress(null);
      notice(`更新失敗：${e}`);
    }
  };
  const reload = async () => {
    try {
      const w = await invoke<string[]>("reload_config");
      onReload();
      w.forEach(notice);
      flash("已重新載入");
    } catch (e) {
      notice(`設定檔有誤：${e}`);
    }
  };
  return (
    <>
      <div className="rows hero">
        <span className="hero-icon">⌘</span>
        <div>
          <div className="hero-name">MacWin</div>
          <div className="sub">版本 {info?.version}</div>
        </div>
      </div>
      <Group title="更新">
        {update ? (
          <Row label={`新版本 ${update.version}`}>
            {progress !== null ? (
              <div className="bar">
                <div style={{ width: `${progress}%` }} />
              </div>
            ) : (
              <button className="btn primary" onClick={install}>
                立即更新
              </button>
            )}
          </Row>
        ) : (
          <Row label={info && !info.update_source ? "此版本不支援線上更新" : msg || "軟體更新"}>
            <button className="btn" onClick={check} disabled={!info?.update_source}>
              檢查更新
            </button>
          </Row>
        )}
        {update?.notes && <pre className="notes">{update.notes}</pre>}
        <Toggle label="自動檢查更新" checked={config.general.check_updates} onChange={(v) => edit("general", { check_updates: v })} />
      </Group>
      <Group title="設定檔" note="按鍵只在本機處理，不記錄也不上傳。AGPL-3.0 開源授權。">
        <Row label={<span title={path}>config.toml</span>}>
          <button className="btn" onClick={() => invoke("open_config_file").catch((e) => notice(String(e)))}>
            開啟
          </button>
          <button className="btn" onClick={reload}>
            重新載入
          </button>
        </Row>
      </Group>
    </>
  );
}
