<div align="center">

# MacWin

**在 Windows 上用 Mac 的鍵盤習慣**

⌘／⌥ 鍵位 · Caps Lock 切中英 · 截圖與錄影 · 從 Mac 遠端也能用

[<img src="docs/download-windows.svg" alt="下載 Windows 版" height="52">](https://github.com/1cscar/macwin/releases/latest/download/MacWin-setup.exe)
[<img src="docs/mac-script.svg" alt="Mac 遠端腳本" height="52">](#從-mac-遠端控制)

Windows 10／11 · 免費開源 · [所有版本](https://github.com/1cscar/macwin/releases)

</div>

> Mac keyboard layout, Caps Lock Chinese/English switching, Mac-style screenshots and screen recording for Windows, also when you control the PC from a Mac.

## 安裝

下載後雙擊即可，不需要管理員權限。若 Windows 跳出警告，按「其他資訊 → 仍要執行」（[原因](#防毒誤判說明)）。

## 鍵位

| 按鍵 | 功能 |
|---|---|
| **Alt** = ⌘ | ⌘C、⌘V、⌘Z、⌘Tab、⌘Space 搜尋、⌘Q 結束、⌘H 隱藏… |
| **Win** = ⌥ | ⌥← 上個字、⌥⌫ 刪除單字、⌥2 ™ 等符號 |
| **Ctrl** = ⌃ | ⌃A 行首、⌃E 行尾、⌃← ⌃→ 切換桌面 |
| **Caps Lock** | 按一下切換中英，長按大寫鎖定 |
| **Ctrl+Alt+M** | 開關 MacWin |

使用 Apple 鍵盤時，在「鍵盤」頁把 Command 改成 Win、Option 改成 Alt。

### 中文標點

| 按鍵 | 標點 |
|---|---|
| ⇧ `,` `.` `/` `;` `1` | ，。？：！ |
| `\` 或 `'` | 、 |
| ⇧ `'` | ； |
| `[` `]`、⇧ `[` `]` | 「」、『』 |
| ⇧ `9` `0` | （） |
| ⌥⇧ `,` `.` | 《》 |

## 截圖與錄影

| 快捷鍵 | 功能 |
|---|---|
| ⌘⇧3 | 全螢幕截圖 |
| ⌘⇧4 | 選取範圍，按空白鍵改選視窗 |
| ⌘⇧5 | 截圖與錄影工具列，再按一次停止錄影 |

檔案存到桌面，可在設定裡更改。

## 從 Mac 遠端控制

支援網易 UU 遠端和 TailRemote，⌘／⌥ 會自動對應。

部分快捷鍵會先被 Mac 攔走，遠端請改按：

| 功能 | Mac 會攔走 | 改按 |
|---|---|---|
| 截圖、錄影 | ⌘⇧3／4／5 | ⌃⇧3／4／5 |
| 切換程式 | ⌘Tab | ⌥Tab |
| 搜尋 | ⌘Space | ⌥Space |

想直接用原本的 ⌘ 快捷鍵，可以在 Mac 上安裝腳本：

1. 安裝 [Hammerspoon 1.1.1](https://github.com/Hammerspoon/hammerspoon/releases/tag/1.1.1)（不是 Hammerspoon 2），並允許「輔助使用」。
2. 打開 [macwin-remote.lua](tools/mac/macwin-remote.lua)，把內容貼到 Hammerspoon 的 **Open Config**。
3. 將最上面的網址換成你的遠端連結，存檔後按 **Reload Config**。

腳本只在你指定的網頁，或由它加到 Dock 的 App 中作用，按 ⌃⌥⌘M 可暫停。

## 防毒誤判說明

MacWin 需要攔截按鍵才能轉換鍵位，所以可能被防毒軟體誤判。它**不記錄、不上傳任何按鍵內容**，只會連線到 GitHub 檢查更新。安裝檔由 GitHub Actions 從公開原始碼建置。

## 其他

[開發與發布](docs/DEVELOPMENT.md) · [設定檔說明](config.toml) · [AGPL-3.0 授權](LICENSE)
