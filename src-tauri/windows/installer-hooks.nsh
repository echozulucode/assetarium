; NSIS installer hooks (Tauri `bundle.windows.nsis.installerHooks`), used only by installer
; builds that layer on src-tauri/tauri.bundle.conf.json.
;
; * An MCP client (Claude Desktop, Claude Code, VS Code…) may be running assetarium-cli.exe,
;   and Windows can't replace or delete a running executable, so the hooks end those
;   processes first. Clients restart MCP servers on demand. Only processes whose image is
;   under $INSTDIR are ended: a dev build or a job of a CLI elsewhere keeps running. The
;   folder reaches PowerShell through an environment variable, so no quote in it can break
;   the command.
; * The install folder is added to the user's PATH so `assetarium-cli` works in terminals,
;   and removed again on uninstall (see assetarium-path.ps1). If that fails (e.g. a
;   PowerShell execution policy set by Group Policy), the install still succeeds and the
;   details log says so; the CLI then works by its full path.
;
; Every macro saves and restores $0 so it doesn't disturb the template's own use of it.

!macro ASSETARIUM_STOP_CLI
  Push $0
  System::Call 'Kernel32::SetEnvironmentVariable(t "ASSETARIUM_INSTDIR", t "$INSTDIR")'
  nsExec::Exec `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$d = [IO.Path]::GetFullPath($$env:ASSETARIUM_INSTDIR).TrimEnd([char]92) + [char]92; Get-Process -Name assetarium-cli -ErrorAction SilentlyContinue | Where-Object { $$_.Path -and $$_.Path.StartsWith($$d, [StringComparison]::OrdinalIgnoreCase) } | Stop-Process -Force -ErrorAction SilentlyContinue"`
  Pop $0
  ; The image file can stay locked for a moment after the process ends.
  Sleep 500
  Pop $0
!macroend

!macro ASSETARIUM_PATH ACTION
  Push $0
  nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\assetarium-path.ps1" -Action ${ACTION} -Dir "$INSTDIR"'
  Pop $0
  StrCmp $0 "0" +2 0
    DetailPrint "Assetarium: could not update PATH (${ACTION}, result $0). Use the full path: $INSTDIR\assetarium-cli.exe"
  ; Tell running programs (Explorer, new terminals) that the environment changed.
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro ASSETARIUM_STOP_CLI
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro ASSETARIUM_PATH add
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro ASSETARIUM_STOP_CLI
  !insertmacro ASSETARIUM_PATH remove
!macroend
