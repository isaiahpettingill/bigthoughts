Unicode true
Name "BigThoughts"
OutFile "..\..\dist\BigThoughts-x64-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\BigThoughts"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\BigThoughts" "InstallLocation"
RequestExecutionLevel user

!include "x64.nsh"
!include "MUI2.nsh"
!define MUI_ABORTWARNING
!define MUI_ICON "..\..\assets\bigthoughts.ico"
!define MUI_UNICON "..\..\assets\bigthoughts.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!define UninstallKey "Software\Microsoft\Windows\CurrentVersion\Uninstall\BigThoughts"

Function .onInit
    ${IfNot} ${RunningX64}
        Abort
    ${EndIf}
FunctionEnd

Section "BigThoughts"
    SetOutPath "$INSTDIR"
    File /oname=bigthoughts.exe "..\..\dist\BigThoughts-x64.exe"
    File "..\..\LICENSE"
    File "..\..\assets\LUCIDE-LICENSE.txt"
    File "..\..\assets\STIX-OFL.txt"
    File "..\..\assets\LATEX-RUST-NOTICE.txt"
    File "..\..\assets\TYLAX-LICENSE.txt"
    File /oname=OPENCLIPART-CC0.txt "..\..\assets\openclipart\CC0.txt"
    File /oname=OPENCLIPART-SOURCES.tsv "..\..\assets\openclipart\catalog.tsv"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortCut "$SMPROGRAMS\BigThoughts.lnk" "$INSTDIR\bigthoughts.exe"
    WriteRegStr HKCU "${UninstallKey}" "DisplayName" "BigThoughts"
    WriteRegStr HKCU "${UninstallKey}" "DisplayIcon" "$INSTDIR\bigthoughts.exe"
    WriteRegStr HKCU "${UninstallKey}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UninstallKey}" "UninstallString" '$"$INSTDIR\Uninstall.exe$"'
    WriteRegDWORD HKCU "${UninstallKey}" "NoModify" 1
    WriteRegDWORD HKCU "${UninstallKey}" "NoRepair" 1
SectionEnd

Section "Uninstall"
    Delete "$SMPROGRAMS\BigThoughts.lnk"
    Delete "$INSTDIR\bigthoughts.exe"
    Delete "$INSTDIR\LUCIDE-LICENSE.txt"
    Delete "$INSTDIR\STIX-OFL.txt"
    Delete "$INSTDIR\LATEX-RUST-NOTICE.txt"
    Delete "$INSTDIR\TYLAX-LICENSE.txt"
    Delete "$INSTDIR\OPENCLIPART-CC0.txt"
    Delete "$INSTDIR\OPENCLIPART-SOURCES.tsv"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
    DeleteRegKey HKCU "${UninstallKey}"
SectionEnd
