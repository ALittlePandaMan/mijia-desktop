!include LogicLib.nsh
!define TELEMETRY_PAYLOAD_DIR "${__FILEDIR__}\..\telemetry-payload"
!include "${TELEMETRY_PAYLOAD_DIR}\payload-files.nsh"
!define TELEMETRY_PATH "$PROGRAMFILES64\MijiaDesktopTelemetry"
!define TELEMETRY_EXE "${TELEMETRY_PATH}\mijia-telemetry-service.exe"
!define TELEMETRY_ACL "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)"
Var TelemetryFramework

!macro ReadTelemetryFramework
  SetRegView 64
  ClearErrors
  ReadRegDWORD $TelemetryFramework HKLM "SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full" "Release"
  ${If} ${Errors}
    StrCpy $TelemetryFramework 0
  ${EndIf}
  SetRegView lastused
  ClearErrors
!macroend

!macro DefineTelemetryCheck PREFIX CREATE
Function ${PREFIX}CheckTelemetryDirectory
  System::Call 'kernel32::GetFileAttributesW(w "$PROGRAMFILES64")i.r4'
  IntOp $4 $4 & 0x410
  ${If} $4 != 16
    SetErrors
    Return
  ${EndIf}
  System::Call 'advapi32::ConvertStringSecurityDescriptorToSecurityDescriptorW(w "${TELEMETRY_ACL}", i 1, *p.r0, p 0)i.r1'
  ${If} $1 == 0
    SetErrors
    Return
  ${EndIf}
  !if ${CREATE} == 1
    ; NSIS executes this hook in its 32-bit installer process.
    System::Call '*(i 12, p r0, i 0)p.r1'
    System::Call 'kernel32::CreateDirectoryW(w "${TELEMETRY_PATH}", p r1)i.r4'
    System::Free $1
  !endif
  System::Call 'kernel32::GetFileAttributesW(w "${TELEMETRY_PATH}")i.r4'
  IntOp $4 $4 & 0x410
  StrCpy $5 0
  ${If} $4 == 16
    System::Call 'advapi32::GetNamedSecurityInfoW(w "${TELEMETRY_PATH}", i 1, i 5, p 0, p 0, p 0, p 0, *p.r2)i.r1'
    ${If} $1 == 0
      System::Call 'advapi32::ConvertSecurityDescriptorToStringSecurityDescriptorW(p r0, i 1, i 5, *p.r1, p 0)i.r3'
      ${If} $3 != 0
        System::Call 'advapi32::ConvertSecurityDescriptorToStringSecurityDescriptorW(p r2, i 1, i 5, *p.r3, p 0)i.r4'
        ${If} $4 != 0
          System::Call '*$1(&w1024.r7)'
          System::Call '*$3(&w1024.r8)'
          ; Compare the owner and protected DACL, allowing SCM/NTFS to mark inheritance processed.
          StrCpy $6 $8 7
          StrCpy $9 $7 7
          ${If} $6 == $9
            StrCpy $7 $7 "" 7
            StrCpy $8 $8 "" 7
            StrCpy $6 $8 2
            ${If} $6 == "AR"
              StrCpy $8 $8 "" 2
            ${EndIf}
            StrCpy $6 $8 2
            ${If} $6 == "AI"
              StrCpy $8 $8 "" 2
            ${EndIf}
            ${If} $7 == $8
              StrCpy $5 1
            ${EndIf}
          ${EndIf}
          System::Call 'kernel32::LocalFree(p r3)'
        ${EndIf}
        System::Call 'kernel32::LocalFree(p r1)'
      ${EndIf}
      System::Call 'kernel32::LocalFree(p r2)'
    ${EndIf}
  ${EndIf}
  System::Call 'kernel32::LocalFree(p r0)'
  ${If} $5 == 1
    ClearErrors
  ${Else}
    SetErrors
  ${EndIf}
FunctionEnd
!macroend

!insertmacro DefineTelemetryCheck "" 1
!insertmacro DefineTelemetryCheck "un." 0

!macro TelemetryRun ARGUMENT
  nsExec::ExecToStack /TIMEOUT=45000 '"${TELEMETRY_EXE}" ${ARGUMENT}'
  Pop $0
  Pop $1
!macroend

!macro TelemetryFailure
  SetErrorLevel 2
  Abort "Cannot set up the protected Mijia Desktop telemetry service."
!macroend

