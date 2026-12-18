# MacWin — Windows 上的 Mac 鍵盤／輸入法

> 一鍵把 Windows 鍵盤變成 Mac 風格：Command/Option 鍵位、中英切換、快捷鍵映射、截圖與錄影。
> Rust + Tauri v2 打造，AGPL-3.0 開源。

## 功能

- **中英切換**：短按 Caps Lock 切換中/英，長按維持原本大寫鎖定（跟 Mac 一樣）；畫面中央短暫顯示「中」或「A」；每個 App 可各自記住中英狀態；支援微軟新倉頡/注音與第三方輸入法。
- **修飾鍵映射**：Command/Option 换成 Mac 鍵位；Cmd+C/V/X/Z/A/S/F/W → Ctrl 版、Cmd+Q → Alt+F4；Cmd+←/→ 行首行尾、Option+←/→ 單字移動、Cmd+Backspace 刪到行首。
- **一鍵開關**：預設 `Ctrl+Alt+M` 全域啟用/停用映射（避免遊戲、遠端桌面、VM 被雙重映射；排除清單可設定）。
- **截圖**：Cmd+Shift+3 全螢幕、Cmd+Shift+4 框選、4+空白鍵選視窗；縮圖可標註、不理它自動存檔；存資料夾＋剪貼簿；Windows.Graphics.Capture。
- **錄影**：Cmd+Shift+5 工具列（全螢幕/區域、麥克風/系統聲音）；Media Foundation 硬體編碼 MP4；系統匣停止按鈕、可顯示滑鼠點擊。
- **基本功**：系統匣常駐、開機自動啟動、GitHub Releases 自動更新；管理員權限选项；TOML 設定檔進階手改。

## 結構

```
macwin/
├─ crates/engine     LLKWHOOK_S 攔鍵 + SendInput 映射（Cmd/Option、Ctrl+Alt+M、排除清單）
├─ crates/ime        IMCC/TSF 中英切換橋接、per-app 狀態
├─ crates/screenshot Windows.Graphics.Capture 截圖/框選/縮圖/標註
├─ crates/recorder   Media Foundation 硬體編碼錄影
├─ crates/osd        「中/A」提示层 + 系統匣
└─ app/              Tauri v2 主程式（視窗、設定 UI）
   frontend/          Vite + React（白藍介面、佈局編輯器）
```

## 開發

```powershell
# 前端
cd frontend
npm install
npm run dev        # dev server http://localhost:1420

# 主程式（需先有 frontend/dist）
cargo build -p macwin-app
# 或
cargo tauri dev
```

## 設定

設定存成 TOML（見 [`config.toml`](config.toml)），進階使用者可直接編輯。

## 授權

AGPL-3.0（見 [LICENSE](LICENSE)）。

## 防毒誤判說明

本程式會攔截鍵盤事件（行為接近鍵盤側錄程式），Defender 可能誤判。
開源＋README 說明＋程式碼簽章都能降低誤判機率。