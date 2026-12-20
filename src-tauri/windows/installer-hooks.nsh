; Vanta Deck's additions to Tauri's NSIS installer
; (tauri.conf.json: bundle.windows.nsis.installerHooks).

; Windows keeps a shortcut's picture in its icon cache, keyed by the program's
; path. An update keeps the path, so a new icon would not reach the desktop,
; the Start menu or the taskbar until that cache is rebuilt. After every
; install and update: tell the shell that icons changed, then let Windows'
; own tool refresh the user's icon cache. A 32-bit installer reaches the real
; System32 through Sysnative; nothing here needs administrator rights.
!macro NSIS_HOOK_POSTINSTALL
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
  Push $0
  StrCpy $0 "$WINDIR\Sysnative\ie4uinit.exe"
  IfFileExists $0 +2 0
    StrCpy $0 "$SYSDIR\ie4uinit.exe"
  nsExec::Exec '"$0" -show'
  Pop $0
  Pop $0
!macroend
