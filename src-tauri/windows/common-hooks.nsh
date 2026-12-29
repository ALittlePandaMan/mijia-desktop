!include "${__FILEDIR__}\notification-macros.nsh"
!include "${__FILEDIR__}\hardware-control-macros.nsh"
!macro NSIS_HOOK_PREINSTALL
  !insertmacro CloseNotificationWorker
  !insertmacro StopHardwareControlService
!macroend
!macro NSIS_HOOK_POSTINSTALL
  !insertmacro InstallHardwareControlServiceIfOptedIn
!macroend
!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro CloseNotificationWorker
  !insertmacro RemoveNotificationRegistration
  !insertmacro RemoveHardwareControlService
!macroend
