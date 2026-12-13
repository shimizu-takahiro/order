; /S returns 0 when the prerequisites are present and 2 when either is missing.
; Define ORDER_WEBVIEW2_REG_KEY or ORDER_NATIVE_SYSTEM_DIRECTORY to an absent
; fixture path to exercise each failure without touching installed runtimes.
Target x86-unicode
RequestExecutionLevel user
Name "Order prerequisites test"
OutFile "${OUT_FILE}"
!include MUI2.nsh
!include "${HOOK_FILE}"

!insertmacro MUI_PAGE_INSTFILES
!insertmacro NSIS_HOOK_PREFINISHPAGE
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_LANGUAGE "English"

Section
  StrCpy $0 "preserve this value"
  SetErrors
  !insertmacro NSIS_HOOK_PREINSTALL
  ${If} $0 != "preserve this value"
  ${OrIfNot} ${Errors}
    SetErrorLevel 3
    Quit
  ${EndIf}
  ClearErrors
  SetErrorLevel 0
SectionEnd
