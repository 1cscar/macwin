# 開發與發布

[← 回到首頁](../README.md)

## 執行

需要 Rust stable 和 Node.js 22。

```powershell
cd frontend
npm install
npm run dev
```

```powershell
cargo run -p macwin-app   # 另開一個終端機
```

## 打包

```powershell
cd frontend; npm run build; cd ../app
../frontend/node_modules/.bin/tauri build
```

## 測試

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets
```

端對端測試會開一個測試視窗，用模擬按鍵驗證映射：

```powershell
$env:MACWIN_TEST_INJECTED = "1"; Start-Process target\debug\macwin-app.exe
```

```powershell
powershell -NoProfile -STA -ExecutionPolicy Bypass -File tools\e2e\run.ps1
```

## 結構

| 路徑 | 內容 |
|---|---|
| `crates/engine` | 鍵盤 hook、狀態機、設定檔 |
| `crates/ime` | 中英切換 |
| `crates/osd` | 游標旁的提示 |
| `crates/screenshot` | 截圖 |
| `crates/recorder` | 錄影 |
| `app` | Tauri 主程式：系統匣、視窗、更新 |
| `frontend` | 設定介面、標註、工具列 |
| `tools/mac` | Mac 遠端腳本 |

## 發布

1. 改 `app/tauri.conf.json` 和 `Cargo.toml` 的版本號。
2. 推送標籤：`git tag v0.2.0`，再 `git push origin v0.2.0`。

GitHub Actions 會建置、簽章並發布安裝檔。需要的 repository secrets：

| Secret | 內容 |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | 更新簽章私鑰（自動更新必要） |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 私鑰密碼（選用） |
| `WINDOWS_CERTIFICATE` | 程式碼簽章憑證 `.pfx` 的 base64（選用） |
| `WINDOWS_CERTIFICATE_PASSWORD` | 憑證密碼（選用） |
