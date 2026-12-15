Unicode true
Name "BigThoughts"
OutFile "..\..\dist\BigThoughts-x64-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\BigThoughts"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\BigThoughts" "InstallLocation"
RequestExecutionLevel user

!include "x64.nsh"
!include "MUI2.nsh"
!include "FileFunc.nsh"
!define MUI_ABORTWARNING
!define MUI_ICON "..\..\assets\bigthoughts.ico"
!define MUI_UNICON "..\..\assets\bigthoughts.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!define UninstallKey "Software\Microsoft\Windows\CurrentVersion\Uninstall\BigThoughts"
!define MapProgId "BigThoughts.Map"
!define Capabilities "Software\BigThoughts\Capabilities"
!define Application "Software\Classes\Applications\bigthoughts.exe"

!macro RegisterMapExtension EXT
    ; Keep an existing file association, but offer BigThoughts in Open with.
    ReadRegStr $0 HKCU "Software\Classes\${EXT}" ""
    ${If} $0 == ""
        ReadRegStr $0 HKLM "Software\Classes\${EXT}" ""
    ${EndIf}
    ${If} $0 == ""
        WriteRegStr HKCU "Software\Classes\${EXT}" "" "${MapProgId}"
    ${EndIf}
    WriteRegStr HKCU "Software\Classes\${EXT}\OpenWithProgids" "${MapProgId}" ""
    WriteRegStr HKCU "${Capabilities}\FileAssociations" "${EXT}" "${MapProgId}"
    WriteRegStr HKCU "${Application}\SupportedTypes" "${EXT}" ""
!macroend

!macro UnregisterMapExtension EXT
    ReadRegStr $0 HKCU "Software\Classes\${EXT}" ""
    ${If} $0 == "${MapProgId}"
        DeleteRegValue HKCU "Software\Classes\${EXT}" ""
    ${EndIf}
    DeleteRegValue HKCU "Software\Classes\${EXT}\OpenWithProgids" "${MapProgId}"
    DeleteRegKey /ifempty HKCU "Software\Classes\${EXT}\OpenWithProgids"
    DeleteRegKey /ifempty HKCU "Software\Classes\${EXT}"
!macroend

Var UpdateExe
Var UpdateMap
Var UpdatePortable
Var UpdateTemp
Var TargetExe

Function .onInit
    ${IfNot} ${RunningX64}
        Abort
    ${EndIf}
    IfSilent 0 init_done
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/BTUPDATE=" $1
    ${If} $1 == "1"
        ReadEnvStr $UpdateExe "BIGTHOUGHTS_UPDATE_EXE"
        ReadEnvStr $UpdateMap "BIGTHOUGHTS_UPDATE_MAP"
        ReadEnvStr $2 "BIGTHOUGHTS_UPDATE_PID"
        ${GetFileExt} "$UpdateExe" $3
        ${If} $UpdateExe == ""
        ${OrIf} $3 != "exe"
        ${OrIf} $2 < 1
            SetErrorLevel 1
            Quit
        ${EndIf}
        IfFileExists "$UpdateExe" +3 0
            SetErrorLevel 1
            Quit
        ; The updater launches us, then closes. Wait until Windows releases its EXE.
        System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i r2) p .r0 ?e'
        Pop $1
        ${If} $0 != 0
            System::Call 'kernel32::WaitForSingleObject(p r0, i 60000) i .r1'
            System::Call 'kernel32::CloseHandle(p r0)'
            ${If} $1 != 0
                SetErrorLevel 1
                Quit
            ${EndIf}
        ${ElseIf} $1 != 87
            ; ERROR_INVALID_PARAMETER means the old process has already exited.
            SetErrorLevel 1
            Quit
        ${EndIf}
        GetFullPathName $UpdateExe "$UpdateExe"
        GetFullPathName $0 "$INSTDIR\bigthoughts.exe"
        ${If} $UpdateExe != $0
            StrCpy $UpdatePortable 1
        ${EndIf}
    ${EndIf}
    init_done:
    ClearErrors
FunctionEnd

Function Relaunch
    System::Call 'kernel32::SetEnvironmentVariableW(w "BIGTHOUGHTS_UPDATE_CLEANUP", w "$EXEDIR") i'
    ${If} $UpdateMap != ""
        Exec '"$UpdateExe" "$UpdateMap"'
    ${Else}
        Exec '"$UpdateExe"'
    ${EndIf}
FunctionEnd

Function UpdateFailed
    ${If} $UpdateTemp != ""
        Delete "$UpdateTemp"
    ${EndIf}
    ${If} $UpdateExe != ""
        System::Call 'kernel32::SetEnvironmentVariableW(w "BIGTHOUGHTS_UPDATE_FAILED", w "1") i'
        Call Relaunch
        SetErrorLevel 1
        Quit
    ${EndIf}
    SetErrorLevel 1
    Abort
FunctionEnd

Function .onInstSuccess
    ${If} $UpdateExe != ""
        System::Call 'kernel32::SetEnvironmentVariableW(w "BIGTHOUGHTS_UPDATE_FAILED", p 0) i'
        Call Relaunch
    ${EndIf}
FunctionEnd

