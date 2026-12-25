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

; The optional ClawdStage module (Settings > Dev Mode) goes with Vanta Deck. Its
; program is asked first to take its hooks out of Claude Code's settings: they
; would stay behind and show an error for every event. Only when that worked is
; it deleted, or nothing could remove them any more. Not in an update: the
; module stays. Vanta Deck is closed by now, and with it ClawdStage; that takes
; up to five seconds, so its files are tried again for that long.
; By name, never the whole folder: what somebody else put there stays.
; (`src/modules/clawdstage/package.rs`; a test there compares the names.)
!macro NSIS_HOOK_POSTUNINSTALL
  Push $0
  Push $1
  Push $2
  StrCpy $0 "$LOCALAPPDATA\VantaDeck\modules\clawdstage"
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$0\clawdstage-cli.exe"
    nsExec::Exec '"$0\clawdstage-cli.exe" hooks uninstall'
    Pop $1
    ${If} $1 == "0"
      ${For} $2 1 10
        Delete "$0\clawdstage-cli.exe"
        ${IfNot} ${FileExists} "$0\clawdstage-cli.exe"
          ${Break}
        ${EndIf}
        Sleep 500
      ${Next}
      Delete "$0\clawdstage-cli.exe.new"
      Delete "$0\clawdstage-cli.exe.old"
      Delete "$0\clawdstage.json"
      Delete "$0\clawdstage.json.new"
      Delete "$0\clawdstage.json.old"
      Delete "$0\clawdstage.json.sig"
      Delete "$0\clawdstage.json.sig.new"
      Delete "$0\clawdstage.json.sig.old"
      Delete "$0\THIRD-PARTY-LICENSES.txt"
      Delete "$0\THIRD-PARTY-LICENSES.txt.new"
      Delete "$0\THIRD-PARTY-LICENSES.txt.old"
      Delete "$0\RUST-STANDARD-LIBRARY-LICENSES.html"
      Delete "$0\RUST-STANDARD-LIBRARY-LICENSES.html.new"
      Delete "$0\RUST-STANDARD-LIBRARY-LICENSES.html.old"
      Delete "$0\LICENSE.txt"
      Delete "$0\LICENSE.txt.new"
      Delete "$0\LICENSE.txt.old"
      ; Each only when it is empty.
      RMDir "$0"
      RMDir "$LOCALAPPDATA\VantaDeck\modules"
      RMDir "$LOCALAPPDATA\VantaDeck"
    ${EndIf}
  ${EndIf}
  Pop $2
  Pop $1
  Pop $0
!macroend
