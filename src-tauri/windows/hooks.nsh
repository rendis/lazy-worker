; The uninstaller speaks the language of the installer. Without this, it opens with a window that asks for one.
!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "${MANUPRODUCTKEY}" "Installer Language" $LANGUAGE
!macroend

; What the uninstaller of Tauri does not know about: it removes the program, its shortcuts, and, when the person asks for
; it, the data. These are the marks that the app leaves in the registry and beside its data (`src/platform/windows`).
; An update runs the same uninstaller, so it keeps them.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ; Opening at sign-in (`login_item.rs`), and the "off" of Task Manager for it.
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${BUNDLEID}"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${BUNDLEID}"
    ; The name and the picture of its notices (`notifier.rs`).
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\${BUNDLEID}"
    Delete "$LOCALAPPDATA\${BUNDLEID}\notification.png"
    RMDir "$LOCALAPPDATA\${BUNDLEID}"
    ; Where it was installed, and the language above.
    DeleteRegKey HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
  ${EndIf}
!macroend
