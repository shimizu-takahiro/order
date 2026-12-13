!include LogicLib.nsh
Name "Order startup registration test"
OutFile "${OUT_FILE}"
RequestExecutionLevel user
SilentInstall silent
!define MAINBINARYNAME "order"
Var UpdateMode
!include "${HOOK_FILE}"

Section
  SetRegView 64
  StrCpy $INSTDIR "$TEMP\Order hook fixture"
  WriteRegStr HKCU "${ORDER_RUN_KEY}" "Order Launcher" '"$INSTDIR\order.exe"'
  StrCpy $UpdateMode 1
  !insertmacro NSIS_HOOK_POSTUNINSTALL
  ReadRegStr $0 HKCU "${ORDER_RUN_KEY}" "Order Launcher"
  StrCmp $0 '"$INSTDIR\order.exe"' +2
    Goto failure

  StrCpy $UpdateMode 0
  !insertmacro NSIS_HOOK_POSTUNINSTALL
  ReadRegStr $0 HKCU "${ORDER_RUN_KEY}" "Order Launcher"
  StrCmp $0 "" +2
    Goto failure

  WriteRegStr HKCU "${ORDER_RUN_KEY}" "Order Launcher" '"$TEMP\Portable Order\order.exe"'
  !insertmacro NSIS_HOOK_POSTUNINSTALL
  ReadRegStr $0 HKCU "${ORDER_RUN_KEY}" "Order Launcher"
  StrCmp $0 '"$TEMP\Portable Order\order.exe"' +2
    Goto failure
  Goto done
failure:
  SetErrorLevel 1
done:
  DeleteRegKey HKCU "${ORDER_RUN_KEY}"
SectionEnd
