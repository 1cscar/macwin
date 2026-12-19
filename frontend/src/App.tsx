import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ReactNode, useCallback, useEffect, useState } from "react";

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
type Config = {
  general: GeneralConfig;
  engine: EngineConfig;
  ime: { per_app_state: boolean; toggle_method: "auto" | "imm" | "shift" | "ctrl_space" };
  osd: { enabled: boolean; duration_ms: number };
  screenshot: ScreenshotConfig;
  recorder: RecorderConfig;
  [section: string]: unknown;
};
type RecorderConfig = { encoder: "h264" | "hevc" | "av1"; fps: number; mic: boolean; system_audio: boolean; show_clicks: boolean; save_dir: string };
type RecEvent =
  | { state: "started"; path: string; width: number; height: number; hardware: boolean; warnings: string[] }
  | { state: "saved"; path: string }
  | { state: "failed"; error: string };
type ScreenshotConfig = { hotkeys: boolean; native: boolean; save_dir: string; copy_clipboard: boolean; thumbnail: boolean; thumbnail_seconds: number };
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

const PAGES = ["總覽", "鍵位與快捷鍵", "中英切換", "排除清單", "截圖", "錄影", "一般", "設定檔"] as const;
type Page = (typeof PAGES)[number];

export default function App() {
  const [page, setPage] = useState<Page>("總覽");
  const [version, setVersion] = useState("");
  const [config, setConfig] = useState<Config | null>(null);
  const [status, setStatus] = useState<Status | null>(null);
  const [notices, setNotices] = useState<string[]>([]);
  const [dirty, setDirty] = useState(false);
  const [toast, setToast] = useState("");
  const [update, setUpdate] = useState<UpdateInfo | null>(null);

  const flash = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast(""), 2200);
  };

  const refresh = useCallback(async () => {
    try {
      setConfig(await invoke<Config>("get_config"));
      setStatus(await invoke<Status>("get_status"));
    } catch (e) {
      setNotices((n) => [...n, String(e)]);
    }
    setDirty(false);
  }, []);

  useEffect(() => {
    invoke<string>("app_version").then(setVersion);
    invoke<string[]>("take_notices").then((n) => n.length && setNotices(n));
    refresh();
    const un = listen<EngineEvent>("engine-event", ({ payload }) => {
      if (payload.type === "capture") {
        const c = payload.value;
        if (c.kind === "saved") flash(`已儲存：${c.path.split(/[\\/]/).pop()}`);
        if (c.kind === "copied") flash("已複製到剪貼簿");
        if (c.kind === "failed") setNotices((n) => [...n, `截圖失敗：${c.error}`]);
        return;
      }
      setStatus((s) => {
        if (!s) return s;
        if (payload.type === "enabled") return { ...s, enabled: payload.value };
        if (payload.type === "ime") return { ...s, ime: payload.value };
        return { ...s, foreground: payload.value.exe, excluded: payload.value.excluded, fullscreen: payload.value.fullscreen };
      });
      if (payload.type === "enabled") setConfig((c) => c && { ...c, engine: { ...c.engine, enabled: payload.value } });
    });
    const un2 = listen<RecEvent>("recording", ({ payload }) => {
      if (payload.state === "started" && payload.warnings.length) setNotices((n) => [...n, ...payload.warnings]);
      if (payload.state === "saved") flash(`錄影已儲存：${payload.path.split(/[\\/]/).pop()}`);
      if (payload.state === "failed") setNotices((n) => [...n, `錄影失敗：${payload.error}`]);
    });
    const un3 = listen<string>("goto-page", ({ payload }) => setPage(payload as Page));
    const un4 = listen<UpdateInfo>("update-available", ({ payload }) => setUpdate(payload));
    return () => {
      un.then((f) => f());
      un2.then((f) => f());
      un3.then((f) => f());
      un4.then((f) => f());
    };
  }, [refresh]);

  const edit = (fn: (c: Config) => Config) => {
    setConfig((c) => (c ? fn(structuredClone(c)) : c));
    setDirty(true);
  };
  const setEngine = <K extends keyof EngineConfig>(k: K, v: EngineConfig[K]) =>
    edit((c) => ({ ...c, engine: { ...c.engine, [k]: v } }));

  const save = async () => {
    if (!config) return;
    try {
      const warnings = await invoke<string[]>("save_config", { config });
      setNotices(warnings);
      setDirty(false);
      flash(warnings.length ? "已儲存（有項目被略過）" : "已儲存並套用");
    } catch (e) {
      setNotices([String(e)]);
    }
  };

  const toggleEnabled = async () => {
    if (!status) return;
    await invoke("set_enabled", { on: !status.enabled });
  };

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <span className="brand-mark">⌘</span>
          <div>
            <div className="brand-name">MacWin</div>
            <div className="brand-sub">v{version || "0.1.0"}</div>
          </div>
        </div>
        <nav>
          {PAGES.map((p) => (
            <button key={p} className={`nav-item ${p === page ? "active" : ""}`} onClick={() => setPage(p)}>
              {p}
            </button>
          ))}
        </nav>
        <div className="sidebar-foot">
          <button className={`power ${status?.enabled ? "on" : ""}`} onClick={toggleEnabled}>
            <span className="dot" />
            {status?.enabled ? "Mac 鍵位：開" : "Mac 鍵位：關"}
          </button>
          <div className="hint small">{config?.engine.toggle_hotkey ?? "ctrl+alt+m"} 也能切換</div>
        </div>
      </aside>

      <main className="content">
        <header className="topbar">
          <h1>{page}</h1>
          <div className="topbar-right">
            {status?.fullscreen && <span className="badge warn">全螢幕自動暫停</span>}
            {status?.excluded && <span className="badge warn">排除中：{status.foreground}</span>}
            <span className={`badge ${status?.enabled ? "on" : "off"}`}>{status?.enabled ? "映射已啟用" : "映射已停用"}</span>
          </div>
        </header>

        {update && page !== "一般" && (
          <div className="notice info">
            有新版本 v{update.version}（目前 v{update.current}）
            <button className="link" onClick={() => setPage("一般")}>
              前往更新
            </button>
          </div>
        )}
        {notices.length > 0 && (
          <div className="notice">
            {notices.map((n, i) => (
              <div key={i}>⚠ {n}</div>
            ))}
            <button className="link" onClick={() => setNotices([])}>
              關閉
            </button>
          </div>
        )}

        {config && status && (
          <>
            {page === "總覽" && <Overview config={config} status={status} />}
            {page === "鍵位與快捷鍵" && <Keys config={config} setEngine={setEngine} />}
            {page === "中英切換" && <Ime config={config} edit={edit} setEngine={setEngine} />}
            {page === "排除清單" && <Exclusions config={config} status={status} setEngine={setEngine} />}
            {page === "截圖" && <Screenshot config={config} edit={edit} />}
            {page === "錄影" && <Recorder config={config} edit={edit} />}
            {page === "一般" && <General config={config} edit={edit} update={update} setUpdate={setUpdate} />}
            {page === "設定檔" && <ConfigFile onReload={refresh} setNotices={setNotices} flash={flash} />}
          </>
        )}

        {dirty && (
          <div className="savebar">
            <span>有未儲存的變更</span>
            <button className="ghost" onClick={refresh}>
              還原
            </button>
            <button className="primary" onClick={save}>
              儲存並套用
            </button>
          </div>
        )}
        {toast && <div className="toast">{toast}</div>}
      </main>
    </div>
  );
}

