; WinDM installer hooks (Tauri NSIS installerHooks).
; Before install: stop the browser helper and WinDM (see NSIS_HOOK_PREINSTALL).
; After install:
;  - register the browser extension's helper (windm-nmhost) for Chrome, Edge and Firefox;
;  - offer WinDM for magnet: links and .torrent files (listed in Windows
;    "Default apps" and "Open with"). WinDM takes magnet: links only when no
;    other app handles them yet, so it never takes them from another app.
; After uninstall: remove all of that again.

; Before copying (v1.5): stop the browser helper and WinDM, so updating works with the browser open
; (owner: the installer failed while Edge kept windm-nmhost.exe running).
!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /F /T /IM windm-nmhost.exe'
  nsExec::Exec 'taskkill /F /T /IM windm.exe'
  Sleep 800
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; The helper's name before v1.9.13 (com.oxidm.host) isn't registered any more since v1.9.20: take it off this PC.
  ; shortcut: only matters on PCs that had WinDM 1.9.13-1.9.19; drop once only fresh installs are left.
  DeleteRegKey HKCU "Software\Google\Chrome\NativeMessagingHosts\com.oxidm.host"
  DeleteRegKey HKCU "Software\Microsoft\Edge\NativeMessagingHosts\com.oxidm.host"
  Delete "$INSTDIR\com.oxidm.host.json"
  Delete "$INSTDIR\oxidm-nmhost.exe"
  nsExec::Exec '"$INSTDIR\windm-nmhost.exe" install --browser chrome --extension-id gnpbidgogelnpdkjggbjmeghpfmmkadf --binary-path "$INSTDIR\windm-nmhost.exe"'
  nsExec::Exec '"$INSTDIR\windm-nmhost.exe" install --browser edge --extension-id gnpbidgogelnpdkjggbjmeghpfmmkadf --binary-path "$INSTDIR\windm-nmhost.exe"'
  ; Firefox: its own manifest (com.windm.host.firefox.json, allowed_extensions) under Mozilla's key (docs/plans/firefox-addon.md).
  nsExec::Exec '"$INSTDIR\windm-nmhost.exe" install --browser firefox --extension-id hussain@windm --binary-path "$INSTDIR\windm-nmhost.exe"'

  WriteRegStr HKCU "Software\Classes\WinDM.Magnet" "" "Magnet link"
  WriteRegStr HKCU "Software\Classes\WinDM.Magnet" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\WinDM.Magnet\DefaultIcon" "" "$INSTDIR\windm.exe,0"
  WriteRegStr HKCU "Software\Classes\WinDM.Magnet\shell\open\command" "" '"$INSTDIR\windm.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\WinDM.Torrent" "" "Torrent file"
  WriteRegStr HKCU "Software\Classes\WinDM.Torrent\DefaultIcon" "" "$INSTDIR\windm.exe,0"
  WriteRegStr HKCU "Software\Classes\WinDM.Torrent\shell\open\command" "" '"$INSTDIR\windm.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.torrent\OpenWithProgids" "WinDM.Torrent" ""
  WriteRegStr HKCU "Software\WinDM\Capabilities" "ApplicationName" "WinDM"
  WriteRegStr HKCU "Software\WinDM\Capabilities" "ApplicationDescription" "Download manager for files, videos and torrents"
  WriteRegStr HKCU "Software\WinDM\Capabilities\FileAssociations" ".torrent" "WinDM.Torrent"
  WriteRegStr HKCU "Software\WinDM\Capabilities\URLAssociations" "magnet" "WinDM.Magnet"
  WriteRegStr HKCU "Software\RegisteredApplications" "WinDM" "Software\WinDM\Capabilities"

  ReadRegStr $0 HKCR "magnet\shell\open\command" ""
  StrCmp $0 "" 0 +5
    WriteRegStr HKCU "Software\Classes\magnet" "" "URL:Magnet link"
    WriteRegStr HKCU "Software\Classes\magnet" "URL Protocol" ""
    WriteRegStr HKCU "Software\Classes\magnet\shell\open\command" "" '"$INSTDIR\windm.exe" "%1"'
    WriteRegStr HKCU "Software\WinDM" "OwnsMagnet" "1"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey HKCU "Software\Google\Chrome\NativeMessagingHosts\com.windm.host"
  DeleteRegKey HKCU "Software\Microsoft\Edge\NativeMessagingHosts\com.windm.host"
  Delete "$INSTDIR\com.windm.host.json"
  DeleteRegKey HKCU "Software\Mozilla\NativeMessagingHosts\com.windm.host"
  Delete "$INSTDIR\com.windm.host.firefox.json"

  ReadRegStr $0 HKCU "Software\WinDM" "OwnsMagnet"
  StrCmp $0 "1" 0 +2
    DeleteRegKey HKCU "Software\Classes\magnet"
  DeleteRegKey HKCU "Software\Classes\WinDM.Magnet"
  DeleteRegKey HKCU "Software\Classes\WinDM.Torrent"
  DeleteRegValue HKCU "Software\Classes\.torrent\OpenWithProgids" "WinDM.Torrent"
  DeleteRegValue HKCU "Software\RegisteredApplications" "WinDM"
  DeleteRegKey HKCU "Software\WinDM"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "WinDM"
  ; Windows' own on/off for it (Settings > Apps > Startup), which WinDM's Start with Windows switch writes since #22.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "WinDM"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
