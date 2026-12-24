!include LogicLib.nsh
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

!macro RemoveNotificationRegistration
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
!macroend