function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="card">
      <h2>{title}</h2>
      {children}
    </div>
  );
}

function Toggle({ label, hint, checked, onChange }: { label: string; hint?: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="row">
      <div>
        <div className="row-label">{label}</div>
        {hint && <div className="hint">{hint}</div>}
      </div>
      <input type="checkbox" className="switch" checked={checked} onChange={(e) => onChange(e.target.checked)} />
    </label>
  );
}

function Select<T extends string>({ label, hint, value, options, onChange }: { label: string; hint?: string; value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <label className="row">
      <div>
        <div className="row-label">{label}</div>
        {hint && <div className="hint">{hint}</div>}
      </div>
      <select value={value} onChange={(e) => onChange(e.target.value as T)}>
        {options.map(([v, l]) => (
          <option key={v} value={v}>
            {l}
          </option>
        ))}
      </select>
    </label>
  );
}

function Overview({ config, status }: { config: Config; status: Status }) {
  const e = config.engine;
  const test = (text: string) => invoke("test_osd", { text });
  return (
    <section className="cards">
      <Card title="目前狀態">
        <p className="hint">前景程式：{status.foreground || "—"}</p>
        <p className="hint">輸入法：{status.ime === "Chinese" ? "中" : status.ime === "English" ? "英 (A)" : "尚未切換過"}</p>
        <p className="hint">{status.fullscreen ? "全螢幕程式在前景，自動暫停映射。" : status.excluded ? "此程式在排除清單中，按鍵原樣通過。" : "映射作用中。"}</p>
      </Card>
      <Card title="中英切換">
        <p className="hint">{e.caps_lock_switch ? `按一下 Caps Lock 立即切換中/英（也可用 Ctrl+Space），按住超過 ${e.tap_threshold_ms}ms 為大寫鎖定。` : "Caps Lock 維持原本行為。"}</p>
        <div className="btns">
          <button className="ghost" onClick={() => test("中")}>預覽「中」</button>
          <button className="ghost" onClick={() => test("A")}>預覽「A」</button>
        </div>
      </Card>
      <Card title="修飾鍵">
        <p className="hint">
          Command = {e.cmd_key === "alt" ? "Alt" : e.cmd_key === "win" ? "Win" : "停用"}、Option = {e.option_key === "alt" ? "Alt" : e.option_key === "win" ? "Win" : "停用"}
        </p>
        <p className="hint">Cmd+{e.cmd_ctrl_keys.map((k) => k.toUpperCase()).join("/")} → Ctrl 版{e.remap_cmd_q_to_alt_f4 ? "；Cmd+Q → Alt+F4" : ""}</p>
      </Card>
      <Card title="小提醒">
        <p className="hint">單按 Option（Win）仍會打開開始功能表；Cmd+Tab 等同 Alt+Tab。</p>
        <p className="hint">以系統管理員身分執行的視窗需要在「一般」開啟管理員權限才收得到映射。</p>
      </Card>
    </section>
  );
}

