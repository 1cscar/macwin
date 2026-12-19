# MacWin — 在 Windows 上用 Mac 的鍵盤習慣

> Command／Option 鍵位、Caps Lock 切中英、Mac 風格截圖與螢幕錄影。
> 用 Rust + Tauri v2 打造，AGPL-3.0 開源。

**MacWin** brings Mac keyboard habits to Windows: ⌘/⌥ layout, instant Caps Lock Chinese/English switching, Mac-style screenshots and screen recording, also when you control the PC remotely from a Mac. Windows 10/11, free and open source.

## 安裝

1. 到 [Releases](../../releases/latest) 下載 **`MacWin_x.y.z_x64-setup.exe`**。
2. 雙擊安裝。不需要系統管理員權限，會建立桌面與開始功能表捷徑，裝完就能用。
3. MacWin 會常駐在系統匣（右下角）。關掉設定視窗不會結束程式，要結束請在系統匣圖示按右鍵 →「結束 MacWin」。

新版本發布後，MacWin 會在啟動時提示，到「關於與更新」頁按「立即更新」即可。更新檔都有簽章，MacWin 會先驗證簽章才安裝。

> 若 SmartScreen 或 Defender 跳出警告，請看下方的[防毒誤判說明](#防毒誤判說明)。

## 功能

### 鍵位（PC 鍵盤預設）

| 實體鍵 | 角色 | 行為 |
|---|---|---|
| Alt（空白鍵旁） | Command | 與 macOS 相同：Cmd+任何字母／數字／標點 → Ctrl 版（⌘C/V/X/Z/A/S/F/W/T/N…）、⌘⇧Z 重做、⌘Q 關閉程式、⌘H/⌘M 最小化、⌘. 取消、⌘[ / ⌘] 上一頁下一頁、⌘Space 搜尋、⌘⌥Esc 工作管理員、⌃⌘Q 鎖定、⌃⌘F 全螢幕、⌘+點擊 = Ctrl+點擊；Cmd+Tab 照舊切換程式 |
| Win | Option | Option+字母輸入 Mac 特殊符號（⌥A=å、⌥C=ç、⌥2=™、⌥-=–…）、Option+←/→/↑/↓ 以單字／段落移動、Option+Backspace/Delete 刪一個字；單按仍開開始功能表 |
| Ctrl | Control | 與 macOS 文字框相同：Ctrl+A/E 行首行尾、Ctrl+F/B/N/P 移動、Ctrl+D/H 刪字、Ctrl+K 刪到行尾；Ctrl+Space 切換輸入法；Ctrl+←/→ 切換桌面、Ctrl+↑ 工作檢視 |
| Caps Lock | — | **按下的瞬間**就切換中英（游標下方出現藍色的「注 / A」）；按住超過 500 ms 改為大寫鎖定；大寫開著時按一下只會關掉它 |
| Ctrl+Alt+M | — | 全域啟用／停用 |

文字編輯：⌘←/→ 行首行尾、⌘↑/↓ 文件頭尾、⌘Backspace 刪到行首、⌘Delete 刪到行尾；加 Shift 即為選取。

依程式自動調整：
- **終端機**（Windows Terminal、PowerShell、cmd…）：⌘C/V/T/W/N/F/A 改送 Ctrl+Shift 版本、⌘K 清除畫面，Ctrl+A/E 等交給 shell 自己處理。
- **檔案總管**：⌘Backspace 刪除檔案、⌘↑ 上一層、⌘↓ 開啟、⌘I 內容，跟 Finder 一樣。

- **Apple 鍵盤**：在「鍵盤」把 Command 設成 Win、Option 設成 Alt。
- **中文標點**（中文模式、鍵位同 Mac 注音）：Shift + `,` `.` `/` `;` `1` = ，。？：！；`\` 或 `'` = 、；`[` `]` = 「」；Shift + `[` `]` = 『』；Shift + `'` = ；；Shift + `9` `0` = （）；Option + Shift + `,` `.` = 《》。
- **從 Mac 遠端控制**：用網易 UU 遠端或瀏覽器版的遠端軟體（TailRemote；其他可在「遠端控制」頁加入）連進來時，Mac 鍵盤的 ⌘／⌥ 會自動照 Mac 的位置使用，不影響本機鍵盤的設定。⌘⇧3／4／5 會被 Mac 自己攔走，遠端請改按 ⌃⇧3（全螢幕）、⌃⇧4（框選）、⌃⇧5（截圖錄影列）。⌘Tab、⌘Space 也一樣，遠端改按 ⌥Tab、⌥Space。也可以在 Mac 上用 [Hammerspoon 腳本](tools/mac/macwin-remote.lua)：只有在你指定的遠端網址的分頁，或從那個網址加到 Dock 的 App 上，⌘ 快捷鍵才會直接送到 Windows。想繼續用 ⌘⇧3／4／5，請在 Mac「系統設定 → 鍵盤 → 鍵盤快速鍵 → 截圖」取消勾選。從 Windows 電腦連進來的話，請在「遠端控制」頁關閉這個選項。
- **自訂映射**：可在介面或 TOML 新增，例如 `cmd+t → ctrl+t`。
- **排除清單**：遠端桌面、VM 這類程式會原樣通過按鍵，避免被映射兩次。全螢幕遊戲、簡報期間也會自動暫停；瀏覽器、播放器、編輯器全螢幕時則照常使用 Mac 鍵位。
- **中英切換**：支援微軟注音／倉頡／拼音；第三方輸入法可改用 Shift 或 Ctrl+Space 切換。每個 App 可以各自記住中英狀態（選用）。
- **例外**：⌥G 不會輸出 ©，因為 Windows 的 Xbox Game Bar 會直接攔截 Win+G，任何鍵盤程式都擋不住。

### 截圖（Windows 原生）

| 快捷鍵 | 動作 |
|---|---|
| Cmd+Shift+3 | 全螢幕截圖（Windows 原生 Win+PrtScn），存到**桌面**並複製到剪貼簿 |
| Cmd+Shift+4 | 開啟 Windows 剪取工具的**矩形**選取，拖曳即可裁剪 |
| Cmd+Shift+4 → 空白鍵 → 左鍵 | 切成**視窗**模式，點一下擷取該視窗；再按空白鍵切回矩形，Esc 取消 |
| Ctrl+Cmd+Shift+3 | 全螢幕只複製到剪貼簿，不存檔 |

截好的圖跟 Mac 一樣放在**桌面**，檔名如 `截圖 2026-12-19 15.04.05.png`（可在「截圖」頁改存檔資料夾）。MacWin 會把 Windows 自動存到「圖片\螢幕擷取畫面」的檔案搬到桌面；若剪取工具沒開自動存檔，就改從剪貼簿存。剪取工具的通知仍會出現，點一下可標註。若想改用 MacWin 內建截圖（右下角縮圖、MacWin 標註工具），在「截圖」頁關閉「使用 Windows 截圖工具」。

### 錄影

按 **Cmd+Shift+5** 叫出工具列，可以截圖、錄製整個螢幕或錄製選取範圍，也能選擇要不要錄系統聲音、麥克風、顯示滑鼠點擊。

- 錄影中畫面上方有計時與「停止」按鈕。這個按鈕不會被錄進影片。
- 停止方式：再按一次 Cmd+Shift+5、按停止按鈕，或點系統匣圖示。
- 輸出 MP4，用顯示卡硬體編碼（H.264／HEVC／AV1），幾乎不吃 CPU。

### 一般

- **開機自動啟動**：預設開啟。
- **以系統管理員身分執行**：一般權限的程式攔不到「以系統管理員身分執行」視窗裡的按鍵。開啟後，開機自動啟動會改用工作排程器，所以不會每次登入都跳 UAC。
- **自動檢查更新**：啟動時向 GitHub Releases 檢查新版本。
- **設定檔**：所有設定都存在 `%APPDATA%\MacWin\config.toml`，進階使用者可以直接編輯，完整註解見 [`config.toml`](config.toml)。

## 防毒誤判說明

MacWin 用 `WH_KEYBOARD_LL` 鍵盤 hook 攔截按鍵來做鍵位映射，這個行為和鍵盤側錄程式很像，所以 Windows Defender、SmartScreen 或其他防毒軟體可能發出警告。

- **MacWin 不記錄、不儲存、不上傳任何按鍵內容。** 按鍵只在記憶體中即時轉換。程式碼完全公開，核心邏輯在 [`crates/engine/src/machine.rs`](crates/engine/src/machine.rs)，可以自行檢查。
- MacWin 唯一的網路連線是檢查與下載更新（`github.com/<本專案>/releases`）。
- 安裝檔由 GitHub Actions 從公開原始碼自動建置。
- **SmartScreen「Windows 已保護您的電腦」**：未簽章或新發布的程式常見這個提示，按「其他資訊」→「仍要執行」即可。
- **Defender 誤判**：可以到 [Microsoft 安全性情報](https://www.microsoft.com/wdsi/filesubmission)回報誤判，選「Incorrectly detected as malware」。
- 維護者若設定了程式碼簽章憑證，誤判會明顯減少，設定方式見下方。

## 開發

需要：Rust stable、Node.js 22、WebView2（Windows 10/11 內建）。

```powershell
cd frontend
npm install
npm run dev          # 前端 dev server http://localhost:1420（debug 版主程式會連這裡）
```

```powershell
cargo run -p macwin-app   # 另開一個終端機
```

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets
```

打包安裝檔：

```powershell
cd frontend; npm run build; cd ../app
../frontend/node_modules/.bin/tauri build
```

端對端測試（會開一個測試視窗，用模擬的實體按鍵驗證所有映射，不會動到你的文件）：

```powershell
$env:MACWIN_TEST_INJECTED = "1"; Start-Process target\debug\macwin-app.exe
```

```powershell
powershell -NoProfile -STA -ExecutionPolicy Bypass -File tools\e2e\run.ps1
```

開發用的小工具：
- `cargo run -p macwin-screenshot --example grab -- out.png`：擷取整個桌面。
- `cargo run -p macwin-recorder --example rec -- out.mp4 5`：錄 5 秒。

### 結構

```
crates/engine     鍵盤 hook + 純狀態機（可單元測試）、設定檔、前景程式追蹤
crates/ime        IMM 中英切換（Shift / Ctrl+Space 備援）、per-app 狀態
crates/osd        游標旁的「注 / A」提示
crates/screenshot WGC 擷取（GDI 備援）、框選遮罩、縮圖、PNG / 剪貼簿
crates/recorder   WGC → Media Foundation 硬體編碼 MP4、WASAPI 音訊、點擊提示
app/              Tauri v2 主程式：系統匣、視窗、權限、開機啟動、更新
frontend/         React 設定介面、標註編輯器、Cmd+Shift+5 工具列
```

### 發布新版本（維護者）

1. 推一個 tag，例如 `git tag v0.2.0 && git push origin v0.2.0`。[release workflow](.github/workflows/release.yml) 會：
   - 用 tag 的版本號建置 NSIS 安裝檔；
   - 產生更新檔簽章與 `latest.json`；
   - 發布 GitHub Release。
2. 在 repo 的 **Settings → Secrets and variables → Actions** 設定：

| Secret | 必要 | 內容 |
|---|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | 自動更新需要 | 更新簽章私鑰檔的內容（公鑰已寫在 `app/tauri.conf.json`） |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 選用 | 私鑰密碼（沒有就不用設） |
| `WINDOWS_CERTIFICATE` | 選用 | 程式碼簽章憑證 `.pfx` 的 base64 |
| `WINDOWS_CERTIFICATE_PASSWORD` | 選用 | 憑證密碼 |

更新來源會在 CI 建置時自動帶入 `GITHUB_REPOSITORY`，不需要手動設定。開源專案可以申請 [SignPath Foundation](https://signpath.org/) 的免費程式碼簽章。

## 授權

[AGPL-3.0-or-later](LICENSE)
