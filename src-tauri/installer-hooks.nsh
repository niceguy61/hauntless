; 이전 이름(GhostBuster, v0.1.6)으로 설치된 앱을 새 앱 설치가 끝난 뒤에 제거한다.
; 설정과 격리함(%LOCALAPPDATA%\GhostBusters)은 건드리지 않는다. 앱이 처음 실행될 때 옮긴다.
!define OLD_NAME "GhostBuster"
!define OLD_EXE "window_cleaner.exe"
!define OLD_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${OLD_NAME}"
!define OLD_MANUKEY "Software\ghostbuster"

!macro NSIS_HOOK_POSTINSTALL
  Push $R7
  Push $R8
  Push $R9
  ReadRegStr $R7 HKCU "${OLD_MANUKEY}\${OLD_NAME}" ""
  ReadRegStr $R8 HKCU "${OLD_UNINSTKEY}" "UninstallString"
  ${If} $R7 != ""
  ${AndIf} $R8 != ""
    ; 업데이트로 설치할 때는 템플릿이 바로가기를 만들지 않으므로, 있던 것만 새 이름으로 다시 만든다.
    ${If} ${FileExists} "$SMPROGRAMS\${OLD_NAME}.lnk"
    ${AndIfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    ${EndIf}
    ${If} ${FileExists} "$DESKTOP\${OLD_NAME}.lnk"
    ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
      CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
    ${EndIf}

    StrCpy $R9 0
    ${If} $R7 == $INSTDIR
      ; 같은 폴더에 설치했다면 uninstall.exe는 이미 새 앱의 것이므로 실행하지 않는다.
      Delete "$INSTDIR\${OLD_EXE}"
      Delete "$SMPROGRAMS\${OLD_NAME}.lnk"
      Delete "$DESKTOP\${OLD_NAME}.lnk"
      DeleteRegKey HKCU "${OLD_UNINSTKEY}"
    ${ElseIf} ${FileExists} "$R7\uninstall.exe"
      ; _?= 를 붙여야 제거가 끝날 때까지 기다린다. 대신 uninstall.exe 자신은 남으므로 따로 지운다.
      ExecWait '"$R7\uninstall.exe" /S _?=$R7' $R9
      ${If} $R9 = 0
        Delete "$R7\uninstall.exe"
        RMDir "$R7"
      ${EndIf}
    ${EndIf}

    ${If} $R9 = 0
      DeleteRegKey HKCU "${OLD_MANUKEY}\${OLD_NAME}"
      DeleteRegKey /ifempty HKCU "${OLD_MANUKEY}"
      ; 이전 앱의 WebView 캐시. 사용자 데이터는 없다.
      RMDir /r "$LOCALAPPDATA\com.ghostbuster.windowcleaner"
    ${EndIf}
  ${EndIf}
  Pop $R9
  Pop $R8
  Pop $R7
!macroend