const MODKEY_OPTS: [ModKey, string][] = [
  ["alt", "Alt（空白鍵旁）"],
  ["win", "Win 鍵"],
  ["none", "停用"],
];

function Keys({ config, setEngine }: { config: Config; setEngine: <K extends keyof EngineConfig>(k: K, v: EngineConfig[K]) => void }) {
  const e = config.engine;
  const [newKey, setNewKey] = useState("");
  const setShortcut = (i: number, s: Shortcut | null) => {
    const list = [...e.shortcuts];
    if (s) list[i] = s;
    else list.splice(i, 1);
    setEngine("shortcuts", list);
  };
  return (
    <section className="stack">
      <Card title="修飾鍵位置">
        <Select label="Command 鍵" hint="PC 鍵盤選 Alt；Apple 鍵盤選 Win" value={e.cmd_key} options={MODKEY_OPTS} onChange={(v) => setEngine("cmd_key", v)} />
        <Select label="Option 鍵" hint="PC 鍵盤選 Win；Apple 鍵盤選 Alt" value={e.option_key} options={MODKEY_OPTS} onChange={(v) => setEngine("option_key", v)} />
        <Toggle label="從 Mac 遠端控制時自動對應 ⌘ 與 ⌥" hint="支援網易 UU 遠端、TailRemote、Chrome 遠端桌面。遠端的 ⌘／⌥ 直接照 Mac 的位置使用，上面的本機鍵盤設定不受影響。⌘⇧3／4／5 會被 Mac 自己攔走，遠端請改按 ⌃⇧3／4／5 截圖、錄影" checked={e.remote_mac} onChange={(v) => setEngine("remote_mac", v)} />
        <label className="row">
          <div>
            <div className="row-label">一鍵開關</div>
            <div className="hint">例：ctrl+alt+m</div>
          </div>
          <input className="text" value={e.toggle_hotkey} onChange={(ev) => setEngine("toggle_hotkey", ev.target.value)} />
        </label>
      </Card>
      <Card title="與 Mac 相同的快捷鍵">
        <Toggle
          label="Cmd+任何鍵 → Ctrl+鍵"
          hint="所有字母、數字、標點都照 macOS：⌘⇧Z 重做、⌘. 取消、⌘[ / ⌘] 上一頁下一頁、⌘⌥I 開發者工具"
          checked={e.remap_cmd_to_ctrl && e.cmd_ctrl_all}
          onChange={(v) => {
            setEngine("remap_cmd_to_ctrl", true);
            setEngine("cmd_ctrl_all", v);
          }}
        />
        {!e.cmd_ctrl_all && (
          <div className="chips">
            {e.cmd_ctrl_keys.map((k) => (
              <span key={k} className="chip">
                ⌘{k.toUpperCase()}
                <button onClick={() => setEngine("cmd_ctrl_keys", e.cmd_ctrl_keys.filter((x) => x !== k))}>×</button>
              </span>
            ))}
            <input
              className="text tiny"
              placeholder="+ 鍵"
              value={newKey}
              onChange={(ev) => setNewKey(ev.target.value)}
              onKeyDown={(ev) => {
                const k = newKey.trim().toLowerCase();
                if (ev.key === "Enter" && k && !e.cmd_ctrl_keys.includes(k)) {
                  setEngine("cmd_ctrl_keys", [...e.cmd_ctrl_keys, k]);
                  setNewKey("");
                }
              }}
            />
          </div>
        )}
        <Toggle label="Cmd+Q → 關閉程式（Alt+F4）" checked={e.remap_cmd_q_to_alt_f4} onChange={(v) => setEngine("remap_cmd_q_to_alt_f4", v)} />
        <Toggle label="文字編輯鍵" hint="Cmd+←/→ 行首行尾、Cmd+↑/↓ 文件頭尾、Option+←/→/↑/↓ 單字與段落、Cmd/Option+Backspace/Delete" checked={e.text_edit_keys} onChange={(v) => setEngine("text_edit_keys", v)} />
        <Toggle
          label="macOS 系統快捷鍵"
          hint="Cmd+Space 搜尋、Cmd+H/M 最小化、Cmd+Option+Esc 強制結束、Ctrl+Cmd+Q 鎖定、Ctrl+Cmd+F 全螢幕、Ctrl+←/→ 切換桌面、Ctrl+↑ 工作檢視、Ctrl+Space 切輸入法"
          checked={e.mac_system_keys}
          onChange={(v) => setEngine("mac_system_keys", v)}
        />
        <Toggle
          label="Ctrl 文字鍵（Emacs 風格）"
          hint="Ctrl+A/E 行首行尾、Ctrl+F/B/N/P 移動游標、Ctrl+D/H 刪字、Ctrl+K 刪到行尾；終端機維持原本行為"
          checked={e.ctrl_text_keys}
          onChange={(v) => setEngine("ctrl_text_keys", v)}
        />
        <Toggle
          label="Option+字母輸入特殊符號"
          hint="與 Mac 鍵盤相同：⌥A=å、⌥C=ç、⌥G=©、⌥2=™、⌥-=–…（關閉後 Win+字母恢復 Windows 功能）"
          checked={e.option_chars}
          onChange={(v) => setEngine("option_chars", v)}
        />
        <Toggle label="Cmd+點擊 → Ctrl+點擊" hint="在新分頁開啟連結、複選檔案" checked={e.cmd_click} onChange={(v) => setEngine("cmd_click", v)} />
      </Card>
      <Card title="依程式調整">
        <p className="hint">終端機：Cmd+C/V/T/W/N/F/A 自動改成 Ctrl+Shift 版本、Cmd+K 清除畫面。檔案總管：Cmd+Backspace 刪除檔案、Cmd+↑ 上一層、Cmd+↓ 開啟、Cmd+I 內容。</p>
        <label className="row">
          <div>
            <div className="row-label">終端機程式</div>
            <div className="hint">以逗號分隔，支援 * 萬用字元</div>
          </div>
          <input className="text" style={{ width: 320 }} value={e.terminal_apps.join(", ")} onChange={(ev) => setEngine("terminal_apps", ev.target.value.split(",").map((x) => x.trim()).filter(Boolean))} />
        </label>
      </Card>
      <Card title="自訂映射">
        <p className="hint">from 須含 cmd 或 option，例：cmd+t → ctrl+t；to 可用逗號串連：shift+end, backspace</p>
        <table className="table">
          <tbody>
            {e.shortcuts.map((s, i) => (
              <tr key={i}>
                <td>
                  <input className="text" value={s.from} onChange={(ev) => setShortcut(i, { ...s, from: ev.target.value })} />
                </td>
                <td className="arrow">→</td>
                <td>
                  <input className="text" value={s.to} onChange={(ev) => setShortcut(i, { ...s, to: ev.target.value })} />
                </td>
                <td>
                  <button className="link" onClick={() => setShortcut(i, null)}>
                    刪除
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        <button className="ghost" onClick={() => setEngine("shortcuts", [...e.shortcuts, { from: "cmd+", to: "ctrl+" }])}>
          ＋ 新增映射
        </button>
      </Card>
    </section>
  );
}

function Ime({ config, edit, setEngine }: { config: Config; edit: (fn: (c: Config) => Config) => void; setEngine: <K extends keyof EngineConfig>(k: K, v: EngineConfig[K]) => void }) {
  const e = config.engine;
  return (
    <section className="stack">
      <Card title="Caps Lock">
        <Toggle label="按下立即切換中英、長按大寫鎖定" hint="按下的瞬間就切換，不用等放開；按住超過判定時間會改回原語言並開啟大寫鎖定。大寫鎖定開著時按一下只會關掉它（同 macOS）" checked={e.caps_lock_switch} onChange={(v) => setEngine("caps_lock_switch", v)} />
        <label className="row">
          <div>
            <div className="row-label">長按判定：{e.tap_threshold_ms} ms</div>
          </div>
          <input type="range" min={150} max={800} step={10} value={e.tap_threshold_ms} onChange={(ev) => setEngine("tap_threshold_ms", Number(ev.target.value))} />
        </label>
      </Card>
      <Card title="輸入法">
        <Select
          label="切換方式"
          hint="微軟注音/倉頡用「自動」；第三方輸入法切不動時改 Shift 或 Ctrl+Space"
          value={config.ime.toggle_method}
          options={[
            ["auto", "自動（IMM，失敗改送 Shift）"],
            ["imm", "只用 IMM"],
            ["shift", "送出 Shift"],
            ["ctrl_space", "送出 Ctrl+Space"],
          ]}
          onChange={(v) => edit((c) => ({ ...c, ime: { ...c.ime, toggle_method: v } }))}
        />
        <Toggle label="每個 App 各自記住中英狀態" checked={config.ime.per_app_state} onChange={(v) => edit((c) => ({ ...c, ime: { ...c.ime, per_app_state: v } }))} />
      </Card>
      <Card title="中文標點">
        <Toggle label="使用 Mac 注音的標點鍵位" hint="中文模式下：Shift + ,  .  /  ;  1 = ，。？：！ ｜ \ 或 ' = 、 ｜ [ ] = 「」 ｜ Shift + [ ] = 『』 ｜ Shift + ' = ； ｜ Shift + 9 0 = （） ｜ Option + Shift + , . = 《》。英文模式不受影響" checked={config.engine.mac_punctuation} onChange={(v) => edit((c) => ({ ...c, engine: { ...c.engine, mac_punctuation: v } }))} />
      </Card>
      <Card title="畫面提示">
        <Toggle label="切換時在游標旁顯示「注 / A」" checked={config.osd.enabled} onChange={(v) => edit((c) => ({ ...c, osd: { ...c.osd, enabled: v } }))} />
        <label className="row">
          <div className="row-label">停留時間：{config.osd.duration_ms} ms</div>
          <input type="range" min={200} max={2000} step={50} value={config.osd.duration_ms} onChange={(ev) => edit((c) => ({ ...c, osd: { ...c.osd, duration_ms: Number(ev.target.value) } }))} />
        </label>
      </Card>
    </section>
  );
}

function Exclusions({ config, status, setEngine }: { config: Config; status: Status; setEngine: <K extends keyof EngineConfig>(k: K, v: EngineConfig[K]) => void }) {
  const list = config.engine.exclusions;
  const [draft, setDraft] = useState("");
  const add = (p: string) => {
    const v = p.trim();
    if (v && !list.some((x) => x.toLowerCase() === v.toLowerCase())) setEngine("exclusions", [...list, v]);
  };
  return (
    <section className="stack">
      <Card title="排除清單">
        <p className="hint">程式檔名或視窗標題，支援 * 與 ? 萬用字元。遠端桌面、虛擬機、遊戲放這裡，避免按鍵被映射兩次。</p>
        <ul className="list">
          {list.map((p) => (
            <li key={p}>
              <code>{p}</code>
              <button className="link" onClick={() => setEngine("exclusions", list.filter((x) => x !== p))}>
                移除
              </button>
            </li>
          ))}
        </ul>
        <div className="btns">
          <input className="text" placeholder="例：game*.exe" value={draft} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => e.key === "Enter" && (add(draft), setDraft(""))} />
          <button className="ghost" onClick={() => (add(draft), setDraft(""))}>
            加入
          </button>
        </div>
      </Card>
      <Card title="遊戲與全螢幕">
        <Toggle
          label="全螢幕遊戲時自動停用"
          hint="偵測到全螢幕 D3D 遊戲、簡報模式或全螢幕程式時暫停映射，離開後自動恢復"
          checked={config.engine.auto_disable_fullscreen}
          onChange={(v) => setEngine("auto_disable_fullscreen", v)}
        />
      </Card>
      <Card title="小技巧">
        <p className="hint">
          切到想排除的程式，再回來這頁——上次的前景程式是 <code>{status.foreground || "—"}</code>。
        </p>
      </Card>
    </section>
  );
}

function Screenshot({ config, edit }: { config: Config; edit: (fn: (c: Config) => Config) => void }) {
  const sc = config.screenshot;
  const set = <K extends keyof ScreenshotConfig>(k: K, v: ScreenshotConfig[K]) => edit((c) => ({ ...c, screenshot: { ...c.screenshot, [k]: v } }));
  const shoot = (mode: "fullscreen" | "region" | "window") => invoke("capture", { mode, clipboardOnly: false });
  return (
    <section className="stack">
      <Card title="立即截圖">
        <p className="hint">按下後設定視窗會先隱藏。框選時拖曳選範圍，空白鍵切換「選視窗」，Esc 取消。</p>
        <div className="btns">
          <button className="primary" onClick={() => shoot("fullscreen")}>全螢幕（⌘⇧3）</button>
          <button className="ghost" onClick={() => shoot("region")}>框選（⌘⇧4）</button>
          <button className="ghost" onClick={() => shoot("window")}>選視窗（⌘⇧4 → 空白鍵）</button>
        </div>
      </Card>
      <Card title="快捷鍵">
        <Toggle label="啟用 Cmd+Shift+3 / 4" hint="再加 Ctrl（⌃⌘⇧3/4）只複製到剪貼簿、不存檔" checked={sc.hotkeys} onChange={(v) => set("hotkeys", v)} />
        <Toggle
          label="使用 Windows 原生截圖"
          hint="⌘⇧3＝Win+PrtScn；⌘⇧4＝剪取工具矩形模式，按空白鍵切成視窗模式後點一下擷取該視窗。截好的圖會像 Mac 一樣放到桌面（下方可改資料夾）。關閉則使用 MacWin 內建截圖（右下角縮圖＋標註）。"
          checked={sc.native}
          onChange={(v) => set("native", v)}
        />
      </Card>
      <Card title="儲存">
        <label className="row">
          <div>
            <div className="row-label">存檔位置</div>
            <div className="hint">填 Desktop 或資料夾完整路徑，例：D:\截圖</div>
          </div>
          <input className="text" value={sc.save_dir} onChange={(e) => set("save_dir", e.target.value)} />
        </label>
        <Toggle label="同時複製到剪貼簿" checked={sc.copy_clipboard} onChange={(v) => set("copy_clipboard", v)} />
        {!sc.native && (
          <Toggle label="右下角顯示縮圖" hint="點縮圖開啟標註；不理它會自動存檔；按右鍵立即存檔" checked={sc.thumbnail} onChange={(v) => set("thumbnail", v)} />
        )}
        {!sc.native && (
          <label className="row">
            <div className="row-label">縮圖停留：{sc.thumbnail_seconds} 秒</div>
            <input type="range" min={2} max={15} value={sc.thumbnail_seconds} onChange={(e) => set("thumbnail_seconds", Number(e.target.value))} />
          </label>
        )}
      </Card>
    </section>
  );
}

function Recorder({ config, edit }: { config: Config; edit: (fn: (c: Config) => Config) => void }) {
  const r = config.recorder;
  const set = <K extends keyof RecorderConfig>(k: K, v: RecorderConfig[K]) => edit((c) => ({ ...c, recorder: { ...c.recorder, [k]: v } }));
  return (
    <section className="stack">
      <Card title="開始錄影">
        <p className="hint">按 ⌘⇧5（Alt+Shift+5）叫出工具列；錄影中再按一次、點畫面上方的「停止」或系統匣圖示即可停止。</p>
        <div className="btns">
          <button className="primary" onClick={() => invoke("capture_bar")}>開啟工具列</button>
          <button className="ghost" onClick={() => invoke("record_start", { region: false })}>錄製整個螢幕</button>
          <button className="ghost" onClick={() => invoke("record_start", { region: true })}>錄製選取範圍</button>
        </div>
      </Card>
      <Card title="聲音與畫面">
        <Toggle label="錄製系統聲音" checked={r.system_audio} onChange={(v) => set("system_audio", v)} />
        <Toggle label="錄製麥克風" checked={r.mic} onChange={(v) => set("mic", v)} />
        <Toggle label="顯示滑鼠點擊" hint="點擊處出現圓圈（左鍵藍、右鍵紅），會一起錄進影片" checked={r.show_clicks} onChange={(v) => set("show_clicks", v)} />
        <Select
          label="編碼"
          hint="使用顯示卡硬體編碼；不支援時自動改用 H.264"
          value={r.encoder}
          options={[
            ["h264", "H.264（相容性最好）"],
            ["hevc", "HEVC / H.265（檔案較小）"],
            ["av1", "AV1（需較新顯示卡）"],
          ]}
          onChange={(v) => set("encoder", v)}
        />
        <Select
          label="每秒影格"
          value={String(r.fps)}
          options={[
            ["24", "24 fps"],
            ["30", "30 fps"],
            ["60", "60 fps"],
          ]}
          onChange={(v) => set("fps", Number(v))}
        />
        <label className="row">
          <div>
            <div className="row-label">存檔位置</div>
            <div className="hint">Desktop 或資料夾完整路徑</div>
          </div>
          <input className="text" value={r.save_dir} onChange={(e) => set("save_dir", e.target.value)} />
        </label>
      </Card>
    </section>
  );
}


function General({
  config,
  edit,
  update,
  setUpdate,
}: {
  config: Config;
  edit: (fn: (c: Config) => Config) => void;
  update: UpdateInfo | null;
  setUpdate: (u: UpdateInfo | null) => void;
}) {
  const g = config.general;
  const set = <K extends keyof GeneralConfig>(k: K, v: GeneralConfig[K]) => edit((c) => ({ ...c, general: { ...c.general, [k]: v } }));
  const [info, setInfo] = useState<{ version: string; elevated: boolean; update_source: string | null } | null>(null);
  const [msg, setMsg] = useState("");
  const [progress, setProgress] = useState<number | null>(null);
  useEffect(() => {
    invoke<typeof info>("system_info").then(setInfo);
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
      setMsg(String(e));
    }
  };
  const install = async () => {
    setProgress(0);
    try {
      await invoke("update_install");
    } catch (e) {
      setProgress(null);
      setMsg(`更新失敗：${e}`);
    }
  };
  return (
    <section className="stack">
      <Card title="啟動">
        <Toggle label="登入 Windows 時自動啟動" hint="啟動後只在系統匣顯示圖示" checked={g.autostart} onChange={(v) => set("autostart", v)} />
        <Toggle
          label="以系統管理員身分執行"
          hint="一般權限的程式攔不到「以系統管理員身分執行」視窗裡的按鍵。開啟後每次啟動會跳 UAC；開機自動啟動改用工作排程器，不會每次詢問。"
          checked={g.run_as_admin}
          onChange={(v) => set("run_as_admin", v)}
        />
        <p className="hint">
          目前權限：{info?.elevated ? "系統管理員" : "一般使用者"}
          {!info?.elevated && (
            <button className="link" onClick={() => invoke("restart_elevated").catch((e) => setMsg(String(e)))}>
              立即以管理員重新啟動
            </button>
          )}
        </p>
      </Card>
      <Card title="更新">
        <Toggle label="啟動時檢查新版本" checked={g.check_updates} onChange={(v) => set("check_updates", v)} />
        <p className="hint">
          目前版本 v{info?.version}　·　來源：{info?.update_source ?? "本機開發版（不檢查更新）"}
        </p>
        {update && (
          <div className="update-box">
            <div className="row-label">新版本 v{update.version} 可以安裝</div>
            {update.notes && <pre className="notes">{update.notes}</pre>}
            {progress !== null ? (
              <div className="bar">
                <div style={{ width: `${progress}%` }} />
              </div>
            ) : (
              <button className="primary" onClick={install}>
                下載並安裝（完成後自動重新啟動）
              </button>
            )}
          </div>
        )}
        <div className="btns">
          <button className="ghost" onClick={check} disabled={!info?.update_source}>
            檢查更新
          </button>
          {msg && <span className="hint">{msg}</span>}
        </div>
      </Card>
      <Card title="關於">
        <p className="hint">MacWin 以 AGPL-3.0 授權開源。鍵盤 hook 只在本機處理按鍵，不記錄、不上傳任何輸入內容。</p>
      </Card>
    </section>
  );
}

function ConfigFile({ onReload, setNotices, flash }: { onReload: () => void; setNotices: (n: string[]) => void; flash: (m: string) => void }) {
  const [path, setPath] = useState("");
  useEffect(() => {
    invoke<string>("config_path").then(setPath);
  }, []);
  const reload = async () => {
    try {
      const w = await invoke<string[]>("reload_config");
      setNotices(w);
      onReload();
      flash("已重新載入設定檔");
    } catch (e) {
      setNotices([`設定檔有誤，未套用：${e}`]);
    }
  };
  return (
    <section className="stack">
      <Card title="TOML 設定檔">
        <p className="hint">
          位置：<code>{path}</code>
        </p>
        <div className="btns">
          <button className="ghost" onClick={() => invoke("open_config_file")}>
            用記事本開啟
          </button>
          <button className="primary" onClick={reload}>
            重新載入
          </button>
        </div>
      </Card>
    </section>
  );
}
