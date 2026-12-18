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

## 進度

| 里程碑 | 內容 | 狀態 |
|---|---|---|
| M1 | WH_KEYBOARD_LL 攔鍵 + Cmd/Option 映射、Caps Lock 短按/長按、IME 中英切換、Ctrl+Alt+M、OSD、系統匣 | ✅ |
| M2 | 快捷鍵映射表、文字編輯鍵、排除清單 | 🟡 映射表/排除清單已可用；遊戲自動偵測未做 |
| M3 | 截圖（WGC 框選/視窗/縮圖/標註） | ✅ |
| M4 | 錄影（MF 硬體編碼 MP4） | ⏳ |
| M5 | 管理員權限、開機自動啟動、自動更新、簽章 | ⏳ |

### 按鍵行為（PC 鍵盤預設）

| 實體鍵 | 角色 | 行為 |
|---|---|---|
| Alt（空白鍵旁） | Command | Cmd+C/V/X/Z/A/S/F/W → Ctrl 版、Cmd+Q → Alt+F4、Cmd+←/→ 行首行尾、Cmd+↑/↓ 文件頭尾、Cmd+Backspace 刪到行首；其他組合（Cmd+Tab…）照舊當 Alt |
| Win | Option | Option+←/→ 單字移動、Option+Backspace 刪單字；單按仍開開始功能表；Win+E 等照舊 |
| Caps Lock | — | 短按切中英（畫面中央顯示「中 / A」）、長按大寫鎖定；大寫開著時短按會關掉 |
| Ctrl+Alt+M | — | 全域啟用/停用 |
| Cmd+Shift+3 | — | 全螢幕截圖（所有螢幕合成一張） |
| Cmd+Shift+4 | — | 框選截圖；再按空白鍵改成選視窗，Esc 取消 |
| Ctrl+Cmd+Shift+3/4 | — | 只複製到剪貼簿，不存檔 |

截圖後右下角會出現縮圖：點一下開啟標註（畫筆、螢光筆、方框、箭頭、文字、馬賽克），不理它會自動存檔，按右鍵立即存檔。預設存到桌面並同時複製到剪貼簿。

Apple 鍵盤請在「鍵位與快捷鍵」把 Command 設成 Win、Option 設成 Alt。

### 手動測試清單

1. 記事本：Alt+C / Alt+V 複製貼上；Alt+← / Alt+→ 跳行首行尾；Shift+Alt+← 選到行首；Win+← 以單字移動。
2. Alt+Tab 切換視窗正常；單按 Win 開開始功能表；單按 Alt 不會跳到選單列。
3. 微軟注音：短按 Caps Lock 切中英並出現「中 / A」；按住 Caps Lock 開大寫。
4. Ctrl+Alt+M 停用後 Alt+C 不再複製；再按一次恢復。
5. 開遠端桌面（mstsc）時按鍵原樣傳入。
6. Alt+Shift+4 框選一塊、空白鍵切成選視窗；點縮圖開啟標註，畫箭頭後按「儲存」，桌面出現檔案且剪貼簿可貼上。

開發用的截圖測試程式：`cargo run -p macwin-screenshot --example grab -- out.png`（擷取整個桌面）。

## 設定

設定存成 TOML（見 [`config.toml`](config.toml)），進階使用者可直接編輯。

## 授權

AGPL-3.0（見 [LICENSE](LICENSE)）。

## 防毒誤判說明

本程式會攔截鍵盤事件（行為接近鍵盤側錄程式），Defender 可能誤判。
開源＋README 說明＋程式碼簽章都能降低誤判機率。