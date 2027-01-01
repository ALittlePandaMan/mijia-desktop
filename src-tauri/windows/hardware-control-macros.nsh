!include LogicLib.nsh
!include FileFunc.nsh
; Optional hardware control background service (`MijiaDesktopHardwareControl`).
; Default is OFF / unchecked (`0`) so ordinary users never register a background control service.
; Users can opt in via `/INSTALL_HARDWARE_CONTROL=1` or on demand inside Settings -> Plugins
; when enabling an L2 hardware control plugin (ADR-05).
; Pre-install and pre-uninstall ALWAYS stop any active service and wait for Watchdog exit
; so `mijia-hardware-broker.exe` is never file-locked during upgrades or uninstalls.
!define HW_CONTROL_SERVICE_NAME "MijiaDesktopHardwareControl"
!define HW_CONTROL_BROKER_EXE "$INSTDIR\mijia-hardware-broker.exe"
!define HW_CONTROL_MANIFEST "$INSTDIR\hardware-broker.manifest.json"
Var HardwareControlOptIn

!macro DetectHardwareControlService
  ; Only the installation named by SCM owns this service.
  StrCpy $HardwareControlOptIn "0"
  ; Preserve existing opt-in across upgrades if the service was previously registered.
  SetRegView 64
  ClearErrors
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\${HW_CONTROL_SERVICE_NAME}" "ImagePath"
  ${IfNot} ${Errors}
  ${AndIf} $0 == '"${HW_CONTROL_BROKER_EXE}" --service'
    StrCpy $HardwareControlOptIn "1"
  ${EndIf}
  SetRegView lastused
  ClearErrors
!macroend

!macro StopHardwareControlService
  Push $0
  Push $1
  !insertmacro DetectHardwareControlService
  ${If} $HardwareControlOptIn == "1"
    ${IfNot} ${FileExists} "${HW_CONTROL_BROKER_EXE}"
      SetErrorLevel 2
      Abort "Cannot stop the registered hardware control service without its broker."
    ${EndIf}
    nsExec::ExecToStack /TIMEOUT=15000 '"${HW_CONTROL_BROKER_EXE}" --stop-service'
    Pop $0
    Pop $1
    ${If} $0 != "0"
      SetErrorLevel 2
      Abort "The hardware control service did not complete the requested operation."
    ${EndIf}
  ${EndIf}
  ; First-time opt-in applies only to the new broker. v0.1.10 cannot stop a service.
  ClearErrors
  ${GetOptions} $CMDLINE "/INSTALL_HARDWARE_CONTROL=" $0
  ${IfNot} ${Errors}
  ${AndIf} $0 == "1"
    StrCpy $HardwareControlOptIn "1"
  ${EndIf}
  Pop $1
  Pop $0
  ClearErrors
!macroend

!macro InstallHardwareControlServiceIfOptedIn
  Push $0
  Push $1
  ${If} $HardwareControlOptIn == "1"
    ${IfNot} ${FileExists} "${HW_CONTROL_BROKER_EXE}"
    ${OrIfNot} ${FileExists} "$INSTDIR\mijia-desktop.exe"
      SetErrorLevel 2
      Abort "Missing hardware control service files."
    ${EndIf}
    nsExec::ExecToStack /TIMEOUT=30000 '"${HW_CONTROL_BROKER_EXE}" --install-service "$INSTDIR\mijia-desktop.exe"'
    Pop $0
    Pop $1
    ${If} $0 != "0"
      SetErrorLevel 2
      Abort "The hardware control service did not complete the requested operation."
    ${EndIf}
    DetailPrint "Hardware control service setup status: $0"
  ${EndIf}
  Pop $1
  Pop $0
  ClearErrors
!macroend

!macro RemoveHardwareControlService
  Push $0
  Push $1
  !insertmacro DetectHardwareControlService
  ${If} $HardwareControlOptIn == "1"
    ${IfNot} ${FileExists} "${HW_CONTROL_BROKER_EXE}"
      SetErrorLevel 2
      Abort "Cannot remove the registered hardware control service without its broker."
    ${EndIf}
    nsExec::ExecToStack /TIMEOUT=15000 '"${HW_CONTROL_BROKER_EXE}" --remove-service'
    Pop $0
    Pop $1
    ${If} $0 != "0"
      SetErrorLevel 2
      Abort "The hardware control service did not complete the requested operation."
    ${EndIf}
  ${EndIf}
  ${If} ${FileExists} "${HW_CONTROL_MANIFEST}"
    Delete "${HW_CONTROL_MANIFEST}"
  ${EndIf}
  Pop $1
  Pop $0
  ClearErrors
!macroend