Section "BigThoughts"
    ${If} $UpdatePortable == 1
        ${GetParent} "$UpdateExe" $0
        SetOutPath "$0"
        StrCpy $TargetExe "$UpdateExe"
    ${Else}
        SetOutPath "$INSTDIR"
        StrCpy $TargetExe "$INSTDIR\bigthoughts.exe"
    ${EndIf}
    ; Unpack next to the target and replace it atomically, including portable copies.
    ClearErrors
    GetTempFileName $UpdateTemp "$OUTDIR"
    ${If} ${Errors}
        Call UpdateFailed
    ${EndIf}
    File /oname=$UpdateTemp "..\..\dist\BigThoughts-x64.exe"
    ${If} ${Errors}
        Call UpdateFailed
    ${EndIf}
    StrCpy $0 "$UpdateTemp"
    StrCpy $1 "$TargetExe"
    System::Call 'kernel32::MoveFileExW(w r0, w r1, i 9) i .r2'
    ${If} $2 == 0
        Call UpdateFailed
    ${EndIf}
    ${If} $UpdatePortable == 1
        Return
    ${EndIf}
    File "..\..\LICENSE"
    File "..\..\assets\LUCIDE-LICENSE.txt"
    File "..\..\assets\STIX-OFL.txt"
    File "..\..\assets\LATEX-RUST-NOTICE.txt"
    File "..\..\assets\TYLAX-LICENSE.txt"
    SetOutPath "$INSTDIR\typst"
    File "..\..\assets\typst\README.md"
    File "..\..\assets\typst\*.tar.gz"
    SetOutPath "$INSTDIR"
    File /oname=OPENCLIPART-CC0.txt "..\..\assets\openclipart\CC0.txt"
    File /oname=OPENCLIPART-SOURCES.tsv "..\..\assets\openclipart\catalog.tsv"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortCut "$SMPROGRAMS\BigThoughts.lnk" "$INSTDIR\bigthoughts.exe"
    WriteRegStr HKCU "${UninstallKey}" "DisplayName" "BigThoughts"
    WriteRegStr HKCU "${UninstallKey}" "DisplayIcon" "$INSTDIR\bigthoughts.exe"
    WriteRegStr HKCU "${UninstallKey}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UninstallKey}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegDWORD HKCU "${UninstallKey}" "NoModify" 1
    WriteRegDWORD HKCU "${UninstallKey}" "NoRepair" 1

    WriteRegStr HKCU "Software\Classes\${MapProgId}" "" "BigThoughts Map"
    WriteRegStr HKCU "Software\Classes\${MapProgId}\DefaultIcon" "" '"$INSTDIR\bigthoughts.exe",0'
    WriteRegStr HKCU "Software\Classes\${MapProgId}\shell" "" "open"
    WriteRegStr HKCU "Software\Classes\${MapProgId}\shell\open\command" "" '"$INSTDIR\bigthoughts.exe" "%1"'
    WriteRegStr HKCU "Software\Classes\${MapProgId}\shell\edit\command" "" '"$INSTDIR\bigthoughts.exe" "%1"'
    WriteRegStr HKCU "${Application}" "FriendlyAppName" "BigThoughts"
    WriteRegStr HKCU "${Application}\shell\open\command" "" '"$INSTDIR\bigthoughts.exe" "%1"'
    WriteRegStr HKCU "${Capabilities}" "ApplicationName" "BigThoughts"
    WriteRegStr HKCU "${Capabilities}" "ApplicationDescription" "BigThoughts"
    WriteRegStr HKCU "Software\RegisteredApplications" "BigThoughts" "${Capabilities}"
    !insertmacro RegisterMapExtension ".bts"
    !insertmacro RegisterMapExtension ".bigthoughts"
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Section "Uninstall"
    Delete "$SMPROGRAMS\BigThoughts.lnk"
    Delete "$INSTDIR\bigthoughts.exe"
    Delete "$INSTDIR\LUCIDE-LICENSE.txt"
    Delete "$INSTDIR\STIX-OFL.txt"
    Delete "$INSTDIR\LATEX-RUST-NOTICE.txt"
    Delete "$INSTDIR\TYLAX-LICENSE.txt"
    Delete "$INSTDIR\typst\README.md"
    Delete "$INSTDIR\typst\cetz-0.3.2.tar.gz"
    Delete "$INSTDIR\typst\cetz-plot-0.1.1.tar.gz"
    Delete "$INSTDIR\typst\oxifmt-0.2.1.tar.gz"
    RMDir "$INSTDIR\typst"
    Delete "$INSTDIR\OPENCLIPART-CC0.txt"
    Delete "$INSTDIR\OPENCLIPART-SOURCES.tsv"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
    DeleteRegKey HKCU "${UninstallKey}"
    !insertmacro UnregisterMapExtension ".bts"
    !insertmacro UnregisterMapExtension ".bigthoughts"
    DeleteRegKey HKCU "Software\Classes\${MapProgId}"
    DeleteRegKey HKCU "${Application}"
    DeleteRegValue HKCU "Software\RegisteredApplications" "BigThoughts"
    DeleteRegKey HKCU "${Capabilities}"
    DeleteRegKey /ifempty HKCU "Software\BigThoughts"
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