; A manual install may run without the Desktop UI. Only ask our own
; installation's worker to close. Never launch code from the install tree.
!macro CloseNotificationWorker
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  FindWindow $0 "MijiaNotificationsWorker" "MijiaNotificationsWorker"
  ${If} $0 != 0
    System::Call 'user32::GetWindowThreadProcessId(p r0, *i.r1)'
    System::Call 'kernel32::OpenProcess(i 0x101000, i 0, i r1)p.r2'
    ${If} $2 != 0
      System::Call 'kernel32::QueryFullProcessImageNameW(p r2, i 0, w .r3, *i ${NSIS_MAX_STRLEN})i.r4'
      ${If} $4 != 0
      ${AndIf} $3 == "$INSTDIR\mijia-desktop.exe"
        SendMessage $0 0x0010 0 0 /TIMEOUT=2000
        System::Call 'kernel32::WaitForSingleObject(p r2, i 5000)i.r4'
        ${If} $4 != 0
          System::Call 'kernel32::CloseHandle(p r2)'
          Abort "Please close Mijia Desktop notifications and retry."
        ${EndIf}
      ${EndIf}
      System::Call 'kernel32::CloseHandle(p r2)'
    ${EndIf}
  ${EndIf}
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
  ClearErrors
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro CloseNotificationWorker
  !insertmacro ReadTelemetryFramework
  ${If} $TelemetryFramework >= 461808
    Call CheckTelemetryDirectory
    ${If} ${Errors}
      !insertmacro TelemetryFailure
    ${EndIf}
    ${If} ${FileExists} "${TELEMETRY_EXE}"
      !insertmacro TelemetryRun "--stop-service"
      ${If} $0 != 0
        !insertmacro TelemetryFailure
      ${EndIf}
    ${EndIf}
  ${ElseIf} ${FileExists} "${TELEMETRY_PATH}\coreclr.dll"
  ${AndIf} ${FileExists} "${TELEMETRY_EXE}"
    ; The previous self-contained executable can retire its service on older Windows.
    Call CheckTelemetryDirectory
    ${If} ${Errors}
      !insertmacro TelemetryFailure
    ${EndIf}
    !insertmacro TelemetryRun "--remove-service"
    ${If} $0 != 0
      !insertmacro TelemetryFailure
    ${EndIf}
    !insertmacro RemoveTelemetryPayload
    !insertmacro RemoveLegacyTelemetryPayload
    RMDir "${TELEMETRY_PATH}"
    SetRegView 64
    DeleteRegKey HKLM "Software\io.mijiadesktop.client\TelemetryInstall"
    SetRegView lastused
    ClearErrors
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $TelemetryFramework >= 461808
    SetOutPath "${TELEMETRY_PATH}"
    !insertmacro CopyTelemetryPayload
    ClearErrors
    !insertmacro RemoveLegacyTelemetryPayload
    Delete "${TELEMETRY_PATH}\PawnIO_setup.exe"
    ${If} ${Errors}
      !insertmacro TelemetryFailure
    ${EndIf}
    !insertmacro TelemetryRun "--deploy-pawnio"
    DetailPrint "PawnIO installer status: $0"
    !insertmacro TelemetryRun "--install-service"
    ${If} $0 != 0
      !insertmacro TelemetryFailure
    ${EndIf}
    SetOutPath "$INSTDIR"
    SetRegView 64
    WriteRegStr HKLM "Software\io.mijiadesktop.client\TelemetryInstall" "Client" "$INSTDIR\mijia-desktop.exe"
    SetRegView lastused
    ClearErrors
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro CloseNotificationWorker
  Push $0
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "MiJiaDesktopNotifications"
  ${If} $0 == '"$INSTDIR\mijia-desktop.exe" --notification-worker'
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "MiJiaDesktopNotifications"
  ${EndIf}
  ReadRegStr $0 HKCU "Software\Classes\mijia-notice\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\mijia-desktop.exe" --notification-activation "%1"'
    DeleteRegKey HKCU "Software\Classes\mijia-notice"
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\io.mijiadesktop.client"
  ${EndIf}
  Pop $0
  ClearErrors
  ${If} ${FileExists} "${TELEMETRY_EXE}"
    Call un.CheckTelemetryDirectory
    ${If} ${Errors}
      !insertmacro TelemetryFailure
    ${EndIf}
    !insertmacro TelemetryRun "--remove-service"
    ${If} $0 != 0
      !insertmacro TelemetryFailure
    ${EndIf}
    !insertmacro RemoveTelemetryPayload
    !insertmacro RemoveLegacyTelemetryPayload
    ClearErrors
    RMDir "${TELEMETRY_PATH}"
    ${If} ${Errors}
      !insertmacro TelemetryFailure
    ${EndIf}
  ${EndIf}
  SetRegView 64
  DeleteRegKey HKLM "Software\io.mijiadesktop.client\TelemetryInstall"
  SetRegView lastused
!macroend
