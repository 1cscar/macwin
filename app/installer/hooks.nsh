; MacWin installer hooks (Tauri NSIS).

; Close a running MacWin before files are replaced (update / reinstall).
!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /IM macwin-app.exe /F'
!macroend

; Remove start-at-login entries when uninstalling.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'taskkill /IM macwin-app.exe /F'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "MacWin"
  nsExec::Exec 'schtasks /Delete /TN MacWin /F'
!macroend
