!ifndef ORDER_WEBVIEW2_REG_KEY
  !define ORDER_WEBVIEW2_REG_KEY "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!endif
!ifndef ORDER_NATIVE_SYSTEM_DIRECTORY
  !if ${NSIS_PTR_SIZE} == 4
    ; A 32-bit installer must check the native DLLs, beyond WOW64 redirection.
    !define ORDER_NATIVE_SYSTEM_DIRECTORY "$WINDIR\Sysnative"
  !else
    !define ORDER_NATIVE_SYSTEM_DIRECTORY "$SYSDIR"
  !endif
!endif

!macro ORDER_MISSING_PREREQUISITE message
  MessageBox MB_ICONSTOP|MB_OK "${message}" /SD IDOK
  SetErrorLevel 2
  Quit
!macroend

!macro ORDER_REQUIRE_PREREQUISITES
  Push $0
  ${If} ${Errors}
    Push 1
  ${Else}
    Push 0
  ${EndIf}

  ReadRegStr $0 HKLM32 "${ORDER_WEBVIEW2_REG_KEY}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU64 "${ORDER_WEBVIEW2_REG_KEY}" "pv"
  ${EndIf}
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    !insertmacro ORDER_MISSING_PREREQUISITE "Install Microsoft Edge WebView2 Evergreen Runtime, then run Order Setup again."
  ${EndIf}

  ${IfNot} ${FileExists} "${ORDER_NATIVE_SYSTEM_DIRECTORY}\VCRUNTIME140.dll"
  ${OrIfNot} ${FileExists} "${ORDER_NATIVE_SYSTEM_DIRECTORY}\VCRUNTIME140_1.dll"
    !insertmacro ORDER_MISSING_PREREQUISITE "Install the current Microsoft Visual C++ Redistributable (x64), then run Order Setup again."
  ${EndIf}

  Pop $0
  ${If} $0 == 1
    SetErrors
  ${Else}
    ClearErrors
  ${EndIf}
  Pop $0
!macroend

!macro NSIS_HOOK_PREFINISHPAGE
  ; Modern UI registers this callback before displaying any page. Check before
  ; Tauri's maintenance page can uninstall an existing copy.
  !define MUI_CUSTOMFUNCTION_GUIINIT OrderCheckPrerequisites
  Function OrderCheckPrerequisites
    !insertmacro ORDER_REQUIRE_PREREQUISITES
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; Silent setups skip GUI initialization and the maintenance page.
  ${If} ${Silent}
    !insertmacro ORDER_REQUIRE_PREREQUISITES
  ${EndIf}
!macroend

; Preserve opt-in during an update. A portable copy can own the same value.
!ifndef ORDER_RUN_KEY
  !define ORDER_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!endif
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode != 1
    ReadRegStr $R0 HKCU "${ORDER_RUN_KEY}" "Order Launcher"
    ${If} $R0 == '"$INSTDIR\${MAINBINARYNAME}.exe"'
      DeleteRegValue HKCU "${ORDER_RUN_KEY}" "Order Launcher"
    ${EndIf}
  ${EndIf}
!macroend
