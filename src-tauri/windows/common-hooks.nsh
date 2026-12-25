!include "${__FILEDIR__}\notification-macros.nsh"
!macro NSIS_HOOK_PREINSTALL
  !insertmacro CloseNotificationWorker
!macroend
!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro CloseNotificationWorker
  !insertmacro RemoveNotificationRegistration
!macroend
